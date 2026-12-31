//! What nobody sees costs nothing, and what has not changed is not painted again. (One test: the panels are the whole program's.)
use std::sync::Arc;

use tequila_overlay::overlay::{self, Band, Panel, Row, Span, Tone};

#[test]
fn nothing_is_painted_unless_a_panel_shows_and_has_changed() {
    let panel = |text: &str| Panel { columns: 12, rows: vec![Row { band: Band::Plain, spans: vec![Span { column: 0, text: text.into(), tone: Tone::Value }] }], tabs: Vec::new(), active_tab: 0 };
    let lay = || overlay::lay([1920, 1080]);
    assert!(!overlay::any_visible() && lay().is_empty());
    overlay::show(panel("60 fps"));
    let first = lay();
    assert_eq!(first.len(), 1);
    assert!((0..100).all(|_| Arc::ptr_eq(&lay()[0].image, &first[0].image)), "the same picture as long as it says the same");
    overlay::show(panel("61 fps"));
    let second = lay();
    assert!(second[0].image.texels != first[0].image.texels);
    overlay::hide();
    assert!(!overlay::any_visible() && lay().is_empty());
}
