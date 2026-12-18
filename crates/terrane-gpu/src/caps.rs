//! The capability record of an adapter (plan 2.10 "Device selection and capability checks").
//!
//! Owner: GP1a. Recorded at start, written to the log and to `terrane gpu info` (as JSON):
//! storage-binding and buffer size limits (the adapter's real values are requested for the
//! device), storage buffers per stage, compute workgroup limits, `max_texture_dimension_2d` and
//! `r32float` storage (recorded only), `TIMESTAMP_QUERY` (optional). The device-local heap size
//! is filled by GP1b (`heap`); until then it is `None`.

use terrane_core::gpu::types::{AdapterKind, GpuCaps};
use terrane_core::gpu::wgsl::WORKGROUP;

/// Kind of a wgpu device type.
pub fn kind_of(t: wgpu::DeviceType) -> AdapterKind {
    match t {
        wgpu::DeviceType::DiscreteGpu => AdapterKind::Discrete,
        wgpu::DeviceType::IntegratedGpu => AdapterKind::Integrated,
        wgpu::DeviceType::VirtualGpu => AdapterKind::Virtual,
        wgpu::DeviceType::Cpu => AdapterKind::Software,
        wgpu::DeviceType::Other => AdapterKind::Other,
    }
}

/// The capability record from the adapter's info, limits and features.
pub fn caps_from(
    info: &wgpu::AdapterInfo,
    limits: &wgpu::Limits,
    features: wgpu::Features,
    r32float_storage: bool,
    allow_software: bool,
) -> GpuCaps {
    GpuCaps {
        adapter_name: info.name.clone(),
        vendor: info.vendor,
        device: info.device,
        kind: kind_of(info.device_type),
        driver: info.driver.clone(),
        driver_info: info.driver_info.clone(),
        max_storage_buffer_binding_size: limits.max_storage_buffer_binding_size,
        max_buffer_size: limits.max_buffer_size,
        max_storage_buffers_per_shader_stage: limits.max_storage_buffers_per_shader_stage,
        max_compute_workgroup_size: [
            limits.max_compute_workgroup_size_x,
            limits.max_compute_workgroup_size_y,
            limits.max_compute_workgroup_size_z,
        ],
        max_compute_invocations_per_workgroup: limits.max_compute_invocations_per_workgroup,
        max_compute_workgroups_per_dimension: limits.max_compute_workgroups_per_dimension,
        max_texture_dimension_2d: limits.max_texture_dimension_2d,
        r32float_storage,
        timestamp_query: features.contains(wgpu::Features::TIMESTAMP_QUERY),
        device_local_heap_bytes: None,
        allow_software,
    }
}

/// The capability record of a wgpu adapter.
pub fn caps_of(adapter: &wgpu::Adapter, allow_software: bool) -> GpuCaps {
    let r32 = adapter.get_texture_format_features(wgpu::TextureFormat::R32Float);
    caps_from(
        &adapter.get_info(),
        &adapter.limits(),
        adapter.features(),
        r32.allowed_usages
            .contains(wgpu::TextureUsages::STORAGE_BINDING),
        allow_software,
    )
}

/// Limits requested for the compute device: the adapter's own values (plan: "the adapter's real
/// values are requested").
pub fn required_limits(adapter: &wgpu::Limits) -> wgpu::Limits {
    adapter.clone()
}

/// Features requested for the compute device: `TIMESTAMP_QUERY` when the adapter has it.
pub fn required_features(adapter: wgpu::Features) -> wgpu::Features {
    adapter & wgpu::Features::TIMESTAMP_QUERY
}

/// What keeps the runtime from using this adapter for kernels (empty = fine): storage buffers per
/// stage below the 8 kernels use (+ none for the runtime, the uniforms are not storage), 8 x 8
/// workgroups not possible, or buffer limits below the portable minimum.
pub fn problems(c: &GpuCaps) -> Vec<String> {
    let mut p = Vec::new();
    if c.max_storage_buffers_per_shader_stage < GpuCaps::MAX_KERNEL_BUFFERS {
        p.push(format!(
            "{} storage buffers per stage, kernels need {}",
            c.max_storage_buffers_per_shader_stage,
            GpuCaps::MAX_KERNEL_BUFFERS
        ));
    }
    let [x, y, _] = c.max_compute_workgroup_size;
    if x < WORKGROUP
        || y < WORKGROUP
        || c.max_compute_invocations_per_workgroup < WORKGROUP * WORKGROUP
    {
        p.push(format!(
            "workgroups of {WORKGROUP} x {WORKGROUP} are not possible ({x} x {y}, {} invocations)",
            c.max_compute_invocations_per_workgroup
        ));
    }
    if c.max_storage_buffer_binding_size < GpuCaps::MIN_BINDING {
        p.push(format!(
            "storage binding limit {} below the portable minimum {}",
            c.max_storage_buffer_binding_size,
            GpuCaps::MIN_BINDING
        ));
    }
    if c.max_buffer_size < GpuCaps::MIN_BUFFER {
        p.push(format!(
            "buffer limit {} below the portable minimum {}",
            c.max_buffer_size,
            GpuCaps::MIN_BUFFER
        ));
    }
    p
}

/// The record as pretty JSON (log, `terrane gpu info`).
pub fn to_json(c: &GpuCaps) -> String {
    // Serialising a plain struct of numbers, strings and enums cannot fail.
    serde_json::to_string_pretty(c).unwrap_or_else(|e| format!("{{\"error\": \"{e}\"}}"))
}

/// A record read back from JSON.
pub fn from_json(s: &str) -> Result<GpuCaps, String> {
    serde_json::from_str(s).map_err(|e| e.to_string())
}

/// One log line: adapter, kind, driver and the main limits.
pub fn summary_line(c: &GpuCaps) -> String {
    format!(
        "gpu: {} ({:?}, {} {}) binding {} MiB, buffer {} MiB, {} storage buffers, timestamps {}",
        c.adapter_name,
        c.kind,
        c.driver,
        c.driver_info,
        c.max_storage_buffer_binding_size >> 20,
        c.max_buffer_size >> 20,
        c.max_storage_buffers_per_shader_stage,
        c.timestamp_query
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(t: wgpu::DeviceType) -> wgpu::AdapterInfo {
        wgpu::AdapterInfo {
            name: "Test Adapter".into(),
            vendor: 0x10de,
            device: 42,
            driver: "drv".into(),
            driver_info: "1.2.3".into(),
            ..wgpu::AdapterInfo::new(t, wgpu::Backend::Vulkan)
        }
    }

    #[test]
    fn kinds_map() {
        assert_eq!(
            kind_of(wgpu::DeviceType::DiscreteGpu),
            AdapterKind::Discrete
        );
        assert_eq!(
            kind_of(wgpu::DeviceType::IntegratedGpu),
            AdapterKind::Integrated
        );
        assert_eq!(kind_of(wgpu::DeviceType::VirtualGpu), AdapterKind::Virtual);
        assert_eq!(kind_of(wgpu::DeviceType::Cpu), AdapterKind::Software);
        assert_eq!(kind_of(wgpu::DeviceType::Other), AdapterKind::Other);
    }

    #[test]
    fn caps_from_copies_limits_and_features() {
        let l = wgpu::Limits {
            max_storage_buffer_binding_size: 1 << 31,
            max_buffer_size: 1 << 32,
            ..wgpu::Limits::default()
        };
        let c = caps_from(
            &info(wgpu::DeviceType::DiscreteGpu),
            &l,
            wgpu::Features::TIMESTAMP_QUERY,
            true,
            false,
        );
        assert_eq!(c.adapter_name, "Test Adapter");
        assert_eq!(c.kind, AdapterKind::Discrete);
        assert_eq!(c.max_storage_buffer_binding_size, 1 << 31);
        assert_eq!(c.max_buffer_size, 1 << 32);
        assert_eq!(
            c.max_storage_buffers_per_shader_stage,
            l.max_storage_buffers_per_shader_stage
        );
        assert_eq!(
            c.max_compute_workgroup_size[0],
            l.max_compute_workgroup_size_x
        );
        assert!(c.timestamp_query && c.r32float_storage && !c.allow_software);
        assert_eq!(c.device_local_heap_bytes, None);
        assert!(problems(&c).is_empty(), "{:?}", problems(&c));
        let c2 = caps_from(
            &info(wgpu::DeviceType::Cpu),
            &l,
            wgpu::Features::empty(),
            false,
            true,
        );
        assert!(!c2.timestamp_query && c2.allow_software && c2.usable());
    }

    #[test]
    fn problems_found() {
        let mut c = GpuCaps::portable("x", AdapterKind::Discrete);
        assert!(problems(&c).is_empty());
        c.max_storage_buffers_per_shader_stage = 4;
        c.max_compute_workgroup_size = [4, 256, 64];
        c.max_storage_buffer_binding_size = 1 << 20;
        c.max_buffer_size = 1 << 20;
        assert_eq!(problems(&c).len(), 4);
    }

    #[test]
    fn requested_limits_and_features() {
        let l = wgpu::Limits {
            max_buffer_size: 12345 * 4,
            ..wgpu::Limits::default()
        };
        assert_eq!(required_limits(&l), l);
        assert_eq!(
            required_features(wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::SHADER_F16),
            wgpu::Features::TIMESTAMP_QUERY
        );
        assert_eq!(
            required_features(wgpu::Features::empty()),
            wgpu::Features::empty()
        );
    }

    #[test]
    fn json_round_trip_and_summary() {
        let c = GpuCaps::portable("Round Trip", AdapterKind::Software);
        let j = to_json(&c);
        assert!(j.contains("\"adapter_name\": \"Round Trip\""));
        assert!(j.contains("\"max_storage_buffer_binding_size\""));
        assert_eq!(from_json(&j), Ok(c.clone()));
        assert!(from_json("{").is_err());
        let s = summary_line(&c);
        assert!(s.contains("Round Trip") && s.contains("128 MiB"));
    }
}
