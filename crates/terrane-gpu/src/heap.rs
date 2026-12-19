//! The sizes of the device-local memory heaps, read through the raw Vulkan handle (plan 2.10
//! "GPU memory budget").
//!
//! Owner: GP1b. wgpu cannot report GPU memory, so the runtime asks Vulkan directly:
//! `vkGetPhysicalDeviceMemoryProperties` for the heaps and, when the device has
//! `VK_EXT_memory_budget`, `vkGetPhysicalDeviceMemoryProperties2` with the budget struct for the
//! driver's per-heap budget and usage. The result is either a [`HeapInfo`] or "unknown" with the
//! reason; nothing here panics (the query runs inside `catch_unwind`). The largest device-local
//! heap goes into `GpuCaps::device_local_heap_bytes` ([`fill_caps`]) and from there into the
//! Auto budget rule (`executor::auto_budget`: 512 MiB when unknown).
#![allow(unsafe_code)] // raw Vulkan queries; every block has a SAFETY comment

use std::panic::{AssertUnwindSafe, catch_unwind};
use terrane_core::gpu::types::GpuCaps;

/// One memory heap of the physical device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Heap {
    pub index: u32,
    /// Size in bytes as Vulkan reports it.
    pub size: u64,
    /// `VK_MEMORY_HEAP_DEVICE_LOCAL_BIT`.
    pub device_local: bool,
    /// The driver's budget for this heap (`VK_EXT_memory_budget`), if known.
    pub budget: Option<u64>,
    /// Bytes in use on this heap by all processes (`VK_EXT_memory_budget`), if known.
    pub usage: Option<u64>,
}

/// The heaps of one physical device.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct HeapInfo {
    pub heaps: Vec<Heap>,
    /// The device has `VK_EXT_memory_budget` (budget and usage are filled).
    pub memory_budget_ext: bool,
}

impl HeapInfo {
    /// The size of the largest device-local heap, `None` when no heap is device-local.
    pub fn largest_device_local(&self) -> Option<u64> {
        self.heaps
            .iter()
            .filter(|h| h.device_local && h.size > 0)
            .map(|h| h.size)
            .max()
    }

    /// Sum of all device-local heap sizes.
    pub fn device_local_total(&self) -> u64 {
        self.heaps
            .iter()
            .filter(|h| h.device_local)
            .fold(0u64, |a, h| a.saturating_add(h.size))
    }
}

/// The result of the heap query: the heaps, or why they are unknown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HeapQuery {
    Known(HeapInfo),
    Unknown(String),
}

impl HeapQuery {
    /// The size of the largest device-local heap; `None` when unknown or when no heap is
    /// device-local.
    pub fn largest_device_local(&self) -> Option<u64> {
        match self {
            HeapQuery::Known(i) => i.largest_device_local(),
            HeapQuery::Unknown(_) => None,
        }
    }

    /// One line for the log and `terrane gpu info`.
    pub fn describe(&self) -> String {
        match self {
            HeapQuery::Unknown(why) => format!("heaps: unknown ({why})"),
            HeapQuery::Known(i) => {
                let mut s = format!(
                    "heaps: {} (VK_EXT_memory_budget {})",
                    i.heaps.len(),
                    if i.memory_budget_ext { "yes" } else { "no" }
                );
                for h in &i.heaps {
                    s.push_str(&format!(
                        "; #{} {} MiB{}",
                        h.index,
                        h.size >> 20,
                        if h.device_local { " device-local" } else { "" }
                    ));
                    if let (Some(b), Some(u)) = (h.budget, h.usage) {
                        s.push_str(&format!(" (budget {} MiB, used {} MiB)", b >> 20, u >> 20));
                    }
                }
                s
            }
        }
    }
}

/// Build a [`HeapInfo`] from raw heap records `(size, device_local)` and optional budget and
/// usage arrays (Vulkan gives 16 entries; only the first `heaps.len()` count). Pure, for tests.
pub fn info_from_raw(heaps: &[(u64, bool)], budget: Option<(&[u64], &[u64])>) -> HeapInfo {
    HeapInfo {
        heaps: heaps
            .iter()
            .enumerate()
            .map(|(i, &(size, device_local))| Heap {
                index: i as u32,
                size,
                device_local,
                budget: budget.and_then(|(b, _)| b.get(i).copied()),
                usage: budget.and_then(|(_, u)| u.get(i).copied()),
            })
            .collect(),
        memory_budget_ext: budget.is_some(),
    }
}

/// Query the heaps of a wgpu adapter through its Vulkan handle. Returns
/// [`HeapQuery::Unknown`] when the adapter is not Vulkan, reports no heaps, or the query panics.
pub fn query(adapter: &wgpu::Adapter) -> HeapQuery {
    catch_unwind(AssertUnwindSafe(|| query_inner(adapter)))
        .unwrap_or_else(|_| HeapQuery::Unknown("the Vulkan heap query panicked".into()))
}

fn query_inner(adapter: &wgpu::Adapter) -> HeapQuery {
    use ash::vk;
    // SAFETY: the hal adapter is only read (property queries); nothing is created or destroyed,
    // and the guard is dropped at the end of this function, before the adapter can go away.
    let Some(hal) = (unsafe { adapter.as_hal::<wgpu::hal::api::Vulkan>() }) else {
        return HeapQuery::Unknown("the adapter is not a Vulkan adapter".into());
    };
    let instance = hal.shared_instance().raw_instance();
    let pd = hal.raw_physical_device();
    // SAFETY: valid instance and physical-device handles from wgpu-hal.
    let props = unsafe { instance.get_physical_device_memory_properties(pd) };
    let raw: Vec<(u64, bool)> = props
        .memory_heaps_as_slice()
        .iter()
        .map(|h| (h.size, h.flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL)))
        .collect();
    if raw.is_empty() {
        return HeapQuery::Unknown("the device reports no memory heaps".into());
    }
    // SAFETY: as above; a failed enumeration counts as "no extension".
    let exts = unsafe { instance.enumerate_device_extension_properties(pd) }.unwrap_or_default();
    let has_budget = exts.iter().any(|e| {
        e.extension_name_as_c_str()
            .map(|n| n == ash::ext::memory_budget::NAME)
            .unwrap_or(false)
    });
    // vkGetPhysicalDeviceMemoryProperties2 is Vulkan 1.1; wgpu needs 1.1 for its Vulkan
    // backend in any case, but check the reported version to be safe.
    let api_1_1 =
        hal.physical_device_capabilities().properties().api_version >= vk::API_VERSION_1_1;
    if has_budget && api_1_1 {
        let mut budget = vk::PhysicalDeviceMemoryBudgetPropertiesEXT::default();
        {
            let mut p2 = vk::PhysicalDeviceMemoryProperties2::default().push_next(&mut budget);
            // SAFETY: Vulkan 1.1 entry point on a valid physical device that supports
            // VK_EXT_memory_budget; the output chain lives on the stack for the call.
            unsafe { instance.get_physical_device_memory_properties2(pd, &mut p2) };
        }
        let b = budget.heap_budget;
        let u = budget.heap_usage;
        HeapQuery::Known(info_from_raw(&raw, Some((&b[..], &u[..]))))
    } else {
        HeapQuery::Known(info_from_raw(&raw, None))
    }
}

/// Put the heap result into the capability record: `device_local_heap_bytes` is the largest
/// device-local heap, `None` when unknown.
pub fn fill_caps(caps: &mut GpuCaps, q: &HeapQuery) {
    caps.device_local_heap_bytes = q.largest_device_local();
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_core::gpu::types::AdapterKind;

    const MIB: u64 = 1 << 20;

    #[test]
    fn largest_and_total_device_local() {
        let i = info_from_raw(
            &[(8192 * MIB, true), (16384 * MIB, false), (256 * MIB, true)],
            None,
        );
        assert_eq!(i.largest_device_local(), Some(8192 * MIB));
        assert_eq!(i.device_local_total(), 8448 * MIB);
        assert!(!i.memory_budget_ext);
        assert_eq!(i.heaps[1].index, 1);
        assert_eq!(i.heaps[0].budget, None);
        let none = info_from_raw(&[(1024, false)], None);
        assert_eq!(none.largest_device_local(), None);
        assert_eq!(HeapInfo::default().largest_device_local(), None);
        assert_eq!(HeapInfo::default().device_local_total(), 0);
        // zero-sized heaps do not count
        assert_eq!(
            info_from_raw(&[(0, true)], None).largest_device_local(),
            None
        );
    }

    #[test]
    fn budget_arrays_fill_per_heap() {
        let b = [100u64, 200, 0, 0];
        let u = [10u64, 20, 0, 0];
        let i = info_from_raw(&[(1000, true), (2000, false)], Some((&b, &u)));
        assert!(i.memory_budget_ext);
        assert_eq!(i.heaps[0].budget, Some(100));
        assert_eq!(i.heaps[1].usage, Some(20));
        // shorter arrays than heaps: missing entries are None
        let i = info_from_raw(&[(1, true), (2, true)], Some((&[5], &[6])));
        assert_eq!(i.heaps[1].budget, None);
    }

    #[test]
    fn query_result_and_description() {
        let k = HeapQuery::Known(info_from_raw(
            &[(2048 * MIB, true)],
            Some((&[1024 * MIB], &[3 * MIB])),
        ));
        assert_eq!(k.largest_device_local(), Some(2048 * MIB));
        let d = k.describe();
        assert!(d.contains("2048 MiB device-local"), "{d}");
        assert!(d.contains("budget 1024 MiB, used 3 MiB"), "{d}");
        assert!(d.contains("VK_EXT_memory_budget yes"), "{d}");
        let u = HeapQuery::Unknown("not Vulkan".into());
        assert_eq!(u.largest_device_local(), None);
        assert_eq!(u.describe(), "heaps: unknown (not Vulkan)");
    }

    #[test]
    fn fill_caps_sets_or_clears_the_heap() {
        let mut c = GpuCaps::portable("x", AdapterKind::Discrete);
        fill_caps(
            &mut c,
            &HeapQuery::Known(info_from_raw(&[(4096 * MIB, true)], None)),
        );
        assert_eq!(c.device_local_heap_bytes, Some(4096 * MIB));
        fill_caps(&mut c, &HeapQuery::Unknown("x".into()));
        assert_eq!(c.device_local_heap_bytes, None);
    }
}
