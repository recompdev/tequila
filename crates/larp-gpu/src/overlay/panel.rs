//! F10 renderer regression tests. Match the HLE menu's 76-column grid with
//! one column of padding on each side and 14 visible controls.

use crate::overlay::{
    Band, Look, Panel, Row, Span, Tone,
    canvas::{Canvas, FontStyle},
    raster,
    tequila_ui::{MenuModel, RowControl, TelemetrySnapshot, render_menu},
    theme::glass_theme,
};

#[test]
fn picture_controls_and_nr_status_fit_the_grid_and_glass_menu() {
    // Include the NIS display value even on builds whose settings table
    // still offers only RCAS and CAS.
    let controls = [
        ("DLSS sharpener", "NVIDIA NIS"),
        ("Upscaler sharpening", "1.0"),
        ("RR Mode", "Follow upscaler"),
        ("RR Preset", "E"),
        ("Exposure (EV)", "+0.25 EV"),
        ("HDR peak brightness", "10000"),
        ("HDR black level", "100"),
        ("HDR brightness", "100"),
        ("HDR HUD brightness", "500"),
        ("HDR Brightness Multiplier", "4.00x"),
        ("HDR Tone Mapper", "RenoDX"),
        ("Gamma", "30"),
        ("Neural Rendering resolution", "default (70% Quality)"),
        ("Neural Rendering (DLSS 5)", "on"),
    ];
    let span = |column, text: &str, tone| Span { column, text: text.into(), tone };
    let rule = Row { band: Band::Rule, spans: vec![] };
    let mut rows = vec![
        Row {
            band: Band::Title,
            spans: vec![span(1, "Settings", Tone::Heading), span(30, "[Picture]", Tone::Value)],
        },
        rule.clone(),
    ];
    for (i, (label, value)) in controls.iter().enumerate() {
        rows.push(Row {
            band: if i + 1 == controls.len() { Band::Selected } else { Band::Plain },
            spans: vec![
                span(2, label, Tone::Text),
                span(34, &format!("< {value} >"), Tone::Value),
                span(60, "now", Tone::Now),
            ],
        });
    }
    rows.push(rule.clone());
    let status = "openNR paused: unlocked FG GPU hang risk. Force: LARP_NR_DIRECT_LEGACY=1";
    for text in ["Off by default.", "", "Applies now.", "", status] {
        rows.push(Row { band: Band::Plain, spans: vec![span(1, text, Tone::Text)] });
    }
    rows.push(rule);
    let panel = Panel { columns: 76, rows, tabs: Vec::new(), active_tab: 0 };
    for row in &panel.rows {
        let mut end = 0;
        for s in &row.spans {
            assert!(end < s.column, "{row:?}");
            end = s.column + s.text.chars().count() as u16;
            assert!(end < panel.columns, "{row:?}");
        }
    }
    let legacy = raster(&panel, Look::menu(1));
    assert_eq!(legacy.pixels.len(), (legacy.width * legacy.height) as usize);
    let model = MenuModel::from_panel(&panel, TelemetrySnapshot::default()).unwrap();
    assert_eq!(model.status_note, status);
    assert_eq!(model.rows.len(), controls.len());
    for (w, h) in [(1280, 720), (1920, 1080), (3440, 1440), (3840, 2160)] {
        let (canvas, layout) = render_menu(&model, w, h, glass_theme()).unwrap();
        assert!(canvas.width <= w && canvas.height <= h);
        assert_eq!(layout.row_rects.len(), controls.len());
        let s = layout.scale;
        for ((row, rect), (label, value)) in model.rows.iter().zip(&layout.row_rects).zip(controls) {
            assert_eq!(row.label, label);
            assert_eq!(row.control, RowControl::SegmentedEdit { value: value.into() });
            assert!(rect.bottom() < layout.left_card.bottom());
            // Use the painter's font metrics and reserve both chevrons.
            let font = if row.selected { FontStyle::UiSemi } else { FontStyle::Ui };
            assert!(Canvas::measure_text(font, 14.0 * s, label).0 <= 0.44 * rect.w - 24.0 * s, "{label}");
            assert!(Canvas::measure_text(FontStyle::UiBold, 13.0 * s, value).0 <= 0.415 * rect.w - 42.0 * s, "{value}");
        }
        let width = layout.right_status.w - 36.0 * s;
        let lines = Canvas::wrap_text(FontStyle::UiSemi, 12.5 * s, status, width, 3);
        assert_eq!(lines.join(" "), status);
        assert!(lines.iter().all(|line| Canvas::measure_text(FontStyle::UiSemi, 12.5 * s, line).0 <= width));
    }
}
