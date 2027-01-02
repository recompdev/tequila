//! Native profiles are optional metadata beside the user's mods. No code is loaded by a scan.
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default)]
pub struct Profile {
    pub id: String,
    pub dir: PathBuf,
    pub module: String,
    pub requires: Vec<String>,
    pub conflicts: Vec<String>,
    pub keys: Vec<u8>,
    pub mouse: bool,
    pub copy: bool,
    pub sources: Vec<(u64, PathBuf)>,
    pub priority: i16,
}
pub fn safe_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 96
        && !s.starts_with('.')
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_.- ".contains(&c))
        && !crate::windows_reserved(s)
}
fn module(s: &str) -> Result<String, String> {
    let s = s.trim().to_ascii_lowercase();
    if !safe_name(&s) || !(s.ends_with(".asi") || s.ends_with(".dll")) {
        return Err(format!("invalid module {s}"));
    }
    Ok(s)
}
fn flag(s: &str) -> Result<bool, String> {
    match s {
        "true" | "1" => Ok(true),
        "false" | "0" => Ok(false),
        _ => Err(format!("invalid flag {s}")),
    }
}
impl Profile {
    fn parse(dir: PathBuf, id: String, ini: &str) -> Result<Self, String> {
        let mut p = Profile {
            module: module(&id).unwrap_or_default(),
            dir,
            id,
            ..Default::default()
        };
        let mut seen = BTreeSet::new();
        for line in ini
            .trim_start_matches('\u{feff}')
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.starts_with(['#', ';']))
        {
            let (k, v) = line.split_once('=').ok_or("expected key=value")?;
            let k = k.trim().to_ascii_lowercase();
            let v = v.trim();
            if !seen.insert(k.clone()) {
                return Err(format!("duplicate field {k}"));
            }
            let list = || v.split(',').map(module).collect::<Result<Vec<_>, _>>();
            match k.as_str() {
                "module" => p.module = module(v)?,
                "requires" => p.requires = list()?,
                "conflicts" => p.conflicts = list()?,
                "priority" => p.priority = v.parse().map_err(|_| "invalid priority")?,
                "desktop_copy" => p.copy = flag(v)?,
                "external_input" => p.mouse = flag(v)?,
                "keys" => {
                    for f in v.split(',').map(str::trim) {
                        let n = f
                            .to_ascii_uppercase()
                            .strip_prefix('F')
                            .and_then(|v| v.parse::<u8>().ok())
                            .filter(|n| (2..=12).contains(n))
                            .ok_or("use F2 to F12")?;
                        if !p.keys.contains(&n) {
                            p.keys.push(n)
                        }
                    }
                }
                _ => return Err(format!("unknown option {k}")),
            }
        }
        if p.module.is_empty() && (p.copy || p.mouse || !p.keys.is_empty()) {
            return Err("input and COPY need module=".into());
        }
        Ok(p)
    }
    pub(crate) fn read(dir: PathBuf, id: String) -> Result<Self, String> {
        let ini = dir.join("profile.ini");
        if !safe_name(&id) {
            return Err("invalid package name".into());
        }
        let mut p = Self::parse(
            dir,
            id,
            &if ini.is_file() {
                if ini.metadata().map_err(|e| e.to_string())?.len() > 16384 {
                    return Err("profile too large".into());
                }
                std::fs::read_to_string(ini).map_err(|e| e.to_string())?
            } else {
                String::new()
            },
        )?;
        let source = p.dir.join("shaders");
        if source.is_dir() {
            for e in std::fs::read_dir(source).map_err(|e| e.to_string())? {
                let path = e.map_err(|e| e.to_string())?.path();
                if !path
                    .extension()
                    .is_some_and(|s| s.eq_ignore_ascii_case("dxbc"))
                {
                    continue;
                }
                let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                if name.len() != 16
                    || !name.bytes().all(|c| c.is_ascii_hexdigit())
                    || p.sources.len() >= 256
                {
                    return Err("use up to 256 <16 hex digits>.dxbc shaders".into());
                }
                p.sources.push((
                    u64::from_str_radix(name, 16).map_err(|e| e.to_string())?,
                    path,
                ));
            }
            p.sources.sort();
            if p.sources.windows(2).any(|w| w[0].0 == w[1].0) {
                return Err("duplicate shader target".into());
            }
        }
        if !p.sources.is_empty() && p.pack().exists() {
            return Err("choose shaders or overlay.pack".into());
        }
        Ok(p)
    }
    pub fn pack(&self) -> PathBuf {
        self.dir.join("overlay.pack")
    }
    pub fn blocked(&self, present: impl Fn(&str) -> bool) -> Option<String> {
        for name in std::iter::once(&self.module).chain(&self.requires) {
            if !name.is_empty() && !present(name) {
                return Some(format!("needs {name}"));
            }
        }
        self.conflicts
            .iter()
            .find(|n| present(n))
            .map(|n| format!("conflict with {n}"))
    }
}
pub fn profiles(mods: &Path) -> (Vec<Profile>, Vec<String>) {
    let (mut profiles, mut issues) = (Vec::new(), Vec::new());
    let dir = mods.join("compat");
    if !dir.is_dir() {
        return (profiles, issues);
    }
    let Ok(items) = std::fs::read_dir(&dir) else {
        return (profiles, vec!["Cannot read mods/compat".into()]);
    };
    for item in items.flatten() {
        let dir = item.path();
        if !item.file_type().is_ok_and(|t| t.is_dir())
            || dir.join("disabled.txt").exists()
            || !holds_profile(&dir)
        {
            continue;
        }
        let id = item.file_name().to_string_lossy().to_ascii_lowercase();
        match Profile::read(dir, id.clone()) {
            Ok(p) => profiles.push(p),
            Err(e) => issues.push(format!("{id}: {e}")),
        }
    }
    profiles.sort_by_key(|p| (std::cmp::Reverse(p.priority), p.id.clone()));
    (profiles, issues)
}

/// Whether a folder under `compat` has anything of a profile. Turning a package off leaves its folders behind, empty, and `patches` is read on its own.
fn holds_profile(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| match entry.file_type() {
            Ok(t) if t.is_dir() => {
                !entry.file_name().eq_ignore_ascii_case("patches") && holds_profile(&entry.path())
            }
            _ => true,
        })
}

/// Keep the user's order for unrelated modules. Only explicit same-folder prerequisites move.
pub fn order(files: &mut Vec<PathBuf>, profiles: &[Profile]) -> Result<(), String> {
    let names: Vec<_> = files
        .iter()
        .map(|p| {
            p.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_ascii_lowercase()
        })
        .collect();
    let mut before: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for p in profiles {
        if p.module == "homestead.dll" || !names.contains(&p.module) {
            continue;
        }
        for dep in &p.requires {
            if names.contains(dep) {
                before.entry(&p.module).or_default().insert(dep);
            }
        }
    }
    if before.is_empty() {
        return Ok(());
    }
    let mut sorted = Vec::new();
    let mut done = BTreeSet::new();
    while sorted.len() < files.len() {
        let Some(i) = names.iter().position(|n| {
            !done.contains(n.as_str()) && before.get(n.as_str()).is_none_or(|b| b.is_subset(&done))
        }) else {
            return Err("cyclic dependencies, retaining load-order.txt".into());
        };
        sorted.push(files[i].clone());
        done.insert(names[i].as_str());
    }
    *files = sorted;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn profile(s: &str) -> Profile {
        Profile::parse(".".into(), "demo.asi".into(), s).unwrap()
    }
    #[test]
    fn a_folder_left_empty_is_no_profile() {
        let dir = std::env::temp_dir().join(format!("tq-profiles-{}", std::process::id()));
        for empty in ["compat/gone/shaders", "compat/patched/patches"] {
            std::fs::create_dir_all(dir.join(empty)).unwrap();
        }
        std::fs::write(dir.join("compat/patched/patches/a.patch"), b"x").unwrap();
        std::fs::create_dir_all(dir.join("compat/real")).unwrap();
        std::fs::write(dir.join("compat/real/profile.ini"), b"priority=1").unwrap();
        let ids: Vec<_> = profiles(&dir).0.into_iter().map(|p| p.id).collect();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(ids, ["real"]);
    }

    #[test]
    fn device_names_are_unsafe() {
        for name in [
            "CON", "prn.asi", "Aux.dll", "nul", "com1", "COM9.asi", "lpt1.dll", "LPT9",
        ] {
            assert!(!safe_name(name), "{name}");
        }
        for name in ["console.asi", "com10.dll", "lpt.asi", "nullable"] {
            assert!(safe_name(name), "{name}");
        }
    }
    #[test]
    fn guards() {
        let p = profile("requires=vicehook.dll\nconflicts=old.asi\nkeys=F4,f8\nexternal_input=1");
        assert_eq!(p.keys, [4, 8]);
        assert!(p.blocked(|_| false).is_some());
        assert!(p.blocked(|_| true).is_some());
        assert!(p.blocked(|n| n != "old.asi").is_none());
        for s in [
            "module=../bad.asi",
            "keys=F1",
            "desktop_copy=maybe",
            "keys=F2\nkeys=F2",
            "unknown=123",
        ] {
            assert!(Profile::parse(".".into(), "demo.asi".into(), s).is_err())
        }
    }
    #[test]
    fn precedence() {
        let mut names = vec!["demo.asi".into(), "other.dll".into(), "a.dll".into()];
        let p = profile("requires=a.dll");
        order(&mut names, std::slice::from_ref(&p)).unwrap();
        assert_eq!(names[2], Path::new("demo.asi"));
        let old = names.clone();
        assert!(order(&mut names, &[p, profile("module=a.dll\nrequires=demo.asi")]).is_err());
        assert_eq!(old, names)
    }
}
