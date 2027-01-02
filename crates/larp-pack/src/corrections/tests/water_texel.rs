// What is tested is EngineHook's finding (GPL-3.0-or-later); the tests are Tequila's own.
//! The speed of the simulated water and its height at a place, by level of `water_simulation`.

use super::super::water_texel;
use super::*;

/// The texels of a side of the maps, and the metres.
const TEXELS: u32 = 512;
const METRES: f32 = 64.0;
/// The cells of a side from Low to Ultra, and how many of them a texel has.
const LEVELS: [(u32, f32); 4] = [(128, 0.25), (256, 0.5), (512, 1.0), (1024, 2.0)];
const FLAT: Shape = Shape::Texture2D { array: false, samples: false };

/// The constants that say what the square is; `title.water_simulation` picks the cells.
fn square(cells: u32, metres: f32) -> Vec<u32> {
    let side = (metres / cells as f32).to_bits();
    let mut words = vec![0; 32];
    (words[4], words[5], words[6], words[7]) = (cells, cells, side, side);
    words
}

/// What the title tells the program that makes the maps: nothing where the cells are as many as the texels.
fn told(cells: u32, texels: u32) -> Vec<u32> {
    let (more, less) = (cells.max(texels), cells.min(texels));
    if more == less { vec![0; 4] } else { vec![more / less, texels, 0, 0] }
}

fn texture(b: &mut Build, slot: u8) -> Binding {
    let r = b.resource(Class::Read, FLAT, Bound::Root { slot });
    (b.p.resources[r.0 as usize].element, b.p.resources[r.0 as usize].channels) = (Element::Float, 1);
    whole(r)
}

fn map(side: u32, of: impl Fn(u32, u32) -> f32) -> Texture {
    let texels = (0..side).flat_map(|y| (0..side).map(move |x| (x, y))).map(|(x, y)| of(x, y).to_bits()).collect();
    Texture { size: [side, side, 1], channels: 1, whole: false, levels: vec![texels] }
}

const fn texel(x: Value, y: Value) -> Address {
    Address::Texel([Some(x), Some(y), None, None])
}

/// The flow into a texel from both sides on both axes, by the side; and whether a cell has half a metre. `at`: where the side is.
fn rise(at: u32) -> Clean {
    let mut b = Build::new([1; 3]);
    let [this, told] = [0, 1].map(|slot| whole(b.resource(Class::Constants, Shape::Bytes, Bound::Root { slot })));
    let flow = texture(&mut b, 2);
    let to = buffer(&mut b, Class::Write);
    let (u, f) = (Ty::U32, Ty::F32);
    let [zero, one, less] = [0, 1, u32::MAX].map(|n| b.u32(n));
    let [x, y] = [0, 1].map(|n| b.input(Input::GroupId(n), u));
    let other = b.load(told, bytes(None, 0), u);
    let count = b.load(told, bytes(None, 4), u);
    let as_many = b.make(Op::Compare(Compare::IntEq), Ty::BOOL, &[other, zero]);
    let cells = b.load(this, bytes(None, 16), u);
    let down = b.load(this, bytes(None, 20), u);
    // (As the title's has it: how far the picture goes.)
    let width = b.make(Op::Select, u, &[as_many, cells, count]);
    let height = b.make(Op::Select, u, &[as_many, down, count]);
    let side = [0, 4].map(|n| b.load(this, bytes(None, at + n), f));
    let between = [[x, y], [y, x]].into_iter().enumerate().map(|(n, [along, _])| {
        let ends = [less, one].map(|by| {
            let there = b.make(Op::IntAdd, u, &[along, by]);
            b.load(flow, if n == 0 { texel(there, y) } else { texel(x, there) }, f)
        });
        let minus = b.make(Op::FloatNeg, f, &[ends[0]]);
        b.make(Op::FloatAdd, f, &[ends[1], minus])
    });
    let between: Vec<_> = between.collect();
    let over = side.map(|side| b.make(Op::Reciprocal, f, &[side]));
    let first = b.make(Op::FloatMul, f, &[between[0], over[0]]);
    let sum = b.make(Op::Fused, f, &[between[1], over[1], first]);
    let half = b.f32(0.5);
    let wide = b.make(Op::Compare(Compare::FloatLe), Ty::BOOL, &[half, side[0]]);
    let wide = b.make(Op::Select, u, &[wide, one, zero]);
    for (at, v) in [(0, sum), (4, wide), (8, width), (12, height)] {
        b.store(to, bytes(None, at), v);
    }
    improved(b)
}

fn rises(p: &Clean, this: Vec<u32>, told: Vec<u32>, flow: &Texture) -> (f32, [u32; 3]) {
    let mut memory = Memory { buffers: vec![this, told, vec![], vec![0; 4]], textures: vec![(2, flow.clone())], ..Default::default() };
    // (One group is one texel: the last one is looked at.)
    run(p, [6, 4, 1], &mut memory).unwrap();
    let [sum, wide, width, height] = memory.buffers[3][..] else { panic!("four words") };
    (f32::from_bits(sum), [wide, width, height])
}

#[test]
fn the_speed_of_the_water_is_by_the_texels_of_its_map() {
    let title = rise(24);
    let mut p = title.clone();
    assert!(water_texel::repair(&mut p));
    check::check(&p).unwrap();
    // Every metre it flows by 3 and by 5 more: between two texels, a quarter of a metre apart, 0.75 and 1.25.
    let metre = METRES / TEXELS as f32;
    let flow = map(TEXELS, |x, y| (3 * x + 5 * y) as f32 * metre);
    for (cells, wrong) in LEVELS {
        let of = |p: &Clean| rises(p, square(cells, METRES), told(cells, TEXELS), &flow);
        let ((before, kept), (after, own)) = (of(&title), of(&p));
        assert_eq!((after, before), (2.0 * (3.0 + 5.0), wrong * 16.0), "{cells} cells");
        // How the height is shaped, and how far the map goes, are as they were.
        assert_eq!((kept, own), ([u32::from(cells == 128), TEXELS, TEXELS], kept), "{cells} cells");
    }
    // The coarse square, and sides that are no power of 2: the title's own bits where the texels are the cells.
    for (cells, metres) in [(256, 256.0), (512, 64.1), (96, 7.7)] {
        let flow = map(cells, |x, y| (x * x + 7 * y) as f32 / 3.0);
        let of = |p: &Clean| rises(p, square(cells, metres), told(cells, cells), &flow);
        assert_eq!(of(&title).0.to_bits(), of(&p).0.to_bits());
    }
    assert!(!water_texel::repair(&mut p), "it is changed once");
    assert!(!water_texel::repair(&mut rise(32)), "another word of the constants");
}

/// The height of the texel that each place lies in, 0 outside the square. `swapped`: the side is read before the cells.
fn heights(swapped: bool) -> Clean {
    let mut b = Build::new([1; 3]);
    let [this, corner] = [0, 1].map(|slot| whole(b.resource(Class::Constants, Shape::Bytes, Bound::Root { slot })));
    let map = texture(&mut b, 2);
    let to = buffer(&mut b, Class::Write);
    let (u, f) = (Ty::U32, Ty::F32);
    let two = |b: &mut Build, at: u32, ty| [0, 4].map(|n| b.load(this, bytes(None, at + n), ty));
    let (cells, side) = if swapped {
        let side = two(&mut b, 24, f);
        (two(&mut b, 16, u), side)
    } else {
        let cells = two(&mut b, 16, u);
        (cells, two(&mut b, 24, f))
    };
    let none = b.f32(0.0);
    let at = [0, 1].map(|n| {
        let over = b.make(Op::Reciprocal, f, &[side[n]]);
        let count = b.make(Op::UnsignedToFloat, f, &[cells[n]]);
        let [first, place] = [0, 8].map(|from| {
            let x = b.load(corner, bytes(None, from + 4 * n as u32), f);
            let x = b.make(Op::FloatMulZero, f, &[x, over]);
            b.make(Op::Floor, f, &[x])
        });
        let minus = b.make(Op::FloatNeg, f, &[first]);
        let along = b.make(Op::FloatAdd, f, &[place, minus]);
        // In metres, as the title's asks whether it is in the square.
        let [metres, all] = [along, count].map(|n_| b.make(Op::FloatMulZero, f, &[side[n], n_]));
        let front = b.make(Op::Compare(Compare::FloatLe), Ty::BOOL, &[none, metres]);
        let back = b.make(Op::Compare(Compare::FloatLt), Ty::BOOL, &[metres, all]);
        let inside = b.make(Op::BoolAnd, Ty::BOOL, &[front, back]);
        let texel = b.make(Op::FloatMulZero, f, &[metres, over]);
        let texel = b.make(Op::RoundEven, f, &[texel]);
        (b.make(Op::FloatToSigned, u, &[texel]), inside)
    });
    let inside = b.make(Op::BoolAnd, Ty::BOOL, &[at[0].1, at[1].1]);
    let height = b.join(none);
    b.choose(
        inside,
        |b| {
            let there = b.load(map, texel(at[0].0, at[1].0), f);
            b.line(Stmt::Set(height, there));
        },
        |_| {},
    );
    let height = b.read(height);
    b.store(to, bytes(None, 0), height);
    improved(b)
}

#[test]
fn the_height_at_a_place_is_of_the_texel_there() {
    let title = heights(false);
    let mut p = title.clone();
    assert!(water_texel::repair(&mut p));
    check::check(&p).unwrap();
    let name = |x: u32, y: u32| (1 + x + 1000 * y) as f32;
    let asked = |p: &Clean, this: &[u32], map: &Texture, place: [f32; 2]| {
        let corner = [-16.0, 32.0, place[0] - 16.0, place[1] + 32.0].map(f32::to_bits).to_vec();
        let mut memory = Memory { buffers: vec![this.to_vec(), corner, vec![], vec![0]], textures: vec![(2, map.clone())], ..Default::default() };
        run(p, [1; 3], &mut memory).unwrap();
        f32::from_bits(memory.buffers[3][0])
    };
    let map_ = map(TEXELS, name);
    // In metres from the corner, never where two cells meet.
    let places = [[0.03, 0.03], [10.03, 20.03], [31.53, 5.78], [63.97, 63.97]];
    for (cells, wrong) in LEVELS {
        let this = square(cells, METRES);
        for place in places {
            let there = place.map(|x: f32| (x * 8.0) as u32);
            assert_eq!(asked(&p, &this, &map_, place), name(there[0], there[1]), "{cells} cells, {place:?}");
            // The title's is the cell's number, which is no texel's from the middle on at Ultra.
            let other = place.map(|x: f32| (x * 8.0 * wrong) as u32);
            let there = if other.iter().all(|&x| x < TEXELS) { name(other[0], other[1]) } else { 0.0 };
            assert_eq!(asked(&title, &this, &map_, place), there, "{cells} cells, {place:?}");
        }
        for outside in [[-0.3, 5.0], [5.0, -0.3], [64.1, 5.0], [5.0, 64.1]] {
            assert_eq!(asked(&p, &this, &map_, outside), 0.0, "{cells} cells, {outside:?}");
        }
    }
    for (cells, metres) in [(256, 256.0), (512, 64.1), (96, 7.7)] {
        let (this, map) = (square(cells, metres), map(cells, name));
        for place in places {
            assert_eq!(asked(&p, &this, &map, place), asked(&title, &this, &map, place));
        }
    }
    assert!(!water_texel::repair(&mut p), "it is changed once");
    assert!(!water_texel::repair(&mut heights(true)));
}

/// The resources of a program of the title by their register and class, filled with what `of` says.
fn memory(p: &Clean, of: &dyn Fn(Class, u32) -> Option<Given>) -> Memory {
    let mut memory = Memory::default();
    for (n, r) in p.resources.iter().enumerate() {
        memory.buffers.push(vec![]);
        match r.register.and_then(|register| of(r.class, register)) {
            Some(Given::Words(words)) => memory.buffers[n] = words,
            Some(Given::Picture(side, channels, words)) => memory.textures.push((n, Texture { size: [side, side, 1], channels, whole: false, levels: vec![words] })),
            None => panic!("nobody gives {:?} {:?}", r.class, r.register),
        }
    }
    memory
}

enum Given {
    Words(Vec<u32>),
    Picture(u32, usize, Vec<u32>),
}

/// What the picture or buffer that is written to `register` has then.
fn left(p: &Clean, memory: &Memory, register: u32) -> Option<Vec<u32>> {
    let n = p.resources.iter().position(|r| r.class == Class::Write && r.register == Some(register))?;
    let picture = memory.textures.iter().find(|t| t.0 == n).map(|t| t.1.levels[0].clone());
    Some(picture.unwrap_or_else(|| memory.buffers[n].clone()))
}

/// The title's own programs out of the game's files, in the interpreter, at each level: as the console has them, with the repair in the console's code
/// (`repairs.rs`), which is what a pack is made of, and with the row.
#[test]
#[ignore = "needs the game's folder (TEQUILA_TEST_GAME)"]
fn the_titles_water_goes_by_its_texels_at_every_level() {
    use tequila_ssa_decompiler::read;
    const MADE: [u64; 2] = [0xd98e_c8f2_1a94_3f44, 0xee15_3b91_8d4e_f2c9];
    const ASKED: u64 = 0x92b4_790e_b4c2_9f6d;
    let game = std::path::PathBuf::from(std::env::var_os("TEQUILA_TEST_GAME").expect("TEQUILA_TEST_GAME"));
    let found = std::sync::Mutex::new(std::collections::BTreeMap::new());
    larp_archive::each(&larp_archive::files(&game).unwrap(), 2, |s| {
        if MADE.contains(&s.hash) || s.hash == ASKED {
            found.lock().unwrap().insert(s.hash, s.container.to_vec());
        }
    })
    .unwrap();
    let found = found.into_inner().unwrap();
    assert_eq!(found.len(), 3);
    let clean = |container: &[u8]| {
        let mut p = read::program(container).unwrap();
        improve(&mut p).unwrap();
        check::check(&p).unwrap();
        p
    };
    let forms = |hash: u64| {
        let title = clean(&found[&hash]);
        let console = clean(&crate::repairs::repaired_as(super::super::Asked::USUAL, hash, &found[&hash]).unwrap());
        let mut row = title.clone();
        assert!(water_texel::repair(&mut row));
        check::check(&row).unwrap();
        [title, console, row]
    };
    let times = |words: &[u32], by: f32| words.iter().map(|&w| f32::from_bits(w) * by).map(f32::to_bits).collect::<Vec<_>>();
    let near = |is: f32, want: f32| (is - want).abs() <= 2e-3 * want.abs().max(1.0);

    for hash in MADE {
        let forms = forms(hash);
        // Water 2 m deep on a flat bed, whose level swings a little, and that flows apart by 0.3 a second across and comes together by 0.1 down.
        let given = |cells: u32, texels: u32, metres: f32, wavy: bool| {
            move |class: Class, register: u32| {
                let side = metres / texels as f32;
                let all = || (0..texels).flat_map(|y| (0..texels).map(move |x| (x, y)));
                let state = || {
                    all().flat_map(|(x, y)| {
                        let deep = if wavy { 2.0 + 0.3 * ((x * 7 + y * 3) % 11) as f32 / 11.0 } else { 2.0 };
                        [deep, deep * 0.3 * x as f32 * side, deep * -0.1 * y as f32 * side, -1.5].map(f32::to_bits)
                    })
                };
                Some(match (class, register) {
                    (Class::Constants, 9) => {
                        let mut words = square(cells, metres);
                        // All of the near square's own water; the level at rest.
                        (words[8], words[13]) = (1f32.to_bits(), 0.5f32.to_bits());
                        Given::Words(words)
                    }
                    (Class::Constants, 14) => Given::Words(told(cells, texels)),
                    (Class::Constants, 10) => Given::Words(vec![0, 0, 3f32.to_bits(), 3f32.to_bits()]),
                    (Class::Read, 81 | 82) => Given::Picture(texels, 4, state().collect()),
                    (Class::Read, 83) => Given::Picture(texels, 1, vec![1; (texels * texels) as usize]),
                    (Class::Write, 19) => Given::Picture(1, 1, vec![0]),
                    (Class::Write, _) => Given::Picture(texels, 4, vec![0; (4 * texels * texels) as usize]),
                    _ => return None,
                })
            }
        };
        let run = |p: &Clean, given: &dyn Fn(Class, u32) -> Option<Given>| {
            let mut all = memory(p, given);
            run(p, [2, 2, 1], &mut all).unwrap();
            [17, 13, 15, 16, 19].map(|register| left(p, &all, register))
        };
        for (cells, wrong) in LEVELS {
            let [title, console, row] = forms.each_ref().map(|p| run(p, &given(cells, TEXELS, METRES, false)));
            assert_eq!(console, row, "{hash:016x}, {cells} cells");
            // The height, the flow and the most of them are the title's, bit for bit.
            assert_eq!(title[2..], console[2..], "{hash:016x}, {cells} cells");
            let inner = 4 * (5 * TEXELS as usize + 9);
            let speed = |all: &[Option<Vec<u32>>; 5]| f32::from_bits(all[0].as_ref().unwrap()[inner]);
            // The height of the surface (0.5 m) by what flows out of a place.
            let want = -0.5 * (0.3 - 0.1);
            assert!(near(speed(&console), want) && near(speed(&title), want * wrong), "{hash:016x}, {cells} cells: {} {}", speed(&console), speed(&title));
            for (title, console) in title[..2].iter().zip(&console[..2]) {
                assert_eq!(title.is_some(), console.is_some());
                let Some((title, console)) = title.as_ref().zip(console.as_ref()) else { continue };
                // A power of two between them, and nothing else, in every texel.
                assert!(times(title, 1.0 / wrong) == times(console, 1.0), "{hash:016x}, {cells} cells");
                assert!(console.iter().filter(|&&w| w << 1 != 0).count() > 1000);
            }
            eprintln!("{hash:016x}, {cells:4} cells: the water rises by {:+.5} a second, the title says {:+.5}", speed(&console), speed(&title));
        }
        // As many texels as cells: the title's bits everywhere, also with sides and waves that are no power of 2.
        for (cells, metres) in [(256, 256.0), (TEXELS, METRES), (96, 7.7)] {
            let [title, console, row] = forms.each_ref().map(|p| run(p, &given(cells, cells, metres, true)));
            assert!(title == console && title == row, "{hash:016x}, {cells} cells");
        }
    }

    let forms = forms(ASKED);
    const LEVEL: f32 = 1.25;
    let corner = [-48.0f32, 112.0];
    // A slope: what is between two texels is between their heights.
    let height = |x: f32, y: f32| 0.02 * x + 0.05 * y;
    let places: Vec<[f32; 2]> = (0..40).map(|n| [(n * 37 % 61) as f32 + 1.0 + 0.013 * n as f32, (n * 23 % 59) as f32 + 1.0 + 0.017 * n as f32]).collect();
    let heights = |p: &Clean, cells: u32, texels: u32, metres: f32, places: &[[f32; 2]]| {
        let given = |class: Class, register: u32| {
            let picture = |of: &dyn Fn(f32, f32) -> f32| Given::Picture(texels, 1, map(texels, |x, y| of(x as f32, y as f32)).levels.remove(0));
            Some(match (class, register) {
                (Class::Constants, 12) => Given::Words(vec![places.len() as u32, 0, 0, 0]),
                (Class::Constants, 9) => Given::Words(square(cells, metres)),
                (Class::Constants, 10) => Given::Words(vec![corner[0].to_bits(), corner[1].to_bits(), 0, 0]),
                (Class::Read, 108) => {
                    let one = |(n, at): (usize, &[f32; 2])| [(at[0] + corner[0]).to_bits(), (at[1] + corner[1]).to_bits(), LEVEL.to_bits(), n as u32, 0, 0, 0, 0];
                    Given::Words(places.iter().enumerate().flat_map(one).collect())
                }
                // The height in two parts: one by the most of it, and one as it is.
                (Class::Read, 92) => Given::Picture(1, 1, vec![4f32.to_bits()]),
                (Class::Read, 94) => picture(&|x, y| height(x, y) / 8.0),
                (Class::Read, 93) => picture(&|x, y| height(x, y) / 2.0),
                (Class::Write, 11) => Given::Words(vec![0; places.len()]),
                _ => return None,
            })
        };
        let mut all = memory(p, &given);
        run(p, [1; 3], &mut all).unwrap();
        left(p, &all, 11).unwrap()
    };
    for (cells, wrong) in LEVELS {
        let [title, console, row] = forms.each_ref().map(|p| heights(p, cells, TEXELS, METRES, &places));
        assert_eq!(console, row, "{cells} cells");
        let mut beyond = 0;
        for (n, place) in places.iter().enumerate() {
            let at = place.map(|x| x * 8.0);
            let (is, was) = (f32::from_bits(console[n]) - LEVEL, f32::from_bits(title[n]) - LEVEL);
            assert!(near(is, height(at[0], at[1])), "{cells} cells, {place:?}: {is}");
            let other = at.map(|x| x * wrong);
            if other.iter().all(|&x| x < TEXELS as f32 - 1.0) {
                assert!(near(was, height(other[0], other[1])), "{cells} cells, {place:?}: {was}");
            } else if other.iter().any(|&x| x > TEXELS as f32) {
                assert_eq!(was, 0.0);
                beyond += 1;
            }
        }
        assert_eq!(beyond > 0, cells == 1024);
        let [is, was] = [&console, &title].map(|all| f32::from_bits(all[3]) - LEVEL);
        eprintln!("{ASKED:016x}, {cells:4} cells: at {:?} m the water is {is:+.4} m high, the title says {was:+.4}", places[3]);
        // Outside there is no height.
        let [_, console, row] = forms.each_ref().map(|p| heights(p, cells, TEXELS, METRES, &[[-3.0, 5.0], [5.0, -3.0], [66.0, 5.0], [5.0, 66.0]]));
        assert_eq!([&console, &row].map(|all| all.iter().all(|&h| h == LEVEL.to_bits())), [true; 2]);
    }
    for (cells, metres) in [(256, 256.0), (TEXELS, METRES), (96, 7.7)] {
        let [title, console, row] = forms.each_ref().map(|p| heights(p, cells, cells, metres, &places));
        assert!(title == console && title == row, "{cells} cells");
    }
}
