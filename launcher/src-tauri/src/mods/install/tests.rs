use std::io::Write;

use tempfile::tempdir;
use zip::{ZipWriter, write::SimpleFileOptions};

use super::*;
use crate::mods::pe::sample;

/// A `mods` folder that does not exist yet, and a place to add from.
struct Bench {
    root: TempDir,
}

impl Bench {
    fn new() -> Self {
        Bench {
            root: tempdir().unwrap(),
        }
    }

    fn mods(&self) -> PathBuf {
        self.root.path().join("mods")
    }

    /// Writes a file to add; `rel` may hold folders.
    fn file(&self, rel: &str, content: &[u8]) -> PathBuf {
        let path = self.root.path().join("from").join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }

    fn folder(&self, rel: &str) -> PathBuf {
        self.root.path().join("from").join(rel)
    }

    fn zip(&self, name: &str, entries: &[(&str, &[u8])]) -> PathBuf {
        let path = self.file(name, b"");
        let mut zip = ZipWriter::new(File::create(&path).unwrap());
        for (entry, content) in entries {
            zip.start_file(*entry, SimpleFileOptions::default())
                .unwrap();
            zip.write_all(content).unwrap();
        }
        zip.finish().unwrap();
        path
    }

    fn install(&self, sources: &[PathBuf]) -> Result<Outcome> {
        install(&self.mods(), sources, false)
    }

    fn refusal(&self, sources: &[PathBuf]) -> String {
        format!("{:#}", self.install(sources).unwrap_err())
    }

    fn read(&self, rel: &str) -> Vec<u8> {
        fs::read(self.mods().join(rel)).unwrap_or_else(|error| panic!("{rel}: {error}"))
    }

    fn has(&self, rel: &str) -> bool {
        self.mods().join(rel).exists()
    }
}

fn dll() -> Vec<u8> {
    sample::dll(&[])
}

/// Another valid DLL with other content.
fn new_dll() -> Vec<u8> {
    sample::dll(&["KERNEL32.dll"])
}

fn dll_32() -> Vec<u8> {
    sample::file(0x014C, 0x2000, &[])
}

#[test]
fn an_archive_is_installed_from_the_folder_that_holds_the_mod() {
    let bench = Bench::new();
    let zip = bench.zip(
        "VIrage 1.2.zip",
        &[
            ("VIrage-1.2/bin/VIrage.asi", &dll()),
            ("VIrage-1.2/bin/VIrage.ini", b"a=1"),
            ("VIrage-1.2/bin/VIrage/routes/one.txt", b"route"),
            ("VIrage-1.2/bin/setup.exe", b"exe"),
            ("VIrage-1.2/bin/readme.txt", b"hello"),
            ("VIrage-1.2/source.cpp", b"code"),
        ],
    );
    let outcome = bench.install(&[zip]).unwrap();
    assert_eq!(outcome.installed, ["VIrage.asi"]);
    assert_eq!(outcome.notes.len(), 1, "{:?}", outcome.notes);
    assert!(outcome.notes[0].contains("programs and scripts were skipped (1)"));
    assert_eq!(bench.read("VIrage.asi"), dll());
    assert_eq!(bench.read("VIrage.ini"), b"a=1");
    assert_eq!(bench.read("VIrage/routes/one.txt"), b"route");
    for skipped in ["setup.exe", "readme.txt", "source.cpp", "VIrage-1.2"] {
        assert!(!bench.has(skipped), "{skipped}");
    }
}

#[test]
fn a_folder_is_installed_like_an_archive() {
    let bench = Bench::new();
    bench.file("pack/Menu.dll", &dll());
    bench.file("pack/Menu/lib/helper.dll", &dll());
    let outcome = bench.install(&[bench.folder("pack")]).unwrap();
    assert_eq!(outcome.installed, ["Menu.dll"]);
    assert!(outcome.notes[0].contains("only the mod itself can load them"));
    assert!(bench.has("Menu/lib/helper.dll"));
}

#[test]
fn files_and_folders_picked_together_are_one_mod() {
    let bench = Bench::new();
    let mod_file = bench.file("VIrage.asi", &dll());
    let ini = bench.file("VIrage.ini", b"a=1");
    bench.file("VIrage/routes/one.txt", b"route");
    let outcome = bench
        .install(&[mod_file, ini, bench.folder("VIrage")])
        .unwrap();
    assert_eq!(outcome.installed, ["VIrage.asi"]);
    assert!(bench.has("VIrage.ini"));
    assert!(bench.has("VIrage/routes/one.txt"));
}

#[test]
fn a_settings_file_left_behind_is_pointed_out() {
    let bench = Bench::new();
    let mod_file = bench.file("One.asi", &dll());
    bench.file("One.ini", b"a=1");
    let outcome = bench.install(&[mod_file]).unwrap();
    assert!(outcome.notes[0].starts_with("One.ini is beside One.asi"));
    assert!(!bench.has("One.ini"));
}

#[test]
fn unsafe_archives_write_nothing() {
    for entry in [
        "../One.dll",
        "a/../../One.dll",
        "..\\One.dll",
        "/One.dll",
        "\\One.dll",
        "C:/One.dll",
        "C:One.dll",
        "//server/share/One.dll",
        "One.dll:stream",
        "a/CON/One.dll",
        "nul.dll",
        "a/trailing. /One.dll",
        "a/One.dll\0.txt",
    ] {
        let bench = Bench::new();
        let zip = bench.zip("bad.zip", &[("Good.dll", &dll()), (entry, &dll())]);
        let refusal = bench.refusal(&[zip]);
        assert!(
            refusal.contains("not safe to install"),
            "{entry}: {refusal}"
        );
        assert!(!bench.mods().exists(), "{entry}");
        assert!(!bench.root.path().join("One.dll").exists(), "{entry}");
    }
}

#[test]
fn an_archive_with_a_link_is_refused() {
    let bench = Bench::new();
    let path = bench.file("link.zip", b"");
    let mut zip = ZipWriter::new(File::create(&path).unwrap());
    zip.start_file("One.dll", SimpleFileOptions::default())
        .unwrap();
    zip.write_all(&dll()).unwrap();
    zip.add_symlink(
        "One.ini",
        "C:/Windows/win.ini",
        SimpleFileOptions::default(),
    )
    .unwrap();
    zip.finish().unwrap();
    assert!(bench.refusal(&[path]).contains("it holds a link"));
    assert!(!bench.mods().exists());
}

#[test]
fn an_archive_with_the_same_file_twice_is_refused() {
    let bench = Bench::new();
    let zip = bench.zip("twice.zip", &[("One.dll", &dll()), ("ONE.DLL", &new_dll())]);
    assert!(bench.refusal(&[zip]).contains("is in it twice"));
}

#[test]
fn too_much_content_is_refused() {
    let bench = Bench::new();
    let zeros = vec![0u8; 200_000];
    let zip = bench.zip("bomb.zip", &[("One.dll", &dll()), ("One/data.bin", &zeros)]);
    assert!(
        fs::metadata(&zip).unwrap().len() < 20_000,
        "it is compressed"
    );
    let small = Limits {
        files: 10,
        bytes: 100_000,
    };
    let error =
        install_within(&bench.mods(), std::slice::from_ref(&zip), false, small).unwrap_err();
    assert!(format!("{error:#}").contains("too large"), "{error:#}");
    let few = Limits {
        files: 1,
        bytes: 1_000_000,
    };
    let error = install_within(&bench.mods(), &[zip], false, few).unwrap_err();
    assert!(format!("{error:#}").contains("too many files"), "{error:#}");
    assert!(!bench.mods().exists());
}

/// Large texture and map releases unpack to several GiB.
#[test]
fn a_release_of_several_gib_is_within_the_limits() {
    let mut budget = super::LIMITS;
    super::spend(&mut budget, 5 << 30, "big.zip").unwrap();
    assert_eq!(super::LIMITS.bytes, 16 << 30);
    assert!(super::spend(&mut budget, 12 << 30, "big.zip").is_err());
}

/// The size an archive claims is not trusted: the bytes are counted.
#[test]
fn an_archive_that_lies_about_its_size_is_refused() {
    let bench = Bench::new();
    let zip = bench.zip("lie.zip", &[("One.dll", &vec![0u8; 200_000])]);
    let mut data = fs::read(&zip).unwrap();
    let real = 200_000u32.to_le_bytes();
    let mut changed = 0;
    for at in 0..data.len() - 4 {
        if data[at..at + 4] == real {
            data[at..at + 4].copy_from_slice(&10u32.to_le_bytes());
            changed += 1;
        }
    }
    assert!(changed > 0);
    fs::write(&zip, data).unwrap();
    let small = Limits {
        files: 10,
        bytes: 100_000,
    };
    assert!(install_within(&bench.mods(), &[zip], false, small).is_err());
    assert!(!bench.mods().exists());
}

#[test]
fn mods_in_several_folders_are_not_guessed() {
    let bench = Bench::new();
    let zip = bench.zip(
        "two.zip",
        &[("dx11/One.dll", &dll()), ("dx12/One.dll", &dll())],
    );
    let refusal = bench.refusal(&[zip]);
    assert!(
        refusal.contains("several folders (dx11, dx12)"),
        "{refusal}"
    );
}

#[test]
fn files_that_are_no_mod_are_refused_with_the_reason() {
    let bench = Bench::new();
    let cases = [
        (bench.file("Old.dll", &dll_32()), "not a 64-bit mod"),
        (bench.file("Text.asi", b"hello"), "damaged or not a mod"),
        (
            bench.file("Tool.dll", &sample::file(0x8664, 0, &[])),
            "is a program",
        ),
        (bench.file("D3D12Core.dll", &dll()), "part of a game engine"),
        (bench.file("setup.exe", &dll()), "is not a mod"),
        (bench.file("One.7z", b"7z"), "only .zip"),
        (
            bench.file("Other.ini", b"a=1"),
            "does not belong to an installed mod",
        ),
        (bench.zip("empty.zip", &[("a.txt", b"a")]), "holds no mod"),
        (bench.file("broken.zip", b"no zip"), "broken.zip"),
        (bench.root.path().join("absent.dll"), "could not be read"),
    ];
    for (source, reason) in cases {
        let refusal = bench.refusal(&[source]);
        assert!(refusal.contains(reason), "{reason}: {refusal}");
    }
    assert!(bench.refusal(&[]).contains("Nothing was selected"));
    assert!(!bench.mods().exists());
}

#[test]
fn a_32_bit_copy_beside_the_mod_is_skipped() {
    let bench = Bench::new();
    let zip = bench.zip("both.zip", &[("One.dll", &dll()), ("One32.dll", &dll_32())]);
    let outcome = bench.install(&[zip]).unwrap();
    assert_eq!(outcome.installed, ["One.dll"]);
    assert_eq!(outcome.notes, ["Skipped: One32.dll is not a 64-bit mod."]);
    assert!(!bench.has("One32.dll"));
}

#[test]
fn replacing_needs_a_yes_and_keeps_the_settings_and_the_old_files() {
    let bench = Bench::new();
    let first = bench.zip(
        "v1.zip",
        &[
            ("One.dll", &dll()),
            ("One.ini", b"old"),
            ("One/data.bin", b"old"),
        ],
    );
    bench.install(&[first]).unwrap();
    let second = bench.zip(
        "v2.zip",
        &[
            ("One.dll", &new_dll()),
            ("One.ini", b"new"),
            ("One/data.bin", b"new"),
            ("One/more.bin", b"more"),
        ],
    );

    let asked = bench.install(std::slice::from_ref(&second)).unwrap();
    assert_eq!(asked.conflicts, ["One.dll", "One/data.bin"]);
    assert!(asked.installed.is_empty());
    assert_eq!(bench.read("One.dll"), dll());
    assert!(!bench.has("One/more.bin"));

    let done = install(&bench.mods(), &[second], true).unwrap();
    assert_eq!(done.installed, ["One.dll"]);
    assert!(done.conflicts.is_empty());
    assert_eq!(done.notes, ["Kept your existing One.ini."]);
    assert_eq!(bench.read("One.dll"), new_dll());
    assert_eq!(bench.read("One.ini"), b"old");
    assert_eq!(bench.read("One/data.bin"), b"new");
    assert_eq!(bench.read("removed/data.bin"), b"old");
}

#[test]
fn a_disabled_mod_is_a_conflict_too() {
    let bench = Bench::new();
    let source = bench.file("One.dll", &dll());
    bench.install(std::slice::from_ref(&source)).unwrap();
    larp_modman::set_enabled(&bench.mods(), "One.dll", false).unwrap();
    assert_eq!(bench.install(&[source]).unwrap().conflicts, ["One.dll"]);
}

#[test]
fn settings_alone_replace_those_of_an_installed_mod() {
    let bench = Bench::new();
    bench.install(&[bench.file("One.dll", &dll())]).unwrap();
    let ini = bench.file("One.ini", b"first");
    let outcome = bench.install(std::slice::from_ref(&ini)).unwrap();
    assert_eq!(outcome.installed, ["One.ini"]);
    fs::write(&ini, b"second").unwrap();
    assert_eq!(
        bench.install(std::slice::from_ref(&ini)).unwrap().conflicts,
        ["One.ini"]
    );
    install(&bench.mods(), &[ini], true).unwrap();
    assert_eq!(bench.read("One.ini"), b"second");
    assert_eq!(bench.read("removed/One.ini"), b"first");
}

/// The names Tequila uses in the mods folder cannot be written by a mod.
#[test]
fn tequilas_own_names_are_skipped() {
    let bench = Bench::new();
    let zip = bench.zip(
        "own.zip",
        &[
            ("One.dll", &dll()),
            ("all-off.txt", b""),
            ("load-order.txt", b"x"),
            ("disabled/Two.dll", &dll()),
            ("removed/x.bin", b"x"),
        ],
    );
    let outcome = bench.install(&[zip]).unwrap();
    assert_eq!(outcome.installed, ["One.dll"]);
    for own in ["all-off.txt", "disabled/Two.dll", "removed/x.bin"] {
        assert!(!bench.has(own), "{own}");
        assert!(outcome.notes.iter().any(|note| note.contains(own)), "{own}");
    }
    assert!(!larp_modman::is_all_off(&bench.mods()));
}

#[test]
fn a_failed_install_leaves_the_folder_as_it_was() {
    let bench = Bench::new();
    bench.install(&[bench.file("Base.dll", &dll())]).unwrap();
    fs::create_dir_all(bench.mods().join("One")).unwrap();
    fs::write(bench.mods().join("One/data.bin"), b"old").unwrap();
    // A folder with the name of the mod makes the last step fail.
    fs::create_dir_all(bench.mods().join("One.dll")).unwrap();
    let zip = bench.zip(
        "v2.zip",
        &[
            ("One.dll", &dll()),
            ("One/data.bin", b"new"),
            ("One/extra/more.bin", b"more"),
        ],
    );
    assert!(install(&bench.mods(), &[zip], true).is_err());
    assert_eq!(bench.read("One/data.bin"), b"old");
    assert!(!bench.has("One/extra"));
    assert!(!bench.has("removed/data.bin"));
    assert!(bench.has("Base.dll"));
}

#[test]
fn the_mods_folder_itself_and_the_game_folder_are_no_source() {
    let bench = Bench::new();
    bench.install(&[bench.file("One.dll", &dll())]).unwrap();
    let inside = bench.mods().join("One.dll");
    assert!(
        bench
            .refusal(&[inside])
            .contains("in the mods folder already")
    );
    let above = bench.root.path().to_path_buf();
    assert!(bench.refusal(&[above]).contains("contains the mods folder"));

    bench.file("game/Real.dll", &dll());
    bench.file(&format!("game/{}", larp_modman::GAME_EXE), b"game");
    let game_dll = bench.folder("game").join("Real.dll");
    assert!(
        bench
            .refusal(&[game_dll])
            .contains("inside the game folder")
    );
}

#[test]
fn nothing_is_written_into_the_game_folder() {
    let bench = Bench::new();
    let source = bench.file("One.dll", &dll());
    fs::write(bench.root.path().join(larp_modman::GAME_EXE), b"game").unwrap();
    assert!(install(&bench.mods(), &[source], true).is_err());
    assert!(!bench.mods().exists());
}

#[test]
fn a_removed_mod_takes_its_own_files_with_it() {
    let bench = Bench::new();
    let zip = bench.zip(
        "one.zip",
        &[
            ("One.dll", &dll()),
            ("One.ini", b"a"),
            ("One/data.bin", b"b"),
            ("shared.bin", b"c"),
        ],
    );
    bench.install(&[zip]).unwrap();
    remove(&bench.mods(), "One.dll").unwrap();
    for own in ["One.dll", "One.ini", "One/data.bin"] {
        assert!(bench.has(&format!("removed/{own}")), "{own}");
    }
    assert!(!bench.has("One.dll") && !bench.has("One.ini") && !bench.has("One"));
    assert!(bench.has("shared.bin"), "it cannot be told whose this is");
}

#[test]
fn files_shared_by_two_mods_stay_with_the_other_one() {
    let bench = Bench::new();
    let zip = bench.zip(
        "one.zip",
        &[("One.dll", &dll()), ("One.asi", &dll()), ("One.ini", b"a")],
    );
    bench.install(&[zip]).unwrap();
    remove(&bench.mods(), "One.dll").unwrap();
    assert!(bench.has("One.asi") && bench.has("One.ini"));
}

#[test]
fn removing_never_leaves_the_mods_folder() {
    let bench = Bench::new();
    bench.install(&[bench.file("One.dll", &dll())]).unwrap();
    let outside = bench.file("Two.dll", &dll());
    for name in ["../from/Two.dll", "..\\from\\Two.dll", "", ".", "removed"] {
        assert!(remove(&bench.mods(), name).is_err(), "{name}");
    }
    assert!(outside.is_file() && bench.has("One.dll"));
}
