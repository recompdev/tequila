//! Opt-in per-module capabilities. Resolution happens after bootstrapping the hosts.
use super::module_loaded;
use larp_modman::compat::Profile;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static KEROSENE_KEYS: OnceLock<()> = OnceLock::new();
pub(crate) fn default_kerosene_key() -> bool {
    KEROSENE_KEYS.get().is_none()
}
static AUTO_COPY: OnceLock<()> = OnceLock::new();
static ACTIVE: OnceLock<Vec<Profile>> = OnceLock::new();
pub(crate) fn active() -> &'static [Profile] {
    ACTIVE.get().map_or(&[], Vec::as_slice)
}

pub(crate) fn start() {
    if super::LOADED.get().is_none() || larp_modman::env_off() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let Some(program) = exe.parent() else {
        return;
    };
    let Some(root) = super::tequilas(program) else {
        return;
    };
    let named = std::env::var_os("LARP_MODS_DIR")
        .filter(|dir| !dir.is_empty())
        .map(|dir| super::absolute_dir(dir.into()));
    let dirs = super::dirs_of(named, Some(program));
    let mods = root.join("mods");
    if dirs.iter().chain([&root.join("native/mods")]).any(|dir| larp_modman::is_all_off(dir)) {
        return;
    }
    if let Some(why) = larp_modman::catalog::load_rules(&root).1 {
        tracing::warn!("Mod rules: {why}")
    }
    let (all, issues) = manual_profiles(&dirs);
    let automatic = larp_modman::catalog::detect(&mods, &all);
    for issue in issues {
        tracing::warn!("Mod profile: {issue}")
    }
    let mut list = Vec::new();
    let mut reserved = std::collections::BTreeMap::new();
    let auto = automatic.into_iter().filter_map(|m| {
        if m.off || (m.profile.id == "truekeys" && super::truekeys_mod::pending()) {
            return None;
        }
        let mut p = m.profile;
        let replaced = substitute_hook(&p.id, &mut p.requires, module_loaded);
        // (The scan looks at files only, so it says this also where the other hook stands in.)
        if let Some(reason) = m.reason
            && !excused(&reason, replaced)
        {
            tracing::warn!("Mod profile {} inactive: {reason}", p.id);
            return None;
        }
        Some((
            p,
            if m.script {
                "auto, script host only"
            } else {
                "auto"
            },
        ))
    });
    for (p, origin) in all.into_iter().map(|p| (p, "manual")).chain(auto) {
        if let Some(reason) = p.blocked(module_loaded) {
            tracing::warn!("Mod profile {} inactive: {reason}", p.id);
            continue;
        }
        if p.module == "kerosene.asi" {
            let _ = KEROSENE_KEYS.set(());
        }
        if p.mouse && !super::truekeys_mod::waiting(&p.module) {
            tequila_input::note_external_input_mod(&p.module)
        }
        for &key in &p.keys {
            if let Some(other) = reserved.insert(key, p.id.clone()) {
                tracing::warn!("Mod key conflict: F{key} requested by {other} and {}", p.id)
            }
            tequila_input::reserve_mod_key(key);
        }
        tracing::info!(
            "Mod profile {} active ({origin}), COPY={}, input={}, keys={:?}",
            p.id,
            p.copy,
            p.mouse,
            p.keys
        );
        // Built-ins never participate in path lookup or accept loose overlay packs.
        if origin == "manual" {
            list.push(p);
        } else if p.copy {
            let _ = AUTO_COPY.set(());
        }
    }
    for name in tequila_input::EXTERNAL_INPUT_MODS {
        if !super::truekeys_mod::waiting(name) && module_loaded(name) {
            tequila_input::note_external_input_mod(name)
        }
    }
    for name in [
        "ViceHook.dll",
        "vise_core.dll",
        "Kerosene.asi",
        "vise-luau.asi",
        "vise-vfs.asi",
        "sixm_host.dll",
        "sixm.dll",
    ] {
        if module_loaded(name) {
            tracing::info!("Mod runtime loaded: {name}");
        }
    }
    if vodka_players_idle(module_loaded, std::env::var_os(VODKA_PLAYERS_SESSION).is_some()) {
        tracing::warn!("{VODKA_PLAYERS} does nothing here: it is the pause menu's half of VodkaPlayers.exe, which starts VODKA with other saves. Tequila has player profiles with their own saves: F1, Profile");
    }
    let _ = ACTIVE.set(list);
}

/// The profiles of all mods folders, highest priority first. Of one id, the earlier folder's counts.
fn manual_profiles(dirs: &[PathBuf]) -> (Vec<Profile>, Vec<String>) {
    let (mut all, mut issues) = (Vec::<Profile>::new(), Vec::new());
    for dir in dirs {
        let (found, said) = larp_modman::compat::profiles(dir);
        for profile in found {
            if !all.iter().any(|p| p.id == profile.id) {
                all.push(profile);
            }
        }
        issues.extend(said);
    }
    all.sort_by_key(|p| (std::cmp::Reverse(p.priority), p.id.clone()));
    (all, issues)
}

/// Profiles that need VISE but can do with ViceHook.
const VICEHOOK_SERVES: &[&str] = &["extended-shops", "vi-radio"];

/// Whether the scan's `reason` is only that the hook which was `replaced` is not there.
fn excused(reason: &str, replaced: Option<&str>) -> bool {
    replaced.is_some_and(|hook| reason.strip_prefix("needs ") == Some(hook))
}

/// Puts the hook that is loaded in place of a required one that is not, where the profile can do with either. The name it replaced, if it did.
fn substitute_hook(id: &str, requires: &mut [String], loaded: impl Fn(&str) -> bool) -> Option<&'static str> {
    let serves = [
        ("vicehook.dll", "vise_core.dll", larp_modman::catalog::alternative_hook(id)),
        ("vise_core.dll", "vicehook.dll", VICEHOOK_SERVES.contains(&id)),
    ];
    for (wanted, other, allowed) in serves {
        if !allowed || loaded(wanted) || !loaded(other) {
            continue;
        }
        let mut done = false;
        for dep in requires.iter_mut().filter(|dep| dep.as_str() == wanted) {
            *dep = other.into();
            done = true;
        }
        if done {
            return Some(wanted);
        }
    }
    None
}

const VODKA_PLAYERS: &str = "VodkaPlayers.asi";
/// The memory its program shares with it. Without it the plugin says it is fine and registers nothing.
const VODKA_PLAYERS_SESSION: &str = "VODKAPLAYERS_SESSION_1_0";

fn vodka_players_idle(loaded: impl Fn(&str) -> bool, session: bool) -> bool {
    !session && loaded(VODKA_PLAYERS)
}

pub(crate) fn desktop_copy() -> bool {
    AUTO_COPY.get().is_some()
        || active().iter().any(|p| p.copy)
        || module_loaded("EnhancedGore.asi")
}

// Only ordinary game-content reads. Save data, binaries and archive internals never pass through here.
fn relative(name: &str) -> Option<PathBuf> {
    let s = name.replace('/', "\\").to_ascii_lowercase();
    let rest = s.strip_prefix("g:\\").or_else(|| s.strip_prefix("xg:\\"))?;
    if rest.split('\\').any(|p| !larp_modman::compat::safe_name(p)) {
        return None;
    }
    let path = Path::new(rest);
    match path.extension()?.to_str()? {
        "rpf" | "xml" | "meta" | "ymt" | "ytd" | "ydr" | "ydd" | "yft" | "ybn" | "ycd" | "ymap"
        | "ytyp" | "awc" | "dat" | "dds" | "gfx" | "png" | "json" => Some(path.to_owned()),
        _ => None,
    }
}
pub(crate) fn replacement(name: &str) -> Option<PathBuf> {
    if active().is_empty() {
        return None;
    }
    let rel = relative(name)?;
    for p in active() {
        let base = p.dir.join("files");
        let target = base.join(&rel);
        if !target.is_file() {
            continue;
        }
        let (Ok(parent), Ok(file)) = (base.canonicalize(), target.canonicalize()) else {
            continue;
        };
        if file.starts_with(&parent) {
            tracing::debug!("Mod profile {} supplies {name}", p.id);
            return Some(file);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vodka_players_without_its_program_is_told_of() {
        let there = |name: &str| name.eq_ignore_ascii_case("vodkaplayers.asi");
        assert!(vodka_players_idle(there, false));
        assert!(!vodka_players_idle(there, true));
        assert!(!vodka_players_idle(|_| false, false));
    }
    #[test]
    fn profiles_of_every_mods_folder() {
        let root = std::env::temp_dir().join(format!("tequila-profile-dirs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (rel, ini) in [
            ("mods/compat/one", "priority=1"),
            ("native/mods/compat/one", "priority=9"),
            ("native/mods/compat/two", "priority=5"),
        ] {
            std::fs::create_dir_all(root.join(rel)).unwrap();
            std::fs::write(root.join(rel).join("profile.ini"), ini).unwrap();
        }
        let (all, issues) = manual_profiles(&[root.join("mods"), root.join("native/mods")]);
        let seen: Vec<_> = all.iter().map(|p| (p.id.as_str(), p.priority)).collect();
        std::fs::remove_dir_all(&root).unwrap();
        assert!(issues.is_empty(), "{issues:?}");
        assert_eq!(seen, [("two", 5), ("one", 1)]);
    }
    #[test]
    fn either_hook_serves_where_it_can() {
        let run = |id: &str, needs: &str, there: &[&str]| {
            let mut requires = vec![needs.to_owned()];
            let done = substitute_hook(id, &mut requires, |name| there.contains(&name)).is_some();
            (done, requires.remove(0))
        };
        let (hook, core) = ("vicehook.dll", "vise_core.dll");
        for id in ["extended-shops", "vi-radio"] {
            assert_eq!(run(id, core, &[hook]), (true, hook.to_owned()));
            assert_eq!(run(id, core, &[hook, core]), (false, core.to_owned()));
            assert_eq!(run(id, core, &[]), (false, core.to_owned()));
        }
        assert_eq!(run("vicenet", core, &[hook]), (false, core.to_owned()));
        assert_eq!(run("kerosene", hook, &[core]), (true, core.to_owned()));
        assert_eq!(run("kerosene", hook, &[hook, core]), (false, hook.to_owned()));
    }
    #[test]
    fn a_profile_stays_active_when_the_other_hook_is_substituted() {
        for id in ["vi-radio", "extended-shops", "kerosene"] {
            let mut requires = vec!["vicehook.dll".to_owned()];
            let replaced = substitute_hook(id, &mut requires, |name| name == "vise_core.dll");
            assert_eq!(requires, ["vise_core.dll"], "{id}");
            assert_eq!(replaced, Some("vicehook.dll"), "{id}");
            assert!(excused("needs vicehook.dll", replaced), "{id}");
            assert!(!excused("needs vise_core.dll", replaced), "{id}");
            assert!(!excused("mods are off", replaced), "{id}");
        }
        for id in ["vi-radio", "extended-shops"] {
            let mut requires = vec!["vise_core.dll".to_owned()];
            let replaced = substitute_hook(id, &mut requires, |name| name == "vicehook.dll");
            assert!(excused("needs vise_core.dll", replaced), "{id}");
        }
        assert!(!excused("needs vicehook.dll", None));
    }
    #[test]
    fn mod_content_only() {
        for n in ["g:/assets/car.ytd", "XG:\\data\\foo.meta"] {
            assert!(relative(n).is_some())
        }
        for n in [
            "d:/save.dat",
            "g:/../a.dat",
            "g:/test.dll",
            "g:/game.exe",
            "g:/x:y.dat",
            "xg:/b/../../c.rpf",
        ] {
            assert!(relative(n).is_none())
        }
    }
}
