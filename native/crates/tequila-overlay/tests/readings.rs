use tequila_overlay::{Warp, WarpState, overlay};
use overlay::{Band, Panel, Row, Span, Tone};

#[path = "../src/readings.rs"]
mod readings;

#[test]
fn only_measured_values_reach_the_grid() {
    let line = |label, value| Row {
        band: Band::Plain,
        spans: [label, value].map(|text: &str| Span { column: 0, text: text.into(), tone: Tone::Value }).into(),
    };
    let mut panel = Panel { columns: 32, rows: vec![
        line("GPU", "87%  NaN MB/frame"), line("warp gpu", "0.00 ms  1.5 deg"), line("VRAM", "used 5.0 GB"),
        line("named by no pool", "64 MB"), line("the smaller ones", "1 MB"),
        Row { band: Band::Meter { parts: vec![], mark: None, thick: 4 }, spans: vec![] },
    ], tabs: Vec::new(), active_tab: 0 };
    readings::grid(&mut panel);
    assert_eq!(panel.rows.len(), 3);
    assert_eq!(panel.rows[0].spans[1].text, "87%");
    assert_eq!(panel.rows[0].spans[1].column, 29);
    assert_eq!(panel.rows[1].spans[0].text, "warp angle");
    assert_eq!(panel.rows[1].spans[1].text, "1.5 deg");
    assert_eq!(panel.rows[2].spans[1].text, "used 5.0 GB");
}

#[test]
fn the_hud_has_one_usage_bar_and_no_unmeasured_warp_time() {
    assert_eq!([readings::usage(0, 0), readings::usage(5, 10), readings::usage(12, 10)], [0.0, 0.5, 1.0]);
    let warp = Warp { state: WarpState::Active, with_fg: true, gpu_us: 0, age_ms: 13.2, warp_deg: 1.5 };
    assert_eq!(readings::detail(Some(warp)).as_deref(), Some("Age 13.2ms · 1.5°"));
    assert_eq!(readings::detail(Some(Warp { state: WarpState::Ready, ..warp })), None);
}

#[test]
fn what_nobody_names_is_the_rest_of_the_bar() {
    let gb = |n: u64| n << 30;
    let (part, bytes) = readings::rest([gb(6), gb(1)], gb(9), gb(12), 7.0 / 12.0).unwrap();
    assert!((part - 2.0 / 12.0).abs() < 1e-5 && bytes == gb(2));
    // (Usage can change between the two looks.)
    assert_eq!(readings::rest([gb(9), 1 << 20], gb(9), gb(12), 0.76), Some((0.0, 0)));
    assert_eq!([readings::rest([0, gb(1)], gb(9), gb(12), 0.0), readings::rest([gb(20), 0], gb(9), gb(12), 1.6)], [None, None]);
}
