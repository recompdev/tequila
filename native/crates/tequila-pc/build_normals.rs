//! Whether the programs of `src/render/renewed/normals.rs` are still made from the shaders as they are now: `RAY_NORMALS_CURRENT` is `1`, `2` with
//! the change of `Ememas07/tequila` #147 to one of them (there is a second program for that), or `0`.
//! They stand in for six of Tequila's own, so a change to one of those would be lost. Then none of ours is used, and every corner is kept as
//! before, until `shaders/programs/build_normals.py` has run again. It writes the list: a hash and a path in each line.
use std::path::Path;

const LIST: &str = "shaders/programs/normals_from.txt";
/// The one line that is another with #147.
const WITH_147: &str = "shaders/programs/normals_from_147.txt";

pub fn write() {
    println!("cargo:rerun-if-changed=build_normals.rs");
    println!("cargo:rerun-if-changed={LIST}");
    println!("cargo:rerun-if-changed={WITH_147}");
    println!("cargo:rerun-if-changed=../../../shaders/native-replace");
    let list = std::fs::read_to_string(LIST).unwrap_or_default();
    for (_, path) in entries(&list) {
        println!("cargo:rerun-if-changed={path}");
    }
    let other = std::fs::read_to_string(WITH_147).unwrap_or_default();
    let which = which(&list, &other, |path| std::fs::read(path).ok());
    if which == 0 {
        println!("cargo:warning=a shader that renewed/normals.rs has a copy of was changed: run shaders/programs/build_normals.py");
    }
    println!("cargo:rustc-env=RAY_NORMALS_CURRENT={which}");
}

pub fn which(list: &str, other: &str, read: impl Fn(&str) -> Option<Vec<u8>>) -> u8 {
    if current(list, &read) {
        return 1;
    }
    let Some((hash, path)) = entries(other).next() else { return 0 };
    let list: String = entries(list).map(|(h, p)| format!("{} {p}\n", if p == path { hash } else { h })).collect();
    if current(&list, &read) { 2 } else { 0 }
}

fn entries(list: &str) -> impl Iterator<Item = (&str, &str)> {
    list.lines().filter_map(|l| l.split_once(' '))
}

pub fn current(list: &str, read: impl Fn(&str) -> Option<Vec<u8>>) -> bool {
    entries(list).next().is_some()
        && entries(list).all(|(hash, path)| {
            // (One in `native-replace` goes before one in `replace`.)
            let before = path.replace("/shaders/replace/", "/shaders/native-replace/");
            read(path).is_some_and(|text| format!("{:016x}", fnv(&text)) == hash) && (before == path || !Path::new(&before).is_file())
        })
}

/// FNV-1a of 64 bits, without the carriage returns a checkout on Windows may have.
fn fnv(text: &[u8]) -> u64 {
    text.iter().filter(|&&b| b != b'\r').fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}
