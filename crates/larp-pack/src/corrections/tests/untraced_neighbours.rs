// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! The colours around a texel of the reflections on water, by their rays.

use super::super::untraced_neighbours;
use super::*;

const SIDE: usize = 6;
/// Rays: traced, not traced in this frame, and none.
const TRACED: u32 = 0xC000_0005;
const LATER: u32 = 0xA000_0005;
const NONE: u32 = u32::MAX;

/// Adds up the red of a texel and of those around it, and for one that is black
/// that of another further out; two of a column in a turn. Stores the sum and
/// the count for each group. `bit`: what the texel's own ray is asked for;
/// `further`: how many of the four further out are tried.
fn around(bit: u32, further: usize) -> Clean {
    let mut b = Build::new([1; 3]);
    let to = buffer(&mut b, Class::Write);
    let [rays, colours] = [(Element::Unsigned, 1), (Element::Float, 3)].map(|(element, channels)| {
        let r = b.resource(Class::Read, Shape::Texture2D { array: false, samples: false }, Bound::Root { slot: 8 + channels });
        (b.p.resources[r.0 as usize].element, b.p.resources[r.0 as usize].channels) = (element, channels);
        whole(r)
    });
    let [x, y] = [0, 1].map(|n| b.input(Input::GroupId(n), Ty::U32));
    let [zero, one, two, three, less, bit] = [0, 1, 2, 3, u32::MAX, bit].map(|n| b.u32(n));
    let black = b.f32(0.0);
    let texel = |x, y| Address::Texel([Some(x), Some(y), None, None]);
    let colour = |b: &mut Build, x, y| b.load(colours, texel(x, y), Ty::of(Scalar::F32, 3));
    let is = |b: &mut Build, x, y| b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[x, y]);
    let (sum, count) = (b.join(black), b.join(zero));

    let ray = b.load(rays, texel(x, y), Ty::U32);
    let later = b.make(Op::And, Ty::U32, &[bit, ray]);
    let traced = is(&mut b, zero, later);
    let own = |b: &mut Build| {
        let own = colour(b, x, y);
        let own = b.make(Op::Part(0), Ty::F32, &[own]);
        b.line(Stmt::Set(sum, own));
        b.line(Stmt::Set(count, one));
    };
    b.choose(traced, own, |_| {});

    let neighbour = |b: &mut Build, dx, dy| {
        let mut add = |to, by| b.make(Op::IntAdd, Ty::U32, &[to, by]);
        let (near, far) = ([add(x, dx), add(y, dy)], [add(dx, dx), add(dy, dy)]);
        let far = [add(x, far[0]), add(y, far[1])];
        let first = colour(b, near[0], near[1]);
        let parts = |b: &mut Build, v| [0, 1, 2].map(|n| b.make(Op::Part(n), Ty::F32, &[v]));
        let held = parts(b, first).map(|part| b.join(part));
        let some = |b: &mut Build| {
            let [r, g, b_] = held.map(|j| {
                let part = b.read(j);
                b.make(Op::Compare(Compare::FloatLtGt), Ty::BOOL, &[black, part])
            });
            let some = b.make(Op::BoolOr, Ty::BOOL, &[g, b_]);
            b.make(Op::BoolOr, Ty::BOOL, &[r, some])
        };
        for (x, y) in [(far[0], far[1]), (far[0], near[1]), (near[0], far[1]), (x, far[1])].into_iter().take(further) {
            let seen = some(b);
            let next = |b: &mut Build| {
                let next = colour(b, x, y);
                for (join, part) in held.into_iter().zip(parts(b, next)) {
                    b.line(Stmt::Set(join, part));
                }
            };
            b.choose(seen, |_| {}, next);
        }
        let seen = some(b);
        let more = |b: &mut Build| {
            let [red, all, n] = [held[0], sum, count].map(|j| b.read(j));
            let all = b.make(Op::FloatAdd, Ty::F32, &[all, red]);
            let n = b.make(Op::IntAdd, Ty::U32, &[n, one]);
            b.line(Stmt::Set(sum, all));
            b.line(Stmt::Set(count, n));
        };
        b.choose(seen, more, |_| {});
    };
    let column = b.join(less);
    b.turns(|b, columns| {
        let dx = b.read(column);
        let row = b.join(less);
        b.turns(|b, rows| {
            let dy = b.read(row);
            neighbour(b, dx, dy);
            let dy = b.make(Op::IntAdd, Ty::U32, &[dy, one]);
            let last = is(b, dy, two);
            b.choose(last, |b| b.line(Stmt::Break(rows)), |_| {});
            neighbour(b, dx, dy);
            let dy = b.make(Op::IntAdd, Ty::U32, &[dy, one]);
            b.line(Stmt::Set(row, dy));
        });
        let dx = b.make(Op::IntAdd, Ty::U32, &[dx, one]);
        b.line(Stmt::Set(column, dx));
        let last = is(b, dx, two);
        b.choose(last, |b| b.line(Stmt::Break(columns)), |_| {});
    });
    let side = b.u32(SIDE as u32);
    let place = b.make(Op::IntMul, Ty::U32, &[y, side]);
    let place = b.make(Op::IntAdd, Ty::U32, &[place, x]);
    let place = b.make(Op::ShiftLeft, Ty::U32, &[place, three]);
    for (at, j) in [(0, sum), (4, count)] {
        let v = b.read(j);
        b.store(to, bytes(place, at), v);
    }
    improved(b)
}

/// The sums and counts for a picture of rays and colours.
fn sums(p: &Clean, rays: &[u32], reds: &[f32]) -> Vec<(f32, u32)> {
    let texture = |channels, whole, words| Texture { size: [SIDE as u32, SIDE as u32, 1], channels, whole, levels: vec![words] };
    let colours = reds.iter().flat_map(|red| [red.to_bits(), 0, 0]).collect();
    let textures = vec![(1, texture(1, true, rays.to_vec())), (2, texture(3, false, colours))];
    let mut memory = Memory { buffers: vec![vec![0; 2 * SIDE * SIDE], vec![], vec![]], textures, ..Default::default() };
    run(p, [SIDE as u32, SIDE as u32, 1], &mut memory).unwrap();
    memory.buffers[0].chunks(2).map(|two| (f32::from_bits(two[0]), two[1])).collect()
}

#[test]
fn the_colour_of_a_texel_without_a_ray_of_this_frame_is_none() {
    let title = around(1 << 29, 4);
    let mut p = title.clone();
    assert!(untraced_neighbours::repair(&mut p));
    check::check(&p).unwrap();

    // Every ray was traced, some colours are black: the same bits.
    let mut reds: Vec<_> = (0..SIDE * SIDE).map(|n| if n % 5 == 2 { 0.0 } else { 1.0 + n as f32 / 7.0 }).collect();
    let mut rays = vec![TRACED; SIDE * SIDE];
    assert_eq!(sums(&p, &rays, &reds), sums(&title, &rays, &reds));

    // Old light where no ray is or was traced: as if it were black.
    for (n, ray) in [(1, NONE), (8, LATER), (9, NONE), (13, LATER), (20, NONE), (21, NONE), (22, NONE), (35, LATER)] {
        (rays[n], reds[n]) = (ray, 1000.0);
    }
    let clean: Vec<_> = reds.iter().map(|&red| if red == 1000.0 { 0.0 } else { red }).collect();
    let (before, after) = (sums(&title, &rays, &reds), sums(&p, &rays, &reds));
    assert!(before.iter().any(|&(sum, _)| sum >= 1000.0) && after.iter().all(|&(sum, _)| sum < 100.0), "{after:?}");
    assert_eq!(after, sums(&title, &rays, &clean));

    // A picture without any colour.
    let black = vec![0.0; SIDE * SIDE];
    assert_eq!(sums(&p, &rays, &black), sums(&title, &rays, &black));

    assert!(!untraced_neighbours::repair(&mut p), "it is changed once");
    for mut other in [around(1 << 28, 4), around(1 << 29, 3)] {
        assert!(!untraced_neighbours::repair(&mut other));
    }
}
