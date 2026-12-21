//! Tests of the graph canvas (`canvas.rs`).

use super::*;

#[test]
fn chips_and_times() {
    assert_eq!(res_chip(1024), "1K");
    assert_eq!(res_chip(512), "512");
    assert_eq!(format_ms(1500.0), "1.5 s");
    assert_eq!(format_ms(12.4), "12 ms");
    assert_eq!(cat_word("landform"), "Landform");
    assert_eq!(cat_word("trial"), "Trial");
    assert_eq!(port_target(Side::In, "height"), "in:height");
    assert_eq!(port_target(Side::Out, "height"), "out:height");
}
