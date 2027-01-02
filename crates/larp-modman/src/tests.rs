use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A fresh folder under the system temp folder, deleted on drop. It holds the
/// `mods` folder (not created) and whatever a test adds beside it.
struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("larp-modman-{}-{id}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Temp(path)
    }

    fn mods(&self) -> PathBuf {
        self.0.join("mods")
    }

    /// Writes `text` to `relative`, creating its folder.
    fn file(&self, relative: &str, text: &str) -> PathBuf {
        let path = self.0.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    fn read(&self, relative: &str) -> String {
        fs::read_to_string(self.0.join(relative)).unwrap()
    }

    fn has(&self, relative: &str) -> bool {
        self.0.join(relative).exists()
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn names(dir: &Path) -> Vec<(String, Option<usize>)> {
    list(dir)
        .unwrap()
        .into_iter()
        .map(|m| (m.name, m.position))
        .collect()
}

fn on(name: &str, position: usize) -> (String, Option<usize>) {
    (name.into(), Some(position))
}

fn off(name: &str) -> (String, Option<usize>) {
    (name.into(), None)
}

fn kind<T: std::fmt::Debug>(result: io::Result<T>) -> ErrorKind {
    result.unwrap_err().kind()
}

#[test]
fn no_mods_folder_is_empty_and_stays_absent() {
    let temp = Temp::new();
    let dir = temp.mods();
    assert_eq!(list(&dir).unwrap(), Vec::new());
    assert!(mod_files(&dir).unwrap().is_empty());
    assert!(read_order(&dir).is_empty());
    assert!(!is_all_off(&dir));
    set_all_off(&dir, false).unwrap();
    assert_eq!(kind(set_enabled(&dir, "a.dll", false)), ErrorKind::NotFound);
    assert_eq!(kind(remove(&dir, "a.dll")), ErrorKind::NotFound);
    assert_eq!(kind(set_position(&dir, "a.dll", 1)), ErrorKind::NotFound);
    assert!(!dir.exists());
}

#[test]
fn lists_only_mods_with_kind_size_and_position() {
    let temp = Temp::new();
    temp.file("mods/b.asi", "12345");
    temp.file("mods/a.DLL", "1");
    temp.file("mods/readme.txt", "no");
    temp.file("mods/removed/old.dll", "no");
    temp.file("mods/sub/deep.dll", "no");
    temp.file("mods/disabled/c.dll", "123");
    let mods = list(&temp.mods()).unwrap();
    let summary: Vec<_> = mods
        .iter()
        .map(|m| (m.name.as_str(), m.kind, m.size, m.enabled, m.position))
        .collect();
    assert_eq!(
        summary,
        vec![
            ("a.DLL", ModKind::Dll, 1, true, Some(1)),
            ("b.asi", ModKind::Asi, 5, true, Some(2)),
            ("c.dll", ModKind::Dll, 3, false, None),
        ]
    );
    assert_eq!(mods[2].path, temp.mods().join("disabled").join("c.dll"));
    // The engine reads the top folder only, so disabled mods cannot load.
    assert_eq!(mod_files(&temp.mods()).unwrap().len(), 2);
}

#[test]
fn either_disabled_folder_counts_as_disabled() {
    for name in ["disabled", ".disabled", "Disabled", ".DISABLED"] {
        assert!(is_disabled_dir(name), "{name}");
    }
    for name in ["removed", "disabled.txt", "..disabled", "mods"] {
        assert!(!is_disabled_dir(name), "{name}");
    }
    let temp = Temp::new();
    let dir = temp.mods();
    temp.file("mods/.disabled/b.dll", "b");
    temp.file("mods/disabled/c.dll", "c");
    assert_eq!(names(&dir), [off("b.dll"), off("c.dll")]);
    set_enabled(&dir, "b.dll", false).unwrap();
    assert!(temp.has("mods/.disabled/b.dll"));
    set_enabled(&dir, "b.dll", true).unwrap();
    assert_eq!(temp.read("mods/b.dll"), "b");
    set_enabled(&dir, "b.dll", false).unwrap();
    assert_eq!(temp.read("mods/disabled/b.dll"), "b");
    temp.file("mods/.disabled/c.dll", "other");
    assert_eq!(kind(set_enabled(&dir, "c.dll", true)), ErrorKind::AlreadyExists);
    remove(&dir, "c.dll").unwrap();
    assert!(!temp.has("mods/disabled/c.dll") && !temp.has("mods/.disabled/c.dll"));
}

#[test]
fn parses_load_order_edge_cases() {
    let text = "\u{feff}# comment\r\n\r\n  b.dll  \r\n\t\nA.asi\n  # indented comment\nB.DLL\n\
                name # not a comment.dll\nmissing.dll";
    assert_eq!(
        parse_order(text),
        ["b.dll", "A.asi", "name # not a comment.dll", "missing.dll"]
    );
    assert!(parse_order("").is_empty());
    assert!(parse_order("\n# only\n\n").is_empty());
}

#[test]
fn orders_listed_first_then_the_rest_by_name() {
    let mut files: Vec<PathBuf> = ["m/d.dll", "m/a.dll", "m/C.dll", "m/b.dll"]
        .map(Into::into)
        .into();
    let mut today = files.clone();
    today.sort();
    apply_order(&[], &mut files);
    assert_eq!(files, today);
    apply_order(
        &parse_order("ghost.dll\nD.DLL\n#a.dll\nb.dll\nd.dll\n"),
        &mut files,
    );
    let expected: Vec<PathBuf> = ["m/d.dll", "m/b.dll", "m/C.dll", "m/a.dll"]
        .map(Into::into)
        .into();
    assert_eq!(files, expected);
}

#[test]
fn disables_and_enables_by_moving() {
    let temp = Temp::new();
    let dir = temp.mods();
    temp.file("mods/Menu.dll", "menu");
    set_enabled(&dir, "menu.DLL", false).unwrap();
    assert!(!temp.has("mods/Menu.dll"));
    assert_eq!(temp.read("mods/disabled/Menu.dll"), "menu");
    assert_eq!(names(&dir), [off("Menu.dll")]);
    set_enabled(&dir, "menu.dll", false).unwrap();
    set_enabled(&dir, "menu.dll", true).unwrap();
    set_enabled(&dir, "menu.dll", true).unwrap();
    assert_eq!(temp.read("mods/Menu.dll"), "menu");
    assert_eq!(
        kind(set_enabled(&dir, "other.dll", true)),
        ErrorKind::NotFound
    );
}

#[test]
fn never_overwrites_the_other_copy_when_toggling() {
    let temp = Temp::new();
    let dir = temp.mods();
    temp.file("mods/a.dll", "new");
    temp.file("mods/disabled/a.dll", "old");
    assert_eq!(
        kind(set_enabled(&dir, "a.dll", false)),
        ErrorKind::AlreadyExists
    );
    assert_eq!(
        kind(set_enabled(&dir, "a.dll", true)),
        ErrorKind::AlreadyExists
    );
    assert_eq!(temp.read("mods/a.dll"), "new");
    assert_eq!(temp.read("mods/disabled/a.dll"), "old");
}

#[test]
fn refuses_names_that_leave_the_mods_folder() {
    let temp = Temp::new();
    let dir = temp.mods();
    temp.file("mods/a.dll", "a");
    temp.file("outside.dll", "keep");
    for name in [
        "../outside.dll",
        "..\\outside.dll",
        "disabled/a.dll",
        "C:a.dll",
        "a.txt",
        "..",
        "",
        "CON.dll",
        "nul.dll",
        "aux.asi",
        "Prn.dll",
        "com1.dll",
        "LPT9.asi",
        "com\u{b9}.dll",
        "lpt\u{b2}.dll",
        "con.foo.dll",
        "conin$.dll",
        "a.dll.",
        "a.dll ",
    ] {
        assert_eq!(kind(remove(&dir, name)), ErrorKind::InvalidInput, "{name}");
        assert_eq!(
            kind(set_enabled(&dir, name, false)),
            ErrorKind::InvalidInput,
            "{name}"
        );
        assert_eq!(
            kind(set_position(&dir, name, 1)),
            ErrorKind::InvalidInput,
            "{name}"
        );
    }
    let outside = temp.0.join("outside.dll");
    assert_eq!(
        kind(remove(&dir, outside.to_str().unwrap())),
        ErrorKind::InvalidInput
    );
    assert_eq!(temp.read("outside.dll"), "keep");
}

#[test]
fn adds_a_copy_and_creates_the_folder() {
    let temp = Temp::new();
    let dir = temp.mods();
    let source = temp.file("downloads/new.asi", "one");
    assert_eq!(add(&dir, &source, false).unwrap(), dir.join("new.asi"));
    assert_eq!(temp.read("mods/new.asi"), "one");
    assert_eq!(temp.read("downloads/new.asi"), "one");
    assert!(!temp.has("mods/new.asi.part"));
}

#[test]
fn add_refuses_other_files() {
    let temp = Temp::new();
    let dir = temp.mods();
    let text = temp.file("downloads/readme.txt", "x");
    assert_eq!(kind(add(&dir, &text, true)), ErrorKind::InvalidInput);
    assert_eq!(
        kind(add(&dir, &temp.0.join("downloads/gone.dll"), true)),
        ErrorKind::NotFound
    );
    fs::create_dir_all(temp.0.join("downloads/folder.dll")).unwrap();
    assert_eq!(
        kind(add(&dir, &temp.0.join("downloads/folder.dll"), true)),
        ErrorKind::NotFound
    );
    assert!(!dir.exists());
}

#[test]
fn add_replaces_only_when_asked_and_keeps_the_old_file() {
    let temp = Temp::new();
    let dir = temp.mods();
    temp.file("mods/disabled/x.dll", "old");
    let source = temp.file("downloads/X.dll", "new");
    assert_eq!(kind(add(&dir, &source, false)), ErrorKind::AlreadyExists);
    assert_eq!(temp.read("mods/disabled/x.dll"), "old");
    add(&dir, &source, true).unwrap();
    assert_eq!(temp.read("mods/X.dll"), "new");
    assert!(!temp.has("mods/disabled/x.dll"));
    assert_eq!(temp.read("mods/removed/x.dll"), "old");
}

#[test]
fn add_refuses_the_installed_file_itself() {
    let temp = Temp::new();
    let dir = temp.mods();
    let installed = temp.file("mods/a.dll", "a");
    assert_eq!(kind(add(&dir, &installed, true)), ErrorKind::InvalidInput);
    assert_eq!(temp.read("mods/a.dll"), "a");
}

#[test]
fn removes_into_removed_without_replacing_earlier_removals() {
    let temp = Temp::new();
    let dir = temp.mods();
    temp.file("mods/a.dll", "first");
    remove(&dir, "a.dll").unwrap();
    temp.file("mods/a.dll", "second");
    temp.file("mods/disabled/a.dll", "third");
    remove(&dir, "A.dll").unwrap();
    assert!(list(&dir).unwrap().is_empty());
    assert_eq!(temp.read("mods/removed/a.dll"), "first");
    assert_eq!(temp.read("mods/removed/a (2).dll"), "second");
    assert_eq!(temp.read("mods/removed/a (3).dll"), "third");
    assert_eq!(kind(remove(&dir, "a.dll")), ErrorKind::NotFound);
}

#[test]
fn moves_a_mod_in_the_load_order() {
    let temp = Temp::new();
    let dir = temp.mods();
    for name in ["a.dll", "b.dll", "c.asi"] {
        temp.file(&format!("mods/{name}"), name);
    }
    set_position(&dir, "c.asi", 1).unwrap();
    assert_eq!(
        names(&dir),
        [on("c.asi", 1), on("a.dll", 2), on("b.dll", 3)]
    );
    set_position(&dir, "C.ASI", 99).unwrap();
    assert_eq!(
        names(&dir),
        [on("a.dll", 1), on("b.dll", 2), on("c.asi", 3)]
    );
    set_position(&dir, "b.dll", 1).unwrap();
    assert_eq!(
        names(&dir),
        [on("b.dll", 1), on("a.dll", 2), on("c.asi", 3)]
    );
    assert_eq!(
        temp.read("mods/load-order.txt"),
        format!("{ORDER_HEADER}\r\nb.dll\r\na.dll\r\nc.asi\r\n")
    );
    assert!(!temp.has("mods/load-order.txt.part"));
    assert_eq!(
        kind(set_position(&dir, "b.dll", 0)),
        ErrorKind::InvalidInput
    );
    assert_eq!(kind(set_position(&dir, "z.dll", 1)), ErrorKind::NotFound);
}

#[test]
fn reordering_keeps_comments_and_names_of_absent_mods() {
    let temp = Temp::new();
    let dir = temp.mods();
    temp.file("mods/a.dll", "a");
    temp.file("mods/b.dll", "b");
    temp.file("mods/disabled/off.dll", "off");
    temp.file(
        "mods/load-order.txt",
        "first-gone.dll\n# mine\na.dll\noff.dll\nb.dll\n",
    );
    set_position(&dir, "b.dll", 1).unwrap();
    assert_eq!(
        temp.read("mods/load-order.txt"),
        "# mine\r\nfirst-gone.dll\r\nb.dll\r\na.dll\r\noff.dll\r\n"
    );
    set_enabled(&dir, "off.dll", true).unwrap();
    assert_eq!(
        names(&dir),
        [on("b.dll", 1), on("a.dll", 2), on("off.dll", 3)]
    );
}

#[test]
fn all_off_is_a_marker_beside_the_disabled_folder() {
    let temp = Temp::new();
    let dir = temp.mods();
    set_all_off(&dir, true).unwrap();
    assert!(is_all_off(&dir));
    temp.file("mods/a.dll", "a");
    set_enabled(&dir, "a.dll", false).unwrap();
    assert!(dir.join(DISABLED_DIR).is_dir());
    set_all_off(&dir, true).unwrap();
    set_all_off(&dir, false).unwrap();
    set_all_off(&dir, false).unwrap();
    assert!(!is_all_off(&dir));
    assert_eq!(names(&dir), [off("a.dll")]);
}

#[test]
fn nothing_is_written_inside_the_game_folder() {
    let temp = Temp::new();
    let dir = temp.mods();
    temp.file("mods/a.dll", "a");
    let source = temp.file("downloads/b.dll", "b");
    temp.file(GAME_EXE, "");
    assert_eq!(game_folder_of(&dir), Some(temp.0.clone()));
    let refused = [
        set_enabled(&dir, "a.dll", false),
        add(&dir, &source, false).map(|_| ()),
        remove(&dir, "a.dll"),
        set_position(&dir, "a.dll", 1),
        set_all_off(&dir, true),
    ];
    for result in refused {
        assert_eq!(result.unwrap_err().kind(), ErrorKind::PermissionDenied);
    }
    // Looking is still allowed, and nothing changed.
    assert_eq!(list(&dir).unwrap().len(), 1);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
}

#[test]
fn ordinary_names_close_to_devices_are_accepted() {
    for name in ["console.dll", "com10.dll", "lpt.asi", "nullify.dll", "a.con.dll"] {
        assert!(check_name(name).is_ok(), "{name}");
    }
}

/// Makes `link` a junction to the folder `target`; false where junctions
/// cannot be made, and the test using it then checks nothing.
fn junction(link: &Path, target: &Path) -> bool {
    fs::create_dir_all(target).unwrap();
    if let Some(parent) = link.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    std::process::Command::new("cmd")
        .arg("/C")
        .arg("mklink")
        .arg("/J")
        .arg(link)
        .arg(target)
        .output()
        .is_ok_and(|out| out.status.success())
        && link.is_dir()
}

fn assert_all_refused(dir: &Path, source: &Path) {
    let refused = [
        set_enabled(dir, "a.dll", false),
        add(dir, source, false).map(|_| ()),
        remove(dir, "a.dll"),
        set_position(dir, "a.dll", 1),
        set_all_off(dir, true),
    ];
    for result in refused {
        assert_eq!(result.unwrap_err().kind(), ErrorKind::PermissionDenied);
    }
}

#[test]
fn a_junction_into_the_game_folder_is_refused() {
    let temp = Temp::new();
    let game = temp.0.join("game");
    temp.file("game/game_scarlett_master.exe", "");
    let dir = temp.mods();
    if !junction(&dir, &game.join("mods")) {
        eprintln!("junctions unavailable: test skipped");
        return;
    }
    temp.file("mods/a.dll", "a");
    let source = temp.file("downloads/b.dll", "b");
    assert_eq!(game_folder_of(&dir), None);
    assert_all_refused(&dir, &source);
    assert_eq!(fs::read_dir(game.join("mods")).unwrap().count(), 1);
}

#[test]
fn junctioned_disabled_or_removed_folders_into_the_game_folder_are_refused() {
    for sub in [DISABLED_DIR, REMOVED_DIR] {
        let temp = Temp::new();
        let game = temp.0.join("game");
        temp.file("game/game_scarlett_master.exe", "");
        let dir = temp.mods();
        temp.file("mods/a.dll", "a");
        if !junction(&dir.join(sub), &game.join("inner")) {
            eprintln!("junctions unavailable: test skipped");
            return;
        }
        let source = temp.file("downloads/b.dll", "b");
        assert_all_refused(&dir, &source);
        assert!(temp.has("mods/a.dll"), "{sub}");
        assert_eq!(fs::read_dir(game.join("inner")).unwrap().count(), 0, "{sub}");
    }
}

#[test]
fn a_junction_elsewhere_is_still_allowed() {
    let temp = Temp::new();
    let dir = temp.mods();
    if !junction(&dir, &temp.0.join("elsewhere")) {
        eprintln!("junctions unavailable: test skipped");
        return;
    }
    temp.file("mods/a.dll", "a");
    set_enabled(&dir, "a.dll", false).unwrap();
    assert!(temp.has("elsewhere/disabled/a.dll"));
}
