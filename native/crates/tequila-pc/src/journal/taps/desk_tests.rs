//! The journal's tests that need the recorder's desk ([`super::Desk`]).
use super::*;
use crate::render::lives::{self, Bytes, For};
use crate::render::{listing, lists};

/// The ear has what a dispatch is given through a table made for it alone whose entries are views the engine keeps: constants of 64 bytes there, by both ways.
/// (Called in the middle of [`super::reads`], which has such a table bound.)
pub(super) fn the_ear_has(d: &mut Desk, constants: u64) {
    let _alone = lives::WATCHER.lock().unwrap_or_else(|e| e.into_inner());
    lives::ask(false, true);
    lives::frame(|| 1);
    d.raise(engine::table_bits(2));
    // SAFETY: the context is as the test left it, and this is its thread.
    unsafe { d.rec.dispatch([1, 1, 1], None) };
    d.results(1);
    (2..5).for_each(|n| lives::frame(|| n));
    let heard: Vec<Bytes> = lives::take().iter().flat_map(|f| f.bytes.iter().flatten().copied()).filter(|b| b.at == constants).collect();
    for what in [For::Constants, For::Reads] {
        assert!(heard.contains(&Bytes { what, at: constants, card: false, len: 64, program: 0xc0de }), "{what:?}: {heard:?}");
    }
}

/// Lists of frames in a row, without pictures: each has a file, and then none is open.
#[test]
fn lists_of_several_frames_are_written_one_behind_the_other() {
    let Some(mut d) = Desk::new("lists", &[], &[]) else { return };
    let folder = std::env::temp_dir().join(format!("tequila-lists-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let files: Vec<_> = (0..3).map(|n| folder.join(format!("f{n}"))).collect();
    files.iter().for_each(|f| lists::ask(f));
    assert_eq!(lists::open(), 3);
    // SAFETY: the context's thread.
    unsafe {
        // The first frame's end begins one; each of the next ones ends it and begins the next.
        lists::frame(&mut d.rec);
        for n in 0..3 {
            assert!(listing::on() && lists::written_down(), "{n}");
            lists::frame(&mut d.rec);
        }
        assert!(!listing::on() && !lists::written_down());
        (0..9).for_each(|_| lists::frame(&mut d.rec));
    }
    let began = Instant::now();
    while lists::open() != 0 && began.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(20));
    }
    d.quiet();
    assert_eq!(lists::open(), 0);
    for n in 0..3 {
        assert_eq!(std::fs::read_to_string(folder.join(format!("f{n}-list.txt"))).unwrap(), "RAN \n");
    }
    let _ = std::fs::remove_dir_all(&folder);
}
