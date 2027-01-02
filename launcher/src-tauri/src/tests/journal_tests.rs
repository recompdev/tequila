//! What the journal's choices become when the game starts (a part of the tests of `process.rs`).
use super::*;

#[test]
fn what_a_press_saves_yields_to_the_debug_tab() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::write(root.join(GAME_EXE), b"exe").unwrap();
    let mut config = Config {
        paths: config::Paths {
            game_dir: root.to_path_buf(),
            larp_exe: root.join("tequila.exe"),
            data_dir: root.join("data"),
            cache_dir: root.join("cache"),
            ..Default::default()
        },
        ..Default::default()
    };
    config.launch.journal.level = 5;
    config.launch.debug_vars = "TEQUILA_JOURNAL_FRAMES=100".into();
    assert!(debug_vars(&config.launch.debug_vars).problems.is_empty());
    let child = prepare_command(&config, root, Kind::Play).unwrap();
    let value = |name: &str| child.get_envs().find(|(key, _)| *key == name).and_then(|(_, value)| value.map(|v| v.to_string_lossy().into_owned()));
    assert_eq!(crate::journal::AT_A_PRESS.map(value), [Some("10".into()), Some("100".into()), None]);
}
