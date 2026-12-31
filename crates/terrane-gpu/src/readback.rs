//! Readback: the crop pass and the `MAP_READ` copy of the core region (plan 2.10 "Transfer and
//! readback").
//!
//! Owner: GP1a. `GpuCtx::readback` takes a buffer that holds exactly the core region; a kernel
//! that computed a padded region crops it first with [`crop`] (a compute pass in row strips that
//! works through any [`GpuCtx`]), or calls [`readback_core`] which does both.

use crate::device::GpuDevice;
use crate::error::{from_map, scoped};
use bytemuck::{Pod, Zeroable};
use terrane_core::field::{Field, FieldKind};
use terrane_core::gpu::types::{GpuBind, GpuBuf, GpuCtx, GpuError};
use terrane_core::gpu::wgsl;
use terrane_core::region::Region;

/// Program id of the crop pass.
pub const CROP_ID: &str = "terrane.crop";
/// Entry point of [`CROP_WGSL`].
pub const CROP_ENTRY: &str = "terrane_crop";
/// The crop pass, joined after `wgsl::COMMON`. `binds[0]` the source (read), `binds[1]` the
/// cropped result (read-write); uniforms [`CropUniform`]; grid = the cropped size.
pub const CROP_WGSL: &str = r#"
struct TerraneCrop {
    src_w: u32,
    channels: u32,
    x0: u32,
    y0: u32,
};
@group(0) @binding(1) var<uniform> terrane_crop_u: TerraneCrop;
@group(0) @binding(2) var<storage, read> terrane_crop_src: array<u32>;
@group(0) @binding(3) var<storage, read_write> terrane_crop_dst: array<u32>;

@compute @workgroup_size(8, 8, 1)
fn terrane_crop(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (!terrane_in_strip(gid)) { return; }
    let p = terrane_pixel(gid);
    let ch = terrane_crop_u.channels;
    let s = vec2<u32>(p.x + terrane_crop_u.x0, p.y + terrane_crop_u.y0);
    for (var c = 0u; c < ch; c = c + 1u) {
        terrane_crop_dst[terrane_index(p, terrane_strip.grid.x, ch, c)] =
            terrane_crop_src[terrane_index(s, terrane_crop_u.src_w, ch, c)];
    }
}
"#;

/// Uniforms of the crop pass (16 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct CropUniform {
    pub src_w: u32,
    pub channels: u32,
    pub x0: u32,
    pub y0: u32,
}

/// Values a buffer must hold to be read back as a field of `kind` on `core`.
pub fn expected_words(kind: FieldKind, core: &Region) -> u64 {
    core.pixel_count() * u64::from(kind.channels())
}

/// The read-back words as a field of `kind` on `core` (bits kept).
pub fn words_to_field(words: &[u32], kind: FieldKind, core: Region) -> Result<Field, GpuError> {
    if words.len() as u64 != expected_words(kind, &core) {
        return Err(GpuError::Validation(format!(
            "readback: buffer holds {} values, the core region {}x{} of {kind:?} needs {} (crop first)",
            words.len(),
            core.w,
            core.h,
            expected_words(kind, &core)
        )));
    }
    let data: &[f32] = bytemuck::cast_slice(words);
    Field::from_vec(kind, core, kind.channels(), data)
        .map_err(|e| GpuError::Validation(format!("readback: {e}")))
}

/// Copy `words` values of `src` into a `MAP_READ` staging buffer, map it and return the words.
/// Runs on the lane; waits for the copy.
pub fn read_words(dev: &GpuDevice, src: &wgpu::Buffer, words: u64) -> Result<Vec<u32>, GpuError> {
    if words == 0 {
        return Ok(Vec::new());
    }
    let bytes = words * 4;
    let device = dev.device();
    let (staging, index) = scoped(device, || {
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("terrane-readback"),
            size: bytes,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        enc.copy_buffer_to_buffer(src, 0, &staging, 0, bytes);
        let index = dev.queue().submit([enc.finish()]);
        Ok((staging, index))
    })?;
    let (tx, rx) = std::sync::mpsc::channel();
    staging.map_async(wgpu::MapMode::Read, .., move |r| {
        let _ = tx.send(r);
    });
    dev.wait(Some(index))?;
    match rx.try_recv() {
        Ok(Ok(())) => {}
        Ok(Err(e)) => return Err(map_error(dev, &e)),
        Err(_) => {
            // the callback runs inside poll; make sure it had its chance
            dev.wait(None)?;
            match rx.try_recv() {
                Ok(Ok(())) => {}
                Ok(Err(e)) => return Err(map_error(dev, &e)),
                Err(_) => return Err(GpuError::Validation("readback: map not finished".into())),
            }
        }
    }
    let out = {
        let view = staging
            .get_mapped_range(..)
            .map_err(|e| GpuError::Validation(format!("readback: {e}")))?;
        bytemuck::pod_collect_to_vec::<u8, u32>(&view)
    };
    staging.unmap();
    Ok(out)
}

/// A failed map: on a lost device that is the loss, not a fault of the kernel.
fn map_error(dev: &GpuDevice, e: &wgpu::BufferAsyncError) -> GpuError {
    if dev.is_lost() {
        GpuError::DeviceLost
    } else {
        from_map(e)
    }
}

/// Crop `size` pixels at `origin` out of a buffer of `src_size` pixels with `channels`
/// interleaved channels into a new buffer (a compute pass in row strips). Works through any
/// [`GpuCtx`]; values are copied as words, so bits are kept.
pub fn crop(
    gx: &mut dyn GpuCtx,
    src: GpuBuf,
    src_size: [u32; 2],
    channels: u8,
    origin: [u32; 2],
    size: [u32; 2],
) -> Result<GpuBuf, GpuError> {
    let fits = |o: u32, s: u32, full: u32| o.checked_add(s).is_some_and(|e| e <= full);
    if channels == 0
        || !fits(origin[0], size[0], src_size[0])
        || !fits(origin[1], size[1], src_size[1])
    {
        return Err(GpuError::Validation(format!(
            "crop: {}x{} at ({}, {}) is not inside {}x{} ({channels} channels)",
            size[0], size[1], origin[0], origin[1], src_size[0], src_size[1]
        )));
    }
    let dst = gx.alloc(size[0], size[1], channels)?;
    if size[0] == 0 || size[1] == 0 {
        return Ok(dst);
    }
    let p = gx.program(CROP_ID, &[wgsl::COMMON, CROP_WGSL], CROP_ENTRY)?;
    let u = CropUniform {
        src_w: src_size[0],
        channels: u32::from(channels),
        x0: origin[0],
        y0: origin[1],
    };
    gx.dispatch_rows(
        p,
        &[GpuBind::read(src), GpuBind::read_write(dst)],
        bytemuck::bytes_of(&u),
        size,
    )?;
    Ok(dst)
}

/// Crop the core region out of a padded buffer and read it back: `src` holds `src_size` pixels
/// of `kind`; `core` starts at pixel `origin` of it.
pub fn readback_core(
    gx: &mut dyn GpuCtx,
    src: GpuBuf,
    src_size: [u32; 2],
    kind: FieldKind,
    origin: [u32; 2],
    core: Region,
) -> Result<Field, GpuError> {
    let c = crop(gx, src, src_size, kind.channels(), origin, [core.w, core.h])?;
    gx.readback(c, kind, core)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use terrane_core::eval::backend::{MockDispatch, MockExecutor};
    use terrane_core::gpu::types::GpuExecutor;

    /// The Rust stand-in of CROP_WGSL for the mock executor.
    fn mock_crop(d: &mut MockDispatch) {
        let u: CropUniform = bytemuck::pod_read_unaligned(&d.uniforms[..16]);
        let gw = d.strip.grid[0];
        for y in d.strip.row0..d.strip.row0 + d.strip.rows {
            for x in 0..gw {
                for c in 0..u.channels {
                    let s = (((y + u.y0) * u.src_w + x + u.x0) * u.channels + c) as usize;
                    let t = ((y * gw + x) * u.channels + c) as usize;
                    d.buffers[1][t] = d.buffers[0][s];
                }
            }
        }
    }

    #[test]
    fn crop_uniform_is_16_bytes() {
        assert_eq!(std::mem::size_of::<CropUniform>(), 16);
        let u = CropUniform {
            src_w: 1,
            channels: 2,
            x0: 3,
            y0: 4,
        };
        let b = bytemuck::bytes_of(&u);
        assert_eq!(&b[4..8], &2u32.to_ne_bytes());
    }

    #[test]
    fn expected_words_and_words_to_field() {
        let r = Region::on_grid(1.0, -3, 5, 3, 2);
        assert_eq!(expected_words(FieldKind::Height, &r), 6);
        assert_eq!(expected_words(FieldKind::Color, &r), 24);
        let words: Vec<u32> = (0..6u32).map(|i| (i as f32 * 1.5).to_bits()).collect();
        let f = words_to_field(&words, FieldKind::Height, r).unwrap();
        assert_eq!(f.region, r);
        assert_eq!(f.get(1, 1, 0), Some(6.0));
        // NaN payloads survive
        let nan = [0x7fc0_1234u32, 0xffff_ffff, 1, 2, 3, 4];
        let f = words_to_field(&nan, FieldKind::Scalar, r).unwrap();
        let back: Vec<u32> = f.data().iter().map(|v| v.to_bits()).collect();
        assert_eq!(back, nan);
        assert!(matches!(
            words_to_field(&words[..5], FieldKind::Height, r),
            Err(GpuError::Validation(_))
        ));
    }

    #[test]
    fn crop_through_the_mock_context() {
        let exec = MockExecutor::discrete();
        exec.register_program(CROP_ID, Arc::new(mock_crop));
        let (w, h, ch) = (7u32, 5u32, 2u8);
        let src: Vec<u32> = (0..w * h * u32::from(ch)).collect();
        let core = Region::on_grid(1.0, 0, 0, 3, 2);
        let mut got = None;
        let r = exec.run(0, &mut |gx: &mut dyn GpuCtx| {
            let b = gx.upload_raw(&src)?;
            got = Some(readback_core(
                gx,
                b,
                [w, h],
                FieldKind::Vector2,
                [2, 1],
                core,
            )?);
            // out of range and zero channels are refused
            assert!(crop(gx, b, [w, h], ch, [5, 0], [3, 1]).is_err());
            assert!(crop(gx, b, [w, h], 0, [0, 0], [1, 1]).is_err());
            assert!(crop(gx, b, [w, h], ch, [u32::MAX, 0], [2, 1]).is_err());
            // an empty crop is an empty buffer
            let e = crop(gx, b, [w, h], ch, [0, 0], [0, 3])?;
            let ef = gx.readback(e, FieldKind::Vector2, Region::on_grid(1.0, 0, 0, 0, 3))?;
            assert!(ef.data().is_empty());
            Ok(())
        });
        r.unwrap();
        let f = got.unwrap();
        for y in 0..2u32 {
            for x in 0..3u32 {
                for c in 0..2u8 {
                    let want = ((y + 1) * w + x + 2) * 2 + u32::from(c);
                    assert_eq!(f.get(x, y, c).map(f32::to_bits), Some(want));
                }
            }
        }
    }
}
