//! What a package brings beside its mod files: `LCP1` patches and raw archive members, which become a virtual overlay Native lays over the game files
//! it reads, and the folders of sounds its scripts play from. Tequila runs no installer of a package, and changes no game file.
use super::*;
use larp_modman::lcp1;

/// A script is not read beyond this.
const SCRIPT: u64 = 4 << 20;

fn script(file: &str) -> bool {
    install::has_extension(file, &["lua", "luau"])
}

/// Folders of sounds beside a script which names them. The script goes to `scripts/` and takes them along, for it names them from there.
#[derive(Default)]
pub(super) struct Companions {
    /// The scripts that have one.
    scripts: Set<String>,
    /// Where each lies in the package, with `/` at its end, and its name.
    folders: Map<String, String>,
}

impl Companions {
    /// `extras`: the release has only optional parts, which are installed then.
    pub(super) fn find(items: &[install::Item], kind: &str, extras: bool) -> Result<Companions> {
        // (Under a folder the game knows, everything keeps its place anyway.)
        let loose = |rel: &str| {
            !rel.split('/').any(|dir| {
                (left_out(dir, kind) && !(extras && extra(dir)))
                    || ["mods", "plugins", "scripts", "profiles"]
                        .iter()
                        .any(|known| install::same(dir, known))
            })
        };
        let sounds: Vec<_> = items
            .iter()
            .filter(|i| install::has_extension(&i.rel, &["wav", "ogg"]) && loose(&i.rel))
            .collect();
        let mut found = Companions::default();
        if sounds.is_empty() {
            return Ok(found);
        }
        for item in items.iter().filter(|i| script(&i.rel) && loose(&i.rel)) {
            let at = &item.rel[..item.rel.len() - install::file_part(&item.rel).len()];
            let mut text = Vec::new();
            fs::File::open(&item.from)?
                .take(SCRIPT)
                .read_to_end(&mut text)?;
            let text = String::from_utf8_lossy(&text);
            for sound in &sounds {
                let Some((folder, _)) = sound
                    .rel
                    .strip_prefix(at)
                    .and_then(|below| below.split_once('/'))
                else {
                    continue;
                };
                if text.contains(&format!("\"{folder}/")) || text.contains(&format!("'{folder}/")) {
                    found
                        .folders
                        .insert(format!("{at}{folder}/"), folder.to_owned());
                    found.scripts.insert(item.rel.clone());
                }
            }
        }
        Ok(found)
    }

    /// Where a script with sounds goes, or a file of their folder. Scripts in such a folder are routed like any other.
    pub(super) fn destination(&self, rel: &str) -> Option<String> {
        if self.scripts.contains(rel) {
            return Some(format!("scripts/{}", install::file_part(rel)));
        }
        if script(rel) {
            return None;
        }
        self.folders
            .iter()
            .find_map(|(at, folder)| Some(format!("scripts/{folder}/{}", rel.strip_prefix(at)?)))
    }
}

#[derive(Default)]
pub(super) struct Patches {
    /// Each patch's path in the package, and the file.
    pub(super) staged: Vec<(String, PathBuf)>,
    /// Raw archive members, converted once all files are seen.
    members: Vec<(String, PathBuf)>,
    /// Patches and members that are not applied, with the reason.
    refused: Vec<String>,
    /// The patches taken as they are.
    handed: usize,
    /// What became of the raw members.
    converted: Vec<String>,
}

impl Patches {
    /// Whether this is an `LCP1` patch or a raw archive member, which is then staged or refused. Any other file is routed as usual.
    pub(super) fn take(&mut self, item: &install::Item) -> Result<bool> {
        if rpf9::is_member(&item.rel) {
            self.members.push((item.rel.clone(), item.from.clone()));
            return Ok(true);
        }
        if !install::has_extension(&item.rel, &["patch"]) {
            return Ok(false);
        }
        let mut data = Vec::new();
        fs::File::open(&item.from)?
            .take(lcp1::MAX_FILE + 1)
            .read_to_end(&mut data)?;
        let file = install::file_part(&item.rel);
        if !data.starts_with(lcp1::MAGIC) {
            self.refused.push(format!("{file} (not an LCP1 patch)"));
            return Ok(false);
        }
        match lcp1::parse(&data, |bytes| Sha256::digest(bytes).into()) {
            Ok(_) => {
                self.staged.push((item.rel.clone(), item.from.clone()));
                self.handed += 1;
            }
            Err(why) => self.refused.push(format!("{file} ({why})")),
        }
        Ok(true)
    }

    /// The raw members as `LCP1` patches of the game's archives, written under a folder that is added to `temps`.
    pub(super) fn convert(
        &mut self,
        game: Option<&Path>,
        temps: &mut Vec<tempfile::TempDir>,
    ) -> Result<()> {
        if self.members.is_empty() {
            return Ok(());
        }
        let Some(game) = game.filter(|g| g.is_dir()) else {
            self.refused.push(format!(
                "{} raw archive entries (set the game folder in Settings, then import this package again)",
                self.members.len()
            ));
            return Ok(());
        };
        let (done, refused) = rpf9::convert(game, &self.members);
        self.refused.extend(refused);
        let dir = tempfile::tempdir()?;
        for one in done {
            if one.ranges == 0 {
                self.converted.push(format!(
                    "{} already holds the {} raw entries of this package.",
                    one.archive, one.members
                ));
                continue;
            }
            let name = format!("{}.entries.patch", one.archive.trim_end_matches(".rpf"));
            let path = dir.path().join(&name);
            fs::write(&path, &one.patch)?;
            self.converted.push(format!(
                "Converted {} raw entries of {} into a Native virtual overlay of {} chunk(s). The game file is not changed.",
                one.members, one.archive, one.ranges
            ));
            self.staged.push((name, path));
        }
        temps.push(dir);
        Ok(())
    }

    /// The reasons, for the refusal of a package that has nothing else.
    pub(super) fn why_not(&self) -> String {
        if self.refused.is_empty() {
            String::new()
        } else {
            format!(". Not applied: {}", self.refused.join(", "))
        }
    }

    /// `mods/compat/<id>/patches/`, from where they go when the package is off. The folder's name must not be one that means something there.
    pub(super) fn destinations(&self, root: &Path, id: &str) -> Vec<(String, &PathBuf)> {
        let short =
            |text: &str| hex::encode(Sha256::digest(filekey(text).as_bytes()))[..16].to_owned();
        let k = filekey(id);
        // (A folder there with the name of a known mod stops that mod's automatic profile, and one named like a module waits for it.)
        let taken = install::has_extension(&k, &["asi", "dll"])
            || catalog::rows(&catalog::rules(root))
                .any(|r| r[0] == k || r[2].split(',').any(|alias| alias.eq_ignore_ascii_case(&k)));
        let folder = if larp_modman::compat::safe_name(id) && !taken {
            id.to_owned()
        } else {
            format!("patch-{}", short(id))
        };
        let mut names = Set::new();
        self.staged
            .iter()
            .map(|(rel, from)| {
                let file = install::file_part(rel);
                let mut name = if larp_modman::compat::safe_name(file) {
                    file.to_owned()
                } else {
                    format!("{}.patch", short(file))
                };
                if !names.insert(filekey(&name)) {
                    // (Such as one for each game version: Native takes the one that fits.)
                    name = format!("{}.patch", short(rel));
                    names.insert(filekey(&name));
                }
                (format!("mods/compat/{folder}/patches/{name}"), from)
            })
            .collect()
    }

    /// What the player should know about patches and about the steps of an installer of the package's own.
    pub(super) fn note(&self, items: &[install::Item]) -> Option<String> {
        let mut note = Vec::new();
        if self.handed > 0 {
            note.push(format!(
                "Staged {} LCP1 patch file(s) as a Native virtual overlay. Game files are not changed, and Native skips a patch that does not match them.",
                self.handed
            ));
        }
        note.extend(self.converted.iter().cloned());
        if !self.refused.is_empty() {
            note.push(format!("Not applied: {}.", self.refused.join(", ")));
        }
        if items
            .iter()
            .any(|i| install::has_extension(&i.rel, &["exe", "cmd", "bat", "ps1"]))
            && (!note.is_empty())
        {
            note.push(
                "Tequila does not run the package's own installer scripts or patchers (.cmd, .ps1, .exe)."
                    .into(),
            );
        }
        (!note.is_empty()).then(|| note.join(" "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(base: &Path, rel: &str, data: &[u8]) -> Result<()> {
        let path = base.join(rel);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(path, data)?;
        Ok(())
    }

    fn patch(new: &[u8]) -> Vec<u8> {
        let path = b"levels.rpf";
        let mut data = lcp1::MAGIC.to_vec();
        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(&(path.len() as u16).to_le_bytes());
        data.extend_from_slice(path);
        data.extend_from_slice(&64u64.to_le_bytes());
        data.extend_from_slice(&(new.len() as u32).to_le_bytes());
        data.extend_from_slice(&[0; 32]);
        data.extend_from_slice(&Sha256::digest(new));
        data.extend_from_slice(new);
        data
    }

    fn files(root: &Path) -> Result<Vec<String>> {
        let lib = read(root)?;
        Ok(lib.packages[&lib.last].files.keys().cloned().collect())
    }

    #[test]
    fn a_patch_goes_under_compat_and_leaves_with_the_package() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let src = root.join("in/pack");
        put(&src, "Extra/models.patch", &patch(b"new"))?;
        let shown = preview(root, std::slice::from_ref(&src))?;
        assert!(shown.blockers.is_empty(), "{:?}", shown.blockers);
        assert_eq!(shown.notes.len(), 1, "{:?}", shown.notes);
        assert!(shown.notes[0].contains("Staged 1 LCP1 patch"));
        assert!(!shown.notes[0].contains("does not run"));
        add(root, &[src], false, None)?;
        let id = read(root)?.last;
        assert!(id.starts_with("patch-"), "{id}");
        let rel = format!("mods/compat/{id}/patches/models.patch");
        assert_eq!(files(root)?, [rel.clone()]);
        assert_eq!(fs::read(root.join(&rel))?, patch(b"new"));
        action(root, "toggle", &id, "")?;
        assert!(!root.join(&rel).exists());
        action(root, "toggle", &id, "")?;
        assert!(root.join(&rel).is_file());
        action(root, "remove", &id, "")?;
        assert!(!root.join(&rel).exists());
        Ok(())
    }

    #[test]
    fn damaged_and_foreign_patches_are_said_to_be_not_applied() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let src = root.join("in/pack");
        let mut damaged = patch(b"new");
        *damaged.last_mut().unwrap() ^= 1;
        put(&src, "a.luau", b"-- script")?;
        put(&src, "damaged.patch", &damaged)?;
        put(&src, "source.patch", b"--- a\n+++ b\n")?;
        let shown = preview(root, &[src])?;
        let targets: Vec<_> = shown.packages[0]
            .files
            .iter()
            .map(|f| f.0.as_str())
            .collect();
        assert_eq!(targets, ["scripts/a.luau", "scripts/source.patch"]);
        assert!(
            shown.notes[0].contains("Not applied: damaged.patch"),
            "{:?}",
            shown.notes
        );
        assert!(shown.notes[0].contains("source.patch (not an LCP1 patch)"));
        Ok(())
    }

    #[test]
    fn installers_are_not_run_and_raw_entries_need_the_game() -> Result<()> {
        for extra in ["Patcher/tool.exe", "setup.ps1", "INSTALL.cmd"] {
            let dir = tempfile::tempdir()?;
            let root = dir.path();
            let src = root.join("in/pack");
            put(&src, "Extra/a.luau", b"-- script")?;
            put(&src, "Extra/a.patch", &patch(b"new"))?;
            put(&src, extra, b"x")?;
            let shown = preview(root, &[src])?;
            assert!(
                shown
                    .notes
                    .iter()
                    .any(|n| n.contains("does not run the package's own installer")),
                "{extra}: {:?}",
                shown.notes
            );
            assert!(
                shown.packages[0]
                    .files
                    .iter()
                    .all(|f| !install::has_extension(&f.0, install::PROGRAMS)),
                "{extra}"
            );
        }
        // (Raw entries are never installed as loose files.)
        let dir = tempfile::tempdir()?;
        let src = dir.path().join("in/pack");
        put(&src, "a.luau", b"-- script")?;
        put(&src, "Data/clips/hash_19dc9ca93065a31a", b"x")?;
        let shown = preview(dir.path(), std::slice::from_ref(&src))?;
        assert!(
            shown.notes[0].contains("set the game folder"),
            "{:?}",
            shown.notes
        );
        assert_eq!(
            shown.packages[0].files.len(),
            1,
            "{:?}",
            shown.packages[0].files
        );
        // (With a game folder that lacks the executable, the reason is said.)
        let game = dir.path().join("game");
        fs::create_dir_all(&game)?;
        let shown = preview_for(dir.path(), &[src], Some(&game))?;
        assert!(
            shown.notes[0].contains("is not in the game folder"),
            "{:?}",
            shown.notes
        );
        // (An installer script alone says nothing about archives.)
        let dir = tempfile::tempdir()?;
        let src = dir.path().join("in/pack");
        put(&src, "a.luau", b"-- script")?;
        put(&src, "INSTALL.cmd", b"x")?;
        let shown = preview(dir.path(), &[src])?;
        assert!(
            shown.notes.iter().all(|n| !n.contains("installer")),
            "{:?}",
            shown.notes
        );
        Ok(())
    }

    #[test]
    fn sounds_a_script_names_go_with_it_to_scripts() -> Result<()> {
        for native in [false, true] {
            let dir = tempfile::tempdir()?;
            let root = dir.path();
            if native {
                put(root, "native/vise_core.dll", b"installed")?;
            }
            let src = root.join("in/pack");
            put(
                &src,
                "Release/Extra/move.luau",
                b"play('clips/' .. name) vise.audio.play_at(\"sounds/\" .. file)",
            )?;
            put(&src, "Release/Extra/sounds/fire.wav", b"a")?;
            put(&src, "Release/Extra/sounds/deep/loop.ogg", b"b")?;
            put(&src, "Release/Extra/clips/x.ogg", b"c")?;
            put(&src, "Release/Extra/unnamed/y.wav", b"d")?;
            // (Makes another folder the shallowest, as a loader bundled beside it does.)
            put(&src, "Loader/other.luau", b"-- other")?;
            add(root, &[src], false, None)?;
            let expected = [
                "scripts/clips/x.ogg",
                "scripts/move.luau",
                "scripts/sounds/deep/loop.ogg",
                "scripts/sounds/fire.wav",
            ];
            let installed = files(root)?;
            for rel in &expected {
                assert!(installed.iter().any(|f| f == rel), "{rel}: {installed:?}");
                assert_eq!(
                    installed.iter().any(|f| *f == format!("native/{rel}")),
                    native,
                    "{installed:?}"
                );
                assert_eq!(root.join("native").join(rel).is_file(), native);
            }
            assert!(
                !installed.iter().any(|f| f.starts_with("scripts/unnamed/")),
                "{installed:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn sounds_in_an_optional_only_release_go_with_their_script() -> Result<()> {
        for part in ["optional", "examples"] {
            let dir = tempfile::tempdir()?;
            let root = dir.path();
            let src = root.join("in/pack");
            put(&src, &format!("Release/{part}/Extra/move.luau"), b"play(\"sounds/fire.wav\")")?;
            put(&src, &format!("Release/{part}/Extra/sounds/fire.wav"), b"a")?;
            // (Makes another folder the shallowest.)
            put(&src, &format!("{part}/other.luau"), b"-- other")?;
            add(root, &[src], false, None)?;
            let installed = files(root)?;
            for rel in ["scripts/move.luau", "scripts/sounds/fire.wav"] {
                assert!(installed.iter().any(|f| f == rel), "{part} {rel}: {installed:?}");
            }
        }
        Ok(())
    }

    /// Real release into a scratch root; `TQ_GAME` (only read) converts its raw entries, `TQ_VISE` installs that release first:
    /// `TQ_REAL=a.zip cargo test real_extras -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn real_extras() -> Result<()> {
        let source = PathBuf::from(std::env::var("TQ_REAL").context("no archive")?);
        let game = std::env::var_os("TQ_GAME").map(PathBuf::from);
        // (A loader put by hand would be in the way of its release.)
        let by_hand = if std::env::var_os("TQ_VISE").is_some() {
            1
        } else {
            2
        };
        for native in [false, true].into_iter().take(by_hand) {
            let dir = tempfile::tempdir()?;
            let root = dir.path();
            if native {
                put(root, "native/vise_core.dll", b"installed")?;
            }
            if let Some(vise) = std::env::var_os("TQ_VISE") {
                add(root, &[PathBuf::from(vise)], false, None)?;
            }
            let shown = preview_for(root, std::slice::from_ref(&source), game.as_deref())?;
            println!("blockers {:?}\n{:#?}", shown.blockers, shown.notes);
            let out = add_for(
                root,
                std::slice::from_ref(&source),
                false,
                None,
                game.as_deref(),
            )?;
            println!(
                "installed {:?}, conflicts {:?}",
                out.installed, out.conflicts
            );
            let id = read(root)?.last;
            let installed = files(root)?;
            println!("{} files", installed.len());
            let patches: Vec<_> = installed.iter().filter(|f| f.ends_with(".patch")).collect();
            for rel in installed.iter().filter(|f| !f.starts_with("native/")) {
                if rel.contains("patch") || rel.ends_with(".luau") && rel.matches('/').count() == 1
                {
                    println!("  {rel} {}", fs::metadata(root.join(rel))?.len());
                }
            }
            assert!(
                installed.iter().all(|f| !f.contains("hash_")),
                "{installed:?}"
            );
            action(root, "toggle", &id, "")?;
            assert!(patches.iter().all(|f| !root.join(f).exists()));
            assert!(
                larp_modman::compat::profiles(&root.join("mods"))
                    .0
                    .is_empty()
            );
            action(root, "toggle", &id, "")?;
            assert!(patches.iter().all(|f| root.join(f).is_file()));
        }
        Ok(())
    }
}
