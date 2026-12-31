//! Tests of the inspector model (`model.rs`).

use super::*;
use terrane_app_core::engine_bridge::Backend;
use terrane_core::error::NodeError;
use terrane_core::params::{Cond, CondValue};
use terrane_core::paths::{Knot, PathCurve};

fn trial() -> Registry {
    let mut r = Registry::new();
    terrane_pack_trial::register(&mut r);
    r
}

static HINTS: &[ParamSpec] = &[
    ParamSpec::float("a", "A", 0.0, 1.0, 0.5),
    ParamSpec::float("b", "B", 0.0, 1.0, 0.5).ui(UiHint::Drag),
    ParamSpec::float("c", "C", 0.0, 360.0, 0.0).ui(UiHint::Dial),
    ParamSpec::new(
        "d",
        "D",
        ParamKind::Int {
            min: 0,
            max: 9,
            default: 1,
        },
    )
    .ui(UiHint::Slider)
    .group("More"),
    ParamSpec::new(
        "e",
        "E",
        ParamKind::Enum {
            options: &[("x", "X"), ("y", "Y")],
            default: "x",
        },
    )
    .ui(UiHint::Dropdown),
    ParamSpec::new(
        "f",
        "F",
        ParamKind::Enum {
            options: &[("1", "1"), ("2", "2"), ("3", "3"), ("4", "4")],
            default: "1",
        },
    )
    .visible_when(Cond::Is {
        param: "e",
        value: CondValue::Enum("y"),
    }),
    ParamSpec::new("g", "G", ParamKind::Text)
        .ui(UiHint::Multiline)
        .group("More"),
    ParamSpec::new("h", "H", ParamKind::Angle { default: 0.0 }).ui(UiHint::Slider),
    ParamSpec::new("i", "I", ParamKind::Bool { default: false }).ui(UiHint::Hidden),
];

#[test]
fn every_param_kind_of_the_trial_fixtures_has_a_widget() {
    let r = trial();
    let mut kinds = BTreeSet::new();
    for n in r.iter() {
        let s = n.spec();
        if !s.type_id.starts_with("trial.param_") {
            continue;
        }
        let p = &s.params[0];
        assert!(widget_for(p).is_some(), "{}", s.type_id);
        kinds.insert(kind_name(&p.kind));
    }
    assert_eq!(kinds.len(), 21, "{kinds:?}");
    // and every other trial node's params
    for n in r.iter() {
        for p in n.spec().params {
            assert!(widget_for(p).is_some(), "{}.{}", n.spec().type_id, p.id);
        }
    }
}

#[test]
fn hints_pick_widgets() {
    let w: Vec<Option<WidgetKind>> = HINTS.iter().map(widget_for).collect();
    assert_eq!(
        w,
        vec![
            Some(WidgetKind::Slider),
            Some(WidgetKind::Drag),
            Some(WidgetKind::Dial),
            Some(WidgetKind::Slider),
            Some(WidgetKind::Dropdown),
            Some(WidgetKind::Dropdown),
            Some(WidgetKind::TextArea),
            Some(WidgetKind::Slider),
            None,
        ]
    );
    let names: BTreeSet<&str> = WidgetKind::ALL.iter().map(|w| w.name()).collect();
    assert_eq!(names.len(), WidgetKind::ALL.len());
    // the slider for values over many powers of ten
    let log = HINTS[0].ui(UiHint::LogSlider);
    assert_eq!(widget_for(&log), Some(WidgetKind::LogSlider));
    // segmented by hint even with many options; dropdown never for a 2-option Auto enum
    let seg = ParamSpec::new(
        "s",
        "S",
        ParamKind::Enum {
            options: &[("1", "1"), ("2", "2"), ("3", "3"), ("4", "4")],
            default: "1",
        },
    )
    .ui(UiHint::Segmented);
    assert_eq!(widget_for(&seg), Some(WidgetKind::Segmented));
}

#[test]
fn values_groups_and_visibility() {
    let mut raw = Params::new();
    raw.set("a", ParamValue::Float(9.0)); // clamped
    raw.set("d", ParamValue::Bool(true)); // wrong type: default
    raw.set("h", ParamValue::Int(30)); // an Int fits an Angle
    assert_eq!(effective_value(&HINTS[0], &raw), ParamValue::Float(1.0));
    assert_eq!(effective_value(&HINTS[3], &raw), ParamValue::Int(1));
    assert_eq!(effective_value(&HINTS[7], &raw), ParamValue::Angle(30.0));
    assert!(is_changed(&HINTS[0], &raw));
    assert!(!is_changed(&HINTS[3], &raw));
    let eff = effective_params(HINTS, &raw);
    assert_eq!(eff.len(), HINTS.len());
    assert!(!is_visible(&HINTS[5], &eff), "f shows only when e is y");
    assert!(!is_visible(&HINTS[8], &eff), "hidden");
    let mut raw2 = raw.clone();
    raw2.set("e", ParamValue::Enum("y".into()));
    assert!(is_visible(&HINTS[5], &effective_params(HINTS, &raw2)));
    let g = groups(HINTS);
    assert_eq!(g.len(), 2);
    assert_eq!(g[0].name, "");
    assert_eq!(g[1].name, "More");
    assert_eq!(
        g[1].params.iter().map(|p| p.id).collect::<Vec<_>>(),
        ["d", "g"]
    );
    assert!(g.iter().all(|g| g.params.iter().all(|p| p.id != "i")));
    let spec = NodeSpec {
        params: HINTS,
        ..NodeSpec::new("t.hints", "Hints", "landform")
    };
    let r = rows(&spec, &raw);
    assert_eq!(r.len(), HINTS.len());
    assert!(!r[5].visible);
    assert_eq!(r[1].widget, Some(WidgetKind::Drag));
    assert_eq!(r[3].kind, "Int");
}

#[test]
fn resolution_and_simulation_choices() {
    let c = res_choices(None);
    assert_eq!(c.len(), 7);
    assert_eq!(c[0], None);
    assert_eq!(res_label(None), "No override");
    assert_eq!(res_label(Some(1024)), "1024");
    let odd = res_choices(Some(700));
    assert_eq!(odd.len(), 8);
    assert_eq!(odd[3], Some(700), "{odd:?}");
    assert_eq!(res_choices(Some(9000)).last(), Some(&Some(9000)));
    let g = Locality::Global {
        base_res: 64,
        default_res: 256,
        max_res: 8192,
    };
    let s = sim_choices(&g).unwrap();
    assert_eq!(s[0], None);
    assert_eq!(s[1], Some(64));
    assert_eq!(*s.last().unwrap(), Some(8192));
    assert!(sim_choices(&Locality::Pointwise).is_none());
    assert_eq!(sim_label(None), "Preview default");
    assert_eq!(sim_label(Some(512)), "512");
    let mut p = Params::new();
    assert_eq!(preview_sim_res(&p), None);
    p.set(framework::FX_PREVIEW_SIM_RES, ParamValue::Int(512));
    assert_eq!(preview_sim_res(&p), Some(512));
    match set_preview_sim_res(NodeId(3), Some(256)) {
        Edit::SetParam { node, param, value } => {
            assert_eq!(node, NodeId(3));
            assert_eq!(param, framework::FX_PREVIEW_SIM_RES);
            assert_eq!(value, Some(ParamValue::Int(256)));
        }
        e => panic!("{e:?}"),
    }
    assert_eq!(mask_strength(&p), 1.0);
    p.set(framework::FX_STRENGTH, ParamValue::Float(0.25));
    assert_eq!(mask_strength(&p), 0.25);
}

#[test]
fn multi_selection() {
    let mut g = GraphDoc::new();
    let a = g.add_node(NodeDoc::new("trial.param_float"));
    let mut nb = NodeDoc::new("trial.param_float");
    nb.params.set("value", ParamValue::Float(5.0));
    let b = g.add_node(nb);
    let c = g.add_node(NodeDoc::new("trial.param_int"));
    assert_eq!(common_type(&g, &[a, b]), Some("trial.param_float"));
    assert_eq!(common_type(&g, &[a, c]), None);
    assert_eq!(common_type(&g, &[a, NodeId(99)]), None);
    let r = trial();
    let spec = r.spec("trial.param_float").unwrap();
    let nodes = [&g.nodes[&a], &g.nodes[&b]];
    assert!(mixed_params(spec, &nodes).contains("value"));
    assert!(mixed_params(spec, &[&g.nodes[&a]]).is_empty());
    let tx = set_on_all(&[a, b], "Set Value", "value", Some(ParamValue::Float(1.0)));
    assert_eq!(tx.edits.len(), 2);
    assert_eq!(tx.label, "Set Value");
}

#[test]
fn paint_mask_adds_wires_and_replaces() {
    let r = trial();
    assert_eq!(
        paint_mask_type(&r),
        Some(("trial.param_paint", "mask")),
        "the trial pack's paint-mask node"
    );
    let mut g = GraphDoc::new();
    let src = g.add_node(NodeDoc::new("trial.noise"));
    let blur = g.add_node(NodeDoc::new("trial.blur"));
    let spec = r.spec("trial.blur").unwrap();
    let masks = mask_inputs(spec);
    assert!(masks.iter().any(|m| m.0 == framework::FX_MASK), "{masks:?}");
    g.connect(Edge {
        from: PortRef::new(src, "height"),
        to: PortRef::new(blur, framework::FX_MASK),
        slot: 0,
    })
    .unwrap();
    assert_eq!(wires_into(&g, blur, framework::FX_MASK).len(), 1);
    let (tx, new) = paint_mask_plan(&g, &r, blur, framework::FX_MASK).unwrap();
    assert_eq!(new, NodeId(g.next_id));
    assert_eq!(tx.label, "Paint mask");
    assert!(matches!(tx.edits[0], Edit::AddNode { .. }));
    // the wire that was there gives a height, and no node of this pack joins it with a mask
    let Edit::Graph(patch) = &tx.edits[1] else {
        panic!("{:?}", tx.edits[1]);
    };
    let connects = |o: &GraphOp| matches!(o, GraphOp::Connect(e) if e.from.node == new);
    assert!(patch.ops.iter().any(connects), "{patch:?}");
    assert!(paint_mask_plan(&g, &r, NodeId(77), "x").is_err());
    assert!(paint_mask_plan(&g, &Registry::new(), blur, framework::FX_MASK).is_err());
    assert!(paint_mask_type(&Registry::new()).is_none());
}

#[test]
fn paint_on_a_wired_mask_keeps_the_mask() {
    let mut r = Registry::new();
    terrane_nodes::register_all(&mut r);
    let mut g = GraphDoc::new();
    let ground = g.add_node(NodeDoc::new("landform.landform"));
    let slope = g.add_node(NodeDoc::new("datamaps.slope"));
    let blur = g.add_node(NodeDoc::new("basic.blur"));
    let old = PortRef::new(slope, "mask");
    for (from, to) in [
        (
            PortRef::new(ground, "height"),
            PortRef::new(slope, "height"),
        ),
        (old.clone(), PortRef::new(blur, framework::FX_MASK)),
    ] {
        g.connect(Edge { from, to, slot: 0 }).unwrap();
    }
    let (tx, new) = paint_mask_plan(&g, &r, blur, framework::FX_MASK).unwrap();
    assert_eq!(tx.edits.len(), 2);
    let Edit::AddNode { id, node } = &tx.edits[0] else {
        panic!("the paint node comes first");
    };
    g.nodes.insert(*id, node.clone());
    g.next_id = id.0 + 1;
    let Edit::Graph(patch) = &tx.edits[1] else {
        panic!("then the wires");
    };
    patch.apply(&mut g).expect("the patch fits");
    let into = wires_into(&g, blur, framework::FX_MASK);
    assert_eq!(into.len(), 1);
    let both = into[0].from.node;
    assert_eq!(g.nodes[&both].type_id, "basic.combine_masks");
    let sources: Vec<NodeId> = g.incoming(both).iter().map(|e| e.from.node).collect();
    assert_eq!(sources, [slope, new]);
}

#[test]
fn banners_name_the_problem_and_a_fix() {
    let r = trial();
    let mut g = GraphDoc::new();
    let id = g.add_node(NodeDoc::new("trial.param_float"));
    let up = g.add_node(NodeDoc::new("trial.noise"));
    let mut statuses = BTreeMap::new();
    assert_eq!(banner_for(&g, &r, &statuses, &[], id), None);
    // an issue of the graph check, with its cause and without one
    let issue = |cause| Issue {
        node: Some(id),
        status: Status::Warning,
        text: "a wire is odd".into(),
        cause,
    };
    let b = banner_for(&g, &r, &statuses, &[issue(None)], id).unwrap();
    assert_eq!(
        (b.status, b.text.as_str()),
        (Status::Warning, "A wire is odd.")
    );
    assert!(b.fix.is_none() && b.failure.is_none());
    // a notice that one step can end
    let stretched = Issue {
        text: terrane_app_core::import::STRETCHED_NOTICE.into(),
        ..issue(None)
    };
    let b = banner_for(&g, &r, &statuses, &[stretched], id).unwrap();
    assert_eq!(b.text, terrane_app_core::import::STRETCHED_NOTICE);
    let (label, fix) = b.fix.expect("a button");
    assert_eq!(fix, FixAction::FitInside);
    let mut all = Registry::new();
    terrane_nodes::register_all(&mut all);
    let spec = all.spec(terrane_app_core::import::IMPORT_TYPE).unwrap();
    let ParamKind::Enum { options, .. } = spec.param("fit").unwrap().kind else {
        panic!("Fit is a choice");
    };
    assert!(options.contains(&("contain", label.as_str())), "{label}");
    let cause = NodeError::bad_param("value", "too odd");
    let b = banner_for(&g, &r, &statuses, &[issue(Some(cause))], id).unwrap();
    assert_eq!(
        b.text,
        "The setting Value is not valid: too odd.\nChange Value, or reset the parameters."
    );
    // the node failed: the failure wins over the issue
    let set = |state| NodeStatusInfo {
        state,
        ..Default::default()
    };
    statuses.insert(id, set(NodeState::Error("boom".into())));
    let b = banner_for(&g, &r, &statuses, &[issue(None)], id).unwrap();
    assert_eq!(b.status, Status::Error);
    assert_eq!(
        b.text,
        "Boom.\nChange the settings or the inputs, then try again."
    );
    assert_eq!(b.fix, Some(("Try again".into(), FixAction::Retry)));
    assert!(b.failure.is_some());
    // blocked
    statuses.insert(id, set(NodeState::Blocked(up)));
    let b = banner_for(&g, &r, &statuses, &[], id).unwrap();
    assert_eq!(b.status, Status::Warning);
    let name = failure::node_name(&g, &r, up);
    assert_eq!(
        b.fix,
        Some((format!("Select {name}"), FixAction::Select(up)))
    );
}

#[test]
fn state_tags_and_backend_tooltips() {
    assert_eq!(
        state_tag(&NodeState::Cached),
        ("Cached".into(), Some(Status::Ok))
    );
    assert_eq!(state_tag(&NodeState::Idle).1, None);
    assert_eq!(
        state_tag(&NodeState::Error("x".into())).1,
        Some(Status::Error)
    );
    assert_eq!(
        state_tag(&NodeState::Blocked(NodeId(1))).1,
        Some(Status::Warning)
    );
    assert_eq!(state_tag(&NodeState::Computing).1, Some(Status::Info));
    let mut st = NodeStatusInfo {
        backend: Backend::Cpu,
        cpu_reason: Some("only a software adapter is present".into()),
        ..Default::default()
    };
    assert_eq!(
        backend_tooltip(&st, true),
        "Computed on the CPU: only a software adapter is present."
    );
    assert_eq!(backend_tooltip(&st, false), backend_tooltip(&st, true));
    st.cpu_reason = None;
    assert_eq!(backend_tooltip(&st, true), "Computed on the CPU.");
    assert!(backend_tooltip(&st, false).contains("no GPU kernel"));
    st.backend = Backend::Gpu;
    st.fallback = Some("device lost".into());
    assert_eq!(
        backend_tooltip(&st, true),
        "Computed on the GPU. Last GPU fallback: device lost"
    );
}

#[test]
fn layer_maps_rows_and_writes() {
    let r = trial();
    let spec = r.spec("trial.stack").unwrap();
    let ParamKind::LayerList { item, inputs } = spec.params[0].kind else {
        panic!("trial.stack has a layer list")
    };
    let m = LayerMap::of(item);
    assert_eq!(m.blend.as_ref().map(|b| b.0), Some("mode"));
    assert_eq!(m.blend_labels, ["Add", "Max", "Replace"]);
    assert_eq!(m.opacity, Some("opacity"));
    assert_eq!(m.name, None);
    assert_eq!(m.mapped(), ["mode", "opacity"]);
    let mut items = vec![
        Params::new()
            .with("mode", ParamValue::Enum("max".into()))
            .with("opacity", ParamValue::Float(0.5)),
        Params::new(),
    ];
    let rows = m.rows(item, &items);
    assert_eq!(rows[0].name, "Layer 1");
    assert_eq!(rows[0].blend, 1);
    assert_eq!(rows[0].opacity, 50.0);
    assert_eq!(rows[1].opacity, 100.0);
    let mut row = rows[1].clone();
    row.blend = 2;
    row.opacity = 25.0;
    m.write(&row, 1, &mut items[1]);
    assert_eq!(
        items[1].get("mode"),
        Some(&ParamValue::Enum("replace".into()))
    );
    assert_eq!(items[1].get("opacity"), Some(&ParamValue::Float(0.25)));
    assert_eq!(inputs, ["layers", "layer_masks"]);
    // a list with name / visible / solo
    static ITEM: &[ParamSpec] = &[
        ParamSpec::new("name", "Name", ParamKind::Text),
        ParamSpec::new("visible", "Visible", ParamKind::Bool { default: true }),
        ParamSpec::new("solo", "Solo", ParamKind::Bool { default: false }),
    ];
    let m = LayerMap::of(ITEM);
    let mut p = Params::new().with("name", ParamValue::Text("Rock".into()));
    let rows = m.rows(ITEM, std::slice::from_ref(&p));
    assert_eq!(rows[0].name, "Rock");
    assert!(rows[0].visible);
    let mut r0 = rows[0].clone();
    r0.visible = false;
    r0.solo = true;
    r0.name = "Layer 1".into();
    m.write(&r0, 0, &mut p);
    assert_eq!(p.get("visible"), Some(&ParamValue::Bool(false)));
    assert_eq!(p.get("solo"), Some(&ParamValue::Bool(true)));
    assert_eq!(
        p.get("name"),
        Some(&ParamValue::Text("Rock".into())),
        "generated names are not stored"
    );
}

#[test]
fn list_ops_move_items_and_slots_together() {
    let base = vec!['a', 'b', 'c', 'd'];
    let check = |op: ListOp| {
        let mut items = base.clone();
        op.apply(&mut items, || 'n');
        // every old slot lands where its item went
        for (s, x) in base.iter().enumerate() {
            match op.map_slot(s as u32) {
                Some(n) => assert_eq!(items[n as usize], *x, "{op:?} slot {s}"),
                None => assert!(!items.contains(x), "{op:?} removed {x}"),
            }
        }
        items
    };
    assert_eq!(check(ListOp::Insert(1)), ['a', 'n', 'b', 'c', 'd']);
    assert_eq!(check(ListOp::Remove(1)), ['a', 'c', 'd']);
    assert_eq!(check(ListOp::Move { from: 0, to: 2 }), ['b', 'c', 'a', 'd']);
    assert_eq!(check(ListOp::Move { from: 3, to: 1 }), ['a', 'd', 'b', 'c']);
    assert_eq!(check(ListOp::Insert(9)), ['a', 'b', 'c', 'd', 'n']);
    let mut short = vec![1];
    ListOp::Remove(5).apply(&mut short, || 0);
    ListOp::Move { from: 5, to: 0 }.apply(&mut short, || 0);
    assert_eq!(short, [1]);
}

#[test]
fn remap_slots_disconnects_then_connects() {
    let mut g = GraphDoc::new();
    let s = g.add_node(NodeDoc::new("trial.noise"));
    let n = g.add_node(NodeDoc::new("trial.stack"));
    for slot in 0..3 {
        g.connect(Edge {
            from: PortRef::new(s, "height"),
            to: PortRef::new(n, "layers"),
            slot,
        })
        .unwrap();
    }
    let e = remap_slots(&g, n, &["layers", "layer_masks"], ListOp::Remove(0));
    // slot 0 removed; 1 -> 0, 2 -> 1
    let disc = e
        .iter()
        .filter(|e| matches!(e, Edit::Disconnect(_)))
        .count();
    let conn: Vec<u32> = e
        .iter()
        .filter_map(|e| match e {
            Edit::Connect(x) => Some(x.slot),
            _ => None,
        })
        .collect();
    assert_eq!(disc, 3);
    assert_eq!(conn, [0, 1]);
    assert!(matches!(e[0], Edit::Disconnect(_)));
    assert!(remap_slots(&g, n, &["other"], ListOp::Remove(0)).is_empty());
    // applying them through a transaction works (no occupied slot on the way)
    let mut doc = terrane_app_core::state::document::Document::new("t");
    doc.project.graph = g.clone();
    let mut tx = Transaction::new("t");
    for x in e {
        tx.push(x);
    }
    tx.apply(&mut doc).unwrap();
    let mut slots: Vec<u32> = doc.project.graph.edges.iter().map(|e| e.slot).collect();
    slots.sort();
    assert_eq!(slots, [0, 1]);
}

#[test]
fn wired_items_counts_up_to_the_highest_slot() {
    let mut g = GraphDoc::new();
    let s = g.add_node(NodeDoc::new("trial.noise"));
    let n = g.add_node(NodeDoc::new("trial.stack"));
    let inputs = ["layers", "layer_masks"];
    assert_eq!(wired_items(&g, n, &inputs), 0);
    for (port, slot) in [("layers", 0), ("layers", 1), ("layer_masks", 3)] {
        g.connect(Edge {
            from: PortRef::new(s, "height"),
            to: PortRef::new(n, port),
            slot,
        })
        .unwrap();
    }
    assert_eq!(
        wired_items(&g, n, &inputs),
        4,
        "a mask in slot 3 needs four items"
    );
    assert_eq!(wired_items(&g, n, &["layers"]), 2);
    assert_eq!(wired_items(&g, s, &inputs), 0, "wires into another node");
}

#[test]
fn tables_map_to_cells_and_back() {
    static COLS: &[ParamSpec] = &[
        ParamSpec::new("name", "Name", ParamKind::Text),
        ParamSpec::float("size", "Size", 0.0, 100.0, 10.0),
        ParamSpec::new(
            "n",
            "N",
            ParamKind::Int {
                min: 0,
                max: 5,
                default: 1,
            },
        ),
        ParamSpec::new("on", "On", ParamKind::Bool { default: true }),
        ParamSpec::new(
            "k",
            "K",
            ParamKind::Enum {
                options: &[("a", "A"), ("b", "B")],
                default: "a",
            },
        ),
        ParamSpec::new("ang", "Angle", ParamKind::Angle { default: 0.0 }),
        ParamSpec::new("seed", "Seed", ParamKind::Seed),
    ];
    let cols: Vec<_> = COLS.iter().map(table_column).collect();
    assert_eq!(cols.len(), COLS.len());
    let rows = vec![Params::new().with("name", ParamValue::Text("x".into()))];
    let mut cells = table_cells(COLS, &rows);
    assert_eq!(cells[0][0], Cell::Text("x".into()));
    assert_eq!(cells[0][1], Cell::Float(10.0));
    assert_eq!(cells[0][4], Cell::Choice(0));
    assert_eq!(
        cells[0][6],
        Cell::Text("Seed".into()),
        "read-only kinds show their type"
    );
    cells[0][1] = Cell::Float(500.0);
    cells[0][2] = Cell::Int(3);
    cells[0][3] = Cell::Bool(false);
    cells[0][4] = Cell::Choice(1);
    cells[0][5] = Cell::Float(45.0);
    cells.push(vec![Cell::Text("y".into())]);
    let back = table_rows(COLS, &cells, &rows);
    assert_eq!(back.len(), 2);
    assert_eq!(
        back[0].get("size"),
        Some(&ParamValue::Float(100.0)),
        "clamped"
    );
    assert_eq!(back[0].get("n"), Some(&ParamValue::Int(3)));
    assert_eq!(back[0].get("on"), Some(&ParamValue::Bool(false)));
    assert_eq!(back[0].get("k"), Some(&ParamValue::Enum("b".into())));
    assert_eq!(back[0].get("ang"), Some(&ParamValue::Angle(45.0)));
    assert_eq!(back[0].get("seed"), Some(&ParamValue::Seed(0)));
    assert_eq!(back[1].get("name"), Some(&ParamValue::Text("y".into())));
    // a new row's cells are the declared defaults (size 10 and n 1, not the widget's zeros)
    let fresh = default_cells(COLS);
    assert_eq!(fresh[1], Cell::Float(10.0));
    assert_eq!(fresh[2], Cell::Int(1));
    assert_eq!(fresh[3], Cell::Bool(true));
    let added = table_rows(COLS, &[fresh], &[]);
    assert_eq!(added[0].get("size"), Some(&ParamValue::Float(10.0)));
    assert_eq!(added[0].get("on"), Some(&ParamValue::Bool(true)));
    assert_eq!(cell_value(&COLS[0], &Cell::Int(1)), None);
    assert_eq!(
        table_cell(&COLS[3], &ParamValue::Bool(true)),
        Cell::Bool(true)
    );
}

/// A person does not see the hidden columns, and an edit keeps their values.
#[test]
fn hidden_columns_stay_with_their_row() {
    const fn whole(id: &'static str) -> ParamSpec {
        ParamSpec::new(
            id,
            id,
            ParamKind::Int {
                min: 0,
                max: 9,
                default: 0,
            },
        )
    }
    static COLS: &[ParamSpec] = &[whole("a"), whole("h").ui(UiHint::Hidden), whole("b")];
    assert_eq!(shown_columns(COLS).count(), 2);
    let row = |a, h, b| {
        Params::new()
            .with("a", ParamValue::Int(a))
            .with("h", ParamValue::Int(h))
            .with("b", ParamValue::Int(b))
    };
    let rows = [row(1, 2, 3), row(4, 5, 6)];
    let mut cells = table_cells(COLS, &rows);
    assert_eq!(cells[1], [Cell::Int(4), Cell::Int(6)]);
    cells[1][1] = Cell::Int(7);
    assert_eq!(
        table_rows(COLS, &cells, &rows),
        [row(1, 2, 3), row(4, 5, 7)]
    );
}

/// The panel has one row of a long table; short tables and other values are complete.
#[test]
fn a_long_table_is_not_copied_for_the_panel() {
    static COLS: &[ParamSpec] = &[ParamSpec::float("x", "X", 0.0, 9.0, 1.0)];
    static PARAMS: &[ParamSpec] = &[
        ParamSpec::new(
            "t",
            "T",
            ParamKind::Table {
                columns: COLS,
                max_rows: 5000,
            },
        ),
        ParamSpec::float("v", "V", 0.0, 9.0, 1.0),
    ];
    static SPEC: NodeSpec = NodeSpec {
        params: PARAMS,
        ..NodeSpec::new("t.long", "Long", "Test")
    };
    let node = |n: usize| {
        let mut nd = NodeDoc::new("t.long");
        nd.params
            .set("t", ParamValue::List(vec![Params::defaults(COLS); n]));
        nd.params.set("v", ParamValue::Float(3.0));
        nd
    };
    let short = node(MOST_ROWS_SHOWN);
    assert_eq!(for_display(&SPEC, &short), short);
    let long = node(MOST_ROWS_SHOWN + 1);
    assert_eq!(for_display(&SPEC, &long), node(1));
    assert!(long_table(&PARAMS[0], &long.params).is_some());
}

#[test]
fn knot_tables_edit_paths() {
    let mut p = PathSet::default();
    assert_eq!(paths_summary(&p), "No paths yet");
    p.paths.push(PathCurve {
        knots: vec![Knot::at(glam::DVec2::new(1.0, 2.0))],
        closed: false,
        ..Default::default()
    });
    assert_eq!(paths_summary(&p), "Open path · 1 knot");
    let cols = knot_columns(&["grade"]);
    assert_eq!(cols.len(), 5);
    let mut cells = knot_cells(&p, 0, &["grade"]);
    assert_eq!(cells[0][0], Cell::Float(1.0));
    assert_eq!(cells[0].len(), 5);
    // a strength above 1 (the River Valley template) stays: the table only clamps to its range
    assert_eq!(cols[3].kind.coerce(&Cell::Float(1.7)), Cell::Float(1.7));
    cells[0][2] = Cell::Float(8.0);
    cells[0][4] = Cell::Float(0.5);
    cells.push(vec![Cell::Float(10.0), Cell::Float(20.0)]);
    apply_knot_cells(&mut p, 0, &cells);
    let k = &p.paths[0].knots;
    assert_eq!(k.len(), 2);
    assert_eq!(k[0].width, 8.0);
    assert_eq!(k[0].attrs[0], 0.5);
    assert_eq!(k[1].pos, glam::DVec2::new(10.0, 20.0));
    assert_eq!(k[1].width, 8.0, "a new knot copies the last one");
    assert!(knot_cells(&p, 5, &[]).is_empty());
    apply_knot_cells(&mut p, 5, &cells); // no such path: nothing happens
    p.paths.push(PathCurve::default());
    assert_eq!(paths_summary(&p), "2 paths · 2 knots");
    apply_knot_cells(&mut p, 1, &[vec![Cell::Text("x".into())]]);
    assert_eq!(p.paths[1].knots[0].pos, glam::DVec2::ZERO);
}

#[test]
fn the_header_shows_the_lead_sentences_of_the_help() {
    let help = "Rain and rivers wear the ground down. Valleys form at the simulation resolution. \
                A third sentence, e.g. this one, stays in the guide.";
    assert_eq!(
        lead_sentences(help, 2),
        "Rain and rivers wear the ground down. Valleys form at the simulation resolution."
    );
    assert_eq!(
        lead_sentences(help, 1),
        "Rain and rivers wear the ground down."
    );
    assert_eq!(lead_sentences("One only.", 2), "One only.");
    assert_eq!(lead_sentences("No stop", 2), "No stop");
    assert_eq!(lead_sentences("", 2), "");
    // "e.g. this" does not end a sentence: a lower-case word follows
    assert_eq!(
        lead_sentences("Use a mask, e.g. a slope. Then build.", 1),
        "Use a mask, e.g. a slope."
    );
}

static FOLDED: &[ParamSpec] = &[
    ParamSpec::new(
        "mode",
        "Bedrock",
        ParamKind::Enum {
            options: &[("none", "None"), ("input", "Input")],
            default: "none",
        },
    )
    .group("Bedrock"),
    ParamSpec::float("rate", "Uplift rate", 0.0, 1.0, 0.5).group("Uplift"),
    ParamSpec::float("depth", "Mask depth", 0.0, 100.0, 20.0).group("Masks"),
    ParamSpec::new(
        "count",
        "Count",
        ParamKind::Int {
            min: 0,
            max: 10_000,
            default: 1200,
        },
    )
    .group("Count"),
    ParamSpec::new("on", "On", ParamKind::Bool { default: true }).group("Flags"),
    ParamSpec::new("tilt", "Tilt", ParamKind::Angle { default: 35.0 }).group("Tilt"),
];

#[test]
fn a_folded_header_shows_a_value_or_that_its_input_has_no_wire() {
    static INPUTS: &[terrane_core::spec::InputSpec] = &[
        terrane_core::spec::InputSpec::new("uplift", "Uplift", PortKind::Mask).optional(),
        terrane_core::spec::InputSpec::new("bedrock", "Bedrock", PortKind::Height).optional(),
    ];
    let mut spec = *trial().spec("trial.noise").expect("noise");
    spec.inputs = INPUTS;
    let mut eff = Params::new();
    let group =
        |name: &str| -> Vec<&ParamSpec> { FOLDED.iter().filter(|p| p.group == name).collect() };
    let none = |_: &str| false;
    let all = |_: &str| true;
    // a choice shows its label, also when its group is an input without a wire
    assert_eq!(folded_value(&spec, &group("Bedrock"), &eff, none), "None");
    // a number in a group of an input without a wire
    assert_eq!(
        folded_value(&spec, &group("Uplift"), &eff, none),
        NOT_CONNECTED
    );
    assert_eq!(folded_value(&spec, &group("Uplift"), &eff, all), "0.50");
    eff.set("depth", ParamValue::Float(20.0));
    assert_eq!(folded_value(&spec, &group("Masks"), &eff, none), "20.0");
    assert_eq!(folded_value(&spec, &group("Count"), &eff, none), "1,200");
    assert_eq!(folded_value(&spec, &group("Tilt"), &eff, none), "35.0°");
    // a check box has no short text: the header counts the rows
    assert_eq!(folded_value(&spec, &group("Flags"), &eff, none), "1");
    assert_eq!(folded_value(&spec, &[], &eff, none), "0");
}
