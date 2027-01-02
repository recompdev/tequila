//! For the scenes of tests: the traffic. `record` writes where the title's own drivers go while the player's car is on its line, `traffic` has a fixed set
//! of vehicles go the same ways by the same clock, so that every run meets the same vehicle at the same place in the same second. Also what else of the
//! world has to be the same in every run and from every save: the clock's rate, the date and the weather.

use super::*;
use std::collections::HashMap;
use std::io::Write;

/// The title's vehicles (1.0.2.1): a pointer to the pool's header.
const VEHICLES: usize = 0xABB_E8C8;
/// How often a vehicle's place is written, and how far from the player it may be.
const EVERY: f32 = 0.09;
const REACH: f32 = 330.0;
/// Two places of a way further apart in time than this: the vehicle was not there in between.
const GAP: f32 = 1.0;
/// Further from its place than this a vehicle is put there, else it drives there.
const ASTRAY: f32 = 6.0;
/// From here on, in metres from the player, a vehicle is set on its way frame by frame.
const FAR: f32 = 35.0;
/// A vehicle nobody needs now waits this far over the player's car. (Under the ground the title takes it away.)
const ABOVE: f32 = 150.0;
/// A vehicle nearer than this to the player's car is told to let it through.
const THROUGH: f32 = 45.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Place {
    t: f32,
    at: [f32; 3],
    /// In degrees.
    turn: [f32; 3],
}

struct Slot {
    model: u64,
    siren: bool,
    /// It stands at the first place of its way, without a driver and unlit.
    parked: bool,
    way: Vec<Place>,
    vehicle: Option<[u64; 2]>,
    /// What the title calls it.
    name: Option<u32>,
    tries: u32,
    /// On the road now, else waiting out of sight.
    out: bool,
    moved: Option<Instant>,
    put: u32,
    /// The furthest it was from its way, near the player.
    off: f32,
    brakes: bool,
    /// Not seen to move by its speed so far; where it was to be then, and for how many frames it has moved since.
    led: bool,
    put_at: Option<[f32; 3]>,
    moves: u32,
    /// Its population type before it was told to stay.
    was: Option<u32>,
}

#[derive(Default)]
struct Replay {
    slots: Vec<Slot>,
    /// By the place of the junction.
    lights: HashMap<[i32; 2], Vec<(f32, Light)>>,
    /// The models of all of them, asked for at once and held until the last vehicle is made.
    models: Vec<Box<[u64; 4]>>,
    begun: Option<Instant>,
    /// The slot whose vehicle is being made.
    making: Option<usize>,
    built: bool,
    /// How many the title still has.
    there: usize,
    ticked: Option<Instant>,
    /// The drive has begun.
    going: bool,
    /// One of its vehicles had to wait for a place among the title's cars.
    full: bool,
    /// Of the vehicles near the player, each counted once a frame: those that moved by themselves, and those that were put on their way.
    near: [u32; 2],
    /// The others near the car, by the slot of the pool and its flags: the handle; none: not to be had, as of then.
    others: HashMap<(usize, u32), (Option<[u64; 2]>, Instant)>,
    /// Every vehicle the title has, by the slot of the pool and its flags.
    all: HashMap<(usize, u32), Whose>,
}

/// Whose a vehicle is, as far as that is known.
#[derive(Clone, Copy, PartialEq)]
enum Whose {
    /// It has not moved from where it was first seen: parked, for all one knows.
    Stands([f32; 3]),
    /// The recorded traffic's, or the player's.
    Ours,
    /// The title's own, in the traffic though none is wanted; out of sight.
    Hidden,
}

struct Record {
    out: std::io::BufWriter<std::fs::File>,
    next: Option<f32>,
    /// The handle of the vehicle in a slot of the pool, by the slot and its flags.
    known: HashMap<(usize, u32), ([u64; 2], u64)>,
    lines: usize,
    said: Option<Instant>,
    /// The last written of each junction.
    lights: HashMap<[i32; 2], (f32, Light)>,
}

/// The traffic lights of a junction: each phase has its time in a cycle that begins again and again.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Light {
    /// In milliseconds: how long the cycle is, and how far it was.
    cycle: u32,
    at: u32,
    /// All of them are red, whatever the phase.
    red: bool,
}

/// Where it is this much later.
fn later(l: &Light, s: f32) -> u32 {
    ((i64::from(l.at) + (f64::from(s) * 1000.0) as i64).rem_euclid(i64::from(l.cycle))) as u32
}

/// The title's junctions with lights near the player (1.0.2.1). It counts a clock of its own on from where each junction's cycle began.
const JUNCTIONS: usize = 0xA18_4040;
const JUNCTION: usize = 0xC70;
const LIGHTS_CLOCK: usize = 0xA95_5174;
/// The title's reading of that clock, and of how far a cycle is.
const LIGHTS_CLOCK_CODE: (usize, &str) = (0x4FD_53C0, "8B 05 AE FD 97 05 C3");
const LIGHTS_AT_CODE: (usize, &str) = (0x51E_BB90, "56 57 48 83 EC 28 89 D6 89 CF E8 ?? ?? ?? ?? 01 F0 31 D2 F7 F7");

fn junctions() -> impl Iterator<Item = (usize, [i32; 2], Light)> {
    use direct::read;
    let known = [LIGHTS_CLOCK_CODE, LIGHTS_AT_CODE].iter().all(|(at, code)| direct::code_at(*at, code));
    let clock = read::<u32>(direct::base() + LIGHTS_CLOCK).filter(|_| known);
    (0..0x80).filter_map(move |n| {
        let j = direct::base() + JUNCTIONS + n * JUNCTION;
        if read::<i16>(j + 0xBE0)? == -1 || read::<u32>(j + 0x754)? < 2 {
            return None;
        }
        let cycle = read::<u32>(j + 0xBE4).filter(|c| (1000..1_000_000).contains(c))?;
        let at = clock?.wrapping_add(read::<u32>(j + 0xBE8)?) % cycle;
        let [x, y] = read::<[f32; 2]>(j + 0xC00)?;
        Some((j, [x.round() as i32, y.round() as i32], Light { cycle, at, red: read::<u8>(j + 0xC48)? == 1 }))
    })
}

/// `SECONDS light X Y CYCLE AT RED` for each junction whose lights do not go on as they did.
fn lights_seen(out: &mut impl Write, before: &mut HashMap<[i32; 2], (f32, Light)>, went: f32) -> usize {
    let mut lines = 0;
    for (_, place, now) in junctions() {
        let goes_on = before.get(&place).is_some_and(|(t, l)| {
            let off = later(l, went - t).abs_diff(now.at);
            l.cycle == now.cycle && l.red == now.red && off.min(l.cycle - off) < 150
        });
        if !goes_on {
            before.insert(place, (went, now));
            lines += usize::from(writeln!(out, "{went:.4} light {} {} {} {} {}", place[0], place[1], now.cycle, now.at, u8::from(now.red)).is_ok());
        }
    }
    lines
}

/// The lights go as they did when the traffic was recorded.
fn lights(of: &HashMap<[i32; 2], Vec<(f32, Light)>>, clock: f32) {
    if of.is_empty() {
        return;
    }
    let Some(time) = direct::read::<u32>(direct::base() + LIGHTS_CLOCK) else { return };
    for (j, place, _) in junctions() {
        let Some(all) = of.get(&place) else { continue };
        // (Before the first of it: as that one was then.)
        let (t, l) = all[all.partition_point(|(t, _)| *t <= clock).saturating_sub(1)];
        let begin = (i64::from(later(&l, clock - t)) - i64::from(time)).rem_euclid(i64::from(l.cycle)) as u32;
        // As if a script had asked for no phase in particular, without an end: the cars waiting do not change the phase then.
        let kept = if l.red { 0x0001_0001 } else { 1 };
        // SAFETY: a junction of the title's own array, `junctions` read these fields just now.
        unsafe {
            ((j + 0xBE4) as *mut u32).write_volatile(l.cycle);
            ((j + 0xBE8) as *mut u32).write_volatile(begin);
            ((j + 0xC34) as *mut u32).write_volatile(0);
            ((j + 0xC38) as *mut u32).write_volatile(0);
            ((j + 0xC30) as *mut u32).write_volatile(kept);
        }
    }
}

/// The phase the lights are in this far into a cycle, and how long its green lasts yet; none: they are yellow. `greens`: how long each phase's is.
fn phase(greens: &[f32], mut s: f32) -> Option<(usize, f32, f32)> {
    for (n, green) in greens.iter().enumerate() {
        if s < *green {
            return Some((n, s, green - s));
        }
        s -= green + 3.5;
        if s < 0.0 {
            return None;
        }
    }
    None
}

/// The next junction ahead, for a car that stands here: its lights go on to the next phase, by way of yellow, once this one has had its few seconds.
/// Each phase only once while the car stands (`done`): one that comes again is as long as it is, for among them is the green of the car's own queue.
pub(super) fn lights_change(at: [f32; 3], yaw: f32, done: &mut Vec<([i32; 2], usize)>) {
    use direct::read;
    let ahead = |place: [i32; 2]| {
        let (x, y) = (place[0] as f32 - at[0], place[1] as f32 - at[1]);
        let (on, beside) = (y * yaw.cos() - x * yaw.sin(), x * yaw.cos() + y * yaw.sin());
        (on > 0.0 && on < 70.0 && beside.abs() < on.max(15.0)).then_some(on)
    };
    let next = junctions().filter_map(|(j, place, l)| Some((ahead(place)?, j, place, l))).min_by(|a, b| a.0.total_cmp(&b.0));
    let Some((_, j, place, l)) = next.filter(|(.., l)| !l.red) else { return };
    let count = read::<u32>(j + 0x754).unwrap_or(0).min(16) as usize;
    let greens: Vec<f32> = (0..count).filter_map(|n| read::<f32>(j + 0x758 + n * 0x18)).collect();
    let Some((n, had, left)) = phase(&greens, l.at as f32 / 1000.0).filter(|(_, had, left)| *had > 6.0 && *left > 1.0) else { return };
    if done.contains(&(place, n)) {
        return;
    }
    let Some(begin) = read::<u32>(j + 0xBE8) else { return };
    done.push((place, n));
    tracing::info!("lights: at {} {} phase {n} of {count} ends after {had:.0} s, {left:.0} s early", place[0], place[1]);
    // SAFETY: a junction of the title's own array, `junctions` read this field just now.
    unsafe { ((j + 0xBE8) as *mut u32).write_volatile((begin + (left * 1000.0) as u32) % l.cycle) };
}

/// The lights are the title's again.
fn lights_let_go(of: &HashMap<[i32; 2], Vec<(f32, Light)>>) {
    for (j, _, _) in junctions().filter(|(_, place, _)| of.contains_key(place)) {
        // SAFETY: as in `lights`.
        unsafe { ((j + 0xC30) as *mut u32).write_volatile(0) };
    }
}

static REPLAY: Mutex<Option<Replay>> = Mutex::new(None);
/// The traffic asked for, until the title's thread takes it. (That one has `REPLAY` out for the length of its turn and puts it back: a traffic put
/// there meanwhile was lost, and the one before went on.)
static NEXT: Mutex<Option<Option<Replay>>> = Mutex::new(None);
/// The vehicles of the traffic taken are still being made. Read and written with `NEXT` locked.
static BUILDING: AtomicBool = AtomicBool::new(false);
static RECORD: Mutex<Option<Record>> = Mutex::new(None);
/// Milliseconds a minute of the title's clock lasts; the day, the month and the year; whether the weather stays.
static WORLD: Mutex<Vec<World>> = Mutex::new(Vec::new());

pub enum World {
    Rate(u32),
    Date(u32, u32, u32),
    Weather(bool),
}

pub fn world(what: World) {
    WORLD.lock().unwrap_or_else(|e| e.into_inner()).push(what);
}

pub fn record(file: &str) -> Result<(), String> {
    let out = std::fs::File::create(file).map_err(|e| format!("{file}: {e}"))?;
    *RECORD.lock().unwrap_or_else(|e| e.into_inner()) = Some(Record { out: std::io::BufWriter::new(out), next: None, known: HashMap::new(), lines: 0, said: None, lights: HashMap::new() });
    Ok(())
}

/// `car MODEL [siren|parked]` begins a vehicle, the lines `SECONDS X Y Z PITCH ROLL YAW` after it are its way. `light SECONDS X Y CYCLE AT RED`: from then on
/// the lights of the junction at X Y are this far (milliseconds) in a cycle this long.
fn parse(text: &str) -> Result<Replay, String> {
    parse_after(Vec::new(), text)
}

fn slot(model: u64, kind: Option<&str>) -> Slot {
    Slot { model, siren: kind == Some("siren"), parked: kind == Some("parked"), way: Vec::new(), vehicle: None, name: None, tries: 0, out: false, moved: None, put: 0, off: 0.0, brakes: false, led: true, put_at: None, moves: 0, was: None }
}

/// The places before the first `car` belong to the last of `slots`. A number that is none (`nan`, `inf`) would go on into the title's physics: refused.
fn parse_after(mut slots: Vec<Slot>, text: &str) -> Result<Replay, String> {
    let mut lights: HashMap<[i32; 2], Vec<(f32, Light)>> = HashMap::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let wrong = || format!("line {}: `{line}` is neither a car nor a place", n + 1);
        if let Some(car) = line.strip_prefix("car ") {
            let mut words = car.split_whitespace();
            let model = words.next().and_then(|m| u64::from_str_radix(m.trim_start_matches("0x"), 16).ok()).ok_or_else(wrong)?;
            slots.push(slot(model, words.next()));
            continue;
        }
        if let Some(light) = line.strip_prefix("light ") {
            let v: Vec<f64> = light.split_whitespace().map_while(|w| w.parse().ok()).collect();
            let &[t, x, y, cycle, at, red] = v.as_slice() else { return Err(wrong()) };
            let all = lights.entry([x as i32, y as i32]).or_default();
            if [t, x, y, at, red].iter().any(|n| !n.is_finite()) || !(1000.0..=f64::from(u32::MAX)).contains(&cycle) || all.last().is_some_and(|(before, _)| *before >= t as f32) {
                return Err(wrong());
            }
            all.push((t as f32, Light { cycle: cycle as u32, at: at as u32, red: red != 0.0 }));
            continue;
        }
        let v: Vec<f32> = line.split_whitespace().map_while(|w| w.parse().ok().filter(|n: &f32| n.is_finite())).collect();
        let (&[t, x, y, z, pitch, roll, yaw], Some(slot)) = (v.as_slice(), slots.last_mut()) else { return Err(wrong()) };
        if slot.way.last().is_some_and(|p| p.t >= t) {
            return Err(format!("line {}: {t} s is not after the place before it", n + 1));
        }
        slot.way.push(Place { t, at: [x, y, z], turn: [pitch, roll, yaw] });
    }
    if slots.is_empty() { Err("no car in it".into()) } else { Ok(Replay { slots, lights, ..Default::default() }) }
}

#[cfg(test)]
pub(super) fn check(text: &str) -> Result<(), String> {
    parse(text).map(drop)
}

/// The vehicles of the traffic before are used again where the model is the same, and the others wait out of sight: made anew they would only add up.
fn take_over(now: &mut Replay, before: Vec<Slot>) {
    for old in before.into_iter().filter(|s| s.vehicle.is_some()) {
        match now.slots.iter_mut().find(|s| s.vehicle.is_none() && (s.model, s.siren) == (old.model, old.siren)) {
            Some(s) => (s.vehicle, s.name) = (old.vehicle, old.name),
            None => now.slots.push(Slot { way: Vec::new(), moved: None, ..old }),
        }
    }
}

/// The traffic of `file`; none: no more of it.
pub fn traffic(file: Option<&str>) -> Result<(), String> {
    let on = match file {
        None => None,
        Some(file) => {
            let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
            Some(parse(&text).map_err(|e| format!("{file}: {e}"))?)
        }
    };
    drive::look_on(false);
    *NEXT.lock().unwrap_or_else(|e| e.into_inner()) = Some(on);
    Ok(())
}

/// The traffic asked for takes the place of the one before.
fn change() {
    let mut on = {
        let mut next = NEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Some(on) = next.take() else { return };
        BUILDING.store(on.is_some(), Ordering::Relaxed);
        on
    };
    let mut now = REPLAY.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(before) = now.take() {
        lights_let_go(&before.lights);
        if let Some(on) = on.as_mut() {
            take_over(on, before.slots);
        }
    }
    *now = on;
}

pub(super) fn idle() -> bool {
    REPLAY.lock().unwrap_or_else(|e| e.into_inner()).is_none()
        && NEXT.lock().unwrap_or_else(|e| e.into_inner()).is_none()
        && RECORD.lock().unwrap_or_else(|e| e.into_inner()).is_none()
        && WORLD.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
}

/// Its vehicles are still being made.
pub(super) fn building() -> bool {
    let next = NEXT.lock().unwrap_or_else(|e| e.into_inner());
    next.as_ref().is_some_and(|on| on.is_some()) || BUILDING.load(Ordering::Relaxed)
}

/// Which of the traffic's vehicles is being made.
pub(super) fn making() -> Option<usize> {
    REPLAY.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|r| r.making)
}

/// The vehicles there were before the title made one more.
static BEFORE: Mutex<std::collections::BTreeSet<(usize, u32)>> = Mutex::new(std::collections::BTreeSet::new());

pub(super) fn before_made() {
    // (The handle of one that is gone may be the next one's.)
    if let Some(r) = REPLAY.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        let all = r.slots.iter().filter(|s| s.vehicle.is_some()).count();
        for s in r.slots.iter_mut().filter(|s| s.vehicle.is_some_and(|v| !truthy(ent(N::DoesEntityExist, v, &[])))) {
            s.vehicle = None;
        }
        let left = r.slots.iter().filter(|s| s.vehicle.is_some()).count();
        if left < all {
            tracing::info!("traffic: {} of its {all} vehicles are gone", all - left);
        }
    }
    *BEFORE.lock().unwrap_or_else(|e| e.into_inner()) = vehicles().unwrap_or_default().into_iter().map(|(slot, flag, ..)| (slot, flag)).collect();
}

/// The one of this model that came since then. By its place alone one of the traffic's that waits out of sight could be taken for it.
pub(super) fn just_made(model: u64) -> Option<[u64; 2]> {
    let before = BEFORE.lock().unwrap_or_else(|e| e.into_inner());
    vehicles()?.into_iter().filter(|(slot, flag, ..)| !before.contains(&(*slot, *flag))).filter_map(|(.., entity)| direct::handle_of(entity)).find(|&v| !has(v) && ent(N::GetEntityModel, v, &[]).is_some_and(|m| m[0] == model))
}

/// How many the traffic has.
pub(super) fn count() -> usize {
    REPLAY.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map_or(0, |r| r.slots.iter().filter(|s| s.vehicle.is_some()).count())
}

/// What the title calls the player's car that was there when the last traffic was made; 0: none.
static CAR: AtomicU32 = AtomicU32::new(0);

/// The player gets another car: the one from the scene before goes. Where the new one did not come and is made `again`, one of the traffic's goes too:
/// the title may have no room for one more in a full street.
pub(super) fn the_last_car_goes(again: bool) {
    let car = CAR.swap(0, Ordering::Relaxed);
    if car != 0 {
        direct::make_way(car);
    }
    if !again {
        return;
    }
    let mut on = REPLAY.lock().unwrap_or_else(|e| e.into_inner());
    let Some(s) = on.as_mut().and_then(|r| spare(&mut r.slots)) else { return };
    if s.name.take().is_some_and(direct::make_way) {
        tracing::info!("traffic: a {:#x} makes way for the player's car", s.model);
        // (One that has a way in the traffic that is coming is made anew there.)
        (s.vehicle, s.tries, s.moved) = (None, if s.way.is_empty() { 3 } else { 0 }, None);
    }
}

/// The one of the traffic that is missed least: it waits out of sight, and has no way in this traffic, if there is such a one.
fn spare(slots: &mut [Slot]) -> Option<&mut Slot> {
    slots.iter_mut().filter(|s| s.vehicle.is_some() && s.name.is_some()).min_by_key(|s| (s.out, !s.way.is_empty()))
}

/// How many vehicles the title has, its own too.
pub(super) fn in_all() -> usize {
    vehicles().map_or(0, |v| v.len())
}

/// A car asked for waits unless this many places are free: its own, and the ten the title keeps.
const PLACES_NEEDED: u32 = 11;

/// How many vehicles have to go, of a list with `size` places of which `used` are taken: none while the one asked for has its place. Else a
/// twentieth of the list more than it needs, for the title asks for cars of its own in the same moment.
fn too_many(size: u32, used: u32) -> usize {
    let free = size.saturating_sub(used);
    if size == 0 || free >= PLACES_NEEDED { 0 } else { (PLACES_NEEDED + size.div_ceil(20) - free) as usize }
}

/// Which of them can go, the least missed first: those without a way in this traffic; then, unless it is being made, those that wait out of
/// sight; and before the drive also those that stand on the road.
fn can_go(slots: &[Slot], building: bool, under_way: bool) -> Vec<usize> {
    let rank = |s: &Slot| if s.way.is_empty() { 0 } else if !s.out { 1 } else { 2 };
    let last = if building { 0 } else if under_way { 1 } else { 2 };
    let mut all: Vec<usize> = (0..slots.len()).filter(|&i| slots[i].vehicle.is_some() && slots[i].name.is_some() && rank(&slots[i]) <= last).collect();
    all.sort_by_key(|&i| rank(&slots[i]));
    all
}

/// One of a traffic's vehicles often has to wait for a moment, and one of the old ones goes for it anyway: no more of them go until it has waited this
/// long. And where none is left to go, it is not waited for any longer than that.
const WAITS: Duration = Duration::from_secs(1);
const WAITS_IN_VAIN: Duration = Duration::from_secs(3);

/// The vehicle asked for has not come for so long. If that is because the title's list for cars is full, some of the recorded traffic's go: those of
/// the part before, which wait to be used again, have filled it. `LARP_SCENE_ROOM=0`: they all stay. False: there will be no place for it.
pub(super) fn make_room(now: Instant, waited: Duration) -> bool {
    static ON: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| std::env::var("LARP_SCENE_ROOM").map_or(true, |v| v.trim() != "0"));
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut on = REPLAY.lock().unwrap_or_else(|e| e.into_inner());
    let Some(r) = on.as_mut().filter(|_| *ON) else { return true };
    let Some((size, used)) = direct::places() else { return true };
    let many = too_many(size, used);
    if many == 0 || r.making.is_some() && !r.full && waited < WAITS {
        return true;
    }
    let all = can_go(&r.slots, r.making.is_some(), drive::under_way().is_some());
    if let Some(i) = r.making {
        r.full = true;
        if all.is_empty() && waited >= WAITS_IN_VAIN {
            tracing::warn!("traffic: no place for vehicle {i} {:#x}: {used} of the title's {size} for cars are taken, and none of the traffic can go", r.slots[i].model);
            r.slots[i].tries = 3;
            return false;
        }
    }
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    // (Those that were taken away keep their places for some frames.)
    if all.is_empty() || last.is_some_and(|t| now.duration_since(t) < Duration::from_millis(300)) {
        return true;
    }
    *last = Some(now);
    let (mut gone, mut missed) = (0, 0);
    for i in all.into_iter().take(many) {
        let s = &mut r.slots[i];
        if s.name.take().is_some_and(direct::take_away) {
            gone += 1;
            missed += usize::from(!s.way.is_empty());
        }
        (s.vehicle, s.moved, s.out, s.tries) = (None, None, false, 3);
    }
    r.there = r.there.saturating_sub(gone);
    if gone > 0 {
        tracing::info!("traffic: {used} of the title's {size} places for cars are taken, too many for one more: {gone} vehicles go, {missed} of them with a way in this traffic");
    }
    true
}

/// What the title calls the vehicle just made.
pub(super) fn called(v: [u64; 2], name: Option<u32>) {
    if let Some(r) = REPLAY.lock().unwrap_or_else(|e| e.into_inner()).as_mut()
        && let Some(s) = r.slots.iter_mut().find(|s| s.vehicle == Some(v))
    {
        s.name = name;
    }
}

/// It is one of the traffic's.
pub(super) fn has(v: [u64; 2]) -> bool {
    REPLAY.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|r| r.slots.iter().any(|s| s.vehicle == Some(v)))
}

/// The vehicle just made; true: it is the traffic's.
pub(super) fn made(v: [u64; 2]) -> bool {
    let mut on = REPLAY.lock().unwrap_or_else(|e| e.into_inner());
    let Some(r) = on.as_mut() else { return false };
    let Some(i) = r.making.take() else { return false };
    r.slots[i].vehicle = Some(v);
    true
}

/// Where a vehicle with this way is at `t`, and how fast it moves; none: not there then.
fn place(way: &[Place], t: f32) -> Option<(Place, [f32; 3])> {
    let i = way.partition_point(|p| p.t <= t);
    let (a, b) = (way.get(i.checked_sub(1)?)?, way.get(i)?);
    let long = b.t - a.t;
    if long > GAP {
        return None;
    }
    let k = (t - a.t) / long;
    let speed = std::array::from_fn(|n| (b.at[n] - a.at[n]) / long);
    let turned = |n: usize| a.turn[n] + ((b.turn[n] - a.turn[n] + 540.0).rem_euclid(360.0) - 180.0) * k;
    Some((Place { t, at: std::array::from_fn(|n| a.at[n] + (b.at[n] - a.at[n]) * k), turn: std::array::from_fn(turned) }, speed))
}

fn set_at(v: [u64; 2], at: [f32; 3]) {
    let p = v3(at);
    ent(N::SetEntityCoordsNoOffset, v, &[p[0], p[1], 0, 0, 0, f(-1.0)]);
}

fn set_turn(v: [u64; 2], degrees: [f32; 3]) {
    let r = v3(degrees.map(f32::to_radians));
    ent(N::SetEntityRotation, v, &[r[0], r[1], 2, 1]);
}

/// Where a vehicle is at a time, and how it moves there: metres a second, and radians a second around the axes of the world.
pub(super) struct Pose {
    pub at: [f32; 3],
    /// In degrees.
    pub turn: [f32; 3],
    pub speed: [f32; 3],
    pub spin: [f32; 3],
}

/// Between two places the curve that also passes the ones beside them (Catmull-Rom, by the times): no kink in it and no jump of the speed.
fn curve(p: [f32; 4], t: [f32; 4], at: f32) -> (f32, f32) {
    let long = t[2] - t[1];
    let slope = |a: usize, b: usize| if t[b] - t[a] > 1e-4 { (p[b] - p[a]) / (t[b] - t[a]) } else { (p[2] - p[1]) / long };
    let (m1, m2) = (slope(0, 2) * long, slope(1, 3) * long);
    let k = (at - t[1]) / long;
    let (k2, k3) = (k * k, k * k * k);
    let value = (2.0 * k3 - 3.0 * k2 + 1.0) * p[1] + (k3 - 2.0 * k2 + k) * m1 + (3.0 * k2 - 2.0 * k3) * p[2] + (k3 - k2) * m2;
    let rate = ((6.0 * k2 - 6.0 * k) * p[1] + (3.0 * k2 - 4.0 * k + 1.0) * m1 + (6.0 * k - 6.0 * k2) * p[2] + (3.0 * k2 - 2.0 * k) * m2) / long;
    (value, rate)
}

/// `of` in degrees, less than half a turn away from `from`.
fn unwound(from: f32, of: f32) -> f32 {
    from + (of - from + 540.0).rem_euclid(360.0) - 180.0
}

/// A turn in degrees around the axes of a vehicle's rotation (pitch, roll, yaw), as one in radians around those of the world.
fn around(turn: [f32; 3], by: [f32; 3]) -> [f32; 3] {
    let ((sp, cp), (sy, cy)) = (turn[0].to_radians().sin_cos(), turn[2].to_radians().sin_cos());
    let [p, r, y] = by.map(f32::to_radians);
    [p * cy - r * cp * sy, p * sy + r * cp * cy, y + r * sp]
}

/// Where a vehicle with this way is at `t`; none: not there then.
pub(super) fn pose(way: &[Place], t: f32) -> Option<Pose> {
    let i = way.partition_point(|p| p.t <= t);
    let (b, c) = (way.get(i.checked_sub(1)?)?, way.get(i)?);
    if c.t - b.t > GAP {
        return None;
    }
    let beside = |n: Option<usize>, to: &Place| n.and_then(|n| way.get(n)).filter(|p| (p.t - to.t).abs() <= GAP).copied().unwrap_or(*to);
    let four = [beside(i.checked_sub(2), b), *b, *c, beside(Some(i + 1), c)];
    let times = four.map(|p| p.t);
    let at: [_; 3] = std::array::from_fn(|n| curve(four.map(|p| p.at[n]), times, t));
    let turn: [_; 3] = std::array::from_fn(|n| curve(four.map(|p| unwound(b.turn[n], p.turn[n])), times, t));
    let lies = turn.map(|q| q.0);
    Some(Pose { at: at.map(|q| q.0), turn: lies, speed: at.map(|q| q.1), spin: around(lies, turn.map(|q| q.1)) })
}

/// The way of the player's car, if the file is one: `SECONDS X Y Z PITCH ROLL YAW` a line.
pub(super) fn own(text: &str) -> Result<Option<Vec<Place>>, String> {
    let first = text.lines().map(|l| l.split('#').next().unwrap_or("").trim()).find(|l| !l.is_empty());
    if first.is_none_or(|l| l.split_whitespace().count() != 7) {
        return Ok(None);
    }
    Ok(parse_after(vec![slot(0, None)], text)?.slots.pop().map(|s| s.way))
}

/// How much of the gas and of the brake it takes to be as fast as the way says a moment from now.
pub(super) fn pedals(way: &[Place], t: f32) -> (f32, f32) {
    let pace = |t: f32| pose(way, t).map(|p| p.speed[0].hypot(p.speed[1]));
    let (Some(now), Some(then)) = (pace(t), pace(t + 0.3)) else { return (0.0, 0.0) };
    let more = (then - now) / 0.3;
    if more < -0.7 { (0.0, (-more / 8.0).min(1.0)) } else if now < 0.3 && then < 0.3 { (0.0, 0.0) } else { ((0.2 + more / 5.0).clamp(0.0, 1.0), 0.0) }
}

/// Moves the vehicle as the pose does, by its speed and its spin: the title's physics takes it there, with its wheels on the ground. What is missing
/// is made up for within some frames; where that is too much it is put there. How far it was off, and whether it was put; none: there is no such vehicle.
pub(super) fn keep(v: [u64; 2], want: &Pose, put: bool) -> Option<(f32, bool)> {
    let (at, turn) = (to_v3(&ent(N::GetEntityCoords, v, &[0])?), to_v3(&ent(N::GetEntityRotation, v, &[2])?).map(f32::to_degrees));
    let off: [f32; 3] = std::array::from_fn(|n| want.at[n] - at[n]);
    let turned: [f32; 3] = std::array::from_fn(|n| unwound(0.0, want.turn[n] - turn[n]));
    let far = off.iter().map(|o| o * o).sum::<f32>().sqrt();
    let put = put || far > 2.5 || turned.iter().any(|t| t.abs() > 25.0);
    let (mut speed, mut spin) = (want.speed, want.spin);
    if put {
        set_at(v, want.at);
        set_turn(v, want.turn);
    } else {
        let back = around(turn, turned);
        for n in 0..3 {
            speed[n] += off[n] * 5.0;
            spin[n] += back[n] * 5.0;
        }
    }
    let (speed, spin) = (v3(speed), v3(spin));
    ent(N::SetEntityVelocity, v, &[speed[0], speed[1]]);
    ent(N::SetEntityAngularVelocity, v, &[spin[0], spin[1]]);
    Some((far, put))
}

/// On the road, or waiting: unseen, still and in nobody's way.
fn show(s: &Slot, v: [u64; 2], on: bool) {
    ent(N::FreezeEntityPosition, v, &[u64::from(!on)]);
    // (Its first argument is whether there is a collision, for all its name.)
    ent(N::SetEntityCompletelyDisableCollision, v, &[u64::from(on), 0]);
    ent(N::SetEntityVisible, v, &[u64::from(on)]);
    ent(N::SetVehicleEngineOn, v, &[u64::from(on), 1, 0]);
    // (1: off, 2: on. The title itself puts them on at night only for a vehicle with a driver.)
    ent(N::SetVehicleLights, v, &[1 + u64::from(on)]);
    if s.siren {
        ent(N::SetVehicleSpecialLights, v, &[u64::from(on)]);
        ent(N::SetVehicleSiren, v, &[u64::from(on)]);
        ent(N::SetSirenWithNoDriver, v, &[u64::from(on)]);
    }
    if on {
        // (Without this the title goes on with less than its whole physics, and the vehicle does not move by its speed.)
        ent(N::SetDisableSuperdummy, v, &[1]);
        ent(N::SetEntityFadeIn, v, &[]);
    }
}

/// Who sits there, as far as the title knows.
fn seated(v: [u64; 2], seat: i32) -> Option<[u64; 2]> {
    let who = ent(N::GetPedInVehicleSeat, v, &[u64::from(seat as u32)]).map(|p| [p[0], p[1]]).filter(|p| p[0] != 0)?;
    truthy(ent(N::DoesEntityExist, who, &[])).then_some(who)
}

fn play(r: &mut Replay, t: &mut Thread, c: &Ctx, now: Instant) {
    if !r.built {
        if t.spawning.is_some() {
            return;
        }
        if r.begun.is_none() {
            r.begun = Some(now);
            if let Some(car) = direct::keep_the_last() {
                CAR.store(car, Ordering::Relaxed);
            }
            r.models = r.slots.iter().map(|s| s.model).collect::<std::collections::BTreeSet<_>>().into_iter().filter_map(direct::ask).collect();
        }
        // One taken over from the traffic before may be gone by now: made anew if it has a way in this one, else done with.
        for s in r.slots.iter_mut().filter(|s| s.vehicle.is_some_and(|v| !truthy(ent(N::DoesEntityExist, v, &[])))) {
            tracing::info!("traffic: a {:#x} from before is gone{}", s.model, if s.way.is_empty() { "" } else { ", made anew" });
            (s.vehicle, s.name, s.moved) = (None, None, None);
            if s.way.is_empty() {
                s.tries = 3;
            }
        }
        // (Asked for and not come: once more, a few times.)
        r.making = None;
        for s in r.slots.iter_mut().filter(|s| s.moved.is_none()) {
            let Some(v) = s.vehicle else { continue };
            s.was = direct::stays(v);
            ent(N::SetEntityInvincible, v, &[1]);
            show(s, v, false);
            s.moved = Some(now - Duration::from_secs(10));
        }
        if let Some(i) = r.slots.iter().position(|s| s.vehicle.is_none() && s.tries < 3) {
            r.slots[i].tries += 1;
            r.making = Some(i);
            // (Beyond some 150 the title makes no more: for each new one goes one that has no way in this traffic.)
            if let Some(old) = r.slots.iter_mut().find(|s| s.way.is_empty() && s.vehicle.is_some() && s.name.is_some())
                && old.name.take().is_some_and(direct::make_way)
            {
                old.vehicle = None;
                old.tries = 3;
            }
            let said = direct::spawn(t, r.slots[i].model);
            if said != "trainer.done.spawning" {
                tracing::warn!("traffic: vehicle {i} {:#x}: {said}", r.slots[i].model);
                r.slots[i].tries = 3;
                r.making = None;
            }
        } else {
            r.built = true;
            r.models.drain(..).for_each(direct::let_go);
            tracing::info!("traffic: after {:.1} s {} of {} vehicles are there, {} in all, of the types {:?}", r.begun.map_or(0.0, |b| now.duration_since(b).as_secs_f32()), r.slots.iter().filter(|s| s.vehicle.is_some()).count(), r.slots.iter().filter(|s| s.vehicle.is_some() || !s.way.is_empty()).count(), vehicles().map_or(0, |v| v.len()), r.slots.iter().map(|s| s.was).collect::<std::collections::BTreeSet<_>>());
        }
    }
    let there = r.slots.iter().filter(|s| s.vehicle.is_some_and(|v| truthy(ent(N::DoesEntityExist, v, &[])))).count();
    if there < r.there {
        tracing::warn!("traffic: only {there} vehicles exist, there were {}", r.there);
        let clock = drive::under_way().map_or(0.0, |d| d.as_secs_f32());
        let home = ent(N::GetEntityCoords, c.veh.unwrap_or(c.ped), &[0]).map_or([0.0; 3], |r| to_v3(&r));
        for (i, s) in r.slots.iter().enumerate().filter(|(_, s)| s.vehicle.is_some_and(|v| !truthy(ent(N::DoesEntityExist, v, &[])))) {
            let at = place(&s.way, clock).map(|(p, _)| (p.at, (p.at[0] - home[0]).hypot(p.at[1] - home[1])));
            tracing::warn!("traffic: vehicle {i} {:#x} is gone at {clock:.1} s; on the road: {}, its place and how far off that is: {at:?}", s.model, s.out);
        }
    }
    r.there = there;
    let under_way = drive::under_way();
    let clock = under_way.map_or(0.0, |d| d.as_secs_f32());
    lights(&r.lights, clock);
    let Some(home) = ent(N::GetEntityCoords, c.veh.unwrap_or(c.ped), &[0]).map(|r| to_v3(&r)) else { return };
    let start = under_way.is_some() && !std::mem::replace(&mut r.going, under_way.is_some());
    let step = r.ticked.replace(now).map_or(0.033, |t| now.duration_since(t).as_secs_f32()).clamp(0.005, 0.2);
    // Recorded together they do not meet; along a line of its own the player's car goes through them.
    let recorded = drive::recorded();
    if let Some(car) = c.veh.filter(|_| under_way.is_some() && !recorded) {
        others_let_through(r, car, home, now);
    }
    if recorded && r.built {
        hide_the_titles(r, c);
    }
    for (i, s) in r.slots.iter_mut().enumerate() {
        let (Some(v), Some(moved)) = (s.vehicle, s.moved) else { continue };
        if !truthy(ent(N::DoesEntityExist, v, &[])) {
            continue;
        }
        if let Some(stands) = s.way.first().filter(|_| s.parked && r.built) {
            if !std::mem::replace(&mut s.out, true) {
                show(s, v, true);
                ent(N::SetVehicleEngineOn, v, &[0, 1, 0]);
                ent(N::SetVehicleLights, v, &[1]);
                set_at(v, stands.at);
                set_turn(v, stands.turn);
                ent(N::FreezeEntityPosition, v, &[1]);
            }
            continue;
        }
        let Some((want, speed)) = place(&s.way, clock).filter(|_| r.built) else {
            if std::mem::take(&mut s.out) {
                show(s, v, false);
            }
            if now.duration_since(moved) > Duration::from_secs(1) {
                s.moved = Some(now);
                // (Apart from each other.)
                set_at(v, [home[0] + (i % 8) as f32 * 9.0 - 32.0, home[1] + (i / 8) as f32 * 9.0 - 32.0, home[2] + ABOVE]);
            }
            continue;
        };
        let speed = if under_way.is_some() { speed } else { [0.0; 3] };
        let Some(at) = ent(N::GetEntityCoords, v, &[0]).map(|r| to_v3(&r)) else { continue };
        let off: [f32; 3] = std::array::from_fn(|n| want.at[n] - at[n]);
        let first = !std::mem::replace(&mut s.out, true);
        if first {
            show(s, v, true);
        }
        if recorded {
            if first || start {
                ent(N::FreezeEntityPosition, v, &[u64::from(under_way.is_none())]);
            }
            let Some(mut want) = pose(&s.way, clock) else { continue };
            if under_way.is_none() {
                (want.speed, want.spin) = ([0.0; 3], [0.0; 3]);
            }
            let far = (want.at[0] - home[0]).hypot(want.at[1] - home[1]) > FAR;
            // Whether it moves by its speed, or falls behind: only counted.
            let pace = speed.iter().map(|n| n * n).sum::<f32>();
            if first {
                (s.led, s.moves) = (true, 0);
            } else if s.led {
                if let Some(put) = s.put_at.filter(|_| pace > 4.0) {
                    let went = (0..3).map(|n| (at[n] - put[n]) * speed[n]).sum::<f32>() / pace;
                    s.moves = if went > 0.4 * step { s.moves + 1 } else { 0 };
                }
                s.led = s.moves < 4;
            } else {
                let off = off.iter().map(|n| n * n).sum::<f32>().sqrt();
                s.led = off > 0.8;
                if s.led {
                    s.moves = 0;
                }
                if !far {
                    s.off = s.off.max(off);
                    s.put += u32::from(s.led);
                }
            }
            if !far {
                r.near[usize::from(s.led)] += 1;
            }
            // Put there only as it comes, and where it is far off: a vehicle that is put every frame never gets to move by itself, and its wheels stand still.
            keep(v, &want, first);
            s.put_at = s.led.then_some(want.at);
            let (_, brake) = pedals(&s.way, clock);
            let brakes = brake > 0.0 || want.speed[0].hypot(want.speed[1]) < 0.3;
            if brakes != s.brakes || first {
                s.brakes = brakes;
            }
            ent(N::SetVehicleBrakeLights, v, &[u64::from(brakes)]);
            continue;
        }
        // (Until the drive begins they stand: the road under those far off is not there yet.)
        if first || start {
            ent(N::FreezeEntityPosition, v, &[u64::from(under_way.is_none())]);
        }
        // (Lasts until it is taken back: asked for once as it comes onto the road, and again as the car sets off.)
        if let Some(car) = c.veh.filter(|_| first || start) {
            let_through(v, car);
        }
        let astray = off.iter().map(|o| o * o).sum::<f32>() > ASTRAY * ASTRAY;
        // (Far off the title moves nothing by its speed.)
        let far = (want.at[0] - home[0]).hypot(want.at[1] - home[1]) > FAR;
        if first || astray || far {
            set_at(v, want.at);
            s.put += u32::from(!first && !far);
        }
        set_turn(v, want.turn);
        // Back on its way within some frames, however long they are.
        let k = (0.25 / step).min(5.0);
        let mut go = if first { speed } else { std::array::from_fn(|n| speed[n] + (off[n] * k).clamp(-12.0, 12.0)) };
        // (The way is that of another model's middle: its own wheels find the ground.)
        if off[2].abs() < 1.0 {
            go[2] = speed[2] - 0.6;
        }
        let go = v3(go);
        ent(N::SetEntityVelocity, v, &[go[0], go[1]]);
    }
}

/// The vehicle and the player's car go through each other. What the car touches is not the same in two runs, and a car that was hit is somewhere else
/// from then on, as is everything that follows it. (The title keeps up to twenty of these with the first of the two: the many are that one.)
fn let_through(v: [u64; 2], car: [u64; 2]) {
    if v != car {
        ent(N::SetEntityNoCollisionEntity, v, &[car[0], car[1], 0]);
    }
}

/// The same for the title's own near the car, parked ones for the most part.
fn others_let_through(r: &mut Replay, car: [u64; 2], home: [f32; 3], now: Instant) {
    for (slot, flag, at, entity) in vehicles().unwrap_or_default() {
        if (at[0] - home[0]).hypot(at[1] - home[1]) > THROUGH || (at[2] - home[2]).abs() > THROUGH {
            continue;
        }
        let key = (slot, flag);
        let stale = r.others.get(&key).is_none_or(|(v, then)| v.is_none() && now.duration_since(*then) > Duration::from_millis(500));
        if stale {
            let v = direct::handle_of(entity);
            r.others.insert(key, (v, now));
            if let Some(v) = v {
                let_through(v, car);
            }
        }
    }
}

/// How far up the title's own go, in metres.
const AWAY: f32 = 1000.0;

/// With all its densities at none the title still puts cars into the traffic, others in every run. Out of sight with those: whatever is neither
/// of the recording nor the player's, and moves; where the recording has parked ones too, also whatever stands. (Hidden where it is its driver would still be seen, sitting in the air.)
fn hide_the_titles(r: &mut Replay, c: &Ctx) {
    for density in super::TRAFFIC_DENSITY {
        call(density, &[f(0.0)]);
    }
    let parked = r.slots.iter().any(|s| s.parked && !s.way.is_empty());
    let all = vehicles().unwrap_or_default();
    let mut before = std::mem::take(&mut r.all);
    for (slot, flag, at, entity) in all {
        let key = (slot, flag);
        let mut whose = before.remove(&key).unwrap_or(Whose::Stands(at));
        if let Whose::Stands(first) = whose
            && (parked || (0..3).map(|n| (at[n] - first[n]).powi(2)).sum::<f32>() > 1.0)
            && let Some(v) = direct::handle_of(entity)
        {
            let ours = c.veh == Some(v) || drive::is_its_car(v) || r.slots.iter().any(|s| s.vehicle == Some(v));
            whose = if ours { Whose::Ours } else { Whose::Hidden };
            if !ours {
                ent(N::FreezeEntityPosition, v, &[1]);
                ent(N::SetEntityCompletelyDisableCollision, v, &[0, 0]);
                ent(N::SetEntityVisible, v, &[0]);
                set_at(v, [at[0], at[1], at[2] + AWAY]);
                let model = ent(N::GetEntityModel, v, &[]).map_or(0, |m| m[0]);
                tracing::debug!("traffic: one of the title's own, {model:#x} of type {}, at {:.0} {:.0} {:.0}: hidden", direct::population(entity), at[0], at[1], at[2]);
            }
        }
        // (Every time: the title seats its people after it has made the vehicle, and shows both again as it likes.)
        if matches!(whose, Whose::Hidden) && let Some(v) = direct::handle_of(entity) {
            ent(N::SetEntityVisible, v, &[0]);
            for who in (-1..3).filter_map(|seat| seated(v, seat)) {
                ent(N::SetEntityVisible, who, &[0]);
                ent(N::SetEntityCompletelyDisableCollision, who, &[0, 0]);
            }
        }
        r.all.insert(key, whose);
    }
}

/// A vehicle the title has: its slot in the pool, the flags of that, where it is, and where in memory.
type There = (usize, u32, [f32; 3], usize);

fn vehicles() -> Option<Vec<There>> {
    use direct::read;
    let head = read::<usize>(direct::base() + VEHICLES).filter(|&p| direct::plausible(p))?;
    let (items, size, most) = (read::<usize>(head)?, read::<u32>(head + 8)? as usize, read::<u32>(head + 12)? as usize);
    let (flags, mask) = (read::<usize>(head + 40)?, read::<u32>(head + 48)?);
    if size != 0x100 || most > 4096 {
        return None;
    }
    Some(
        (0..most)
            .filter_map(|i| {
                let flag = read::<u32>(flags + i * 4).filter(|f| !f & mask == 0)?;
                let [x, y, z, sector] = read::<[u32; 4]>(items + i * size + 0x70)?;
                let near = |v: u32, s: i16| f32::from_bits(v) + 32.0 * f32::from(s);
                Some((i, flag, [near(x, sector as i16), near(y, (sector >> 16) as i16), f32::from_bits(z)], items + i * size))
            })
            .collect(),
    )
}

fn write(r: &mut Record, c: &Ctx, now: Instant) {
    let Some(t) = drive::under_way() else { return };
    let went = t.as_secs_f32();
    if r.next.is_some_and(|n| went < n) {
        return;
    }
    r.next = Some(went + EVERY);
    r.lines += lights_seen(&mut r.out, &mut r.lights, went);
    let Some(home) = ent(N::GetEntityCoords, c.veh.unwrap_or(c.ped), &[0]).map(|r| to_v3(&r)) else { return };
    let Some(all) = vehicles() else { return };
    let (mut near, mut nameless) = (0, 0);
    for &(slot, flag, at, entity) in &all {
        if (at[0] - home[0]).hypot(at[1] - home[1]) > REACH {
            continue;
        }
        near += 1;
        // (Without its handle neither the model nor the rotation is to be had.)
        let known = r.known.get(&(slot, flag)).copied().or_else(|| {
            let v = direct::handle_of(entity)?;
            let known = (v, ent(N::GetEntityModel, v, &[])?[0]);
            r.known.insert((slot, flag), known);
            Some(known)
        });
        nameless += usize::from(known.is_none());
        let turn = known.and_then(|(v, _)| ent(N::GetEntityRotation, v, &[2])).map_or("? ? ?".into(), |t| {
            let t = to_v3(&t).map(f32::to_degrees);
            format!("{:.2} {:.2} {:.2}", t[0], t[1], t[2])
        });
        // (`me`: the player's car. The last number: who put it there, 5 for the traffic.)
        let name = if known.is_some_and(|(v, _)| c.veh == Some(v)) { "me".into() } else { format!("{slot}.{flag:x}") };
        let done = writeln!(r.out, "{went:.4} {name} {:x} {:.3} {:.3} {:.3} {turn} {}", known.map_or(0, |k| k.1), at[0], at[1], at[2], direct::population(entity));
        r.lines += usize::from(done.is_ok());
    }
    if r.said.is_none_or(|s| now.duration_since(s) > Duration::from_secs(5)) {
        r.said = Some(now);
        let _ = r.out.flush();
        tracing::info!("record: {:.0} s, {} vehicles, {near} near, {nameless} of them of an unknown model, {} places", t.as_secs_f32(), all.len(), r.lines);
    }
}

pub(super) fn frame(t: &mut Thread, c: &Ctx, now: Instant) {
    for what in std::mem::take(&mut *WORLD.lock().unwrap_or_else(|e| e.into_inner())) {
        match what {
            World::Rate(ms) => call(N::SetMillisecondsPerGameMinute, &[u64::from(ms)]),
            World::Date(d, m, y) => call(N::SetClockDate, &[u64::from(d), u64::from(m), u64::from(y)]),
            World::Weather(stays) => {
                crate::engine::weather::keep(stays);
                call(N::SetWeatherTypeFrozen, &[u64::from(stays)])
            }
        };
    }
    change();
    // (Taken out meanwhile: `direct::spawn` and the drive look here as well.)
    let on = REPLAY.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(mut r) = on {
        play(&mut r, t, c, now);
        if r.built {
            // (One asked for meanwhile is in `NEXT`: that counts as being made by itself.)
            let _next = NEXT.lock().unwrap_or_else(|e| e.into_inner());
            BUILDING.store(false, Ordering::Relaxed);
        }
        *REPLAY.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
    }
    if let Some(r) = RECORD.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        write(r, c, now);
    }
}

/// How often a vehicle of the traffic had to be put on its way.
pub fn told() -> Option<String> {
    let on = REPLAY.lock().unwrap_or_else(|e| e.into_inner());
    let r = on.as_ref()?;
    let put: Vec<_> = r.slots.iter().enumerate().filter(|(_, s)| s.put > 0).map(|(i, s)| format!("{i}:{}", s.put)).collect();
    let known = r.others.values().filter(|(v, _)| v.is_some()).count();
    Some(format!(
        "{} on the road, at most {:.2} m off their ways, put back {}, near: {} moved, {} put; of the title's own {} let the car through, {} could not be told to",
        r.slots.iter().filter(|s| s.out).count(),
        r.slots.iter().map(|s| s.off).fold(0.0, f32::max),
        if put.is_empty() { "none".into() } else { put.join(" ") },
        r.near[0],
        r.near[1],
        known,
        r.others.len() - known
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_players_car_takes_the_place_of_one_that_waits_unseen() {
        let mut r = parse("car 1\n0 0 0 0 0 0 0\ncar 2\n0 0 0 0 0 0 0\ncar 3\n0 0 0 0 0 0 0\ncar 4\n0 0 0 0 0 0 0\n").unwrap();
        assert!(spare(&mut r.slots).is_none(), "none of them is made yet");
        for (i, s) in r.slots.iter_mut().enumerate() {
            (s.vehicle, s.name, s.out) = (Some([1 + i as u64, 0]), Some(i as u32), i < 2);
        }
        r.slots[3].way.clear();
        let mut next = || spare(&mut r.slots).map(|s| { s.name = None; s.model });
        assert_eq!([next(), next(), next(), next(), next()], [Some(4), Some(3), Some(1), Some(2), None]);
    }

    #[test]
    fn a_traffic_asked_for_during_the_turn_of_the_one_before_is_not_lost() {
        let file = std::env::temp_dir().join(format!("tequila-traffic-{}.txt", std::process::id()));
        std::fs::write(&file, "car 2\n0 0 0 0 0 0 0\n").unwrap();
        let old = parse("car 1\n0 0 0 0 0 0 0\n").unwrap();
        // The title's thread has the old one out; the scene asks for the next; the old one is put back.
        assert!(REPLAY.lock().unwrap().is_none() && !building());
        traffic(file.to_str()).unwrap();
        assert!(building() && !idle());
        *REPLAY.lock().unwrap() = Some(old);
        change();
        assert!(building() && REPLAY.lock().unwrap().as_ref().is_some_and(|r| r.slots[0].model == 2));
        traffic(None).unwrap();
        assert!(building(), "the one before is still being made until the title's thread takes the change");
        change();
        assert!(!building() && REPLAY.lock().unwrap().is_none());
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn room_is_made_only_for_a_car_that_has_no_place_and_by_the_least_missed() {
        // Measured: with 139 of 150 taken the car comes, with 140 it waits for good.
        assert_eq!([0, 97, 139, 140, 150, 151].map(|used| too_many(150, used)), [0, 0, 0, 9, 19, 19]);
        assert_eq!((too_many(0, 0), too_many(300, 200)), (0, 0), "no list yet, and a longer one");
        let mut slots = parse("car 1\n0 0 0 0 0 0 0\ncar 2\n9 0 0 0 0 0 0\ncar 3\ncar 4\ncar 5\n").unwrap().slots;
        for (i, s) in slots.iter_mut().enumerate() {
            (s.vehicle, s.name) = (Some([i as u64 + 1, 0]), Some(i as u32));
        }
        slots[0].out = true;
        // One that is not there, and one the title's name of which is not known.
        slots[3].vehicle = None;
        slots[4].name = None;
        assert_eq!(can_go(&slots, true, false), [2], "one that the traffic being made needs stays");
        assert_eq!(can_go(&slots, false, true), [2, 1], "none vanishes from the road during the drive");
        assert_eq!(can_go(&slots, false, false), [2, 1, 0]);
        assert!(can_go(&[], false, false).is_empty());
    }

    #[test]
    fn a_number_that_is_none_never_reaches_the_title() {
        for wrong in ["nan", "inf", "-inf", "1e99"] {
            assert!(parse(&format!("car 1\n0 {wrong} 0 0 0 0 0\n")).is_err(), "a place: {wrong}");
            assert!(parse(&format!("car 1\n{wrong} 0 0 0 0 0 0\n")).is_err(), "a time: {wrong}");
            assert!(parse(&format!("light 0 1 2 {wrong} 0 0\ncar 1\n0 0 0 0 0 0 0\n")).is_err(), "a light: {wrong}");
            assert!(own(&format!("0 0 0 0 0 0 0\n1 {wrong} 0 0 0 0 0\n")).is_err_and(|e| e.contains("line 2")), "the player's car: {wrong}");
        }
    }

    #[test]
    fn a_vehicle_is_where_its_way_says_and_nowhere_in_a_gap() {
        let r = parse("light 2 -5 7 40000 39000 0\n# two\ncar 0x1f siren\n0 0 0 5 0 0 170\n1 10 0 5 0 0 -170\n4 50 0 5 0 0 0\n4.5 50 2 5 0 0 0\ncar 2a parked\n").unwrap();
        let (l, slots) = (&r.lights[&[-5, 7]], r.slots);
        assert_eq!((l.len(), later(&l[0].1, 0.5), later(&l[0].1, 3.0), later(&l[0].1, -40.0)), (1, 39500, 2000, 39000));
        assert_eq!((slots.len(), slots[0].model, slots[0].siren, slots[1].model, slots[1].siren), (2, 0x1f, true, 0x2a, false));
        assert!(!slots[0].parked && slots[1].parked);
        let (p, speed) = place(&slots[0].way, 0.5).unwrap();
        assert_eq!((p.at, p.turn[2], speed), ([5.0, 0.0, 5.0], 180.0, [10.0, 0.0, 0.0]));
        assert!(place(&slots[0].way, 2.0).is_none() && place(&slots[0].way, 5.0).is_none() && place(&slots[1].way, 0.0).is_none());
        assert_eq!((phase(&[12.0, 12.0], 5.0), phase(&[12.0, 12.0], 13.0), phase(&[12.0, 12.0], 16.5)), (Some((0, 5.0, 7.0)), None, Some((1, 1.0, 11.0))));
        // Round a bend at an even pace: neither the speed nor the spin jumps, and it stays on it.
        let bend: Vec<Place> = (0..60).map(|n| n as f32 * 0.2).map(|t| Place { t, at: [30.0 * (t / 3.0).cos(), 30.0 * (t / 3.0).sin(), 5.0], turn: [0.0, 0.0, unwound(0.0, (t / 3.0).to_degrees())] }).collect();
        for n in 10..1000 {
            let p = pose(&bend, n as f32 * 0.011).unwrap();
            assert!((p.at[0].hypot(p.at[1]) - 30.0).abs() < 0.01 && (p.speed[0].hypot(p.speed[1]) - 10.0).abs() < 0.1 && (p.spin[2] - 1.0 / 3.0).abs() < 0.01, "{n} {:?} {:?}", p.speed, p.spin);
        }
        assert!(own("0 1 2 3 0 0 0\n0.2 1 2 3 0 0 0").unwrap().is_some() && own("1 2 3 40").unwrap().is_none());
        // Pitched up while it heads west: the turn is around the north.
        let a = around([0.0, 0.0, 90.0], [10.0, 0.0, 0.0]);
        assert!(a[0].abs() < 1e-6 && (a[1] - 10_f32.to_radians()).abs() < 1e-6);
        assert!(parse("1 2 3 4 5 6 7").is_err() && parse("car zz").is_err() && parse("").is_err());
        assert!(parse("car 1\n1 0 0 0 0 0 0\n1 0 0 0 0 0 0").is_err());
    }
}
