//! Textures of the renderer, and the count of what is sent to the GPU for them.
//!
//! Every texture that gets its data from the CPU is made and written by the [`Uploader`], so
//! [`UploadStats`] has all of them. A [`GpuTexture`] takes its bytes from the live bytes again when
//! it is dropped. Not in the count: the image that the renderer draws, its depth and multisample
//! attachments, and the small uniform and vertex buffers of a frame.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// What a texture holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UploadKind {
    /// Height pages.
    Height,
    /// Colour pages.
    Color,
    /// Light maps and the sky table.
    Light,
    /// Water, the overlay mask and the reference picture.
    Overlay,
    /// Page tables.
    Table,
}

/// What was sent to the GPU since the renderer was made, and what is there now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UploadStats {
    /// Bytes sent, by [`UploadKind`].
    pub height_bytes: u64,
    pub color_bytes: u64,
    pub light_bytes: u64,
    pub overlay_bytes: u64,
    pub table_bytes: u64,
    /// Texture writes.
    pub writes: u64,
    /// Textures made.
    pub textures_made: u64,
    /// Bytes of the textures that exist now. The driver can keep a dropped texture longer, until
    /// its last frame is drawn.
    pub live_bytes: u64,
}

impl UploadStats {
    /// All bytes sent.
    pub fn sent_bytes(&self) -> u64 {
        self.height_bytes
            + self.color_bytes
            + self.light_bytes
            + self.overlay_bytes
            + self.table_bytes
    }

    fn bytes_of(&mut self, kind: UploadKind) -> &mut u64 {
        match kind {
            UploadKind::Height => &mut self.height_bytes,
            UploadKind::Color => &mut self.color_bytes,
            UploadKind::Light => &mut self.light_bytes,
            UploadKind::Overlay => &mut self.overlay_bytes,
            UploadKind::Table => &mut self.table_bytes,
        }
    }
}

/// The count, shared by the uploader and its textures.
#[derive(Clone, Debug, Default)]
struct Counter(Arc<Mutex<UploadStats>>);

impl Counter {
    fn lock(&self) -> MutexGuard<'_, UploadStats> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A sampled 2D (array) texture that is written from the CPU.
#[derive(Debug)]
pub(crate) struct GpuTexture {
    texture: wgpu::Texture,
    kind: UploadKind,
    bytes: u64,
    counter: Counter,
}

impl GpuTexture {
    /// The texture as one 2D image.
    pub fn view(&self) -> wgpu::TextureView {
        self.texture
            .create_view(&wgpu::TextureViewDescriptor::default())
    }

    /// The texture as an array of layers.
    pub fn array_view(&self) -> wgpu::TextureView {
        self.texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        })
    }
}

impl Drop for GpuTexture {
    fn drop(&mut self) {
        self.counter.lock().live_bytes -= self.bytes;
    }
}

/// Bytes of one texel of `format` (all formats here are uncompressed colour formats).
fn texel_bytes(format: wgpu::TextureFormat) -> u32 {
    format.block_copy_size(None).unwrap_or(0)
}

/// Makes and writes the textures of one renderer.
#[derive(Clone, Debug)]
pub(crate) struct Uploader {
    device: wgpu::Device,
    queue: wgpu::Queue,
    counter: Counter,
}

impl Uploader {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        Uploader {
            device: device.clone(),
            queue: queue.clone(),
            counter: Counter::default(),
        }
    }

    pub fn stats(&self) -> UploadStats {
        *self.counter.lock()
    }

    /// An empty texture of `size` (columns, rows, layers).
    pub fn texture(
        &self,
        kind: UploadKind,
        label: &str,
        format: wgpu::TextureFormat,
        size: [u32; 3],
    ) -> GpuTexture {
        let [w, h, layers] = size.map(|n| n.max(1));
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: layers,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let texels = u64::from(w) * u64::from(h) * u64::from(layers);
        let bytes = texels * u64::from(texel_bytes(format));
        let mut stats = self.counter.lock();
        stats.textures_made += 1;
        stats.live_bytes += bytes;
        drop(stats);
        GpuTexture {
            texture,
            kind,
            bytes,
            counter: self.counter.clone(),
        }
    }

    /// Writes all texels of one layer of `t` (row by row, no padding).
    pub fn write_layer(&self, t: &GpuTexture, layer: u32, data: &[u8]) {
        let (w, h) = (t.texture.width(), t.texture.height());
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &t.texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: 0,
                    y: 0,
                    z: layer,
                },
                aspect: wgpu::TextureAspect::All,
            },
            data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(w * texel_bytes(t.texture.format())),
                rows_per_image: Some(h),
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        let mut stats = self.counter.lock();
        stats.writes += 1;
        *stats.bytes_of(t.kind) += data.len() as u64;
    }

    /// A 2D texture with `data` as its only level (rows bottom-up as given).
    pub fn texture_2d(
        &self,
        kind: UploadKind,
        label: &str,
        format: wgpu::TextureFormat,
        size: [u32; 2],
        data: &[u8],
    ) -> GpuTexture {
        let t = self.texture(kind, label, format, [size[0], size[1], 1]);
        self.write_layer(&t, 0, data);
        t
    }
}
