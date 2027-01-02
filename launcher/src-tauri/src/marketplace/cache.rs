//! What the player's sources gave, kept on disk: one index of mods for each,
//! which all browsing and searching looks through, and the pictures.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use super::types::{HealthStatus, StoredMod, short_hash};

/// Older pictures and downloads are of no use to anyone.
const KEEP: Duration = Duration::from_secs(30 * 24 * 3600);
const MOST_PICTURES: u64 = 256 * 1024 * 1024;

/// All that is known of one source.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Index {
    pub mods: Vec<StoredMod>,
    /// The list that was not read yet.
    pub next: Option<String>,
    /// When its last list was reached.
    pub whole_at: Option<u64>,
    pub synced_at: Option<u64>,
    /// When it was last asked, whatever it answered.
    pub tried_at: Option<u64>,
    /// Asked too often, it takes requests again from then.
    pub retry_at: Option<u64>,
    pub status: HealthStatus,
    pub message: Option<String>,
}

#[derive(Clone)]
pub struct Cache {
    dir: PathBuf,
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs())
}

/// The indexes read before, with the time of the file each is from.
type Read = HashMap<PathBuf, (Option<SystemTime>, Arc<Index>)>;
static READ: Mutex<Option<Read>> = Mutex::new(None);

fn held<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn changed_at(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|meta| meta.modified()).ok()
}

impl Cache {
    pub fn new(dir: PathBuf) -> Self {
        Cache { dir }
    }

    fn index_path(&self, source: &str) -> PathBuf {
        self.dir.join(format!("index-{source}.json"))
    }

    /// Empty when nothing is known. A damaged file is as good as none.
    pub fn index(&self, source: &str) -> Arc<Index> {
        let path = self.index_path(source);
        let time = changed_at(&path);
        if let Some((at, index)) = held(&READ).get_or_insert_default().get(&path)
            && *at == time
        {
            return index.clone();
        }
        let index: Index = fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let index = Arc::new(index);
        held(&READ)
            .get_or_insert_default()
            .insert(path, (time, index.clone()));
        index
    }

    /// Changes an index. Two changes never mix; nothing that takes long may
    /// happen inside.
    pub fn update(&self, source: &str, change: impl FnOnce(&mut Index)) -> Result<()> {
        static WRITING: Mutex<()> = Mutex::new(());
        let _held = held(&WRITING);
        let path = self.index_path(source);
        let mut index = Arc::unwrap_or_clone(self.index(source));
        change(&mut index);
        write_json(&path, &index)?;
        held(&READ)
            .get_or_insert_default()
            .insert(path.clone(), (changed_at(&path), Arc::new(index)));
        Ok(())
    }

    /// Forgets a source.
    pub fn remove(&self, source: &str) {
        let path = self.index_path(source);
        held(&READ).get_or_insert_default().remove(&path);
        let _ = fs::remove_file(path);
    }

    /// Where downloads are kept until they are installed.
    pub fn files(&self) -> PathBuf {
        self.dir.join("files")
    }

    fn picture_path(&self, url: &str) -> PathBuf {
        self.dir.join("pictures").join(short_hash(url))
    }

    pub fn picture(&self, url: &str) -> Option<Vec<u8>> {
        fs::read(self.picture_path(url)).ok()
    }

    pub fn keep_picture(&self, url: &str, bytes: &[u8]) -> Result<()> {
        write(&self.picture_path(url), |file| {
            Ok(std::io::Write::write_all(file, bytes)?)
        })
    }

    /// Deletes what nobody asked for in a long time, and the oldest pictures
    /// when there are too many.
    pub fn prune(&self) {
        for (folder, most) in [
            (self.dir.join("pictures"), MOST_PICTURES),
            (self.files(), u64::MAX),
        ] {
            let mut files: Vec<(SystemTime, u64, PathBuf)> = fs::read_dir(folder)
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|entry| {
                    let meta = entry.metadata().ok()?;
                    Some((meta.modified().ok()?, meta.len(), entry.path()))
                })
                .collect();
            files.sort_by_key(|file| std::cmp::Reverse(file.0));
            let mut all = 0;
            for (time, size, path) in files {
                all += size;
                if all > most || time.elapsed().is_ok_and(|age| age > KEEP) {
                    let _ = fs::remove_file(path);
                }
            }
        }
    }
}

/// Written under another name first: the file is either the old or the new one.
fn write(
    path: &Path,
    fill: impl FnOnce(&mut tempfile::NamedTempFile) -> Result<()>,
) -> Result<()> {
    let dir = path.parent().context("No folder to write into")?;
    fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    fill(&mut file)?;
    file.persist(path)
        .with_context(|| format!("Writing {}", path.display()))?;
    Ok(())
}

pub fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    write(path, |file| {
        serde_json::to_writer(std::io::BufWriter::new(&mut *file), value)?;
        Ok(file.as_file().sync_all()?)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::marketplace::types::ModKey;

    const SOURCE: &str = "0123456789abcdef";

    #[test]
    fn an_index_is_kept_and_forgotten() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = Cache::new(tmp.path().join("cache"));
        assert_eq!(cache.index(SOURCE).status, HealthStatus::Never);
        cache
            .update(SOURCE, |index| {
                index.synced_at = Some(5);
                index.mods = vec![StoredMod::new(ModKey::new(SOURCE, "a"), "A".into())];
            })
            .unwrap();
        assert_eq!(cache.index(SOURCE).mods[0].item.title, "A");
        // As another start of the launcher reads it.
        held(&READ).take();
        assert_eq!(cache.index(SOURCE).synced_at, Some(5));
        fs::write(cache.index_path(SOURCE), b"{").unwrap();
        held(&READ).take();
        assert!(cache.index(SOURCE).mods.is_empty());
        cache.update(SOURCE, |index| index.synced_at = Some(6)).unwrap();
        cache.remove(SOURCE);
        assert_eq!(cache.index(SOURCE).synced_at, None);
        assert!(!cache.index_path(SOURCE).exists());
    }

    #[test]
    fn pictures_are_kept_until_they_are_old() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = Cache::new(tmp.path().to_owned());
        let (old, new) = ("https://example.com/a", "https://example.com/b");
        cache.keep_picture(old, b"a").unwrap();
        cache.keep_picture(new, b"b").unwrap();
        let ago = SystemTime::now() - KEEP - Duration::from_secs(60);
        fs::File::options()
            .write(true)
            .open(cache.picture_path(old))
            .unwrap()
            .set_modified(ago)
            .unwrap();
        cache.prune();
        assert_eq!(cache.picture(old), None);
        assert_eq!(cache.picture(new).as_deref(), Some(&b"b"[..]));
    }
}
