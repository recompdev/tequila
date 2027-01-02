//! Each part of the crate knows what its place in the design lets it know.

use std::path::{Path, PathBuf};

/// A part and the words none of its files may use as a path.
const BORDERS: [(&str, &[&str]); 14] = [
    ("clean", &["read", "write", "improve", "rules", "edit", "range", "pass"]),
    ("read", &["write", "improve"]),
    ("improve", &["read", "write"]),
    ("rules", &["read", "write", "improve"]),
    ("edit.rs", &["read", "write", "improve", "rules"]),
    ("pass.rs", &["read", "write", "improve", "rules"]),
    ("range", &["read", "write", "improve", "rules"]),
    ("uses.rs", &["read", "write", "improve", "rules"]),
    ("numbers.rs", &["read", "write", "improve", "rules"]),
    ("uniform.rs", &["read", "write", "improve", "rules"]),
    ("write", &["read", "improve"]),
    ("write/pc_forms", &["dxil", "hlsl"]),
    ("write/dxil/format", &["clean", "read", "improve", "host", "lower", "emit"]),
    ("write/dxil/emit", &["lower", "rules", "Options"]),
];

/// The crates of others each part of `Cargo.toml` may name. The second list is
/// for the tests that run a program on the software adapter; a build of the
/// library or the tool resolves none of it.
const DEPENDENCIES: [(&str, &[&str]); 2] = [
    ("[dependencies]", &["thiserror", "zlib-rs"]),
    ("[target.'cfg(windows)'.dev-dependencies]", &["windows"]),
];

fn sources(at: &Path, out: &mut Vec<PathBuf>) {
    if at.is_file() {
        return out.push(at.into());
    }
    for entry in std::fs::read_dir(at).unwrap() {
        sources(&entry.unwrap().path(), out);
    }
}

/// Whether a line of code names `part` as a piece of a path or an import.
fn names(line: &str, part: &str) -> bool {
    let code = line.split("//").next().unwrap();
    let import = code.trim_start().trim_start_matches("pub ").starts_with("use ");
    code.match_indices(part).any(|(at, _)| {
        let (before, after) = (&code[..at], &code[at + part.len()..]);
        let letter = |c: char| c.is_alphanumeric() || c == '_';
        let whole = !before.ends_with(letter) && !after.starts_with(letter);
        whole && (before.ends_with("::") || import && !before.ends_with('.'))
    })
}

#[test]
fn no_part_looks_over_its_border() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = Vec::new();
    for (part, never) in BORDERS {
        let mut files = Vec::new();
        sources(&src.join(part), &mut files);
        assert!(!files.is_empty(), "{part} is gone");
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            for (n, line) in text.lines().enumerate() {
                for word in never.iter().filter(|word| names(line, word)) {
                    found.push(format!("{}:{}: {part} names {word}", file.display(), n + 1));
                }
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn a_crossed_border_is_seen() {
    assert!(names("use crate::{clean, write};", "write"));
    assert!(names("    crate::write::dxil::Writer::default()", "write"));
    assert!(!names("    out.write(1); // crate::write", "write"));
    assert!(!names("use crate::clean::rewrite;", "write"));
}

#[test]
fn the_crate_stands_alone() {
    let text = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")).unwrap();
    let mut allowed: &[&str] = &[];
    for line in text.lines() {
        if line.starts_with('[') {
            let known = DEPENDENCIES.iter().find(|d| d.0 == line);
            assert!(known.is_some() || !line.contains("dependencies"), "{line}");
            allowed = known.map_or(&[], |d| d.1);
        } else if !allowed.is_empty()
            && line.starts_with(char::is_alphabetic)
            && let Some(name) = line.split(['.', ' ', '=']).next()
        {
            assert!(allowed.contains(&name), "{name}");
        }
    }
}

/// Where a program may be changed under the two writers of the PC forms, and
/// why it is not in the list both of them run (`write::dxil::lowered`). A pass
/// anywhere else would be known to one of them alone, and the text would again
/// say something else than the DXIL the game runs.
const CHANGES: [(&str, &str); 4] = [
    ("write/dxil/lower", "the list itself"),
    ("write/dxil/mod.rs", "runs the list, for both"),
    ("write/hlsl/mod.rs", "the console's text only: two forms where no name for an operation is given"),
    ("write/hlsl/order.rs", "the console's text only: the order of lines its compiler makes"),
];

/// Whether a line of code changes a program or names a pass.
fn changes(line: &str) -> bool {
    let code = line.split("//").next().unwrap();
    let called = |part: &str| code.split(part).skip(1).any(|rest| rest.starts_with(char::is_lowercase));
    code.contains("&mut Clean") || code.contains("Pass::new") || called("pc_forms::")
}

#[test]
fn both_writers_run_one_list_of_passes() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let (mut files, mut found) = (Vec::new(), Vec::new());
    for part in ["write/dxil", "write/hlsl"] {
        sources(&src.join(part), &mut files);
    }
    let allowed: Vec<PathBuf> = CHANGES.iter().map(|(at, _)| src.join(at)).collect();
    assert!(allowed.iter().all(|at| at.exists()), "a place of the list is gone");
    for file in files {
        let name = file.file_name().unwrap().to_string_lossy();
        if name.ends_with("tests.rs") || allowed.iter().any(|at| file.starts_with(at)) {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        found.extend(text.lines().zip(1..).filter(|(line, _)| changes(line)).map(|(_, n)| format!("{}:{n}", file.display())));
    }
    assert!(found.is_empty(), "a pass of one writer alone:\n{}", found.join("\n"));
    let text = |at: &str| std::fs::read_to_string(src.join(at)).unwrap();
    assert!(text("write/dxil/mod.rs").contains("= lowered(") && text("write/hlsl/pc/mod.rs").contains("= lowered("));
}

#[test]
fn a_pass_in_a_writer_is_seen() {
    assert!(changes("fn tidy(p: &mut Clean) {"));
    assert!(changes("        super::pc_forms::lanes(&mut p);"));
    assert!(!changes("use crate::write::pc_forms::Forms;"));
    assert!(!changes("    // pc_forms::lanes"));
}

/// Whether a line of code names a hash table of the standard library, which
/// walks in another order in each process.
fn own_order(line: &str) -> bool {
    let code = line.split("//").next().unwrap();
    code.contains("std::") && (code.contains("HashMap") || code.contains("HashSet") || code.contains("RandomState"))
}

#[test]
fn tables_walk_in_one_order_in_every_process() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let not = ["form_tests", "hash.rs"].map(|at| src.join(at));
    assert!(not.iter().all(|at| at.exists()), "a place of the list is gone");
    let (mut files, mut found) = (Vec::new(), Vec::new());
    sources(&src, &mut files);
    for file in files {
        if file.file_name().unwrap().to_string_lossy().ends_with("tests.rs") || not.iter().any(|at| file.starts_with(at)) {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        found.extend(text.lines().zip(1..).filter(|(line, _)| own_order(line)).map(|(_, n)| format!("{}:{n}", file.display())));
    }
    assert!(found.is_empty(), "use the tables of `hash`:\n{}", found.join("\n"));
}

#[test]
fn a_table_of_its_own_order_is_seen() {
    assert!(own_order("use std::collections::{BTreeMap, HashMap};"));
    assert!(own_order("    let seen: std::collections::HashSet<u32> = x;"));
    assert!(!own_order("use crate::hash::Map as HashMap;"));
    assert!(!own_order("use std::collections::BTreeMap;"));
}

/// One binary serves every card: what it is for is an argument, and no part of
/// the crate is there or gone by a feature.
#[test]
fn no_card_is_chosen_by_a_feature() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let manifest = std::fs::read_to_string(root.join("Cargo.toml")).unwrap();
    assert!(!manifest.lines().any(|line| line.starts_with("[features]")));
    let mut files = Vec::new();
    sources(&root.join("src"), &mut files);
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(!text.contains("feature = \""), "{}", file.display());
    }
}
