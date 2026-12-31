//! The globe lamps of the streets from afar: beyond 60 m each gets the light its close model has, up to 850 m (as the title
//! has it, light under the near ones only, which comes and goes with streaming). From crsN's Nightlight Fix (GPL-3.0-or-later),
//! by way of LarpSandwich Native (`engine/lamps.rs`, GPL-3.0-or-later). Off with `LARP_STREET_LAMPS=0`, asked once as the game starts.
//!
//! That one has the lamps' own model end at 32 m, where the title draws it up to 60, and its light from there on, so that no lamp shines twice between. But it wrote so into the record of one model,
//! by day as well, and there are fourteen kinds: the others shone twice, and that one was gone. Here the close lamps stay as they are, all of them, and the light from afar comes in where they end
//! ([`NEAR`]).
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, PoisonError};

/// # Safety
/// There is a `T` at `at`.
unsafe fn get<T: Copy>(at: usize) -> T {
    // SAFETY: by contract.
    unsafe { (at as *const T).read_unaligned() }
}

/// Where the light under a lamp ends, and how far before that it begins to fade.
const END: f32 = 850.0;
const FADE: f32 = 200.0;
/// The close lamp takes over between these, which goes with its own light at 60 m. (How far a thing is drawn stands in its place on the map, or else in its model's record, +0x526FD50; its lamps have its
/// own opacity.) Both times [`rva::DRAWN`].
const NEAR: [f32; 2] = [52.0, 66.0];

/// What of the engine's is used. All of it is of this build ([`crate::title::BUILD`]).
mod rva {
    /// Whether the distant lights are loaded, and their table: how many tiles it can hold, how many it does, and where they are.
    pub const READY: usize = 0x6b5_26ec;
    pub const TILES: usize = 0x898_2230;
    /// How far everything is drawn in this frame, as a factor: the player's draw distance, and how far the view is zoomed in.
    pub const DRAWN: usize = 0xa15_e100;
    pub const CAMERA_AT: usize = 0x208_dc20;
    pub const CAMERA_TURN: usize = 0x3ce_1a50;
    pub const CAMERA_ANGLE: usize = 0x3ce_1a90;
    pub const LIGHT: usize = 0x3c3_4b80;
    /// The frame's list of lamps: how many are in it, its lock, and how one comes in (`(lamp, how far)`; into a full list in the place of the farthest, if it is nearer).
    pub const LISTED: usize = 0x88c_d814;
    pub const LOCK: usize = 0x87b_a8c8;
    pub const TAKE: usize = 0x4b40;
    pub const GIVE: usize = 0x4d9_dab0;
    pub const PUT: usize = 0x22_8860;
    /// The lamps of the city's things: how many places, where they are, and how far each is by its number.
    pub const CITY: usize = 0x765_b054;
    pub const CITY_AT: usize = 0x765_b058;
    pub const CITY_FAR: usize = 0x765_a6f8;
    /// The call that puts those into the frame's list, and what it calls.
    pub const JOINS: (usize, [u8; 5]) = (0x3d7_5fa4, [0xe8, 0x77, 0x00, 0x88, 0xfe]);
    pub const JOIN: usize = 0x25f_6020;
}

/// So many lamps a frame's list holds.
const PLACES: usize = 384;
/// So many of them stay free, for what comes into sight from one frame to the next.
const SPARE: usize = 40;
/// A lamp of the city's things in their list: how long, and where its number is (all ones: none).
const ROW: usize = 0x3e0;
const NUMBER: usize = 0x3d0;

/// How many places the lamps of others took of late, and how many are ours in this frame.
static OTHERS: AtomicUsize = AtomicUsize::new(PLACES);
static OURS: AtomicUsize = AtomicUsize::new(0);

/// What others are thought to need, who needed `were` and need `are` now: more at once, less only bit by bit.
fn needed(were: usize, are: usize) -> usize {
    are.max(were.saturating_sub(1)).min(PLACES)
}

/// How far our lamps reach out whose distances these are, nearest first, if there is room for so many: they are to fade out before the room is used up.
fn until(distances: impl ExactSizeIterator<Item = f32>, room: usize) -> f32 {
    let some = room * 4 / 5;
    if distances.len() <= some { END } else { distances.skip(some).next().unwrap_or(END).min(END) }
}

/// The lamps of the city's things come into the frame's list. The engine takes them in the order they were found in, by several threads and another one in every frame, and stops where the list is full: with our lamps in it,
/// some of a hotel's lamps were missing in each frame, now these and now those, and the shadows they cast with them. All flickered. Here the rest are put in as well, as the engine does with every other lamp: the farthest go.
extern "system" fn joins() {
    let base = BASE_OF_LIST.load(Relaxed);
    // SAFETY: the engine's functions with its own arguments, on the thread and at the moment it calls them, and lists that nobody else is at then. The lock may be taken twice by one thread.
    unsafe {
        let before = get::<u32>(base + rva::LISTED) as usize;
        std::mem::transmute::<usize, extern "system" fn()>(base + rva::JOIN)();
        let (many, first, far) = (get::<u32>(base + rva::CITY) as usize, get::<usize>(base + rva::CITY_AT), get::<usize>(base + rva::CITY_FAR));
        if first == 0 || far == 0 || many > PLACES {
            return;
        }
        let rows = (0..many).map(|i| first + i * ROW).filter(|row| get::<u32>(row + NUMBER) != u32::MAX);
        let others = before.saturating_sub(OURS.swap(0, Relaxed)) + rows.clone().count();
        OTHERS.store(needed(OTHERS.load(Relaxed), others), Relaxed);
        let mut left = rows.skip(PLACES.saturating_sub(before).max(1)).peekable();
        if left.peek().is_none() {
            return;
        }
        let take: extern "system" fn(usize) = std::mem::transmute(base + rva::TAKE);
        let give: extern "system" fn(usize) = std::mem::transmute(base + rva::GIVE);
        let put_in: extern "system" fn(usize, f32) -> i32 = std::mem::transmute(base + rva::PUT);
        take(base + rva::LOCK);
        for row in left {
            put_in(row, get::<f32>(far + get::<u32>(row + NUMBER) as usize * 8 + 4));
        }
        give(base + rva::LOCK);
    }
}
static BASE_OF_LIST: AtomicUsize = AtomicUsize::new(0);

/// # Safety
/// The program of this build is mapped at `base`, and nothing of it runs yet.
unsafe fn all_join(base: usize) -> Result<(), String> {
    const KNOWN: [(usize, &[u8]); 4] = [
        (rva::JOIN, &[0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x20, 0x48, 0x8d, 0x0d, 0x9a, 0x48, 0x1c, 0x06]),
        (rva::PUT, &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53, 0x48, 0x83, 0xec, 0x30]),
        (rva::TAKE, &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xec, 0x28, 0x8b, 0x69, 0x1c]),
        (rva::GIVE, &[0x48, 0x8b, 0x01, 0xff, 0x49, 0x10]),
    ];
    for (at, bytes) in KNOWN.into_iter().chain([(UPDATE.0, &UPDATE.1[..]), (rva::JOINS.0, &rva::JOINS.1[..])]) {
        // SAFETY: in the mapped program.
        if unsafe { std::slice::from_raw_parts((base + at) as *const u8, bytes.len()) } != bytes {
            return Err(format!("another code at +{at:#x}"));
        }
    }
    BASE_OF_LIST.store(base, Relaxed);
    // SAFETY: by contract; it takes and gives nothing, as the engine's.
    unsafe {
        larp_loader::call_site(base + rva::JOINS.0, &rva::JOINS.1, joins as *const () as usize).map_err(|e| e.to_string())?;
        // (If this one fails the list still takes all lamps, which is right without ours as well.)
        larp_loader::call_site(base + UPDATE.0, &UPDATE.1, updated as *const () as usize).map_err(|e| e.to_string())
    }
}

/// `call +0x2370F50`: the engine's update of the weather, once a frame and from this place alone. (Whatever else hooks that function is called with it.)
const UPDATE: (usize, [u8; 5]) = (0xB0_C9BD, [0xE8, 0x8E, 0x45, 0x86, 0x01]);
const UPDATES: usize = 0x237_0F50;

extern "system" fn updated() {
    // SAFETY: the engine's function, without arguments, on the thread that calls it; and then ours on the same one.
    unsafe {
        std::mem::transmute::<usize, extern "system" fn()>(BASE_OF_LIST.load(Relaxed) + UPDATES)();
        after();
    }
}

/// On unless `LARP_STREET_LAMPS=0`.
fn wanted() -> bool {
    !std::env::var("LARP_STREET_LAMPS").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off"))
}

/// The program, if this is on.
static BASE: AtomicUsize = AtomicUsize::new(0);
/// The title's clock.
static CLOCK: AtomicUsize = AtomicUsize::new(0);

/// How far the evening is, of one: nought by day. By the title's own hour, minute and second.
fn evening([hour, minute, second]: [i32; 3]) -> f32 {
    if !(0..24).contains(&hour) || !(0..60).contains(&minute) || !(0..60).contains(&second) {
        return 0.0;
    }
    let hour = hour as f32 + minute as f32 / 60.0 + second as f32 / 3600.0;
    smooth(((hour - 12.0).abs() - 5.0) / 2.0)
}

/// `clock`: where the title keeps its time of day; nought: this build's is not known.
///
/// # Safety
/// The program of this build is mapped at `base`, and nothing of it runs yet.
pub unsafe fn install(hash: &str, base: usize) {
    let Some(clock) = larp_game::hooks::hooks(hash).and_then(|h| h.weather).map(|w| base + w.globals.clock) else { return };
    if hash != crate::poolfix::image::BUILD || !wanted() {
        return;
    }
    // SAFETY: by contract.
    if let Err(why) = unsafe { all_join(base) } {
        tracing::warn!("street lamps: the distant ones stay out, for they would take the place of others: {why}");
        return;
    }
    CLOCK.store(clock, Relaxed);
    BASE.store(base, Relaxed);
    tracing::info!("street lamps: the distant ones light the street too (LARP_STREET_LAMPS=0: as the game has them)");
}

#[repr(C, align(16))]
#[derive(Default)]
struct Vector([f32; 4]);

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// How much of its light a lamp gets whose distance has this square, with things drawn `drawn` times as far out.
fn share(square: f32, drawn: f32) -> f32 {
    let drawn = if drawn.is_finite() { drawn.clamp(0.25, 4.0) } else { 1.0 };
    let [from, to] = NEAR.map(|d| (d * drawn).powi(2));
    smooth((END - square.sqrt()) / FADE) * smooth((square - from) / (to - from))
}

/// The table has no models, so a lamp is known by its light: colour, power and kind, as the lamps' own have them. (Not those without current,
/// spots, traffic lights and what moves.)
fn is_lamp(rgb: u32, power: f32, preset: u16) -> bool {
    match (rgb, preset) {
        (0xffe5f2ff, 0) => matches!(power, 64.0 | 120.0 | 218.0 | 250.0 | 500.0),
        (0xffffddcb, 0) => (power - 368.63).abs() < 0.01,
        // Amber ones on divided streets, and lilac ones of paths.
        (0xff0e89ff, 7) => power == 800.0,
        (0xfff2e1ff, 7) => power == 160.0,
        (0xff57a7ff, 7) => power == 636.0,
        (0xff005aff, 6) | (0xffd7fff9, 0) => power == 325.0,
        (0xfff2e1ff, 4) => power == 500.0,
        (0xffd0fff0, 0) => power == 320.0,
        (0xffb5f6ff, 0) => power == 40.0,
        _ => false,
    }
}

/// The lamps of a tile, by their numbers in it, and what they were found in: another tile there is looked through anew.
#[derive(Default)]
struct Tile {
    of: [usize; 4],
    lamps: Vec<u16>,
}

impl Tile {
    /// # Safety
    /// `data` is a tile of the engine's with `n` lights, and this is its thread.
    unsafe fn find(&mut self, data: usize, n: usize, id: usize) {
        // SAFETY: the caller's; each list is looked at before it is read.
        unsafe {
            let of = [data, get::<usize>(data), n, id];
            if self.of == of {
                return;
            }
            self.of = [0; 4];
            self.lamps.clear();
            let list = |k: usize| get::<usize>(data + 16 * k);
            if [0, 1, 2, 6, 8, 9, 10].iter().any(|&k| usize::from(get::<u16>(data + 16 * k + 8)) != n || list(k) == 0) {
                return;
            }
            let (rgb, power, flags, preset, kind, extra) = (list(1), list(2), list(6), list(8), list(9), list(10));
            self.lamps.extend((0..n).filter(|&j| {
                get::<u8>(kind + j) == 1
                    && get::<u8>(extra + j) == 0
                    && get::<u16>(flags + 2 * j) == 0
                    && is_lamp(get(rgb + 4 * j), get(power + 4 * j), get(preset + 2 * j))
            }).map(|j| j as u16));
            self.of = of;
        }
    }
}

/// Behind the engine's own update: lights for the lamps the camera may see.
///
/// # Safety
/// The engine runs, and this is its thread that updates the weather.
unsafe fn after() {
    static TILES: Mutex<Vec<Tile>> = Mutex::new(Vec::new());
    /// How far they reach out now.
    static REACH: Mutex<f32> = Mutex::new(0.0);
    let base = BASE.load(Relaxed);
    OURS.store(0, Relaxed);
    if base == 0 {
        return;
    }
    // SAFETY: a variable of the mapped program's: weekday, day, month, year, and then these.
    let evening = evening(unsafe { get::<[i32; 3]>(CLOCK.load(Relaxed) + 16) });
    if evening == 0.0 {
        return;
    }
    // SAFETY: the table the engine's own distant lights are drawn from, on the thread that changes it, and its functions with their signatures.
    unsafe {
        let table = base + rva::TILES;
        let (most, count, rows) = (get::<u32>(table), get::<u32>(table + 4), get::<usize>(table + 8));
        if get::<u8>(base + rva::READY) != 1 || count == 0 || count > most || most > 65535 || rows == 0 {
            return;
        }
        let camera_at: extern "system" fn(&mut Vector) = std::mem::transmute(base + rva::CAMERA_AT);
        let camera_turn: extern "system" fn(&mut Vector, i32) = std::mem::transmute(base + rva::CAMERA_TURN);
        let camera_angle: extern "system" fn() -> f32 = std::mem::transmute(base + rva::CAMERA_ANGLE);
        let light: extern "system" fn(&Vector, i32, i32, i32, f32, f32) = std::mem::transmute(base + rva::LIGHT);
        let (mut eye, mut turn) = (Vector::default(), Vector::default());
        camera_at(&mut eye);
        camera_turn(&mut turn, 2);
        let [x, y, z, _] = eye.0;
        let ((sp, cp), (sy, cy)) = (turn.0[0].sin_cos(), turn.0[2].sin_cos());
        let half = (camera_angle().clamp(5.0, 160.0).to_radians() * 0.5).tan();
        let drawn = get::<f32>(base + rva::DRAWN);
        let mut tiles = TILES.lock().unwrap_or_else(PoisonError::into_inner);
        tiles.resize_with(count as usize, Tile::default);
        let mut seen: Vec<(f32, Vector, u32, f32)> = Vec::new();
        for (i, tile) in tiles.iter_mut().enumerate() {
            let row = rows + i * 64;
            let data = get::<usize>(row + 32);
            let n = if data == 0 { 0 } else { usize::from(get::<u16>(data + 88)) };
            if n == 0 {
                continue;
            }
            tile.find(data, n, get::<u32>(row + 48) as usize);
            for j in tile.lamps.iter().map(|&j| usize::from(j)) {
                let [a, b, c] = get::<[f32; 3]>(tile.of[1] + j * 12);
                let (dx, dy, dz) = (a - x, b - y, c - z);
                let share = share(dx * dx + dy * dy + dz * dz, drawn);
                if share == 0.0 {
                    continue;
                }
                // A wide cone: with room for a camera on its side, a wide screen and the light's own size.
                let ahead = dy * cy - dx * sy;
                let (depth, side, up) = (ahead * cp + dz * sp, dx * cy + dy * sy, dz * cp - ahead * sp);
                if depth < -15.0 || side * side + up * up > ((depth + 15.0) * half * 3.0 + 15.0).powi(2) {
                    continue;
                }
                // (Less where it covers few pixels.)
                let covers = 1.0 / (1.0 + (dx * dx + dy * dy + dz * dz) * half * half / 1_300_000.0);
                let rgb = get::<u32>(get::<usize>(data + 16) + 4 * j);
                let power = get::<f32>(get::<usize>(data + 32) + 4 * j);
                seen.push(((dx * dx + dy * dy + dz * dz).sqrt(), Vector([a, b, c, 0.0]), rgb, power * 0.65 * share * covers * evening));
            }
        }
        // The nearest of them, as many as others leave room for. The farthest of those fade, and how far that is changes slowly.
        let room = (PLACES - SPARE).saturating_sub(OTHERS.load(Relaxed));
        seen.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        let mut reach = REACH.lock().unwrap_or_else(PoisonError::into_inner);
        *reach += (until(seen.iter().map(|s| s.0), room) - *reach) * 0.08;
        let before = get::<u32>(base + rva::LISTED);
        for (far, at, rgb, power) in seen.iter().take(room) {
            let of = |shift: u32| (rgb >> shift & 255) as i32;
            // (Out to the end they fade by themselves, in `share`.)
            let fades = if *reach > END - 1.0 { 1.0 } else { smooth((*reach - far) / (*reach * 0.3).max(1.0)) };
            if fades > 0.0 {
                // (Whom it is for is not said, so the rays leave it out: hundreds would put all others out of their list.)
                light(at, of(0), of(8), of(16), 12.0, power * fades);
            }
        }
        OURS.store(get::<u32>(base + rva::LISTED).saturating_sub(before) as usize, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// # Safety
    /// There is room for a `T` at `at`.
    unsafe fn put<T>(at: usize, value: T) {
        // SAFETY: by contract.
        unsafe { (at as *mut T).write_unaligned(value) }
    }

    #[test]
    fn the_close_model_and_the_end_take_over_smoothly() {
        let at = |far: f32| share(far * far, 1.0);
        // (A close lamp shines by itself up to 60 m: none shines twice, and none is left without.)
        assert_eq!([20.0, 40.0, 52.0].map(at), [0.0; 3]);
        assert!(at(60.0) > 0.4 && at(60.0) < 0.7);
        assert_eq!([66.5, 100.0, 650.0].map(at), [1.0; 3]);
        assert!(at(750.0) > 0.4 && at(750.0) < 0.6);
        assert_eq!(at(900.0), 0.0);
        // With things drawn half as far again, or through a scope, the close ones end farther out.
        assert_eq!([share(75.0 * 75.0, 1.5), share(105.0 * 105.0, 1.5), share(100.0 * 100.0, 2.0)], [0.0, 1.0, 0.0]);
        assert_eq!(share(100.0 * 100.0, f32::NAN), 1.0);
    }

    /// With the engine's own list and functions: 330 of our lamps far off are in it, and then 150 of a hotel's come.
    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn a_hotels_lamps_all_come_in_though_the_list_is_nearly_full() {
        const LIST_AT: usize = 0x6b5_2050;
        const SCORES: usize = 0x895_8dd4;
        const LAMP: usize = 0x3d0;
        extern "system" fn copy(to: *mut u8, from: *const u8, n: usize) -> *mut u8 {
            // SAFETY: as the engine calls it.
            unsafe { std::ptr::copy(from, to, n) };
            to
        }
        let mut real = crate::real::Real::new();
        real.of_thread()[0x1454] = 7;
        // (What the program has from Windows to copy and to move.)
        for at in [0x679_4358, 0x679_4360] {
            real.put(at, copy as *const () as usize);
        }
        // SAFETY: a copy of the program, of which nothing runs but what this test calls.
        unsafe { all_join(real.base) }.unwrap();
        let run = |ours: bool| {
            let list = vec![0u128; PLACES * LAMP / 16];
            let mut rows = vec![0u128; PLACES * ROW / 16];
            let mut far = vec![0u64; PLACES];
            let first = rows.as_mut_ptr() as usize;
            for i in 0..PLACES {
                // SAFETY: rows of this test's own.
                unsafe {
                    put(first + i * ROW, 1000.0 + i as f32);
                    put(first + i * ROW + NUMBER, if i < 150 { (149 - i) as u32 } else { u32::MAX });
                }
                far[i] = u64::from((100.0 + i as f32).to_bits()) << 32;
            }
            real.put(LIST_AT, list.as_ptr());
            real.put(rva::LOCK, 0xffff_ffff_0000_0000u64);
            real.put(rva::LOCK + 16, 0u32);
            real.put(rva::CITY, PLACES as u32);
            real.put(rva::CITY_AT, first);
            real.put(rva::CITY_FAR, far.as_ptr());
            real.put(rva::LISTED, 0u32);
            real.put(SCORES + 0xc00, 0u32);
            real.put(SCORES + 0xc04, 1u8);
            let lamp = [0u128; LAMP / 16];
            // SAFETY: the engine's functions, with a lamp and lists of this test's own.
            let put_in: extern "system" fn(usize, f32) -> i32 = unsafe { std::mem::transmute(real.base + rva::PUT) };
            let join: extern "system" fn() = if ours { joins } else { unsafe { std::mem::transmute::<usize, extern "system" fn()>(real.base + rva::JOIN) } };
            OURS.store(330, Relaxed);
            let took = real.run(|| {
                (0..330).for_each(|i| _ = put_in(lamp.as_ptr() as usize, 5000.0 + i as f32));
                let start = std::time::Instant::now();
                join();
                start.elapsed()
            });
            // SAFETY: the list this test made.
            let hotels = (0..PLACES).filter(|i| unsafe { get::<f32>(list.as_ptr() as usize + i * LAMP) } >= 1000.0).count();
            (real.get::<u32>(rva::LISTED), hotels, real.get::<u64>(rva::LOCK) >> 32, took)
        };
        let (engines, ours) = (run(false), run(true));
        assert_eq!((engines.0, engines.1), (384, 54), "as the engine has it: it stops where the list is full");
        assert_eq!((ours.0, ours.1, ours.2), (384, 150, 0xffff_ffff));
        assert_eq!(OTHERS.load(Relaxed), 383);
    }

    #[test]
    fn others_have_their_places_first() {
        assert_eq!([needed(100, 300), needed(300, 100), needed(0, 0), needed(384, 500)], [300, 299, 0, 384]);
        let lamps = |n: usize| (0..n).map(|i| i as f32);
        // Room for all; for some, which end before the room does; for none.
        assert_eq!([until(lamps(80), 100), until(lamps(200), 100), until(lamps(200), 0), until(lamps(0), 0)], [END, 80.0, 0.0, END]);
    }

    #[test]
    fn the_lamps_light_up_in_the_evening_only() {
        assert_eq!([12, 17, 18, 19, 23, 2].map(|h| evening([h, 0, 0])), [0.0, 0.0, 0.5, 1.0, 1.0, 1.0]);
        assert_eq!(evening([99, 0, 0]), 0.0);
    }

    #[test]
    fn only_lamps_are_lamps() {
        assert!(is_lamp(0xffe5f2ff, 218.0, 0) && is_lamp(0xff0e89ff, 800.0, 7));
        assert!(!is_lamp(0xffe5f2ff, 0.0, 0) && !is_lamp(0xff0e89ff, 800.0, 0) && !is_lamp(0xff0000ff, 218.0, 0));
    }

    #[test]
    fn a_tiles_lamps_are_found_once() {
        let positions = [[1.0f32, 2.0, 3.0]; 3];
        let (rgb, power) = ([0xffe5f2ffu32, 0xffe5f2ff, 0xff0000ff], [218.0f32, 218.0, 218.0]);
        let (flags, preset, kind, extra) = ([0u16, 1, 0], [0u16; 3], [1u8; 3], [0u8; 3]);
        let mut data = [0u64; 12 + 12];
        let lists = [(0, positions.as_ptr() as u64), (1, rgb.as_ptr() as u64), (2, power.as_ptr() as u64), (6, flags.as_ptr() as u64), (8, preset.as_ptr() as u64), (9, kind.as_ptr() as u64), (10, extra.as_ptr() as u64)];
        for (k, at) in lists {
            data[2 * k] = at;
            data[2 * k + 1] = 3;
        }
        let mut tile = Tile::default();
        // SAFETY: lists of three, as they say.
        unsafe { tile.find(data.as_ptr() as usize, 3, 7) };
        assert_eq!(tile.lamps, [0]);
        // SAFETY: as above.
        unsafe { tile.find(data.as_ptr() as usize, 2, 7) };
        assert!(tile.lamps.is_empty(), "lists of another length are not read");
    }
}
