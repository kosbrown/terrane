//! The colour library model, without drawing: the catalog (user palettes first, then the
//! built-in library), filters (search text, tag chips, Find Similar), the palettes in use, new
//! palette ids and the edits that apply a palette to a node.

use std::collections::BTreeSet;

use terrane_app_core::edits::{Edit, Transaction};
use terrane_color::{Gradient, Library, Palette, PaletteSource};
use terrane_core::graph::{GraphDoc as Graph, NodeId};
use terrane_core::params::{GradientStop, GradientValue, ParamKind, ParamValue};
use terrane_core::registry::Registry;

/// How many palettes Find Similar lists (the palette itself first).
pub const SIMILAR_COUNT: usize = 24;

/// A tag chip: its label and the tags it matches (any of them).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chip {
    pub label: &'static str,
    pub tags: &'static [&'static str],
}

/// The chips above the list (the first, All, matches everything; Mine matches user palettes).
pub const CHIPS: [Chip; 8] = [
    Chip {
        label: "All",
        tags: &[],
    },
    Chip {
        label: "Alpine",
        tags: &["alpine", "mountain", "glacier"],
    },
    Chip {
        label: "Arid",
        tags: &["desert", "dry", "sand"],
    },
    Chip {
        label: "Cold",
        tags: &["cold", "ice", "snow", "polar"],
    },
    Chip {
        label: "Coast",
        tags: &["coast", "water", "wetland"],
    },
    Chip {
        label: "Rock",
        tags: &["rock", "rocky", "volcanic", "canyon"],
    },
    Chip {
        label: "Green",
        tags: &["green", "forest", "vegetation", "grassland"],
    },
    Chip {
        label: "Mine",
        tags: &[],
    },
];

/// Index of the Mine chip.
pub const MINE: usize = 7;

/// True for palettes the user made (pasted, edited, extracted, from a node action).
pub fn is_user(p: &Palette) -> bool {
    matches!(p.source, PaletteSource::User | PaletteSource::Extracted)
}

/// User palettes first (in the order given), then the built-in palettes whose ids are not
/// taken by a user palette.
#[derive(Clone, Debug, Default)]
pub struct Catalog {
    lib: Library,
    user: usize,
    /// Bumped on every rebuild (cache key of the filtered list).
    pub generation: u64,
}

impl Catalog {
    /// A catalog of `user` palettes over `builtin`. Palettes that fail to add (a bad id) are
    /// skipped.
    pub fn new(user: &[Palette], builtin: &Library) -> Self {
        let mut lib = Library::new();
        for p in user {
            let _ = lib.add(p.clone());
        }
        let user = lib.len();
        for p in builtin.palettes() {
            if lib.get(&p.id).is_none() {
                let _ = lib.add(p.clone());
            }
        }
        Self {
            lib,
            user,
            generation: 0,
        }
    }

    /// Replace the user palettes, keeping the built-in ones.
    pub fn set_user(&mut self, user: &[Palette], builtin: &Library) {
        let generation = self.generation + 1;
        *self = Self::new(user, builtin);
        self.generation = generation;
    }

    /// The combined library.
    pub fn library(&self) -> &Library {
        &self.lib
    }

    /// Number of palettes.
    pub fn len(&self) -> usize {
        self.lib.len()
    }

    /// True when empty.
    pub fn is_empty(&self) -> bool {
        self.lib.is_empty()
    }

    /// Number of user palettes (they come first).
    pub fn user_count(&self) -> usize {
        self.user
    }

    /// True when the palette at `i` is a user palette.
    pub fn is_user_index(&self, i: usize) -> bool {
        i < self.user
    }

    /// Palette by index.
    pub fn get(&self, i: usize) -> Option<&Palette> {
        self.lib.palettes().get(i)
    }

    /// Palette by id.
    pub fn by_id(&self, id: &str) -> Option<&Palette> {
        self.lib.get(id)
    }

    /// Index of an id.
    pub fn index_of(&self, id: &str) -> Option<usize> {
        self.lib.index_of(id)
    }
}

/// What the list shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Filter {
    pub query: String,
    /// Index into [`CHIPS`].
    pub chip: usize,
    /// Find Similar: the id the list is sorted by.
    pub similar_to: Option<String>,
}

impl Filter {
    /// The indices of the palettes shown, in list order.
    pub fn apply(&self, cat: &Catalog) -> Vec<usize> {
        if let Some(id) = &self.similar_to {
            return cat
                .library()
                .similar_to_id(id, SIMILAR_COUNT)
                .map(|v| v.into_iter().map(|(i, _)| i).collect())
                .unwrap_or_default();
        }
        let hits = cat.library().search(&self.query, &[]);
        let chip = CHIPS.get(self.chip).copied().unwrap_or(CHIPS[0]);
        if self.chip == MINE {
            return hits.into_iter().filter(|&i| cat.is_user_index(i)).collect();
        }
        if chip.tags.is_empty() {
            return hits;
        }
        hits.into_iter()
            .filter(|&i| {
                cat.get(i)
                    .is_some_and(|p| chip.tags.iter().any(|t| p.has_tag(t)))
            })
            .collect()
    }
}

/// The palette ids that nodes of `graph` name in a PaletteRef parameter.
pub fn palettes_in_use(graph: &Graph) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for n in graph.nodes.values() {
        for v in n.params.iter() {
            if let (_, ParamValue::PaletteRef(Some(id))) = v {
                out.insert(id.clone());
            }
        }
    }
    out
}

/// A short id fragment of a name: lower case letters and digits, words joined by `-`.
pub fn slug(name: &str) -> String {
    let mut s = String::new();
    let mut dash = false;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            if dash && !s.is_empty() {
                s.push('-');
            }
            s.push(c.to_ascii_lowercase());
            dash = false;
        } else {
            dash = true;
        }
        if s.len() >= 48 {
            break;
        }
    }
    if s.is_empty() {
        s.push_str("palette");
    }
    s
}

/// A new user palette id for `name` that `taken` does not hold: `user.<slug>`, then
/// `user.<slug>-2`, `-3` ...
pub fn new_id(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let base = format!("user.{}", slug(name));
    if !taken(&base) {
        return base;
    }
    let mut n = 2u32;
    loop {
        let id = format!("{base}-{n}");
        if !taken(&id) {
            return id;
        }
        n += 1;
    }
}

/// A name for a new palette that no palette of `cat` has: `base`, then `base 2`, `base 3` ...
pub fn new_name(base: &str, cat: &Catalog) -> String {
    let taken = |n: &str| cat.library().palettes().iter().any(|p| p.name == n);
    if !taken(base) {
        return base.to_string();
    }
    let mut n = 2u32;
    loop {
        let name = format!("{base} {n}");
        if !taken(&name) {
            return name;
        }
        n += 1;
    }
}

/// A gradient as a parameter value.
pub fn gradient_value(g: &Gradient) -> GradientValue {
    GradientValue {
        stops: g
            .stops()
            .iter()
            .map(|s| GradientStop {
                pos: s.pos,
                color: [s.color.r, s.color.g, s.color.b, s.color.a],
            })
            .collect(),
    }
}

/// The edits that apply `p` to `node`: a built-in palette goes into the node's first Palette
/// setting; a user palette (nodes read only the built-in library) goes into its first Gradient
/// setting, and a chosen built-in palette is cleared so the gradient is used. Errors are
/// sentences for a toast.
pub fn apply_plan(
    graph: &Graph,
    registry: &Registry,
    node: NodeId,
    p: &Palette,
    builtin: bool,
) -> Result<Transaction, String> {
    let n = graph
        .nodes
        .get(&node)
        .ok_or_else(|| "The node is gone.".to_string())?;
    let spec = registry
        .spec(&n.type_id)
        .ok_or_else(|| format!("The node type `{}` is not installed.", n.type_id))?;
    let name = n.label.as_deref().unwrap_or(spec.label);
    let pref = spec
        .params
        .iter()
        .find(|s| matches!(s.kind, ParamKind::PaletteRef));
    let grad = spec
        .params
        .iter()
        .find(|s| matches!(s.kind, ParamKind::Gradient));
    let mut tx = Transaction::new(format!("Apply palette {}", p.name));
    match (builtin, pref, grad) {
        (true, Some(r), _) => tx.push(Edit::SetParam {
            node,
            param: r.id.to_string(),
            value: Some(ParamValue::PaletteRef(Some(p.id.clone()))),
        }),
        (_, r, Some(g)) => {
            tx.push(Edit::SetParam {
                node,
                param: g.id.to_string(),
                value: Some(ParamValue::Gradient(gradient_value(&p.gradient))),
            });
            if let Some(r) = r
                && matches!(n.params.get(r.id), Some(ParamValue::PaletteRef(Some(_))))
            {
                tx.push(Edit::SetParam {
                    node,
                    param: r.id.to_string(),
                    value: Some(ParamValue::PaletteRef(None)),
                });
            }
        }
        (false, Some(_), None) => {
            return Err(format!(
                "{name} reads built-in palettes only. Pick a built-in palette, or a node with a gradient."
            ));
        }
        (_, None, None) => {
            return Err(format!("{name} has no palette or gradient setting."));
        }
    }
    Ok(tx)
}

/// True when `node` can take a palette (it has a Palette or a Gradient setting).
pub fn takes_palette(graph: &Graph, registry: &Registry, node: NodeId) -> bool {
    graph
        .nodes
        .get(&node)
        .and_then(|n| registry.spec(&n.type_id))
        .is_some_and(|s| {
            s.params
                .iter()
                .any(|p| matches!(p.kind, ParamKind::PaletteRef | ParamKind::Gradient))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use terrane_color::Rgba;
    use terrane_core::graph::NodeDoc;

    fn user(id: &str, name: &str) -> Palette {
        let g = Gradient::two(Rgba::BLACK, Rgba::WHITE);
        Palette::new(id, name, g)
    }

    fn builtin() -> Library {
        Library::builtin().expect("builtin library")
    }

    #[test]
    fn the_catalog_puts_user_palettes_first_and_hides_shadowed_builtins() {
        let b = builtin();
        let first = b.palettes()[0].id.clone();
        let mut shadow = user(&first, "My copy");
        shadow.source = PaletteSource::User;
        let mut c = Catalog::new(&[user("user.a", "A"), shadow], &b);
        assert_eq!(c.user_count(), 2);
        assert_eq!(c.len(), b.len() + 1);
        assert!(c.is_user_index(1) && !c.is_user_index(2));
        assert_eq!(c.by_id(&first).map(|p| p.name.as_str()), Some("My copy"));
        assert_eq!(c.index_of("user.a"), Some(0));
        assert!(b.len() >= 2520, "{}", b.len());
        let g = c.generation;
        c.set_user(&[], &b);
        assert_eq!(c.user_count(), 0);
        assert_eq!(c.len(), b.len());
        assert_eq!(c.generation, g + 1);
        assert!(!c.is_empty());
    }

    #[test]
    fn filters_search_chips_mine_and_similar() {
        let b = builtin();
        let c = Catalog::new(&[user("user.a", "Alpine copy")], &b);
        let all = Filter::default().apply(&c);
        assert_eq!(all.len(), c.len());
        let alpine = Filter {
            query: "alpine".into(),
            ..Default::default()
        }
        .apply(&c);
        assert!(!alpine.is_empty() && alpine.len() < all.len());
        let cold = Filter {
            chip: 3,
            ..Default::default()
        }
        .apply(&c);
        assert!(!cold.is_empty() && cold.len() < all.len());
        for &i in &cold {
            let p = c.get(i).unwrap();
            assert!(CHIPS[3].tags.iter().any(|t| p.has_tag(t)), "{}", p.id);
        }
        let mine = Filter {
            chip: MINE,
            ..Default::default()
        }
        .apply(&c);
        assert_eq!(mine, vec![0]);
        let id = b.palettes()[5].id.clone();
        let sim = Filter {
            similar_to: Some(id.clone()),
            query: "ignored".into(),
            ..Default::default()
        }
        .apply(&c);
        assert_eq!(sim.len(), SIMILAR_COUNT);
        assert_eq!(c.get(sim[0]).unwrap().id, id);
        let none = Filter {
            similar_to: Some("nope".into()),
            ..Default::default()
        }
        .apply(&c);
        assert!(none.is_empty());
    }

    #[test]
    fn slugs_ids_and_names_are_unique() {
        assert_eq!(slug("Pasted colors"), "pasted-colors");
        assert_eq!(slug("  Snow & ice!! 2 "), "snow-ice-2");
        assert_eq!(slug("***"), "palette");
        let taken = ["user.pasted-colors", "user.pasted-colors-2"];
        assert_eq!(
            new_id("Pasted colors", |s| taken.contains(&s)),
            "user.pasted-colors-3"
        );
        assert_eq!(new_id("Fresh", |_| false), "user.fresh");
        let b = Library::new();
        let c = Catalog::new(&[user("user.a", "Pasted colors")], &b);
        assert_eq!(new_name("Pasted colors", &c), "Pasted colors 2");
        assert_eq!(new_name("Other", &c), "Other");
    }

    fn reg() -> Registry {
        let mut r = Registry::new();
        terrane_pack_trial::register(&mut r);
        r
    }

    #[test]
    fn apply_sets_the_palette_or_the_gradient_setting() {
        let r = reg();
        let mut g = Graph::default();
        g.nodes
            .insert(NodeId(1), NodeDoc::new("trial.param_palette_ref"));
        g.nodes
            .insert(NodeId(2), NodeDoc::new("trial.param_gradient"));
        g.nodes.insert(NodeId(3), NodeDoc::new("trial.noise"));
        let b = builtin();
        let p = &b.palettes()[0];
        let tx = apply_plan(&g, &r, NodeId(1), p, true).unwrap();
        assert_eq!(tx.label, format!("Apply palette {}", p.name));
        assert!(matches!(
            &tx.edits[0],
            Edit::SetParam { value: Some(ParamValue::PaletteRef(Some(id))), .. } if *id == p.id
        ));
        // a user palette cannot go into a PaletteRef (nodes read the built-in library)
        let u = user("user.a", "A");
        assert!(apply_plan(&g, &r, NodeId(1), &u, false).is_err());
        let tx = apply_plan(&g, &r, NodeId(2), &u, false).unwrap();
        match &tx.edits[0] {
            Edit::SetParam {
                value: Some(ParamValue::Gradient(v)),
                ..
            } => assert_eq!(v.stops.len(), 2),
            e => panic!("{e:?}"),
        }
        let err = apply_plan(&g, &r, NodeId(3), p, true).unwrap_err();
        assert!(err.contains("no palette or gradient"), "{err}");
        assert!(apply_plan(&g, &r, NodeId(9), p, true).is_err());
        assert!(takes_palette(&g, &r, NodeId(1)) && takes_palette(&g, &r, NodeId(2)));
        assert!(!takes_palette(&g, &r, NodeId(3)) && !takes_palette(&g, &r, NodeId(9)));
    }

    #[test]
    fn palettes_in_use_lists_palette_refs() {
        let mut g = Graph::default();
        let mut n = NodeDoc::new("trial.param_palette_ref");
        n.params
            .set("value", ParamValue::PaletteRef(Some("cur.x".into())));
        g.nodes.insert(NodeId(1), n);
        let mut m = NodeDoc::new("trial.param_palette_ref");
        m.params.set("value", ParamValue::PaletteRef(None));
        g.nodes.insert(NodeId(2), m);
        let u = palettes_in_use(&g);
        assert_eq!(u.into_iter().collect::<Vec<_>>(), vec!["cur.x".to_string()]);
    }

    #[test]
    fn gradient_values_keep_stops_bit_for_bit() {
        let g = Gradient::from_colors_even(&[
            Rgba::new(0.1, 0.2, 0.3, 1.0),
            Rgba::new(0.4, 0.5, 0.6, 0.5),
        ])
        .unwrap();
        let v = gradient_value(&g);
        let back = v.to_color_gradient().unwrap();
        assert_eq!(back, g);
        let p = user("user.a", "A");
        assert!(is_user(&p));
    }
}
