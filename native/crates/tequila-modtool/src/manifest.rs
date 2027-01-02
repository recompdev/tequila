//! `tequila.mod.json`, schema 2. The rules are those of the shared `larp_modman::manifest` crate. This adds only advice.

use std::io::Read as _;
use std::path::Path;

use larp_modman::manifest::{MANIFEST_FILE, MAX_MANIFEST, ManifestV2, parse_manifest_json};

use crate::json::{self, Value, obj, strings};

#[derive(Debug, Default)]
pub struct Checked {
    /// `None` if the manifest was refused.
    pub manifest: Option<ManifestV2>,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

impl Checked {
    pub fn to_json(&self) -> Value {
        obj([
            ("valid", Value::Bool(self.errors.is_empty())),
            ("errors", strings(&self.errors)),
            ("warnings", strings(&self.warnings)),
        ])
    }
}

/// A manifest's text: at most [`MAX_MANIFEST`] bytes (256 KiB), and UTF-8 throughout.
pub fn read_text(path: &Path) -> Result<String, String> {
    let mut data = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(MAX_MANIFEST as u64 + 1).read_to_end(&mut data))
        .map_err(|why| format!("cannot read {}: {why}", path.display()))?;
    decode(data)
}

/// [`read_text`] of bytes already read.
pub fn decode(data: Vec<u8>) -> Result<String, String> {
    if data.len() > MAX_MANIFEST {
        return Err(format!("the manifest is larger than {MAX_MANIFEST} bytes"));
    }
    String::from_utf8(data).map_err(|_| "the manifest is not UTF-8".to_owned())
}

/// Whether a `.json` file of this name and text is a manifest: by its name, or because it says which schema it is.
pub fn claims(name: &str, text: &str) -> bool {
    name.to_ascii_lowercase().ends_with(MANIFEST_FILE)
        || json::parse(text.trim_start_matches('\u{feff}')).is_ok_and(|v| v.get("schema").is_some())
}

pub fn check_text(text: &str) -> Checked {
    let manifest = match parse_manifest_json(text) {
        Ok(manifest) => manifest,
        Err(why) => {
            return Checked {
                errors: vec![why],
                ..Default::default()
            };
        }
    };
    let mut warnings = Vec::new();
    if manifest.version.is_empty() {
        warnings.push("no `version`".to_owned());
    }
    if manifest.game_images.is_empty() {
        warnings
            .push("no `game.images`: the mod does not say which game build it supports".to_owned());
    }
    if !manifest.hooks_declared && manifest.files.iter().any(|f| f.role.is_code()) {
        warnings.push("no `hooks`: overlaps with other mods cannot be checked".to_owned());
    }
    Checked {
        manifest: Some(manifest),
        errors: Vec::new(),
        warnings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"{
        "schema": 2, "id": "example", "version": "1.0.0", "engines": ["native"],
        "game": { "images": ["0000000000000000000000000000000000000000000000000000000000000000"] },
        "files": [{ "path": "example.asi", "role": "native-mod" }],
        "requires": ["host"], "conflicts": ["old"], "provides": ["menu"], "hooks": [], "keys": ["F5"]
    }"#;

    #[test]
    fn accepts_a_full_manifest() {
        let checked = check_text(GOOD);
        assert_eq!(checked.errors, Vec::<String>::new());
        assert_eq!(checked.warnings, Vec::<String>::new());
        assert_eq!(checked.manifest.unwrap().requires[0].id, "host");
    }

    #[test]
    fn refuses_what_tequila_refuses() {
        let cases = [
            ("\"schema\": 2", "\"schema\": 1"),
            ("\"id\": \"example\"", "\"id\": \"a b\""),
            ("[\"native\"]", "[\"console\"]"),
            ("[\"native\"]", "[]"),
            ("example.asi", "../example.asi"),
            ("native-mod", "no-such-role"),
            ("[\"old\"]", "[\"example\"]"),
            ("\"keys\"", "\"unknown\""),
        ];
        for (from, to) in cases {
            let checked = check_text(&GOOD.replacen(from, to, 1));
            assert!(
                !checked.errors.is_empty() && checked.manifest.is_none(),
                "{to}"
            );
        }
        assert!(!check_text("{").errors.is_empty());
    }

    #[test]
    fn reading_is_bounded_and_strict() {
        assert!(decode(vec![b' '; MAX_MANIFEST + 1]).is_err());
        assert!(decode(vec![0xff]).is_err());
        assert_eq!(decode(b"{}".to_vec()).as_deref(), Ok("{}"));
        assert!(claims("Tequila.Mod.json", ""));
        assert!(claims("other.json", "{\"schema\": 2}"));
        assert!(!claims("preset.json", "{}"));
    }
}
