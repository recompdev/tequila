use super::*;

struct Folder(PathBuf);
impl Folder {
    fn new(name: &str) -> Folder {
        let folder =
            std::env::temp_dir().join(format!("tequila-overlays-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        Folder(folder)
    }

    fn put(&self, rel: &str, bytes: &[u8]) {
        let path = self.0.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, bytes).unwrap();
    }

    fn patch(&self, id: &str, ranges: &[Vec<u8>]) {
        self.put(
            &format!("mods/compat/{id}/patches/a.patch"),
            &lcp1_of(ranges),
        );
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn record(path: &str, offset: u64, old: &[u8], new: &[u8]) -> Vec<u8> {
    let mut record = (path.len() as u16).to_le_bytes().to_vec();
    record.extend_from_slice(path.as_bytes());
    record.extend_from_slice(&offset.to_le_bytes());
    record.extend_from_slice(&(new.len() as u32).to_le_bytes());
    record.extend_from_slice(&sha256(old));
    record.extend_from_slice(&sha256(new));
    record.extend_from_slice(new);
    record
}

fn lcp1_of(ranges: &[Vec<u8>]) -> Vec<u8> {
    let mut patch = lcp1::MAGIC.to_vec();
    patch.extend_from_slice(&(ranges.len() as u32).to_le_bytes());
    ranges
        .iter()
        .for_each(|range| patch.extend_from_slice(range));
    patch
}

fn parsed(data: &[u8]) -> Result<Vec<Range>, String> {
    lcp1::parse(data, sha256)
}

#[test]
fn sha256_is_sha256() {
    let hex: String = sha256(b"abc")
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(
        hex,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn a_patch_is_read_and_sorted() {
    let ranges = parsed(&lcp1_of(&[
        record("Sub\\Levels.RPF", 20, b"cd", b"CD"),
        record("sub/levels.rpf", 4, b"a", b"A"),
    ]))
    .unwrap();
    assert_eq!(
        ranges
            .iter()
            .map(|r| (r.file.as_str(), r.offset, &*r.bytes))
            .collect::<Vec<_>>(),
        [
            ("sub/levels.rpf", 4, &b"A"[..]),
            ("sub/levels.rpf", 20, &b"CD"[..]),
        ]
    );
}

#[test]
fn what_is_not_a_whole_safe_patch_is_refused() {
    let good = lcp1_of(&[record("a.rpf", 0, b"ab", b"AB")]);
    assert!(parsed(&good).is_ok());
    let mut magic = good.clone();
    magic[0] = b'X';
    assert!(parsed(&magic).is_err());
    for cut in 0..good.len() {
        assert!(parsed(&good[..cut]).is_err(), "cut at {cut}");
    }
    assert!(parsed(&[&good[..], &[0]].concat()).is_err(), "trailing");
    let mut damaged = good.clone();
    *damaged.last_mut().unwrap() ^= 1;
    assert!(parsed(&damaged).unwrap_err().contains("damaged"));
    for path in [
        "../a.rpf",
        "a/../b.rpf",
        "/a.rpf",
        "\\a.rpf",
        "c:/a.rpf",
        "a//b.rpf",
        "./a.rpf",
        "a.dll",
        "a.rpf.exe",
        "a",
        "",
        "a /b.rpf",
    ] {
        assert!(
            parsed(&lcp1_of(&[record(path, 0, b"a", b"b")])).is_err(),
            "{path}"
        );
    }
    assert!(
        parsed(&lcp1_of(&[record("a.rpf", u64::MAX, b"ab", b"AB")])).is_err(),
        "overflow"
    );
    assert!(
        parsed(&lcp1_of(&[record("a.rpf", 0, b"", b"")])).is_err(),
        "empty range"
    );
    assert!(parsed(&lcp1_of(&[])).is_err(), "no ranges");
    assert!(
        parsed(&lcp1_of(&[
            record("a.rpf", 0, b"ab", b"AB"),
            record("a.rpf", 1, b"b", b"B")
        ]))
        .is_err(),
        "over itself"
    );
}

#[test]
fn the_limits_hold() {
    let many: Vec<_> = (0..=lcp1::MAX_RANGES as u64)
        .map(|i| record("a.rpf", i, b"a", b"b"))
        .collect();
    assert!(parsed(&lcp1_of(&many)).is_err());
    assert!(parsed(&lcp1_of(&many[..lcp1::MAX_RANGES])).is_ok());
    let large = vec![7; lcp1::MAX_RANGE + 1];
    assert!(parsed(&lcp1_of(&[record("a.rpf", 0, &large, &large)])).is_err());
    let part = &large[..lcp1::MAX_RANGE];
    let parts: Vec<_> = (0..5)
        .map(|i| record("a.rpf", i * lcp1::MAX_RANGE as u64, b"", part))
        .collect();
    assert!(parsed(&lcp1_of(&parts)).is_err());
}

#[test]
fn reads_get_the_patched_bytes_wherever_they_meet_a_range() {
    let stock: Vec<u8> = (0..64).collect();
    let ranges = parsed(&lcp1_of(&[
        record("a.rpf", 30, &stock[30..34], &[200; 4]),
        record("a.rpf", 10, &stock[10..18], &[100; 8]),
    ]))
    .unwrap();
    let mut patched = stock.clone();
    patched[10..18].fill(100);
    patched[30..34].fill(200);
    // Every read there is: before, into, out of, inside, exactly on, across one and both.
    for from in 0..stock.len() {
        for to in from..=stock.len() {
            let mut out = stock[from..to].to_vec();
            apply(&ranges, from as u64, &mut out);
            assert_eq!(out, patched[from..to], "{from}..{to}");
        }
    }
}

#[test]
fn only_patched_bytes_get_a_mark() {
    let a = parsed(&lcp1_of(&[record("a.rpf", 10, b"abcd", b"ABCD")])).unwrap();
    let b = parsed(&lcp1_of(&[record("a.rpf", 10, b"abcd", b"WXYZ")])).unwrap();
    assert_eq!((mark(&a, 0, 10), mark(&a, 14, 100)), (0, 0));
    assert_ne!(mark(&a, 13, 1), 0);
    assert_ne!(mark(&a, 0, 100), mark(&b, 0, 100));
}

#[test]
fn a_patch_is_taken_whole_and_only_where_the_stock_bytes_are() {
    let (root, game) = (Folder::new("stock"), Folder::new("stock-game"));
    game.put("levels.rpf", b"0123456789");
    root.patch("good", &[record("levels.rpf", 2, b"23", b"AB")]);
    root.patch(
        "other-version",
        &[
            record("levels.rpf", 5, b"5", b"C"),
            record("levels.rpf", 7, b"x", b"D"),
        ],
    );
    root.patch("no-file", &[record("gone.rpf", 0, b"0", b"E")]);
    root.patch("too-far", &[record("levels.rpf", 9, b"9x", b"FG")]);
    let table = load(&root.0, &game.0);
    assert_eq!(table.len(), 1);
    assert_eq!(
        table["levels.rpf"]
            .iter()
            .map(|r| r.offset)
            .collect::<Vec<_>>(),
        [2]
    );
    assert_eq!(
        std::fs::read(game.0.join("levels.rpf")).unwrap(),
        b"0123456789"
    );
}

#[test]
fn the_second_of_two_mods_over_the_same_byte_is_refused() {
    let (root, game) = (Folder::new("conflict"), Folder::new("conflict-game"));
    game.put("levels.rpf", b"0123456789");
    root.patch("a", &[record("levels.rpf", 2, b"23", b"AA")]);
    root.patch(
        "b",
        &[
            record("levels.rpf", 8, b"8", b"B"),
            record("levels.rpf", 3, b"3", b"B"),
        ],
    );
    root.patch("c", &[record("levels.rpf", 4, b"4", b"C")]);
    let table = load(&root.0, &game.0);
    assert_eq!(
        table["levels.rpf"]
            .iter()
            .map(|r| (r.offset, r.bytes[0]))
            .collect::<Vec<_>>(),
        [(2, b'A'), (4, b'C')]
    );
}

#[test]
fn switched_off_patches_are_not_looked_at() {
    let (root, game) = (Folder::new("off"), Folder::new("off-game"));
    game.put("levels.rpf", b"0123");
    root.patch("a", &[record("levels.rpf", 0, b"0", b"A")]);
    assert_eq!(load(&root.0, &game.0).len(), 1);
    root.put("mods/compat/a/disabled.txt", b"");
    assert!(load(&root.0, &game.0).is_empty());
    std::fs::remove_file(root.0.join("mods/compat/a/disabled.txt")).unwrap();
    for marker in ["mods/all-off.txt", "native/mods/all-off.txt"] {
        root.put(marker, b"");
        assert!(load(&root.0, &game.0).is_empty(), "{marker}");
        std::fs::remove_file(root.0.join(marker)).unwrap();
    }
}

#[test]
fn the_engines_names_are_matched() {
    assert_eq!(key(r"g:\Levels.rpf").as_deref(), Some("levels.rpf"));
    assert_eq!(key(r"G:\\x\.\levels.rpf").as_deref(), Some("x/levels.rpf"));
    assert_eq!(key(r"t:\levels.rpf"), None);
}

/// A real patch against real game files, which are only read:
/// `LCP1_PATCH=<file> LCP1_GAME=<folder> cargo test ... real_patch -- --ignored --nocapture`
#[test]
#[ignore]
fn real_patch() {
    let (patch, game) = (
        std::env::var("LCP1_PATCH").unwrap(),
        PathBuf::from(std::env::var("LCP1_GAME").unwrap()),
    );
    let began = std::time::Instant::now();
    let ranges = read_patch(Path::new(&patch)).unwrap();
    let parsed = began.elapsed();
    let began = std::time::Instant::now();
    let fits = stock(&game, &ranges);
    println!(
        "ranges={} bytes={} parse={parsed:?} stock check={:?} {fits:?}",
        ranges.len(),
        ranges.iter().map(|r| r.bytes.len()).sum::<usize>(),
        began.elapsed()
    );
    fits.unwrap();
}
