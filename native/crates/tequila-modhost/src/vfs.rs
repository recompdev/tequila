//! One spelling for every file name, and the overlays that stand before the base files.

use crate::abi::Status;
use std::collections::HashMap;

/// The devices that name the game's content.
const DEVICES: [&str; 4] = ["g:", "xg:", "platform:", "game:"];

/// The NT and Win32 prefixes that may stand before a device, with `/` separators.
const PREFIXES: [&str; 3] = ["//?/", "/??/", "/?/"];

/// One character to one, as Windows compares names: no context rules (a final sigma) and no expansions.
fn fold(c: char) -> char {
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(one), None) => one,
        _ => c,
    }
}

/// The key of a path: no prefix or device, `/` separators, Unicode lowercase, `.` and `..`
/// resolved. A path without a device is taken as relative to the content, so a key
/// normalizes to itself.
pub fn normalize(path: &str) -> Result<String, Status> {
    if path.chars().any(char::is_control) {
        return Err(Status::InvalidArg);
    }
    let lower: String = path.replace('\\', "/").chars().map(fold).collect();
    let unprefixed = PREFIXES
        .iter()
        .find_map(|prefix| lower.strip_prefix(prefix))
        .unwrap_or(&lower);
    let rest = DEVICES
        .iter()
        .find_map(|device| unprefixed.strip_prefix(device))
        .unwrap_or(unprefixed);
    let mut parts = Vec::new();
    for part in rest.split('/') {
        match part {
            "" | "." => {}
            // Never above the content root.
            ".." => {
                parts.pop().ok_or(Status::InvalidArg)?;
            }
            // Another device or a stream name, or a name Windows would silently trim.
            _ if part.contains(':') || part.ends_with(['.', ' ']) => {
                return Err(Status::InvalidArg);
            }
            _ => parts.push(part),
        }
    }
    if parts.is_empty() {
        Err(Status::InvalidArg)
    } else {
        Ok(parts.join("/"))
    }
}

/// The file that serves a key, and whether it is as the game shipped it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub host_path: String,
    pub is_stock: bool,
}

struct Overlay {
    id: u64,
    owner: String,
    host_path: String,
    priority: i32,
}

#[derive(Default)]
pub struct Vfs {
    last_id: u64,
    /// Each list has the winner first.
    overlays: HashMap<String, Vec<Overlay>>,
}

impl Vfs {
    /// Registering the same file again for the same owner is refused.
    pub fn register(
        &mut self,
        owner: &str,
        virtual_path: &str,
        host_path: &str,
        priority: i32,
    ) -> Result<u64, Status> {
        if owner.is_empty() || host_path.is_empty() {
            return Err(Status::InvalidArg);
        }
        let list = self.overlays.entry(normalize(virtual_path)?).or_default();
        if list.iter().any(|o| o.owner == owner) {
            return Err(Status::AlreadyInit);
        }
        self.last_id += 1;
        let at = list.partition_point(|o| o.priority >= priority);
        list.insert(
            at,
            Overlay {
                id: self.last_id,
                owner: owner.to_owned(),
                host_path: host_path.to_owned(),
                priority,
            },
        );
        Ok(self.last_id)
    }

    pub fn remove(&mut self, id: u64) {
        self.overlays.retain(|_, list| {
            list.retain(|o| o.id != id);
            !list.is_empty()
        });
    }

    /// Drops every overlay. Ids are not handed out again.
    pub fn clear(&mut self) {
        self.overlays.clear();
    }

    /// The overlay for a normalized key, if there is one.
    pub fn overlay(&self, key: &str) -> Option<Resolved> {
        let winner = self.overlays.get(key)?.first()?;
        Some(Resolved {
            host_path: winner.host_path.clone(),
            is_stock: false,
        })
    }

    /// Overlays first, then the base layer, which says itself whether its file is stock.
    pub fn resolve(
        &self,
        virtual_path: &str,
        base: impl FnOnce(&str) -> Option<Resolved>,
    ) -> Result<Resolved, Status> {
        let key = normalize(virtual_path)?;
        self.overlay(&key)
            .or_else(|| base(&key))
            .ok_or(Status::NotFound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_spelling_gives_one_key() {
        for path in [
            r"g:\Common\Data\DATA.RPF",
            "XG:/common/data/data.rpf",
            r"platform:\common\\data\.\data.rpf",
            "Game:/Common//Data/Data.rpf",
            "/common/data/data.rpf",
            "common/data/data.rpf",
        ] {
            assert_eq!(
                normalize(path).as_deref(),
                Ok("common/data/data.rpf"),
                "{path}"
            );
        }
    }

    #[test]
    fn case_folds_beyond_ascii() {
        for (path, key) in [
            ("g:/\u{c4}RGER/\u{416}.meta", "\u{e4}rger/\u{436}.meta"),
            ("g:/\u{39f}\u{3a3}", "\u{3bf}\u{3c3}"),
        ] {
            assert_eq!(normalize(path).as_deref(), Ok(key));
            assert_eq!(normalize(key).as_deref(), Ok(key));
        }
    }

    #[test]
    fn clearing_keeps_ids_monotonic() {
        let mut vfs = Vfs::default();
        let first = vfs.register("a", "g:/x", "x", 0).unwrap();
        vfs.clear();
        assert!(vfs.overlay("x").is_none());
        assert!(vfs.register("a", "g:/x", "x", 0).unwrap() > first);
    }

    #[test]
    fn refuses_what_is_not_content() {
        for path in [
            "",
            "g:",
            r"g:\",
            "d:/save.dat",
            r"C:\x.dat",
            "g:/../a",
            "g:/a/b:stream",
            "g:/a\0",
            "g:/a\n",
        ] {
            assert_eq!(normalize(path), Err(Status::InvalidArg), "{path:?}");
        }
    }

    #[test]
    fn prefixes_and_dot_segments() {
        for path in [
            r"\\?\g:\common\data\data.rpf",
            r"\??\G:\common\data\data.rpf",
            r"\?\platform:\common\data\data.rpf",
            r"XG:\Common\Data\Data.rpf",
            "g:/common/x/../data/data.rpf",
            "g:/x/y/../../common/data/./data.rpf",
        ] {
            assert_eq!(
                normalize(path).as_deref(),
                Ok("common/data/data.rpf"),
                "{path}"
            );
        }
    }

    #[test]
    fn refuses_escapes_and_trimmed_names() {
        for path in [
            "..",
            "a/..",
            "g:/a/../../b",
            r"\\?\g:\..\a",
            r"\\?\C:\x.dat",
            r"\\?\\\?\g:\a",
            "g:/a./b",
            "g:/a /b",
            "g:/a/b.",
            "g:/a/b ",
            "g:/.../a",
            "g:/a:/../b",
        ] {
            assert_eq!(normalize(path), Err(Status::InvalidArg), "{path:?}");
        }
    }

    #[test]
    fn overlays_by_priority_with_provenance() {
        let mut vfs = Vfs::default();
        let stock = |_: &str| {
            Some(Resolved {
                host_path: "stock/data.rpf".into(),
                is_stock: true,
            })
        };
        assert!(vfs.resolve("g:/data.rpf", stock).unwrap().is_stock);
        vfs.register("low", "g:/data.rpf", "low/data.rpf", 1)
            .unwrap();
        let high = vfs
            .register("high", r"XG:\DATA.rpf", "high/data.rpf", 5)
            .unwrap();
        vfs.register("tie", "platform:/data.rpf", "tie/data.rpf", 5)
            .unwrap();
        assert_eq!(
            vfs.register("low", "game:/data.rpf", "again", 9),
            Err(Status::AlreadyInit)
        );
        let got = vfs.resolve("platform:/Data.rpf", stock).unwrap();
        assert_eq!(
            got,
            Resolved {
                host_path: "high/data.rpf".into(),
                is_stock: false
            }
        );
        vfs.remove(high);
        assert_eq!(
            vfs.resolve("g:/data.rpf", stock).unwrap().host_path,
            "tie/data.rpf"
        );
    }

    #[test]
    fn base_replacements_are_not_stock() {
        let vfs = Vfs::default();
        let replaced = |key: &str| {
            assert_eq!(key, "data.rpf");
            Some(Resolved {
                host_path: "replaced/data.rpf".into(),
                is_stock: false,
            })
        };
        assert!(!vfs.resolve(r"g:\data.rpf", replaced).unwrap().is_stock);
        assert_eq!(vfs.resolve("g:/none", |_| None), Err(Status::NotFound));
    }
}
