use super::*;

fn at(x: f64) -> DVec2 {
    DVec2::new(x, 0.0)
}

fn point(x: f64, people: f64, row: Option<usize>) -> Live {
    Live {
        pos: at(x),
        kind: (people > 0.0).then(|| Kind::of_people(people)),
        people,
        row,
        ..Live::default()
    }
}

#[test]
fn a_place_with_a_row_is_one_mark() {
    let rows = [
        Row::new(at(10.0), What::People(2000.0)),
        Row::new(at(50.0), What::Deleted),
        Row::new(at(60.0), What::Kind(Kind::City)),
    ];
    // the third point is a ruin
    let points = [
        point(10.0, 2000.0, Some(0)),
        point(90.0, 60.0, None),
        point(95.0, 0.0, None),
    ];
    let m = marks_of(&rows, &points, true, 400.0);
    assert_eq!(m.len(), 4);
    assert_eq!((m[0].kind, m[0].people), (Kind::Town, Some(2000.0)));
    assert!(m[1].deleted());
    assert!(m[2].in_water && !m[0].in_water);
    assert_eq!((m[3].row, m[3].kind), (None, Kind::Hamlet));
}

/// After an edit the marks are right at once, before the node has run again.
#[test]
fn the_marks_do_not_wait_for_the_next_result() {
    let points = [
        point(10.0, 300.0, None),
        point(90.0, 60.0, None),
        point(95.0, 0.0, None),
    ];
    let (mut rows, _) = rows::keep(&[], &points, 400.0);
    assert_eq!(rows.len(), 3);
    rows[1].pos = at(40.0);
    rows.push(Row::new(at(70.0), What::Kind(Kind::Town)));
    let m = marks_of(&rows, &points, false, 400.0);
    let seen: Vec<_> = m.iter().map(|m| (m.pos.x, m.people)).collect();
    let want = [
        (10.0, Some(300.0)),
        (40.0, Some(60.0)),
        (70.0, Some(2000.0)),
    ];
    assert_eq!(seen, want);
    assert!(m.iter().all(|m| m.row.is_some()));
}

#[test]
fn an_arrow_key_goes_to_the_next_place_in_its_direction() {
    let far = Vec2::splat(f32::NAN);
    let p = [vec2(0.0, 0.0), vec2(50.0, 5.0), vec2(20.0, 60.0), far];
    assert_eq!(next_in(&p, p[0], vec2(1.0, 0.0)), Some(1));
    assert_eq!(next_in(&p, p[0], vec2(0.0, 1.0)), Some(2));
    assert_eq!(next_in(&p, p[1], vec2(-1.0, 0.0)), Some(0));
    assert_eq!(next_in(&p, p[0], vec2(-1.0, 0.0)), None);
    assert_eq!(nearest(&p, vec2(45.0, 0.0)), Some(1));
}

#[test]
fn many_marks_are_smaller() {
    let view = 1024.0 * 496.0;
    assert_eq!(size_for(view, 0), 1.0);
    assert_eq!(size_for(view, 300), 1.0);
    let many = size_for(view, 2000);
    assert!((0.4..0.6).contains(&many), "{many}");
    assert_eq!(size_for(view, 20_000), 0.4);
}

#[test]
fn keep_twice_changes_nothing() {
    let points = [point(10.0, 300.0, None), point(90.0, 0.0, None)];
    let before = [Row::new(at(50.0), What::Deleted)];
    let (rows, new_index) = rows::keep(&before, &points, 400.0);
    assert_eq!((rows.len(), new_index), (3, vec![2]));
    let again = [point(10.0, 300.0, Some(0)), point(90.0, 0.0, Some(1))];
    assert_eq!(rows::keep(&rows, &again, 400.0).0, rows);
}

/// The rows of the tool are the rows of the action Keep places of Settlements.
#[test]
fn the_tool_keeps_what_the_action_keeps() {
    use std::sync::Arc;
    use terrane_core::ctx::{MemBackend, ViewInfo};
    use terrane_core::field::{Field, FieldKind};
    use terrane_core::node::{ActionResult, Node};
    use terrane_core::params::{ParamValue, Params};
    use terrane_core::region::DRect;
    use terrane_core::world::WorldInfo;
    use terrane_pack_resources::settlements::{KEEP_PLACES, Settlements};

    // a plain that rises from the sea
    let world = WorldInfo {
        rect: DRect::new(DVec2::ZERO, DVec2::splat(8000.0)),
        ..WorldInfo::default()
    };
    let r = world.grid_region(256);
    let land = Arc::new(Field::from_fn(FieldKind::Height, r, |x, y, _| {
        let (x, y) = (f64::from(x) * r.px, f64::from(y) * r.px);
        (x * 0.02 - 20.0 + 6.0 * (y / 700.0).sin()) as f32
    }));
    let run = |params: &Params| {
        let b = || {
            MemBackend::new(Settlements.spec(), r)
                .with_world(world.clone())
                .with_params(params)
                .unwrap()
                .input("height", land.clone())
        };
        let state = b().run_prepare(&Settlements).unwrap();
        let mut eval = b().global(state);
        eval.run(&Settlements).unwrap();
        let Some(Data::Points(p)) = eval.outputs().get("places").cloned() else {
            panic!("no places")
        };
        let done = b().run_action(&Settlements, KEEP_PLACES, ViewInfo::default(), None);
        let Ok(ActionResult::ParamEdits(e)) = done else {
            panic!("no edits")
        };
        (rows::live(&p), rows::read(&e[0].value))
    };
    let check = |params: &Params, before: &[Row]| {
        let (points, action) = run(params);
        let only_mine = params.choice("come_from").is_ok_and(|v| v == "mine");
        let years = rows::kept_year(before, params.float("years").unwrap(), only_mine);
        let tool = rows::keep(before, &points, years).0;
        assert_eq!(tool.len(), action.len());
        for (i, (a, b)) in tool.iter().zip(&action).enumerate() {
            assert!(a.is_like(b), "{i}: {a:?} {b:?}");
        }
        tool
    };
    let with = |years: f64, rows: &[Row]| {
        Params::new()
            .with("years", ParamValue::Float(years))
            .with("my_places", rows::write(rows))
    };
    check(&with(0.0, &[]), &[]);
    let mut rows = check(&with(300.0, &[]), &[]);
    assert!(rows.len() > 3, "{}", rows.len());
    // a copy of a kept place does not count, a deleted place does
    let one = |kept: i64| {
        let p = Params::new()
            .with("number", ParamValue::Int(1))
            .with("kept", ParamValue::Int(kept));
        rows::read(&ParamValue::List(vec![p])).remove(0)
    };
    let mut two = [one(300), one(700)];
    assert_eq!(rows::kept_year(&two, 100.0, true), 300.0);
    two[1].what = What::Deleted;
    assert_eq!(rows::kept_year(&two, 100.0, true), 700.0);
    assert_eq!(rows::kept_year(&two[..0], 100.0, true), 100.0);
    // with My places only, the kept year stays
    for years in [100.0, 200.0, 600.0] {
        let mine = with(years, &rows).with("come_from", ParamValue::Enum("mine".into()));
        let again = check(&mine, &rows);
        assert_eq!(rows::kept_year(&again, years, true), 300.0);
        assert_eq!(rows::kept_year(&again, years, false), years);
        assert!(again.iter().zip(&rows).all(|(a, b)| a.is_like(b)));
    }
    // a moved, a deleted and a fixed place, a new one, and one in the sea; then more years
    rows[0].pos.y += 300.0;
    rows[1].what = What::Deleted;
    rows[2].what = What::Kind(Kind::Town);
    rows.push(Row::new(DVec2::new(5000.0, 5000.0), What::ByItself));
    rows.push(Row::new(DVec2::new(100.0, 4000.0), What::Kind(Kind::City)));
    check(&with(500.0, &rows), &rows);
}
