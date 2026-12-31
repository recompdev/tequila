use std::sync::Arc;

use tequila_overlay::overlay::{self, Band, Panel, Row, Span, Tone};

fn panel() -> Panel {
    Panel { columns: 12, rows: vec![Row { band: Band::Plain, spans: vec![Span { column: 0, text: "shown".into(), tone: Tone::Value }] }], tabs: Vec::new(), active_tab: 0 }
}

#[test]
fn nothing_is_laid_while_no_panel_shows_and_a_panel_comes_back_at_once() {
    const SIZE: [u32; 2] = [1920, 1080];
    assert!(overlay::lay(SIZE).is_empty());
    for _ in 0..2 {
        overlay::show_at_top(panel());
        let laid = overlay::lay(SIZE);
        assert_eq!(laid.len(), 1);
        let again = overlay::lay(SIZE);
        assert!(Arc::ptr_eq(&laid[0].image, &again[0].image), "not painted twice");
        overlay::hide_top();
        assert!((0..3).all(|_| overlay::lay(SIZE).is_empty()));
        assert_eq!(Arc::strong_count(&laid[0].image), 2, "nobody but the two above keeps it");
    }
}
