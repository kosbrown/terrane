//! GpuRegistry: `type_id` -> kernel, with the stale-kernel check (plan 2.10).
//!
//! Owner: GP0. `terrane_gpu_kernels::attach(reg: &mut GpuRegistry)` calls [`GpuRegistry::attach`]
//! once per kernel. A kernel whose `for_impl_version` differs from the node's `impl_version` is
//! not attached ("stale kernel"): the node runs on the CPU and [`GpuRegistry::stale`] reports it
//! (a warning in the quick CI tier, a failure in the full tier).

use crate::gpu::types::GpuKernel;
use crate::registry::Registry;
use crate::spec::NodeSpec;
use std::collections::BTreeMap;
use std::fmt;
use thiserror::Error;

/// A kernel written for another `impl_version` of its node.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StaleKernel {
    pub type_id: &'static str,
    pub kernel_version: u32,
    pub for_impl_version: u32,
    pub node_impl_version: u32,
}

impl fmt::Display for StaleKernel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "stale kernel `{}` (kernel version {}): written for impl_version {}, the node has {}",
            self.type_id, self.kernel_version, self.for_impl_version, self.node_impl_version
        )
    }
}

/// Why a kernel was not attached.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum AttachError {
    #[error("{0}")]
    Stale(StaleKernel),
    #[error("kernel `{0}` has no node of that type_id")]
    UnknownNode(String),
    #[error("kernel `{0}` is attached twice")]
    Duplicate(String),
    #[error("kernel `{type_id}` lists output `{output}` that the node does not have")]
    UnknownOutput { type_id: String, output: String },
    #[error("invalid kernel spec: {}", .0.join("; "))]
    InvalidSpec(Vec<String>),
}

/// The side registry of GPU kernels. Packs never see it.
#[derive(Default)]
pub struct GpuRegistry {
    /// Node specs by type_id; `None` when the registry was made without node information
    /// (then [`GpuRegistry::check_nodes`] must run before use).
    nodes: Option<BTreeMap<&'static str, &'static NodeSpec>>,
    kernels: BTreeMap<&'static str, &'static dyn GpuKernel>,
    stale: Vec<StaleKernel>,
    problems: Vec<String>,
}

impl GpuRegistry {
    /// An empty registry without node information: every valid kernel is attached; call
    /// [`GpuRegistry::check_nodes`] once the node registry exists.
    pub fn new() -> Self {
        Self::default()
    }

    /// An empty registry that checks kernels against these node specs as they are attached.
    pub fn with_specs(specs: impl IntoIterator<Item = &'static NodeSpec>) -> Self {
        let nodes = specs.into_iter().map(|s| (s.type_id, s)).collect();
        Self {
            nodes: Some(nodes),
            ..Self::default()
        }
    }

    /// An empty registry that checks kernels against the nodes of `reg`.
    pub fn for_nodes(reg: &Registry) -> Self {
        Self::with_specs(reg.iter().map(|n| n.spec()))
    }

    /// Check a kernel against a node spec: stale version and outputs.
    fn check_against(k: &'static dyn GpuKernel, node: &NodeSpec) -> Result<(), AttachError> {
        let ks = k.spec();
        if ks.for_impl_version != node.impl_version {
            return Err(AttachError::Stale(StaleKernel {
                type_id: ks.type_id,
                kernel_version: ks.kernel_version,
                for_impl_version: ks.for_impl_version,
                node_impl_version: node.impl_version,
            }));
        }
        for o in ks.outputs {
            if node.output(o.id).is_none() {
                return Err(AttachError::UnknownOutput {
                    type_id: ks.type_id.to_string(),
                    output: o.id.to_string(),
                });
            }
        }
        Ok(())
    }

    /// Attach a kernel or say why not. A stale kernel is also recorded in [`GpuRegistry::stale`].
    pub fn try_attach(&mut self, k: &'static dyn GpuKernel) -> Result<(), AttachError> {
        let ks = k.spec();
        let p = ks.problems();
        if !p.is_empty() {
            return Err(AttachError::InvalidSpec(p));
        }
        if self.kernels.contains_key(ks.type_id) {
            return Err(AttachError::Duplicate(ks.type_id.to_string()));
        }
        if let Some(nodes) = &self.nodes {
            let node = nodes
                .get(ks.type_id)
                .ok_or_else(|| AttachError::UnknownNode(ks.type_id.to_string()))?;
            if let Err(e) = Self::check_against(k, node) {
                if let AttachError::Stale(s) = &e {
                    self.stale.push(s.clone());
                }
                return Err(e);
            }
        }
        self.kernels.insert(ks.type_id, k);
        Ok(())
    }

    /// Attach a kernel; problems are collected in [`GpuRegistry::problems`] (the kernel crate's
    /// `attach` cannot return errors).
    pub fn attach(&mut self, k: &'static dyn GpuKernel) {
        if let Err(e) = self.try_attach(k) {
            self.problems.push(e.to_string());
        }
    }

    /// Check every attached kernel against the nodes of `reg` and detach the ones that do not
    /// match (stale, unknown node, unknown output). Returns the stale kernels found by this call.
    /// From now on attach checks against `reg` directly.
    pub fn check_nodes(&mut self, reg: &Registry) -> Vec<StaleKernel> {
        let nodes: BTreeMap<&'static str, &'static NodeSpec> =
            reg.iter().map(|n| (n.spec().type_id, n.spec())).collect();
        let mut found = Vec::new();
        let ids: Vec<&'static str> = self.kernels.keys().copied().collect();
        for id in ids {
            let Some(k) = self.kernels.get(id).copied() else {
                continue;
            };
            let r = match nodes.get(id) {
                Some(n) => Self::check_against(k, n),
                None => Err(AttachError::UnknownNode(id.to_string())),
            };
            if let Err(e) = r {
                self.kernels.remove(id);
                if let AttachError::Stale(s) = &e {
                    found.push(s.clone());
                    self.stale.push(s.clone());
                }
                self.problems.push(e.to_string());
            }
        }
        self.nodes = Some(nodes);
        found
    }

    /// The attached kernel of a node.
    pub fn lookup(&self, type_id: &str) -> Option<&'static dyn GpuKernel> {
        self.kernels.get(type_id).copied()
    }

    /// True if a stale kernel was refused for this node.
    pub fn is_stale(&self, type_id: &str) -> bool {
        self.stale.iter().any(|s| s.type_id == type_id)
    }

    /// Kernels refused as stale.
    pub fn stale(&self) -> &[StaleKernel] {
        &self.stale
    }

    /// Every refusal as text (stale ones included).
    pub fn problems(&self) -> &[String] {
        &self.problems
    }

    /// Attached kernels in `type_id` order.
    pub fn iter(&self) -> impl Iterator<Item = &'static dyn GpuKernel> + '_ {
        self.kernels.values().copied()
    }

    pub fn len(&self) -> usize {
        self.kernels.len()
    }

    pub fn is_empty(&self) -> bool {
        self.kernels.is_empty()
    }
}

impl fmt::Debug for GpuRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GpuRegistry")
            .field("kernels", &self.kernels.keys().collect::<Vec<_>>())
            .field("stale", &self.stale)
            .field("problems", &self.problems)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ctx::EvalCtx;
    use crate::data::PortKind;
    use crate::error::NodeError;
    use crate::gpu::types::{GpuCtx, GpuError, GpuKernelSpec, GpuOutput, GpuTol, TolScale};
    use crate::node::Node;
    use crate::spec::OutputSpec;

    static NODE: NodeSpec = NodeSpec {
        impl_version: 3,
        outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
        ..NodeSpec::new("test.node", "Node", "test")
    };
    static OUT_H: &[GpuOutput] = &[GpuOutput {
        id: "height",
        scale: TolScale::HeightRange,
        tol: GpuTol::SMOOTH,
    }];
    static OUT_X: &[GpuOutput] = &[GpuOutput {
        id: "other",
        scale: TolScale::One,
        tol: GpuTol::SMOOTH,
    }];
    static GOOD: GpuKernelSpec = GpuKernelSpec {
        outputs: OUT_H,
        ..GpuKernelSpec::new("test.node", 3, 1)
    };
    static STALE: GpuKernelSpec = GpuKernelSpec {
        outputs: OUT_H,
        ..GpuKernelSpec::new("test.node", 2, 1)
    };
    static WRONG_OUT: GpuKernelSpec = GpuKernelSpec {
        outputs: OUT_X,
        ..GpuKernelSpec::new("test.node", 3, 1)
    };
    static UNKNOWN: GpuKernelSpec = GpuKernelSpec {
        outputs: OUT_H,
        ..GpuKernelSpec::new("test.none", 1, 1)
    };
    static INVALID: GpuKernelSpec = GpuKernelSpec::new("test.node", 3, 1); // no outputs

    struct K(&'static GpuKernelSpec);
    impl GpuKernel for K {
        fn spec(&self) -> &'static GpuKernelSpec {
            self.0
        }
        fn eval(&self, _c: &mut EvalCtx, _g: &mut dyn GpuCtx) -> Result<(), GpuError> {
            Ok(())
        }
    }
    static K_GOOD: K = K(&GOOD);
    static K_STALE: K = K(&STALE);
    static K_WRONG: K = K(&WRONG_OUT);
    static K_UNKNOWN: K = K(&UNKNOWN);
    static K_INVALID: K = K(&INVALID);

    struct N;
    impl Node for N {
        fn spec(&self) -> &'static NodeSpec {
            &NODE
        }
        fn eval(&self, _c: &mut EvalCtx) -> Result<(), NodeError> {
            Ok(())
        }
    }

    #[test]
    fn attach_checks_against_specs() {
        let mut r = GpuRegistry::with_specs([&NODE]);
        assert!(r.try_attach(&K_GOOD).is_ok());
        assert!(r.lookup("test.node").is_some());
        assert_eq!(
            r.try_attach(&K_GOOD),
            Err(AttachError::Duplicate("test.node".into()))
        );
        assert_eq!(r.len(), 1);
        assert!(!r.is_empty());
        assert_eq!(r.iter().count(), 1);
    }

    #[test]
    fn stale_kernel_is_not_attached_and_reported() {
        let mut r = GpuRegistry::with_specs([&NODE]);
        r.attach(&K_STALE);
        assert!(r.lookup("test.node").is_none());
        assert!(r.is_stale("test.node"));
        assert_eq!(
            r.stale(),
            &[StaleKernel {
                type_id: "test.node",
                kernel_version: 1,
                for_impl_version: 2,
                node_impl_version: 3
            }]
        );
        assert_eq!(r.problems().len(), 1);
        assert!(r.problems()[0].contains("stale kernel `test.node`"));
    }

    #[test]
    fn unknown_node_output_and_invalid_spec_are_refused() {
        let mut r = GpuRegistry::with_specs([&NODE]);
        assert!(matches!(
            r.try_attach(&K_WRONG),
            Err(AttachError::UnknownOutput { .. })
        ));
        assert!(matches!(
            r.try_attach(&K_UNKNOWN),
            Err(AttachError::UnknownNode(_))
        ));
        assert!(matches!(
            r.try_attach(&K_INVALID),
            Err(AttachError::InvalidSpec(_))
        ));
        assert!(r.is_empty());
        assert!(r.stale().is_empty());
    }

    #[test]
    fn check_nodes_after_attach_detaches_stale() {
        let mut nodes = Registry::new();
        nodes.add(N);
        let mut r = GpuRegistry::new();
        r.attach(&K_STALE);
        r.attach(&K_UNKNOWN);
        assert_eq!(r.len(), 2, "no node info yet: attached");
        let found = r.check_nodes(&nodes);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].node_impl_version, 3);
        assert!(r.is_empty());
        assert_eq!(r.problems().len(), 2);
        // later attaches are checked against the nodes
        assert!(r.try_attach(&K_GOOD).is_ok());
        let mut r2 = GpuRegistry::for_nodes(&nodes);
        assert!(r2.try_attach(&K_STALE).is_err());
        assert!(r2.try_attach(&K_GOOD).is_ok());
        assert!(format!("{r2:?}").contains("test.node"));
    }
}
