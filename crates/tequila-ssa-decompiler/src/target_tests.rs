#[allow(
    dead_code,
    reason = "shared with the tests of what is done by a digest"
)]
#[path = "../tests/common/empty.rs"]
mod empty;

use super::*;
use crate::build::{Build, bytes, whole};
use crate::clean::{Border, Bound, Class, Clean, Filter, Fold, Input, Op, Shape, Test, Ty, Wrap};
use crate::engine::Kind;

const DRIVERS: [Driver; 5] = [
    Driver::Amd,
    Driver::Radv,
    Driver::Nvidia,
    Driver::Intel,
    Driver::Other,
];
const DEVICE: WaveWidth = WaveWidth::Range {
    least: 32,
    most: 64,
};

/// The last step of the way in, for a program that no container has.
fn write(p: &Clean, target: TargetProfile) -> Result<EmittedDxil, DecompileError> {
    let card = target.card(target.savings())?;
    Ok(engine::write(
        p,
        card,
        &SamplerBook::default(),
        &mut Writer::default(),
    )?)
}

#[test]
fn a_container_is_written_for_every_target_of_one_build() {
    let container = empty::empty_compute([7; 16]);
    for driver in DRIVERS {
        for waves in [WaveWidth::Wave32, WaveWidth::Wave64, DEVICE] {
            let target = TargetProfile::new(driver).with_waves(waves);
            for savings in [Savings::NONE, target.savings(), Savings::ALL] {
                let made = decompile_and_emit(&container, &target, savings).unwrap();
                assert_eq!(made.kind, Kind::Compute, "{target:?}");
                assert!(made.dxil.starts_with(b"DXBC"), "{target:?}");
                assert_eq!(decompile_and_emit(&container, &target, savings), Ok(made));
            }
        }
    }
}

/// Every cut and every wrong byte of it is an answer, not a stop of the host.
#[test]
fn a_damaged_container_is_an_error_or_a_program() {
    let whole = empty::empty_compute([7; 16]);
    let target = TargetProfile::new(Driver::Nvidia);
    let go = |bytes: &[u8]| decompile_and_emit(bytes, &target, target.savings());
    for len in 0..whole.len() {
        let why = go(&whole[..len]).unwrap_err();
        assert!(
            matches!(why, DecompileError::Stopped(_)),
            "{len} bytes: {why}"
        );
    }
    for at in 0..whole.len() {
        let mut bytes = whole.clone();
        bytes[at] ^= 0xFF;
        if let Err(why) = go(&bytes) {
            assert!(
                matches!(why, DecompileError::Stopped(_)),
                "byte {at:#x}: {why}"
            );
        }
    }
    assert_eq!(
        go(b"no container").unwrap_err().name(),
        "shader-read-container"
    );
}

#[test]
fn the_driver_is_a_choice_of_the_call() {
    let p = crate::groups::program(1024);
    let of = |driver| {
        write(&p, TargetProfile::new(driver).with_waves(DEVICE))
            .unwrap()
            .dxil
    };
    assert_ne!(of(Driver::Amd), of(Driver::Nvidia));
    assert_eq!(of(Driver::Nvidia), of(Driver::Nvidia));
}

/// The least and the most lanes that the container names to the driver.
fn named(made: &EmittedDxil) -> [u8; 2] {
    let at = made.dxil.windows(4).position(|w| w == b"PSV0").unwrap();
    // Behind the part's head, the size of the record and the words of the stage.
    [made.dxil[at + 28], made.dxil[at + 32]]
}

#[test]
fn the_width_of_the_waves_is_a_choice_of_the_call() {
    let mut b = Build::new([256, 1, 1]);
    let out = b.resource(Class::Write, Shape::Bytes, Bound::Root { slot: 0 });
    let n = b.input(Input::GroupIndex, Ty::U32);
    let four = b.u32(4);
    let own = b.make(Op::IntMul, Ty::U32, &[n, four]);
    let lane = b.make(Op::LaneIndex, Ty::U32, &[]);
    b.store(whole(out), bytes(own, 0), lane);
    let mut p = b.finish();
    for driver in DRIVERS {
        let of = |p: &Clean, waves| write(p, TargetProfile::new(driver).with_waves(waves));
        p.wave = 64;
        for waves in [WaveWidth::Wave64, DEVICE] {
            assert_eq!(named(&of(&p, waves).unwrap()), [64, 64], "{driver:?}");
        }
        // Each lane of the card does the work of two.
        assert_eq!(
            named(&of(&p, WaveWidth::Wave32).unwrap()),
            [32, 32],
            "{driver:?}"
        );
        p.wave = 32;
        for waves in [WaveWidth::Wave32, DEVICE] {
            assert_eq!(named(&of(&p, waves).unwrap()), [32, 32], "{driver:?}");
        }
        // Nothing splits a wave of 64: it is refused, never written wrong.
        let why = of(&p, WaveWidth::Wave64).unwrap_err();
        assert_eq!(why.name(), "shader-write-unsupported", "{driver:?}");
    }
}

#[test]
fn waves_no_card_has_are_refused() {
    for (least, most) in [(0, 32), (2, 32), (64, 32), (24, 32), (32, 48)] {
        let target = TargetProfile::new(Driver::Other).with_waves(WaveWidth::Range { least, most });
        let why = decompile_and_emit(&[], &target, Savings::NONE).unwrap_err();
        assert_eq!(why, DecompileError::Waves { least, most });
        assert_eq!(why.name(), "shader-target-waves");
    }
    assert!(
        WaveWidth::Range {
            least: 4,
            most: 128
        }
        .valid()
    );
}

#[test]
fn a_vendor_is_known_by_its_number() {
    let of = |vendor, mesa| TargetProfile::for_vendor(vendor, mesa).driver;
    assert_eq!(
        [of(0x1002, false), of(0x1002, true)],
        [Driver::Amd, Driver::Radv]
    );
    assert_eq!([of(0x10DE, false), of(0x10DE, true)], [Driver::Nvidia; 2]);
    assert_eq!(
        [of(0x8086, false), of(0x1414, false)],
        [Driver::Intel, Driver::Other]
    );
}

#[test]
fn a_sampler_keeps_its_slot_and_the_book_ends_with_the_heap() {
    let book = SamplerBook::default();
    let sampler = |n: u32| crate::clean::Sampler {
        min: Filter::Point,
        mag: Filter::Point,
        mip: Filter::Point,
        anisotropy: 1,
        wrap: [Wrap::Clamp; 3],
        least_lod: 0,
        most_lod: n as u16,
        lod_bias: 0,
        fold: Fold::Average,
        test: Test::Never,
        border: Border::TransparentBlack,
        rounds: false,
    };
    let room = layout::SAMPLERS - layout::TITLE_SAMPLERS;
    for n in 0..room {
        assert_eq!(
            book.slot(&sampler(n), false),
            Ok(layout::TITLE_SAMPLERS + n)
        );
    }
    assert_eq!(
        book.slot(&sampler(3), false),
        Ok(layout::TITLE_SAMPLERS + 3)
    );
    assert!(book.slot(&sampler(3), true).is_err());
    assert!(book.slot(&sampler(room), false).is_err());
}
