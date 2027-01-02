//! For the scenes of tests: the player's car along a recorded line. It is steered with the
//! title's own control, so its physics, its camera and its motion vectors are the title's.

use super::*;

pub(super) struct Drive {
    line: Vec<[f32; 3]>,
    /// Km/h at each point, if the line says so; `speed` is then the most.
    pace: Vec<f32>,
    speed: f32,
    at: usize,
    began: Option<Instant>,
    said: Instant,
    /// Times it was put back on the line, and when last.
    put: u32,
    put_at: Option<Instant>,
    last: Option<(Instant, f32)>,
    /// `timed`: how far along the line (metres) the car should be by now, whatever held it up. The same second is then the same place in every run.
    goal: Option<f32>,
    ticked: Option<Instant>,
    /// Metres from the start of the line to each point.
    along: Vec<f32>,
    /// The most it was away from there, once it was under way.
    late: f32,
}

/// Metres from the first point to each.
fn along(line: &[[f32; 3]]) -> Vec<f32> {
    let mut sum = 0.0;
    line.iter()
        .enumerate()
        .map(|(i, p)| {
            if i > 0 {
                let q = line[i - 1];
                sum += (p[0] - q[0]).hypot(p[1] - q[1]);
            }
            sum
        })
        .collect()
}

/// How fast a car that is `lag` metres behind its time (below 0: ahead) goes where the line says `pace`, in metres a second.
fn catching_up(pace: f32, lag: f32) -> f32 {
    (pace + lag * 0.6).clamp(pace * 0.5, pace * 1.4 + 2.0)
}

/// The place `m` metres along the line.
fn on_line(line: &[[f32; 3]], along: &[f32], m: f32) -> [f32; 3] {
    let i = along.partition_point(|&a| a <= m).clamp(1, line.len() - 1);
    let k = ((m - along[i - 1]) / (along[i] - along[i - 1]).max(0.01)).clamp(0.0, 1.0);
    std::array::from_fn(|n| line[i - 1][n] + (line[i][n] - line[i - 1][n]) * k)
}

/// The player's car on a way that was recorded together with the traffic around it.
struct Follow {
    way: Vec<replay::Place>,
    /// Seconds of the title's own time since it set off; none: not yet.
    went: Option<f32>,
    said: Instant,
    /// The furthest it was from its way, when that was, and how often it was put back on it.
    worst: (f32, f32),
    put: u32,
}

static FOLLOW: Mutex<Option<Follow>> = Mutex::new(None);
/// Seconds of the title's own time since the trip began.
static TRIP_TIME: Mutex<Option<f32>> = Mutex::new(None);

/// Seconds of the title's own time since the traffic set off without the player's car.
static ON_FOOT: Mutex<Option<f32>> = Mutex::new(None);

/// The traffic goes its ways while the player looks on; or no longer.
pub fn look_on(on: bool) {
    *ON_FOOT.lock().unwrap_or_else(|e| e.into_inner()) = on.then_some(0.0);
}

/// Whether there is a time to wait for: of a drive or of the traffic alone.
pub fn has_a_clock() -> bool {
    busy() || ON_FOOT.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

/// The title's own clock when `tick` last looked.
static TIMER: AtomicU32 = AtomicU32::new(0);

/// The time that passed in the title with this frame: what moves by it moves as evenly as the title's own vehicles do, however the frames come.
pub(super) fn tick() {
    // (It comes here twice within a frame.)
    let timer = call(N::GetGameTimer, &[]).map_or(0, |r| r[0] as u32);
    if TIMER.swap(timer, Ordering::Relaxed) == timer {
        return;
    }
    let step = call(N::GetFrameTime, &[]).map_or(0.0, |r| f32::from_bits(r[0] as u32));
    let step = if step.is_finite() { step.clamp(0.0, 0.5) } else { 0.0 };
    if let Some(t) = FOLLOW.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(|f| f.went.as_mut()) {
        *t += step;
    }
    for time in [&TRIP_TIME, &ON_FOOT] {
        if let Some(t) = time.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            *t += step;
        }
    }
}

pub(super) fn follow(c: &Ctx, now: Instant) {
    let mut on = FOLLOW.lock().unwrap_or_else(|e| e.into_inner());
    let Some(d) = on.as_mut() else { return };
    let mut without = WITHOUT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(v) = c.veh else {
        without.get_or_insert(now);
        return;
    };
    *without = None;
    let first = d.went.is_none();
    let went = *d.went.get_or_insert(0.0);
    if first {
        for e in [v, c.ped] {
            ent(N::SetEntityInvincible, e, &[1]);
        }
        ent(N::SetVehicleTyresCanBurst, v, &[0]);
        // (On, as the traffic's: left to the title they were on in one run and off in the next.)
        ent(N::SetVehicleLights, v, &[2]);
    }
    let Some(want) = replay::pose(&d.way, went) else {
        tracing::info!("drive: the end of the way, at most {:.2} m off it (at {:.0} s), put back {} times", d.worst.0, d.worst.1, d.put);
        *on = None;
        return;
    };
    let Some((off, put)) = replay::keep(v, &want, first) else { return };
    if !first {
        d.put += u32::from(put);
        if off > d.worst.0 {
            d.worst = (off, went);
        }
        if off > 0.5 {
            tracing::info!("drive: {went:.2} s, {off:.2} m off its way at {:.1?}{}", want.at, if put { ", put back" } else { "" });
        }
    }
    // What a driver would do for this: for the engine's sound, the lights and the front wheels.
    let pace = want.speed[0].hypot(want.speed[1]);
    let (gas, brake) = replay::pedals(&d.way, went);
    call(N::SetControlValueNextFrame, &[0, u64::from(joaat("INPUT_VEH_ACCELERATE")), f(gas)]);
    ent(N::SetVehicleBrakeLights, v, &[u64::from(brake > 0.0 || pace < 0.3)]);
    if pace > 2.0 {
        call(N::SetControlValueNextFrame, &[0, u64::from(joaat("INPUT_VEH_BRAKE")), f(brake)]);
        // (Left is negative, a turn to the left positive. A wheelbase of 2.9 m, and 35 degrees are the most.)
        let wheel = (want.spin[2] * 2.9 / pace).atan() / 35_f32.to_radians();
        call(N::SetControlValueNextFrame, &[0, u64::from(joaat("INPUT_VEH_MOVE_LR")), f((-wheel).clamp(-1.0, 1.0))]);
    }
    if now.duration_since(d.said) > Duration::from_secs(1) {
        d.said = now;
        tracing::info!("drive: {went:.1} s, at {:.0} {:.0} {:.1}, {:.0} km/h, {off:.2} m off, at most {:.2} m, put back {} times", want.at[0], want.at[1], want.at[2], pace * 3.6, d.worst.0, d.put);
    }
}

static ASKED: Mutex<Option<Option<Drive>>> = Mutex::new(None);
static ON: Mutex<Option<Drive>> = Mutex::new(None);

/// `file`: a line of `x y z` each, in metres. None stops the drive.
pub fn ask(file: Option<(&str, f32, bool)>) -> Result<(), String> {
    look_on(false);
    let drive = match file {
        None => {
            *FOLLOW.lock().unwrap_or_else(|e| e.into_inner()) = None;
            None
        }
        Some((file, kmh, timed)) => {
            let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
            // A recorded way: when it was where, and how it lay there.
            if let Some(way) = replay::own(&text).map_err(|e| format!("{file}: {e}"))? {
                *FOLLOW.lock().unwrap_or_else(|e| e.into_inner()) = Some(Follow { way, went: None, said: Instant::now(), worst: (0.0, 0.0), put: 0 });
                return Ok(());
            }
            let (line, pace): (Vec<[f32; 3]>, Vec<Option<f32>>) = places_of(&text).map_err(|e| format!("{file}: {e}"))?.into_iter().unzip();
            let pace: Vec<f32> = pace.into_iter().flatten().collect();
            let pace = if pace.len() == line.len() { pace } else { Vec::new() };
            if line.len() < 2 {
                return Err(format!("{file}: no line in it"));
            }
            let along = along(&line);
            Some(Drive { goal: timed.then_some(0.0), ticked: None, along, late: 0.0, line, pace, speed: kmh / 3.6, at: 0, began: None, said: Instant::now(), put: 0, put_at: None, last: None })
        }
    };
    *ASKED.lock().unwrap_or_else(|e| e.into_inner()) = Some(drive);
    Ok(())
}

pub(super) fn idle() -> bool {
    FOLLOW.lock().unwrap_or_else(|e| e.into_inner()).is_none() && ASKED.lock().unwrap_or_else(|e| e.into_inner()).is_none() && ON.lock().unwrap_or_else(|e| e.into_inner()).is_none() && !GETTING_IN.load(Ordering::Relaxed) && TRIP.lock().unwrap_or_else(|e| e.into_inner()).is_none() && WALK.lock().unwrap_or_else(|e| e.into_inner()).is_none()
}

pub(super) fn frame(c: &Ctx, now: Instant) {
    let mut on = ON.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(asked) = ASKED.lock().unwrap_or_else(|e| e.into_inner()).take() {
        *on = asked;
    }
    let Some(d) = on.as_mut() else { return };
    let mut without = WITHOUT.lock().unwrap_or_else(|e| e.into_inner());
    let Some(v) = c.veh else {
        without.get_or_insert(now);
        if now.duration_since(d.said) > Duration::from_secs(1) {
            d.said = now;
            tracing::warn!("drive: the player is in no vehicle");
        }
        return;
    };
    *without = None;
    let (Some(at), Some(r)) = (ent(N::GetEntityCoords, v, &[0]), ent(N::GetEntityRotation, v, &[2])) else { return };
    let (at, raw) = (to_v3(&at), to_v3(&r));
    // (The title gives and takes radians.)
    let rot = raw.map(f32::to_degrees);
    let first = d.began.is_none();
    let far = |p: &[f32; 3]| (p[0] - at[0]).hypot(p[1] - at[1]);
    // The nearest point of the next stretch of the line, then one some way ahead of it.
    let reach = if first { d.line.len() } else { (d.at + 40).min(d.line.len()) };
    d.at = (d.at..reach).min_by(|&a, &b| far(&d.line[a]).total_cmp(&far(&d.line[b]))).unwrap_or(d.at);
    let most = d.pace.get(d.at).map_or(d.speed, |k| (k / 3.6).min(d.speed));
    // By the time that has passed, not by the frames: a slow build and a fast one are at the same place in the same second.
    let since = now.duration_since(*d.began.get_or_insert(now)).as_secs_f32();
    let step = d.ticked.replace(now).map_or(0.0, |t| now.duration_since(t).as_secs_f32());
    let mut lag = 0.0;
    if let Some(goal) = d.goal {
        let i = d.along.partition_point(|&m| m < goal).min(d.line.len() - 1);
        let pace = d.pace.get(i).map_or(d.speed, |k| (k / 3.6).min(d.speed));
        let goal = goal + pace * (since / 5.0).min(1.0) * step;
        d.goal = Some(goal);
        lag = goal - d.along[d.at];
        if since > 8.0 {
            d.late = d.late.max(lag.abs());
        }
    }
    let ahead = 6.0 + most * 0.35;
    let Some(to) = d.line[d.at..].iter().find(|p| far(p) >= ahead).copied() else {
        tracing::info!("drive: the end of the line, put back {} times, at most {:.1} m from its time", d.put, d.late);
        *on = None;
        return;
    };
    // By the clock: where it should be now, and the way the line goes there. It cuts no corner then.
    let timed = d.goal.map(|m| (on_line(&d.line, &d.along, m), on_line(&d.line, &d.along, m - 2.0), on_line(&d.line, &d.along, m + 4.0)));
    let (from, to_there) = timed.map_or((at, to), |(_, back, on)| (back, on));
    let yaw = (-(to_there[0] - from[0])).atan2(to_there[1] - from[1]).to_degrees();
    let off = (yaw - rot[2] + 540.0).rem_euclid(360.0) - 180.0;
    let went = since;
    let road = d.line[d.at][2];
    let dt = d.last.map_or(0.0, |(t, _)| now.duration_since(t).as_secs_f32()).clamp(0.0, 0.1);
    let sinking = d.last.filter(|_| dt > 0.0).map_or(0.0, |(_, z)| (at[2] - z) / dt);
    d.last = Some((now, at[2]));
    if first {
        for e in [v, c.ped] {
            ent(N::SetEntityInvincible, e, &[1]);
        }
        ent(N::SetVehicleStrong, v, &[1]);
        ent(N::SetVehicleTyresCanBurst, v, &[0]);
    }
    let lost = lag > 60.0 || timed.is_some_and(|(p, ..)| far(&p) > 12.0) || far(&d.line[d.at]) > 8.0 || (at[2] - road).abs() > 5.0 || rot[0].abs() > 40.0 || rot[1].abs() > 40.0;
    if lost && d.put_at.is_none_or(|t| now.duration_since(t) > Duration::from_millis(700)) {
        if let Some(goal) = d.goal {
            d.at = d.along.partition_point(|&m| m < goal).min(d.line.len() - 1);
        }
        let to = d.line[d.at];
        put(v, [to[0], to[1], to[2] + 0.4]);
        let turn = v3([0.0, 0.0, yaw.to_radians()]);
        ent(N::SetEntityRotation, v, &[turn[0], turn[1], 2, 1]);
        ent(N::SetVehicleFixed, v, &[]);
        d.put += 1;
        d.put_at = Some(now);
        d.last = None;
        tracing::info!("drive: put back at point {}", d.at);
    } else if off.abs() > 1.0 || rot[0].abs() > 10.0 || rot[1].abs() > 8.0 {
        // Turned towards the line no faster than a car turns.
        let level = |a: f32, most: f32| if a.abs() > most { a * 0.8 } else { a };
        let most_turn = if timed.is_some() { 140.0 } else { 80.0 };
        let turn = v3([level(rot[0], 10.0), level(rot[1], 8.0), rot[2] + off.clamp(-most_turn * dt, most_turn * dt)].map(f32::to_radians));
        ent(N::SetEntityRotation, v, &[turn[0], turn[1], 2, 1]);
    }
    let speed = if d.goal.is_some() { catching_up(most, lag) } else { most } * (went / 5.0).min(1.0);
    call(N::SetControlValueNextFrame, &[0, u64::from(joaat("INPUT_VEH_ACCELERATE")), f(1.0)]);
    // (Left is negative, a yaw to the left positive.)
    call(N::SetControlValueNextFrame, &[0, u64::from(joaat("INPUT_VEH_MOVE_LR")), f((-off / 12.0).clamp(-1.0, 1.0))]);
    let long = far(&to).max(0.1);
    // A bump may lift it, not throw it.
    let up = if at[2] > road + 1.5 { -6.0 } else { (sinking - 0.3).clamp(-8.0, 2.5) };
    let go = match timed {
        Some((p, back, on)) => {
            let ease = (went / 5.0).min(1.0);
            let tangent = (on[0] - back[0]).hypot(on[1] - back[1]).max(0.1);
            std::array::from_fn(|n| if n == 2 { up } else { (on[n] - back[n]) / tangent * most * ease + ((p[n] - at[n]) * 3.0).clamp(-10.0, 10.0) })
        }
        None => [(to[0] - at[0]) / long * speed, (to[1] - at[1]) / long * speed, up],
    };
    let go = v3(go);
    ent(N::SetEntityVelocity, v, &[go[0], go[1]]);
    if now.duration_since(d.said) > Duration::from_secs(1) {
        d.said = now;
        tracing::info!("drive: {went:.0} s, point {} of {}, at {:.0} {:.0} {:.1}, {:.0} km/h, {off:.1} degrees off, {:.1} m beside, {:.1} m over it, {lag:.1} m behind its time, put back {} times, turned {raw:.2?}", d.at, d.line.len(), at[0], at[1], at[2], speed * 3.6, far(&d.line[d.at]), at[2] - road, d.put);
    }
}

/// The next vehicle made for the player is left beside them.
static BESIDE: AtomicBool = AtomicBool::new(false);
static HERE: AtomicBool = AtomicBool::new(false);
static GETTING_IN: AtomicBool = AtomicBool::new(false);
static CAR: Mutex<Option<[u64; 2]>> = Mutex::new(None);
static TRIP: Mutex<Option<Trip>> = Mutex::new(None);
static IN_SINCE: Mutex<Option<Instant>> = Mutex::new(None);

struct Trip {
    /// The fourth: km/h on the way there.
    places: Vec<([f32; 3], f32)>,
    next: usize,
    style: u64,
    out: String,
    way: Vec<([f32; 3], f32, f32)>,
    began: Option<Instant>,
    /// Seconds into the trip at which the current place was set.
    since: f32,
    /// Seated again: the title has to be told anew.
    again: bool,
    /// When the title was last told to drive, and since when the car stands.
    told: Option<Instant>,
    forgot: Option<Instant>,
    /// The phases of lights cut short since the car stands.
    shortened: Vec<([i32; 2], usize)>,
    still: Option<Instant>,
    said: Instant,
    seen: Option<([f32; 3], Instant)>,
}

pub fn put_beside() {
    BESIDE.store(true, Ordering::Relaxed);
}

/// The next vehicle is put where the player stands, the way they look, not on the road nearest to them.
pub fn put_here() {
    HERE.store(true, Ordering::Relaxed);
}

pub(super) fn here() -> bool {
    HERE.swap(false, Ordering::Relaxed)
}

/// Before a vehicle is made.
pub(super) fn before_made() {
    let beside = BESIDE.load(Ordering::Relaxed).then_some(0);
    if let Some(more) = beside.or_else(|| replay::making().map(|i| 1 + i as u64)) {
        crate::scene::seed_again(more);
    }
}

pub(super) fn beside(v: [u64; 2]) -> bool {
    let on = BESIDE.swap(false, Ordering::Relaxed);
    if on {
        *CAR.lock().unwrap_or_else(|e| e.into_inner()) = Some(v);
    }
    on
}

/// Whether this is the vehicle that was left beside the player.
pub(super) fn is_its_car(v: [u64; 2]) -> bool {
    *CAR.lock().unwrap_or_else(|e| e.into_inner()) == Some(v)
}

pub fn enter() {
    *IN_SINCE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    GETTING_IN.store(true, Ordering::Relaxed);
}

/// Since when a drive has had no car; none: it has one, or there is no drive.
static WITHOUT: Mutex<Option<Instant>> = Mutex::new(None);

/// Whether a drive has been without its car for so long that it will not get one any more.
pub fn has_no_car() -> bool {
    (ON.lock().unwrap_or_else(|e| e.into_inner()).is_some() || FOLLOW.lock().unwrap_or_else(|e| e.into_inner()).is_some()) && WITHOUT.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| t.elapsed() > Duration::from_secs(10))
}

/// The player's car goes a way recorded with its traffic: nobody is in its way then.
pub(super) fn recorded() -> bool {
    FOLLOW.lock().unwrap_or_else(|e| e.into_inner()).is_some() || ON_FOOT.lock().unwrap_or_else(|e| e.into_inner()).is_some()
}

/// For how long the car has been on the line, on its way or on the trip; none: it is not.
pub fn under_way() -> Option<Duration> {
    if let Some(f) = FOLLOW.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
        return f.went.map(Duration::from_secs_f32);
    }
    for time in [&TRIP_TIME, &ON_FOOT] {
        if let Some(t) = *time.lock().unwrap_or_else(|e| e.into_inner()) {
            return Some(Duration::from_secs_f32(t));
        }
    }
    ON.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.began.map(|t| t.elapsed())
}

pub fn busy() -> bool {
    !idle() || replay::building()
}

/// The lines `x y z [km/h] ...` of a file. One that is something else is an error: left out, the way would quietly be another one.
fn places_of(text: &str) -> Result<Vec<([f32; 3], Option<f32>)>, String> {
    let mut all = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let v = line.split_whitespace().map(|w| w.parse().ok().filter(|n: &f32| n.is_finite())).collect::<Option<Vec<f32>>>();
        match v.as_deref() {
            Some(&[x, y, z, ref more @ ..]) => all.push(([x, y, z], more.first().copied())),
            _ => return Err(format!("line {}: `{line}` is no place, want X Y Z [KMH]", n + 1)),
        }
    }
    Ok(all)
}

/// `places`: a file of `x y z [km/h]` each. The title's own driver goes there one after another; `out` gets `x y z km/h seconds`.
pub fn go_trip(places: &str, kmh: f32, style: u64, out: &str) -> Result<(), String> {
    let text = std::fs::read_to_string(places).map_err(|e| format!("{places}: {e}"))?;
    let places: Vec<([f32; 3], f32)> = places_of(&text).map_err(|e| format!("{places}: {e}"))?.into_iter().map(|(at, pace)| (at, pace.unwrap_or(kmh))).collect();
    if places.is_empty() {
        return Err("trip: no places".into());
    }
    *TRIP.lock().unwrap_or_else(|e| e.into_inner()) =
        Some(Trip { places, next: 0, style, out: out.into(), way: Vec::new(), began: None, since: 0.0, again: false, forgot: None, shortened: Vec::new(), told: None, still: None, said: Instant::now(), seen: None });
    Ok(())
}

/// One moment of a walk: when, where the player is then, and where the picture is taken from (the place, pitch and heading in degrees).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Moment {
    t: f32,
    at: [f32; 3],
    eye: [f32; 5],
}

struct Walk {
    moments: Vec<Moment>,
    /// When the player was last told where to go.
    told: Option<Instant>,
    /// How far they were from their place at most.
    late: f32,
    /// They were too far behind once: said.
    stuck: bool,
}

static WALK: Mutex<Option<Walk>> = Mutex::new(None);

/// Told again this often; and the place they are sent to is the one they are to be at so much later.
const TELL: Duration = Duration::from_millis(400);
const AHEAD: f32 = 2.5;
/// So many metres behind their place, something holds the player.
const STUCK: f32 = 3.0;

fn moments(text: &str) -> Result<Vec<Moment>, String> {
    let mut all = Vec::<Moment>::new();
    for (i, line) in text.lines().enumerate().filter(|(_, l)| !l.trim().is_empty() && !l.starts_with('#')) {
        let n: Vec<f32> = line.split_whitespace().map_while(|w| w.parse().ok().filter(|n: &f32| n.is_finite())).collect();
        let &[t, x, y, z, ex, ey, ez, pitch, heading] = &n[..] else { return Err(format!("line {}: want SECONDS X Y Z, then the camera's X Y Z PITCH HEADING", i + 1)) };
        if all.last().is_some_and(|m| m.t >= t) {
            return Err(format!("line {}: earlier than the one before", i + 1));
        }
        all.push(Moment { t, at: [x, y, z], eye: [ex, ey, ez, pitch, heading] });
    }
    if all.len() < 2 { Err("want two moments at least".into()) } else { Ok(all) }
}

/// Whether the title would take a scene's file for this (`traffic`, `walk` or `drive`), for the tests of the scenes.
#[cfg(test)]
pub(crate) fn check(kind: &str, text: &str) -> Result<(), String> {
    match kind {
        "traffic" => replay::check(text),
        "walk" => moments(text).map(drop),
        _ => replay::own(text).and_then(|way| way.map(drop).ok_or_else(|| "no recorded way".into())),
    }
}

/// Where everybody is at that second: between two moments evenly, before the first and after the last there.
fn moment(all: &[Moment], t: f32) -> Moment {
    let next = all.partition_point(|m| m.t <= t).clamp(1, all.len() - 1);
    let (a, b) = (all[next - 1], all[next]);
    let part = ((t - a.t) / (b.t - a.t)).clamp(0.0, 1.0);
    let mix = |a: f32, b: f32| a + (b - a) * part;
    let turn = (b.eye[4] - a.eye[4] + 540.0).rem_euclid(360.0) - 180.0;
    let mut eye: [f32; 5] = std::array::from_fn(|i| mix(a.eye[i], b.eye[i]));
    eye[4] = a.eye[4] + turn * part;
    Moment { t, at: std::array::from_fn(|i| mix(a.at[i], b.at[i])), eye }
}

/// The player walks as the file says, by the clock of `look_on`, and the picture is taken from its camera; none: no longer.
pub fn walk(file: Option<&str>) -> Result<(), String> {
    let walk = match file {
        Some(file) => {
            let text = std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
            Some(Walk { moments: moments(&text).map_err(|e| format!("{file}: {e}"))?, told: None, late: 0.0, stuck: false })
        }
        None => None,
    };
    if let Some(was) = std::mem::replace(&mut *WALK.lock().unwrap_or_else(|e| e.into_inner()), walk) {
        tracing::info!("walk: over, at most {:.1} m from the place", was.late);
    }
    Ok(())
}

/// Where a walk's camera is now, and how fast it goes.
pub fn walk_eye() -> Option<([f32; 5], [f32; 3])> {
    let on = WALK.lock().unwrap_or_else(|e| e.into_inner());
    let all = &on.as_ref()?.moments;
    let t = ON_FOOT.lock().unwrap_or_else(|e| e.into_inner()).unwrap_or(0.0);
    let (now, then) = (moment(all, t).eye, moment(all, t + 0.1).eye);
    Some((now, std::array::from_fn(|i| (then[i] - now[i]) * 10.0)))
}

/// How fast the title's walk is to be (1: its own pace, 2: a run) for one who is so many metres behind their place.
fn stride(behind: f32) -> f32 {
    (1.0 + behind * 0.35).clamp(0.6, 2.0)
}

pub(super) fn walk_on(c: &Ctx, now: Instant) {
    let mut on = WALK.lock().unwrap_or_else(|e| e.into_inner());
    let Some(w) = on.as_mut() else { return };
    let Some(t) = *ON_FOOT.lock().unwrap_or_else(|e| e.into_inner()) else { return };
    let Some(at) = ent(N::GetEntityCoords, c.ped, &[0]).map(|r| to_v3(&r)) else { return };
    let (place, to) = (moment(&w.moments, t).at, moment(&w.moments, t + AHEAD).at);
    w.late = w.late.max((place[0] - at[0]).hypot(place[1] - at[1]));
    let (dx, dy) = (to[0] - place[0], to[1] - place[1]);
    let goes = dx.hypot(dy);
    if goes < 0.3 || w.told.is_some_and(|t| now.duration_since(t) < TELL) {
        return;
    }
    // (The engine's teleport leaves the player held in place now and then: seen once in some thirty walks.)
    if w.told.is_none() || (place[0] - at[0]).hypot(place[1] - at[1]) > STUCK {
        if w.told.is_some() && !std::mem::replace(&mut w.stuck, true) {
            tracing::warn!("walk: the player is more than {STUCK} m behind at {t:.1} s, at {at:?}: let go again");
        }
        ent(N::FreezeEntityPosition, c.ped, &[0]);
    }
    w.told = Some(now);
    let behind = ((place[0] - at[0]) * dx + (place[1] - at[1]) * dy) / goes;
    // (The struct as the native takes it: the place, the stride, no end of time and no stop there, the turn, and nobody to look at.)
    let [xy, z] = v3(to);
    let turn = (-dx).atan2(dy);
    let args = [c.ped[0], c.ped[1], xy, z, f(stride(behind)) | 0xffff_ffff << 32, 0, f(turn), 0, 0, 0, 0, 0];
    call(N::TaskGoStraightToCoord, &args);
}

pub(super) fn trip(c: &Ctx, now: Instant) {
    if GETTING_IN.load(Ordering::Relaxed) {
        let mut since = IN_SINCE.lock().unwrap_or_else(|e| e.into_inner());
        let car = *CAR.lock().unwrap_or_else(|e| e.into_inner());
        let Some(v) = car else {
            tracing::warn!("enter: there is no car");
            GETTING_IN.store(false, Ordering::Relaxed);
            return;
        };
        let seated = c.veh == Some(v);
        match *since {
            None => {
                *since = Some(now);
                ent(N::TaskEnterVehicle, c.ped, &[v[0], v[1], 20000, u64::MAX, f(1.0), 0, 0, 0]);
            }
            // (The vehicle a ped uses is also the one they are about to be in: some seconds for the door.)
            Some(t) if seated && now.duration_since(t) > Duration::from_secs(6) => {
                tracing::info!("enter: in the car");
                // (Drivers the player is in the way of pull them out of the car otherwise.)
                ent(N::DoorsLocked, v, &[2]);
                GETTING_IN.store(false, Ordering::Relaxed);
            }
            Some(t) if now.duration_since(t) > Duration::from_secs(20) => {
                tracing::warn!("enter: did not get in within 20 s, seated");
                call(N::SetPedIntoVehicle, &[c.ped[0], c.ped[1], v[0], v[1], u64::MAX]);
                GETTING_IN.store(false, Ordering::Relaxed);
            }
            _ => {}
        }
        return;
    }
    let mut on = TRIP.lock().unwrap_or_else(|e| e.into_inner());
    let Some(t) = on.as_mut() else { return };
    let Some(v) = c.veh else {
        let car = *CAR.lock().unwrap_or_else(|e| e.into_inner());
        if let (Some(v), true) = (car, t.told.is_some_and(|w| now.duration_since(w) > Duration::from_secs(3))) {
            tracing::warn!("trip: out of the car, seated again");
            call(N::SetPedIntoVehicle, &[c.ped[0], c.ped[1], v[0], v[1], u64::MAX]);
            ent(N::DoorsLocked, v, &[2]);
            t.told = Some(now - Duration::from_secs(1));
            t.again = true;
        }
        return;
    };
    let Some(at) = ent(N::GetEntityCoords, v, &[0]).map(|r| to_v3(&r)) else { return };
    let began = *t.began.get_or_insert(now);
    let went = now.duration_since(began).as_secs_f32();
    if went < 0.001 {
        *TRIP_TIME.lock().unwrap_or_else(|e| e.into_inner()) = Some(0.0);
        ent(N::SetEntityInvincible, v, &[1]);
        ent(N::SetEntityInvincible, c.ped, &[1]);
        ent(N::SetVehicleTyresCanBurst, v, &[0]);
    }
    let gone = |a: [f32; 3]| (a[0] - at[0]).hypot(a[1] - at[1]);
    let step = match t.seen {
        Some((p, _)) if gone(p) < 4.0 => None,
        Some((p, when)) => Some(gone(p) / now.duration_since(when).as_secs_f32().max(0.001) * 3.6),
        None => Some(0.0),
    };
    if let Some(kmh) = step {
        t.way.push((at, kmh, went));
        t.seen = Some((at, now));
        t.still = Some(now);
    }
    let (to, kmh) = t.places[t.next];
    // (Before it brakes for a place it only passes; and a red light is no reason to tell it again.)
    let near = if t.next + 1 < t.places.len() { (kmh * 0.9).max(35.0) } else { 20.0 };
    let still = t.still.map_or(0.0, |s| now.duration_since(s).as_secs_f32());
    if gone(to) < near {
        tracing::info!("trip: place {} of {} after {went:.0} s", t.next + 1, t.places.len());
        t.next += 1;
        t.since = went;
        t.told = None;
    } else if t.next + 1 < t.places.len() && went - t.since > 400.0 {
        tracing::warn!("trip: place {} of {} not reached within 400 s, left out", t.next + 1, t.places.len());
        t.next += 1;
        t.since = went;
        t.told = None;
    }
    let over = t.next >= t.places.len();
    if over || now.duration_since(t.said) > Duration::from_secs(5) {
        t.said = now;
        let text: String = t.way.iter().map(|(p, kmh, s)| format!("{:.2} {:.2} {:.2} {kmh:.1} {s:.2}\n", p[0], p[1], p[2])).collect();
        if let Err(e) = std::fs::write(&t.out, text) {
            tracing::warn!("trip: {}: {e}", t.out);
        }
        tracing::info!("trip: {went:.0} s, {} points, at {:.0} {:.0} {:.1}, {:.0} m to place {}, still for {still:.0} s", t.way.len(), at[0], at[1], at[2], gone(to), t.next + 1);
    }
    if over || went > 1500.0 {
        tracing::info!("trip: over after {went:.0} s");
        ent(N::ClearPedTasks, c.ped, &[1, 0]);
        *TRIP_TIME.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *on = None;
        return;
    }
    if std::mem::take(&mut t.again) {
        t.told = None;
    }
    // Half of a drive through a city is waiting at red lights otherwise.
    if still > 3.0 {
        if let Some(turn) = ent(N::GetEntityRotation, v, &[2]).map(|r| to_v3(&r)) {
            replay::lights_change(at, turn[2], &mut t.shortened);
        }
    } else if still < 1.0 {
        t.shortened.clear();
    }
    if t.told.is_none_or(|w| still > 40.0 && now.duration_since(w) > Duration::from_secs(40)) {
        if t.told.is_some() && t.forgot.is_none() {
            tracing::info!("trip: told again, it stood for {still:.0} s");
        }
        // (While it is on its way to one place it does not hear of another, nor in the frame in which it is told to forget it.)
        let forgot = *t.forgot.get_or_insert_with(|| {
            ent(N::ClearPedTasks, c.ped, &[1, 0]);
            now
        });
        if now.duration_since(forgot) < Duration::from_millis(300) {
            return;
        }
        t.forgot = None;
        t.told = Some(now);
        let to = v3(to);
        ent(N::TaskVehicleDriveToCoord, c.ped, &[v[0], v[1], to[0], to[1], f(kmh / 3.6), 1, 0, t.style, f(7.5), f(-1.0)]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_walk_is_at_its_place_by_the_clock_and_turns_the_short_way() {
        let all = moments("# way\n0 0 0 3 0 -4 5 -6 350\n2 0 3 3 0 -1 5 -6 10\n").unwrap();
        assert_eq!(moment(&all, 1.0), Moment { t: 1.0, at: [0.0, 1.5, 3.0], eye: [0.0, -2.5, 5.0, -6.0, 360.0] });
        assert_eq!((moment(&all, -1.0).at, moment(&all, 9.0).at), ([0.0, 0.0, 3.0], [0.0, 3.0, 3.0]));
        assert!(moments("0 0 0 3 0 -4 5 -6 350").is_err() && moments("0 0 0 3\n1 0 0 3").is_err());
        assert!(moments("1 0 0 3 0 -4 5 -6 350\n1 0 3 3 0 -1 5 -6 10").is_err());
        assert_eq!([0.0, -9.0, 9.0].map(stride), [1.0, 0.6, 2.0]);
    }

    #[test]
    fn places_that_are_no_numbers_are_refused_by_their_line() {
        let file = std::env::temp_dir().join(format!("tequila-places-{}.txt", std::process::id()));
        let name = file.to_str().unwrap();
        for wrong in ["1 2 3\nnan 5 6\n", "1 2 3\n4 inf 6\n", "1 2 3\n4 5\n", "1 2 3\n4 5 6 fast\n"] {
            std::fs::write(&file, wrong).unwrap();
            assert!(go_trip(name, 60.0, 0, "out.txt").is_err_and(|e| e.contains("line 2")), "trip: {wrong:?}");
            assert!(ask(Some((name, 60.0, false))).is_err_and(|e| e.contains("line 2")), "drive: {wrong:?}");
        }
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn a_car_held_up_is_back_at_its_time_and_one_ahead_waits_for_it() {
        assert_eq!(along(&[[0.0, 0.0, 5.0], [3.0, 4.0, 9.0], [3.0, 14.0, 9.0]]), [0.0, 5.0, 15.0]);
        assert_eq!(catching_up(20.0, 0.0), 20.0);
        for start in [30.0_f32, -10.0] {
            // Twenty seconds at 30 frames a second, at a pace of 20 m/s.
            let lag = (0..600).fold(start, |lag, _| lag + (20.0 - catching_up(20.0, lag)) / 30.0);
            assert!(lag.abs() < 0.1, "{start} {lag}");
        }
        let line = [[0.0, 0.0, 5.0], [3.0, 4.0, 9.0], [3.0, 14.0, 9.0]];
        assert_eq!([-1.0, 2.5, 10.0, 99.0].map(|m| on_line(&line, &along(&line), m)), [[0.0, 0.0, 5.0], [1.5, 2.0, 7.0], [3.0, 9.0, 9.0], [3.0, 14.0, 9.0]]);
        assert!(catching_up(20.0, 1000.0) <= 30.0 && catching_up(20.0, -1000.0) >= 10.0);
    }
}
