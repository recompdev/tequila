//! One program gives one DXIL, in every process: a table that walks in an order
//! of its own there gives another one now and then, and a store of shaders is
//! then never the same twice.

use super::*;
use crate::clean::Clean;
use crate::improve::improve;
use crate::write::dxil::Writer;
use crate::write::dxil::tests::{OPTIONS, host::Engine};
use std::hash::{DefaultHasher, Hasher};
use std::process::Command;

/// What the lines of the one that prints begin with.
const LINE: &str = "made ";
/// How often it is started: two orders of a small table are one now and then.
const TIMES: usize = 4;

/// Console code with what the reader keeps in tables: loops over the lanes with
/// several ways out, arms that bring values, folds, descriptors of several ways.
fn code() -> Vec<Native> {
    let load_in = [load("s_load_dwordx4", 8, 0, 0, 4), buffer("buffer_load_dword", 2, 0, 8, OFFEN)];
    let more_in = [load_in[0].clone(), only("v_cmpx_gt_u32", 128 + 9, 0), load_in[1].clone()];
    let index = || vec![v2("v_lshlrev_b32", 1, 128 + 5, 0)];
    let two = || vec![out(), buffer_at(8, Kind::Uav, 0)];
    let store = buffer("buffer_store_dword", 2, 0, 16, OFFEN);
    let arms = vec![
        v1("v_mov_b32", 2, V),
        compare("s_cmp_eq_u32", 4, 128),
        jump("s_cbranch_scc1", 3),
        load("s_load_dwordx4", 16, 2, 0, NULL),
        jump("s_branch", 2),
        load("s_load_dwordx4", 16, 2, 32, NULL),
        store.clone(),
    ];
    let some = vec![
        load("s_load_dwordx4", 16, 2, 0, NULL),
        v1("v_mov_b32", 2, V),
        s1("s_mov_b32", 20, EXEC),
        only("v_cmpx_gt_u32", 128 + 9, 0),
        jump("s_cbranch_execz", 4),
        buffer("buffer_store_dword", 0, 0, 16, OFFEN),
        load("s_load_dwordx4", 16, 2, 32, NULL),
        s1("s_mov_b32", EXEC, 20),
        store,
    ];
    let loops = [turns(&load_in), turns(&more_in)].concat();
    vec![
        native(&writes(&[index(), turns(&load_in)].concat()), vec![out()]),
        native(&writes(&[index(), turns(&more_in)].concat()), vec![out()]),
        native(&writes(&[index(), loops].concat()), vec![out()]),
        native(&writes(&waves::folds()), vec![out()]),
        native(&arms, two()),
        native(&some, two()),
    ]
}

/// The programs of the other tests, which are data already.
fn data() -> Vec<Clean> {
    let mut all = vec![crate::groups::program(2100), crate::halves::program(true), crate::tables::program(4, 4)];
    all.extend([true, false].map(|some| crate::swizzles::program(64, 64, some)));
    all.extend([crate::queries::program(true, Some(8), false), crate::queries::behind_each_other()]);
    all
}

/// Started by the test below in a process of its own.
#[test]
#[ignore = "prints what the next one compares"]
fn prints_what_it_makes() {
    let read = code().iter().map(|n| clean(n).map_err(|why| why.to_string())).collect::<Vec<_>>();
    let mut writer = Writer::default();
    for (n, p) in read.into_iter().chain(data().into_iter().map(Ok)).enumerate() {
        let made = p.and_then(|mut p| {
            improve(&mut p).map_err(|why| why.to_string())?;
            writer.write(&p, &Engine::default(), &OPTIONS).map(|s| s.dxil).map_err(|why| why.to_string())
        });
        match made {
            Ok(dxil) => {
                let mut all = DefaultHasher::new();
                all.write(&dxil);
                println!("\n{LINE}{n}: {} bytes, {:016x}", dxil.len(), all.finish());
            }
            Err(why) => println!("\n{LINE}{n}: {why}"),
        }
    }
}

#[test]
fn one_program_is_the_same_bytes_in_every_process() {
    let name = "form_tests::again::prints_what_it_makes";
    let made = || {
        let run = Command::new(std::env::current_exe().unwrap()).args(["--exact", name, "--ignored", "--nocapture"]).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let text = String::from_utf8(run.stdout).unwrap();
        text.lines().filter(|l| l.starts_with(LINE)).map(str::to_string).collect::<Vec<_>>()
    };
    let first = made();
    assert_eq!(first.len(), code().len() + data().len());
    assert!(first.iter().all(|l| l.contains(" bytes, ")), "{first:#?}");
    for _ in 1..TIMES {
        assert_eq!(made(), first);
    }
}
