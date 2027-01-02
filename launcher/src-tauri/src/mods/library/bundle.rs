//! Select the mod payload of VISE distributions, never run their installers.
use super::*;

fn shared(file: &str) -> bool {
    matches!(
        file,
        "vise_core.dll"
            | "vicehook.dll"
            | "xinput1_4.dll"
            | "vise.ini"
            | "vicehook.ini"
            | "vise-menu-settings.json"
            | "vise-mnk.ini"
            | "vise-bundle.json"
            | "official.json"
            | "vise-luau.asi"
            | "vise-menu.asi"
            | "vise-mnk.asi"
            | "vise-textures.asi"
            | "vise-vfs.asi"
    ) || file.starts_with("vise_") && file.ends_with("_hook.dll")
}

fn reserved(dir: &str) -> bool {
    matches!(
        dir,
        "native"
            | "mods"
            | "plugins"
            | "scripts"
            | "profiles"
            | "modlibrary"
            | "data"
            | "cache"
            | "logs"
            | "licenses"
            | "webview"
            | "shader-replace"
            | "d3d12"
            | "dlss"
            | "fsr"
            | "streamline"
            | "xess"
            | "anr"
            | "mfg"
            | "marketplace-cache"
            | "runtime"
            | "hook"
            | "tools"
    )
}

// Private data may only accompany a matching top-level ASI. No proxy,
// binary, configuration or arbitrary application path is accepted here.
pub(super) fn private(rel: &str) -> Option<&str> {
    let (dir, rest) = rel.split_once('/')?;
    if reserved(dir)
        || !dir
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
    {
        return None;
    }
    let script = install::has_extension(rest, &["lua", "luau"]);
    let asset = install::has_extension(rest, &["png", "wav", "ogg", "jpg", "webp"]);
    ((!rest.contains('/') && script) || (rest.starts_with("lib/") && (script || asset)))
        .then_some(dir)
}

pub(super) fn validate_owners(files: &Files) -> Result<()> {
    let keys: Set<_> = files.keys().map(|s| filekey(s)).collect();
    for rel in &keys {
        let (prefix, path) = rel
            .strip_prefix("native/")
            .map_or(("", rel.as_str()), |p| ("native/", p));
        if let Some(dir) = private(path) {
            ensure!(
                keys.contains(&format!("{prefix}plugins/{dir}.asi")),
                "No plugin owns {rel}"
            );
        }
    }
    Ok(())
}

fn source_key(rel: &str) -> Option<&str> {
    let (dir, rest) = rel.split_once('/')?;
    (matches!(dir, "scripts" | "plugins" | "mods") && !rest.is_empty()).then_some(rel)
}

fn allowed_source(rel: &str) -> bool {
    rel.split('/').all(|part| {
        !part.starts_with('.')
            && !matches!(
                part,
                "hook"
                    | "tools"
                    | "docs"
                    | "sdk"
                    | "optional"
                    | "examples"
                    | "disabled"
                    | "licenses"
                    | "__macosx"
            )
    })
}

// A manifest describes destination names, not necessarily paths in the ZIP.
// Only match checked relative source locations, never a basename search.
fn payload(
    root: &Path,
    items: &mut Vec<install::Item>,
    index: &install::Item,
    parent: &str,
    notes: &mut Vec<String>,
) -> Result<()> {
    ensure!(
        fs::metadata(&index.from)?.len() <= 2 * 1024 * 1024,
        "Payload inventory too large"
    );
    let text = fs::read_to_string(&index.from)?;
    let mut files = Map::new();
    for item in items.iter() {
        let key = filekey(&item.rel);
        if let Some(name) = key.strip_prefix(parent).filter(|s| allowed_source(s)) {
            ensure!(
                files.insert(name.to_owned(), item).is_none(),
                "Repeated path {name}"
            );
        }
    }
    let mut selected = Vec::new();
    let mut seen = Set::new();
    let mut omitted = 0;
    for line in text
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
    {
        let (hash, name) = line
            .split_once(char::is_whitespace)
            .context("Invalid payload inventory")?;
        ensure!(
            hash.len() == 64 && hash.bytes().all(|c| c.is_ascii_hexdigit()),
            "Invalid payload checksum"
        );
        let target = install::safe_path(name.trim_start().trim_start_matches('*'))?;
        let key = filekey(&target);
        let file = install::file_part(&key);
        // An inventory can also reference docs not extracted from the ZIP.
        if install::is_document(file) || install::is_clutter(&key) {
            continue;
        }
        ensure!(seen.insert(key.clone()), "Repeated path {target}");
        if shared(file)
            || key.starts_with("profiles/")
            || install::has_extension(file, install::PROGRAMS)
        {
            omitted += 1;
            continue;
        }
        let mut candidates = vec![key.clone(), format!("runtime/{key}")];
        if private(&key).is_some() {
            let tail = key.split_once('/').unwrap().1;
            let source = format!("scripts/{tail}");
            if !tail.contains('/') {
                for base in ["", "native/"] {
                    ensure!(
                        !check(root, &format!("{base}{source}"))?.exists(),
                        "An older script already exists at {base}{source}. Kept the original."
                    );
                }
            }
            candidates.push(source);
        } else {
            ensure!(
                source_key(&key).is_some() && allowed_source(&key),
                "Unsupported payload destination {target}"
            );
        }
        let mut matches = candidates.iter().filter_map(|n| files.get(n));
        let item = matches
            .next()
            .with_context(|| format!("Missing payload file {target}"))?;
        ensure!(matches.next().is_none(), "Ambiguous source for {target}");
        ensure!(
            digest(&item.from)?.eq_ignore_ascii_case(hash),
            "Checksum mismatch for {target}"
        );
        selected.push(install::Item {
            from: item.from.clone(),
            rel: target,
        });
    }
    ensure!(
        selected.iter().any(|i| entrypoint(&filekey(&i.rel))),
        "No mod entry in payload inventory"
    );
    if omitted != 0 {
        notes.push(format!("Skipped {omitted} shared or executable payload files. Standalone recovery tools are not installed."));
    }
    *items = selected;
    Ok(())
}

pub(super) fn select(
    root: &Path,
    items: &mut Vec<install::Item>,
    notes: &mut Vec<String>,
) -> Result<bool> {
    let installed =
        root.join("vise_core.dll").is_file() || root.join("native/vise_core.dll").is_file();
    let mut runtime = Set::new();
    let mut mod_content = false;
    let mut has_ini = false;
    for item in items.iter() {
        let key = filekey(&item.rel);
        if !allowed_source(&key) {
            continue;
        }
        let file = install::file_part(&key);
        if file == "vise_core.dll"
            || key == "runtime/vise.ini"
            || key.ends_with("/runtime/vise.ini")
        {
            let prefix = &key[..key.len() - file.len()];
            let base = if prefix == "runtime/" {
                ""
            } else if prefix.ends_with("/runtime/") {
                &prefix[..prefix.len() - 8]
            } else {
                prefix
            };
            runtime.insert(base.to_owned());
        }
        has_ini |= file == "vise.ini";
        // The loader's own release has script libraries beside its files, and
        // nothing that starts a mod of its own. It installs as it is.
        let library = key.split('/').rev().skip(1).any(|dir| dir == "lib");
        mod_content |= !shared(file)
            && (install::has_extension(file, &["asi"])
                || !library && install::has_extension(file, &["luau", "lua"]));
    }
    if !mod_content {
        return Ok(false);
    }
    if runtime.is_empty() {
        if installed && has_ini {
            items.retain(|i| !shared(install::file_part(&filekey(&i.rel))));
            notes.push("Kept the installed VISE configuration.".into());
        }
        return Ok(false);
    }
    ensure!(
        runtime.len() == 1,
        "Multiple VISE runtimes. Choose one package."
    );
    ensure!(
        installed,
        "This mod bundles a runtime. Install VISE first, then drop the mod again."
    );
    let parent = runtime.into_iter().next().unwrap();
    let index = items
        .iter()
        .find(|i| filekey(&i.rel) == format!("{parent}payload.sha256"))
        .cloned();
    let mapped = index.is_some();
    if let Some(inventory) = index {
        payload(root, items, &inventory, &parent, notes)?;
    } else {
        // With no inventory, use mod files only. Do not copy launchers,
        // adapters, loader profiles, optional packages or installer metadata.
        items.retain_mut(|i| {
            let key = filekey(&i.rel);
            let Some(name) = key.strip_prefix(&parent) else {
                return false;
            };
            let file = install::file_part(name);
            if shared(file) || !allowed_source(name) || name.starts_with("profiles/") {
                return false;
            }
            let rest = name.strip_prefix("runtime/").unwrap_or(name);
            if name.starts_with("runtime/") && rest.starts_with("mods/") && file.ends_with(".dll") {
                return false;
            }
            if source_key(rest).is_none()
                && !install::has_extension(file, &["asi", "lua", "luau", "ini", "toml", "cfg"])
            {
                return false;
            }
            i.rel = i
                .rel
                .split('/')
                .skip(key.matches('/').count() - rest.matches('/').count())
                .collect::<Vec<_>>()
                .join("/");
            true
        });
    }
    notes.push("Selected the mod for your existing VISE installation. Kept loader files, profiles and settings.".into());
    Ok(mapped)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn put(root: &Path, file: &str, data: &[u8]) -> Result<()> {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, data)?;
        Ok(())
    }

    #[test]
    fn mixed_bundle_preserves_both_hosts_and_never_owns_shared_files() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let package = root.join("input");
        for name in [
            "runtime/vise.ini",
            "hook/VISE.ini",
            "runtime/vise_core.dll",
            "runtime/vicehook.dll",
            "runtime/plugins/vise-menu.asi",
            "runtime/plugins/vise-mnk.asi",
            "runtime/plugins/vise-mnk.ini",
            "runtime/profiles/abc.json",
            "hook/vise_kelvaroq_hook.dll",
            "runtime/mods/OtherAdapter.dll",
            "runtime/xinput1_4.dll",
            "runtime/vise-luau.asi",
            "runtime/plugins/vise-menu-settings.json",
        ] {
            put(&package, &format!("Wrapper/{name}"), b"must never deploy")?;
        }
        put(
            &package,
            "Wrapper/runtime/plugins/SampleKit.asi",
            &pe::sample::dll(&[]),
        )?;
        put(
            &package,
            "Wrapper/runtime/plugins/SampleKit.ini",
            b"defaults",
        )?;
        put(&package, "Wrapper/scripts/Kit/icon.png", b"icon")?;
        assert!(
            add(root, std::slice::from_ref(&package), false, None)
                .unwrap_err()
                .to_string()
                .contains("Install VISE")
        );
        for base in ["", "native/"] {
            put(root, &format!("{base}vise_core.dll"), b"installed")?;
            put(root, &format!("{base}vise.ini"), base.as_bytes())?;
        }
        let out = add(root, std::slice::from_ref(&package), false, None)?;
        assert_eq!(out.installed.len(), 1);
        let library = read(root)?;
        let p = &library.packages[&library.last];
        assert_eq!(p.files.len(), 6);
        for original in [
            "plugins/SampleKit.asi",
            "plugins/SampleKit.ini",
            "scripts/Kit/icon.png",
        ] {
            for prefix in ["", "native/"] {
                assert!(p.files.contains_key(&format!("{prefix}{original}")));
            }
        }
        put(root, "native/plugins/SampleKit.ini", b"custom")?;
        assert_eq!(
            add(root, std::slice::from_ref(&package), false, None)?
                .conflicts
                .len(),
            1
        );
        add(root, &[package], true, None)?;
        assert_eq!(
            fs::read(root.join("native/plugins/SampleKit.ini"))?,
            b"custom"
        );
        action(root, "toggle", &library.last, "")?;
        action(root, "remove", &library.last, "")?;
        action(root, "rollback", &library.last, "")?;
        for base in ["", "native/"] {
            assert_eq!(
                fs::read(root.join(format!("{base}vise_core.dll")))?,
                b"installed"
            );
            assert_eq!(
                fs::read(root.join(format!("{base}vise.ini")))?,
                base.as_bytes()
            );
        }
        Ok(())
    }

    #[test]
    fn private_payload_requires_verified_content_and_owner() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        put(root, "native/vise_core.dll", b"own")?;
        let source = root.join("drop");
        put(&source, "runtime/vise_core.dll", b"skip")?;
        put(&source, "runtime/plugins/Atlas.asi", &pe::sample::dll(&[]))?;
        put(&source, "scripts/atlas.luau", b"entry")?;
        put(&source, "scripts/lib/audio.wav", b"sample")?;
        let entry = digest(&source.join("runtime/plugins/Atlas.asi"))?;
        let script = digest(&source.join("scripts/atlas.luau"))?;
        let sound = digest(&source.join("scripts/lib/audio.wav"))?;
        let paths = format!(
            "{entry}  plugins\\Atlas.asi\n{script}  Atlas\\atlas.luau\n{sound}  Atlas\\lib\\audio.wav\n"
        );
        // Inventory-only README entries are metadata, even when repeated.
        let paths = format!("{paths}{entry}  README.md\n{entry}  readme.MD\n");
        let run = || add(root, std::slice::from_ref(&source), false, None);
        for bad in [
            paths.replace(&script, &"0".repeat(64)),
            paths.replace("Atlas\\atlas", "Other\\atlas"),
            paths.replace("Atlas\\atlas", "..\\atlas"),
            paths.replace("Atlas\\atlas", "data\\atlas"),
            format!("{paths}{entry}  PLUGINS/atlas.asi\n"),
        ] {
            put(&source, "payload.sha256", bad.as_bytes())?;
            assert!(run().is_err());
            assert!(!root.join(STATE).exists());
            assert!(!root.join("plugins/Atlas.asi").exists());
        }
        put(&source, "payload.sha256", paths.as_bytes())?;
        assert_eq!(run()?.installed.len(), 1);
        let id = read(root)?.last;
        // A private payload in the library must not block unrelated toggles.
        let other = root.join("other.luau");
        fs::write(&other, b"other")?;
        add(root, &[other], false, None)?;
        let other_id = read(root)?.last;
        action(root, "toggle", &other_id, "")?;
        assert!(!root.join("scripts/other.luau").exists());
        action(root, "toggle", &other_id, "")?;
        assert_eq!(fs::read(root.join("scripts/other.luau"))?, b"other");
        assert_eq!(fs::read(root.join("native/Atlas/atlas.luau"))?, b"entry");
        assert!(!root.join("scripts/atlas.luau").exists());
        action(root, "toggle", &id, "")?;
        assert!(!root.join("native/Atlas/atlas.luau").exists());
        action(root, "toggle", &id, "")?;
        action(root, "remove", &id, "")?;
        assert!(!root.join("native/Atlas/lib/audio.wav").exists());
        Ok(())
    }

    #[test]
    fn a_release_of_the_loader_dropped_by_hand_installs_whole() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let release = root.join("drop");
        for file in ["vise_core.dll", "plugins/vise-luau.asi"] {
            put(&release, file, &pe::sample::dll(&[]))?;
        }
        put(&release, "vise.ini", b"new")?;
        put(&release, "scripts/lib/ui_kit.luau", b"library")?;
        put(&release, "scripts/examples/freecam.luau", b"example")?;
        // Where there is none yet, and then over itself.
        for overwrite in [false, true] {
            add(root, std::slice::from_ref(&release), overwrite, None)?;
            for file in ["vise_core.dll", "plugins/vise-luau.asi", "vise.ini", "scripts/lib/ui_kit.luau"] {
                assert!(root.join(file).is_file(), "{file}");
            }
            assert_eq!(read(root)?.last, "vise");
        }
        Ok(())
    }

    #[test]
    fn real_mod_duplicates_are_still_rejected() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let package = root.join("drop");
        put(root, "vise_core.dll", b"existing")?;
        put(&package, "runtime/vise_core.dll", b"skip")?;
        for file in ["runtime/plugins/Same.asi", "plugins/same.asi"] {
            put(&package, file, &pe::sample::dll(&[]))?;
        }
        assert!(
            add(root, &[package], false, None)
                .unwrap_err()
                .to_string()
                .contains("Repeated path")
        );
        assert!(!root.join(STATE).exists());
        Ok(())
    }

    #[test]
    #[ignore = "Requires a local VISE bundle and a read-only source library for rehearsal"]
    fn rehearse_vise_bundle() -> Result<()> {
        let archive = PathBuf::from(std::env::var_os("TQ_ARCHIVE").context("archive")?);
        let template = PathBuf::from(std::env::var_os("TQ_HOST_COPY").context("template")?);
        let t = tempfile::tempdir()?;
        let root = t.path();
        for name in [
            STATE,
            "vise.ini",
            "native/vise.ini",
            "vise_core.dll",
            "native/vise_core.dll",
            "plugins/vise-luau.asi",
            "native/plugins/vise-luau.asi",
            "ViceHook.dll",
            "native/ViceHook.dll",
        ] {
            put(root, name, &fs::read(template.join(name))?)?;
        }
        let old = current(root)?;
        let out = add(root, std::slice::from_ref(&archive), false, None)?;
        assert_eq!(out.installed.len(), 1);
        assert!(out.conflicts.is_empty());
        let installed = read(root)?;
        let p = &installed.packages[&installed.last];
        assert_eq!(installed.packages.len(), old.packages.len() + 1);
        for (id, previous) in &old.packages {
            assert_eq!(previous, &installed.packages[id]);
        }
        for (rel, h) in &p.files {
            assert!(!shared(install::file_part(&filekey(rel))));
            assert_eq!(&digest(&root.join(rel))?, h);
        }
        println!(
            "{} placed {} files. {:?}",
            p.title,
            p.files.len(),
            out.notes
        );
        assert_eq!(add(root, &[archive], false, None)?.conflicts.len(), 1);
        action(root, "toggle", &p.id, "")?;
        action(root, "toggle", &p.id, "")?;
        action(root, "remove", &p.id, "")?;
        for rel in p.files.keys() {
            assert!(!root.join(rel).exists());
        }
        for name in [
            "vise.ini",
            "native/vise.ini",
            "vise_core.dll",
            "native/vise_core.dll",
            "plugins/vise-luau.asi",
            "native/plugins/vise-luau.asi",
            "ViceHook.dll",
            "native/ViceHook.dll",
        ] {
            assert_eq!(digest(&root.join(name))?, digest(&template.join(name))?);
        }
        Ok(())
    }
}
