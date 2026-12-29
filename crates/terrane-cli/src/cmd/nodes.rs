//! `terrane nodes`: the node registry as JSON (plan 5 "CLI"). Owner: E9.
//!
//! The output is one JSON document: `{"count": n, "nodes": [..]}`, nodes sorted by type id, each
//! with its label, category, pack, tags, help, impl version, locality, flags, inputs, outputs,
//! params (kind name and default value) and actions.

use crate::CliError;
use clap::Args;
use serde_json::{Value, json};
use terrane_core::params::{Cond, CondValue, ParamKind, ParamSpec};
use terrane_core::registry::Registry;
use terrane_core::spec::framework::FX_MASK;
use terrane_core::spec::{Locality, NodeSpec, Upsample};

/// Arguments of `terrane nodes`.
#[derive(Args, Debug, Clone, Default)]
pub struct NodesArgs {
    /// Only this type id.
    #[arg(long = "type", value_name = "TYPE_ID")]
    pub type_id: Option<String>,
    /// Only nodes with this tag (for example `convert`).
    #[arg(long)]
    pub tag: Option<String>,
    /// Only nodes of this category.
    #[arg(long)]
    pub category: Option<String>,
    /// One line per node instead of pretty JSON.
    #[arg(long)]
    pub compact: bool,
}

/// Runs `terrane nodes`; returns the JSON text.
pub fn run(a: &NodesArgs, reg: &Registry) -> Result<String, CliError> {
    let v = registry_json(reg, a);
    if a.type_id.is_some() && v["count"] == 0 {
        return Err(CliError::Usage(format!(
            "no node type `{}`",
            a.type_id.as_deref().unwrap_or("")
        )));
    }
    let text = if a.compact {
        serde_json::to_string(&v)
    } else {
        serde_json::to_string_pretty(&v)
    };
    text.map_err(|e| CliError::Failed(e.to_string()))
}

/// The registry (filtered by `a`) as JSON, sorted by type id.
pub fn registry_json(reg: &Registry, a: &NodesArgs) -> Value {
    let mut specs: Vec<&'static NodeSpec> = reg
        .iter()
        .map(|n| n.spec())
        .filter(|s| a.type_id.as_deref().is_none_or(|t| s.type_id == t))
        .filter(|s| a.tag.as_deref().is_none_or(|t| s.has_tag(t)))
        .filter(|s| a.category.as_deref().is_none_or(|c| s.category == c))
        .collect();
    specs.sort_by_key(|s| s.type_id);
    let nodes: Vec<Value> = specs.into_iter().map(spec_json).collect();
    json!({ "count": nodes.len(), "nodes": nodes })
}

/// One node spec as JSON.
pub fn spec_json(s: &NodeSpec) -> Value {
    json!({
        "type_id": s.type_id,
        "label": s.label,
        "category": s.category,
        "pack": s.pack(),
        "help": s.help,
        "tags": s.tags,
        "impl_version": s.impl_version,
        "locality": locality_json(s.locality),
        "maskable": s.maskable,
        "detail": s.detail,
        "primary": s.primary.map(|(i, o)| json!({"input": i, "output": o})),
        "context_inputs": s.context_inputs,
        "cost": {"ns_per_px": s.cost.ns_per_px, "mem_layers": s.cost.mem_layers},
        "inputs": inputs_json(s),
        "outputs": s.outputs.iter().map(|o| json!({
            "id": o.id,
            "label": o.label,
            "kind": format!("{:?}", o.kind),
            "upsample": upsample_name(o.upsample),
        })).collect::<Vec<_>>(),
        "params": s.params.iter().map(param_json).collect::<Vec<_>>(),
        "actions": s.actions.iter().map(|x| json!({
            "id": x.id,
            "label": x.label,
            "help": x.help,
            "inputs_res": x.needs.inputs_res,
            "viewport": x.needs.viewport,
            "out_dir": x.needs.out_dir,
        })).collect::<Vec<_>>(),
    })
}

/// The inputs in the order of the card. A node that can take a mask has the input `fx.mask` of
/// the framework too, marked with `framework`.
fn inputs_json(s: &NodeSpec) -> Vec<Value> {
    let own = s.inputs.iter().map(|i| {
        json!({
            "id": i.id,
            "label": i.label,
            "kind": format!("{:?}", i.kind),
            "required": i.required,
            "variadic": i.variadic,
        })
    });
    let mask = s.maskable.then(|| {
        json!({
            "id": FX_MASK,
            "label": "Mask",
            "kind": "Mask",
            "required": false,
            "variadic": false,
            "framework": true,
        })
    });
    own.chain(mask).collect()
}

/// When a setting shows: `{"is": [setting, value]}`, `is_not`, `greater`, `less`, or `all` and
/// `any` with a list of these.
fn cond_json(c: &Cond) -> Value {
    let value = |v: &CondValue| match v {
        CondValue::Bool(b) => json!(b),
        CondValue::Int(i) => json!(i),
        CondValue::Enum(e) => json!(e),
    };
    let list = |l: &[Cond]| l.iter().map(cond_json).collect::<Vec<_>>();
    match c {
        Cond::Is { param, value: v } => json!({"is": [param, value(v)]}),
        Cond::IsNot { param, value: v } => json!({"is_not": [param, value(v)]}),
        Cond::Greater { param, value } => json!({"greater": [param, value]}),
        Cond::Less { param, value } => json!({"less": [param, value]}),
        Cond::All(l) => json!({"all": list(l)}),
        Cond::Any(l) => json!({"any": list(l)}),
    }
}

/// The locality class as JSON (`{"class": "Global", "base_res": .., ..}` for Global).
pub fn locality_json(l: Locality) -> Value {
    match l {
        Locality::Global {
            base_res,
            default_res,
            max_res,
        } => {
            json!({"class": "Global", "base_res": base_res, "default_res": default_res, "max_res": max_res})
        }
        other => json!({"class": format!("{other:?}")}),
    }
}

/// `Smooth`, `SmoothFromZero`, `Nearest` or `DeltaOf:<input>`.
pub fn upsample_name(u: Upsample) -> String {
    match u {
        Upsample::Smooth => "Smooth".into(),
        Upsample::SmoothFromZero => "SmoothFromZero".into(),
        Upsample::Nearest => "Nearest".into(),
        Upsample::DeltaOf(i) => format!("DeltaOf:{i}"),
    }
}

/// The variant name of a parameter kind (`Float`, `Enum`, `Paint` ...).
pub fn kind_name(k: &ParamKind) -> String {
    let d = format!("{k:?}");
    d.split([' ', '{', '(']).next().unwrap_or("").to_string()
}

/// One parameter as JSON: id, label, group, kind name, default value (the project file form),
/// the range of numbers, the options of enums, and when a setting shows that is not always there.
pub fn param_json(p: &ParamSpec) -> Value {
    let mut v = json!({
        "id": p.id,
        "label": p.label,
        "group": p.group,
        "kind": kind_name(&p.kind),
        "help": p.help,
        "default": serde_json::to_value(p.default_value()).unwrap_or(Value::Null),
    });
    match p.kind {
        ParamKind::Float {
            min,
            max,
            soft_min,
            soft_max,
            unit,
            ..
        } => {
            v["range"] = json!([min, max]);
            v["soft_range"] = json!([soft_min, soft_max]);
            v["unit"] = json!(format!("{unit:?}"));
        }
        ParamKind::Int { min, max, .. } => v["range"] = json!([min, max]),
        ParamKind::Enum { options, .. } => {
            v["options"] = options.iter().map(|(id, _)| json!(id)).collect();
        }
        _ => {}
    }
    if let Some(c) = &p.visible_when {
        v["visible_when"] = cond_json(c);
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trial() -> Registry {
        let mut r = Registry::new();
        terrane_pack_trial::register(&mut r);
        r
    }

    #[test]
    fn output_parses_as_json_and_lists_every_node() {
        let reg = trial();
        let text = run(&NodesArgs::default(), &reg).unwrap();
        let v: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["count"], reg.len());
        let nodes = v["nodes"].as_array().unwrap();
        assert_eq!(nodes.len(), 32);
        let ids: Vec<&str> = nodes
            .iter()
            .map(|n| n["type_id"].as_str().unwrap())
            .collect();
        let mut sorted = ids.clone();
        sorted.sort();
        assert_eq!(ids, sorted);
        let compact = run(
            &NodesArgs {
                compact: true,
                ..NodesArgs::default()
            },
            &reg,
        )
        .unwrap();
        assert_eq!(compact.lines().count(), 1);
        assert_eq!(serde_json::from_str::<Value>(&compact).unwrap(), v);
    }

    #[test]
    fn empty_registry_is_valid_json() {
        let v: Value =
            serde_json::from_str(&run(&NodesArgs::default(), &Registry::new()).unwrap()).unwrap();
        assert_eq!(v, json!({"count": 0, "nodes": []}));
    }

    #[test]
    fn filters_and_fields() {
        let reg = trial();
        let one = registry_json(
            &reg,
            &NodesArgs {
                type_id: Some("trial.thermal".into()),
                ..NodesArgs::default()
            },
        );
        assert_eq!(one["count"], 1);
        let t = &one["nodes"][0];
        assert_eq!(t["locality"]["class"], "Global");
        assert_eq!(t["pack"], "trial");
        assert!(
            t["outputs"]
                .as_array()
                .unwrap()
                .iter()
                .any(|o| o["id"] == "deposit")
        );
        let conv = registry_json(
            &reg,
            &NodesArgs {
                tag: Some("convert".into()),
                ..NodesArgs::default()
            },
        );
        assert_eq!(conv["count"], 1);
        assert_eq!(conv["nodes"][0]["type_id"], "trial.convert_color");
        let actions = registry_json(
            &reg,
            &NodesArgs {
                type_id: Some("trial.actions".into()),
                ..NodesArgs::default()
            },
        );
        assert_eq!(actions["nodes"][0]["actions"].as_array().unwrap().len(), 7);
        assert!(
            run(
                &NodesArgs {
                    type_id: Some("nope.nope".into()),
                    ..NodesArgs::default()
                },
                &reg
            )
            .is_err()
        );
        let none = registry_json(
            &reg,
            &NodesArgs {
                category: Some("no-such-category".into()),
                ..NodesArgs::default()
            },
        );
        assert_eq!(none["count"], 0);
    }

    #[test]
    fn every_param_kind_has_a_name_and_a_default() {
        let reg = trial();
        let v = registry_json(&reg, &NodesArgs::default());
        let mut kinds = std::collections::BTreeSet::new();
        for n in v["nodes"].as_array().unwrap() {
            for p in n["params"].as_array().unwrap() {
                let k = p["kind"].as_str().unwrap();
                assert!(
                    !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric()),
                    "{k}"
                );
                kinds.insert(k.to_string());
                assert!(p.get("default").is_some());
            }
        }
        // the fixture nodes cover every ParamKind (21)
        assert!(kinds.len() >= 21, "{kinds:?}");
    }

    #[test]
    fn a_maskable_node_has_the_mask_input_and_a_hidden_setting_says_when_it_shows() {
        let reg = trial();
        for spec in reg.iter().map(|n| n.spec()) {
            let v = spec_json(spec);
            let inputs = v["inputs"].as_array().unwrap();
            let masks = inputs.iter().filter(|i| i["id"] == "fx.mask").count();
            assert_eq!(masks, usize::from(spec.maskable), "{}", spec.type_id);
            for (p, json) in spec.params.iter().zip(v["params"].as_array().unwrap()) {
                let has = json.get("visible_when").is_some();
                assert_eq!(has, p.visible_when.is_some(), "{}.{}", spec.type_id, p.id);
            }
        }
        const PARTS: &[Cond] = &[
            Cond::Is {
                param: "mode",
                value: CondValue::Enum("tiles"),
            },
            Cond::Greater {
                param: "count",
                value: 2.0,
            },
        ];
        assert_eq!(
            cond_json(&Cond::All(PARTS)),
            json!({"all": [{"is": ["mode", "tiles"]}, {"greater": ["count", 2.0]}]})
        );
    }

    #[test]
    fn small_helpers() {
        assert_eq!(upsample_name(Upsample::DeltaOf("height")), "DeltaOf:height");
        assert_eq!(upsample_name(Upsample::Smooth), "Smooth");
        assert_eq!(upsample_name(Upsample::Nearest), "Nearest");
        assert_eq!(
            locality_json(Locality::Pointwise),
            json!({"class": "Pointwise"})
        );
        assert_eq!(kind_name(&ParamKind::Seed), "Seed");
        assert_eq!(kind_name(&ParamKind::Bool { default: true }), "Bool");
        assert_eq!(
            kind_name(&ParamKind::Int {
                min: 0,
                max: 1,
                default: 0
            }),
            "Int"
        );
        let p = ParamSpec::new(
            "e",
            "E",
            ParamKind::Enum {
                options: &[("a", "A"), ("b", "B")],
                default: "b",
            },
        );
        let j = param_json(&p);
        assert_eq!(j["options"], json!(["a", "b"]));
        assert_eq!(j["kind"], "Enum");
    }
}
