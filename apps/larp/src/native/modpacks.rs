//! Build just the containers supplied by a package. Base game data is never rewritten here.
use anyhow::{Context, Result, ensure};
use larp_modman::compat::Profile;
use larp_pack::{Card, Made};
use std::{fs, path::Path, path::PathBuf};

fn serialize(mut parts: Vec<(u64, Made)>) -> Result<Vec<u8>> {
    parts.sort_by_key(|(key, m)| (*key, m.stage as u8));
    ensure!(
        !parts.is_empty() && parts.len() <= 512,
        "invalid program count"
    );
    ensure!(
        !parts
            .windows(2)
            .any(|p| p[0].0 == p[1].0 && p[0].1.stage as u8 == p[1].1.stage as u8),
        "duplicate key and stage"
    );
    let mut bytes = b"HUSTLER2".to_vec();
    bytes.extend((parts.len() as u64).to_le_bytes());
    let start = 16 + 56 * parts.len();
    let mut data = Vec::new();
    for (key, m) in parts {
        ensure!(
            m.code.len() >= 32 && m.code.starts_with(b"DXBC") && m.bindings.starts_with(b"VSH5"),
            "bad shader container"
        );
        let at = data.len();
        data.extend_from_slice(&m.bindings);
        data.extend_from_slice(&m.code);
        ensure!(start + data.len() <= 256 << 20, "overlay exceeds 256 MiB");
        bytes.extend(key.to_le_bytes());
        bytes.extend((m.stage as u32).to_le_bytes());
        bytes.extend((m.code.len() as u32).to_le_bytes());
        bytes.extend(((start + at) as u64).to_le_bytes());
        bytes.extend(&blake3::hash(&data[at..]).as_bytes()[..24]);
        bytes.extend((m.bindings.len() as u64).to_le_bytes());
    }
    bytes.extend(data);
    Ok(bytes)
}
fn compile(p: &Profile, folder: &Path, card: Card, recipe: &str) -> Result<String> {
    let mut sum = blake3::Hasher::new();
    sum.update(b"tequila-overlay-v1\0")
        .update(recipe.as_bytes())
        .update(&larp_pack::identity(card));
    let mut sources = Vec::new();
    let mut total = 0u64;
    for (target, path) in &p.sources {
        let size = path.metadata()?.len();
        total += size;
        ensure!(
            (32..=16 << 20).contains(&size) && total <= 128 << 20,
            "invalid input size"
        );
        let bytes = fs::read(path)?;
        ensure!(
            bytes.len() as u64 == size
                && bytes.starts_with(b"DXBC")
                && bytes[24..28] == (size as u32).to_le_bytes(),
            "expected a native shader container for {target:016x}"
        );
        sum.update(&target.to_le_bytes())
            .update(&size.to_le_bytes())
            .update(&bytes);
        sources.push((*target, bytes));
    }
    let key = sum.finalize().to_hex().to_string();
    let cache = folder.join("mod-cache").join(&p.id);
    let pack = cache.join(format!("{key}.pack"));
    let mark = pack.with_extension("sum");
    if let Ok(hash) = fs::read_to_string(&mark)
        && hash.len() == 64
        && pack.metadata().is_ok_and(|m| m.len() <= 256 << 20)
        && let Ok(data) = fs::read(&pack)
        && blake3::hash(&data).to_hex().as_str() == hash
    {
        println!(
            "native         Mod cache hit: {} ({} sources)",
            p.id,
            sources.len()
        );
        return Ok(key);
    }
    larp_pack::set_card(card);
    let tight = larp_pack::Tight::of(sources.iter().map(|(_, b)| b.as_slice()), card);
    let mut made = Vec::new();
    for (target, dxbc) in sources {
        let before = made.len();
        for result in larp_pack::program(larp_pack::hash(&dxbc), &dxbc, &tight) {
            let item = result.map_err(|e| anyhow::anyhow!("{target:016x}: {}", e.why))?;
            if item.form == larp_pack::USUAL {
                made.push((target, item))
            }
        }
        ensure!(made.len() > before, "no standard program for {target:016x}");
    }
    let data = serialize(made)?;
    fs::create_dir_all(&cache)?;
    super::put(&pack, &data).context("writing overlay")?;
    super::put(&mark, blake3::hash(&data).to_hex().as_bytes())?;
    println!(
        "native         Converted {} shader sources for {}",
        p.sources.len(),
        p.id
    );
    Ok(key)
}

/// Why Native would leave the profile out, judged by the files on disk. Native checks the loaded modules again, so a
/// requirement is looked for wherever it may load from, and a conflict only in the mods folders, which it always loads.
fn blocked(p: &Profile, mods: &[PathBuf], hosts: &[PathBuf]) -> Option<String> {
    let has = |dirs: &[PathBuf], name: &str| dirs.iter().any(|dir| dir.join(name).is_file());
    p.blocked(|name| {
        has(mods, name) || (!p.conflicts.iter().any(|c| c == name) && has(hosts, name))
    })
}

pub(super) fn prepare(root: &Path, folder: &Path, kind: &str) -> String {
    let mods = root.join("mods");
    let named = std::env::var_os("LARP_MODS_DIR").map(PathBuf::from);
    if super::mods_off(root, folder, named.as_deref()) {
        return String::new();
    }
    let (profiles, issues) = larp_modman::compat::profiles(&mods);
    for issue in issues {
        println!("native         Mod profile: {issue}")
    }
    let Ok(card) = kind.parse::<Card>() else {
        return String::new();
    };
    let recipe = fs::read_to_string(folder.join("render.pack.from")).unwrap_or_default();
    let mut loaded = vec![mods, folder.join("mods")];
    loaded.extend(
        named
            .filter(|v| !v.as_os_str().is_empty())
            .map(|s| folder.join(s)),
    );
    let hosts = [
        root.to_owned(),
        folder.to_owned(),
        root.join("plugins"),
        folder.join("plugins"),
    ];
    let mut result = Vec::new();
    for p in profiles.iter().filter(|p| !p.sources.is_empty()) {
        if let Some(why) = blocked(p, &loaded, &hosts) {
            println!("native         Mod overlay {} skipped: {why}", p.id);
            continue;
        }
        match compile(p, folder, card, &recipe) {
            Ok(key) => result.push(format!("{}={key}", p.id)),
            Err(e) => println!("native         Mod conversion failed for {}: {e:#}", p.id),
        }
    }
    result.join(";")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_and_conflicting_modules_block_an_overlay() {
        let root = std::env::temp_dir().join(format!("tq-modpacks-{}", std::process::id()));
        let (mods, host) = (root.join("mods"), root.join("plugins"));
        fs::create_dir_all(&mods).unwrap();
        fs::create_dir_all(&host).unwrap();
        let p = Profile {
            requires: vec!["need.asi".into()],
            conflicts: vec!["old.asi".into()],
            ..Profile::default()
        };
        let check = || blocked(&p, std::slice::from_ref(&mods), std::slice::from_ref(&host));
        assert_eq!(check().as_deref(), Some("needs need.asi"));
        fs::write(host.join("need.asi"), b"").unwrap();
        fs::write(host.join("old.asi"), b"").unwrap();
        assert_eq!(check(), None);
        fs::write(mods.join("old.asi"), b"").unwrap();
        assert_eq!(check().as_deref(), Some("conflict with old.asi"));
        fs::remove_dir_all(&root).unwrap();
    }
}
