//! Installed modules are not evidence of runtime success. Keep those signals separate.
use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};

#[derive(Debug, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub(super) struct Report {
    plugins: Vec<String>,
    scripts: Vec<String>,
    hosts: Vec<String>,
    catalog_size: usize,
    automatic: Vec<(String, String, String, bool, bool)>,
    profiles: Vec<(String, String, bool)>,
    pub(super) warnings: Vec<String>,
    runtime: Vec<String>,
    last_run: String,
    cache_count: usize,
    cache_bytes: u64,
}
fn list(folder: &Path, ext: &[&str]) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter(|e| {
            e.path()
                .extension()
                .is_some_and(|s| ext.iter().any(|x| s.eq_ignore_ascii_case(x)))
        })
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort_by_key(|s| s.to_lowercase());
    names
}
fn head(file: &Path) -> String {
    let mut bytes = Vec::new();
    if let Ok(f) = fs::File::open(file) {
        let _ = f.take(2 * 1024 * 1024).read_to_end(&mut bytes);
    }
    String::from_utf8_lossy(&bytes).into_owned()
}
fn logs(r: &mut Report, text: &str) {
    if let Some(first) = text.lines().next() {
        r.last_run = first
            .split_whitespace()
            .next()
            .unwrap_or("")
            .chars()
            .take(19)
            .collect::<String>()
            .replace('T', " ")
    }
    let mut views = BTreeSet::new();
    for line in text.lines() {
        if let Some((_, key)) = line.split_once("published desktop COPY texture SRV in slot ") {
            if let Ok(k) = key.trim().parse::<u32>() {
                views.insert(k);
            }
        }
        if line.contains("21/21 verified compute programs selected") {
            r.runtime
                .push("Enhanced Gore · 21/21 shaders selected".into())
        }
        if line.contains("completed 302 virtual COPY operations") {
            r.runtime.push("302 COPY operations completed".into())
        }
        if line.contains("invalid COPY upload") {
            r.warnings
                .push("The last session rejected a texture upload.".into())
        }
        if line.contains("Enhanced Gore: base pack selected:") {
            r.warnings.push(
                "Enhanced Gore overlay failed validation. Check native/EnhancedGore.pack.".into(),
            )
        }
        if line.contains("FasterMP V7: Tequila client adapter selected") {
            r.runtime.push("FasterMP · client adapter selected".into())
        }
        if line.contains("first world frame signalled to adapter") {
            r.runtime.push("FasterMP · world ready".into())
        }
        for prefix in [
            "Mod profile ",
            "Mod overlay ",
            "Mod runtime loaded: ",
            "Mod key conflict: ",
        ] {
            if let Some((_, msg)) = line.split_once(prefix) {
                let dst = if line.contains(" WARN ") {
                    &mut r.warnings
                } else {
                    &mut r.runtime
                };
                if dst.len() < 96 {
                    dst.push(format!(
                        "{prefix}{}",
                        msg.chars().take(200).collect::<String>()
                    ))
                }
            }
        }
    }
    if !views.is_empty() {
        r.runtime
            .push(format!("{} distinct texture views published", views.len()))
    }
}
pub(super) fn scan(dir: &Path) -> Report {
    let mut r = Report::default();
    let Some(root) = dir.parent() else { return r };
    let native = root.join("native");
    let mut seen = BTreeMap::<String, PathBuf>::new();
    let mut remember = |d: &Path, name: String| {
        let key = name.to_lowercase();
        let path = d.join(&name);
        if let Some(old) = seen.get(&key) {
            if old.metadata().ok().map(|m| m.len()) != path.metadata().ok().map(|m| m.len()) {
                r.warnings.push(format!(
                    "{name} has copies of different sizes. Check root and native folders."
                ))
            }
        } else {
            seen.insert(key, path);
        }
    };
    for base in [root, &native] {
        for host in ["ViceHook.dll", "vise_core.dll"] {
            if base.join(host).is_file() {
                remember(base, host.into());
            }
        }
        for name in list(&base.join("mods"), &["dll", "asi"]) {
            remember(&base.join("mods"), name)
        }
        for name in list(&base.join("plugins"), &["dll", "asi"]) {
            remember(&base.join("plugins"), name.clone());
            r.plugins.push(name)
        }
        r.scripts
            .extend(list(&base.join("scripts"), &["luau", "lua"]));
    }
    for items in [&mut r.plugins, &mut r.scripts] {
        items.sort_by_key(|s| s.to_lowercase());
        items.dedup_by(|a, b| a.eq_ignore_ascii_case(b))
    }
    let has = |s: &str| seen.contains_key(&s.to_ascii_lowercase());
    for name in [
        "ViceHook.dll",
        "vise_core.dll",
        "Kerosene.asi",
        "vise-luau.asi",
        "vise-vfs.asi",
        "Homestead.dll",
    ] {
        if has(name) {
            r.hosts.push(
                name.trim_end_matches(".dll")
                    .trim_end_matches(".asi")
                    .to_owned(),
            )
        }
    }
    if !r.scripts.is_empty() && !has("vise-luau.asi") {
        r.warnings
            .push("Scripts detected without vise-luau.asi. Check the script host.".into())
    }
    if has("EnhancedGore.asi") && !native.join("EnhancedGore.pack").is_file() {
        r.warnings.push(
            "Enhanced Gore needs native/EnhancedGore.pack for its 21 shader replacements.".into(),
        )
    }
    match (seen.get("sixm_host.dll"), seen.get("sixm.dll")) {
        (None, None) => {}
        (Some(a), Some(b))
            if a.parent() == b.parent() && a.parent().is_some_and(|d| d.ends_with("mods")) =>
        {
            r.hosts.push("FasterMP pair".into())
        }
        _ => r.warnings.push(
            "FasterMP needs sixm_host.dll and sixm.dll together in one active mods folder.".into(),
        ),
    }
    let (profiles, issues) = larp_modman::compat::profiles(dir);
    r.warnings.extend(issues);
    let auto = larp_modman::catalog::detect(dir, &profiles);
    r.catalog_size = larp_modman::catalog::rows(&larp_modman::catalog::rules(root)).count();
    let mut keys = BTreeMap::new();
    let mut shaders = BTreeMap::new();
    let mut files = larp_modman::mod_files(dir).unwrap_or_default();
    let mut ordered = profiles.clone();
    ordered.extend(
        auto.iter()
            .filter(|m| !m.off && !m.script && m.reason.is_none())
            .map(|m| m.profile.clone()),
    );
    if let Err(e) = larp_modman::compat::order(&mut files, &ordered) {
        r.warnings.push(e)
    }
    for p in &profiles {
        let mut caps = Vec::new();
        if let Some(why) = p.blocked(has) {
            r.warnings.push(format!("{} · {why}", p.id))
        }
        if p.mouse {
            caps.push("External input".into())
        }
        if p.copy {
            caps.push("Texture uploads".into())
        }
        if p.dir.join("files").is_dir() {
            caps.push("File overrides".into())
        }
        if p.pack().is_file() {
            caps.push("Shader overlay".into())
        }
        if !p.sources.is_empty() {
            caps.push(format!("{} shader sources", p.sources.len()))
        }
        for key in &p.keys {
            caps.push(format!("F{key}"));
            if let Some(old) = keys.insert(key, &p.id) {
                r.warnings
                    .push(format!("F{key} requested by {old} and {}", p.id))
            }
        }
        for (hash, _) in &p.sources {
            if let Some(old) = shaders.insert(hash, &p.id) {
                r.warnings
                    .push(format!("Shader {hash:016x} targeted by {old} and {}", p.id))
            }
        }
        if caps.is_empty() {
            caps.push("Module rules".into())
        }
        r.profiles.push((p.id.clone(), caps.join(" · "), true));
    }
    for m in &auto {
        let p = &m.profile;
        let ready = !m.off && m.reason.is_none();
        let mut caps = vec![m.file.to_string()];
        if m.off {
            caps.push("Profile off".into())
        } else if let Some(reason) = &m.reason {
            caps.push(reason.clone());
            if reason != "mods are off" {
                r.warnings.push(format!("{} · {reason}", m.name))
            }
        } else {
            if m.script {
                caps.push("Luau host".into())
            }
            if !p.requires.is_empty() {
                caps.push(format!("Requires {}", p.requires.join(", ")))
            }
            if p.mouse {
                caps.push("External input".into())
            }
            if p.copy {
                caps.push("Texture uploads".into())
            }
            for key in &p.keys {
                caps.push(format!("F{key}"));
                if let Some(old) = keys.insert(key, &p.id) {
                    r.warnings
                        .push(format!("F{key} requested by {old} and {}", p.id))
                }
            }
            if caps.len() == 1 {
                caps.push("Detection only".into())
            }
        }
        r.automatic.push((
            p.id.clone(),
            m.name.clone(),
            caps.join(" · "),
            !m.off,
            ready,
        ));
    }
    for item in fs::read_dir(dir.join("compat"))
        .into_iter()
        .flatten()
        .flatten()
    {
        if head(&item.path().join("disabled.txt")) == MARKER {
            r.profiles.push((
                item.file_name().to_string_lossy().into_owned(),
                "Disabled".into(),
                false,
            ))
        }
    }
    for item in fs::read_dir(native.join("mod-cache"))
        .into_iter()
        .flatten()
        .flatten()
    {
        for file in list(&item.path(), &["pack"]) {
            r.cache_count += 1;
            r.cache_bytes += item.path().join(file).metadata().map_or(0, |m| m.len())
        }
    }
    logs(&mut r, &head(&root.join("logs/tequila-native.log")));
    r.warnings.sort();
    r.warnings.dedup();
    r
}
const MARKER: &str = "Disabled by Tequila Native profiles\n";
pub(super) fn toggle(dir: &Path, id: &str, enabled: bool) -> Result<()> {
    if let Some(key) = id.strip_prefix("auto:") {
        ensure!(
            larp_modman::game_folder_of(dir).is_none()
                && larp_modman::catalog::rows(&larp_modman::catalog::rules(
                    dir.parent().context("missing root")?
                ))
                .any(|r| r[0] == key),
            "Unknown automatic profile"
        );
        let flag = larp_modman::catalog::marker(dir, key);
        let folder = flag.parent().unwrap();
        if !enabled {
            ensure!(
                larp_modman::catalog::detect(dir, &larp_modman::compat::profiles(dir).0)
                    .iter()
                    .any(|m| m.profile.id == key),
                "Mod no longer installed"
            );
            fs::create_dir_all(folder)?;
        }
        ensure!(
            folder.canonicalize()? == dir.canonicalize()?.join("compat-auto-off"),
            "Automatic profile outside mods folder"
        );
        if enabled {
            ensure!(
                fs::symlink_metadata(&flag)?.is_file() && fs::read(&flag)? == MARKER.as_bytes(),
                "Custom marker, edit it manually"
            );
            fs::remove_file(flag)?;
        } else {
            fs::File::create_new(flag)?.write_all(MARKER.as_bytes())?;
        }
        return Ok(());
    }
    ensure!(
        larp_modman::game_folder_of(dir).is_none() && larp_modman::compat::safe_name(id),
        "Invalid profile path"
    );
    let profiles = dir.join("compat");
    let p = profiles.join(id);
    ensure!(
        profiles.canonicalize()?.parent() == Some(dir.canonicalize()?.as_path())
            && p.canonicalize()?.parent() == Some(profiles.canonicalize()?.as_path()),
        "Profile is outside the mods folder"
    );
    let flag = p.join("disabled.txt");
    if enabled {
        ensure!(
            fs::symlink_metadata(&flag)?.is_file() && fs::read(&flag)? == MARKER.as_bytes(),
            "Custom marker, edit it manually"
        );
        fs::remove_file(flag)?;
    } else {
        ensure!(
            larp_modman::compat::profiles(dir)
                .0
                .iter()
                .any(|m| m.id.eq_ignore_ascii_case(id)),
            "Unknown profile"
        );
        fs::File::create_new(flag)?.write_all(MARKER.as_bytes())?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn automatic_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let m = d.path().join("mods");
        fs::create_dir_all(&m).unwrap();
        fs::write(m.join("worldsmith.dll"), "original").unwrap();
        fs::write(m.join("sixm_host.dll"), "").unwrap();
        fs::write(m.join("sixm.dll"), "").unwrap();
        let r = scan(&m);
        assert_eq!(r.automatic.len(), 2);
        assert!(r.warnings.iter().any(|w| w.contains("F8")));
        assert!(toggle(&m, "auto:../worldsmith", false).is_err());
        toggle(&m, "auto:worldsmith", false).unwrap();
        let s = scan(&m);
        assert!(!s.automatic[1].3 && !s.automatic[1].4);
        assert!(s.warnings.is_empty());
        toggle(&m, "auto:worldsmith", true).unwrap();
        assert!(scan(&m).automatic[1].4);
        assert_eq!(fs::read(m.join("worldsmith.dll")).unwrap(), b"original");
    }
    #[test]
    fn profile_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let m = d.path().join("mods");
        fs::create_dir_all(m.join("compat/demo.asi")).unwrap();
        fs::write(
            m.join("compat/demo.asi/profile.ini"),
            "keys=F5\nrequires=ViceHook.dll",
        )
        .unwrap();
        assert_eq!(scan(&m).warnings.len(), 1);
        assert!(toggle(&m, "../elsewhere", false).is_err());
        toggle(&m, "demo.asi", false).unwrap();
        assert!(!scan(&m).profiles[0].2);
        toggle(&m, "demo.asi", true).unwrap();
        assert!(scan(&m).profiles[0].2);
    }
    #[test]
    fn dedup() {
        let mut r = Report::default();
        logs(
            &mut r,
            "published desktop COPY texture SRV in slot 1\npublished desktop COPY texture SRV in slot 1",
        );
        assert_eq!(r.runtime, ["1 distinct texture views published"]);
    }
}
