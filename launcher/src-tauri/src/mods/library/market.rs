//! Only the two known GitHub layouts may use Mod Manager's loader destinations.
//! A Marketplace link is a view of library state, never a second owner.
use super::*;
use crate::marketplace::types::{
    Conflict, Delivery, Format, InstallReport, InstalledMarketplaceMod, ModFile, ModKey, ModUpdate,
    SourceConfig,
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Kind {
    Vice,
    Kero,
}

/// Only direct, shipped language files and the release marker belong to the package.
pub(super) fn resource(rel: &str) -> bool {
    let name = rel.to_ascii_lowercase();
    name == "mods/kerosene/version.txt" || name.strip_prefix("mods/kerosene/locales/")
        .is_some_and(|leaf| !leaf.contains('/') && leaf.ends_with(".ini"))
}

impl Kind {
    pub(crate) fn info(self) -> (&'static str, &'static str, &'static str, &'static str) {
        match self {
            Self::Vice => (
                "vicehook",
                "ViceHook",
                "0x000NULL/vicehook",
                "bin/ViceHook.dll",
            ),
            Self::Kero => (
                "kerosene",
                "Kerosene",
                "ACDevkit/Kerosene",
                "mods/Kerosene.asi",
            ),
        }
    }
    pub(crate) fn source(s: &SourceConfig) -> Option<Self> {
        [Self::Vice, Self::Kero].into_iter().find(|k| {
            let repo = k.info().2;
            s.format == Format::Github
                && s.url
                    .trim_end_matches('/')
                    .eq_ignore_ascii_case(&format!("https://github.com/{repo}"))
                && s.endpoint
                    .eq_ignore_ascii_case(&format!("https://api.github.com/repos/{repo}"))
        })
    }
    pub(crate) fn version(self, file: &ModFile) -> Option<String> {
        let (prefix, suffix) = match self {
            Self::Vice => ("ViceHook-", "-windows-x64.zip"),
            Self::Kero => ("Kerosene-", "-larp.zip"),
        };
        let v = file.name.strip_prefix(prefix)?.strip_suffix(suffix)?;
        let core = v.strip_suffix("-alpha").unwrap_or(v);
        let tag = file.version.as_deref()?.trim_start_matches('v');
        if tag != v && tag != core {
            return None;
        }
        numbers(v)?;
        let Delivery::Direct { url } = &file.delivery else {
            return None;
        };
        let base = format!(
            "https://api.github.com/repos/{}/releases/assets/",
            self.info().2
        );
        let id = url.get(base.len()..)?;
        if !url.get(..base.len())?.eq_ignore_ascii_case(&base) || id.parse::<u64>().is_err() {
            return None;
        }
        file.sha256
            .as_ref()
            .filter(|h| h.len() == 64 && h.bytes().all(|c| c.is_ascii_hexdigit()))?;
        Some(v.into())
    }
    pub(crate) fn update(
        self,
        have: &InstalledMarketplaceMod,
        files: &[ModFile],
    ) -> Option<ModUpdate> {
        let old = numbers(have.version.as_deref()?)?;
        let mut newer: Vec<_> = files
            .iter()
            .filter_map(|f| {
                let version = self.version(f)?;
                let n = numbers(&version)?;
                (n > old).then_some((n, version, f))
            })
            .collect();
        newer.sort_by_key(|x| x.0);
        let (n, version, file) = newer.pop()?;
        if newer.last().is_some_and(|x| x.0 == n) {
            return None;
        }
        Some(ModUpdate {
            key: have.key.clone(),
            file_id: file.id.clone(),
            version: Some(version),
        })
    }
    pub(crate) fn installed(
        self,
        root: &Path,
        s: &SourceConfig,
    ) -> Result<Option<InstalledMarketplaceMod>> {
        let (id, title, repo, _) = self.info();
        let lib = current(root)?;
        let Some(p) = lib.packages.get(id) else {
            return Ok(None);
        };
        let mut version = p.version.clone();
        if self == Self::Kero && numbers(&version).is_none() {
            let marker = check(root, "mods/Kerosene/version.txt")?;
            if marker.metadata().is_ok_and(|m| m.len() < 64) {
                version = fs::read_to_string(marker)?.trim().into();
            }
        }
        if numbers(&version).is_none() {
            return Ok(None);
        }
        Ok(Some(InstalledMarketplaceMod {
            managed: true,
            rollback_package_id: lib.previous.contains_key(id).then(|| id.to_owned()),
            key: ModKey::new(&s.id, "repository"),
            source_name: s.name.clone(),
            title: title.into(),
            author: repo.split('/').next().unwrap().into(),
            version: Some(version),
            variant: String::new(),
            enabled: p.enabled,
            installed_at: 0,
            files: p.files.keys().cloned().collect(),
        }))
    }

    pub(crate) fn install(
        self,
        root: &Path,
        s: &SourceConfig,
        file: &ModFile,
        archive: &Path,
        confirm: bool,
    ) -> Result<InstallReport> {
        ensure!(
            s.enabled && Self::source(s) == Some(self),
            "Unexpected repository"
        );
        let version = self.version(file).context(
            "Choose the Windows x64 ViceHook or LARP Kerosene release with a GitHub checksum",
        )?;
        ensure!(
            file.sha256.as_ref() == Some(&digest(archive)?),
            "Archive checksum mismatch"
        );
        install::check_writable(&root.join("mods"))?;
        let (id, title, _, member) = self.info();
        let mut limit = install::LIMITS;
        let tmp = install::unzip(archive, &file.name, &mut limit)?;
        let bin = tmp.path().join(member);
        ensure!(
            bin.is_file() && pe::inspect(&bin)?.is_ok(),
            "Missing or invalid Windows mod"
        );
        let mut old = current(root)?;
        let mut report = InstallReport {
            mod_manager: true,
            file_id: file.id.clone(),
            ..Default::default()
        };
        let mut targets = vec![];
        if self == Self::Vice {
            for other in [
                "mods/ViceHook.dll",
                "native/mods/ViceHook.dll",
                "vise_core.dll",
                "native/vise_core.dll",
            ] {
                ensure!(
                    !check(root, other)?.exists(),
                    "Conflicting loader {other}. Resolve it in Mods first."
                );
            }
            targets.push(("ViceHook.dll".to_owned(), bin.clone()));
            targets.push(("native/ViceHook.dll".to_owned(), bin));
        } else {
            ensure!(
                !check(root, "plugins/Kerosene.asi")?.exists(),
                "Kerosene already uses plugins"
            );
            targets.push((member.to_owned(), bin));
            let folder = tmp.path().join("mods/Kerosene");
            // Some distributions create this marker at runtime. The authenticated
            // release name is also the version used by Mod Manager.
            let marker = tmp.path().join("marketplace-version.txt");
            fs::write(&marker, &version)?;
            targets.push(("mods/Kerosene/version.txt".to_owned(), marker));
            if folder.is_dir() {
                let mut budget = install::LIMITS;
                for item in install::walk(&folder, "Kerosene", &mut budget)? {
                    let rel = format!("mods/Kerosene/{}", item.rel);
                    // Never take ownership of existing personal files, scripts or loaders.
                    if item.rel.starts_with("updater/")
                        || !install::has_extension(&rel, &["png", "txt", "ini", "json"])
                        || item.rel.eq_ignore_ascii_case("version.txt")
                    {
                        continue;
                    }
                    if !resource(&rel) && check(root, &rel)?.exists()
                        && !old
                            .packages
                            .get(id)
                            .is_some_and(|p| p.files.contains_key(&rel))
                    {
                        continue;
                    }
                    targets.push((rel, item.from));
                }
            }
        }
        let existing = self.installed(root, s)?;
        if let Some(ref have) = existing {
            ensure!(
                numbers(&version) >= have.version.as_deref().and_then(numbers),
                "Use Roll back in Marketplace for an older release"
            );
        }
        // Adopt only files supplied by this release. Keep the exact prior bytes
        // for rollback and ask before replacing an unowned, differing resource.
        for (rel, from) in targets.iter().filter(|(rel, _)| resource(rel)) {
            let path = check(root, rel)?;
            if !path.is_file() { continue; }
            if let Some(prev) = old.packages.get_mut(id) {
                if prev.files.contains_key(rel) { continue; }
                let original = remember(root, &path)?;
                if original != digest(from)? && !confirm {
                    report.conflicts.push(Conflict { path: rel.clone(), owner: None });
                }
                prev.files.insert(rel.clone(), original);
            }
        }
        let claims = claimed(&installer::claims(root));
        let mut next = old.clone();
        let mut package = Package {
            id: id.into(),
            title: title.into(),
            version: version.clone(),
            enabled: true,
            ..Default::default()
        };
        if let Some(prev) = old.packages.get_mut(id) {
            package.enabled = prev.enabled;
            ensure!(
                prev.files.keys().all(|r| match self {
                    Self::Vice => matches!(
                        r.to_ascii_lowercase().as_str(),
                        "vicehook.dll" | "native/vicehook.dll"
                    ),
                    Self::Kero => r.eq_ignore_ascii_case(member) || r.starts_with("mods/Kerosene/"),
                }),
                "Custom layout. Review in Mods first."
            );
            if let Some(v) = existing.and_then(|h| h.version) {
                prev.version = v
            }
            for (rel, h) in &mut prev.files {
                let path = check(root, rel)?;
                if prev.enabled
                    && path.is_file()
                    && !config_file(rel)
                    && (prev.manual || digest(&path)? != *h)
                {
                    if !confirm {
                        report.conflicts.push(Conflict {
                            path: rel.clone(),
                            owner: Some(title.into()),
                        });
                        continue;
                    }
                    *h = remember(root, &path)?;
                }
            }
            if !report.conflicts.is_empty() {
                return Ok(report);
            }
            prev.manual = false;
            package.files = prev.files.clone();
            next.previous.insert(id.into(), prev.clone());
        }
        for (rel, from) in targets {
            policy(&rel)?;
            ensure!(
                !claims.contains_key(&filekey(&rel)),
                "Already managed by Marketplace"
            );
            let other_owner = old
                .packages
                .iter()
                .any(|(other, p)| other != id && p.files.keys().any(|r| install::same(r, &rel)));
            ensure!(!other_owner, "Another mod owns {rel}");
            let hash = remember(root, &from)?;
            if install::has_extension(&rel, &["ini"]) {
                package.defaults.insert(rel.clone(), hash.clone());
            }
            package.files.insert(rel, hash);
        }
        let mut merged = Set::new();
        if let Some(prev) = old.packages.get(id) {
            keep_settings(root, prev, &mut package, &mut merged)?;
            if prev.files == package.files
                && prev.version == version
                && read(root)?.packages.get(id) == Some(prev)
            {
                report.installed = self.installed(root, s)?;
                return Ok(report);
            }
        }
        next.packages.insert(id.into(), package);
        next.last = id.into();
        next.broken.remove(id);
        let changed = apply(root, &old, &mut next, &merged, &mut report.notes)?;
        history::record(root, title.into(), &old, &next, changed);
        report.installed = self.installed(root, s)?;
        report.notes.push(format!(
            "{title} {version} is managed by Mod Manager."
        ));
        Ok(report)
    }
}
fn numbers(v: &str) -> Option<([u32; 3], bool)> {
    let core = v.strip_suffix("-alpha").unwrap_or(v);
    let mut parts = core.split('.');
    let result = [
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
        parts.next()?.parse().ok()?,
    ];
    parts.next().is_none().then_some((result, v == core))
}
pub(super) fn older_loader(lib: &Library, release: &Release) -> bool {
    if !matches!(release.id.as_str(), "vicehook" | "kerosene") {
        return false;
    }
    lib.packages
        .get(&release.id)
        .and_then(|p| numbers(&p.version))
        .zip(numbers(&release.version))
        .is_some_and(|(installed, offered)| installed > offered)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::mods::pe::sample;
    use zip::{ZipWriter, write::SimpleFileOptions};
    pub(crate) fn cases() -> [(Kind, [&'static str; 2]); 2] {
        [
            (Kind::Vice, ["0.38.1", "0.40.1"]),
            (Kind::Kero, ["0.15.0-alpha", "0.15.6-alpha"]),
        ]
    }
    pub(crate) fn fixture(
        root: &Path,
        k: Kind,
        v: &str,
        bytes: &[u8],
    ) -> Result<(SourceConfig, ModFile, PathBuf)> {
        let (_, name, repo, member) = k.info();
        let source = SourceConfig {
            id: "0123456789abcdef".into(),
            url: format!("https://github.com/{repo}"),
            name: name.into(),
            enabled: true,
            format: Format::Github,
            endpoint: format!("https://api.github.com/repos/{repo}"),
            added_at: 0,
            regional: false,
        };
        let name = match k {
            Kind::Vice => format!("ViceHook-{v}-windows-x64.zip"),
            Kind::Kero => format!("Kerosene-{v}-larp.zip"),
        };
        let path = root.join(&name);
        let mut z = ZipWriter::new(fs::File::create(&path)?);
        let mut add = |name: &str, data: &[u8]| -> Result<()> {
            z.start_file(name, SimpleFileOptions::default())?;
            z.write_all(data)?;
            Ok(())
        };
        add(member, bytes)?;
        add("install.bat", b"never execute")?;
        add("sdl3/SDL3.dll", b"never install")?;
        if k == Kind::Kero {
            add("mods/ViceHook.dll", b"bundled")?;
            add("mods/Kerosene/outfits.ini", b"[Style]\nname=default\n")?;
            add("mods/Kerosene/locales/en-US.ini", v.as_bytes())?;
            add("mods/Kerosene/banner.png", bytes)?;
            add("mods/Kerosene/updater/install.bat", b"never")?;
        }
        z.finish()?;
        let file = ModFile {
            id: v.into(),
            name,
            version: Some(v.into()),
            variant: String::new(),
            date: None,
            size_bytes: None,
            sha256: Some(digest(&path)?),
            delivery: Delivery::Direct {
                url: format!("{}/releases/assets/42", source.endpoint),
            },
            latest: true,
        };
        Ok((source, file, path))
    }
    #[test]
    fn both_updates_and_independent_rollbacks() -> Result<()> {
        let t = tempfile::tempdir()?;
        let r = t.path();
        fs::create_dir_all(r.join("mods"))?;
        fs::write(r.join("mods/SpotifyLive.asi"), b"unchanged")?;
        fs::write(r.join("ViceHook.ini"), b"user choices")?;
        let a = sample::dll(&[]);
        let b = sample::dll(&["KERNEL32.dll"]);
        for (k, v, next) in [
            (Kind::Vice, "0.38.1", "0.40.1"),
            (Kind::Kero, "0.15.0-alpha", "0.15.6-alpha"),
        ] {
            let (s, f, path) = fixture(r, k, v, &a)?;
            assert!(k.install(r, &s, &f, &path, false)?.installed.is_some());
            if k == Kind::Kero {
                fs::write(r.join("mods/Kerosene/outfits.ini"), b"[Style]\nname=mine\n")?;
            }
            let (s, f, path) = fixture(r, k, next, &b)?;
            let have = k.installed(r, &s)?.unwrap();
            assert!(have.rollback_package_id.is_none());
            assert_eq!(
                k.update(&have, std::slice::from_ref(&f))
                    .unwrap()
                    .version
                    .as_deref(),
                Some(next)
            );
            assert_eq!(
                k.install(r, &s, &f, &path, false)?
                    .installed
                    .unwrap()
                    .version
                    .as_deref(),
                Some(next)
            );
            let updated = k.installed(r, &s)?.unwrap();
            assert_eq!(updated.rollback_package_id.as_deref(), Some(k.info().0));
            assert!(k.update(&updated, &[f]).is_none());
        }
        for p in [
            "ViceHook.dll",
            "native/ViceHook.dll",
            "mods/Kerosene.asi",
            "mods/Kerosene/banner.png",
        ] {
            assert_eq!(fs::read(r.join(p))?, b);
        }
        for p in [
            "install.bat",
            "mods/ViceHook.dll",
            "sdl3/SDL3.dll",
            "mods/Kerosene/updater/install.bat",
        ] {
            assert!(!r.join(p).exists());
        }
        let settings = r.join("mods/Kerosene/outfits.ini");
        assert!(fs::read_to_string(&settings)?.contains("name=mine"));
        fs::write(&settings, b"edited after update")?;
        action(r, "rollback", "kerosene", "")?;
        assert_eq!(fs::read(r.join("mods/Kerosene.asi"))?, a);
        assert_eq!(fs::read(r.join("ViceHook.dll"))?, b);
        action(r, "rollback", "vicehook", "")?;
        for p in [
            "ViceHook.dll",
            "native/ViceHook.dll",
            "mods/Kerosene/banner.png",
        ] {
            assert_eq!(fs::read(r.join(p))?, a);
        }
        assert_eq!(fs::read(settings)?, b"edited after update");
        assert_eq!(fs::read(r.join("ViceHook.ini"))?, b"user choices");
        assert_eq!(fs::read(r.join("mods/SpotifyLive.asi"))?, b"unchanged");
        Ok(())
    }
    #[test]
    fn stale_import_requires_confirmation_and_rolls_back_actual_file() -> Result<()> {
        let t = tempfile::tempdir()?;
        let r = t.path();
        let k = Kind::Kero;
        let (s, f, path) = fixture(r, k, "0.15.0-alpha", &sample::dll(&[]))?;
        k.install(r, &s, &f, &path, false)?;
        let actual = sample::dll(&["user32.dll"]);
        fs::write(r.join("mods/Kerosene.asi"), &actual)?;
        let (s, f, path) = fixture(r, k, "0.15.6-alpha", &sample::dll(&["kernel32.dll"]))?;
        assert!(!k.install(r, &s, &f, &path, false)?.conflicts.is_empty());
        assert_eq!(fs::read(r.join("mods/Kerosene.asi"))?, actual);
        k.install(r, &s, &f, &path, true)?;
        action(r, "rollback", "kerosene", "")?;
        assert_eq!(fs::read(r.join("mods/Kerosene.asi"))?, actual);
        Ok(())
    }
    #[test]
    fn manual_install_with_marker_and_personal_files() -> Result<()> {
        let t = tempfile::tempdir()?;
        let r = t.path();
        let k = Kind::Kero;
        let (s, f, path) = fixture(r, k, "0.15.6-alpha", &sample::dll(&["user32.dll"]))?;
        fs::create_dir_all(r.join("mods/Kerosene"))?;
        let original = sample::dll(&[]);
        fs::write(r.join("mods/Kerosene.asi"), &original)?;
        fs::write(r.join("mods/Kerosene/version.txt"), "0.15.5-alpha")?;
        fs::create_dir_all(r.join("mods/Kerosene/locales"))?;
        let locale = r.join("mods/Kerosene/locales/en-US.ini");
        let marker = r.join("mods/Kerosene/version.txt");
        fs::write(&locale, "previous translation")?;
        fs::write(r.join("mods/Kerosene/outfits.ini"), "custom outfit")?;
        fs::write(r.join("mods/Kerosene/vehicles.txt"), "custom car")?;
        let before = k.installed(r, &s)?.context("undetected manual mod")?;
        assert_eq!(before.version.as_deref(), Some("0.15.5-alpha"));
        assert!(!k.install(r, &s, &f, &path, false)?.conflicts.is_empty());
        k.install(r, &s, &f, &path, true)?;
        assert_eq!(
            fs::read_to_string(r.join("mods/Kerosene/outfits.ini"))?,
            "custom outfit"
        );
        assert_eq!(fs::read_to_string(&locale)?, "0.15.6-alpha");
        assert_eq!(fs::read_to_string(&marker)?, "0.15.6-alpha");
        action(r, "rollback", "kerosene", "")?;
        assert_eq!(fs::read_to_string(&locale)?, "previous translation");
        assert_eq!(fs::read_to_string(&marker)?, "0.15.5-alpha");
        assert_eq!(fs::read(r.join("mods/Kerosene.asi"))?, original);
        assert_eq!(
            fs::read_to_string(r.join("mods/Kerosene/vehicles.txt"))?,
            "custom car"
        );
        assert_eq!(
            fs::read_to_string(r.join("mods/Kerosene/outfits.ini"))?,
            "custom outfit"
        );
        Ok(())
    }
    #[test]
    fn disabled_loader_and_older_catalogue() -> Result<()> {
        let t = tempfile::tempdir()?;
        let r = t.path();
        let k = Kind::Vice;
        let (s, f, path) = fixture(r, k, "0.38.1", &sample::dll(&[]))?;
        k.install(r, &s, &f, &path, false)?;
        action(r, "toggle", "vicehook", "")?;
        let (s, f, path) = fixture(r, k, "0.40.1", &sample::dll(&["kernel32.dll"]))?;
        let result = k.install(r, &s, &f, &path, false)?;
        assert!(!result.installed.unwrap().enabled);
        assert!(!r.join("ViceHook.dll").exists());
        assert!(
            !releases(&read(r)?)
                .iter()
                .any(|x| x.id == "vicehook" && x.version == "0.36.0")
        );
        action(r, "rollback", "vicehook", "")?;
        assert!(!r.join("ViceHook.dll").exists());
        assert_eq!(
            k.installed(r, &s)?.unwrap().version.as_deref(),
            Some("0.38.1")
        );
        Ok(())
    }
    #[test]
    fn reject_spoof_corruption_and_other_loaders() -> Result<()> {
        let t = tempfile::tempdir()?;
        let r = t.path();
        let k = Kind::Vice;
        let (mut s, mut f, path) = fixture(r, k, "0.40.1", &sample::dll(&[]))?;
        s.url.push_str("-fake");
        assert!(Kind::source(&s).is_none());
        s.url.truncate(s.url.len() - 5);
        f.name = f.name.replace("windows", "loader");
        assert!(k.version(&f).is_none());
        f.name = f.name.replace("loader", "windows");
        fs::create_dir_all(r.join("mods"))?;
        fs::write(r.join("mods/ViceHook.dll"), b"legacy")?;
        assert!(k.install(r, &s, &f, &path, true).is_err());
        fs::remove_file(r.join("mods/ViceHook.dll"))?;
        fs::write(&path, b"wrong")?;
        assert!(k.install(r, &s, &f, &path, true).is_err());
        assert!(!r.join("ViceHook.dll").exists());
        Ok(())
    }
}
