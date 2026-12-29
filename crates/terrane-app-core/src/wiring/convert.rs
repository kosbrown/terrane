//! The Convert node between two ports of different kinds.

use terrane_core::data::{Connect, PortKind};
use terrane_core::registry::Registry;
use terrane_core::spec::NodeSpec;

/// The tag of the node inserted between ports of different kinds.
pub const CONVERT_TAG: &str = "convert";

/// The Convert node chosen for a pair of kinds: its type and the ports used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConvertPick {
    pub type_id: &'static str,
    pub label: &'static str,
    pub input: &'static str,
    pub output: &'static str,
}

/// How an output kind reaches an input kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    /// Same kind.
    Direct,
    /// Mask or height into a scalar.
    Implicit,
    /// Through a node tagged `convert`.
    Convert(ConvertPick),
    /// No node converts this pair.
    Impossible,
}

/// The node tagged `convert` that takes `from` and gives `to`, found by tag (plan 2.2). A node
/// whose ports match exactly wins over one that needs an implicit conversion; ties go to the
/// smallest type id. Nodes with another required input are not used.
pub fn find_convert(reg: &Registry, from: PortKind, to: PortKind) -> Option<ConvertPick> {
    let mut best: Option<(u8, ConvertPick)> = None;
    let mut specs: Vec<&'static NodeSpec> = reg.by_tag(CONVERT_TAG).map(|n| n.spec()).collect();
    specs.sort_by_key(|s| s.type_id);
    for s in specs {
        for i in s.inputs {
            let ci = from.connect_to(i.kind);
            if ci == Connect::NeedsConvert {
                continue;
            }
            if s.inputs.iter().any(|o| o.required && o.id != i.id) {
                continue;
            }
            for o in s.outputs {
                let co = o.kind.connect_to(to);
                if co == Connect::NeedsConvert {
                    continue;
                }
                let score = u8::from(ci == Connect::Direct) + u8::from(co == Connect::Direct);
                let pick = ConvertPick {
                    type_id: s.type_id,
                    label: s.label,
                    input: i.id,
                    output: o.id,
                };
                if best.is_none_or(|(b, _)| score > b) {
                    best = Some((score, pick));
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

/// How `from` reaches `to` with the installed nodes.
pub fn link(reg: &Registry, from: PortKind, to: PortKind) -> Link {
    match from.connect_to(to) {
        Connect::Direct => Link::Direct,
        Connect::Implicit => Link::Implicit,
        Connect::NeedsConvert => match find_convert(reg, from, to) {
            Some(p) => Link::Convert(p),
            None => Link::Impossible,
        },
    }
}

/// The word of a port kind (tooltips, labels, messages).
pub fn kind_word(kind: PortKind) -> &'static str {
    match kind {
        PortKind::Height => "Height",
        PortKind::Mask => "Mask",
        PortKind::Scalar => "Scalar",
        PortKind::Vector2 => "Vector",
        PortKind::Color => "Color",
        PortKind::Path => "Path",
        PortKind::Points => "Points",
        PortKind::Masks => "Mask set",
    }
}
