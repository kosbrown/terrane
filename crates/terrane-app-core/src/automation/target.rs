//! Target resolution through the ui-kit `HitRegistry` (plan 2.8: the same in both test tiers).

use egui::{Pos2, Vec2};
use terrane_ui_kit::hit::{HitEntry, HitRegistry};

use super::script::Target;

/// Why a target did not resolve.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unresolved(pub String);

impl std::fmt::Display for Unresolved {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// The entry a target names (`None` for `pos` and pane points, which are not entries).
pub fn find_entry<'a>(
    reg: &'a HitRegistry,
    target: &Target,
) -> Result<Option<&'a HitEntry>, Unresolved> {
    match target {
        Target::Label {
            label,
            role,
            pane,
            index,
            ..
        } => {
            let pane_rect = match pane {
                Some(p) => Some(
                    reg.pane(p)
                        .ok_or_else(|| Unresolved(format!("no pane {p:?}")))?
                        .rect,
                ),
                None => None,
            };
            let matches: Vec<&HitEntry> = reg
                .all_by_label(label)
                .into_iter()
                .filter(|e| role.as_deref().is_none_or(|r| e.role.name() == r))
                .filter(|e| pane_rect.is_none_or(|r| r.contains(e.center())))
                .collect();
            let found = match index {
                Some(i) => matches.get(*i).copied(),
                None => matches.last().copied(),
            };
            match found {
                Some(e) => Ok(Some(e)),
                None => Err(Unresolved(describe_missing(reg, target, matches.len()))),
            }
        }
        Target::Node { node, port, .. } => {
            let e = match port {
                Some(p) => reg.port(*node, p),
                None => reg.node(*node),
            };
            e.map(Some).ok_or_else(|| {
                Unresolved(match port {
                    Some(p) => format!("no port {p:?} of node {node}"),
                    None => format!("no node {node} on screen"),
                })
            })
        }
        Target::Pane { pane, .. } => reg
            .pane(pane)
            .map(Some)
            .ok_or_else(|| Unresolved(format!("no pane {pane:?}"))),
        Target::Pos(_) => Ok(None),
    }
}

/// The screen point (in points) a target names.
pub fn resolve(reg: &HitRegistry, target: &Target) -> Result<Pos2, Unresolved> {
    let entry = find_entry(reg, target)?;
    Ok(match (target, entry) {
        (Target::Pos(p), _) => *p,
        (Target::Pane { uv, .. }, Some(e)) => e.point_at(*uv),
        (Target::Label { uv, .. } | Target::Node { uv, .. }, Some(e)) => {
            e.point_at(uv.unwrap_or(Vec2::splat(0.5)))
        }
        (_, None) => return Err(Unresolved("target without a rectangle".into())),
    })
}

fn describe_missing(reg: &HitRegistry, target: &Target, n: usize) -> String {
    let Target::Label { label, .. } = target else {
        return "not found".into();
    };
    if n > 0 {
        return format!("label {label:?}: only {n} match(es)");
    }
    let mut near: Vec<&str> = reg
        .entries()
        .iter()
        .map(|e| e.label.as_str())
        .filter(|l| {
            !l.is_empty() && (l.to_lowercase().contains(&label.to_lowercase()) || label.contains(l))
        })
        .collect();
    near.sort_unstable();
    near.dedup();
    near.truncate(5);
    if near.is_empty() {
        format!("no entry labelled {label:?} on screen")
    } else {
        format!(
            "no entry labelled {label:?} on screen (similar: {})",
            near.join(", ")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Rect, pos2, vec2};
    use terrane_ui_kit::hit::HitRole;

    fn reg() -> HitRegistry {
        let r = |x: f32, y: f32| Rect::from_min_size(pos2(x, y), vec2(40.0, 24.0));
        HitRegistry::from_entries(vec![
            HitEntry::new(
                "editor",
                HitRole::Pane,
                Rect::from_min_size(pos2(0.0, 100.0), vec2(400.0, 200.0)),
            )
            .with_pane("editor"),
            HitEntry::new("Save", HitRole::Button, r(0.0, 0.0)),
            HitEntry::new("Save", HitRole::MenuItem, r(100.0, 0.0)),
            HitEntry::new("Save", HitRole::Button, r(10.0, 120.0)),
            HitEntry::new("Noise", HitRole::Node, r(200.0, 150.0)).with_node(3),
            HitEntry::new("out", HitRole::Port, r(240.0, 150.0))
                .with_node(3)
                .with_port("out"),
        ])
    }

    fn label(l: &str) -> Target {
        with(l, None, None, None, None)
    }

    fn with(
        l: &str,
        role: Option<&str>,
        pane: Option<&str>,
        index: Option<usize>,
        uv: Option<Vec2>,
    ) -> Target {
        Target::Label {
            label: l.into(),
            role: role.map(str::to_string),
            pane: pane.map(str::to_string),
            index,
            uv,
        }
    }

    #[test]
    fn labels_resolve_topmost_by_default_and_narrow_by_role_pane_index() {
        let r = reg();
        assert_eq!(resolve(&r, &label("Save")).unwrap(), pos2(30.0, 132.0));
        let by_role = with("Save", Some("menu_item"), None, None, None);
        assert_eq!(resolve(&r, &by_role).unwrap(), pos2(120.0, 12.0));
        let first = with("Save", None, None, Some(0), None);
        assert_eq!(resolve(&r, &first).unwrap(), pos2(20.0, 12.0));
        let in_pane = with("Save", None, Some("editor"), Some(0), Some(vec2(0.0, 0.0)));
        assert_eq!(resolve(&r, &in_pane).unwrap(), pos2(10.0, 120.0));
        let e = resolve(&r, &with("Save", None, None, Some(5), None)).unwrap_err();
        assert!(e.0.contains("only 3"), "{e}");
        let e = resolve(&r, &label("Sav")).unwrap_err();
        assert!(e.0.contains("similar: Save"), "{e}");
        let e = resolve(&r, &label("Quit")).unwrap_err();
        assert_eq!(e.to_string(), "no entry labelled \"Quit\" on screen");
        let bad_pane = with("Save", None, Some("nowhere"), None, None);
        assert!(resolve(&r, &bad_pane).is_err());
    }

    #[test]
    fn nodes_ports_panes_and_positions() {
        let r = reg();
        let node = |port: Option<&str>| Target::Node {
            node: 3,
            port: port.map(str::to_string),
            uv: None,
        };
        assert_eq!(resolve(&r, &node(None)).unwrap(), pos2(220.0, 162.0));
        assert_eq!(resolve(&r, &node(Some("out"))).unwrap(), pos2(260.0, 162.0));
        assert!(
            resolve(&r, &node(Some("in")))
                .unwrap_err()
                .0
                .contains("port")
        );
        assert!(
            resolve(
                &r,
                &Target::Node {
                    node: 9,
                    port: None,
                    uv: None
                }
            )
            .is_err()
        );
        let pane = Target::Pane {
            pane: "editor".into(),
            uv: vec2(0.25, 0.5),
        };
        assert_eq!(resolve(&r, &pane).unwrap(), pos2(100.0, 200.0));
        assert!(
            resolve(
                &r,
                &Target::Pane {
                    pane: "viewport".into(),
                    uv: vec2(0.5, 0.5)
                }
            )
            .is_err()
        );
        assert_eq!(
            resolve(&r, &Target::Pos(pos2(5.0, 6.0))).unwrap(),
            pos2(5.0, 6.0)
        );
        assert!(
            find_entry(&r, &Target::Pos(pos2(5.0, 6.0)))
                .unwrap()
                .is_none()
        );
    }
}
