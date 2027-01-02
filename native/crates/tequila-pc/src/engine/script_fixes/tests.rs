use std::cell::Cell;

use super::rows::{EVERY, FIXES, Fix, apply, of, parse};
use super::*;
use crate::engine::title_code::image::Image;

const SCRIPT: u32 = 0x1234_5678;

fn fix(name: &str) -> &'static Fix {
    FIXES.iter().find(|fix| fix.name == name).unwrap()
}

/// Code of a script, no two places alike within 256 bytes.
fn code(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i * 7 + i / 256) as u8).collect()
}

/// A row for `code` that puts `to` at `at`, in a function from 32 bytes before to 32 behind.
fn row(name: &str, script: u32, code: &[u8], at: usize, to: &str) -> String {
    let from: String = code[at..at + to.len() / 2].iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "[[row]]\nfix = \"{name}\"\nscript = {script:#x}\ncode_len = {}\nfunction = {:#x}\nfunction_len = 64\nblake3 = \"{}\"\nedits = [\n    {{ at = {at}, from = \"{from}\", to = \"{to}\" }}, # one\n]\n",
        code.len(),
        at - 32,
        blake3::hash(&code[at - 32..at + 32]).to_hex(),
    )
}

/// What comes of each row of `text` over `code`.
fn run(text: &str, code: &mut [u8]) -> Vec<bool> {
    let mut told = Vec::new();
    apply(&parse(text).unwrap(), code, |_, done| told.push(done));
    told
}

#[test]
fn the_tables_are_whole() {
    let rows = parse(ROWS).unwrap();
    let counts = FIXES.each_ref().map(|fix| rows.iter().filter(|row| row.fix == fix).count());
    assert_eq!(counts, [1, 18, 18, 2, 31, 2, 1, 1, 1, 1, 1, 1, 1, 1, 16, 6, 1, 2]);
    assert_eq!(rows.len(), 105);
    let call = site(SITES).unwrap();
    assert_eq!((call.at, call.target), (MAKE.at + 0x2F, CONSTRUCTOR.at));
    assert_eq!(MAKE.bytes[0x2F..0x34], call.bytes);
}

#[test]
fn a_table_with_windows_ends_of_lines_is_the_same() {
    let windows = ROWS.replace("\r\n", "\n").replace('\n', "\r\n");
    assert_eq!(parse(&windows).unwrap().len(), 105);
    assert_eq!(site(&SITES.replace("\r\n", "\n").replace('\n', "\r\n")), site(SITES));
}

#[test]
fn each_fix_has_a_name_and_a_switch_of_its_own() {
    for (i, fix) in FIXES.iter().enumerate() {
        let of_name = format!("{}_{}", "LARP_PC_SCRIPT", fix.name.to_ascii_uppercase());
        assert_eq!(fix.switch, of_name);
        assert!(FIXES[..i].iter().all(|other| other.name != fix.name));
    }
}

#[test]
fn the_switches_choose_the_rows() {
    let on = |set: &[(&str, bool)]| {
        let rows = chosen(|name| set.iter().find(|(n, _)| *n == name).map(|(_, on)| *on)).unwrap();
        FIXES.iter().filter(|fix| rows.iter().any(|row| row.fix == *fix)).map(|fix| fix.name).collect::<Vec<_>>()
    };
    let first = ["fix_stunt_jumps", "fix_lost_lines", "fix_mission_mixups", "fix_minigame_controls", "fix_full_picks", "fix_stuck_moments"];
    assert_eq!(on(&[]), first);
    assert_eq!(on(&[(EVERY, false)]), first);
    assert_eq!(on(&[(EVERY, true)]), FIXES.each_ref().map(|fix| fix.name));
    assert_eq!(on(&[(fix("fix_lost_lines").switch, false)]).len(), 5);
    assert_eq!(on(&[(fix("fix_tv_call").switch, true)])[6..], ["fix_tv_call"]);
    // (Its own switch goes before the one of all.)
    let without = on(&[(EVERY, true), (fix("fix_middle_lift").switch, false)]);
    assert!(without.len() == FIXES.len() - 1 && !without.contains(&"fix_middle_lift"));
    let none: Vec<_> = FIXES.iter().map(|fix| (fix.switch, false)).collect();
    assert!(on(&none).is_empty());
}

#[test]
fn a_row_changes_its_own_bytes_and_no_others() {
    for at in [32, 4094, 0x3FFE, 0xFFFF, 0x1_0FE0] {
        let original = code(0x1_1000);
        let mut changed = original.clone();
        assert_eq!(run(&row("fix_tv_call", SCRIPT, &original, at, "a1A2a3a4"), &mut changed), [true]);
        let mut wanted = original;
        wanted[at..at + 4].copy_from_slice(&[0xA1, 0xA2, 0xA3, 0xA4]);
        assert!(changed == wanted, "at {at:#x}");
    }
}

#[test]
fn another_version_of_the_script_is_left_alone() {
    let original = code(0x2000);
    let text = row("fix_tv_call", SCRIPT, &original, 0x1000, "a1a2");
    let mut in_function = original.clone();
    in_function[0x1000 + 31] ^= 1;
    let mut in_place = original.clone();
    in_place[0x1000] ^= 1;
    for other in [in_function, in_place, code(0x2001), code(0x10), Vec::new()] {
        let mut kept = other.clone();
        assert_eq!(run(&text, &mut kept), [false]);
        assert!(kept == other);
    }
    // The bytes that go are compared for themselves as well.
    let wrong = text.replacen("from = \"", "from = \"ff", 1).replacen("to = \"", "to = \"ff", 1);
    assert_eq!(run(&wrong, &mut original.clone()), [false]);
    // Over its own result: never twice.
    let mut changed = original;
    assert_eq!(run(&text, &mut changed), [true]);
    let once = changed.clone();
    assert_eq!(run(&text, &mut changed), [false]);
    assert!(changed == once);
}

#[test]
fn two_fixes_of_one_function_do_not_depend_on_each_other() {
    let original = code(0x2000);
    let first = row("fix_tv_call", SCRIPT, &original, 0x1000, "a1a2");
    let second = row("fix_full_picks", SCRIPT, &original, 0x1002, "b1b2");
    let mut both = original.clone();
    assert_eq!(run(&format!("{first}{second}"), &mut both), [true, true]);
    assert_eq!(both[0x1000..0x1004], [0xA1, 0xA2, 0xB1, 0xB2]);
    let meets = row("fix_full_picks", SCRIPT, &original, 0x1001, "b1b2");
    assert!(parse(&format!("{first}{meets}")).unwrap_err().contains("meet"));
    let elsewhere = row("fix_full_picks", SCRIPT + 1, &original, 0x1001, "b1b2");
    assert_eq!(parse(&format!("{elsewhere}{first}")).unwrap().iter().map(|row| row.script).collect::<Vec<_>>(), [SCRIPT, SCRIPT + 1]);
}

#[test]
fn a_script_is_found_by_its_hash() {
    let original = code(0x2000);
    let text = [SCRIPT + 2, SCRIPT, SCRIPT + 2].iter().zip([0x1000, 0x1000, 0x1100]).map(|(s, at)| row("fix_tv_call", *s, &original, at, "a1")).collect::<String>();
    let rows = parse(&text).unwrap();
    assert_eq!([SCRIPT - 1, SCRIPT, SCRIPT + 1, SCRIPT + 2, SCRIPT + 3].map(|s| of(&rows, s).len()), [0, 1, 0, 2, 0]);
}

#[test]
fn a_wrong_row_is_refused() {
    let good = row("fix_tv_call", SCRIPT, &code(0x2000), 0x1000, "a1a2");
    parse(&good).unwrap();
    for (what, with) in [
        ("fix = \"fix_tv_call\"", "fix = \"fix_everything\""),
        ("script = 0x12345678", "script = 0x112345678"),
        ("script = 0x12345678", "script = \"0x12345678\""),
        ("to = \"a1a2\"", "to = \"a1\""),
        ("to = \"a1a2\"", "to = \"a1a\""),
        ("to = \"a1a2\"", "to = \"a1+2\""),
        ("to = \"a1a2\"", "to = \"a1a2\", slot = 1"),
        ("at = 4096", "at = 4127"),
        ("at = 4096", "at = 4063"),
        ("at = 4096", "at = 18446744073709551615"),
        ("code_len = 8192", "code_len = 4100"),
        ("function_len = 64", "function_len = 18446744073709551615"),
        ("blake3 = \"", "blake3 = \"00"),
        ("code_len", "size"),
        ("[[row]]", "[[rows]]"),
        ("[[row]]", "[[row]"),
        ("edits = [", "edits = []\nmore = ["),
        ("}, # one", "}, {"),
        ("]\n", ""),
    ] {
        let bad = good.replacen(what, with, 1);
        assert_ne!(bad, good, "{what}");
        assert!(parse(&bad).is_err(), "{with}");
    }
    let start = good.find("edits").unwrap();
    assert!(parse(&format!("{}edits = []\n", &good[..start])).is_err());
}

#[test]
fn the_part_of_toml_that_is_read() {
    let mut parts = table::parse("format = 1 # a comment\n\n[a.b] # with one\nn = 0x1F\nt = \"x # y\"\nl = [\"p\", \"q\",]\n").unwrap();
    assert_eq!(parts.len(), 2);
    let (heading, mut keys) = parts.pop().unwrap();
    assert_eq!((heading, keys.number::<u8>("n"), keys.text("t")), ("[a.b]", Ok(31), Ok("x # y")));
    assert!(keys.end().unwrap_err().starts_with('l'));
    for bad in ["a", "a =", "a = 1 b = 2", "a = 1\na = 2", "a = \"x", "a = \"\\n\"", "a = [1 2]", "a = [1", "a = {b = 1", "a = {b = 1, b = 2}", "a = -1", "a = 1.5", "a = 0xG", "[]", "[a", "= 1"] {
        assert!(table::parse(bad).is_err(), "{bad}");
    }
    assert!(table::parse("").unwrap().len() == 1 && table::parse("# only this").unwrap().len() == 1);
}

#[test]
fn a_site_that_is_not_the_one_call_is_refused() {
    for (what, with) in [
        (super::super::image::BUILD, "00"),
        ("bytes = \"e8ec464701\"", "bytes = \"e8ec464702\""),
        ("bytes = \"e8ec464701\"", "bytes = \"e8ec4647\""),
        ("target_rva = 0x3e091c0", "target_rva = 0x3e09470"),
        ("rva = 0x2994acf", "rva = 0x2994ad0"),
        ("[image]", "[picture]"),
        ("[site.fields]", "[[site]]"),
    ] {
        let bad = SITES.replacen(what, with, 1);
        assert_ne!(bad, SITES, "{what}");
        assert!(site(&bad).is_err(), "{with}");
    }
}

/// A program object whose code is `code`.
fn program(name: u32, code: &mut [u8]) -> [u64; 0x28] {
    let mut object = [0u64; 0x28];
    object[NAME / 8] = 0xFFFF_FFFF_0000_0000 | u64::from(name);
    object[CODE / 8] = code.as_mut_ptr() as u64;
    object[CODE_LEN / 8] = 0xFFFF_FFFF_0000_0000 | code.len() as u64;
    object
}

#[test]
fn a_program_is_put_right_behind_its_constructor() {
    thread_local!(static SEEN: Cell<(usize, u8)> = const { Cell::new((0, 0)) });
    /// Stands for the game's: notes its context and what the code is while it runs.
    extern "system" fn constructor(program: *mut u8, context: usize) -> *mut u8 {
        // SAFETY: the object of this test, with code past 1000h.
        SEEN.set((context, unsafe { program.add(CODE).cast::<*const u8>().read().add(0x1000).read() }));
        program
    }
    let original = code(0x2000);
    let rows = parse(&row("fix_tv_call", SCRIPT, &original, 0x1000, "a1a2")).unwrap();
    let installed = Installed { construct: constructor, rows };
    let link_one = |name, code: &mut [u8]| {
        let mut object = program(name, code);
        let at = object.as_mut_ptr().cast::<u8>();
        // SAFETY: the object above.
        assert_eq!(unsafe { link(&installed, at, 77) }, at);
        installed.rows[0].told.load(Relaxed)
    };
    let mut other = original.clone();
    assert!(!link_one(SCRIPT + 1, &mut other) && other == original);
    let mut changed = original.clone();
    assert!(link_one(SCRIPT, &mut changed));
    assert_eq!(SEEN.get(), (77, original[0x1000]));
    assert_eq!(changed[0x1000..0x1002], [0xA1, 0xA2]);
    // Loaded again, from the file as it is, and once as another version.
    let mut again = original.clone();
    link_one(SCRIPT, &mut again);
    assert!(again == changed);
    let mut longer = code(0x2001);
    link_one(SCRIPT, &mut longer);
    assert!(longer == code(0x2001));
}

#[test]
fn a_program_without_code_that_can_be_written_is_left_alone() {
    use windows_sys::Win32::System::Memory::{MEM_RELEASE, MEM_RESERVE, PAGE_READONLY, VirtualAlloc, VirtualFree, VirtualProtect};
    let original = code(0x2000);
    let rows = parse(&row("fix_tv_call", SCRIPT, &original, 0x1000, "a1a2")).unwrap();
    let mut none = program(SCRIPT, &mut original.clone());
    none[CODE / 8] = 0;
    // SAFETY: the object above, and memory of this test's own.
    unsafe {
        correct(none.as_mut_ptr().cast(), &rows);
        let at = VirtualAlloc(std::ptr::null(), 0x2000, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE).cast::<u8>();
        assert!(!at.is_null());
        let code = std::slice::from_raw_parts_mut(at, 0x2000);
        code.copy_from_slice(&original);
        let mut was = 0;
        assert_ne!(VirtualProtect(at.add(0x1000).cast(), 0x1000, PAGE_READONLY, &mut was), 0);
        correct(program(SCRIPT, code).as_mut_ptr().cast(), &rows);
        assert!(*code == *original);
        assert_ne!(VirtualProtect(at.add(0x1000).cast(), 0x1000, PAGE_READWRITE, &mut was), 0);
        correct(program(SCRIPT, code).as_mut_ptr().cast(), &rows);
        assert_eq!(code[0x1000..0x1002], [0xA1, 0xA2]);
        VirtualFree(at.cast(), 0, MEM_RELEASE);
    }
    assert!(!writable(0, 1) && !writable(usize::MAX, 2));
}

#[test]
fn only_the_games_own_code_gets_the_hook() {
    let sites = [&MAKE, &CONSTRUCTOR];
    let image = Image::new(&sites);
    // Nothing on: not even a look at the image.
    // SAFETY: nothing is read or written without a row.
    unsafe { place(0, Vec::new()) }.unwrap();
    // SAFETY: the test's own memory, in which nothing runs.
    image.refuses_other_code(&sites, |base| unsafe { place(base, chosen(|_| None)?) });
    assert!(INSTALLED.get().is_none());
    // SAFETY: the same.
    unsafe { place(image.base, chosen(|_| None).unwrap()) }.unwrap();
    let now = image.read(MAKE.at, MAKE.bytes.len());
    assert!(now[..0x2F] == MAKE.bytes[..0x2F] && now[0x34..] == MAKE.bytes[0x34..]);
    assert!(now[0x2F] == 0xE8 && now[0x2F..0x34] != MAKE.bytes[0x2F..0x34]);
    assert_eq!(image.read(CONSTRUCTOR.at, CONSTRUCTOR.bytes.len()), CONSTRUCTOR.bytes);
    assert_eq!(INSTALLED.get().map(|i| i.construct as usize), Some(image.base + CONSTRUCTOR.at));
}

#[test]
#[ignore = "needs TEQUILA_TEST_PROGRAM, the game's exe"]
fn the_game_has_these_bytes_and_this_one_call() {
    let file = std::fs::read(std::env::var_os("TEQUILA_TEST_PROGRAM").unwrap()).unwrap();
    assert_eq!(blake3::hash(&file).to_hex().as_str(), super::super::image::BUILD);
    let info = larp_pe::ImageInfo::parse(&file).unwrap();
    let call = site(SITES).unwrap();
    for (at, bytes) in [(MAKE.at, MAKE.bytes), (CONSTRUCTOR.at, CONSTRUCTOR.bytes), (call.at, &call.bytes[..])] {
        let s = info.sections.iter().find(|s| (s.rva as usize..s.rva as usize + s.file_size as usize).contains(&at)).unwrap();
        let from = s.file_offset as usize + at - s.rva as usize;
        assert_eq!(&file[from..from + bytes.len()], bytes, "+{at:#x}");
    }
    let mut callers = Vec::new();
    for s in &info.sections {
        let bytes = &file[s.file_offset as usize..][..s.file_size as usize];
        for (i, five) in bytes.windows(5).enumerate().filter(|(_, five)| matches!(five[0], 0xE8 | 0xE9)) {
            let next = s.rva as i64 + i as i64 + 5;
            if next + i64::from(i32::from_le_bytes([five[1], five[2], five[3], five[4]])) == call.target as i64 {
                callers.push(next as usize - 5);
            }
        }
    }
    assert_eq!(callers, [call.at]);
}
