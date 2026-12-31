//! Undo. Each change keeps the journal `apply` made of it: what the library
//! listed, and the hash of every file before and after. The blobs are already in
//! the library. A change is only taken back while everything is still as it left
//! it, so nothing that was edited since is overwritten.
use super::*;

const HISTORY: &str = "ModLibrary/history.json";
const KEPT: usize = 15;
const LARGEST: u64 = 32 * 1024 * 1024;
const CHANGED: &str = "The library changed since then, so that change can no longer be undone.";

/// The parts of the library that undo brings back. The catalog, ignored warnings
/// and the last good session stay as they are.
#[derive(Serialize, Deserialize)]
struct Snapshot {
    packages: Map<String, Package>,
    previous: Map<String, Package>,
    presets: Map<String, Set<String>>,
    active: String,
    safe: bool,
    last: String,
}

#[derive(Serialize, Deserialize)]
struct Entry {
    title: String,
    /// The whole library before and after, as older launchers wrote it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    old: Option<Snapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    new: Option<Snapshot>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    delta: Option<Delta>,
    before: Files,
    after: Files,
}

/// A change without the packages it left alone. Those are taken from the library
/// as it is when undoing, which has to match the fingerprints kept here.
#[derive(Serialize, Deserialize)]
struct Delta {
    old: Header,
    new: Header,
    /// Each package after the change, with its fingerprint. None for a manual
    /// one that is on, which is read from the disk each time.
    packages: Map<String, Option<String>>,
    previous: Map<String, String>,
    /// How to get each package from before the change.
    old_packages: Map<String, Source>,
    old_previous: Map<String, Source>,
}

#[derive(Serialize, Deserialize)]
struct Header {
    presets: Map<String, Set<String>>,
    active: String,
    safe: bool,
    last: String,
}

#[derive(Serialize, Deserialize)]
enum Source {
    /// The manual package that is on, whatever the disk says it is.
    Live,
    /// What differs from the package of the same id after the change.
    Patch {
        from_previous: bool,
        title: String,
        version: String,
        enabled: bool,
        manual: bool,
        set: Files,
        drop: Vec<String>,
        defaults: Option<Files>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shared: Option<Files>,
    },
    Full(Package),
}

fn live(p: &Package) -> bool {
    p.manual && p.enabled
}

fn fingerprint(p: &Package) -> Result<String> {
    Ok(hex::encode(Sha256::digest(serde_json::to_vec(p)?)))
}

fn matching(shelf: &Map<String, Package>, id: &str, wanted: &str) -> Result<Package> {
    let p = shelf.get(id).context(CHANGED)?;
    ensure!(fingerprint(p)? == wanted, CHANGED);
    Ok(p.clone())
}

fn header(s: &Snapshot) -> Header {
    Header {
        presets: s.presets.clone(),
        active: s.active.clone(),
        safe: s.safe,
        last: s.last.clone(),
    }
}

fn assemble(packages: Map<String, Package>, previous: Map<String, Package>, h: Header) -> Snapshot {
    Snapshot {
        packages,
        previous,
        presets: h.presets,
        active: h.active,
        safe: h.safe,
        last: h.last,
    }
}

impl Source {
    /// The smallest way to say `old`, given what is there after the change.
    fn of(old: &Package, id: &str, new: &Snapshot) -> Self {
        let mut best: Option<(usize, Self)> = None;
        for (from_previous, shelf) in [(false, &new.packages), (true, &new.previous)] {
            let Some(base) = shelf
                .get(id)
                .filter(|b| b.id == old.id && (from_previous || !live(b)))
            else {
                continue;
            };
            let set: Files = old
                .files
                .iter()
                .filter(|(rel, h)| base.files.get(*rel) != Some(*h))
                .map(|(rel, h)| (rel.clone(), h.clone()))
                .collect();
            let drop: Vec<String> = base
                .files
                .keys()
                .filter(|rel| !old.files.contains_key(*rel))
                .cloned()
                .collect();
            let cost = set.len() + drop.len();
            if (cost == 0 || cost < old.files.len())
                && best.as_ref().is_none_or(|(least, _)| cost < *least)
            {
                let patch = Self::Patch {
                    from_previous,
                    title: old.title.clone(),
                    version: old.version.clone(),
                    enabled: old.enabled,
                    manual: old.manual,
                    set,
                    drop,
                    defaults: (base.defaults != old.defaults).then(|| old.defaults.clone()),
                    shared: (base.shared != old.shared).then(|| old.shared.clone()),
                };
                best = Some((cost, patch));
            }
        }
        best.map_or_else(|| Self::Full(old.clone()), |(_, patch)| patch)
    }

    fn package(self, id: &str, new: &Snapshot) -> Result<Option<Package>> {
        Ok(match self {
            Self::Live => new.packages.get(id).cloned(),
            Self::Full(p) => Some(p),
            Self::Patch {
                from_previous,
                title,
                version,
                enabled,
                manual,
                set,
                drop,
                defaults,
                shared,
            } => {
                let shelf = if from_previous {
                    &new.previous
                } else {
                    &new.packages
                };
                let mut p = shelf.get(id).context(CHANGED)?.clone();
                p.title = title;
                p.version = version;
                p.enabled = enabled;
                p.manual = manual;
                for rel in drop {
                    p.files.remove(&rel);
                }
                p.files.extend(set);
                if let Some(defaults) = defaults {
                    p.defaults = defaults;
                }
                if let Some(shared) = shared {
                    p.shared = shared;
                }
                Some(p)
            }
        })
    }

    fn blobs(&self, used: &mut Set<String>) {
        match self {
            Self::Live => {}
            Self::Full(p) => gc::blobs(p, used),
            Self::Patch {
                set,
                defaults,
                shared,
                ..
            } => {
                used.extend(set.values().cloned());
                used.extend(defaults.iter().flat_map(|d| d.values().cloned()));
                used.extend(shared.iter().flat_map(|s| s.values().cloned()));
            }
        }
    }
}

impl Delta {
    fn between(old: &Snapshot, new: &Snapshot) -> Result<Self> {
        let mut packages = Map::new();
        for (id, p) in &new.packages {
            let mark = if live(p) { None } else { Some(fingerprint(p)?) };
            packages.insert(id.clone(), mark);
        }
        let mut previous = Map::new();
        for (id, p) in &new.previous {
            previous.insert(id.clone(), fingerprint(p)?);
        }
        let old_packages = old
            .packages
            .iter()
            .map(|(id, p)| {
                let source = if live(p) && new.packages.get(id) == Some(p) {
                    Source::Live
                } else {
                    Source::of(p, id, new)
                };
                (id.clone(), source)
            })
            .collect();
        let old_previous = old
            .previous
            .iter()
            .map(|(id, p)| (id.clone(), Source::of(p, id, new)))
            .collect();
        Ok(Self {
            old: header(old),
            new: header(new),
            packages,
            previous,
            old_packages,
            old_previous,
        })
    }

    /// The library before and after the change, rebuilt around `now`.
    fn expand(self, now: &Library) -> Result<(Snapshot, Snapshot)> {
        let mut packages = Map::new();
        for (id, mark) in &self.packages {
            match mark {
                Some(mark) => {
                    packages.insert(id.clone(), matching(&now.packages, id, mark)?);
                }
                None => {
                    if let Some(p) = now.packages.get(id) {
                        ensure!(live(p), CHANGED);
                        packages.insert(id.clone(), p.clone());
                    }
                }
            }
        }
        let mut previous = Map::new();
        for (id, mark) in &self.previous {
            previous.insert(id.clone(), matching(&now.previous, id, mark)?);
        }
        let new = assemble(packages, previous, self.new);
        let restore = |sources: Map<String, Source>| -> Result<Map<String, Package>> {
            let mut shelf = Map::new();
            for (id, source) in sources {
                if let Some(p) = source.package(&id, &new)? {
                    shelf.insert(id, p);
                }
            }
            Ok(shelf)
        };
        let old = assemble(
            restore(self.old_packages)?,
            restore(self.old_previous)?,
            self.old,
        );
        Ok((old, new))
    }
}

fn snapshot(l: &Library) -> Snapshot {
    Snapshot {
        packages: l.packages.clone(),
        previous: l.previous.clone(),
        presets: l.presets.clone(),
        active: l.active.clone(),
        safe: l.safe,
        last: l.last.clone(),
    }
}

/// What must be unchanged since. Manual files that are on are read from the disk
/// each time, so they say nothing.
type State<'a> = (
    Map<&'a String, &'a Package>,
    &'a Map<String, Package>,
    &'a Map<String, Set<String>>,
    &'a str,
    bool,
);
fn state(s: &Snapshot) -> State<'_> {
    let kept = s.packages.iter().filter(|(_, p)| !live(p)).collect();
    (kept, &s.previous, &s.presets, &s.active, s.safe)
}

fn file(root: &Path) -> Result<Option<Vec<u8>>> {
    let path = check(root, HISTORY)?;
    if !path.try_exists()? {
        return Ok(None);
    }
    ensure!(path.metadata()?.len() < LARGEST, "Undo history too large");
    Ok(Some(fs::read(path)?))
}

/// An error when there is a history that cannot be fully understood.
fn load(root: &Path) -> Result<Vec<Entry>> {
    let Some(bytes) = file(root)? else {
        return Ok(Vec::new());
    };
    let list: Vec<Entry> = serde_json::from_slice(&bytes)?;
    ensure!(
        list.iter()
            .all(|e| e.delta.is_some() || e.old.is_some() && e.new.is_some()),
        "Unknown undo entry"
    );
    Ok(list)
}

/// An unreadable history is an empty one.
fn entries(root: &Path) -> Vec<Entry> {
    load(root).unwrap_or_default()
}

/// Adds every object that some entry could bring back.
pub(super) fn references(root: &Path, used: &mut Set<String>) -> Result<()> {
    for e in load(root)? {
        used.extend(e.before.into_values().chain(e.after.into_values()));
        for s in e.old.iter().chain(&e.new) {
            for p in s.packages.values().chain(s.previous.values()) {
                gc::blobs(p, used);
            }
        }
        if let Some(d) = &e.delta {
            for source in d.old_packages.values().chain(d.old_previous.values()) {
                source.blobs(used);
            }
        }
    }
    Ok(())
}

pub(super) fn latest(root: &Path) -> Option<String> {
    // Only the titles are built; the rest of the file is skipped over.
    #[derive(Deserialize)]
    struct Title {
        title: String,
    }
    let bytes = file(root).ok()??;
    let mut list: Vec<Title> = serde_json::from_slice(&bytes).ok()?;
    list.pop().map(|e| e.title)
}

pub(super) fn clear(root: &Path) {
    if let Ok(path) = check(root, HISTORY) {
        let _ = fs::remove_file(path);
    }
}

/// Rewrites whole-library entries of older launchers in the small form.
fn compact(list: &mut [Entry], claimed: &Map<String, String>) {
    for e in list {
        if let (Some(old), Some(new)) = (&e.old, &mut e.new) {
            let mut made = Library {
                packages: std::mem::take(&mut new.packages),
                ..Default::default()
            };
            release(&mut made, claimed);
            new.packages = made.packages;
            if let Ok(delta) = Delta::between(old, new) {
                e.delta = Some(delta);
                e.old = None;
                e.new = None;
            }
        }
    }
}

/// Remembers a change that was made. It is made already, so a history that
/// cannot be written only loses the undo.
pub(super) fn record(
    root: &Path,
    title: String,
    old: &Library,
    new: &Library,
    (before, after): (Files, Files),
) {
    let (was, is) = (snapshot(old), snapshot(new));
    if state(&was) == state(&is) && before.is_empty() {
        return;
    }
    let Ok(delta) = Delta::between(&was, &is) else {
        clear(root);
        return;
    };
    let mut list = entries(root);
    list.push(Entry {
        title,
        old: None,
        new: None,
        delta: Some(delta),
        before,
        after,
    });
    let extra = list.len().saturating_sub(KEPT);
    list.drain(..extra);
    compact(&mut list, &claimed(&installer::claims(root)));
    if save(root, HISTORY, &list).is_err() {
        clear(root);
    }
}

pub(super) fn undo(root: &Path) -> Result<String> {
    let mut list = entries(root);
    let mut entry = list.pop().context("Nothing to undo")?;
    let now = current(root)?;
    let claimed = claimed(&installer::claims(root));
    let (old, mut new) = match entry.delta.take() {
        Some(delta) => delta.expand(&now)?,
        None => entry
            .old
            .take()
            .zip(entry.new.take())
            .context("Damaged undo history")?,
    };
    let mut made = Library {
        packages: std::mem::take(&mut new.packages),
        ..Default::default()
    };
    release(&mut made, &claimed);
    new.packages = made.packages;
    ensure!(state(&snapshot(&now)) == state(&new), CHANGED);
    // Everything is looked at before anything is touched.
    for (rel, h) in &entry.after {
        policy(rel)?;
        ensure!(
            !claimed.contains_key(&filekey(rel)),
            "{rel} belongs to Marketplace now. Nothing was undone."
        );
        let path = check(root, rel)?;
        let actual = if path.exists() {
            digest(&path)?
        } else {
            String::new()
        };
        ensure!(actual == *h, "{rel} was edited since. Nothing was undone.");
        let Some(wanted) = entry.before.get(rel) else {
            anyhow::bail!("Damaged undo history for {rel}");
        };
        if !wanted.is_empty() {
            ensure!(
                digest(&blob(root, wanted)?)? == *wanted,
                "Damaged library object for {rel}"
            );
        }
    }
    let mut next = now.clone();
    next.packages = old.packages;
    next.previous = old.previous;
    next.presets = old.presets;
    next.active = old.active;
    next.safe = old.safe;
    next.last = old.last;
    // Settings are listed as they are put back, the player's edits and all.
    for p in next.packages.values_mut() {
        for (rel, h) in &mut p.files {
            if config_file(rel)
                && let Some(back) = entry.before.get(rel).filter(|b| !b.is_empty())
            {
                *h = back.clone();
            }
        }
    }
    let journal = Journal {
        old: now,
        before: entry.after,
        after: entry.before,
    };
    commit(root, &journal, &next)?;
    compact(&mut list, &claimed);
    if save(root, HISTORY, &list).is_err() {
        clear(root);
    }
    Ok(entry.title)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pack(root: &Path, v: &str) -> PathBuf {
        let dir = root.join(format!("src-{v}"));
        fs::create_dir_all(dir.join("plugins")).unwrap();
        fs::create_dir_all(dir.join("scripts")).unwrap();
        fs::write(dir.join("plugins/sample.asi"), pe::sample::dll(&[])).unwrap();
        fs::write(dir.join("plugins/sample.ini"), "[a]\nx=1\n").unwrap();
        fs::write(dir.join("scripts/example.luau"), v).unwrap();
        dir
    }

    #[test]
    fn walks_back_through_changes() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let script = root.join("scripts/example.luau");
        add(root, &[pack(root, "v1")], false, None)?;
        let id = read(root)?.last;
        add(root, &[pack(root, "v2")], true, None)?;
        action(root, "toggle", &id, "")?;
        action(root, "remove", &id, "")?;
        assert!(latest(root).is_some());
        action(root, "undo", "", "")?;
        assert!(!script.exists() && !read(root)?.packages[&id].enabled);
        action(root, "undo", "", "")?;
        assert_eq!(fs::read_to_string(&script)?, "v2");
        action(root, "undo", "", "")?;
        assert_eq!(fs::read_to_string(&script)?, "v1");
        action(root, "undo", "", "")?;
        assert!(!script.exists() && read(root)?.packages.is_empty());
        assert!(!root.join("plugins/sample.ini").exists());
        assert!(action(root, "undo", "", "").is_err());
        Ok(())
    }

    #[test]
    fn never_overwrites_what_was_edited_since() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let script = root.join("scripts/example.luau");
        add(root, &[pack(root, "v1")], false, None)?;
        add(root, &[pack(root, "v2")], true, None)?;
        fs::write(&script, "mine")?;
        let error = action(root, "undo", "", "").unwrap_err().to_string();
        assert!(error.contains("edited since"), "{error}");
        assert_eq!(fs::read_to_string(&script)?, "mine");
        fs::write(&script, "v2")?;
        action(root, "undo", "", "")?;
        assert_eq!(fs::read_to_string(&script)?, "v1");
        Ok(())
    }

    #[test]
    fn keeps_only_the_latest_changes() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        add(root, &[pack(root, "v1")], false, None)?;
        let id = read(root)?.last;
        for _ in 0..KEPT + 3 {
            action(root, "toggle", &id, "")?;
        }
        assert_eq!(entries(root).len(), KEPT);
        Ok(())
    }

    /// Runs changes of every shape, then undoes them one by one. With `legacy`
    /// each entry is first written as an older launcher kept it.
    fn there_and_back(legacy: bool) -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let held = |l: &Library| (l.packages.clone(), l.previous.clone(), l.presets.clone());
        let mut seen = Vec::new();
        let mut older = Vec::new();
        let steps = [
            "v1", "v2", "toggle", "toggle", "save", "rollback", "preset", "remove", "rollback",
        ];
        for step in steps {
            let before = current(root)?;
            seen.push(held(&before));
            match step {
                "v1" | "v2" => {
                    add(root, &[pack(root, step)], true, None)?;
                }
                "save" => {
                    action(root, step, "Mine", "")?;
                }
                "preset" => {
                    action(root, step, "Multiplayer", "")?;
                }
                _ => {
                    let id = read(root)?.last;
                    action(root, step, &id, "")?;
                }
            }
            let made = entries(root).pop().context("Not recorded")?;
            older.push(Entry {
                title: made.title,
                old: Some(snapshot(&before)),
                new: Some(snapshot(&current(root)?)),
                delta: None,
                before: made.before,
                after: made.after,
            });
        }
        assert_eq!(entries(root).len(), steps.len());
        if legacy {
            save(root, HISTORY, &older)?;
            assert!(latest(root).is_some());
        }
        for wanted in seen.into_iter().rev() {
            action(root, "undo", "", "")?;
            assert!(held(&current(root)?) == wanted);
        }
        assert!(latest(root).is_none());
        Ok(())
    }

    #[test]
    fn every_kind_of_change_is_undone_exactly() -> Result<()> {
        there_and_back(false)
    }

    #[test]
    fn history_of_an_older_launcher_is_undone_exactly() -> Result<()> {
        there_and_back(true)
    }

    #[test]
    fn a_switch_keeps_no_copy_of_the_package() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        add(root, &[pack(root, "v1")], false, None)?;
        let id = read(root)?.last;
        action(root, "toggle", &id, "")?;
        let entry = entries(root).pop().context("Not recorded")?;
        assert!(entry.old.is_none() && entry.new.is_none());
        let delta = entry.delta.context("No delta")?;
        assert!(matches!(
            &delta.old_packages[&id],
            Source::Patch { set, drop, defaults: None, .. } if set.is_empty() && drop.is_empty()
        ));
        Ok(())
    }
}
