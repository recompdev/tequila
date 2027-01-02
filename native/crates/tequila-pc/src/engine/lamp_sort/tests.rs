use super::keys::{KIND, LAMP, LARGER, REACHES, TUBE, WIDE};
use super::*;
use crate::engine::image;
use crate::engine::program_tests::lay_out;
use crate::engine::title_code::image::Image;

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        ((self.next() >> 20) % n as u64) as usize
    }

    /// -1 to 1.
    fn part(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 23) as f32 - 1.0
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    /// Lamps of a city.
    City,
    /// On few places, so that many begin at the same one.
    Twins,
    /// All at one place.
    One,
    /// In order, or the other way round.
    Row,
    /// Numbers next to nothing, and very large ones.
    Far,
    /// Some numbers are none, or without end.
    Odd,
}

const KINDS: [Kind; 6] = [Kind::City, Kind::Twins, Kind::One, Kind::Row, Kind::Far, Kind::Odd];

#[repr(C, align(16))]
#[derive(Clone)]
struct Lamp([u32; LAMP / 4]);

struct Scene {
    lamps: Vec<Lamp>,
    rows: Vec<Row>,
    along: [f32; 4],
    from: [f32; 4],
    before: f32,
}

fn scene(kind: Kind, count: usize, random: &mut Random) -> Scene {
    let back = random.below(2) == 0;
    let lamps = (0..count + 1 + random.below(40))
        .map(|n| {
            let mut numbers: [f32; 8] = match kind {
                Kind::City | Kind::Odd => [random.part() * 4000.0, random.part() * 4000.0, random.part() * 100.0, 1.0, 5.0 + random.part() * 4.0, random.part().abs() * 3.0, 1.0 + random.part() * 0.5, 0.0],
                Kind::Twins => [random.below(4) as f32, 2.0 * random.below(2) as f32, -0.0, 1.0, 1.0 + random.below(2) as f32, 1.0, 1.0, 0.0],
                Kind::One => [3.0, 4.0, 5.0, 1.0, 6.0, 1.0, 1.0, 0.0],
                Kind::Row => [if back { -(n as f32) } else { n as f32 }, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 0.0],
                Kind::Far => std::array::from_fn(|_| random.part() * [1e-42, 1e-38, 1e-20, 1.0, 1e15, 0.0][random.below(6)]),
            };
            if kind == Kind::Odd && random.below(60) == 0 {
                numbers[random.below(7)] = [f32::NAN, -f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 3e38][random.below(5)];
            }
            let mut lamp = Lamp(std::array::from_fn(|_| random.next() as u32));
            for (at, number) in [0, 4, 8, 12, REACHES, WIDE, LARGER].into_iter().zip(numbers) {
                lamp.0[at / 4] = number.to_bits();
            }
            lamp.0[KIND / 4] = [0, 1, 2, TUBE, TUBE][random.below(5)];
            lamp
        })
        .collect::<Vec<_>>();
    // Each row another lamp, in any order, or in the table's.
    let mut which: Vec<u32> = (0..lamps.len() as u32).collect();
    if kind != Kind::Row {
        for n in (1..which.len()).rev() {
            which.swap(n, random.below(n + 1));
        }
    }
    let rows = which[..count].iter().map(|&lamp| Row(std::array::from_fn(|n| if n == 0 { lamp } else { random.next() as u32 }))).collect();
    let along = if kind == Kind::Row { [1.0, 0.0, 0.0, 9.0] } else { [random.part(), random.part(), random.part(), f32::NAN] };
    Scene { lamps, rows, along, from: [random.part() * 500.0, random.part() * 500.0, random.part() * 50.0, 1.0], before: 1.0 }
}

/// With the processor's arithmetic as it is by itself, and as the engine's threads have it: numbers next to nothing are nothing.
fn in_both_ways<T>(mut run: impl FnMut() -> T) -> [T; 2] {
    [0x1f80u32, 0x9fc0].map(|way| {
        let mut own = 0u32;
        // SAFETY: the way is put back before anything else runs.
        unsafe {
            std::arch::asm!("stmxcsr [{}]", in(reg) &mut own, options(nostack));
            std::arch::asm!("ldmxcsr [{}]", in(reg) &way, options(nostack));
        }
        let done = run();
        // SAFETY: as it was.
        unsafe { std::arch::asm!("ldmxcsr [{}]", in(reg) &own, options(nostack)) };
        done
    })
}

impl Scene {
    fn with(&self, run: impl FnOnce(Lamps, &mut [Row], &View) -> bool) -> (bool, Vec<Row>, u32) {
        let (mut rows, mut farthest) = (self.rows.clone(), self.before);
        let view = View { along: self.along, from: self.from, farthest: &raw mut farthest };
        let done = run(Lamps(self.lamps.as_ptr().cast()), &mut rows, &view);
        // SAFETY: the number above, by the pointer it was written through.
        let farthest = unsafe { view.farthest.read() };
        (done, rows, farthest.to_bits())
    }

    fn ours(&self, form: Form, depth: isize) -> (bool, Vec<Row>, u32) {
        // SAFETY: each row names a lamp, and `form` is one of this processor's.
        self.with(|lamps, rows, view| unsafe { sorted(form, lamps, rows, depth, view) })
    }

    /// Where a lamp's light begins and ends, written down once more.
    fn reach(&self, row: &Row) -> (f32, f32) {
        let number = |at: usize| f32::from_bits(self.lamps[row.0[0] as usize].0[at / 4]);
        let far = ((number(0) - self.from[0]) * self.along[0] + (number(4) - self.from[1]) * self.along[1]) + ((number(8) - self.from[2]) * self.along[2] + 0.0);
        let mut reach = number(REACHES);
        if self.lamps[row.0[0] as usize].0[KIND / 4] == TUBE {
            reach = number(WIDE).mul_add(0.5, reach);
        }
        let reach = reach.max(reach * number(LARGER));
        (far - reach, far + reach)
    }
}

#[test]
fn every_width_has_the_same_bits() {
    let forms = keys::forms();
    println!("this processor has {forms:?}");
    let mut random = Random(0x1A3B_5EED);
    let (mut done, mut left) = (0, 0);
    for case in 0..3000 {
        let count = if case < 200 { case } else { random.below(MOST + 1) };
        let scene = scene(KINDS[case % 6], count, &mut random);
        let one = in_both_ways(|| scene.ours(Form::One, count as isize));
        for &form in forms {
            assert!(in_both_ways(|| scene.ours(form, count as isize)) == one, "case {case}, {form:?}, {:?}", KINDS[case % 6]);
        }
        for (ok, rows, farthest) in &one {
            if *ok {
                done += 1;
            } else {
                left += 1;
                assert!(*rows == scene.rows && *farthest == scene.before.to_bits(), "what is left to the game is as it was");
            }
        }
        // (Only with arithmetic as this test has it itself.)
        let (ok, rows, farthest) = &one[0];
        if *ok && count > 1 {
            let reaches: Vec<_> = rows.iter().map(|row| scene.reach(row)).collect();
            assert!(reaches.is_sorted_by(|a, b| a.0 <= b.0), "case {case}: in order");
            assert_eq!(f32::from_bits(*farthest), reaches.iter().fold(scene.before, |all, reach| all.max(reach.1)), "case {case}");
            let mut all: [Vec<_>; 2] = [rows, &scene.rows].map(|rows| rows.iter().map(|row| row.0).collect());
            all.iter_mut().for_each(|rows| rows.sort_unstable());
            assert!(all[0] == all[1], "case {case}: every row once");
        }
    }
    assert!(done > 4000 && left > 100, "{done} done, {left} left to the game");
}

#[test]
fn what_it_does_not_do_it_leaves_alone() {
    let mut random = Random(5);
    for &form in keys::forms() {
        let mut odd = scene(Kind::City, MOST, &mut random);
        assert!(odd.ours(form, 512).0);
        let (ok, rows, farthest) = odd.ours(form, 0);
        assert!(!ok && rows == odd.rows && farthest == 1.0f32.to_bits(), "no depth");
        for before in [0.0, -1.0, f32::NAN] {
            odd.before = before;
            assert!(!odd.ours(form, 512).0);
        }
        odd.before = 1.0;
        let lamp = odd.rows[300].0[0];
        for far in [1 << 21, u32::MAX] {
            odd.rows[300].0[0] = far;
            assert!(!odd.ours(form, 512).0, "a lamp too far back");
        }
        odd.rows[300].0[0] = lamp;
        odd.rows.push(odd.rows[0]);
        assert!(!odd.ours(form, 512).0, "too many");
        // Nothing to compare: not even the farthest is noted.
        for count in [0, 1] {
            let few = scene(Kind::City, count, &mut random);
            assert_eq!(few.ours(form, count as isize), (true, few.rows.clone(), 1.0f32.to_bits()));
        }
    }
}

#[test]
fn rows_go_where_their_keys_are() {
    let mut random = Random(99);
    for count in 0..200 {
        let rows: Vec<Row> = (0..count).map(|n| Row([n as u32; 8])).collect();
        let mut keys: Vec<Key> = (0..count as u32).map(|row| Key { near: 0.0, row }).collect();
        for n in (1..count).rev() {
            keys.swap(n, random.below(n + 1));
        }
        let want: Vec<Row> = keys.iter().map(|key| rows[key.row as usize]).collect();
        let mut moved = rows.clone();
        order::carry_out(&mut keys, &mut moved);
        assert_eq!(moved, want);
    }
}

#[test]
fn a_width_is_picked() {
    let forms = keys::forms();
    let (best, times) = pick::fastest(forms);
    println!("{best:?}: {}", pick::in_words(&times));
    assert_eq!(times.iter().map(|(form, _)| *form).collect::<Vec<_>>(), forms, "each came to the same order");
    assert!(times.iter().all(|(_, time)| *time < 1_000_000 && *time >= times.iter().find(|(form, _)| *form == best).unwrap().1));
    for form in [Form::One, Form::Eight, Form::Sixteen] {
        assert_eq!(Form::from(form as u8), form);
    }
}

#[test]
fn code_of_another_build_is_left_alone() {
    let image = Image::new(&[]);
    for &(at, len) in &CODE {
        image.write(at, &vec![0x90; len]);
    }
    assert!(place(image.base).unwrap_err().contains("not the code"));
    assert_eq!(image.read(CALL, 5), [0x90; 5]);
}

#[test]
#[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
fn it_fits_the_program_and_changes_one_call() {
    larp_loader::taken_for_own_program();
    let base = lay_out().base;
    let read = |at: usize, len: usize| {
        let mut bytes = vec![0; len];
        assert!(image::read(base + at, &mut bytes));
        bytes
    };
    let calls = |at: usize| (at + 5).wrapping_add_signed(i32::from_le_bytes(read(at + 1, 4).try_into().unwrap()) as isize);
    assert_eq!((read(CALL, 5), calls(CALL)), (CALL_BYTES.to_vec(), SORT));
    assert_eq!(calls(0x355_D79D), REACH, "what the sort asks of a lamp");
    assert_eq!(read(HALF, 4), 0.5f32.to_le_bytes());
    // `mov r14, [lamps]` in the sort.
    assert_eq!(0x355_D735 + i32::from_le_bytes(read(0x355_D731, 4).try_into().unwrap()) as usize, LAMPS);
    for &(at, len) in &CODE {
        for at in [at, at + len - 1] {
            let was = read(at, 1)[0];
            // SAFETY: the test's own copy of the program.
            unsafe { ((base + at) as *mut u8).write(was ^ 1) };
            let before = read(PREPARES, 0x60);
            assert!(place(base).unwrap_err().contains("not the code"), "+{at:#x}");
            assert_eq!(read(PREPARES, 0x60), before);
            // SAFETY: the same.
            unsafe { ((base + at) as *mut u8).write(was) };
        }
    }
    let (around, own) = (read(PREPARES, 0x80), read(SORT, 0x2759));
    place(base).unwrap();
    let after = read(PREPARES, 0x80);
    let call = CALL - PREPARES;
    assert_eq!((&after[..call], after[call], &after[call + 5..]), (&around[..call], 0xE8, &around[call + 5..]));
    assert_ne!(calls(CALL), SORT);
    assert_eq!(read(SORT, 0x2759), own, "the game's own stays, for what ours leaves to it");
    assert!(place(base).is_err(), "only once");
}

extern "system" fn moves(to: *mut u8, from: *const u8, len: usize) -> *mut u8 {
    // SAFETY: as `memmove`.
    unsafe { std::ptr::copy(from, to, len) };
    to
}

/// The program, with the one function of the C library that the sort needs: [`SHIFTS`] ends in a jump to a jump through its address.
fn the_program() -> usize {
    const JUMP: usize = 0x5F4_0570;
    let base = lay_out().base;
    // SAFETY: code and a slot for an address in the test's own copy.
    unsafe {
        assert_eq!(((base + JUMP) as *const [u8; 2]).read(), [0xFF, 0x25]);
        let slot = (base + JUMP + 6).wrapping_add_signed(((base + JUMP + 2) as *const i32).read_unaligned() as isize);
        (slot as *mut usize).write(moves as *const () as usize);
    }
    base
}

/// A call of the game's sort on `scene`, in a copy of the program.
fn the_games(base: usize, scene: &Scene, depth: isize, sort: Sort) -> (Vec<Row>, u32) {
    let (_, rows, farthest) = scene.with(|lamps, rows, view| {
        let all = rows.as_mut_ptr_range();
        // SAFETY: the variable with the lamps' address, and the function with the arguments the game gives it.
        unsafe {
            ((base + LAMPS) as *mut *const u8).write(lamps.0);
            sort(all.start, all.end, depth, view);
        }
        true
    });
    (rows, farthest)
}

#[test]
#[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
fn the_order_is_the_games_to_the_last_row() {
    let base = the_program();
    super::super::anim_walk::same_code(base, &CODE, HASH).unwrap();
    BASE.store(base, Ordering::Release);
    // SAFETY: the function of the test's own copy of the program.
    let own: Sort = unsafe { std::mem::transmute(base + SORT) };
    let mut random = Random(0x355D_6601);
    let (mut done, mut all, mut twins) = (0, 0, 0);
    for case in 0..12_000 {
        let kind = KINDS[case % 6];
        let count = match case {
            0..300 => case / 2,
            _ if case % 5 == 0 => MOST - random.below(3),
            _ => random.below([40, 130, MOST + 1][case % 3]),
        };
        let scene = scene(kind, count, &mut random);
        // (The game always gives as many as there are. Less than that leads to its second way.)
        let depth = if case % 7 == 0 { random.below(count + 1) as isize / 8 } else { count as isize };
        let want = in_both_ways(|| the_games(base, &scene, depth, own));
        for &form in keys::forms() {
            FORM.store(form as u8, Ordering::Relaxed);
            let got = in_both_ways(|| the_games(base, &scene, depth, sort));
            assert!(got == want, "case {case}: {count} lamps, {kind:?}, {form:?}, depth {depth}");
            all += 1;
            done += usize::from(scene.ours(form, depth).0);
        }
        twins += usize::from(kind == Kind::Twins && count > 64);
    }
    println!("{done} of {all} done here and the rest by the game, {twins} long lists with many lamps at the same place");
    assert!(done * 10 > all * 7 && done < all && twins > 500);
}

/// Both, over lists as long as those of a street and a city. `cargo test --release ... -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement; needs the game's program (TEQUILA_TEST_PROGRAM)"]
fn how_long_it_takes() {
    let base = the_program();
    BASE.store(base, Ordering::Release);
    // SAFETY: the function of the test's own copy of the program.
    let own: Sort = unsafe { std::mem::transmute(base + SORT) };
    let mut random = Random(77);
    for count in [2, 8, 32, 64, 128, 256, 512] {
        let scenes: Vec<Scene> = (0..64).map(|_| scene(Kind::City, count, &mut random)).collect();
        let mut line = format!("{count:3} lamps:");
        let time = |sort: Sort| {
            let mut times: Vec<u128> = (0..60)
                .map(|_| {
                    let begun = std::time::Instant::now();
                    for scene in &scenes {
                        std::hint::black_box(the_games(base, scene, count as isize, sort));
                    }
                    begun.elapsed().as_nanos() / scenes.len() as u128
                })
                .collect();
            times.sort_unstable();
            times[30]
        };
        line += &format!(" the game's {} ns", time(own));
        for &form in keys::forms() {
            FORM.store(form as u8, Ordering::Relaxed);
            line += &format!(", {form:?} {} ns", time(sort));
        }
        println!("{line}");
    }
}
