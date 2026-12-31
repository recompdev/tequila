//! Pairs of the player's own game in their packed form ([`super::PACKED`]).
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use larp_shader::emit::validator::Validator;

use super::handed::declared;
use super::*;

/// The validator inside the newest compiler of the Windows SDK.
fn validator() -> Validator {
    let path = Validator::default_path().or_else(|| {
        let kits = std::fs::read_dir(r"C:\Program Files (x86)\Windows Kits\10\bin").ok()?;
        kits.flatten().map(|v| v.path().join(r"x64\dxcompiler.dll")).filter(|p| p.is_file()).max()
    });
    Validator::load(path.as_deref()).expect("the Windows SDK")
}

/// `TEQUILA_TEST_GAME`: the folder of the game. `TEQUILA_TEST_EVERY`: every so manieth group of programs that fit each other (all with 1).
#[test]
#[ignore = "reads the player's own game"]
fn packed_pairs_of_the_game_are_valid_and_fit() {
    let game = PathBuf::from(std::env::var_os("TEQUILA_TEST_GAME").expect("TEQUILA_TEST_GAME"));
    let every = std::env::var("TEQUILA_TEST_EVERY").ok().and_then(|n| n.parse().ok()).unwrap_or(40);
    let card = Card { nvidia: true, lanes: 32, half: true, ..Card::default() };
    set_card(card);
    let all = of_game(&game, 8).unwrap();
    let tight = Tight::of(all.iter().map(|c| &c.1[..]), card);
    // By what goes from one to the other: any two of a group fit.
    let mut groups = BTreeMap::<_, Vec<&(u64, Vec<u8>)>>::new();
    for one in &all {
        let Some(outputs) = handed::stage(&one.1) else { continue };
        if tight.has(&one.1, if outputs { Stage::Mesh } else { Stage::Pixel }) {
            groups.entry(declared(&one.1, outputs).unwrap()).or_default().push(one);
        }
    }
    let tested: Vec<_> = groups.values().step_by(every).collect();
    println!("{} programs, {} of them in {} groups to pack, {} groups looked at", all.len(), groups.values().map(Vec::len).sum::<usize>(), groups.len(), tested.len());
    let (next, counts, wrong) = (AtomicUsize::new(0), [const { AtomicUsize::new(0) }; 3], Mutex::new(Vec::new()));
    std::thread::scope(|s| {
        for _ in 0..8 {
            let run = || {
                let mut validator = validator();
                while let Some(group) = tested.get(next.fetch_add(1, Relaxed)) {
                    let (mut handed, mut taken) = (Vec::new(), Vec::new());
                    for (hash, container) in group.iter() {
                        let made: Vec<Made> = program(*hash, container, &tight).into_iter().flatten().collect();
                        let of = |stage: Stage, form: u8| made.iter().find(|m| m.stage == stage && m.form == form);
                        let stage = if handed::stage(container) == Some(true) { Stage::Mesh } else { Stage::Pixel };
                        let (Some(usual), Some(packed)) = (of(stage, USUAL), of(stage, PACKED)) else {
                            counts[1].fetch_add(1, Relaxed);
                            continue;
                        };
                        counts[0].fetch_add(1, Relaxed);
                        if let Err(why) = validator.validate(&mut packed.code.clone()) {
                            wrong.lock().unwrap().push(format!("{hash:016x}: {why}"));
                        }
                        let room = |code: &[u8]| declared(code, stage == Stage::Mesh).unwrap().iter().map(|v| v.2.count_ones()).sum::<u32>();
                        if stage == Stage::Mesh && room(&packed.code) >= room(&usual.code) {
                            counts[2].fetch_add(1, Relaxed);
                        }
                        let values = declared(&packed.code, stage == Stage::Mesh).unwrap();
                        if stage == Stage::Mesh { &mut handed } else { &mut taken }.push((*hash, values));
                    }
                    for (pixel, values) in &taken {
                        for (mesh, all) in &handed {
                            // (Behind a mesh program a value may lie in other columns, but has as many: `misfit` in the renderer's `values.rs`.)
                            let there = |v: &&(String, u32, u8)| v.0.to_ascii_lowercase().starts_with("sv_") || all.iter().any(|a| (&a.0, a.1, a.2.count_ones()) == (&v.0, v.1, v.2.count_ones()));
                            if let Some(missing) = values.iter().find(|v| !there(v)) {
                                wrong.lock().unwrap().push(format!("{mesh:016x} does not hand on {missing:?} of {pixel:016x}"));
                            }
                        }
                    }
                }
            };
            std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(s, run).unwrap();
        }
    });
    let [packed, without, no_smaller] = counts.each_ref().map(|n| n.load(Relaxed));
    println!("{packed} packed, {without} have no packed form, {no_smaller} mesh programs hand on no less");
    let wrong = wrong.into_inner().unwrap();
    wrong.iter().take(12).for_each(|w| println!("wrong: {}", w.chars().take(300).collect::<String>()));
    assert!(wrong.is_empty(), "{} wrong", wrong.len());
    assert!(packed > 4 * without, "{packed} packed, {without} not");
}
