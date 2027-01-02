// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
use super::super::light_texels;
use super::{buffer, improved};
use crate::corrections::build::{Build, bytes};
use crate::corrections::run::{Memory, run};
use tequila_ssa_decompiler::clean::*;

const FIRST: u32 = 16 * 16 * 12;
/// The bytes of what is stored in front of the rows' starts.
const STARTS: u32 = 32 * 32 * 12 + 32 * 4;

/// A group reads a square of texels, `size` a side, into group memory, a row 16
/// texels behind the one before, and each thread a number behind the 256th.
/// Then it stores the texels, 32 a row, the numbers, and for each row the texel
/// it starts at, which the addresses in group memory are made of as well.
/// `shift`: the rows are `1 << shift` apart.
fn gather(shift: u32) -> Clean {
    let mut b = Build::new([32, 1, 1]);
    let constants = buffer(&mut b, Class::Constants);
    let texels = buffer(&mut b, Class::Read);
    let to = buffer(&mut b, Class::Write);
    let u = Ty::U32;
    let size = b.load(constants, bytes(None, 0), u);
    let x = b.input(Input::ThreadInGroup(0), u);
    let [two, three, five, shift, first, hundred] = [2, 3, 5, shift, FIRST, 100].map(|n| b.u32(n));
    let twelve = |b: &mut Build, n| {
        let [four, eight] = [two, three].map(|by| b.make(Op::ShiftLeft, u, &[n, by]));
        b.make(Op::IntAdd, u, &[four, eight])
    };
    // The texel's place in the square, and in group memory.
    let places = |b: &mut Build, y: u32| {
        let y = b.u32(y);
        let rows = [five, shift].map(|by| b.make(Op::ShiftLeft, u, &[y, by]));
        let [all, held] = rows.map(|row| {
            let n = b.make(Op::IntAdd, u, &[x, row]);
            twelve(b, n)
        });
        let far = b.make(Op::UnsignedMax, u, &[x, y]);
        (b.less(far, size), all, held, rows[1])
    };
    for y in 0..32 {
        let (there, all, held, start) = places(&mut b, y);
        let copy = |b: &mut Build| {
            for at in [0, 4, 8] {
                let word = b.load(texels, bytes(all, at), u);
                b.store(None, bytes(held, at), word);
            }
        };
        b.choose(there, copy, |_| {});
        b.store(to, bytes(None, STARTS + 4 * y), start);
    }
    let number = b.make(Op::ShiftLeft, u, &[x, two]);
    let sum = b.make(Op::IntAdd, u, &[number, first]);
    let own = b.make(Op::IntAdd, u, &[x, hundred]);
    b.store(None, bytes(sum, 0), own);
    b.effect(Op::GroupBarrier { meets: true });
    for y in 0..32 {
        let (there, all, held, _) = places(&mut b, y);
        let copy = |b: &mut Build| {
            for at in [0, 4, 8] {
                let word = b.load(None, bytes(held, at), u);
                b.store(to, bytes(all, at), word);
            }
        };
        b.choose(there, copy, |_| {});
    }
    let own = b.load(None, bytes(sum, 0), u);
    b.store(to, bytes(number, 32 * 32 * 12), own);
    b.p.group_bytes = FIRST + 2048;
    improved(b)
}

#[test]
fn a_probe_of_the_light_cache_has_all_its_texels() {
    let texels: Vec<u32> = (1000..1000 + 32 * 32 * 3).collect();
    let stored = |p: &Clean, size: u32| {
        let mut memory = Memory { buffers: vec![vec![size], texels.clone(), vec![0; 32 * 32 * 3 + 64]], ..Default::default() };
        run(p, [1; 3], &mut memory).unwrap();
        memory.buffers.remove(2)
    };
    let want = |size: usize| {
        let there = |n: usize| n / 3 / 32 < size && n / 3 % 32 < size;
        let square = texels.iter().enumerate().map(|(n, &t)| if there(n) { t } else { 0 });
        square.chain(100..132).chain((0..32).map(|y| 16 * y)).collect::<Vec<_>>()
    };
    let title = gather(4);
    let mut p = title.clone();
    assert!(light_texels::repair(&mut p));
    check::check(&p).unwrap();
    assert_eq!(p.group_bytes, 32 * 32 * 12 + 2048);
    assert_eq!([stored(&title, 16), stored(&p, 16)], [want(16), want(16)]);
    // One more a side, and the rows meet in the title's table.
    assert_ne!(stored(&title, 17), want(17));
    assert_eq!([stored(&p, 17), stored(&p, 32)], [want(17), want(32)]);
    // Once is enough, and rows of another length stay.
    assert!(!light_texels::repair(&mut p));
    assert!(!light_texels::repair(&mut gather(3)));
}
