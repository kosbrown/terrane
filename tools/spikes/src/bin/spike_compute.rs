//! E0a spike: wgpu compute on software Vulkan (lavapipe) with the pinned wgpu version.
//!
//! Checks and measures (plan 2.10):
//! 1. adapter, limits and features that terrane-gpu checks at start;
//! 2. a compute shader that reads and writes a storage buffer, mapped back and verified;
//! 3. the compile time of large shaders (module creation, pipeline creation, first dispatch);
//! 4. one 1024 x 1024 dispatch of an 8-octave hash noise, whole and in 64-row strips, and the readback;
//! 5. the device-local heap sizes through the raw Vulkan handle (`VK_EXT_memory_budget` when present).
//!
//! Run in target-gpu: tools/agent-env.sh E0a gpu -- cargo run --release -p terrane-spikes --features gpu --bin spike-compute
#![allow(unsafe_code)] // step 5 needs the raw Vulkan handle

use std::error::Error;
use std::time::Instant;

type Res<T> = Result<T, Box<dyn Error>>;

fn wait(device: &wgpu::Device) -> Res<()> {
    device.poll(wgpu::PollType::wait_indefinitely())?;
    Ok(())
}

fn storage(device: &wgpu::Device, bytes: u64, extra: wgpu::BufferUsages) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: bytes,
        usage: wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_SRC
            | wgpu::BufferUsages::COPY_DST
            | extra,
        mapped_at_creation: false,
    })
}

fn read_back(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    src: &wgpu::Buffer,
    bytes: u64,
) -> Res<Vec<f32>> {
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("staging"),
        size: bytes,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    enc.copy_buffer_to_buffer(src, 0, &staging, 0, bytes);
    queue.submit([enc.finish()]);
    let slice = staging.slice(..);
    let (tx, rx) = std::sync::mpsc::channel();
    slice.map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    wait(device)?;
    rx.recv()??;
    let view = slice.get_mapped_range()?;
    let out: Vec<f32> = view
        .chunks_exact(4)
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    drop(view);
    staging.unmap();
    Ok(out)
}

fn pipeline(device: &wgpu::Device, src: &str, entry: &str) -> (wgpu::ComputePipeline, f64, f64) {
    let t = Instant::now();
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(src.into()),
    });
    let module_ms = t.elapsed().as_secs_f64() * 1e3;
    let t = Instant::now();
    let p = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: Some(entry),
        compilation_options: Default::default(),
        cache: None,
    });
    (p, module_ms, t.elapsed().as_secs_f64() * 1e3)
}

fn bind(
    device: &wgpu::Device,
    p: &wgpu::ComputePipeline,
    bufs: &[&wgpu::Buffer],
) -> wgpu::BindGroup {
    let entries: Vec<wgpu::BindGroupEntry> = bufs
        .iter()
        .enumerate()
        .map(|(i, b)| wgpu::BindGroupEntry {
            binding: i as u32,
            resource: b.as_entire_binding(),
        })
        .collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &p.get_bind_group_layout(0),
        entries: &entries,
    })
}

fn dispatch(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    p: &wgpu::ComputePipeline,
    bg: &wgpu::BindGroup,
    groups: [u32; 2],
) -> Res<f64> {
    let t = Instant::now();
    let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    {
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
        pass.set_pipeline(p);
        pass.set_bind_group(0, bg, &[]);
        pass.dispatch_workgroups(groups[0], groups[1], 1);
    }
    queue.submit([enc.finish()]);
    wait(device)?;
    Ok(t.elapsed().as_secs_f64() * 1e3)
}

const ROUND_TRIP: &str = r#"
@group(0) @binding(0) var<storage, read> src: array<f32>;
@group(0) @binding(1) var<storage, read_write> dst: array<f32>;
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if (i < arrayLength(&src)) { dst[i] = src[i] * 2.0 + 1.0; }
}
"#;

const HASH: &str = r#"
fn hash3(a: u32, b: u32, c: u32) -> u32 {
    var h = a * 0x9E3779B1u ^ (b + 0x7F4A7C15u) * 0x85EBCA77u ^ (c + 0x165667B1u) * 0xC2B2AE3Du;
    h = (h ^ (h >> 15u)) * 0x2C1B3C6Du;
    h = (h ^ (h >> 12u)) * 0x297A2D39u;
    return h ^ (h >> 15u);
}
fn unit(h: u32) -> f32 { return f32(h >> 8u) * (1.0 / 16777216.0); }
fn vnoise(x: f32, y: f32, s: u32) -> f32 {
    let fx = floor(x); let fy = floor(y);
    let ix = u32(i32(fx)); let iy = u32(i32(fy));
    let tx = x - fx; let ty = y - fy;
    let ux = tx * tx * (3.0 - 2.0 * tx); let uy = ty * ty * (3.0 - 2.0 * ty);
    let a = unit(hash3(ix, iy, s)); let b = unit(hash3(ix + 1u, iy, s));
    let c = unit(hash3(ix, iy + 1u, s)); let d = unit(hash3(ix + 1u, iy + 1u, s));
    return mix(mix(a, b, ux), mix(c, d, ux), uy);
}
"#;

fn noise_src() -> String {
    format!(
        r#"{HASH}
struct P {{ w: u32, h: u32, row0: u32, pad: u32 }}
@group(0) @binding(0) var<storage, read_write> dst: array<f32>;
@group(0) @binding(1) var<storage, read> prm: P;
@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {{
    let x = id.x; let y = id.y + prm.row0;
    if (x >= prm.w || y >= prm.h) {{ return; }}
    var f = 1.0 / 64.0; var a = 1.0; var sum = 0.0;
    for (var o = 0u; o < 8u; o = o + 1u) {{
        sum = sum + a * vnoise(f32(x) * f, f32(y) * f, o);
        f = f * 2.0; a = a * 0.5;
    }}
    dst[y * prm.w + x] = sum;
}}
"#
    )
}

fn big_src(funcs: usize) -> String {
    let mut s = String::from(HASH);
    s.push_str("@group(0) @binding(0) var<storage, read_write> dst: array<f32>;\n");
    for i in 0..funcs {
        s.push_str(&format!(
            "fn k{i}(x: f32, y: f32) -> f32 {{\n    var v = vnoise(x * {}.0, y, {i}u);\n",
            i % 7 + 1
        ));
        for k in 0..12 {
            s.push_str(&format!(
                "    v = v * 0.{k}5 + vnoise(x + v * {k}.0, y - v, {}u) * select(1.0, -1.0, v > 0.5);\n",
                i * 13 + k
            ));
        }
        s.push_str("    return v;\n}\n");
    }
    s.push_str("@compute @workgroup_size(8, 8)\nfn main(@builtin(global_invocation_id) id: vec3<u32>) {\n    let x = f32(id.x); let y = f32(id.y);\n    var acc = 0.0;\n");
    for i in 0..funcs {
        s.push_str(&format!("    acc = acc + k{i}(x, y);\n"));
    }
    s.push_str("    dst[id.y * 64u + id.x] = acc;\n}\n");
    s
}

fn heaps(adapter: &wgpu::Adapter) -> String {
    use ash::vk;
    // SAFETY: the hal adapter is only read (properties queries); nothing is destroyed.
    let Some(hal) = (unsafe { adapter.as_hal::<wgpu::hal::api::Vulkan>() }) else {
        return "heap_query=not possible (adapter is not Vulkan)".into();
    };
    let instance = hal.shared_instance().raw_instance();
    let pd = hal.raw_physical_device();
    // SAFETY: valid instance and physical device handles from wgpu-hal.
    let props = unsafe { instance.get_physical_device_memory_properties(pd) };
    // SAFETY: as above.
    let exts = unsafe { instance.enumerate_device_extension_properties(pd) }.unwrap_or_default();
    let has_budget = exts.iter().any(|e| {
        e.extension_name_as_c_str()
            .map(|n| n == ash::ext::memory_budget::NAME)
            .unwrap_or(false)
    });
    let mut budget = vk::PhysicalDeviceMemoryBudgetPropertiesEXT::default();
    let budgets = if has_budget {
        let mut p2 = vk::PhysicalDeviceMemoryProperties2::default().push_next(&mut budget);
        // SAFETY: Vulkan 1.1 entry point on a valid physical device; the chain lives on the stack.
        unsafe { instance.get_physical_device_memory_properties2(pd, &mut p2) };
        true
    } else {
        false
    };
    let mut out = format!("heap_query=possible VK_EXT_memory_budget={has_budget} heaps=[");
    for (i, h) in props.memory_heaps_as_slice().iter().enumerate() {
        let local = h.flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL);
        out.push_str(&format!(
            " {{#{i} size_mib={} device_local={local}",
            h.size >> 20
        ));
        if budgets {
            out.push_str(&format!(
                " budget_mib={} usage_mib={}",
                budget.heap_budget[i] >> 20,
                budget.heap_usage[i] >> 20
            ));
        }
        out.push('}');
    }
    out.push_str(" ]");
    out
}

fn main() -> Res<()> {
    let t_all = Instant::now();
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::VULKAN;
    let instance = wgpu::Instance::new(desc);
    let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::VULKAN));
    for a in &adapters {
        let i = a.get_info();
        println!(
            "adapter: name={:?} type={:?} backend={:?} driver={:?} driver_info={:?}",
            i.name, i.device_type, i.backend, i.driver, i.driver_info
        );
    }
    let adapter = adapters
        .into_iter()
        .next()
        .ok_or("no Vulkan adapter (set VK_ICD_FILENAMES to lavapipe)")?;
    let l = adapter.limits();
    println!(
        "limits: max_storage_buffer_binding_size={} max_buffer_size={} max_storage_buffers_per_shader_stage={} max_compute_workgroup_size=[{},{},{}] max_compute_invocations_per_workgroup={} max_compute_workgroups_per_dimension={} max_texture_dimension_2d={}",
        l.max_storage_buffer_binding_size,
        l.max_buffer_size,
        l.max_storage_buffers_per_shader_stage,
        l.max_compute_workgroup_size_x,
        l.max_compute_workgroup_size_y,
        l.max_compute_workgroup_size_z,
        l.max_compute_invocations_per_workgroup,
        l.max_compute_workgroups_per_dimension,
        l.max_texture_dimension_2d
    );
    let r32 = adapter.get_texture_format_features(wgpu::TextureFormat::R32Float);
    println!(
        "features: timestamp_query={} r32float_storage={} r32float_filterable={}",
        adapter.features().contains(wgpu::Features::TIMESTAMP_QUERY),
        r32.allowed_usages
            .contains(wgpu::TextureUsages::STORAGE_BINDING),
        r32.flags
            .contains(wgpu::TextureFormatFeatureFlags::FILTERABLE)
    );
    println!("{}", heaps(&adapter));

    let t = Instant::now();
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("spike-compute"),
        required_features: wgpu::Features::empty(),
        required_limits: adapter.limits(),
        ..Default::default()
    }))?;
    println!("device: create_ms={:.1}", t.elapsed().as_secs_f64() * 1e3);

    // 2. storage buffer round trip
    let n = 4096usize;
    let input: Vec<f32> = (0..n).map(|i| i as f32 * 0.5 - 7.0).collect();
    let bytes = (n * 4) as u64;
    let src = storage(&device, bytes, wgpu::BufferUsages::empty());
    let dst = storage(&device, bytes, wgpu::BufferUsages::empty());
    let raw: Vec<u8> = input.iter().flat_map(|v| v.to_le_bytes()).collect();
    queue.write_buffer(&src, 0, &raw);
    let (p, m_ms, p_ms) = pipeline(&device, ROUND_TRIP, "main");
    let bg = bind(&device, &p, &[&src, &dst]);
    let d_ms = dispatch(&device, &queue, &p, &bg, [(n as u32).div_ceil(64), 1])?;
    let out = read_back(&device, &queue, &dst, bytes)?;
    let ok = out
        .iter()
        .zip(&input)
        .all(|(o, i)| o.to_bits() == (i * 2.0 + 1.0).to_bits());
    println!(
        "round_trip: n={n} ok={ok} module_ms={m_ms:.1} pipeline_ms={p_ms:.1} first_dispatch_ms={d_ms:.1}"
    );
    if !ok {
        return Err("storage buffer round trip differs".into());
    }

    // 3. large shaders: `spike-compute [functions ...]` (default 16 64). Each function inlines 13 noise calls.
    let sizes: Vec<usize> = std::env::args()
        .skip(1)
        .filter_map(|a| a.parse().ok())
        .collect();
    let sizes = if sizes.is_empty() {
        vec![16, 64]
    } else {
        sizes
    };
    for funcs in sizes {
        let src_big = big_src(funcs);
        let big_out = storage(&device, 64 * 64 * 4, wgpu::BufferUsages::empty());
        let (pb, m_ms, p_ms) = pipeline(&device, &src_big, "main");
        let bgb = bind(&device, &pb, &[&big_out]);
        let d1 = dispatch(&device, &queue, &pb, &bgb, [8, 8])?;
        let d2 = dispatch(&device, &queue, &pb, &bgb, [8, 8])?;
        println!(
            "large_shader: wgsl_bytes={} wgsl_lines={} functions={funcs} module_ms={m_ms:.1} pipeline_ms={p_ms:.1} first_dispatch_64x64_ms={d1:.1} second_dispatch_ms={d2:.1}",
            src_big.len(),
            src_big.lines().count()
        );
    }

    // 4. 1024 x 1024 noise
    let (w, h) = (1024u32, 1024u32);
    let fbytes = u64::from(w) * u64::from(h) * 4;
    let field = storage(&device, fbytes, wgpu::BufferUsages::empty());
    let (pn, m_ms, p_ms) = pipeline(&device, &noise_src(), "main");
    let prm = |row0: u32| -> wgpu::Buffer {
        let b = storage(&device, 16, wgpu::BufferUsages::empty());
        let words: Vec<u8> = [w, h, row0, 0]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        queue.write_buffer(&b, 0, &words);
        b
    };
    let p0 = prm(0);
    let bgn = bind(&device, &pn, &[&field, &p0]);
    let first = dispatch(&device, &queue, &pn, &bgn, [w / 8, h / 8])?;
    let mut whole = Vec::new();
    for _ in 0..3 {
        whole.push(dispatch(&device, &queue, &pn, &bgn, [w / 8, h / 8])?);
    }
    let mut strips = Vec::new();
    for s in 0..(h / 64) {
        let ps = prm(s * 64);
        let bgs = bind(&device, &pn, &[&field, &ps]);
        strips.push(dispatch(&device, &queue, &pn, &bgs, [w / 8, 64 / 8])?);
    }
    let t = Instant::now();
    let img = read_back(&device, &queue, &field, fbytes)?;
    let rb_ms = t.elapsed().as_secs_f64() * 1e3;
    let finite = img.iter().all(|v| v.is_finite());
    let (mn, mx) = img
        .iter()
        .fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
    let med = |v: &mut Vec<f64>| {
        v.sort_by(|a, b| a.total_cmp(b));
        v[v.len() / 2]
    };
    let strip_max = strips.iter().cloned().fold(0.0, f64::max);
    println!(
        "dispatch_1024: module_ms={m_ms:.1} pipeline_ms={p_ms:.1} first_ms={first:.1} whole_median_ms={:.1} strips64_count={} strip_median_ms={:.1} strip_max_ms={strip_max:.1} readback_4MiB_ms={rb_ms:.1} finite={finite} range=[{mn:.3},{mx:.3}]",
        med(&mut whole),
        strips.len(),
        med(&mut strips.clone())
    );
    println!(
        "total_s={:.1} LP_NUM_THREADS={:?}",
        t_all.elapsed().as_secs_f64(),
        std::env::var("LP_NUM_THREADS").ok()
    );
    Ok(())
}
