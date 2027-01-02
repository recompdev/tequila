// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! From a clean program to a container the D3D12 runtime takes.
#![cfg(windows)]

#[allow(dead_code, reason = "shared with the unit tests")]
#[path = "common/build.rs"]
mod build;
#[allow(dead_code, reason = "shared with the tests that run it")]
#[path = "common/groups.rs"]
mod groups;
#[allow(dead_code, reason = "shared with the tests that run it")]
#[path = "common/halves.rs"]
mod halves;
#[path = "common/host.rs"]
mod host;
#[path = "common/long.rs"]
mod long;
#[path = "common/ops.rs"]
mod ops;
#[path = "common/pictures.rs"]
mod pictures;
#[allow(dead_code, reason = "shared with the tests that draw")]
#[path = "common/stages.rs"]
mod stages;
#[allow(dead_code, reason = "shared with the tests that run it")]
#[path = "common/queries.rs"]
mod queries;
#[path = "common/swizzles.rs"]
mod swizzles;
#[path = "common/tables.rs"]
mod tables;
#[path = "common/validator.rs"]
mod validator;
#[path = "common/waves.rs"]
mod waves;

use tequila_ssa_decompiler::clean::{Bound, Clean, Join, Op, Semantic, Stmt, Ty, check, text};
use tequila_ssa_decompiler::savings::Savings;
use tequila_ssa_decompiler::write::dxil::Writer;

fn dxil(p: &Clean) -> Vec<u8> {
    Writer::default().write(p, &host::Engine::default().with_samplers(p), &host::OPTIONS).unwrap().dxil
}

#[test]
fn the_programs_of_the_host_are_valid() {
    use tequila_ssa_decompiler::engine::{Card, Driver, masked_nothing, rectangle_list};
    let mut writer = Writer::default();
    for driver in [Driver::Amd, Driver::Other] {
        let card = Card { driver, lanes: (32, 64), fused_by_name: false, last_view: None, points_cut: false, savings: Savings::ALL };
        let pixel = dxil(&stages::inputs());
        for behind in [None, Some(&pixel[..])] {
            let whole = rectangle_list(&dxil(&stages::vertex()), behind, card, &mut writer).unwrap();
            assert_eq!(validator::validate(&whole), Ok(()));
        }
        assert_eq!(validator::validate(&masked_nothing(3, card, &mut writer).unwrap()), Ok(()));
    }
}

#[test]
fn the_first_program_is_valid() {
    let program = build::sums();
    let mut writer = Writer::default();
    for starts_on_16 in [true, false] {
        let host = host::Engine { starts_on_16, ..Default::default() };
        let shader = writer.write(&program, &host, &host::OPTIONS).unwrap();
        assert_eq!(validator::validate(&shader.dxil), Ok(()));
    }
}

#[test]
fn atomics_of_64_bits_on_a_texel_are_valid() {
    let p = long::atomics();
    assert_eq!(check::check(&p), Ok(()));
    assert_eq!(validator::validate(&dxil(&p)), Ok(()));
}

#[test]
fn the_size_of_a_view_and_a_named_wave_are_valid() {
    let mut p = build::walk(true, Bound::Heap);
    assert_eq!(validator::validate(&dxil(&p)), Ok(()));
    p.wave = 32;
    assert_eq!(validator::validate(&dxil(&p)), Ok(()));
}

/// Joins of a few kinds that only the arm not taken sets, read by a select.
#[test]
fn a_join_no_way_here_sets_is_valid() {
    let (mut b, out, list) = build::begin();
    let word = b.load(build::whole(list), build::bytes(None, 0), Ty::U32);
    let (zero, one, half) = (b.u32(0), b.u32(1), b.f32(0.5));
    let when = b.less(word, one);
    for unset in [zero, half, when] {
        let ty = b.p.ty(unset);
        b.p.joins.push(ty);
        let join = Join(b.p.joins.len() as u32 - 1);
        b.choose(
            when,
            |b| b.line(Stmt::Set(join, unset)),
            |b| {
                let held = b.read(join);
                let kept = b.make(Op::Select, ty, &[when, held, unset]);
                let kept = if ty == Ty::BOOL { b.make(Op::Select, Ty::U32, &[kept, one, zero]) } else { kept };
                b.store(build::whole(out), build::bytes(None, 0), kept);
            },
        );
    }
    assert_eq!(validator::validate(&dxil(&b.finish())), Ok(()));
}

#[test]
fn every_operation_is_valid() {
    for cases in [ops::WHOLE, ops::DIVISIONS, ops::QUESTIONS, ops::FLOATS, ops::CONVERSIONS] {
        assert_eq!(validator::validate(&dxil(&ops::program(cases, 64))), Ok(()));
    }
}

#[test]
fn group_memory_is_valid() {
    for group_bytes in [2100, 1024] {
        assert_eq!(validator::validate(&dxil(&groups::program(group_bytes))), Ok(()));
    }
}

#[test]
fn memory_in_halves_is_valid() {
    for words in [false, true] {
        assert_eq!(validator::validate(&dxil(&halves::program(words))), Ok(()));
    }
}

#[test]
fn a_read_of_another_lane_is_valid() {
    for wave in [32, 64] {
        for some in [false, true] {
            assert_eq!(validator::validate(&dxil(&swizzles::program(64, wave, some))), Ok(()));
        }
    }
}

#[test]
fn a_question_about_the_wave_is_valid() {
    for wave in [32, 64] {
        assert_eq!(validator::validate(&dxil(&waves::program(64, wave, true))), Ok(()));
    }
}

/// The cases kept as text: programs of our own, never the title's.
#[test]
fn every_kept_case_is_valid() {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/cases");
    let mut count = 0;
    for file in std::fs::read_dir(folder).unwrap() {
        let path = file.unwrap().path();
        let p = text::parse(&std::fs::read_to_string(&path).unwrap()).unwrap_or_else(|why| panic!("{}: {why}", path.display()));
        check::check(&p).unwrap_or_else(|why| panic!("{}: {why:?}", path.display()));
        assert_eq!(validator::validate(&dxil(&p)), Ok(()), "{}", path.display());
        count += 1;
    }
    assert!(count > 0);
}

#[test]
fn an_array_of_the_program_is_valid() {
    for (rows, words) in tables::SIZES {
        assert_eq!(validator::validate(&dxil(&tables::program(rows, words))), Ok(()), "{rows} of {words}");
    }
}

#[test]
fn a_ray_query_is_valid() {
    for chosen in [false, true] {
        for limit in [None, Some(3)] {
            for points in [false, true] {
                assert_eq!(validator::validate(&dxil(&queries::program(chosen, limit, points))), Ok(()));
            }
        }
    }
}

#[test]
fn every_stage_is_valid() {
    let depths = [Semantic::Depth, Semantic::DepthGreaterEqual, Semantic::DepthLessEqual].map(stages::depth);
    let front = [stages::vertex(), stages::mesh(), stages::geometry()];
    let pixels = [stages::inputs(), stages::killed(), stages::corners(), stages::turns()];
    let rare = stages::rare();
    let mut wrong = Vec::new();
    for (n, p) in front.iter().chain(&pixels).chain(&depths).chain(&rare).enumerate() {
        if let Err(why) = validator::validate(&dxil(p)) {
            wrong.push(format!("{n}: {why}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn textures_samplers_and_typed_buffers_are_valid() {
    let mut wrong = Vec::new();
    for (name, p) in pictures::judged().into_iter().chain(pictures::valid()) {
        if let Err(why) = validator::validate(&dxil(&p)) {
            wrong.push(format!("{name}: {why}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn the_validator_refuses_a_spoilt_container() {
    let mut dxil = dxil(&build::sums());
    // The number of threads the pipeline data names is no longer the program's.
    let part = dxil.windows(4).position(|w| w == b"PSV0").unwrap() + 8;
    dxil[part + 4 + 36] ^= 1;
    assert!(validator::validate(&dxil).is_err());
}
