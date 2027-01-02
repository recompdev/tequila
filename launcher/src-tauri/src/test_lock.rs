//! The password of a closed test. Only a build made with `TEQUILA_TEST_LOCK` (`build-release.ps1 -TestPasswordFile`) asks for it, and only to
//! start the game: settings, and the way back to another version, stay open. It keeps out who came upon a test build, not who takes it apart.

use std::{fs, path::Path};

use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};

/// Before the key in the program, where the build script looks for it: no release may carry one unasked.
const MARK: &str = "tequila-test-lock:";
const BUILT_WITH: &str = env!("TEQUILA_TEST_LOCK_MARK");
/// What was entered, as its key: another build's password is asked for again.
const FILE: &str = "test-unlock";
/// So that words cannot be tried quickly on the key in the program. (`Get-TestKey` in build-release.ps1 does the same.)
const ROUNDS: u32 = 100_000;

pub const CLOSED: &str = "This is a closed test. Open the launcher, press Play and enter the password";

/// The key this launcher was built with. None: it is no test, and nothing is asked.
fn key() -> Option<&'static str> {
    std::hint::black_box(BUILT_WITH).strip_prefix(MARK).filter(|key| !key.is_empty())
}

fn key_of(password: &str) -> String {
    let mut hash = Sha256::digest(format!("tequila-test:{}", password.trim()));
    for _ in 0..ROUNDS {
        hash = Sha256::digest(hash);
    }
    format!("{hash:x}")
}

fn is_open(base: &Path, key: Option<&str>) -> bool {
    key.is_none_or(|key| fs::read_to_string(base.join(FILE)).is_ok_and(|known| known.trim() == key))
}

fn open(base: &Path, key: Option<&str>, password: &str) -> Result<bool> {
    let Some(key) = key else { return Ok(true) };
    if key_of(password) != key {
        return Ok(false);
    }
    fs::create_dir_all(base)
        .and_then(|()| fs::write(base.join(FILE), key))
        .context("The password is right, but it could not be saved")?;
    Ok(true)
}

/// Whether the game may not start before the password is entered.
pub fn locked(base: &Path) -> bool {
    !is_open(base, key())
}

/// Enters the password. False: it is another one.
pub fn unlock(base: &Path, password: &str) -> Result<bool> {
    open(base, key(), password)
}

pub fn ensure_open(base: &Path) -> Result<()> {
    ensure!(!locked(base), CLOSED);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_right_password_opens_a_test_and_it_is_kept() {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().join("not there yet");
        let key = key_of("Coconut 42");
        let key = Some(key.as_str());
        assert!(!is_open(&base, key));
        for wrong in ["", " ", "coconut 42", "Coconut 42!", key.unwrap()] {
            assert!(!open(&base, key, wrong).unwrap(), "{wrong:?}");
            assert!(!is_open(&base, key), "{wrong:?}");
        }
        // (Copied from a message, with what stood around it.)
        assert!(open(&base, key, " Coconut 42\r\n").unwrap());
        assert!(is_open(&base, key));
        // The next test has another password.
        assert!(!is_open(&base, Some(&key_of("Mango 43"))));
    }

    #[test]
    fn a_build_without_a_password_asks_for_nothing() {
        let temp = tempfile::tempdir().unwrap();
        assert!(is_open(temp.path(), None));
        assert!(open(temp.path(), None, "").unwrap());
        assert!(!temp.path().join(FILE).exists());
        // Test builds of ours are made without one.
        assert!(key().is_none() && ensure_open(temp.path()).is_ok());
    }

    /// The build script makes the key by itself: both have to agree, or a test could never be opened.
    #[test]
    fn the_build_script_makes_the_same_key() {
        let script = include_str!("../../../scripts/build-release.ps1");
        assert!(script.contains(&format!("-lt {ROUNDS}; ")) && script.contains(MARK) && script.contains("tequila-test:"));
        assert_eq!(key_of("Coconut 42"), "a96ea57887eb262494cc07bcb018876b2ee287660221d15e075189d211ed183f");
    }
}
