//! A scene: a short file of steps run once the world is up (go to a place, set
//! the clock and the weather, wait, take a named shot), for a view that is the
//! same before and after a change: a visual bug becomes a file anyone reruns.
//! `LARP_SCENE=<file>` runs it; the grammar is at the top of
//! `docs/scenes/test-spot.txt`. It is a test harness, off unless asked for.
//!
//! Ported from PengVIn, GPL-3, crates/pengvin-loader/src/route/scene.rs (and
//! its scene/tests.rs), and from tour.rs for the number and height readers.
//! The pieces: `natives.rs` (the title's script natives and the tick they run
//! on), `world.rs` (what a scene asks of the world), `hold.rs` (the world held
//! still), `go.rs` (one `go`), `camera.rs` (a camera that stands where the
//! scene says). The player's free camera, which uses the same natives and the same tick, is `photo.rs` with `hud.rs`.
//!
//! A shot is asked for here on the script tick and taken from a frame the window shows a little later
//! ([`crate::render::pictures`]), at full size; the scene waits for the file before its next step, so a
//! step after a shot never runs before the picture exists. The shots go to
//! `LARP_SCENE_SHOTS`, else the folder of `LARP_LOG_FILE`, else a `scenes`
//! folder beside the title's temp folder.
//!
//! `LARP_SCENE_END=quit` ends the title after the last step (as on a close);
//! the default, `stay`, lets the run go on with the world as it was before the
//! scene's holds.
//!
//! **Whoever sits there can take over at any time.** Pads, keys and mouse reach
//! the title while a scene runs as they always do. From the first touch to ten
//! seconds after the last one the scene lets go of the camera, of time and of
//! the player, does not mind where they are, and says so in the log: a picture
//! from then shows their view. It goes on with its steps, but the title does
//! not end under their hands: not before a minute without a touch.
//!
//! Frames under their hands measure nothing: a `measure` does not end while
//! they have the controls, and once they have left them it begins again, with
//! the `ready` and `wait` steps right before it. `LARP_SCENE_RESETTLE=0`: it
//! ends in its time all the same, and only one that is still going on begins
//! again, by itself.
//!
//! `benchmark NAME` as a scene's first step makes it a benchmark: a stop (a `go`
//! and what follows it) that fails is recorded and the next one runs, and
//! `summary.json` says what came of each (`report.rs`;
//! `docs/FLICKER_BENCHMARK.md`). A `measure` in which no frame was shown fails.
//!
//! A benchmark is not taken over: touches (a drifting stick, a nudged mouse) are
//! ignored by the scene, which neither lets go nor begins anything again. Escape
//! in the title's window cancels it, and the summary says `cancelled`.

pub mod bench;
mod camera;
mod go;
mod hold;
pub(crate) mod hud;
mod natives;
pub(crate) mod photo;
mod report;
mod world;

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use camera::Pose;
use go::{CAMERA_M, Go, Height, Stop};
pub(crate) use go::MIDDLE as PLAYER_MIDDLE;
use hold::Hold;
use world::{World, camera_away};

/// A shot not written in this long loses the run: the presenter stopped
/// presenting, or the picture was never read back.
const SHOT_MOST_MS: u128 = 30_000;
/// No pipeline may be asked for in this long before the PC renderer counts as ready.
const STILL_MS: u128 = 3_000;
/// Ticks the player ped must be there, and then ticks of the world after
/// that, before the first step (about eight seconds of frames).
const READY_TICKS: u32 = 60;
const AFTER_TICKS: u32 = 500;
/// The player has the controls until this long after the last touch ([`tequila_input::untouched_for`]).
const THEIRS: Duration = Duration::from_secs(10);
/// A title they have played does not end by itself before this long after it.
const STAYS: Duration = Duration::from_secs(60);
/// A save that does not end in this long loses a `freeze`.
const SAVING_MOST_MS: u128 = 60_000;
/// A benchmark whose player ped is gone this long is over.
const GONE_MOST_MS: u128 = 120_000;
/// A benchmark's summary, in the shots folder.
const SUMMARY: &str = "summary.json";

#[derive(Debug, Clone, PartialEq)]
enum Step {
    Go(Stop),
    Clock(u32, u32),
    Weather(String),
    Wait(u128),
    Ready(u128),
    Shot(String),
    /// The frames of so long are counted, under a name.
    Measure(String, u128),
    /// The benchmark goes on by what it measured. (No word of a scene's file.)
    Decide,
    /// The scene is a benchmark of this name.
    Benchmark(String),
    /// The highest wanted level there may be.
    Wanted(u32),
    Invincible(bool),
    /// The camera moves from where the last `camera` put it to there, over the next measure.
    Glide(Pose),
    Freeze(bool),
    Empty(bool),
    HidePlayer(bool),
    /// Pictures are taken from there; none: from the title's camera, as after every `go`.
    Camera(Option<Pose>),
    /// A key is pressed so many times, as if the player did (for our panels, which keep it from the title once they are open).
    Key(u8, u32),
    /// One of the player's settings gets another value; their file does not hear of it.
    Set(String, String),
}

/// The keys a scene can press, by name.
const KEYS: [(&str, u8); 16] = [
    ("up", 0x26),
    ("down", 0x28),
    ("left", 0x25),
    ("right", 0x27),
    ("enter", 0x0d),
    ("escape", 0x1b),
    ("tab", 0x09),
    ("pageup", 0x21),
    ("pagedown", 0x22),
    ("end", 0x23),
    ("delete", 0x2e),
    ("f1", 0x70),
    ("f2", 0x71),
    ("f3", 0x72),
    ("f9", 0x78),
    ("f10", 0x79),
];

/// How a scene ended.
#[derive(Debug, Clone, PartialEq)]
enum End {
    Done,
    Lost(String),
    /// The player pressed Escape during a benchmark.
    Cancelled,
}

/// Where in the run a line of the log is, for reading it against the title's.
fn stamp(frame: u32) -> String {
    format!("title frame {frame}")
}

fn process_ms() -> u128 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis()
}

/// The number of a name, by which the title knows weathers and cameras (Jenkins' "one at a time", of small letters).
fn joaat(name: &str) -> u32 {
    let mut n = name.bytes().fold(0u32, |n, b| {
        let n = n.wrapping_add(b.to_ascii_lowercase().into());
        let n = n.wrapping_add(n << 10);
        n ^ n >> 6
    });
    n = n.wrapping_add(n << 3);
    n ^= n >> 11;
    n.wrapping_add(n << 15)
}

/// Of the times of frames, the oldest first, those of the last `ms`.
fn latest(times: &[f32], ms: f32) -> Vec<f32> {
    let mut long = 0.0;
    let n = times.iter().rev().take_while(|&&t| {
        long += t;
        long <= ms
    });
    times[times.len() - n.count()..].to_vec()
}

/// A weather step's word as the title knows it: a name, or the hash itself (`0x54a69840`).
fn weather_hash(word: &str) -> Option<u32> {
    match word.strip_prefix("0x") {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => Some(joaat(word)),
    }
}

fn number(s: &str, what: &str) -> Result<f32, String> {
    s.trim().parse::<f32>().ok().filter(|v| v.is_finite()).ok_or_else(|| format!("{what} `{s}` is not a number"))
}

fn height(s: &str) -> Result<Height, String> {
    let s = s.trim();
    match s.strip_prefix("air") {
        Some("") => Ok(Height::Air(None)),
        Some(h) => Ok(Height::Air(Some(number(h.trim_start_matches(':'), "air height")?))),
        None => Ok(Height::Feet(number(s, "z")?)),
    }
}

fn heading(s: &str) -> Result<Option<f32>, String> {
    if s.trim() == "-" {
        Ok(None)
    } else {
        number(s, "heading").map(Some)
    }
}

fn word_name(word: &str) -> bool {
    !word.is_empty() && !word.starts_with('.') && word.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

fn step(words: &[&str]) -> Result<Step, String> {
    let (&verb, rest) = words.split_first().ok_or("no step")?;
    let one = |what: &str| match rest {
        [word] => Ok(*word),
        _ => Err(format!("`{verb}` takes {what}, got {} words", rest.len())),
    };
    match verb {
        "go" => {
            if !(4..=5).contains(&rest.len()) {
                return Err(format!("`go` takes NAME X Y Z [HEADING|-], got {} words", rest.len()));
            }
            Ok(Step::Go(Stop {
                name: rest[0].into(),
                x: number(rest[1], "x")?,
                y: number(rest[2], "y")?,
                z: height(rest[3])?,
                heading: rest.get(4).map(|h| heading(h)).transpose()?.flatten(),
            }))
        }
        "clock" => {
            let text = one("H:MM")?;
            let (h, m) = text.split_once(':').unwrap_or((text, "0"));
            match (h.parse::<u32>(), m.parse::<u32>()) {
                (Ok(h), Ok(m)) if h < 24 && m < 60 => Ok(Step::Clock(h, m)),
                _ => Err(format!("clock `{text}` is not H:MM from 0:00 to 23:59")),
            }
        }
        "weather" => {
            let name = one("a weather's name")?;
            if !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
                return Err(format!("weather `{name}` is not a name"));
            }
            let name = name.to_ascii_lowercase();
            if weather_hash(&name).is_none() {
                return Err(format!("weather `{name}` is not a 32-bit hash"));
            }
            Ok(Step::Weather(name))
        }
        "benchmark" => {
            let name = one("NAME")?;
            if !word_name(name) {
                return Err(format!("benchmark `{name}`: a name is letters, digits, `_`, `-` and `.`, not first"));
            }
            Ok(Step::Benchmark(name.into()))
        }
        "wanted" => {
            let level = one("0 to 5")?;
            level.parse().ok().filter(|level| *level <= 5).map(Step::Wanted).ok_or_else(|| format!("wanted `{level}`: want 0 to 5"))
        }
        "invincible" => match rest {
            [] | ["on"] => Ok(Step::Invincible(true)),
            ["off"] => Ok(Step::Invincible(false)),
            _ => Err("`invincible` takes nothing, on or off".into()),
        },
        "glide" => match rest {
            [x, y, z, pitch, heading, fov @ ..] if fov.len() <= 1 => Ok(Step::Glide(Pose {
                at: [number(x, "x")?, number(y, "y")?, number(z, "z")?],
                pitch: number(pitch, "pitch")?,
                heading: number(heading, "heading")?,
                fov: fov.first().map_or(Ok(50.0), |f| number(f, "field of view"))?,
            })),
            _ => Err("`glide` takes X Y Z PITCH HEADING [FIELD-OF-VIEW]".into()),
        },
        "wait" => {
            let seconds = number(one("SECONDS")?, "seconds")?;
            if !(0.0..=3600.0).contains(&seconds) {
                return Err(format!("wait {seconds}: want 0 to 3600 seconds"));
            }
            Ok(Step::Wait((f64::from(seconds) * 1000.0).round() as u128))
        }
        "ready" => {
            let seconds = number(one("SECONDS")?, "seconds")?;
            if !(0.0..=3600.0).contains(&seconds) {
                return Err(format!("ready {seconds}: want 0 to 3600 seconds"));
            }
            Ok(Step::Ready((f64::from(seconds) * 1000.0).round() as u128))
        }
        "measure" => match rest {
            [name, seconds] if word_name(name) => {
                let seconds = number(seconds, "seconds")?;
                if !(1.0..=60.0).contains(&seconds) {
                    return Err(format!("measure {seconds}: want 1 to 60 seconds"));
                }
                Ok(Step::Measure((*name).into(), (f64::from(seconds) * 1000.0).round() as u128))
            }
            _ => Err("`measure` takes NAME SECONDS".into()),
        },
        "shot" => {
            let name = one("NAME")?;
            if !word_name(name) {
                return Err(format!("shot `{name}`: a name is letters, digits, `_`, `-` and `.`, not first"));
            }
            Ok(Step::Shot(name.into()))
        }
        "freeze" => match rest {
            [] | ["on"] => Ok(Step::Freeze(true)),
            ["off"] => Ok(Step::Freeze(false)),
            _ => Err("`freeze` takes nothing, on or off".into()),
        },
        "player" => match rest {
            ["hide"] => Ok(Step::HidePlayer(true)),
            ["show"] => Ok(Step::HidePlayer(false)),
            _ => Err("`player` takes hide or show".into()),
        },
        "camera" => match rest {
            ["off"] => Ok(Step::Camera(None)),
            [x, y, z, pitch, heading, fov @ ..] if fov.len() <= 1 => Ok(Step::Camera(Some(Pose {
                at: [number(x, "x")?, number(y, "y")?, number(z, "z")?],
                pitch: number(pitch, "pitch")?,
                heading: number(heading, "heading")?,
                fov: fov.first().map_or(Ok(50.0), |f| number(f, "field of view"))?,
            }))),
            _ => Err("`camera` takes X Y Z PITCH HEADING [FIELD-OF-VIEW], or off".into()),
        },
        "empty" => match rest {
            [] | ["on"] => Ok(Step::Empty(true)),
            ["off"] => Ok(Step::Empty(false)),
            _ => Err("`empty` takes nothing, on or off".into()),
        },
        "key" => {
            let (&name, times) = rest.split_first().ok_or("`key` takes NAME [TIMES]")?;
            let vk = KEYS.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).ok_or_else(|| format!("no key is called `{name}` here"))?.1;
            let times = match times {
                [] => 1,
                [n] => n.parse().ok().filter(|n| (1..=100).contains(n)).ok_or_else(|| format!("key {name}: want 1 to 100 times, not `{n}`"))?,
                _ => return Err("`key` takes NAME [TIMES]".into()),
            };
            Ok(Step::Key(vk, times))
        }
        "set" => match rest {
            // (Some values are of several words: "2 levels down".)
            [key, value @ ..] if !value.is_empty() => Ok(Step::Set((*key).into(), value.join(" "))),
            _ => Err("`set` takes KEY VALUE, as in settings.ini".into()),
        },
        _ => Err(format!("`{verb}` is not a step: go, clock, weather, wanted, invincible, wait, ready, shot, measure, camera, glide, freeze, empty, player, key, set or benchmark")),
    }
}

fn parse(text: &str) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    let mut names = std::collections::HashSet::new();
    let mut stops = std::collections::HashSet::new();
    let mut camera = false;
    for (n, line) in text.lines().enumerate() {
        // (A `view:` line of the log is steps with `|` between them.)
        let line = line.split('#').next().unwrap_or_default().trim_start();
        for part in line.strip_prefix("view:").unwrap_or(line).split('|') {
            let words: Vec<&str> = part.split_whitespace().collect();
            if words.is_empty() {
                continue;
            }
            let at = |e: String| format!("line {}: {e}", n + 1);
            let step = step(&words).map_err(at)?;
            if let Step::Shot(name) = &step
                && !names.insert(name.clone())
            {
                return Err(at(format!("a second shot named `{name}`")));
            }
            match &step {
                Step::Benchmark(_) if !steps.is_empty() => return Err(at("`benchmark` is the first step".into())),
                Step::Go(stop) => {
                    camera = false;
                    // (A benchmark tells its stops apart by name.)
                    if matches!(steps.first(), Some(Step::Benchmark(_))) && !stops.insert(stop.name.clone()) {
                        return Err(at(format!("a second stop named `{}`", stop.name)));
                    }
                }
                Step::Camera(from) => camera = from.is_some(),
                Step::Glide(_) if !camera => return Err(at("`glide` wants a `camera` before it, since the last `go`".into())),
                _ => {}
            }
            steps.push(step);
        }
    }
    if steps.is_empty() {
        return Err("no steps".into());
    }
    if matches!(steps.first(), Some(Step::Benchmark(_))) && stops.is_empty() {
        return Err("a benchmark wants a `go`".into());
    }
    Ok(steps)
}

/// The presenter's side of a shot: asked for by path, answered when the file
/// is written.
trait Pictures: Send {
    fn ask(&mut self, path: &Path);
    /// `None` while the picture is not written; then how it went, once.
    fn answer(&mut self, path: &Path) -> Option<Result<(), String>>;
}

/// What the window shows ([`crate::render::pictures`]).
struct Screen;

impl Pictures for Screen {
    fn ask(&mut self, path: &Path) {
        let frame = crate::render::pictures::want(path);
        tracing::info!("scene: the picture will be of frame {frame}");
    }

    fn answer(&mut self, path: &Path) -> Option<Result<(), String>> {
        crate::render::pictures::there(path)
    }
}

enum Doing {
    /// The player ped is up; the world gets `AFTER_TICKS` more.
    World(u32),
    Next,
    Go(Box<Go>),
    Wait { until_ms: u128 },
    /// `shown`: the frames there had been when it began; `glide`: the camera's way meanwhile.
    Measure { name: String, ms: u128, until_ms: u128, shown: u64, unfocused: bool, glide: Option<(Pose, Pose)> },
    /// Until the PC renderer has every pipeline it asked for, for [`STILL_MS`] together (`since_ms`), or that long.
    Ready { until_ms: u128, since_ms: Option<u128> },
    Shot { name: String, path: PathBuf, since_ms: u128 },
    Done,
}

struct Scene {
    steps: Vec<Step>,
    next: usize,
    doing: Doing,
    ready: u32,
    shots: PathBuf,
    pictures: Box<dyn Pictures>,
    ms: fn() -> u128,
    hold: Hold,
    /// A `go` of this scene has put the player somewhere.
    went: bool,
    /// Where the scene is, by its last `go`, and what time it is there.
    place: Option<go::Stop>,
    clock: Option<(u32, u32)>,
    /// The player had the controls since the scene was last at its place; and it is on its way back there.
    strayed: bool,
    returns: bool,
    /// How long ago the player last touched the controls.
    touched: fn() -> Option<Duration>,
    /// They have them. (Never in a benchmark.)
    theirs: bool,
    /// Escape was pressed in the title's window: it cancels a benchmark, which then does not end under their hands.
    escape: fn() -> bool,
    cancelled: bool,
    /// A measure they touched is thrown away and begins again, with what settles the world before it.
    resettles: bool,
    bench: Option<bench::Bench>,
    report: Option<report::Report>,
    /// Where the last `camera` has the pictures from, and where the next measure's glide takes it.
    camera: Option<Pose>,
    glide: Option<Pose>,
    /// Since when a `freeze` has waited for a save, and since when the player ped has been gone.
    saving_ms: Option<u128>,
    gone_ms: Option<u128>,
    /// How many frames the window has shown, how long the last took, and whether it is in front.
    shown: fn() -> u64,
    frame_times: fn() -> Vec<f32>,
    focused: fn() -> bool,
}

/// The camera's pose so far along the way (0 to 1) from one to another. Degrees go as written: 0 to 360 is a whole turn.
fn between(from: Pose, to: Pose, along: f32) -> Pose {
    let mix = |a: f32, b: f32| a + (b - a) * along;
    Pose {
        at: std::array::from_fn(|i| mix(from.at[i], to.at[i])),
        pitch: mix(from.pitch, to.pitch),
        heading: mix(from.heading, to.heading),
        fov: mix(from.fov, to.fov),
    }
}

impl Scene {
    fn new(steps: Vec<Step>, shots: &Path, pictures: Box<dyn Pictures>, ms: fn() -> u128, touched: fn() -> Option<Duration>) -> Self {
        let shots = shots.to_path_buf();
        let report = match steps.first() {
            Some(Step::Benchmark(name)) => {
                let stops = steps.iter().filter_map(|step| if let Step::Go(stop) = step { Some(stop.name.clone()) } else { None });
                Some(report::Report::new(name.clone(), stops, shots.join(SUMMARY)))
            }
            _ => None,
        };
        Scene {
            steps, next: 0, doing: Doing::World(0), ready: 0, shots, pictures, ms, hold: Hold::default(), went: false, place: None, clock: None,
            strayed: false, returns: false, touched, theirs: false, escape: escape_pressed, cancelled: false, resettles: true, bench: None, report, camera: None, glide: None, saving_ms: None,
            gone_ms: None, shown: crate::render::frames::so_far, frame_times: crate::render::frames::last_minute, focused: crate::render::frames::in_front,
        }
    }

    /// A benchmark's stop that failed is left, and the next `go` is next. False: the run is lost as a whole.
    fn skips(&mut self, why: &str, frame: u32) -> bool {
        if !self.report.as_mut().is_some_and(|report| report.fails(why)) {
            return false;
        }
        tracing::error!("scene: stop failed: {why}; on with the next, {}", stamp(frame));
        let on = self.steps.iter().skip(self.next).position(|step| matches!(step, Step::Go(_)));
        self.next = on.map_or(self.steps.len(), |on| self.next + on);
        self.doing = Doing::Next;
        (self.camera, self.glide, self.saving_ms) = (None, None, None);
        self.hold.set_camera(None);
        self.hold.set_frozen(false);
        true
    }

    /// The scene is over, and nobody plays. (A benchmark that was not cancelled ignores touches to its end.)
    fn may_end(&self) -> bool {
        matches!(self.doing, Doing::Done) && (self.report.is_some() && !self.cancelled || (self.touched)().is_none_or(|ago| ago >= STAYS))
    }

    /// One script tick. Gives how the scene ended, once, on the tick it ends.
    fn tick(&mut self, frame: u32, ped_exists: bool, world: &dyn World) -> Option<End> {
        // (The scripts that start tests read these two lines: a game that is played in is not closed.)
        let theirs = self.report.is_none() && (self.touched)().is_some_and(|ago| ago < THEIRS);
        // (Asked at every tick, so that a press from before the world is not kept for later.)
        let escape = (self.escape)();
        if theirs != self.theirs {
            tracing::info!("scene: the player {} the controls, {}", if theirs { "takes" } else { "has left" }, stamp(frame));
            self.theirs = theirs;
        }
        self.strayed |= theirs;
        if matches!(self.doing, Doing::Done) {
            return None;
        }
        if escape && self.report.is_some() && !matches!(self.doing, Doing::World(0)) {
            tracing::info!("scene: the benchmark is cancelled by Escape, {}", stamp(frame));
            self.cancelled = true;
            return Some(self.ends(End::Cancelled, world));
        }
        if !ped_exists {
            if self.ready >= READY_TICKS {
                tracing::info!("scene: the player ped is gone, {}; waiting for it again", stamp(frame));
            }
            self.ready = 0;
            if self.report.is_some() && !matches!(self.doing, Doing::World(_)) {
                let now = (self.ms)();
                if now.saturating_sub(*self.gone_ms.get_or_insert(now)) >= GONE_MOST_MS {
                    return Some(self.ends(End::Lost(format!("the player ped was gone for {} s", GONE_MOST_MS / 1000)), world));
                }
            }
            return None;
        }
        self.gone_ms = None;
        self.ready = self.ready.saturating_add(1);
        if self.ready == 1 && matches!(self.doing, Doing::World(0)) {
            tracing::info!("scene: player present, checking for {READY_TICKS} ticks, {}", stamp(frame));
        }
        if self.ready < READY_TICKS {
            return None;
        }
        if self.ready == READY_TICKS && matches!(self.doing, Doing::World(0)) {
            tracing::info!("scene: player present for {READY_TICKS} ticks, {} ticks of settling begin, {}", AFTER_TICKS, stamp(frame));
        }
        self.come_back(frame, world);
        self.hold.set_theirs(theirs || self.returns);
        if theirs && let Some(report) = &mut self.report {
            report.taken_over();
        }
        self.hold.set_may_clear(!matches!(self.doing, Doing::Go(_)));
        let held = self.hold.tick(world);
        let mut end = held.map_or_else(|why| Some(End::Lost(why)), |()| self.step(frame, world));
        if let Some(End::Lost(why)) = &end
            && self.skips(why, frame)
        {
            end = None;
        }
        let end = self.ends(end?, world);
        let at = world.coords(world.player());
        tracing::info!("scene: the player ends at x={:.3} y={:.3} z={:.3}, {}", at[0], at[1], at[2], stamp(frame));
        Some(end)
    }

    /// The scene is over: the world is let go and the summary written.
    fn ends(&mut self, end: End, world: &dyn World) -> End {
        self.hold.release(world);
        if let Some(report) = &mut self.report {
            match &end {
                End::Done => report.ends(None),
                End::Lost(why) => report.ends(Some(why)),
                End::Cancelled => report.cancels(),
            }
        }
        self.doing = Doing::Done;
        end
    }

    /// A player who has left the controls may be anywhere, and the title's camera with them, or still where the save was loaded: the scene goes to
    /// its place again, by the title's own time and camera, before it goes on. (A wait begins again there.)
    fn come_back(&mut self, frame: u32, world: &dyn World) {
        if !self.strayed || self.theirs {
            return;
        }
        match self.doing {
            Doing::Wait { .. } | Doing::Ready { .. } | Doing::Measure { .. } if let Some((from, name)) = self.spoilt() => {
                tracing::info!("scene: measure {name}: the player had the controls, so it settles and begins again, {}", stamp(frame));
                self.next = from;
                self.doing = Doing::Next;
            }
            Doing::Wait { .. } | Doing::Ready { .. } | Doing::Measure { .. } if self.place.is_some() => self.next -= 1,
            Doing::Next | Doing::Wait { .. } | Doing::Ready { .. } | Doing::Measure { .. } => {}
            // (A `go` under way is done first, and a picture.)
            _ => return,
        }
        self.strayed = false;
        let Some(stop) = self.place.clone() else { return };
        tracing::info!("scene: back to {}, {}", stop.name, stamp(frame));
        if let Some((h, m)) = self.clock {
            world.set_clock(h, m);
        }
        self.returns = true;
        self.doing = Doing::Go(Box::new(Go::new(stop, self.ms)));
    }

    /// The step under way is a measure or settles the world for one: the first of the steps that do, and the measure's name.
    fn spoilt(&self) -> Option<(usize, &str)> {
        let settles = |step: &Step| matches!(step, Step::Wait(_) | Step::Ready(_) | Step::Glide(_));
        let at = self.next.checked_sub(1).filter(|_| self.resettles)?;
        let Step::Measure(name, _) = self.steps.get(at..)?.iter().find(|step| !settles(step))? else { return None };
        Some((at - self.steps[..at].iter().rev().take_while(|step| settles(step)).count(), name))
    }

    fn step(&mut self, frame: u32, world: &dyn World) -> Option<End> {
        loop {
            match &mut self.doing {
                Doing::World(ticks) => {
                    *ticks += 1;
                    if *ticks < AFTER_TICKS {
                        return None;
                    }
                    world.max_wanted_level(0);
                    tracing::info!("scene: the world is up, {} step(s), {}", self.steps.len(), stamp(frame));
                    self.doing = Doing::Next;
                }
                Doing::Next => {
                    let Some(step) = self.steps.get(self.next).cloned() else {
                        tracing::info!("scene: done, {}", stamp(frame));
                        return Some(End::Done);
                    };
                    self.next += 1;
                    let now = (self.ms)();
                    match step {
                        Step::Go(stop) => {
                            // (A `go` waits for the title's camera to come along.)
                            self.hold.set_camera(None);
                            (self.camera, self.glide) = (None, None);
                            if let Some(report) = &mut self.report {
                                report.begins();
                            }
                            self.place = Some(stop.clone());
                            self.doing = Doing::Go(Box::new(Go::new(stop, self.ms)));
                        }
                        Step::Camera(from) => {
                            self.camera = from;
                            self.hold.set_camera(from);
                        }
                        Step::Glide(to) => self.glide = Some(to),
                        // (Read when the scene is made.)
                        Step::Benchmark(_) => {}
                        Step::Wanted(level) => {
                            world.max_wanted_level(level as i32);
                            if let Some(report) = &mut self.report {
                                report.conditions.wanted = level;
                            }
                            tracing::info!("scene: wanted level at most {level}, {}", stamp(frame));
                        }
                        Step::Invincible(on) => {
                            world.invincible(world.player(), on);
                            if let Some(report) = &mut self.report {
                                report.conditions.invincible = on;
                            }
                            tracing::info!("scene: invincible {on}, {}", stamp(frame));
                        }
                        Step::Key(vk, times) => (0..times).for_each(|_| crate::system::window::press(vk)),
                        Step::Set(key, value) => {
                            if let Err(why) = crate::settings::try_out(&key, &value) {
                                return Some(End::Lost(format!("set {key} {value}: {why}")));
                            }
                        }
                        Step::Clock(h, m) => {
                            world.set_clock(h, m);
                            self.clock = Some((h, m));
                            if let Some(report) = &mut self.report {
                                report.conditions.clock = Some((h, m));
                            }
                            let (nh, nm) = world.clock();
                            tracing::info!("scene: clock set to {h:02}:{m:02}, reads {nh:02}:{nm:02}, {}", stamp(frame));
                        }
                        Step::Weather(name) => {
                            world.set_weather(weather_hash(&name).unwrap_or_default());
                            tracing::info!("scene: weather {name}, {}", stamp(frame));
                            if let Some(report) = &mut self.report {
                                report.conditions.weather = Some(name);
                            }
                        }
                        Step::Wait(ms) => self.doing = Doing::Wait { until_ms: now + ms },
                        Step::Measure(name, ms) => {
                            let glide = self.camera.zip(self.glide.take());
                            self.doing = Doing::Measure { name, ms, until_ms: now + ms, shown: (self.shown)(), unfocused: false, glide };
                        }
                        Step::Decide => match self.bench.as_mut().map_or(Ok(Vec::new()), bench::Bench::decide) {
                            Ok(more) => self.steps.extend(more),
                            Err(why) => return Some(End::Lost(why)),
                        },
                        Step::Ready(ms) => self.doing = Doing::Ready { until_ms: now + ms, since_ms: None },
                        // (A save that time stands still in does not come to its end, and the title says so in front of everything.)
                        Step::Freeze(true) if world.saving() => {
                            self.next -= 1;
                            if now.saturating_sub(*self.saving_ms.get_or_insert(now)) >= SAVING_MOST_MS {
                                self.saving_ms = None;
                                return Some(End::Lost(format!("freeze: still saving after {} s", SAVING_MOST_MS / 1000)));
                            }
                            return None;
                        }
                        Step::Freeze(on) => {
                            self.saving_ms = None;
                            self.hold.set_frozen(on);
                            tracing::info!("scene: freeze {on}, {}", stamp(frame));
                        }
                        Step::HidePlayer(on) => {
                            self.hold.set_hidden(on);
                            tracing::info!("scene: player hidden {on}, {}", stamp(frame));
                        }
                        Step::Empty(on) => {
                            self.hold.set_empty(on);
                            tracing::info!("scene: empty streets {on}, {}", stamp(frame));
                        }
                        Step::Shot(name) => {
                            if let Some(m) = camera_away(world) {
                                let whose = if self.theirs { " (the player's own view)" } else { "" };
                                tracing::info!("scene: shot {name}: the camera is {m:.1} m from the player{whose}, {}", stamp(frame));
                                // A picture of another place than the one the scene went to measures nothing.
                                if self.went && m > CAMERA_M && !self.theirs {
                                    return Some(End::Lost(format!("shot {name}: the camera is {m:.1} m from the player")));
                                }
                            }
                            let path = self.shots.join(format!("{name}.png"));
                            tracing::info!("scene: shot {name} asked for {}, {}", path.display(), stamp(frame));
                            self.pictures.ask(&path);
                            // (A benchmark's folder of shots is compared with another's: the contact sheets go in one beside them.)
                            if self.report.is_some() {
                                let sheets = self.shots.join("sheets");
                                if std::fs::create_dir_all(&sheets).is_ok() {
                                    crate::render::contact_sheet(&sheets.join(&name));
                                }
                            } else {
                                crate::render::contact_sheet(&path.with_extension(""));
                            }
                            self.doing = Doing::Shot { name, path, since_ms: now };
                        }
                    }
                }
                Doing::Go(go) => match go.tick(frame, world, self.theirs) {
                    None => return None,
                    Some(Ok(())) => {
                        self.went = true;
                        self.returns = false;
                        self.doing = Doing::Next;
                    }
                    Some(Err(why)) if self.theirs => {
                        tracing::info!("scene: {why}: the player has the controls, so on with the next step, {}", stamp(frame));
                        self.returns = false;
                        self.doing = Doing::Next;
                    }
                    Some(Err(why)) => return Some(End::Lost(why)),
                },
                Doing::Wait { until_ms } => {
                    if (self.ms)() < *until_ms {
                        return None;
                    }
                    self.doing = Doing::Next;
                }
                Doing::Measure { name, ms, until_ms, shown, unfocused, glide } => {
                    let now = (self.ms)();
                    *unfocused |= !(self.focused)();
                    if let Some((from, to)) = *glide
                        && !self.theirs
                    {
                        let along = 1.0 - until_ms.saturating_sub(now) as f32 / (*ms).max(1) as f32;
                        self.hold.set_camera(Some(between(from, to, along)));
                    }
                    // (Under their hands it does not end: [`Self::come_back`] begins it again.)
                    if now < *until_ms || self.resettles && self.theirs {
                        return None;
                    }
                    // Only frames shown during the measure count: with a window that presents nothing, the times of before are still there.
                    let new = (self.shown)().saturating_sub(*shown);
                    let mut times = latest(&(self.frame_times)(), *ms as f32);
                    times.drain(..times.len().saturating_sub(usize::try_from(new).unwrap_or(usize::MAX)));
                    if times.is_empty() {
                        return Some(End::Lost(format!("measure {name}: no present progress, no frame was shown in {ms} ms")));
                    }
                    let long: f32 = times.iter().sum();
                    tracing::info!("scene: measure {name}: {} frames in {long:.0} ms, {:.1} a second, {}", times.len(), 1000.0 * times.len() as f32 / long.max(1.0), stamp(frame));
                    if let Some(report) = &mut self.report {
                        report.measured(report::Measured { name: name.clone(), times: times.clone(), unfocused: *unfocused });
                    }
                    if let Some(bench) = &mut self.bench {
                        bench.takes(name, times);
                    }
                    self.doing = Doing::Next;
                }
                Doing::Ready { until_ms, since_ms } => {
                    let (now, waiting) = ((self.ms)(), crate::render::pipelines_waiting());
                    let since = if waiting == 0 { *since_ms.get_or_insert(now) } else { now };
                    if waiting != 0 {
                        *since_ms = None;
                    }
                    if now < *until_ms && now - since < STILL_MS {
                        return None;
                    }
                    tracing::info!("scene: {waiting} pipelines still to be made, {}", stamp(frame));
                    self.doing = Doing::Next;
                }
                Doing::Shot { name, path, since_ms } => match self.pictures.answer(path) {
                    Some(Ok(())) => {
                        tracing::info!("scene: shot {name} written to {}, {}", path.display(), stamp(frame));
                        if let Some(report) = &mut self.report {
                            report.shot(format!("{name}.png"));
                        }
                        self.doing = Doing::Next;
                    }
                    Some(Err(why)) => return Some(End::Lost(format!("shot {name}: {why}"))),
                    None if (self.ms)().saturating_sub(*since_ms) >= SHOT_MOST_MS => {
                        return Some(End::Lost(format!("shot {name}: not written in {} s", SHOT_MOST_MS / 1000)));
                    }
                    None => return None,
                },
                Doing::Done => return None,
            }
        }
    }
}

static SCENE: Mutex<Option<Scene>> = Mutex::new(None);
/// `LARP_SCENE_END=quit`: the title ends after the scene does.
static QUIT: AtomicBool = AtomicBool::new(false);

/// One tick on the title's script thread (`natives.rs`).
fn tick(frame: u32, ped_exists: bool, world: &dyn World) {
    // (Never beside a scene: it is put in only where none runs.)
    photo::tick(ped_exists, world);
    let may_end = {
        let Ok(mut scene) = SCENE.try_lock() else { return };
        let Some(scene) = scene.as_mut() else { return };
        match scene.tick(frame, ped_exists, world) {
            Some(End::Done) => tracing::info!("scene: finished"),
            Some(End::Lost(why)) => tracing::error!("scene: lost: {why}"),
            Some(End::Cancelled) => tracing::info!("scene: cancelled"),
            None => {}
        }
        scene.may_end()
    };
    if may_end && QUIT.swap(false, Ordering::Relaxed) {
        if bench::runs() {
            tracing::info!("scene: the benchmark is over, and the player's game begins again");
            return bench::goes_back();
        }
        tracing::info!("scene: the title ends (LARP_SCENE_END=quit)");
        crate::system::end("the scene has ended");
    }
}

/// Escape is down, or went down since the last asking, with the title's window in front. (A scene's own `key escape` is a window message and
/// does not count.)
fn escape_pressed() -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};
    // SAFETY: a plain query.
    let state = unsafe { GetAsyncKeyState(i32::from(VK_ESCAPE)) };
    state != 0 && crate::render::frames::in_front()
}

/// The scene file, read (at most 1 MiB) and parsed.
fn read(file: &Path) -> Result<Vec<Step>, String> {
    use std::io::Read;
    let mut content = String::new();
    std::fs::File::open(file).map_err(|e| e.to_string())?.take(1_048_577).read_to_string(&mut content).map_err(|e| e.to_string())?;
    if content.len() > 1_048_576 {
        return Err("the scene is over 1 MiB".into());
    }
    parse(&content)
}

/// Where the shots go: `LARP_SCENE_SHOTS`; else the folder of the run's log
/// file (`LARP_LOG_FILE`); else `scenes` in `fallback`.
fn shots_folder(shots: Option<std::ffi::OsString>, log_file: Option<std::ffi::OsString>, fallback: &Path) -> PathBuf {
    if let Some(shots) = shots.filter(|s| !s.is_empty()) {
        return PathBuf::from(shots);
    }
    if let Some(parent) = log_file.as_deref().map(Path::new).and_then(Path::parent).filter(|p| !p.as_os_str().is_empty()) {
        return parent.to_path_buf();
    }
    fallback.join("scenes")
}

/// Whether the title ends with the scene: the words of `LARP_SCENE_END`.
fn quits(end: Option<&str>) -> bool {
    end == Some("quit")
}

/// With `LARP_SCENE=<file>`, puts the scene's hook in the title image at
/// `base` (of the build with this BLAKE3 hash) and starts the scene; says on
/// the log why not if it cannot (the build is not the one the addresses are
/// for, the file is not a scene). Without it nothing at all is done. Call
/// before the title runs.
pub fn install(base: usize, info: &larp_pe::ImageInfo, fallback: &Path) {
    let bench = fallback.parent().and_then(bench::asked);
    let (file, steps, bench) = match bench {
        Some(Ok(bench)) => (PathBuf::from("the benchmark"), Ok(bench.steps()), Some(bench)),
        Some(Err(why)) => {
            tracing::error!("scene: no benchmark: {why}");
            return;
        }
        None => {
            let Some(file) = std::env::var_os("LARP_SCENE").filter(|v| !v.is_empty()).map(PathBuf::from) else {
                return;
            };
            let steps = read(&file);
            (file, steps, None)
        }
    };
    let steps = match steps {
        Ok(steps) => steps,
        Err(why) => {
            tracing::error!("scene: not run: {}: {why}", file.display());
            return;
        }
    };
    let camera = || if steps.iter().any(|s| matches!(s, Step::Camera(Some(_)))) { camera::install(base, info.size_of_image as usize) } else { Ok(()) };
    if let Err(why) = natives::install(crate::title::BUILD, base, info).and_then(|()| camera()) {
        tracing::error!("scene: refused, not run: {why}");
        return;
    }
    let shots = shots_folder(std::env::var_os("LARP_SCENE_SHOTS"), std::env::var_os("LARP_LOG_FILE"), fallback);
    if let Err(why) = std::fs::create_dir_all(&shots) {
        tracing::warn!("scene: the shots folder {}: {why}", shots.display());
    }
    let end = larp_core::switch::word("LARP_SCENE_END", &["quit", "stay"]);
    QUIT.store(quits(end), Ordering::Relaxed);
    process_ms();
    tracing::info!(
        "scene: {} step(s) from {}, shots to {}, then {}",
        steps.len(),
        file.display(),
        shots.display(),
        if quits(end) { "the title ends" } else { "the run goes on" }
    );
    let mut scene = Scene::new(steps, &shots, Box::new(Screen), process_ms, tequila_input::untouched_for);
    if let Some(report) = &mut scene.report {
        report.scene = std::fs::read_to_string(&file).unwrap_or_default();
        let settings = fallback.parent().and_then(|data| std::fs::read_to_string(data.join("settings.ini")).ok()).unwrap_or_default();
        report.settings = settings.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with(['#', ';'])).map(str::to_owned).collect();
        // (A summary of an earlier run is not to pass for this one's.)
        report.write();
    }
    scene.bench = bench;
    scene.resettles = !std::env::var("LARP_SCENE_RESETTLE").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"));
    *SCENE.lock().unwrap_or_else(|e| e.into_inner()) = Some(scene);
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::sync::Arc;

    use super::world::Fake;
    use super::*;

    thread_local! {
        static NOW_MS: Cell<u128> = const { Cell::new(0) };
        /// When the player last touched the controls.
        static TOUCH_MS: Cell<Option<u128>> = const { Cell::new(None) };
        static ESCAPE: Cell<bool> = const { Cell::new(false) };
        /// Since when the window has shown nothing.
        static STALL_MS: Cell<Option<u128>> = const { Cell::new(None) };
    }

    fn now() -> u128 {
        NOW_MS.with(Cell::get)
    }

    fn touched() -> Option<Duration> {
        TOUCH_MS.with(Cell::get).map(|at| Duration::from_millis((now() - at) as u64))
    }

    /// A presenter that writes a picture `take` asks of the scene (its polls) after it is asked for, or
    /// fails it, and keeps what it was asked.
    struct Camera {
        take: u32,
        fails: bool,
        waited: u32,
        pending: Option<PathBuf>,
        asked: Arc<Mutex<Vec<PathBuf>>>,
    }

    impl Pictures for Camera {
        fn ask(&mut self, path: &Path) {
            self.asked.lock().unwrap().push(path.to_path_buf());
            self.pending = Some(path.to_path_buf());
            self.waited = 0;
        }

        fn answer(&mut self, path: &Path) -> Option<Result<(), String>> {
            if self.pending.as_deref() != Some(path) {
                return None;
            }
            self.waited = self.waited.saturating_add(1);
            if self.waited < self.take {
                return None;
            }
            self.pending = None;
            Some(if self.fails { Err("disk full".into()) } else { Ok(()) })
        }
    }

    fn scene(text: &str, take: u32, fails: bool) -> (Scene, Arc<Mutex<Vec<PathBuf>>>) {
        NOW_MS.with(|c| c.set(0));
        TOUCH_MS.with(|c| c.set(None));
        let asked = Arc::new(Mutex::new(Vec::new()));
        let camera = Camera { take, fails, waited: 0, pending: None, asked: asked.clone() };
        STALL_MS.with(|c| c.set(None));
        ESCAPE.with(|c| c.set(false));
        let mut scene = Scene::new(parse(text).unwrap(), Path::new("/shots"), Box::new(camera), now, touched);
        (scene.shown, scene.frame_times, scene.focused) = (presented, frame_times, || true);
        scene.escape = || ESCAPE.with(Cell::get);
        (scene, asked)
    }

    /// The window shows a frame every 10 ms, until it stalls.
    fn presented() -> u64 {
        let at = STALL_MS.with(Cell::get).map_or(now(), |stall| stall.min(now()));
        (at / 10) as u64
    }

    fn frame_times() -> Vec<f32> {
        vec![10.0; presented() as usize]
    }

    /// Ticks at 100 ms a frame until the scene ends. Gives the end, the steps the world saw and the shots asked, in order.
    fn run(text: &str, take: u32, fails: bool) -> (End, Vec<String>, Vec<PathBuf>) {
        let (mut scene, asked) = scene(text, take, fails);
        let world = Fake::default();
        for frame in 0..10_000 {
            NOW_MS.with(|c| c.set(c.get() + 100));
            if let Some(end) = scene.tick(frame, true, &world) {
                return (end, world.did.take(), asked.lock().unwrap().clone());
            }
        }
        panic!("the scene never ended");
    }

    #[test]
    fn a_scene_runs_its_steps_in_order_and_ends_after_its_last_shot_is_written() {
        let text = "go dock 10 20 3 90\nclock 21:30\nweather am_rain\nwait 2\nshot dock-night\ngo pier 40 50 air\nshot pier";
        let (end, did, shots) = run(text, 3, false);
        assert_eq!(end, End::Done);
        let rain = joaat("am_rain");
        assert_eq!(did, ["go 10 20".to_owned(), "clock 21:30".into(), format!("weather {rain:#x}"), "go 40 50".into()]);
        assert_eq!(shots, [Path::new("/shots").join("dock-night.png"), Path::new("/shots").join("pier.png")]);
    }

    #[test]
    fn a_measure_is_of_the_last_frames() {
        assert_eq!(latest(&[50.0, 20.0, 30.0, 10.0], 45.0), [30.0, 10.0]);
        assert_eq!((latest(&[], 10.0), latest(&[5.0], 10.0)), (vec![], vec![5.0]));
        assert_eq!(parse("measure city 10").unwrap(), [Step::Measure("city".into(), 10_000)]);
        assert!(parse("measure city").is_err() && parse("measure city 600").is_err() && parse("decide").is_err());
        assert_eq!(run("wait 1\nmeasure a 2\nclock 6:00", 1, false).0, End::Done);
    }

    #[test]
    fn the_weather_is_the_joaat_hash_of_its_lower_case_name() {
        // The title's own hash of its clear-weather name.
        assert_eq!(joaat("AM_Sunny"), joaat("am_sunny"));
        assert_ne!(joaat("am_sunny"), joaat("am_rain"));
        assert_eq!(joaat(""), 0);
    }

    #[test]
    fn a_shot_from_elsewhere_than_the_place_gone_to_loses_the_run() {
        let far = |text: &str| {
            let (mut scene, asked) = scene(text, 1, false);
            let world = Fake::default();
            world.camera.set(Some([900.0, 0.0, 0.0]));
            for frame in 0..10_000 {
                NOW_MS.with(|c| c.set(c.get() + 100));
                // The camera follows at first, and stays behind from the wait on.
                world.follows_after.set(if matches!(scene.doing, Doing::Wait { .. }) { u32::MAX } else { world.follows_after.get() });
                if let Some(end) = scene.tick(frame, true, &world) {
                    return (end, asked.lock().unwrap().len());
                }
            }
            panic!("the scene never ended");
        };
        let (end, shots) = far("go dock 10 20 3\nwait 1\nshot a");
        assert!(matches!(&end, End::Lost(m) if m.starts_with("shot a: the camera is ")), "{end:?}");
        assert_eq!(shots, 0, "no picture of the wrong place");
        // With no `go` the view is the save's own, wherever its camera stands.
        assert_eq!(far("wait 1\nshot a"), (End::Done, 1));
    }

    #[test]
    fn a_step_after_a_shot_waits_for_the_file() {
        let (mut scene, asked) = scene("shot a\nclock 6:00", 200, false);
        let world = Fake::default();
        let mut frame = 0;
        while asked.lock().unwrap().is_empty() {
            frame += 1;
            assert!(frame < 2_000, "no shot asked");
            NOW_MS.with(|c| c.set(c.get() + 100));
            assert_eq!(scene.tick(frame, true, &world), None);
        }
        for _ in 0..50 {
            frame += 1;
            NOW_MS.with(|c| c.set(c.get() + 100));
            assert_eq!(scene.tick(frame, true, &world), None);
        }
        assert!(world.did.borrow().is_empty(), "a step ran before the shot was written: {:?}", world.did.borrow());
        let end = loop {
            frame += 1;
            assert!(frame < 5_000);
            NOW_MS.with(|c| c.set(c.get() + 100));
            if let Some(end) = scene.tick(frame, true, &world) {
                break end;
            }
        };
        assert_eq!(end, End::Done);
        assert_eq!(*world.did.borrow(), ["clock 6:0"]);
    }

    #[test]
    fn a_shot_that_fails_or_never_comes_loses_the_run() {
        for (name, take, fails, why) in [("failed", 2, true, "disk full"), ("never written", u32::MAX, false, "not written in 30 s")] {
            let (end, did, _) = run("shot a\nclock 6:00", take, fails);
            assert!(matches!(&end, End::Lost(m) if m.contains(why)), "case {name}: {end:?}");
            assert!(!did.iter().any(|d| d.starts_with("clock")), "case {name}: ran on after the shot: {did:?}");
        }
    }

    #[test]
    fn the_scene_waits_for_the_world_and_holds_while_the_ped_is_gone() {
        let (mut scene, _) = scene("clock 7:00", 1, false);
        let world = Fake::default();
        let up = READY_TICKS + AFTER_TICKS;
        for frame in 0..up - 2 {
            assert_eq!(scene.tick(frame, true, &world), None);
        }
        // The ped going away restarts its readiness, not the scene.
        assert_eq!(scene.tick(0, false, &world), None);
        for frame in 0..READY_TICKS - 1 {
            assert_eq!(scene.tick(frame, true, &world), None);
        }
        assert!(world.did.borrow().is_empty());
        assert_eq!(scene.tick(0, true, &world), Some(End::Done));
        assert_eq!(*world.did.borrow(), ["clock 7:0"]);
    }

    #[test]
    fn freeze_empty_and_hide_hold_the_world_until_the_scene_ends() {
        let text = "freeze on\nempty on\nplayer hide\nwait 1\nshot held";
        let (mut scene, _) = scene(text, 1, false);
        let world = Fake::default();
        let mut seen = Vec::new();
        for frame in 0..5_000 {
            NOW_MS.with(|c| c.set(c.get() + 100));
            let end = scene.tick(frame, true, &world);
            seen.extend(world.did.take());
            if end.is_some() {
                break;
            }
        }
        let order = |what: &str| seen.iter().position(|d| d == what).unwrap_or_else(|| panic!("no {what}: {seen:?}"));
        assert!(order("wind 0") < order("scale 0"));
        assert!(seen.contains(&"visible false".to_owned()));
        assert!(seen.contains(&"no population".to_owned()));
        assert!(seen.contains(&"clear".to_owned()));
        // The end gives time and wind back and shows the player again.
        assert!(seen.contains(&"scale 1".to_owned()) && seen.contains(&"wind -1".to_owned()), "{seen:?}");
        assert!(world.hidings.get() <= 1);
    }

    #[test]
    fn whoever_takes_the_controls_keeps_them_and_the_game_does_not_end_under_their_hands() {
        let text = "go dock 10 20 3 90\ncamera 1 2 3 -4 90\nfreeze on\nwait 30\ngo pier 40 50 6 90\nshot pier";
        let (mut scene, asked) = scene(text, 1, false);
        let world = Fake::default();
        let tick = |scene: &mut Scene, touches: bool| {
            NOW_MS.with(|c| c.set(c.get() + 100));
            if touches {
                TOUCH_MS.with(|c| c.set(Some(now())));
            }
            let end = scene.tick(1, true, &world);
            (end, world.did.take())
        };
        while !matches!(scene.doing, Doing::Wait { .. }) {
            assert_eq!(tick(&mut scene, false).0, None);
        }
        tick(&mut scene, false);
        assert_eq!(tick(&mut scene, false).1, ["from 1 2 3", "scale 0"], "the scene has the camera, and time stands still");
        // One touch, and all of it is theirs. (The camera they turn is far off by the scene's lights.)
        assert_eq!(tick(&mut scene, true).1, ["title cameras", "scale 1", "wind -1"]);
        world.camera.set(Some([900.0, 0.0, 0.0]));
        world.follows_after.set(u32::MAX);
        let (mut end, mut did) = (None, Vec::new());
        for n in 0..1_000 {
            let (now, more) = tick(&mut scene, n % 50 == 0);
            did.extend(more);
            end = end.or(now);
        }
        // It went on with its steps, but nobody walked them, turned their camera or stopped time, and their view lost nothing.
        assert_eq!((end, asked.lock().unwrap().len()), (Some(End::Done), 1));
        assert_eq!(did, ["go 40 50"]);
        // The title stays as long as they play, and for a minute after.
        assert!(!scene.may_end());
        for _ in 0..590 - 50 {
            tick(&mut scene, false);
        }
        assert!(!scene.may_end());
        for _ in 0..60 {
            tick(&mut scene, false);
        }
        assert!(scene.may_end());
    }

    #[test]
    fn a_player_who_lets_go_of_the_controls_is_brought_back_and_the_wait_begins_again() {
        let (mut scene, asked) = scene("clock 12:00\ngo dock 10 20 3\ncamera 1 2 3 -4 90\nwait 30\nshot dock", 1, false);
        let world = Fake::default();
        let tick = |scene: &mut Scene, touches: bool| {
            NOW_MS.with(|c| c.set(c.get() + 100));
            if touches {
                TOUCH_MS.with(|c| c.set(Some(now())));
            }
            let end = scene.tick(1, true, &world);
            (end, world.did.take())
        };
        while !matches!(scene.doing, Doing::Wait { .. }) {
            assert_eq!(tick(&mut scene, false).0, None);
        }
        // They play for a while, and walk off.
        for _ in 0..100 {
            assert_eq!(tick(&mut scene, true).0, None);
        }
        world.at.set([500.0, 600.0, 3.0]);
        // Ten seconds after the last touch the scene goes back to its place and its time, by the title's camera, and only then takes its own again and
        // waits as long as it was to.
        let (mut end, mut did, mut ticks) = (None, Vec::new(), 0);
        while end.is_none() && ticks < 2_000 {
            let (now, more) = tick(&mut scene, false);
            did.extend(more);
            end = now;
            ticks += 1;
        }
        did.dedup();
        assert_eq!((end, asked.lock().unwrap().len()), (Some(End::Done), 1));
        assert_eq!(did, ["clock 12:0", "go 10 20", "from 1 2 3", "title cameras"]);
        assert!((400..500).contains(&ticks), "{ticks}");
    }

    /// Runs a scene the player touches once, `at` ms after the wait before its measure begins. Gives how long it took from that wait on, and what of the
    /// measure's own steps the scene began: `r`eady, `w`ait, `m`easure.
    fn touched_once(text: &str, at: u128, resettles: bool) -> (u128, String) {
        let (mut scene, _) = scene(text, 1, false);
        scene.resettles = resettles;
        let world = Fake::default();
        let (mut began, mut did, mut last) = (None, String::new(), (0, ' '));
        for frame in 0..10_000 {
            NOW_MS.with(|c| c.set(c.get() + 100));
            if began.is_some_and(|began| now() == began + at) {
                TOUCH_MS.with(|c| c.set(Some(now())));
            }
            let end = scene.tick(frame, true, &world);
            let (what, until) = match scene.doing {
                Doing::Ready { until_ms, .. } => ('r', until_ms),
                Doing::Wait { until_ms } => ('w', until_ms),
                Doing::Measure { until_ms, .. } => ('m', until_ms),
                _ => (' ', 0),
            };
            if what == 'w' {
                began = began.or(Some(now()));
            }
            if what != ' ' && last != (until, what) {
                did.push(what);
            }
            last = (until, what);
            if let Some(end) = end {
                assert_eq!(end, End::Done);
                return (now() - began.unwrap(), did);
            }
        }
        panic!("the scene never ended");
    }

    #[test]
    fn a_measure_the_player_touched_settles_and_begins_again() {
        for text in ["go dock 10 20 3\nwait 6\nmeasure a 5\nclock 6:00", "wait 6\nmeasure a 5\nclock 6:00"] {
            // Nobody touches it.
            assert_eq!(touched_once(text, 1_000_000, true), (11_000, "wm".into()), "{text}");
            // While it settles; the measure they would have been in is not taken.
            let (ms, did) = touched_once(text, 3_000, true);
            assert!(did.ends_with("wm") && ms >= 3_000 + 10_000 + 11_000, "{text}: {did} {ms}");
            // While it measures: it would have been over three seconds later, under their hands.
            let (ms, did) = touched_once(text, 8_000, true);
            assert_eq!(did, "wmwm", "{text}");
            assert!(ms >= 8_000 + 10_000 + 11_000, "{text}: {ms}");
            // As it was.
            assert_eq!(touched_once(text, 8_000, false), (11_000, "wm".into()), "{text}");
        }
    }

    #[test]
    fn what_settles_the_world_for_a_measure_is_right_before_it() {
        let (mut scene, _) = scene("wait 9\nclock 6:00\nready 2\nwait 1\nmeasure a 5\nwait 3\nshot b", 1, false);
        let mut of = |next| {
            scene.next = next;
            scene.spoilt().map(|(from, name)| (from, name.to_owned()))
        };
        let a = Some((2, "a".to_owned()));
        // The wait before the clock is another step's; the one after the measure settles a picture.
        assert_eq!([0, 1, 3, 4, 5, 6].map(&mut of), [None, None, a.clone(), a.clone(), a, None]);
        scene.resettles = false;
        scene.next = 5;
        assert_eq!(scene.spoilt(), None);
    }

    #[test]
    fn a_camera_stays_until_the_next_go_and_a_scene_without_the_one_it_wants_is_lost() {
        let text = "go dock 10 20 3\ncamera 1 2 3 -4 90\nwait 1\nshot a\ngo pier 40 50 6\nwait 1\nshot b";
        let (end, mut did, shots) = run(text, 1, false);
        assert_eq!((end, shots.len()), (End::Done, 2));
        did.dedup();
        assert_eq!(did, ["go 10 20", "from 1 2 3", "go 40 50", "title cameras"].map(str::to_owned));
        let (mut scene, asked) = scene(text, 1, false);
        let world = Fake::default();
        world.no_camera.set(true);
        let end = (0..10_000).find_map(|frame| {
            NOW_MS.with(|c| c.set(c.get() + 100));
            scene.tick(frame, true, &world)
        });
        assert_eq!((end, asked.lock().unwrap().len()), (Some(End::Lost("no camera".into())), 0));
        assert_eq!(
            parse("camera 1 2 3 -4 90 35\ncamera off").unwrap(),
            [Step::Camera(Some(Pose { at: [1.0, 2.0, 3.0], pitch: -4.0, heading: 90.0, fov: 35.0 })), Step::Camera(None)]
        );
        for text in ["camera", "camera on", "camera 1 2 3 4", "camera 1 2 3 4 5 6 7", "camera 1 2 3 4 north"] {
            assert!(parse(text).is_err(), "{text}");
        }
    }

    #[test]
    fn a_scene_presses_keys_and_changes_settings() {
        let set = |key: &str, value: &str| Step::Set(key.into(), value.into());
        assert_eq!(
            parse("key F9\nkey down 7\nset taa off\nset panel_scale 150%\nset texture_detail 2 levels  down # words").unwrap(),
            [Step::Key(0x78, 1), Step::Key(0x28, 7), set("taa", "off"), set("panel_scale", "150%"), set("texture_detail", "2 levels down")]
        );
        // A setting that is none loses the run: the picture after it would show something else than it says. (Without a window keys go nowhere.)
        let (end, _, shots) = run("key f9\nset no_such_thing 1\nshot a", 1, false);
        assert!(matches!(&end, End::Lost(why) if why.contains("no_such_thing")), "{end:?}");
        assert!(shots.is_empty());
    }

    #[test]
    fn parse_reads_each_step_and_names_the_line_it_refuses() {
        let steps = parse(
            "# a comment\n\ngo dock 1 2 air:50 -  # trailing\nclock 9\nwait 0.25\nready 2\nweather AM_Fog\nshot dock.1\nfreeze\nfreeze off\nempty\nempty off\nplayer hide\nplayer show",
        )
        .unwrap();
        assert_eq!(
            steps,
            [
                Step::Go(Stop { name: "dock".into(), x: 1.0, y: 2.0, z: Height::Air(Some(50.0)), heading: None }),
                Step::Clock(9, 0),
                Step::Wait(250),
                Step::Ready(2000),
                Step::Weather("am_fog".into()),
                Step::Shot("dock.1".into()),
                Step::Freeze(true),
                Step::Freeze(false),
                Step::Empty(true),
                Step::Empty(false),
                Step::HidePlayer(true),
                Step::HidePlayer(false),
            ]
        );
        let refused = [
            ("go 1 2 3", 1),
            ("go a 1 2 north", 1),
            ("clock 6:00\nclock 24:00", 2),
            ("clock 6:60", 1),
            ("wait -1", 1),
            ("wait soon", 1),
            ("ready", 1),
            ("weather am-rain", 1),
            ("shot ../escape", 1),
            ("shot a/b", 1),
            ("shot", 1),
            ("shot a\nshot a", 2),
            ("jump 3", 1),
            ("freeze now", 1),
            ("empty yes", 1),
            ("freeze pause", 1),
            ("player", 1),
            ("key", 1),
            ("key f12", 1),
            ("key up 0", 1),
            ("key up 2 3", 1),
            ("set taa", 1),
        ];
        for (text, line) in refused {
            let why = parse(text).expect_err(text);
            assert!(why.starts_with(&format!("line {line}:")), "{text:?}: {why}");
        }
        assert!(parse("# only a comment\n").is_err());
    }

    /// A run whose scene cannot be read is a run for nothing: `TEQUILA_TEST_SCENES` is the folder of those to look at.
    #[test]
    #[ignore = "needs a folder of scenes"]
    fn the_scenes_of_a_folder_can_be_read() {
        let folder = std::env::var_os("TEQUILA_TEST_SCENES").expect("TEQUILA_TEST_SCENES");
        let mut wrong = Vec::new();
        for file in std::fs::read_dir(folder).unwrap().map(|f| f.unwrap().path()) {
            let is = file.file_name().is_some_and(|name| name.to_string_lossy().starts_with("scene-")) && file.extension().is_some_and(|e| e == "txt");
            if !is {
                continue;
            }
            match parse(&std::fs::read_to_string(&file).unwrap()) {
                Err(why) => wrong.push(format!("{}: {why}", file.display())),
                Ok(steps) => wrong.extend(steps.iter().filter_map(|step| match step {
                    Step::Set(key, value) => Some(format!("{}: {}", file.display(), crate::settings::named(key, value).err()?)),
                    _ => None,
                })),
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn a_go_reads_its_heading_and_its_height() {
        let steps = parse("go a 1 2 3 90\ngo b 4 5 air\ngo c 6 7 -8.5 -").unwrap();
        let [Step::Go(a), Step::Go(b), Step::Go(c)] = &steps[..] else { panic!("{steps:?}") };
        assert_eq!((a.heading, a.z), (Some(90.0), Height::Feet(3.0)));
        assert_eq!((b.heading, b.z), (None, Height::Air(None)));
        assert_eq!((c.heading, c.z), (None, Height::Feet(-8.5)));
    }

    #[test]
    fn the_test_spot_scene_parses_and_does_what_the_owner_asked() {
        let steps = parse(include_str!("../../../../docs/scenes/test-spot.txt")).unwrap();
        assert!(matches!(steps[0], Step::Go(_)), "go first: {steps:?}");
        for want in [
            Step::Clock(12, 0),
            Step::Weather("am_sunny".into()),
            Step::Empty(true),
            Step::HidePlayer(true),
            Step::Freeze(true),
            Step::Wait(5000),
        ] {
            assert!(steps.contains(&want), "{want:?} is not in {steps:?}");
        }
        assert!(matches!(steps.last(), Some(Step::Shot(_))), "the shot comes last: {steps:?}");
    }

    #[test]
    fn the_shots_go_where_asked_else_beside_the_log_else_beside_the_temp_folder() {
        let os = |s: &str| Some(std::ffi::OsString::from(s));
        let temp = Path::new("data").join("temp");
        assert_eq!(shots_folder(os("shots"), os("logs/run.log"), &temp), Path::new("shots"));
        assert_eq!(shots_folder(os(""), os("logs/run.log"), &temp), Path::new("logs"));
        assert_eq!(shots_folder(None, os("logs/run.log"), &temp), Path::new("logs"));
        assert_eq!(shots_folder(None, os("run.log"), &temp), temp.join("scenes"), "a bare file name has no folder");
        assert_eq!(shots_folder(None, None, &temp), temp.join("scenes"));
    }

    /// A benchmark in a folder of its own: how it ended, the summary it wrote and what the world was asked.
    fn benchmark(name: &str, text: &str, prepare: impl Fn(&mut Scene, &Fake)) -> (End, serde_json::Value, Vec<String>, Vec<String>) {
        let folder = std::env::temp_dir().join(format!("tequila-scene-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (mut scene, _) = scene(text, 1, false);
        let Some(Step::Benchmark(said)) = scene.steps.first().cloned() else { panic!("no benchmark: {text}") };
        let stops: Vec<_> = scene.steps.iter().filter_map(|step| if let Step::Go(stop) = step { Some(stop.name.clone()) } else { None }).collect();
        scene.shots = folder.clone();
        scene.report = Some(report::Report::new(said, stops.into_iter(), folder.join(SUMMARY)));
        let world = Fake::default();
        for frame in 0..20_000 {
            NOW_MS.with(|c| c.set(c.get() + 100));
            prepare(&mut scene, &world);
            if let Some(end) = scene.tick(frame, true, &world) {
                let summary = serde_json::from_slice(&std::fs::read(folder.join(SUMMARY)).unwrap()).unwrap();
                std::fs::remove_dir_all(&folder).unwrap();
                return (end, summary, world.did.take(), world.player_asks.take());
            }
        }
        panic!("the scene never ended");
    }

    fn statuses(summary: &serde_json::Value) -> Vec<&str> {
        summary["stops"].as_array().unwrap().iter().map(|stop| stop["status"].as_str().unwrap()).collect()
    }

    #[test]
    fn the_conditions_of_a_benchmark_are_read_and_bad_ones_refused() {
        assert_eq!(
            parse("benchmark flicker\nwanted 0\ninvincible on\ninvincible off\ngo a 1 2 3\ncamera 1 2 3 0 0\nglide 4 5 6 -5 360 60").unwrap()[..4],
            [Step::Benchmark("flicker".into()), Step::Wanted(0), Step::Invincible(true), Step::Invincible(false)]
        );
        for (text, line) in [
            ("wanted 6", 1),
            ("wanted", 1),
            ("invincible yes", 1),
            ("benchmark a/b", 1),
            ("clock 1:00\nbenchmark late", 2),
            ("benchmark twice\ngo a 1 2 3\ngo a 4 5 6", 3),
            ("go a 1 2 3\nglide 1 2 3 0 0", 2),
            ("camera 1 2 3 0 0\ngo a 1 2 3\nglide 1 2 3 0 0", 3),
            ("glide 1 2 3", 1),
        ] {
            let why = parse(text).expect_err(text);
            assert!(why.starts_with(&format!("line {line}:")), "{text:?}: {why}");
        }
        assert!(parse("benchmark empty\nwait 1").is_err());
        // Without `benchmark` two stops of a name stay allowed.
        assert!(parse("go a 1 2 3\ngo a 1 2 3").is_ok());
    }

    #[test]
    fn a_benchmark_sums_up_each_stop_and_what_was_asked() {
        let text = "benchmark ok\nwanted 2\ninvincible off\nclock 12:00\nweather am_sunny\ngo a 10 20 3\nshot a1\nwait 1\nshot a2\nmeasure still 2\n\
                    go b 30 40 3\nclock 22:30\ncamera 0 0 0 0 0\nglide 10 0 0 0 360\nmeasure pan 4";
        let (end, summary, did, asked) = benchmark("ok", text, |_, _| {});
        assert_eq!(end, End::Done);
        assert_eq!((summary["outcome"].as_str(), statuses(&summary)), (Some("completed"), vec!["passed", "passed"]));
        let [a, b] = &summary["stops"].as_array().unwrap()[..] else { panic!("{summary}") };
        assert_eq!(a["shots"], serde_json::json!(["a1.png", "a2.png"]));
        assert_eq!((a["clock"].as_str(), a["weather"].as_str(), a["wanted"].as_u64()), (Some("12:00"), Some("am_sunny"), Some(2)));
        assert_eq!(b["clock"].as_str(), Some("22:30"));
        assert_eq!((a["measures"][0]["frames"].as_u64(), a["measures"][0]["fps"].as_f64(), a["measures"][0]["p99_ms"].as_f64()), (Some(200), Some(100.0), Some(10.0)));
        assert_eq!(a["measures"][0]["unfocused"], false);
        assert_eq!(asked[..2], ["wanted 0", "wanted 2"], "the scene's own none first, then what it says");
        assert!(asked.contains(&"invincible false".to_owned()), "{asked:?}");
        // The camera went from the first pose towards the second while it measured.
        let along: Vec<f32> = did.iter().filter_map(|d| d.strip_prefix("from ")?.split(' ').next()?.parse().ok()).collect();
        assert!(along.first() == Some(&0.0) && along.iter().any(|&x| x > 4.0 && x < 6.0) && along.last().is_some_and(|&x| x > 9.5), "{along:?}");
    }

    #[test]
    fn a_measure_without_frames_fails_its_stop_and_the_next_one_runs() {
        let text = "benchmark stalled\ngo a 10 20 3\nmeasure dead 2\nshot never\ngo b 30 40 3\nshot b1\nmeasure alive 2";
        // The window stops presenting before the first measure, and goes on again at the second stop. (The times of the frames of before are still there.)
        let (end, summary, ..) = benchmark("stalled", text, |_, world| {
            let x = world.at.get()[0];
            STALL_MS.with(|c| c.set((x == 10.0).then(|| c.get().unwrap_or_else(now))));
        });
        assert_eq!(end, End::Done);
        assert_eq!((summary["outcome"].as_str(), statuses(&summary)), (Some("failed"), vec!["failed", "passed"]));
        let a = &summary["stops"][0];
        assert!(a["error"].as_str().unwrap().contains("no present progress"), "{a}");
        assert_eq!((a["shots"].clone(), a["measures"].clone()), (serde_json::json!([]), serde_json::json!([])), "the rest of the stop is left out");
        assert_eq!(summary["stops"][1]["shots"], serde_json::json!(["b1.png"]));
    }

    #[test]
    fn a_measure_without_frames_loses_a_plain_scene() {
        let (mut scene, _) = scene("measure dead 2\nclock 6:00", 1, false);
        let world = Fake::default();
        STALL_MS.with(|c| c.set(Some(0)));
        let end = (0..10_000).find_map(|frame| {
            NOW_MS.with(|c| c.set(c.get() + 100));
            scene.tick(frame, true, &world)
        });
        assert!(matches!(&end, Some(End::Lost(why)) if why.starts_with("measure dead: no present progress")), "{end:?}");
    }

    #[test]
    fn a_benchmark_goes_on_past_a_failed_stop_and_lets_its_holds_go() {
        let text = "benchmark past\ngo a 10 20 3\nfreeze on\ncamera 1 2 3 0 0\nwait 1\nset no_such_thing 1\nshot a1\ngo b 30 40 3\nshot b1";
        let (end, summary, did, _) = benchmark("past", text, |_, _| {});
        assert_eq!(end, End::Done);
        assert_eq!((summary["outcome"].as_str(), statuses(&summary)), (Some("failed"), vec!["failed", "passed"]));
        assert!(summary["stops"][0]["error"].as_str().unwrap().contains("no_such_thing"), "{summary}");
        let go = did.iter().position(|d| d == "go 30 40").unwrap();
        assert!(did[..go].contains(&"scale 1".to_owned()) && did[..go].contains(&"title cameras".to_owned()), "{did:?}");
    }

    #[test]
    fn a_benchmark_that_fails_before_its_first_stop_or_waits_for_ever_for_a_save_says_so() {
        let (end, summary, ..) = benchmark("early", "benchmark early\nset no_such_thing 1\ngo a 1 2 3\nshot a", |_, _| {});
        assert!(matches!(end, End::Lost(_)), "{end:?}");
        assert_eq!((summary["outcome"].as_str(), statuses(&summary)), (Some("failed"), vec!["not_run"]));
        let (end, summary, ..) = benchmark("saving", "benchmark saving\ngo a 1 2 3\nfreeze on\ngo b 4 5 6\nwait 1", |_, world| world.saves.set(true));
        assert_eq!((end, statuses(&summary)), (End::Done, vec!["failed", "passed"]));
        assert!(summary["stops"][0]["error"].as_str().unwrap().contains("still saving"), "{summary}");
    }

    #[test]
    fn a_benchmark_whose_player_is_gone_for_good_ends() {
        let folder = std::env::temp_dir().join(format!("tequila-scene-{}-gone", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (mut scene, _) = scene("go a 1 2 3\nwait 3600", 1, false);
        scene.report = Some(report::Report::new("gone".into(), ["a".to_owned()].into_iter(), folder.join(SUMMARY)));
        let world = Fake::default();
        while !matches!(scene.doing, Doing::Wait { .. }) {
            NOW_MS.with(|c| c.set(c.get() + 100));
            assert_eq!(scene.tick(1, true, &world), None);
        }
        let end = (0..2_000).find_map(|frame| {
            NOW_MS.with(|c| c.set(c.get() + 100));
            scene.tick(frame, false, &world)
        });
        assert!(matches!(&end, Some(End::Lost(why)) if why.contains("gone")), "{end:?}");
        let summary: serde_json::Value = serde_json::from_slice(&std::fs::read(folder.join(SUMMARY)).unwrap()).unwrap();
        assert_eq!((summary["outcome"].as_str(), statuses(&summary)), (Some("failed"), vec!["failed"]));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// The stick drifts: a touch at every tick.
    fn drifts() {
        TOUCH_MS.with(|c| c.set(Some(now())));
    }

    #[test]
    fn a_benchmark_ignores_touches_and_runs_straight_through() {
        let text = "benchmark drift\ngo a 10 20 3\nfreeze on\nwait 1\nshot a1\nmeasure still 2\ngo b 30 40 3\nshot b1\nmeasure other 2";
        let quiet = benchmark("quiet", text, |_, _| {});
        let (end, summary, did, _) = benchmark("drift", text, |scene, _| {
            drifts();
            assert!(!scene.theirs && !scene.strayed);
        });
        assert_eq!(end, End::Done);
        assert_eq!((summary["outcome"].as_str(), statuses(&summary)), (Some("completed"), vec!["passed", "passed"]));
        assert_eq!(did, quiet.2, "the world is asked the same as with nobody there: held, and no way back");
        assert!(summary["stops"].as_array().unwrap().iter().all(|stop| stop["player_took_over"] == false), "{summary}");
    }

    #[test]
    fn a_plain_scene_still_yields_to_touches_and_ignores_escape() {
        let (mut scene, _) = scene("go a 10 20 3\nmeasure still 2", 1, false);
        let world = Fake::default();
        ESCAPE.with(|c| c.set(true));
        for frame in 0..2_000 {
            NOW_MS.with(|c| c.set(c.get() + 100));
            drifts();
            assert_eq!(scene.tick(frame, true, &world), None, "a measure does not end under their hands");
        }
        assert!(scene.theirs && scene.strayed && !scene.may_end());
    }

    #[test]
    fn escape_cancels_a_benchmark_and_the_summary_says_so() {
        let text = "benchmark stop\ngo a 10 20 3\nfreeze on\nwait 1\nwait 3600\ngo b 30 40 3";
        let (end, summary, did, _) = benchmark("cancel", text, |scene, _| {
            drifts();
            // (In the second wait: the freeze has been applied by then.)
            ESCAPE.with(|c| c.set(scene.next == 5));
        });
        assert_eq!(end, End::Cancelled);
        assert_eq!((summary["outcome"].as_str(), statuses(&summary)), (Some("cancelled"), vec!["cancelled", "not_run"]));
        assert!(did.contains(&"scale 1".to_owned()), "the freeze is let go: {did:?}");
    }

    #[test]
    fn a_summary_that_is_not_finished_says_incomplete() {
        let mut report = report::Report::new("half".into(), ["a".to_owned(), "b".to_owned()].into_iter(), PathBuf::from("unwritten/summary.json"));
        report.begins();
        let summary = report.json();
        assert_eq!((summary["outcome"].as_str(), statuses(&summary)), (Some("incomplete"), vec!["running", "not_run"]));
    }

    #[test]
    fn the_flicker_benchmark_parses_and_holds_its_contract() {
        let steps = parse(include_str!("../../../../docs/scenes/flicker-test.txt")).unwrap();
        assert!(matches!(&steps[0], Step::Benchmark(name) if name == "flicker-test"), "{steps:?}");
        for want in [Step::Wanted(0), Step::Invincible(true), Step::Clock(12, 0), Step::Weather("am_sunny".into()), Step::Freeze(true), Step::Freeze(false)] {
            assert!(steps.contains(&want), "{want:?} is not in {steps:?}");
        }
        let count = |is: fn(&Step) -> bool| steps.iter().filter(|s| is(s)).count();
        assert_eq!(count(|s| matches!(s, Step::Go(_))), 2);
        assert_eq!(count(|s| matches!(s, Step::Shot(_))), 6);
        assert_eq!(count(|s| matches!(s, Step::Measure(..))), 2);
        assert_eq!(count(|s| matches!(s, Step::Glide(_))), 2);
        // It runs to its end with every stop passed.
        let text = include_str!("../../../../docs/scenes/flicker-test.txt");
        let (end, summary, ..) = benchmark("flicker", text, |_, _| {});
        assert_eq!((end, summary["outcome"].as_str(), statuses(&summary)), (End::Done, Some("completed"), vec!["passed", "passed"]), "{summary}");
    }

    #[test]
    fn a_view_line_of_the_log_is_pasted_as_it_is() {
        use crate::engine::view_log::{Sample, View, line};
        let at = Sample { feet: [1.0, -2.0, 3.0], camera: [4.0, 5.0, 6.0], pitch: -7.0, heading: 90.0, clock: (6, 5), weather: 0 };
        let view = View { at, fov: 45.0, weather: 0x54A6_9840, next: 0x614A_1F91 };
        let steps = parse(&line(&view)).unwrap();
        assert_eq!(
            steps,
            [
                Step::Go(Stop { name: "repro".into(), x: 1.0, y: -2.0, z: Height::Feet(3.0), heading: None }),
                Step::Camera(Some(Pose { at: [4.0, 5.0, 6.0], pitch: -7.0, heading: 90.0, fov: 45.0 })),
                Step::Clock(6, 5),
                Step::Weather("0x54a69840".into()),
            ]
        );
    }

    #[test]
    fn a_weather_is_a_name_or_its_hash() {
        assert_eq!(weather_hash("sunny"), Some(0x614A_1F91));
        assert_eq!(weather_hash("0x614a1f91"), Some(0x614A_1F91));
        assert_eq!(parse("weather 0X614A1F91").unwrap(), [Step::Weather("0x614a1f91".into())]);
        assert!(parse("weather 0x").is_err());
        assert!(parse("weather 0x100000000").is_err());
    }

    #[test]
    fn the_title_ends_only_when_asked_to() {
        assert!(quits(Some("quit")));
        assert!(!quits(Some("stay")));
        assert!(!quits(None));
    }
}
