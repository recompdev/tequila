//! Drops library objects that nothing can bring back any more: not an installed
//! or previous package, not the last good session, not the undo history.
use super::*;
use std::time::{Duration, SystemTime};
/// Younger objects may belong to a change that is not listed yet.
const GRACE: Duration = Duration::from_secs(10 * 60);
pub(super) fn blobs(p: &Package, used: &mut Set<String>) {
    used.extend(
        p.files
            .values()
            .chain(p.defaults.values())
            .chain(p.shared.values())
            .cloned(),
    );
}
/// Runs after a change that was made, so a failure only leaves objects behind.
pub(super) fn collect(root: &Path) {
    let _ = sweep(root);
}
/// Deletes nothing unless every list of references can be read.
fn sweep(root: &Path) -> Result<()> {
    if check(root, PENDING)?.try_exists()? || !check(root, STATE)?.try_exists()? {
        return Ok(());
    }
    let lib = read(root)?;
    let mut used = Set::new();
    for p in lib
        .packages
        .values()
        .chain(lib.previous.values())
        .chain(lib.good.iter().flat_map(Map::values))
    {
        blobs(p, &mut used);
    }
    history::references(root, &mut used)?;
    let now = SystemTime::now();
    for folder in fs::read_dir(check(root, "ModLibrary/objects")?)?.flatten() {
        if !folder.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        for e in fs::read_dir(folder.path()).into_iter().flatten().flatten() {
            let Some(name) = e.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            if used.contains(&name) {
                continue;
            }
            let old = e.metadata().is_ok_and(|m| {
                m.is_file()
                    && m.modified()
                        .ok()
                        .and_then(|at| now.duration_since(at).ok())
                        .is_some_and(|age| age > GRACE)
            });
            // (Only a file that is where an object of that name belongs.)
            if old && blob(root, &name).is_ok_and(|path| path == e.path()) {
                let _ = fs::remove_file(e.path());
            }
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    fn object(root: &Path, n: u32, age: u64) -> Result<String> {
        let h = format!("{n:064x}");
        let path = blob(root, &h)?;
        fs::create_dir_all(path.parent().context("No parent")?)?;
        fs::write(&path, b"x")?;
        fs::File::options()
            .write(true)
            .open(&path)?
            .set_modified(SystemTime::now() - Duration::from_secs(age))?;
        Ok(h)
    }
    fn package(file: &str, default: &str) -> serde_json::Value {
        serde_json::json!({"id": "a", "title": "A", "version": "1", "enabled": false,
            "manual": false, "files": {"mods/a.asi": file},
            "defaults": {"mods/a.ini": default}})
    }
    /// State and history that between them name objects 1 to 18.
    fn library(root: &Path) -> Result<Vec<String>> {
        let held = (1..=18)
            .map(|n| object(root, n, 3600))
            .collect::<Result<Vec<_>>>()?;
        let h = |n: usize| held[n - 1].as_str();
        let state = serde_json::json!({
            "packages": {"a": package(h(1), h(2))},
            "previous": {"a": package(h(3), h(4))},
            "good": {"a": package(h(5), h(6))},
        });
        let shelf = |p: serde_json::Value| {
            serde_json::json!({"packages": {"a": p}, "previous": {}, "presets": {},
                "active": "", "safe": false, "last": ""})
        };
        let header = serde_json::json!({"presets": {}, "active": "", "safe": false, "last": ""});
        let full = |a, b| serde_json::json!({"Full": package(h(a), h(b))});
        let patch = serde_json::json!({"Patch": {"from_previous": false, "title": "A",
            "version": "1", "enabled": true, "manual": false, "drop": [],
            "set": {"mods/a.asi": h(17)}, "defaults": {"mods/a.ini": h(18)}}});
        let delta = serde_json::json!({
            "old": header, "new": header, "packages": {}, "previous": {},
            "old_packages": {"a": full(13, 14), "b": full(15, 16)},
            "old_previous": {"a": patch},
        });
        let history = serde_json::json!([
            {"title": "older", "old": shelf(package(h(7), h(8))),
             "new": shelf(package(h(9), h(10))),
             "before": {"mods/a.asi": h(11)}, "after": {"mods/a.asi": h(12)}},
            {"title": "newer", "before": {}, "after": {}, "delta": delta},
        ]);
        save(root, STATE, &state)?;
        save(root, "ModLibrary/history.json", &history)?;
        Ok(held)
    }
    #[test]
    fn only_old_objects_that_nothing_names_are_deleted() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let held = library(root)?;
        let orphan = object(root, 100, 3600)?;
        let fresh = object(root, 101, 0)?;
        collect(root);
        for h in &held {
            assert!(blob(root, h)?.is_file(), "{h}");
        }
        assert!(!blob(root, &orphan)?.exists());
        assert!(blob(root, &fresh)?.is_file());
        Ok(())
    }
    #[test]
    fn nothing_is_deleted_when_references_may_be_missing() -> Result<()> {
        for (file, content) in [
            (STATE, None),
            (STATE, Some("{")),
            (PENDING, Some("{}")),
            ("ModLibrary/history.json", Some("[{")),
            (
                "ModLibrary/history.json",
                Some(r#"[{"title":"?","before":{},"after":{}}]"#),
            ),
        ] {
            let t = tempfile::tempdir()?;
            let root = t.path();
            library(root)?;
            let orphan = object(root, 100, 3600)?;
            match content {
                Some(content) => fs::write(root.join(file), content)?,
                None => fs::remove_file(root.join(file))?,
            }
            collect(root);
            assert!(blob(root, &orphan)?.is_file(), "{file}");
        }
        Ok(())
    }
}
