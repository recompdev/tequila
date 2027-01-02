//! What the game's manifest says about it: its number, which names the folder of its saves and of the settings beside them.

use std::path::{Path, PathBuf};

/// The settings file of the game in `title`, or of the one the configuration names. Nothing is made, and no save is touched.
pub(super) fn settings_path(config: &larp_core::Config, title: Option<&Path>) -> PathBuf {
    let folder = title.filter(|folder| folder.is_dir()).or(config.game_dir.as_deref());
    let manifest = folder.and_then(|folder| std::fs::read_to_string(folder.join("MicrosoftGame.config")).ok()).unwrap_or_default();
    config.data_dir.join(format!("{:08X}", title_id(&manifest))).join("settings.ini")
}

/// `Game/TitleId` of a `MicrosoftGame.config`; 0 where it has none.
fn title_id(manifest: &str) -> u32 {
    element(manifest, "Game/TitleId").and_then(|id| u32::from_str_radix(&id, 16).ok()).unwrap_or(0)
}

/// The text of the first element of that path from the root, up to its first child. Comments, CDATA sections, declarations and attributes are skipped.
/// (From Classic's `larp-hle`, `runtime.rs`.)
fn element(text: &str, wanted: &str) -> Option<String> {
    let mut path: Vec<&str> = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('<') {
        rest = &rest[open..];
        let end = if rest.starts_with("<!--") {
            rest.find("-->").map(|e| e + 3)
        } else if rest.starts_with("<![CDATA[") {
            rest.find("]]>").map(|e| e + 3)
        } else {
            rest.find('>').map(|e| e + 1)
        }?;
        let tag = &rest[1..end - 1];
        rest = &rest[end..];
        if tag.starts_with(['!', '?']) {
            continue;
        }
        if let Some(name) = tag.strip_prefix('/') {
            if let Some(at) = path.iter().rposition(|n| *n == name.trim()) {
                path.truncate(at);
            }
            continue;
        }
        path.push(tag.trim_end_matches('/').split_whitespace().next().unwrap_or(""));
        if path.join("/") == wanted {
            return Some(rest[..rest.find('<').unwrap_or(rest.len())].trim().to_owned());
        }
        if tag.ends_with('/') {
            path.pop();
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::super::tests::Scratch;
    use super::*;

    const MANIFEST: &str = "<?xml version=\"1.0\"?>\n<!-- <Game><TitleId>1</TitleId></Game> -->\n<Game configVersion=\"1\">\n  <Identity Name=\"x\"/>\n  \
        <Other><TitleId>2</TitleId></Other>\n  <TitleId> 7952987A </TitleId>\n</Game>";

    #[test]
    fn the_games_number_comes_from_its_manifest() {
        assert_eq!(title_id(MANIFEST), 0x7952_987A);
        assert_eq!([title_id(""), title_id("<Game><TitleId>zz</TitleId></Game>"), title_id("<Game><TitleId"), title_id("<Game><TitleId/></Game>")], [0; 4]);
    }

    /// The same place as Classic had, so that nobody's settings and saves are left behind.
    #[test]
    fn the_settings_lie_where_they_did() {
        let at = Scratch::new("title");
        let (game, other) = (at.0.join("game"), at.0.join("other"));
        for (folder, text) in [(&game, MANIFEST), (&other, "<Game><TitleId>12</TitleId></Game>")] {
            std::fs::create_dir_all(folder).unwrap();
            std::fs::write(folder.join("MicrosoftGame.config"), text).unwrap();
        }
        let config = larp_core::Config { game_dir: Some(other), cache_dir: at.0.join("cache"), data_dir: at.0.join("data") };
        let of = |number: &str| at.0.join("data").join(number).join("settings.ini");
        assert_eq!(settings_path(&config, Some(&game)), of("7952987A"));
        assert_eq!(settings_path(&config, Some(&at.0.join("none"))), of("00000012"));
        assert_eq!(settings_path(&config, None), of("00000012"));
        assert_eq!(settings_path(&larp_core::Config { game_dir: None, ..config }, None), of("00000000"));
    }
}
