//! The settings editor: the `.ini` files of a managed package. A save goes
//! through `apply` like every change, so the library knows the new content and
//! undo takes it back.
use super::*;
use crate::mods::ini::Setting;

#[derive(Debug, Serialize)]
pub(crate) struct IniFile {
    /// The copy beside tequila.exe, where there is one.
    path: String,
    /// Of every copy, to notice a change made while the editor was open.
    hash: String,
    settings: Vec<Setting>,
}

#[derive(Deserialize)]
struct Edit {
    path: String,
    hash: String,
    changes: Vec<Setting>,
}

/// Each `.ini` of `p` that is in place, with all its copies, the first first.
fn inis(p: &Package) -> Result<Vec<Vec<String>>> {
    let placed = placements(&Map::from([(p.id.clone(), p.clone())]))?;
    let mut groups: Map<String, Vec<String>> = Map::new();
    for (key, (rel, _)) in &placed {
        let logical = key.strip_prefix("native/").unwrap_or(key);
        // (Profiles say how Tequila treats a mod; they are no mod's options.)
        if install::has_extension(rel, &["ini"]) && !logical.starts_with("mods/compat/") {
            let copies = groups.entry(logical.to_owned()).or_default();
            if key.starts_with("native/") {
                copies.push(rel.clone());
            } else {
                copies.insert(0, rel.clone());
            }
        }
    }
    Ok(groups.into_values().collect())
}

/// The content of a copy, unless it is missing or too large to be settings.
fn content(root: &Path, rel: &str) -> Result<Option<Vec<u8>>> {
    let path = check(root, rel)?;
    if !path.is_file() || path.metadata()?.len() > 4 * 1024 * 1024 {
        return Ok(None);
    }
    Ok(Some(fs::read(path)?))
}

fn read_group(root: &Path, copies: &[String]) -> Result<Option<IniFile>> {
    let mut hash = String::new();
    let mut shown = None;
    for rel in copies {
        let Some(bytes) = content(root, rel)? else {
            continue;
        };
        hash.push_str(&hex::encode(Sha256::digest(&bytes)));
        if shown.is_none() {
            shown = ini::settings(&bytes).map(|settings| (rel.clone(), settings));
        }
    }
    Ok(shown
        .filter(|(_, settings)| !settings.is_empty())
        .map(|(path, settings)| IniFile {
            path,
            hash,
            settings,
        }))
}

pub(super) fn files(root: &Path, p: &Package) -> Result<Vec<IniFile>> {
    let mut files = Vec::new();
    for copies in inis(p)? {
        files.extend(read_group(root, &copies)?);
    }
    Ok(files)
}

/// Whether a mod is switched off by its own `enabled=0`. Only the switch of the
/// whole mod counts: before any section, in the first one, or in a general one.
/// A later `[Radar] enabled=0` turns off a feature, not the mod.
pub(super) fn off_inside(files: &[IniFile]) -> bool {
    files.iter().any(|file| {
        let first = file.settings.first().map(|s| &s.section);
        file.settings.iter().any(|s| {
            s.key.eq_ignore_ascii_case("enabled")
                && (s.section.is_empty()
                    || Some(&s.section) == first
                    || ["general", "main", "settings"]
                        .iter()
                        .any(|name| s.section.eq_ignore_ascii_case(name)))
                && ["0", "false", "off", "no"]
                    .iter()
                    .any(|off| s.value.eq_ignore_ascii_case(off))
        })
    })
}

/// The settings of an installed package, for the editor.
pub(crate) fn read_settings(root: &Path, id: &str) -> Result<Vec<IniFile>> {
    let lib = current(root)?;
    let p = lib
        .packages
        .get(id)
        .filter(|p| !p.manual)
        .context("Not installed")?;
    files(root, p)
}

/// Writes the edited values into `next`'s package `id`, and returns the files
/// for `apply` to write.
pub(super) fn edit(root: &Path, next: &mut Library, id: &str, json: &str) -> Result<Set<String>> {
    let edit: Edit = serde_json::from_str(json).context("Invalid settings")?;
    let p = next
        .packages
        .get_mut(id)
        .filter(|p| !p.manual)
        .context("Not installed")?;
    let mut found = None;
    for copies in inis(p)? {
        if let Some(file) = read_group(root, &copies)?.filter(|f| f.path == edit.path) {
            found = Some((copies, file));
        }
    }
    let (copies, file) = found.context("That settings file is no longer there")?;
    ensure!(
        file.hash == edit.hash,
        "The file changed since it was opened. Open the settings again."
    );
    let mut merged = Set::new();
    for rel in copies {
        let Some(old) = content(root, &rel)? else {
            continue;
        };
        // The other copy may lack a key; it gets those it has.
        let mut changes = edit.changes.clone();
        if rel != file.path {
            let have = ini::settings(&old).unwrap_or_default();
            changes.retain(|c| have.iter().any(|h| h.same_key(c)));
        }
        let new = ini::set(&old, &changes)?;
        if new != old {
            let mut tmp = tempfile::NamedTempFile::new()?;
            tmp.write_all(&new)?;
            p.files.insert(rel.clone(), remember(root, tmp.path())?);
            merged.insert(filekey(&rel));
        }
    }
    Ok(merged)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_both_copies_tracks_them_and_undoes() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        fs::create_dir_all(root.join("native"))?;
        fs::write(root.join("native/vise_core.dll"), b"")?;
        let src = root.join("src");
        fs::create_dir_all(src.join("plugins"))?;
        fs::write(src.join("plugins/sample.asi"), pe::sample::dll(&[]))?;
        let shipped = "; top\r\n[General]\r\nenabled=1 ; master\r\nname=abc\r\n";
        fs::write(src.join("plugins/sample.ini"), shipped)?;
        add(root, &[src], false, None)?;
        let id = read(root)?.last;
        let rels = ["plugins/sample.ini", "native/plugins/sample.ini"];
        let file = read_settings(root, &id)?.remove(0);
        assert_eq!(file.path, rels[0]);
        assert!(!off_inside(std::slice::from_ref(&file)));
        let request = |hash: &str, value: &str| {
            serde_json::json!({"path": rels[0], "hash": hash,
                "changes": [{"section": "General", "key": "enabled", "nth": 0, "value": value}]})
            .to_string()
        };
        action(root, "ini", &id, &request(&file.hash, "0"))?;
        let wanted = shipped.replace("enabled=1", "enabled=0");
        for rel in rels {
            assert_eq!(fs::read_to_string(root.join(rel))?, wanted);
            assert_eq!(
                read(root)?.packages[&id].files[rel],
                digest(&root.join(rel))?
            );
        }
        assert!(describe(&root.join("mods"))?.off_inside.contains(&id));
        // The edit is no outside change: the package still switches and undoes.
        action(root, "toggle", &id, "")?;
        action(root, "toggle", &id, "")?;
        action(root, "undo", "", "")?;
        action(root, "undo", "", "")?;
        action(root, "undo", "", "")?;
        for rel in rels {
            assert_eq!(fs::read_to_string(root.join(rel))?, shipped);
        }
        // A file changed while the editor was open is left alone.
        fs::write(root.join(rels[0]), "enabled=1\nother=2\n")?;
        assert!(action(root, "ini", &id, &request(&file.hash, "0")).is_err());
        assert_eq!(
            fs::read_to_string(root.join(rels[0]))?,
            "enabled=1\nother=2\n"
        );
        Ok(())
    }
}
