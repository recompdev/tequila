// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! The lists of the rows, and with the game's files every row on every program of its own.

use super::super::{Asked, MOVING_LIGHT, STEADY_HALOS, SWITCH, containers_of, rows, tune};
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use tequila_ssa_decompiler::{Driver, SamplerBook, Savings, TargetProfile, engine, read, write::dxil::Writer};

/// A container that says no more than its digest.
fn named(digest: &[u8; 16]) -> Vec<u8> {
    [b"DXBC".as_slice(), digest].concat()
}

fn of(said: &[(&str, &str)]) -> Asked {
    Asked::of(|name| said.iter().find(|(n, _)| *n == name).map(|(_, v)| (*v).to_owned()))
}

#[test]
fn every_program_of_a_row_has_its_container_and_no_other_has() {
    let mut digests: Vec<_> = rows().flat_map(|(row, _)| row.programs).copied().collect();
    digests.sort_unstable();
    assert!(digests.windows(2).all(|two| two[0] != two[1]), "a program has one row");
    assert!(CONTAINERS.iter().map(|(digest, _)| *digest).eq(digests), "rising, and the same");
    for (row, _) in rows() {
        assert_eq!(containers_of(row.name).count(), row.programs.len(), "{}", row.name);
    }
}

#[test]
fn a_correction_without_its_form_is_an_error_and_an_option_leaves_the_program() {
    let empty = Build::new([1; 3]).finish();
    for (row, option) in rows() {
        for digest in row.programs {
            let mut p = empty.clone();
            let said = tune(&named(digest), &mut p, Asked::ALL);
            if option {
                assert_eq!(said, Ok(vec![]));
            } else {
                assert!(said.unwrap_err().starts_with(row.name));
            }
            assert_eq!(p, empty);
            assert_eq!(tune(&named(digest), &mut p, Asked::NONE), Ok(vec![]));
        }
    }
    let mut p = empty.clone();
    assert_eq!(tune(&named(&[0; 16]), &mut p, Asked::ALL), Ok(vec![]), "a program without a row");
    assert!(tune(b"none", &mut p, Asked::ALL).is_err());
}

#[test]
fn the_switches_take_back_what_they_name() {
    assert_eq!(of(&[]), Asked::USUAL);
    for (row, option) in rows() {
        assert_eq!(Asked::USUAL.has(row.name), !option, "{}", row.name);
    }
    for off in ["0", " OFF ", "none", "false"] {
        assert_eq!(of(&[(SWITCH, off)]), Asked::NONE, "{off}");
    }
    assert_eq!(of(&[(SWITCH, "1")]), Asked::USUAL);
    let some = of(&[(SWITCH, "-skin-tiles, -light-texels")]);
    assert!(!some.has("skin-tiles") && !some.has("light-texels") && some.has("turned-probes"));
    // What belongs together goes together.
    let lists = of(&[(SWITCH, "-probe-hits")]);
    assert!(!lists.has("probe-hits") && !lists.has("probe-rays") && lists.has("probe-depths"));
    // An option is asked for by its own name, with the corrections or without them.
    for (switch, name, other) in [(MOVING_LIGHT, "moving-light", "steady-halos"), (STEADY_HALOS, "steady-halos", "moving-light")] {
        let on = of(&[(switch, "1"), (SWITCH, "0")]);
        assert!(on.has(name) && !on.has(other) && !on.has("skin-tiles"));
        for off in ["0", "", "off", "2"] {
            assert_eq!(of(&[(switch, off)]), Asked::USUAL, "{off}");
        }
    }
}

#[test]
fn rows_that_share_a_form_of_data_are_named_together() {
    let with = |name: &str| {
        let of = rows().find(|(r, _)| r.name == name).unwrap().0.together;
        rows().filter(|(r, _)| of.is_some() && r.together == of).map(|(r, _)| r.name).collect::<Vec<_>>()
    };
    assert_eq!(with("lamp-tiles"), ["lamp-tiles", "fog-lamp-tiles"]);
    assert_eq!(with("probe-rays"), ["probe-rays", "probe-hits"]);
    assert_eq!(with("ray-records"), ["ray-records"]);
    assert!(with("skin-tiles").is_empty());
    assert_eq!((CORRECTIONS.len(), OPTIONS.len()), (13, 2));
}

/// Each row finds its form in every program it is for, what comes out is sound, and Windows' validator takes the DXIL of it for each driver.
#[test]
#[ignore = "needs the game's folder (TEQUILA_TEST_GAME) and the Windows SDK's DXIL validator"]
fn every_row_fits_the_games_programs_and_validates() {
    use larp_shader::emit::validator::Validator;
    let game = std::path::PathBuf::from(std::env::var_os("TEQUILA_TEST_GAME").expect("TEQUILA_TEST_GAME"));
    let found = std::sync::Mutex::new(Vec::new());
    larp_archive::each(&larp_archive::files(&game).unwrap(), 2, |s| {
        let digest = s.container.get(4..20).and_then(|d| <[u8; 16]>::try_from(d).ok());
        if digest.is_some_and(|d| CONTAINERS.binary_search_by(|line| line.0.cmp(&d)).is_ok()) {
            found.lock().unwrap().push(s.container.to_vec());
        }
    })
    .unwrap();
    let found = found.into_inner().unwrap();
    assert_eq!(found.len(), CONTAINERS.len(), "programs of the game");
    let (next, valid, wrong) = (AtomicUsize::new(0), AtomicUsize::new(0), std::sync::Mutex::new(Vec::new()));
    let say = |what: String| wrong.lock().unwrap().push(what);
    std::thread::scope(|s| {
        for _ in 0..3 {
            let work = || {
                let mut validator = Validator::load(Validator::default_path().as_deref()).unwrap();
                let (mut writer, samplers) = (Writer::default(), SamplerBook::default());
                while let Some(container) = found.get(next.fetch_add(1, Relaxed)) {
                    let digest: [u8; 16] = container[4..20].try_into().unwrap();
                    let line = CONTAINERS.iter().find(|line| line.0 == digest).unwrap();
                    let name = rows().find(|(row, _)| row.programs.contains(&digest)).unwrap().0.name;
                    let hash = crate::hash(container);
                    assert_eq!(&line.1, blake3::hash(container).as_bytes(), "{hash:016x}");
                    let mut p = read::program(container).unwrap_or_else(|e| panic!("{hash:016x}: {e}"));
                    improve(&mut p).unwrap();
                    match tune(container, &mut p, Asked::ALL) {
                        Ok(done) if done == [name] => {}
                        other => {
                            say(format!("{name}, {hash:016x}: {other:?}"));
                            continue;
                        }
                    }
                    if let Err(e) = check::check(&p) {
                        say(format!("{name} breaks {hash:016x}: {e}"));
                        continue;
                    }
                    for driver in [Driver::Nvidia, Driver::Amd, Driver::Intel] {
                        let card = TargetProfile::new(driver).card(Savings::of(driver)).unwrap();
                        match engine::write(&p, card, &samplers, &mut writer) {
                            Ok(mut made) => match validator.validate(&mut made.dxil) {
                                Ok(_) => _ = valid.fetch_add(1, Relaxed),
                                Err(e) => say(format!("{name}, {hash:016x} with {driver:?} is not valid: {e}")),
                            },
                            Err(e) => say(format!("{name}, {hash:016x} with {driver:?}: {e}")),
                        }
                    }
                }
            };
            std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(s, work).unwrap();
        }
    });
    let (valid, wrong) = (valid.into_inner(), wrong.into_inner().unwrap());
    eprintln!("{} programs, {valid} valid containers", found.len());
    assert!(wrong.is_empty(), "{} wrong: {:#?}", wrong.len(), &wrong[..wrong.len().min(40)]);
}
