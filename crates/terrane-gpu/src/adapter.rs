//! Adapter list, ranking and choice (plan 2.10 "Device selection and capability checks").
//!
//! Owner: GP1a. Vulkan only. Order: discrete, integrated, virtual, other, then software. A
//! software adapter (lavapipe) is never chosen unless software is allowed
//! (`TERRANE_GPU_ALLOW_SOFTWARE=1`, `--gpu-allow-software`), even when an override names it.
//! Override by name (case-insensitive substring) or by index in the enumeration order
//! (`TERRANE_GPU_ADAPTER`, `--gpu-adapter`, Settings > Performance > GPU).

use crate::caps::kind_of;
use serde::{Deserialize, Serialize};
use std::fmt;
use terrane_core::gpu::types::AdapterKind;

/// Variable that overrides the adapter: a name (substring) or an index.
pub const ADAPTER_ENV: &str = "TERRANE_GPU_ADAPTER";
/// Variable that allows a software adapter (`1`, `true`, `yes`).
pub const ALLOW_SOFTWARE_ENV: &str = "TERRANE_GPU_ALLOW_SOFTWARE";

/// An adapter override.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AdapterSelector {
    /// Index in the enumeration order (as `terrane gpu info` lists it).
    Index(usize),
    /// Case-insensitive substring of the adapter name.
    Name(String),
}

impl AdapterSelector {
    /// A number is an index, anything else a name; empty text is no override.
    pub fn parse(s: &str) -> Option<AdapterSelector> {
        let t = s.trim();
        if t.is_empty() {
            return None;
        }
        Some(match t.parse::<usize>() {
            Ok(i) => AdapterSelector::Index(i),
            Err(_) => AdapterSelector::Name(t.to_string()),
        })
    }
}

/// How to choose the adapter.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterChoice {
    pub selector: Option<AdapterSelector>,
    /// A software adapter may be used.
    pub allow_software: bool,
}

impl AdapterChoice {
    /// The choice from `TERRANE_GPU_ADAPTER` and `TERRANE_GPU_ALLOW_SOFTWARE`.
    pub fn from_env() -> Self {
        Self::from_values(
            std::env::var(ADAPTER_ENV).ok().as_deref(),
            std::env::var(ALLOW_SOFTWARE_ENV).ok().as_deref(),
        )
    }

    /// The choice from the two variable values (testable form of [`AdapterChoice::from_env`]).
    pub fn from_values(adapter: Option<&str>, allow_software: Option<&str>) -> Self {
        Self {
            selector: adapter.and_then(AdapterSelector::parse),
            allow_software: terrane_core::gpu::types::parse_strict(allow_software),
        }
    }

    /// The same choice with software allowed (tests, `--gpu-allow-software`).
    pub fn software_allowed(mut self) -> Self {
        self.allow_software = true;
        self
    }

    /// The same choice with an override.
    pub fn with_selector(mut self, s: AdapterSelector) -> Self {
        self.selector = Some(s);
        self
    }
}

/// One enumerated adapter.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterEntry {
    /// Position in the enumeration order.
    pub index: usize,
    pub name: String,
    pub kind: AdapterKind,
    pub vendor: u32,
    pub device: u32,
    pub driver: String,
    pub driver_info: String,
}

impl AdapterEntry {
    /// The entry of a wgpu adapter info at `index`.
    pub fn from_info(index: usize, i: &wgpu::AdapterInfo) -> Self {
        Self {
            index,
            name: i.name.clone(),
            kind: kind_of(i.device_type),
            vendor: i.vendor,
            device: i.device,
            driver: i.driver.clone(),
            driver_info: i.driver_info.clone(),
        }
    }
}

/// Rank of an adapter kind; lower is preferred.
pub fn rank(kind: AdapterKind) -> u8 {
    match kind {
        AdapterKind::Discrete => 0,
        AdapterKind::Integrated => 1,
        AdapterKind::Virtual => 2,
        AdapterKind::Other => 3,
        AdapterKind::Software => 4,
    }
}

/// Positions of `entries` in preference order: by [`rank`], then by enumeration index.
pub fn ranked(entries: &[AdapterEntry]) -> Vec<usize> {
    let mut idx: Vec<usize> = (0..entries.len()).collect();
    idx.sort_by_key(|&i| (rank(entries[i].kind), entries[i].index));
    idx
}

/// Why no adapter was chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NoAdapter {
    /// No Vulkan adapter at all.
    NoVulkan,
    /// Only software adapters, and software is not allowed.
    OnlySoftware,
    /// The override matches no usable adapter.
    NoMatch(String),
}

impl fmt::Display for NoAdapter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NoAdapter::NoVulkan => f.write_str("no Vulkan adapter"),
            NoAdapter::OnlySoftware => f.write_str(
                "only software Vulkan adapters (set TERRANE_GPU_ALLOW_SOFTWARE=1 to use one)",
            ),
            NoAdapter::NoMatch(s) => write!(f, "no usable adapter matches `{s}`"),
        }
    }
}

/// Choose an adapter: the position in `entries` of the chosen one.
pub fn pick(entries: &[AdapterEntry], choice: &AdapterChoice) -> Result<usize, NoAdapter> {
    if entries.is_empty() {
        return Err(NoAdapter::NoVulkan);
    }
    let usable = |e: &AdapterEntry| e.kind != AdapterKind::Software || choice.allow_software;
    let order = ranked(entries);
    match &choice.selector {
        None => order
            .into_iter()
            .find(|&i| usable(&entries[i]))
            .ok_or(NoAdapter::OnlySoftware),
        Some(AdapterSelector::Index(n)) => entries
            .iter()
            .position(|e| e.index == *n && usable(e))
            .ok_or_else(|| NoAdapter::NoMatch(n.to_string())),
        Some(AdapterSelector::Name(s)) => {
            let needle = s.to_lowercase();
            order
                .into_iter()
                .find(|&i| usable(&entries[i]) && entries[i].name.to_lowercase().contains(&needle))
                .ok_or_else(|| NoAdapter::NoMatch(s.clone()))
        }
    }
}

/// A wgpu instance with the Vulkan backend only.
pub fn instance() -> wgpu::Instance {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::VULKAN;
    wgpu::Instance::new(desc)
}

/// Every Vulkan adapter of `instance` with its entry, in enumeration order.
pub fn enumerate(instance: &wgpu::Instance) -> Vec<(wgpu::Adapter, AdapterEntry)> {
    pollster::block_on(instance.enumerate_adapters(wgpu::Backends::VULKAN))
        .into_iter()
        .filter(|a| a.get_info().backend == wgpu::Backend::Vulkan)
        .enumerate()
        .map(|(i, a)| {
            let e = AdapterEntry::from_info(i, &a.get_info());
            (a, e)
        })
        .collect()
}

/// The Vulkan adapters of this machine (for `terrane gpu info`). Opens no device.
pub fn list_adapters() -> Vec<AdapterEntry> {
    enumerate(&instance()).into_iter().map(|(_, e)| e).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(index: usize, name: &str, kind: AdapterKind) -> AdapterEntry {
        AdapterEntry {
            index,
            name: name.into(),
            kind,
            vendor: 0,
            device: 0,
            driver: String::new(),
            driver_info: String::new(),
        }
    }

    fn machine() -> Vec<AdapterEntry> {
        vec![
            e(0, "llvmpipe (LLVM 20)", AdapterKind::Software),
            e(1, "Intel UHD 770", AdapterKind::Integrated),
            e(2, "Big Discrete 9000", AdapterKind::Discrete),
            e(3, "Virtio GPU", AdapterKind::Virtual),
            e(4, "Odd One", AdapterKind::Other),
        ]
    }

    #[test]
    fn selector_parse() {
        assert_eq!(AdapterSelector::parse(""), None);
        assert_eq!(AdapterSelector::parse("  "), None);
        assert_eq!(
            AdapterSelector::parse(" 2 "),
            Some(AdapterSelector::Index(2))
        );
        assert_eq!(
            AdapterSelector::parse("Intel"),
            Some(AdapterSelector::Name("Intel".into()))
        );
        assert_eq!(
            AdapterSelector::parse("-1"),
            Some(AdapterSelector::Name("-1".into()))
        );
    }

    #[test]
    fn choice_from_values() {
        let c = AdapterChoice::from_values(Some("1"), Some("yes"));
        assert_eq!(c.selector, Some(AdapterSelector::Index(1)));
        assert!(c.allow_software);
        let c = AdapterChoice::from_values(None, Some("0"));
        assert_eq!(c, AdapterChoice::default());
        let c = AdapterChoice::default()
            .software_allowed()
            .with_selector(AdapterSelector::Name("x".into()));
        assert!(c.allow_software);
        assert!(c.selector.is_some());
    }

    #[test]
    fn ranking_order() {
        let m = machine();
        let order: Vec<usize> = ranked(&m).into_iter().map(|i| m[i].index).collect();
        assert_eq!(order, vec![2, 1, 3, 4, 0]);
        assert!(rank(AdapterKind::Discrete) < rank(AdapterKind::Integrated));
        assert!(rank(AdapterKind::Virtual) < rank(AdapterKind::Software));
        // ties keep the enumeration order
        let two = vec![
            e(0, "a", AdapterKind::Discrete),
            e(1, "b", AdapterKind::Discrete),
        ];
        assert_eq!(ranked(&two), vec![0, 1]);
    }

    #[test]
    fn pick_prefers_hardware_and_honours_overrides() {
        let m = machine();
        let auto = AdapterChoice::default();
        assert_eq!(pick(&m, &auto), Ok(2));
        let by_name = AdapterChoice::default().with_selector(AdapterSelector::Name("intel".into()));
        assert_eq!(pick(&m, &by_name), Ok(1));
        let by_index = AdapterChoice::default().with_selector(AdapterSelector::Index(3));
        assert_eq!(pick(&m, &by_index), Ok(3));
        let missing = AdapterChoice::default().with_selector(AdapterSelector::Index(9));
        assert_eq!(pick(&m, &missing), Err(NoAdapter::NoMatch("9".into())));
        // software only when allowed, even by name
        let sw = AdapterChoice::default().with_selector(AdapterSelector::Name("llvmpipe".into()));
        assert!(matches!(pick(&m, &sw), Err(NoAdapter::NoMatch(_))));
        assert_eq!(pick(&m, &sw.software_allowed()), Ok(0));
    }

    #[test]
    fn pick_on_software_only_and_empty_machines() {
        let sw = vec![e(0, "llvmpipe", AdapterKind::Software)];
        assert_eq!(
            pick(&sw, &AdapterChoice::default()),
            Err(NoAdapter::OnlySoftware)
        );
        assert_eq!(
            pick(&sw, &AdapterChoice::default().software_allowed()),
            Ok(0)
        );
        assert_eq!(
            pick(&[], &AdapterChoice::default()),
            Err(NoAdapter::NoVulkan)
        );
        assert_eq!(
            pick(&[], &AdapterChoice::default().software_allowed()),
            Err(NoAdapter::NoVulkan)
        );
        for r in [
            NoAdapter::NoVulkan,
            NoAdapter::OnlySoftware,
            NoAdapter::NoMatch("x".into()),
        ] {
            assert!(!r.to_string().is_empty());
        }
    }

    #[test]
    fn entry_from_info() {
        let info = wgpu::AdapterInfo {
            name: "n".into(),
            vendor: 7,
            device: 9,
            driver: "d".into(),
            driver_info: "di".into(),
            ..wgpu::AdapterInfo::new(wgpu::DeviceType::Cpu, wgpu::Backend::Vulkan)
        };
        let en = AdapterEntry::from_info(3, &info);
        assert_eq!(en.index, 3);
        assert_eq!(en.kind, AdapterKind::Software);
        assert_eq!((en.vendor, en.device), (7, 9));
        assert_eq!(en.driver_info, "di");
    }
}
