//! Tests of the failure texts (`failure.rs`).

use super::*;
use terrane_core::ctx::EvalCtx;
use terrane_core::graph::{Edge, PortRef};
use terrane_core::node::Node;
use terrane_core::params::ParamValue;
use terrane_core::spec::{InputSpec, OutputSpec};

static ITEM: &[ParamSpec] = &[ParamSpec::float("opacity", "Opacity", 0.0, 1.0, 1.0)];
static PARAMS: &[ParamSpec] = &[
    ParamSpec::float("size", "Feature size", 0.0, 1.0, 0.5),
    ParamSpec::new(
        "rows",
        "Rows",
        ParamKind::Table {
            columns: ITEM,
            max_rows: 2,
        },
    ),
];
static SPEC: NodeSpec = NodeSpec {
    params: PARAMS,
    inputs: &[
        InputSpec::new("height", "Height", PortKind::Height),
        InputSpec::new("value", "Amount", PortKind::Scalar).optional(),
    ],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    maskable: true,
    primary: Some(("height", "height")),
    ..NodeSpec::new("t.shape", "Shape", "t")
};
struct Shape;
impl Node for Shape {
    fn spec(&self) -> &'static NodeSpec {
        &SPEC
    }
    fn eval(&self, _ctx: &mut EvalCtx) -> Result<(), NodeError> {
        Ok(())
    }
}
static RECEIVE: NodeSpec = NodeSpec {
    inputs: &[InputSpec::new("height", "Height", PortKind::Height)],
    outputs: &[OutputSpec::new("height", "Height", PortKind::Height)],
    ..NodeSpec::new(links::RECEIVE_TYPE, "Receive", "basic")
};
struct Receive;
impl Node for Receive {
    fn spec(&self) -> &'static NodeSpec {
        &RECEIVE
    }
    fn eval(&self, _ctx: &mut EvalCtx) -> Result<(), NodeError> {
        Ok(())
    }
}

/// Four Shape nodes in a chain, the third with the user's name "Ridge".
struct Rig {
    g: GraphDoc,
    reg: Registry,
    statuses: BTreeMap<NodeId, NodeStatusInfo>,
    ids: [NodeId; 4],
}

fn rig() -> Rig {
    let mut reg = Registry::new();
    reg.add(Shape);
    reg.add(Receive);
    assert!(reg.problems().is_empty(), "{:?}", reg.problems());
    let mut g = GraphDoc::new();
    let ids = [(); 4].map(|()| g.add_node(NodeDoc::new("t.shape")));
    for w in ids.windows(2) {
        g.edges.push(Edge {
            from: PortRef::new(w[0], "height"),
            to: PortRef::new(w[1], "height"),
            slot: 0,
        });
    }
    if let Some(n) = g.nodes.get_mut(&ids[2]) {
        n.label = Some("Ridge".into());
    }
    Rig {
        g,
        reg,
        statuses: BTreeMap::new(),
        ids,
    }
}

impl Rig {
    fn fail(&mut self, id: NodeId, error: NodeError) {
        let info = FailureInfo {
            error: error.clone(),
            res: 512,
            tile: None,
            backend: Backend::Cpu,
            at: UNIX_EPOCH + Duration::from_secs(1_798_366_272),
            since: Instant::now(),
            signature: 0,
        };
        self.statuses.insert(
            id,
            NodeStatusInfo {
                state: NodeState::Error(error.to_string()),
                failure: Some(info),
                ..Default::default()
            },
        );
    }

    fn block(&mut self, id: NodeId, by: NodeId) {
        self.statuses.insert(
            id,
            NodeStatusInfo {
                state: NodeState::Blocked(by),
                ..Default::default()
            },
        );
    }

    fn explain(&self, id: NodeId) -> Option<Explanation> {
        explain(&self.g, &self.reg, &self.statuses, id)
    }

    /// Short, where, why, how to fix and the action after `error` of the first node.
    fn texts(&mut self, error: NodeError) -> [String; 4] {
        let id = self.ids[0];
        self.fail(id, error);
        let e = self.explain(id).expect("an explanation");
        assert_eq!(e.status, Status::Error);
        assert_eq!(e.what, "Shape has no result.");
        assert_eq!(e.when.as_deref(), Some("0 s ago, in the 512 px preview"));
        [e.short, e.place, e.why, e.fix.unwrap_or_default()]
    }
}

#[test]
fn every_error_has_its_texts() {
    let mut r = rig();
    assert_eq!(
        r.texts(NodeError::MissingInput("height".into())),
        [
            "No Height input",
            "Shape, input Height",
            "The input Height has no wire.",
            "Connect a Height output to Height.",
        ]
    );
    assert_eq!(
        r.texts(NodeError::MissingInput("value".into()))[3],
        "Connect a Height, Mask or Scalar output to Amount."
    );
    assert_eq!(
        r.texts(NodeError::MissingInput("height (context)".into()))[2],
        "The input Height has no wire."
    );
    assert_eq!(
        r.texts(NodeError::MissingInput(framework::FX_MASK.into()))[1],
        "Shape, input Mask"
    );
    assert_eq!(
        r.texts(NodeError::bad_param("size", "must be above 0.")),
        [
            "Check Feature size",
            "Shape, setting Feature size",
            "The setting Feature size is not valid: must be above 0.",
            "Change Feature size, or reset the parameters.",
        ]
    );
    assert_eq!(
        r.texts(NodeError::bad_param("opacity", "x"))[1],
        "Shape, setting Opacity"
    );
    assert_eq!(
        r.texts(NodeError::OutOfBudget {
            bytes: (5 << 30) + (1 << 29)
        }),
        [
            "Not enough memory",
            "Shape",
            "The node needs 5.5 GB, which is more than the free memory.",
            "Use a lower preview resolution.",
        ]
    );
    assert_eq!(
        r.texts(NodeError::Io(
            "Shape: cannot open `a/b.png`: No such file or directory (os error 2)".into()
        )),
        [
            "File problem",
            "Shape",
            "Cannot open `a/b.png`: No such file or directory.",
            "Make sure that the file exists and that you can open it.",
        ]
    );
    assert_eq!(
        r.texts(NodeError::Failed("no output folder chosen".into())),
        [
            "Cannot compute",
            "Shape",
            "No output folder chosen.",
            "Change the settings or the inputs, then try again.",
        ]
    );
    for error in [
        NodeError::Contract("out of step".into()),
        NodeError::Panic("out of step".into()),
    ] {
        assert_eq!(
            r.texts(error),
            [
                "Node fault",
                "Shape",
                "The node has a fault: out of step.",
                "Try again. If it fails again, copy the details and report the problem.",
            ]
        );
    }
}

#[test]
fn a_cancelled_node_did_not_fail() {
    let mut r = rig();
    let id = r.ids[0];
    r.fail(id, NodeError::Cancelled);
    assert_eq!(r.explain(id), None);
    r.statuses.insert(
        id,
        NodeStatusInfo {
            state: NodeState::Cancelled,
            ..Default::default()
        },
    );
    assert_eq!(r.explain(id), None);
}

#[test]
fn unknown_ports_and_wired_ports_keep_the_message() {
    let mut r = rig();
    let t = r.texts(NodeError::MissingInput(
        "output `flow` of the upstream node".into(),
    ));
    assert_eq!(t[2], "Missing input `output flow of the upstream node`.");
    assert_eq!(t[1], "Shape");
    assert_eq!(r.texts(NodeError::bad_param("zzz", "bad"))[2], "Bad.");
    // the second node has a wire at Height
    let id = r.ids[1];
    r.fail(id, NodeError::MissingInput("height".into()));
    let e = r.explain(id).expect("an explanation");
    assert_eq!(e.why, "Missing input `Height`.");
    assert_eq!(e.place, "Shape, input Height");
}

#[test]
fn a_receive_without_a_send_names_its_channel() {
    let mut r = rig();
    let mut n = NodeDoc::new(links::RECEIVE_TYPE);
    n.params
        .set(links::CHANNEL_PARAM, ParamValue::Text("main".into()));
    let id = r.g.add_node(n);
    r.fail(id, NodeError::MissingInput("height".into()));
    let e = r.explain(id).expect("an explanation");
    assert_eq!(e.why, "No Send node has the channel `main`.");
}

#[test]
fn a_blocked_node_names_the_first_node_that_failed() {
    let mut r = rig();
    let [first, second, ridge, last] = r.ids;
    r.fail(first, NodeError::MissingInput("height".into()));
    for id in [second, ridge, last] {
        r.block(id, first);
    }
    for id in [second, last] {
        let e = r.explain(id).expect("an explanation");
        assert_eq!(e.status, Status::Warning);
        assert_eq!(e.short, "Shape failed");
        assert_eq!(e.place, "Shape, before this node");
        assert_eq!(
            e.why,
            "Shape failed, so this node has no result. The input Height has no wire."
        );
        assert_eq!(e.fix.as_deref(), Some("Repair Shape first."));
        assert_eq!(e.when.as_deref(), Some("0 s ago, in the 512 px preview"));
        assert_eq!(
            e.action,
            Some(("Select Shape".into(), FixAction::Select(first)))
        );
    }
    let e = r.explain(ridge).expect("an explanation");
    assert_eq!(e.what, "Ridge has no result.");
    // a damaged status with a ring of blocked nodes ends
    r.block(first, last);
    assert!(r.explain(last).is_some());
}

#[test]
fn a_failure_stays_while_the_node_computes_again() {
    let mut r = rig();
    let id = r.ids[0];
    r.fail(id, NodeError::Failed("x".into()));
    if let Some(s) = r.statuses.get_mut(&id) {
        s.state = NodeState::Computing;
    }
    assert!(r.explain(id).is_some());
    for state in [NodeState::Done, NodeState::Stale, NodeState::Idle] {
        if let Some(s) = r.statuses.get_mut(&id) {
            s.state = state;
        }
        assert_eq!(r.explain(id), None);
    }
}

#[test]
fn a_stored_setting_that_is_not_valid_needs_no_run() {
    let mut r = rig();
    let id = r.ids[0];
    if let Some(n) = r.g.nodes.get_mut(&id) {
        n.params.set("size", ParamValue::Float(f64::NAN));
    }
    let e = r.explain(id).expect("an explanation");
    assert_eq!(
        e.why,
        "The setting Feature size is not valid: not a finite number."
    );
    assert_eq!(e.when, None);
    assert_eq!(
        e.action,
        Some(("Reset parameters".into(), FixAction::ResetParams))
    );
    let labels: Vec<&str> = e.rows().iter().map(|(l, _)| *l).collect();
    assert_eq!(labels, ["What", "Where", "Why", "How to fix"]);
}

#[test]
fn an_unknown_type_has_no_fix() {
    let mut r = rig();
    let id = r.g.add_node(NodeDoc::new("x.gone"));
    let e = r.explain(id).expect("an explanation");
    assert_eq!(
        e.why,
        "The node type `x.gone` is not installed. The node is kept as it is."
    );
    assert_eq!((e.fix, e.action), (None, None));
    let issue = Issue {
        node: Some(id),
        status: Status::Error,
        text: "contract error: unknown type".into(),
        cause: Some(NodeError::Contract("unknown type".into())),
    };
    assert_eq!(issue_text(&r.g, &r.reg, &issue), e.why);
}

#[test]
fn text_for_developers_is_removed() {
    let r = rig();
    let p = |m: &str| plain(&r.g, &r.reg, m);
    let region = terrane_core::region::Region::on_grid(1.0, 0, 0, 4, 4);
    assert_eq!(
        p(&format!("crop: {region:?} is not inside {region:?}")),
        "crop: ... is not inside ..."
    );
    assert_eq!(p(&format!("no node {:?}", r.ids[2])), "no node Ridge");
    assert_eq!(p("no node NodeId(99)"), "no node Node 99");
    assert_eq!(p("port Some(NodeId(1))"), "port ...");
    assert_eq!(p("disk full (os error 28), stop"), "disk full, stop");
    // file names and normal words stay
    for same in [
        "cannot open `Some(1) { a }.png`",
        "Region is empty (see File)",
        "the Region { is open",
        "Größe: 3 × 4 px",
    ] {
        assert_eq!(p(same), same);
    }
}

#[test]
fn copied_details_have_every_row_the_time_and_the_message() {
    let mut r = rig();
    let [first, second, ..] = r.ids;
    r.fail(first, NodeError::MissingInput("height".into()));
    r.block(second, first);
    if let Some(f) = r.statuses.get_mut(&first).and_then(|s| s.failure.as_mut()) {
        f.tile = Some([2048, 1024]);
    }
    let text = details(&r.g, &r.reg, &r.statuses, first, str::to_string).expect("details");
    let version = env!("CARGO_PKG_VERSION");
    assert_eq!(
        text,
        format!(
            "What: Shape has no result.\n\
             Where: Shape, input Height, tile at x 2048, y 1024\n\
             When: 0 s ago, in the 512 px preview (2026-12-27 10:11:12 UTC)\n\
             Why: The input Height has no wire.\n\
             How to fix: Connect a Height output to Height.\n\
             Terrane {version}, t.shape, node {}, CPU: missing input `height`\n",
            first.0
        )
    );
    // a blocked node reports the first node that failed
    let text = details(&r.g, &r.reg, &r.statuses, second, str::to_string).expect("details");
    assert!(text.contains("Where: Shape, before this node\n"), "{text}");
    assert!(text.contains(&format!("node {}, CPU", first.0)), "{text}");
    assert_eq!(
        details(&r.g, &r.reg, &r.statuses, r.ids[3], str::to_string),
        None
    );
}

#[test]
fn ages_and_dates() {
    let s = Duration::from_secs;
    assert_eq!(age(s(59)), "59 s");
    assert_eq!(age(s(60)), "1 min");
    assert_eq!(age(s(3599)), "59 min");
    assert_eq!(age(s(7300)), "2 h");
    assert_eq!(utc(UNIX_EPOCH), "1970-01-01 00:00:00 UTC");
    assert_eq!(utc(UNIX_EPOCH + s(951_782_399)), "2000-02-28 23:59:59 UTC");
    assert_eq!(utc(UNIX_EPOCH + s(951_782_400)), "2000-02-29 00:00:00 UTC");
    assert_eq!(gigabytes(1), 0.1);
}

/// The picture of a card fails outside the main preview: the texts are the same.
#[test]
fn a_failed_card_picture_has_the_same_texts() {
    let mut r = rig();
    let [a, b, ..] = r.ids;
    let run = CardRun {
        res: 256,
        backend: Backend::Cpu,
        at: UNIX_EPOCH,
        since: Instant::now(),
    };
    let missing = NodeError::MissingInput("height".into());
    let add = |r: &mut Rig, id, e: &EvalError| {
        r.statuses.clear();
        add_card_failure(&mut r.statuses, &r.g, &r.reg, id, e, run);
    };
    let own = EvalError::Node {
        node: a,
        error: missing.clone(),
    };
    add(&mut r, a, &own);
    let e = r.explain(a).expect("the node failed");
    assert_eq!(
        (e.short.as_str(), e.status),
        ("No Height input", Status::Error)
    );
    assert_eq!(e.when.as_deref(), Some("0 s ago, in the 256 px preview"));
    // a node before it: both are explained
    add(&mut r, b, &own);
    assert_eq!(
        r.explain(a).map(|e| e.short).as_deref(),
        Some("No Height input")
    );
    let e = r.explain(b).expect("the node waits");
    assert_eq!(
        (e.short.as_str(), e.status),
        ("Shape failed", Status::Warning)
    );
    assert!(
        e.why.ends_with("The input Height has no wire."),
        "{}",
        e.why
    );
    // the engine did not say why the first one failed
    add(&mut r, b, &EvalError::Blocked { node: b, by: a });
    let why = r.explain(b).expect("the node waits").why;
    assert_eq!(why, "Shape failed, so this node has no result.");
    // an error of the request, and a cancelled one
    add(&mut r, a, &EvalError::NoNode(a));
    let e = r.explain(a).expect("no result");
    assert_eq!(e.short, "Cannot compute");
    assert!(!e.why.contains("NodeId"), "{}", e.why);
    add(&mut r, a, &EvalError::Cancelled);
    assert_eq!(r.explain(a), None);
}
