use super::*;
use terrane_core::graph::{NodeDoc, PortRef};
use terrane_core::params::ParamValue;

fn registry() -> Registry {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    r
}

fn specs(reg: &Registry) -> Vec<&'static NodeSpec> {
    reg.iter().map(|n| n.spec()).collect()
}

/// The types that match the filter `words` in a graph.
fn found(reg: &Registry, g: &GraphDoc, sel: Option<NodeId>, words: &str) -> Vec<&'static str> {
    let finder = Finder::of_field(Scene::new(reg, g, sel), words);
    let v = finder.search(specs(reg));
    v.into_iter().map(|s| s.type_id).collect()
}

fn wire(g: &mut GraphDoc, from: (NodeId, &str), to: (NodeId, &str)) {
    g.connect(Edge {
        from: PortRef::new(from.0, from.1),
        to: PortRef::new(to.0, to.1),
        slot: 0,
    })
    .expect("connects");
}

#[test]
fn every_menu_entry_has_a_word_that_gives_it_back() {
    let (c, reg) = (Catalog::builtin(), registry());
    for f in Field::ALL {
        for i in 0..f.options(c).len() {
            let w = option_word(c, f, i);
            let q = parse(c, &reg, &w);
            assert_eq!(q.filter.get(f), Some(i), "{w}");
            assert_eq!(q.filter.count(), 1, "{w}");
        }
    }
}

/// The words of the plan (section 4).
#[test]
fn the_approved_words_are_known() {
    let (c, reg) = (Catalog::builtin(), registry());
    let cases = [
        ("fn:make-ground", "Make ground"),
        ("fn:combine", "Combine and edit"),
        ("fn:erosion", "Erosion and rock"),
        ("fn:water", "Water, weather and life"),
        ("fn:masks", "Masks and measures"),
        ("fn:paths", "Paths and roads"),
        ("fn:color", "Color and light"),
        ("fn:output", "Output and wires"),
        ("map:topographic", "Topographic map"),
        ("map:3d", "3D picture"),
        ("map:weather", "Weather map"),
        ("map:civilization", "Life and civilization map"),
        ("map:planet", "Planet or tile"),
        ("use:mountains", "Mountains and rock"),
        ("use:rivers", "Rivers and lakes"),
        ("use:coast", "Coasts and islands"),
        ("use:desert", "Deserts and canyons"),
        ("use:snow", "Snow and ice"),
        ("use:plants", "Plants, fields and roads"),
        ("use:imported", "Imported terrain"),
        ("use:any", "Any terrain"),
        ("in:mask", "Input: Mask"),
        ("in:mask-set", "Input: Mask set"),
        ("OUT:Vector", "Output: Vector"),
        ("needs:nothing", "Needs: Nothing"),
        ("needs:two", "Needs: Two or more inputs"),
        ("pack:basic", "pack:basic"),
        ("after:selected", "After Blur"),
        ("before:selected", "Before Blur"),
        ("ready:yes", READY),
    ];
    for (word, chip) in cases {
        let f = parse(c, &reg, word).filter;
        let parts = f.parts();
        assert_eq!(parts.len(), 1, "{word}");
        assert_eq!(f.chip(c, parts[0], Some("Blur")), chip, "{word}");
        let again = parse(c, &reg, &f.words(c)).filter;
        assert_eq!(again, f, "{word}");
    }
    let f = parse(c, &reg, "after:selected").filter;
    assert_eq!(f.chip(c, Part::Fits, None), "After: no node");
}

#[test]
fn a_field_has_filters_text_and_unknown_words() {
    let (c, reg) = (Catalog::builtin(), registry());
    let q = parse(c, &reg, "soft map:3d  blur out:nope in: x:y");
    assert_eq!(q.text, "soft blur x:y");
    assert_eq!(q.unknown, ["out:nope"]);
    assert!(q.open);
    assert_eq!(q.filter.words(c), "map:3d");
    assert_eq!(
        parse(c, &reg, "pack:nope ready:no").unknown,
        ["pack:nope", "ready:no"]
    );
    assert_eq!(
        parse(c, &reg, "in:mask in:color").filter.words(c),
        "in:color"
    );
}

#[test]
fn finished_words_leave_the_field() {
    let (c, reg) = (Catalog::builtin(), registry());
    let take = |field: &str, all| {
        let mut s = field.to_string();
        let f = take_words(c, &reg, &mut s, all).map(|f| f.words(c));
        (f, s)
    };
    assert_eq!(take("map:3d", false), (None, "map:3d".into()));
    assert_eq!(take("map:3d", true), (Some("map:3d".into()), "".into()));
    assert_eq!(take("map:3d ", false), (Some("map:3d".into()), "".into()));
    assert_eq!(
        take("rock in:mask map:3d", true),
        (Some("map:3d in:mask".into()), "rock".into())
    );
    assert_eq!(
        take("rock in:mask sn", false),
        (Some("in:mask".into()), "rock sn".into())
    );
    assert_eq!(take("rock in:nope", true), (None, "rock in:nope".into()));
}

#[test]
fn all_filters_must_match() {
    let reg = registry();
    let g = GraphDoc::default();
    let all = found(&reg, &g, None, "");
    assert_eq!(all.len(), reg.len());
    let color = found(&reg, &g, None, "out:color");
    let map = found(&reg, &g, None, "map:planet");
    let both = found(&reg, &g, None, "out:color map:planet");
    assert!(!both.is_empty() && both.len() < color.len() && both.len() < map.len());
    assert!(both.iter().all(|t| color.contains(t) && map.contains(t)));
    let basic = found(&reg, &g, None, "pack:basic");
    assert!(basic.iter().all(|t| t.starts_with("basic.")));
    // words and text together
    assert_eq!(found(&reg, &g, None, "pack:basic blur")[0], "basic.blur");
}

#[test]
fn ports_and_needs_come_from_the_definition() {
    let reg = registry();
    let g = GraphDoc::default();
    let has = |words: &str, t: &str| found(&reg, &g, None, words).contains(&t);
    // the hidden input of Receive is no input for the user
    assert!(!has("in:height", "basic.receive") && !has("needs:nothing", "basic.receive"));
    assert!(has("in:mask", "basic.blur"), "the framework mask");
    assert!(has("needs:nothing", "basic.noise"));
    for one in &Chains::builtin().needs_one {
        let t = one.type_id.as_str();
        assert!(!has("needs:nothing", t), "{t} makes nothing alone");
        let need = needs(reg.spec(t).expect(t)).inputs;
        assert_eq!((need.len(), need[0].id), (1, one.port.as_str()), "{t}");
    }
    // Value is a Scalar, which takes a height or a mask
    assert!(has("needs:height", "color.palette_map") && has("needs:mask", "color.palette_map"));
    assert!(has("needs:two", "compose.detail_transfer"));
    assert!(!has("needs:two", "basic.blur"));
    let line = |t: &str| needs_line(reg.spec(t).expect("installed"));
    assert_eq!(line("color.palette_map").as_deref(), Some("Needs: Value."));
    assert_eq!(
        line("basic.receive").as_deref(),
        Some("Needs: a Send node.")
    );
    assert_eq!(line("basic.noise"), None);
}

#[test]
fn a_menu_count_is_the_length_of_the_list_it_gives() {
    let reg = registry();
    let mut g = GraphDoc::default();
    let a = g.add_node(NodeDoc::new("landform.landform"));
    let c = Catalog::builtin();
    let scene = Scene::new(&reg, &g, Some(a));
    for words in [
        "",
        "map:3d",
        "after:selected in:mask",
        "ready:yes needs:two",
    ] {
        let filter = parse(c, &reg, words).filter;
        let finder = Finder::new(scene, filter.clone(), "", None);
        for field in Field::ALL {
            let counts = finder.counts(field, &specs(&reg));
            assert_eq!(counts.len(), field.options(c).len() + 1);
            for (i, n) in counts.into_iter().enumerate() {
                let mut f = filter.clone();
                f.set(field, i.checked_sub(1));
                let list = Finder::new(scene, f, "", None).search(specs(&reg));
                assert_eq!(list.len(), n, "{words} {field:?} {i}");
            }
        }
    }
}

/// Each listed node gets its wire, for each selected type.
#[test]
fn every_after_and_before_node_has_a_wire() {
    let reg = registry();
    for sel in specs(&reg) {
        let mut g = GraphDoc::default();
        let s = g.add_node(NodeDoc::new(sel.type_id));
        let scene = Scene::new(&reg, &g, Some(s));
        for (side, fits) in [(Fits::After, after(&scene)), (Fits::Before, before(&scene))] {
            let mut seen = BTreeSet::new();
            for f in fits {
                assert!(seen.insert(f.type_id), "{} is there twice", f.type_id);
                let new = reg.spec(f.type_id).expect("installed");
                let (from, to) = if side == Fits::After {
                    (sel, new)
                } else {
                    (new, sel)
                };
                let out = from.output(f.from).expect("an output").kind;
                let input = to.input(f.to).map(|i| i.kind);
                let input = input.or_else(|| to.framework_input(f.to));
                assert!(
                    wiring::fits(out, input.expect("an input")),
                    "{side:?} {} {f:?}",
                    sel.type_id
                );
            }
        }
    }
}

#[test]
fn after_starts_with_the_add_next_nodes() {
    let reg = registry();
    let mut g = GraphDoc::default();
    let n = g.add_node(NodeDoc::new("erosion.hydraulic_erosion"));
    let scene = Scene::new(&reg, &g, Some(n));
    let fits = after(&scene);
    let next = Chains::builtin().next("erosion.hydraulic_erosion", "height", PortKind::Height);
    assert!(!next.is_empty());
    for (f, want) in fits.iter().zip(&next) {
        assert_eq!(
            (f.type_id, f.to),
            (want.to.type_id.as_str(), want.to.port.as_str())
        );
        assert!(f.usual);
    }
    let groups = Finder::of_field(scene, "after:selected").groups(&specs(&reg));
    let titles: Vec<_> = groups.iter().map(|g| (g.title.as_str(), g.open)).collect();
    assert_eq!(
        titles,
        [("Usual next", true), ("Other nodes that fit", false)]
    );
    assert_eq!(groups[0].specs[0].type_id, next[0].to.type_id);
    // the Output node ends a chain
    let o = g.add_node(NodeDoc::new("basic.output"));
    assert!(after(&Scene::new(&reg, &g, Some(o))).is_empty());
    // no selected node: the filter waits
    let all = found(&reg, &g, None, "after:selected");
    assert_eq!(all.len(), reg.len());
}

#[test]
fn before_uses_a_free_input_or_goes_into_the_main_wire() {
    let reg = registry();
    let mut g = GraphDoc::default();
    let a = g.add_node(NodeDoc::new("basic.noise"));
    let p = g.add_node(NodeDoc::new("color.palette_map"));
    let free = before(&Scene::new(&reg, &g, Some(p)));
    assert!(free.iter().any(|f| f.type_id == "basic.noise"));
    assert!(free.iter().all(|f| f.wire.is_none()));
    wire(&mut g, (a, "height"), (p, "value"));
    let wired = before(&Scene::new(&reg, &g, Some(p)));
    let blur = wired.iter().find(|f| f.type_id == "basic.blur");
    assert!(blur.expect("Blur fits on the wire").wire.is_some());
    // Noise has no input, so it cannot go into the wire
    let noise = wired.iter().find(|f| f.type_id == "basic.noise");
    assert!(noise.is_none_or(|f| f.to != "value"), "{noise:?}");
}

#[test]
fn ready_wants_a_source_for_each_need() {
    let reg = registry();
    let mut g = GraphDoc::default();
    let ready = |g: &GraphDoc| ready_types(&Scene::new(&reg, g, None));
    let start = ready(&g);
    assert!(start.contains("basic.noise") && !start.contains("basic.blur"));
    let two = [
        "compose.detail_transfer",
        "datamaps.map_clusters",
        "basic.mask_blend",
        "compose.gradient_blend",
    ];
    let a = g.add_node(NodeDoc::new("basic.noise"));
    let b = g.add_node(NodeDoc::new("basic.blur"));
    wire(&mut g, (a, "height"), (b, "height"));
    let one = ready(&g);
    assert!(one.contains("basic.blur") && one.contains("basic.output"));
    for t in two {
        assert!(!one.contains(t), "{t} needs two terrains, not two stages");
    }
    let land = g.add_node(NodeDoc::new("landform.landform"));
    let open = ready(&g);
    let both = ready_types(&Scene::new(&reg, &g, Some(land)));
    for t in two {
        assert!(!open.contains(t), "{t}: the user must choose the order");
    }
    // with a selected node the first input is clear, and Map Clusters takes the other terrain
    assert!(both.contains("datamaps.map_clusters"));
    // the planner adds a node for the second input of these, so they are not ready
    assert!(!both.contains("compose.detail_transfer") && !both.contains("basic.mask_blend"));
    assert!(!both.contains("basic.receive"));
    let mut send = NodeDoc::new("basic.send");
    send.params
        .set(links::CHANNEL_PARAM, ParamValue::Text("a".into()));
    g.add_node(send);
    assert!(ready(&g).contains("basic.receive"));
}

#[test]
fn the_headings_follow_the_filter() {
    let reg = registry();
    let g = GraphDoc::default();
    let titles = |words: &str| {
        let groups = Finder::of_field(Scene::new(&reg, &g, None), words).groups(&specs(&reg));
        groups
            .into_iter()
            .map(|g| (g.title, g.open, g.specs.len()))
            .collect::<Vec<_>>()
    };
    let all = titles("");
    assert_eq!(all.len(), 8);
    assert!(all.iter().all(|(_, open, _)| !open));
    assert_eq!(all.iter().map(|(_, _, n)| n).sum::<usize>(), reg.len());
    assert_eq!(all[0].0, "Make ground");
    let map: Vec<String> = titles("map:3d").into_iter().map(|t| t.0).collect();
    assert_eq!(map, ["Main nodes", "Optional nodes"]);
    // a node with a second function is in the list of that function
    let color = titles("fn:color");
    assert_eq!(color.len(), 1);
    assert_eq!((color[0].0.as_str(), color[0].1), ("Color and light", true));
    let fns = Finder::of_field(Scene::new(&reg, &g, None), "fn:color").groups(&specs(&reg));
    assert!(
        fns[0]
            .specs
            .iter()
            .any(|s| s.type_id == "carto.value_lines")
    );
    assert!(titles("use:coast").iter().all(|(_, open, _)| *open));
    assert!(titles("after:selected map:3d in:vector out:path use:snow").is_empty());
}

/// The search of the Node guide before it used this module: each node by its label, category,
/// type id and tags, in any case.
#[test]
fn a_search_finds_label_category_type_id_and_tags() {
    let reg = registry();
    let g = GraphDoc::default();
    let search = |query: &str| {
        let finder = Finder::of_field(Scene::new(&reg, &g, None), query);
        finder.search(reg.iter().map(|n| n.spec()))
    };
    assert_eq!(search("").len(), reg.len());
    for spec in reg.iter().map(|n| n.spec()) {
        let words = [spec.label, spec.category, spec.type_id];
        for w in words.iter().chain(spec.tags) {
            let found = search(&w.to_uppercase());
            assert!(found.iter().any(|s| s.type_id == spec.type_id), "{w}");
        }
    }
    assert!(search("no such node at all").is_empty());
    // a filter word with a wrong value finds nothing where the words stay in the field
    assert!(search("in:nothing-like-this").is_empty());
}

#[test]
fn the_score_is_in_the_documented_order() {
    let groups = ["Masks and measures", "erosion"];
    let e = Words {
        label: "Soft Blur",
        id: "basic.smooth",
        groups: &groups,
        ports: &["Wet Ground", "Mask", "Sand"],
        help: "Box mean.",
    };
    let s = |q: &str| score(&e, q).map(|v| v / 10 * 10);
    let order = [
        "soft blur",
        "soft",
        "blu",
        "ft b",
        "smoo",
        "sand",
        "grou",
        "erosion",
        "mean",
        "sfbr",
    ];
    let scores: Vec<_> = order.iter().map(|q| s(q).expect(q)).collect();
    assert!(scores.windows(2).all(|w| w[0] > w[1]), "{scores:?}");
    assert_eq!(score(&e, " "), Some(0));
    assert_eq!(score(&e, "zzz"), None);
}

#[test]
fn a_port_name_finds_its_node() {
    let reg = registry();
    let search = |text: &str| found(&reg, &GraphDoc::new(), None, text);
    let port = |t: &str, text: &str| found_port(reg.spec(t).unwrap(), text);
    let resources = "resources.resource_map";
    for (text, t, name) in [
        ("firewood", resources, Some("Firewood and Coal")),
        ("Firewood and", resources, Some("Firewood and Coal")),
        ("coal", resources, Some("Firewood and Coal")),
        ("iron", "resources.mineral_deposits", Some("Iron")),
        ("harbour", "resources.natural_ways", Some("Harbours")),
        // a tag, no port
        ("fuel", resources, None),
        // the name of the node: the row needs no port
        ("resource", resources, None),
    ] {
        assert!(search(text).contains(&t), "{text}");
        assert_eq!(port(t, text), name, "{text}");
    }
    // two letters and the common names find no port
    assert_eq!(port(resources, "fi"), None);
    for text in ["height", "masks", "places", "map"] {
        for s in specs(&reg) {
            let p = found_port(s, text);
            assert!(!p.is_some_and(|p| p.eq_ignore_ascii_case(text)), "{text}");
        }
    }
}

#[test]
fn the_name_of_a_node_gives_it_first() {
    let reg = registry();
    for s in specs(&reg) {
        let first = found(&reg, &GraphDoc::new(), None, s.label)[0];
        assert_eq!(reg.spec(first).unwrap().label, s.label);
    }
}
