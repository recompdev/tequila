//! `TEQUILA_USER_DIR`: the one folder for everything the engines would else write to the player's Windows folders or to the game's. The launcher sets
//! it where a host launcher (RecompLauncher) demands that a game writes only inside its own folder. Unset, empty or not absolute, it changes nothing.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

pub const USER_DIR: &str = "TEQUILA_USER_DIR";

/// `<TEQUILA_USER_DIR>\<name>`, if there is such a folder to write to. It is not made here.
pub fn folder(name: &str) -> Option<PathBuf> {
    folder_in(std::env::var_os(USER_DIR).as_deref(), name)
}

fn folder_in(value: Option<&OsStr>, name: &str) -> Option<PathBuf> {
    value.map(Path::new).filter(|dir| dir.is_absolute()).map(|dir| dir.join(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_absolute_folder_counts() {
        let of = |value: Option<&str>| folder_in(value.map(OsStr::new), "pictures");
        let dir = std::env::temp_dir();
        assert_eq!(of(dir.to_str()), Some(dir.join("pictures")));
        for nothing in [None, Some(""), Some("data"), Some(r"..\data"), Some(r".\data")] {
            assert_eq!(of(nothing), None, "{nothing:?}");
        }
    }
}
