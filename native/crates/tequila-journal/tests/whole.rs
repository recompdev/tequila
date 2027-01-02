//! A journal from its beginning to its end, as the engine uses it: one in a program's life, so all of it is one test.
use std::time::{Duration, Instant};

use tequila_journal::file::Journal;
use tequila_journal::kinds::{CardMemory, HeldUp};
use tequila_journal::{Options, Start, UNKNOWN, ends, fact, frame, is_on, note, start, wants};

#[test]
fn a_journal_from_beginning_to_end() {
    let folder = std::env::temp_dir().join(format!("tequila-journal-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let memory = |used| CardMemory { used, budget: 9, beside: 0, beside_budget: 0, moved_out: UNKNOWN };

    // Off: nothing is worked out.
    fn worked_out() -> u64 {
        panic!("worked out")
    }
    note!(CardMemory { used: worked_out(), budget: 0, beside: 0, beside_budget: 0, moved_out: 0 });
    fact("a", "b");
    frame(1, Instant::now());
    assert!(!is_on() && !wants::<CardMemory>());

    let options = Options::read(Some("1"), Some("frame"), Some("vram")).unwrap();
    let sample = move || {
        let CardMemory { used, budget, beside, beside_budget, moved_out } = memory(42);
        note!(CardMemory { used, budget, beside, beside_budget, moved_out });
    };
    let begin = |sample: Box<dyn FnMut() + Send>| Start {
        options: options.clone(),
        folder: folder.clone(),
        began: 1_767_100_000_000,
        ahead: 0,
        facts: vec![("game".into(), r"D:\Games\six".into())],
        lists: vec![],
        sample,
    };
    // One of before that nobody closed.
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("journal-old.tqj"), b"TQJ1").unwrap();
    let path = start(begin(Box::new(sample))).unwrap();
    assert!(path.ends_with("journal-2025-12-30-130640.tqj"), "{}", path.display());
    assert!(is_on() && wants::<CardMemory>() && wants::<HeldUp>());
    assert!(start(begin(Box::new(|| {}))).is_err(), "there is one already");

    for i in 1..=20 {
        frame(i, Instant::now());
        std::thread::sleep(Duration::from_millis(2));
    }
    std::thread::scope(|s| (0..4).for_each(|_| drop(s.spawn(|| (0..1000).for_each(|_| note!(CardMemory { used: 7, budget: 0, beside: 0, beside_budget: 0, moved_out: 0 }))))));
    fact("settings", "grass = far");
    fact("not available", "what picks the lamps at +0x1518430");
    let began = Instant::now();
    ends(Duration::from_secs(20));
    assert!(began.elapsed() < Duration::from_secs(10), "it did not say that it is done");
    assert!(!is_on());

    let j = Journal::read(std::fs::File::open(&path).unwrap()).unwrap();
    assert_eq!((j.fact("game"), j.fact("settings")), (Some("(a path)"), Some("grass = far")));
    let says = std::fs::read_to_string(path.with_extension("txt")).unwrap();
    assert!(says.split("Not measured").nth(1).is_some_and(|part| part.contains("not available: what picks the lamps at +0x1518430")), "{says}");
    let end = j.end.expect("it was closed");
    assert_eq!((end.written, end.dropped, j.cut), (j.records.len() as u64, 0, false));
    let used = j.rows("CardMemory", ["used"]);
    assert_eq!(used.iter().filter(|r| r.is == [Some(7.0)]).count(), 4000);
    let sampled = used.iter().filter(|r| r.is == [Some(42.0)]).count();
    assert!((2..=22).contains(&sampled), "{sampled}");
    assert_eq!(used.last().unwrap().frame, 20);
    assert!(std::fs::read_to_string(path.with_extension("txt")).unwrap().contains("What the journal cost"));
    let _ = std::fs::remove_dir_all(&folder);
}
