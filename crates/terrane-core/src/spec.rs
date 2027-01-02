//! NodeSpec: the static description of a node type (plan 2.3).
//!
//! Owner: E0b.

use crate::data::PortKind;
use crate::params::{ParamKind, ParamSpec};

/// Names the framework adds to nodes (plan 2.4, 2.5). A node never declares them itself; the
/// evaluator (`eval::mask_blend`, `eval::global`) and the graph check know them. Frozen with the
/// contract (E1b, request of E1).
pub mod framework {
    /// Mask input port of every `maskable` node (kind Mask; a Scalar connects implicitly).
    pub const FX_MASK: &str = "fx.mask";
    /// Mask-blend strength parameter of every `maskable` node (0..1, default 1).
    pub const FX_STRENGTH: &str = "fx.strength";
    /// Preview simulation resolution of a Global node (per node, set by the app).
    pub const FX_PREVIEW_SIM_RES: &str = "fx.preview_sim_res";
    /// Simulation resolution S of a Global node (an ordinary `Int` param the node may declare).
    pub const SIM_RES: &str = "sim_res";
    /// Prefix of the Output-adjust group's parameters (HL18, `eval::adjust`).
    pub const FX_ADJUST_PREFIX: &str = "fx.adjust.";
}

/// An input port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub kind: PortKind,
    pub required: bool,
    /// Accepts any number of connections, in slot order.
    pub variadic: bool,
    /// What a second wire means ([`Combine`]).
    pub combine: Combine,
}

/// What a second wire on an input that takes one wire means. The receiving node says it, because
/// the same data can mean "more ground" on one input and "the measured value" on another. The app
/// adds the node that does it (`terrane-app-core::wiring::combine`); evaluation does not read this.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Combine {
    /// The usual meaning of the kind ([`InputSpec::combine_rule`]). Allowed only where the kind
    /// has one: a mask, a color, a mask set, a path, points, and a height that is required or is
    /// the primary input.
    Auto,
    /// Two grounds: both shapes show, and two versions of one ground do not count twice.
    Ground,
    /// Depths of loose material lie on each other.
    Add,
    /// The higher value holds.
    Max,
    /// Masks: "here too", the larger value.
    Union,
    /// Masks where 1 means open or bright: the smaller value, so each dark place stays.
    Overlap,
    /// Two pictures: half of each.
    Mix,
    /// The `operation` setting of this node, once more.
    Same,
    /// Two mask sets in one.
    Collect,
    /// This node has room for more wires itself.
    Own,
    /// The new wire replaces the old one; the user can ask for a combination.
    Choose,
    /// One wire only: no combination has a meaning, or no node makes it.
    One,
}

impl InputSpec {
    /// A required, single input.
    pub const fn new(id: &'static str, label: &'static str, kind: PortKind) -> Self {
        Self {
            id,
            label,
            kind,
            required: true,
            variadic: false,
            combine: Combine::Auto,
        }
    }
    /// Say what a second wire means.
    pub const fn combine(mut self, combine: Combine) -> Self {
        self.combine = combine;
        self
    }
    pub const fn optional(mut self) -> Self {
        self.required = false;
        self
    }
    pub const fn variadic(mut self) -> Self {
        self.variadic = true;
        self.required = false;
        self
    }

    /// What a second wire means, with [`Combine::Auto`] resolved; `primary` says that this is the
    /// primary input of its node. `None`: the kind does not say it, so the input must name a rule.
    pub fn combine_rule(&self, primary: bool) -> Option<Combine> {
        Some(match (self.combine, self.kind) {
            (Combine::Auto, PortKind::Mask) => Combine::Union,
            (Combine::Auto, PortKind::Color) => Combine::Mix,
            (Combine::Auto, PortKind::Masks) => Combine::Collect,
            // no node joins two path sets or two point sets yet
            (Combine::Auto, PortKind::Path | PortKind::Points) => Combine::One,
            (Combine::Auto, PortKind::Height) if self.required || primary => Combine::Ground,
            (Combine::Auto, PortKind::Height | PortKind::Scalar | PortKind::Vector2) => {
                return None;
            }
            (rule, _) => rule,
        })
    }
}

/// How an output computed at a coarse resolution is brought up to the request (plan 2.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Upsample {
    /// Catmull-Rom bicubic up, area average down.
    Smooth,
    /// `Smooth`, but never below 0: for a height, depth or amount that cannot be negative. The
    /// smooth filter goes a little below 0 beside a hard edge.
    SmoothFromZero,
    /// Residual transfer: `out_hi = in_hi + up(out_lo - down(in_hi))` with the named input.
    DeltaOf(&'static str),
    /// Nearest neighbour (id maps).
    Nearest,
}

/// An output port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutputSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub kind: PortKind,
    pub upsample: Upsample,
}

impl OutputSpec {
    /// An output with `Upsample::Smooth`.
    pub const fn new(id: &'static str, label: &'static str, kind: PortKind) -> Self {
        Self {
            id,
            label,
            kind,
            upsample: Upsample::Smooth,
        }
    }
    pub const fn upsample(mut self, u: Upsample) -> Self {
        self.upsample = u;
        self
    }
}

/// What an action needs from the app before it runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ActionNeeds {
    /// Evaluated inputs at this resolution (pixels across the world), if any.
    pub inputs_res: Option<u32>,
    /// The viewport sun and camera.
    pub viewport: bool,
    /// An output folder chosen by the user.
    pub out_dir: bool,
}

impl ActionNeeds {
    pub const NOTHING: ActionNeeds = ActionNeeds {
        inputs_res: None,
        viewport: false,
        out_dir: false,
    };
}

/// A node-specific command (for example "Use viewport sun", "Expand").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActionSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub help: &'static str,
    pub needs: ActionNeeds,
}

/// Locality class (plan 2.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Locality {
    /// Output pixel depends on the same world point of the inputs.
    Pointwise,
    /// Bounded neighbourhood declared by `halo_m`.
    Halo,
    /// Input regions declared by `input_regions`.
    Pull,
    /// `prepare` once at the simulation resolution, then `eval` per region.
    Global {
        base_res: u32,
        default_res: u32,
        max_res: u32,
    },
    /// Outputs are Paths only.
    Vector,
}

/// Cost hints; replaced by measured values in Q1b.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NodeCost {
    pub ns_per_px: f32,
    /// Scratch layers of the padded region the node allocates.
    pub mem_layers: u8,
}

impl NodeCost {
    pub const DEFAULT: NodeCost = NodeCost {
        ns_per_px: 20.0,
        mem_layers: 0,
    };
}

/// The static description of a node type.
#[derive(Clone, Copy, Debug)]
pub struct NodeSpec {
    /// `"pack.name"`; never changes.
    pub type_id: &'static str,
    pub label: &'static str,
    pub category: &'static str,
    pub help: &'static str,
    /// Roles the app looks up: `"convert"`, `"paint-mask"`, `"output"`, `"combine"` (the output
    /// holds the data of each input of its kind).
    pub tags: &'static [&'static str],
    /// Raised on any change of the node's result.
    pub impl_version: u32,
    pub inputs: &'static [InputSpec],
    pub outputs: &'static [OutputSpec],
    pub params: &'static [ParamSpec],
    pub actions: &'static [ActionSpec],
    pub locality: Locality,
    /// The framework blends the result with the primary input by a mask (plan 2.4 step 6).
    pub maskable: bool,
    /// `(input, output)` pair used for bypass and mask blend.
    pub primary: Option<(&'static str, &'static str)>,
    /// Inputs read as whole-world coarse fields (`ctx.coarse`).
    pub context_inputs: &'static [&'static str],
    pub cost: NodeCost,
    /// Adds detail below the request resolution (exempt from resolution coherence).
    pub detail: bool,
    /// The node offers the Output-adjust group on its first height output (HL18,
    /// `eval::adjust`). On by default; volume-rule nodes turn it off.
    pub output_adjust: bool,
    /// Global nodes: `prepare` always reads its inputs directly on the grid of S. Off (the
    /// default), a request finer than S gives it box-filtered inputs of a 2x supersample, so a
    /// preview and a build prepare from slightly different numbers. A node that places things
    /// turns it on: its places then stay where they are (contract change log, row 22).
    pub plain_prepare: bool,
    /// Global nodes: the tile phase reads `ctx.parent`, so a request finer than S also runs each
    /// level below it. Off (the default), only the level of the request runs, and a call of
    /// `ctx.parent` fails the step.
    pub reads_parent: bool,
    /// The node can give other bits in tiles than in one piece. Off for all nodes now. A build
    /// with such a node before a simulation does not make the inputs of its simulations in tiles
    /// (`eval/context.rs`).
    pub whole_context: bool,
    /// Maps that a mask set output can have, for the memory plan. The node says the real number
    /// only when it runs.
    pub mask_maps: u16,
    /// Scratch layers of `prepare`, counted as [`NodeCost::mem_layers`]. 0: the same number.
    pub prepare_layers: u16,
    /// Layers of one channel in the state of `prepare`, for the memory plan. 0: as many as all
    /// outputs of the node have.
    pub state_layers: u16,
}

/// The usual [`NodeSpec::mask_maps`]: the snow, sand and ice nodes write one to three.
pub const MASK_SET_MAPS: u16 = 3;

impl NodeSpec {
    /// Layers of all maps of the mask set outputs.
    pub fn all_mask_maps(&self) -> u32 {
        let sets = self.outputs.iter().filter(|o| o.kind == PortKind::Masks);
        sets.map(|_| u32::from(self.mask_maps)).sum()
    }

    /// A spec with no ports, params, tags or actions; Pointwise; not maskable.
    pub const fn new(type_id: &'static str, label: &'static str, category: &'static str) -> Self {
        Self {
            type_id,
            label,
            category,
            help: "",
            tags: &[],
            impl_version: 1,
            inputs: &[],
            outputs: &[],
            params: &[],
            actions: &[],
            locality: Locality::Pointwise,
            maskable: false,
            primary: None,
            context_inputs: &[],
            cost: NodeCost::DEFAULT,
            detail: false,
            output_adjust: true,
            plain_prepare: false,
            reads_parent: false,
            whole_context: false,
            mask_maps: MASK_SET_MAPS,
            prepare_layers: 0,
            state_layers: 0,
        }
    }

    pub fn input(&self, id: &str) -> Option<&InputSpec> {
        self.inputs.iter().find(|i| i.id == id)
    }

    pub fn output(&self, id: &str) -> Option<&OutputSpec> {
        self.outputs.iter().find(|o| o.id == id)
    }

    pub fn param(&self, id: &str) -> Option<&ParamSpec> {
        self.params.iter().find(|p| p.id == id)
    }

    /// The kind of a framework input of this node (`fx.mask` on a `maskable` node), if `port`
    /// is one. The graph check accepts a wire into such a port (plan 2.4 step 6).
    pub fn framework_input(&self, port: &str) -> Option<PortKind> {
        (self.maskable && port == framework::FX_MASK).then_some(PortKind::Mask)
    }

    pub fn action(&self, id: &str) -> Option<&ActionSpec> {
        self.actions.iter().find(|a| a.id == id)
    }

    pub fn has_tag(&self, tag: &str) -> bool {
        self.tags.contains(&tag)
    }

    /// The pack part of `type_id` (before the first dot).
    pub fn pack(&self) -> &'static str {
        self.type_id.split('.').next().unwrap_or("")
    }

    /// Check the spec against the contract. Returns every problem found.
    pub fn validate(&self) -> Result<(), Vec<String>> {
        let mut e = Vec::new();
        let id_ok = |s: &str| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        };
        match self.type_id.split_once('.') {
            Some((a, b)) if id_ok(a) && id_ok(b) => {}
            _ => e.push(format!(
                "type_id `{}` is not `pack.name` (a-z, 0-9, _)",
                self.type_id
            )),
        }
        if self.label.is_empty() {
            e.push("empty label".into());
        }
        if self.impl_version == 0 {
            e.push("impl_version starts at 1".into());
        }
        if self.outputs.is_empty() {
            e.push("no outputs".into());
        }
        dupes(self.inputs.iter().map(|i| i.id), "input", &mut e);
        dupes(self.outputs.iter().map(|o| o.id), "output", &mut e);
        dupes(self.params.iter().map(|p| p.id), "param", &mut e);
        dupes(self.actions.iter().map(|a| a.id), "action", &mut e);
        for o in self.outputs {
            if let Upsample::DeltaOf(i) = o.upsample {
                match self.input(i) {
                    Some(inp)
                        if inp.kind.field_kind().is_some() && o.kind.field_kind().is_some() => {}
                    _ => e.push(format!(
                        "output `{}`: DeltaOf(`{i}`) needs a field input and a field output",
                        o.id
                    )),
                }
            }
            if matches!(self.locality, Locality::Vector) && o.kind != PortKind::Path {
                e.push(format!("Vector node output `{}` is not a Path", o.id));
            }
        }
        if let Some((i, o)) = self.primary {
            match (self.input(i), self.output(o)) {
                (Some(a), Some(b)) if a.kind == b.kind => {}
                _ => e.push(format!(
                    "primary (`{i}`, `{o}`) must name an input and an output of the same kind"
                )),
            }
        }
        if self.maskable && self.primary.is_none() {
            e.push("maskable needs a primary pair".into());
        }
        for c in self.context_inputs {
            if self.input(c).is_none() {
                e.push(format!("context input `{c}` is not an input"));
            }
        }
        if let Locality::Global {
            base_res,
            default_res,
            max_res,
        } = self.locality
            && !(base_res > 0 && base_res <= default_res && default_res <= max_res)
        {
            e.push("Global resolutions must satisfy 0 < base_res <= default_res <= max_res".into());
        }
        if self.reads_parent && !matches!(self.locality, Locality::Global { .. }) {
            e.push("reads_parent is only for a Global node".into());
        }
        for p in self.params {
            if let ParamKind::LayerList { inputs, .. } = p.kind {
                for i in inputs {
                    if !self.input(i).is_some_and(|s| s.variadic) {
                        e.push(format!(
                            "LayerList `{}` names `{i}`, which is not a variadic input",
                            p.id
                        ));
                    }
                }
            }
            if let ParamKind::Float {
                min,
                max,
                default,
                soft_min,
                soft_max,
                ..
            } = p.kind
                && !(min <= soft_min
                    && soft_min <= soft_max
                    && soft_max <= max
                    && min <= default
                    && default <= max)
            {
                e.push(format!(
                    "float `{}`: needs min <= soft_min <= soft_max <= max and default in range",
                    p.id
                ));
            }
            if let ParamKind::Int { min, max, default } = p.kind
                && !(min <= default && default <= max)
            {
                e.push(format!("int `{}`: default out of range", p.id));
            }
            if let ParamKind::Enum { options, default } = p.kind
                && !options.iter().any(|(id, _)| *id == default)
            {
                e.push(format!(
                    "enum `{}`: default `{default}` is not an option",
                    p.id
                ));
            }
        }
        if e.is_empty() { Ok(()) } else { Err(e) }
    }
}

fn dupes<'a>(ids: impl Iterator<Item = &'a str>, what: &str, e: &mut Vec<String>) {
    let mut seen = std::collections::BTreeSet::new();
    for id in ids {
        if !seen.insert(id) {
            e.push(format!("duplicate {what} `{id}`"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INS: &[InputSpec] = &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("layers", "Layers", PortKind::Height).variadic(),
        InputSpec::new("mask", "Mask", PortKind::Mask).optional(),
    ];
    const OUTS: &[OutputSpec] =
        &[OutputSpec::new("height", "Height", PortKind::Height)
            .upsample(Upsample::DeltaOf("height"))];
    const ITEM: &[ParamSpec] = &[];
    const PARAMS: &[ParamSpec] = &[ParamSpec::new(
        "stack",
        "Stack",
        ParamKind::LayerList {
            item: ITEM,
            inputs: &["layers"],
        },
    )];
    const ACTIONS: &[ActionSpec] = &[ActionSpec {
        id: "go",
        label: "Go",
        help: "",
        needs: ActionNeeds::NOTHING,
    }];
    const GOOD: NodeSpec = NodeSpec {
        tags: &["convert"],
        inputs: INS,
        outputs: OUTS,
        params: PARAMS,
        actions: ACTIONS,
        maskable: true,
        primary: Some(("height", "height")),
        context_inputs: &["height"],
        ..NodeSpec::new("trial.sample", "Sample", "landform")
    };

    #[test]
    fn good_spec_validates_and_looks_up() {
        assert_eq!(GOOD.validate(), Ok(()));
        assert!(GOOD.input("mask").is_some_and(|i| !i.required));
        assert!(GOOD.input("layers").is_some_and(|i| i.variadic));
        assert!(GOOD.output("height").is_some());
        assert!(GOOD.param("stack").is_some());
        assert!(GOOD.action("go").is_some());
        assert!(GOOD.has_tag("convert"));
        assert!(!GOOD.has_tag("output"));
        assert_eq!(GOOD.pack(), "trial");
        assert_eq!(GOOD.cost, NodeCost::DEFAULT);
    }

    #[test]
    fn bad_specs_are_reported() {
        let bad_id = NodeSpec {
            outputs: OUTS,
            inputs: INS,
            ..NodeSpec::new("Trial-X", "X", "c")
        };
        assert!(bad_id.validate().is_err());
        let no_out = NodeSpec::new("a.b", "B", "c");
        assert!(
            no_out
                .validate()
                .unwrap_err()
                .iter()
                .any(|m| m.contains("no outputs"))
        );
        let vector = NodeSpec {
            locality: Locality::Vector,
            ..GOOD
        };
        assert!(vector.validate().is_err());
        let global = NodeSpec {
            locality: Locality::Global {
                base_res: 512,
                default_res: 256,
                max_res: 8192,
            },
            ..GOOD
        };
        assert!(global.validate().is_err());
        let parent = NodeSpec {
            reads_parent: true,
            ..GOOD
        };
        assert!(parent.validate().is_err());
        let mask_np = NodeSpec {
            primary: None,
            ..GOOD
        };
        assert!(mask_np.validate().is_err());
        const DUP: &[InputSpec] = &[
            InputSpec::new("a", "A", PortKind::Mask),
            InputSpec::new("a", "A", PortKind::Mask),
        ];
        let dup = NodeSpec {
            inputs: DUP,
            maskable: false,
            primary: None,
            context_inputs: &[],
            params: &[],
            ..GOOD
        };
        assert!(
            dup.validate()
                .unwrap_err()
                .iter()
                .any(|m| m.contains("duplicate input"))
        );
        const BADF: &[ParamSpec] = &[ParamSpec::float("f", "F", 0.0, 1.0, 2.0)];
        assert!(
            NodeSpec {
                params: BADF,
                ..GOOD
            }
            .validate()
            .is_err()
        );
        const BADE: &[ParamSpec] = &[ParamSpec::new(
            "e",
            "E",
            ParamKind::Enum {
                options: &[("a", "A")],
                default: "b",
            },
        )];
        assert!(
            NodeSpec {
                params: BADE,
                ..GOOD
            }
            .validate()
            .is_err()
        );
        const BADI: &[ParamSpec] = &[ParamSpec::new(
            "i",
            "I",
            ParamKind::Int {
                min: 0,
                max: 1,
                default: 5,
            },
        )];
        assert!(
            NodeSpec {
                params: BADI,
                ..GOOD
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    fn framework_names_match_the_evaluator() {
        assert_eq!(framework::FX_MASK, crate::eval::mask_blend::MASK_PORT);
        assert_eq!(
            framework::FX_STRENGTH,
            crate::eval::mask_blend::STRENGTH_PARAM
        );
        assert_eq!(framework::SIM_RES, crate::eval::global::SIM_RES_PARAM);
        assert_eq!(
            framework::FX_ADJUST_PREFIX,
            crate::eval::adjust::ADJUST_PREFIX
        );
        assert_eq!(
            framework::FX_PREVIEW_SIM_RES,
            crate::eval::global::PREVIEW_SIM_RES_PARAM
        );
        assert_eq!(GOOD.framework_input("fx.mask"), Some(PortKind::Mask));
        assert_eq!(GOOD.framework_input("mask"), None);
        let plain = NodeSpec {
            maskable: false,
            ..GOOD
        };
        assert_eq!(plain.framework_input("fx.mask"), None);
    }
}
