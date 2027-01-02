// SPDX-License-Identifier: GPL-3.0-or-later
//! A rule that no longer finds what it knows in a program leaves it as it is and only says so in the log: the fix is gone and nobody sees why. With the
//! game's files all of them are tried here, as NVIDIA, AMD and other cards get them.
use std::process::Command;

#[test]
#[ignore = "needs the game's folder (TEQUILA_TEST_GAME)"]
fn every_rule_finds_its_programs_on_every_card() {
    let game = std::env::var_os("TEQUILA_TEST_GAME").expect("TEQUILA_TEST_GAME");
    let ruled = larp_shader::emit::ruled();
    let only = ruled.iter().map(|h| format!("{h:016x}")).collect::<Vec<_>>().join(",");
    let check = &|card: Option<&str>| {
        let to = std::env::temp_dir().join(format!("tequila-rules-{}{}.pack", std::process::id(), card.unwrap_or_default()));
        let mut run = Command::new(env!("CARGO_BIN_EXE_make-pack"));
        run.arg(&game).arg(&to).args(["--only", &only]).args(card);
        // (As a player has it: whoever runs this may have one of them turned off.)
        for switch in ["LARP_WATER_CELLS", "LARP_TOWER_WINDOWS", "LARP_RAIN_WIDTH"] {
            run.env_remove(switch);
        }
        let out = run.output().unwrap();
        let (said, went) = (String::from_utf8_lossy(&out.stderr), String::from_utf8_lossy(&out.stdout));
        for end in ["", ".recipe", ".missing.txt"] {
            let _ = std::fs::remove_file(format!("{}{end}", to.display()));
        }
        assert!(out.status.success(), "{card:?}: {said}");
        let left: Vec<_> = said.lines().filter(|l| l.contains("RULE ")).collect();
        assert!(left.is_empty(), "{card:?}: {left:#?}");
        assert!(went.contains(&format!("{} containers", ruled.len())), "{card:?}: a program is not in this game: {went}");
        assert!(went.contains("\n0 not made"), "{card:?}: {went}");
    };
    std::thread::scope(|s| {
        for card in [None, Some("--amd"), Some("--other")] {
            s.spawn(move || check(card));
        }
    });
}
