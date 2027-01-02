//! Light in the place of what rays would find, while nothing is built for them: the light
//! estimate, the reflection estimate, and the limits on the light in smoke and fog.
//!
//! The title asks rays for the light that comes from walls and floors, and for what is
//! reflected where the screen does not show it. On a card without inline ray queries, or with
//! ray tracing off, they find nothing (`crate::rt::tell_translator`), and its programs leave the
//! sky's light everywhere or none: rooms are black, floors white. Right after such a program,
//! on the same list, passes of ours put an estimate there: the light the surfaces on the screen
//! sent out in the frame before, in 64x36 cells, gathered at 160x90 points, and besides what was
//! last seen in every direction of the world. The rays of the title's own probes find in that
//! what is where they go (`answer`), and the title makes of it the light of surfaces itself;
//! only where that is not possible is the estimate put over its picture (`raise`).
//!
//! From Darner (`native/crates/darner-pc/src/render/estimate.rs` and `shaders/estimate.hlsl` at
//! v2026.12.28.01, 738fa445, GPL-3.0-or-later; the light by probes is its pull request 1335, by
//! Avngr001; that a stand-in can be put there is a find of one of its contributors). Darner's
//! own renderer binds the title's views by number; here they are found and viewed as this
//! layer's port of its earlier estimate did on VODKA (`crate::draw`, `draw/estimate.rs`). Ours:
//! the reflection estimate goes by the title's word on what is indoors, the player's numbers
//! for the light's steadiness and lamps, and the limits as multiples of the player's.
//!
//! Every choice counts from the next frame on. `LARP_ESTIMATE=0` leaves all of it out.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use crate::host::HostList;

/// What a program of the title's does that something of ours follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    /// Has the light of surfaces that comes from others ready.
    Resolves,
    /// The same, by programs that have all they write one entry further on.
    ResolvesFurther,
    /// Keeps the light the visible surfaces send out.
    Keeps,
    /// Adds the lamps' light to what the air scatters.
    Air,
    /// The same for what one sees through, and particles: smoke, dust, glass.
    Transparent,
    /// Gives rays of reflections that found nothing the sky's light.
    Misses,
    /// Gives rays of its probes that found nothing the sky's light.
    Probes,
    /// Measures light at places of the title's choosing (a phone's screen is lit by it).
    Measures,
}

pub(crate) const ROLES: usize = 8;

/// By the hashes of their programs.
const PROGRAMS: [(u64, Role); 12] = [
    (0x2fc5_d11e_ce80_c884, Role::Resolves),
    (0x34fb_51b8_a031_2e82, Role::Resolves),
    (0x5053_352a_c437_0ca1, Role::Resolves),
    (0x2bed_88a0_3a2f_5558, Role::Resolves),
    (0xcf76_6305_7382_2d04, Role::ResolvesFurther),
    (0x3b4f_6eb5_edb7_9848, Role::ResolvesFurther),
    (0xe6d8_226a_6870_f577, Role::Keeps),
    (0xb7de_1a80_5fbb_ac3c, Role::Air),
    (0x0b92_2bb7_5dab_88ed, Role::Transparent),
    (0x06bb_6e72_8c7c_99bf, Role::Misses),
    (0xb48d_48f8_304e_5bd3, Role::Probes),
    (0xb957_ea3d_2463_8c72, Role::Measures),
];

/// Whether rays find nothing on this host: known once there is a device.
pub fn rays_find_nothing() -> bool {
    crate::rt::finds_nothing()
}

/// What of it runs, for the menu.
pub fn status() -> String {
    if crate::host::made_host().is_none() {
        return String::new();
    }
    if !without_rays() {
        return "No effect: this card traces the rays, or LARP_ESTIMATE=0.".into();
    }
    if !on() {
        return "All off: nothing of this page runs.".into();
    }
    let ran = RAN.load(Relaxed) | RAN_BEFORE.load(Relaxed);
    let did = |what: Count| ran & 1 << what as u32 != 0;
    let parts = [
        (did(Count::Lit), "light (probes)"),
        (did(Count::Raised), "light (over the picture)"),
        (did(Count::Reflected) || did(Count::Around), "reflections"),
        (did(Count::Smoke), "smoke"),
        (did(Count::Fog), "fog"),
    ];
    let parts: Vec<&str> = parts.iter().filter(|p| p.0).map(|p| p.1).collect();
    if parts.is_empty() { "None of it ran in the last seconds.".into() } else { format!("Running now: {}.", parts.join(", ")) }
}

/// The role of the program with this hash, on a host where rays find nothing.
pub(crate) fn role_of(hash: &str) -> Option<Role> {
    let hash = u64::from_str_radix(hash, 16).ok()?;
    PROGRAMS.iter().find(|p| p.0 == hash).map(|p| p.1).filter(|_| without_rays())
}

/// Whether nothing is built for rays in this run. With them the title has the light itself.
fn without_rays() -> bool {
    static NONE: OnceLock<bool> = OnceLock::new();
    *NONE.get_or_init(|| {
        let left_out = std::env::var("LARP_ESTIMATE").is_ok_and(|v| matches!(v.trim(), "0" | "off"));
        if left_out {
            tracing::info!("light estimate: left out (LARP_ESTIMATE=0)");
        }
        !left_out && crate::rt::finds_nothing()
    })
}

impl Role {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Role::Resolves | Role::ResolvesFurther => "the light of surfaces",
            Role::Keeps => "the light surfaces send out",
            Role::Air => "fog and the air",
            Role::Transparent => "smoke, dust and glass",
            Role::Misses => "reflections that miss",
            Role::Probes => "probes' rays that miss",
            Role::Measures => "measured light",
        }
    }

    pub(crate) fn volume(self) -> bool {
        matches!(self, Role::Air | Role::Transparent)
    }

    pub(crate) fn resolves(self) -> bool {
        matches!(self, Role::Resolves | Role::ResolvesFurther)
    }
}

/// Where a program has a view: its root parameter, and the dword of the table it begins at
/// (Darner counts entries, eight dwords each).
pub(crate) type Place = (usize, u32);

/// What the program writes that a pass of ours goes over. (Without the light by probes a
/// program of [`Role::ResolvesFurther`] is taken as Darner took it before there was any.)
pub(crate) fn written(role: Role, probes: bool) -> Place {
    (1, 8 * match role {
        Role::ResolvesFurther if probes => 23,
        Role::Resolves | Role::ResolvesFurther => 22,
        Role::Keeps => 2,
        Role::Air => 4,
        Role::Transparent | Role::Measures => 3,
        Role::Misses => 13,
        Role::Probes => 14,
    })
}
/// The picture's depth, for the programs of [`Role::Resolves`] and for that of [`Role::Misses`].
pub(crate) const DEPTH_OF_RESOLVES: Place = (0, 8 * 58);
pub(crate) const DEPTH_OF_MISSES: Place = (0, 8 * 125);
/// The camera's constants.
pub(crate) const CAMERA: [Place; 2] = [(1, 8 * 27), (1, 8 * 28)];
pub(crate) const CAMERA_OF_MISSES: [Place; 1] = [(1, 8 * 15)];
pub(crate) const CAMERA_OF_PROBES: [Place; 1] = [(1, 8 * 16)];
/// The rays of the program of [`Role::Misses`]: a word a texel, the normal each is mirrored at
/// and what is said of its surface.
pub(crate) const RAYS: Place = (1, 8 * 11);
/// What the first root constant of that program says its rays are from; from 2 on it is water,
/// which keeps its sky.
pub(crate) const OPAQUE: u32 = 0;
pub(crate) const SEEN_THROUGH: u32 = 1;
/// The bytes of one place's light, and by how much more than the light around it is lit: with
/// less a phone's screen is dark (Darner's).
pub(crate) const MEASURED: u64 = 56;
const MEASURED_TIMES: f32 = 3.0;
/// For the program of [`Role::Probes`]: the constants that say, with the first root constant,
/// which list of rays it goes through, and their byte there; which list that is, how many rays
/// each has, where each begins, the lists, the rays, the probes.
pub(crate) const LISTS_OF_PROBES: (Place, u64) = ((1, 8 * 17), 76);
pub(crate) const READ_OF_PROBES: [Place; 6] = [(1, 8 * 8), (1, 8 * 6), (1, 8 * 10), (1, 8 * 11), (0, 8 * 7), (1, 8 * 12)];

// ---- The player's choices -----------------------------------------------------------------

/// As the bits of floats and as switches, with what they are before anybody chooses.
struct Choices {
    /// Off: none of the others counts.
    all: AtomicBool,
    share: AtomicU32,
    probes: AtomicBool,
    /// The keep's share of the new frame (the less, the steadier).
    keep_new: AtomicU32,
    lamp_most: AtomicU32,
    reflections: AtomicU32,
    /// The share of the title's own colour kept in reflections, made no brighter than the estimate.
    own_colour: AtomicU32,
    indoors: AtomicBool,
    outdoors: AtomicBool,
    fill: AtomicBool,
    glass: AtomicBool,
    /// The share of the sky kept in glass outdoors.
    glass_sky: AtomicU32,
    remembers: AtomicBool,
    smoke: AtomicU32,
    fog: AtomicU32,
    dark_rooms: AtomicBool,
}

static CHOICES: Choices = Choices {
    all: AtomicBool::new(true),
    share: AtomicU32::new(1f32.to_bits()),
    probes: AtomicBool::new(true),
    keep_new: AtomicU32::new(0.5f32.to_bits()),
    lamp_most: AtomicU32::new(3f32.to_bits()),
    reflections: AtomicU32::new(1f32.to_bits()),
    own_colour: AtomicU32::new(1f32.to_bits()),
    indoors: AtomicBool::new(true),
    outdoors: AtomicBool::new(false),
    fill: AtomicBool::new(true),
    glass: AtomicBool::new(true),
    glass_sky: AtomicU32::new(1f32.to_bits()),
    remembers: AtomicBool::new(true),
    smoke: AtomicU32::new(5f32.to_bits()),
    fog: AtomicU32::new(5f32.to_bits()),
    dark_rooms: AtomicBool::new(true),
};

/// Something the player sets, for [`set`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    /// Everything here: off, no pass of ours is recorded, whatever the others say.
    All,
    /// The estimate's share of the light of walls and floors: 0 none, 1 all of it (to 4).
    Light,
    /// Whether the title's probes get what was seen (on), or the estimate goes over the picture.
    Probes,
    /// How much of the frame before stays in the light: 0 to 0.95.
    Steady,
    /// The most a lamp counts for, as a multiple of the room's mean light.
    Lamps,
    /// The estimate's share in reflections: 0 none, 1 all of it.
    Reflections,
    /// Surfaces the title says are indoors, and all others.
    Indoors,
    Outdoors,
    /// The light around where the scene's depth is not to be had.
    Fill,
    /// Glass and what else is seen through.
    Glass,
    /// How much of the sky stays in glass outdoors: 1 as the title has it, 0 none.
    GlassSky,
    /// Rays that miss get what was last seen where they go.
    Remembers,
    /// How much of the title's own colour is kept in reflections: 1 only darkens.
    OwnColour,
    /// The most light in smoke, dust and glass, and in fog, as a multiple of the light around
    /// (0: no limit).
    Smoke,
    Fog,
    /// The limits go by the lesser of the room's light and what is seen there.
    DarkRooms,
}

/// The player chooses. Counts from the next frame on.
pub fn set(what: Choice, value: f64) {
    let c = &CHOICES;
    let (number, most): (&AtomicU32, f32) = match what {
        Choice::Light => (&c.share, 4.0),
        Choice::Steady => (&c.keep_new, 1.0),
        Choice::Lamps => (&c.lamp_most, 100.0),
        Choice::Reflections => (&c.reflections, 1.0),
        Choice::OwnColour => (&c.own_colour, 1.0),
        Choice::GlassSky => (&c.glass_sky, 1.0),
        Choice::Smoke => (&c.smoke, 16.0),
        Choice::Fog => (&c.fog, 16.0),
        Choice::All | Choice::Probes | Choice::Indoors | Choice::Outdoors | Choice::Fill | Choice::Glass | Choice::Remembers | Choice::DarkRooms => {
            let on = match what {
                Choice::All => &c.all,
                Choice::Probes => &c.probes,
                Choice::Indoors => &c.indoors,
                Choice::Outdoors => &c.outdoors,
                Choice::Fill => &c.fill,
                Choice::Glass => &c.glass,
                Choice::Remembers => &c.remembers,
                _ => &c.dark_rooms,
            };
            if on.swap(value > 0.0, Relaxed) != (value > 0.0) {
                changed(what, if value > 0.0 { 1.0 } else { 0.0 });
            }
            return;
        }
    };
    let value = if value.is_finite() { (value as f32).clamp(0.0, most) } else { return };
    let kept = match what {
        // (What stays of the frame before; some of the new always counts.)
        Choice::Steady => (1.0 - value).max(0.05),
        Choice::Lamps => value.max(1.0),
        _ => value,
    };
    if number.swap(kept.to_bits(), Relaxed) != kept.to_bits() {
        changed(what, value);
    }
}

/// Whether the switch over all of it is on.
pub fn on() -> bool {
    CHOICES.all.load(Relaxed)
}

/// Whether no pass follows any of the title's programs, as the player has it now.
#[doc(hidden)]
pub fn nothing_runs() -> bool {
    let wanted = Wanted::now();
    PROGRAMS.iter().all(|p| !wanted.follows(p.1))
}

/// Every choice as it counts now, in the order of [`Choice`].
#[doc(hidden)]
pub fn chosen() -> [f32; 16] {
    let on = |v: bool| if v { 1.0 } else { 0.0 };
    let w = Wanted::now();
    [
        on(self::on()), w.share, on(w.probes), 1.0 - w.keep_new, w.lamp_most, w.reflections, on(w.indoors), on(w.outdoors), on(w.fill),
        on(w.glass), w.glass_sky, on(w.remembers), w.own_colour, w.smoke, w.fog, on(w.dark_rooms),
    ]
}

/// Said in the log, for a session read afterwards.
fn changed(what: Choice, value: f32) {
    tracing::info!("light estimate: {what:?} is {value} now");
}

/// Of one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Wanted {
    pub(crate) share: f32,
    pub(crate) probes: bool,
    pub(crate) keep_new: f32,
    pub(crate) lamp_most: f32,
    pub(crate) reflections: f32,
    pub(crate) own_colour: f32,
    pub(crate) indoors: bool,
    pub(crate) outdoors: bool,
    pub(crate) fill: bool,
    pub(crate) glass: bool,
    pub(crate) glass_sky: f32,
    pub(crate) remembers: bool,
    pub(crate) smoke: f32,
    pub(crate) fog: f32,
    pub(crate) dark_rooms: bool,
}

impl Wanted {
    pub(crate) fn now() -> Wanted {
        let c = &CHOICES;
        let of = |v: &AtomicU32| f32::from_bits(v.load(Relaxed));
        // (Each of the four that something runs for; with all four at none, nothing does.)
        let all = on();
        let share = |v: &AtomicU32| if all { of(v) } else { 0.0 };
        Wanted {
            share: share(&c.share),
            probes: c.probes.load(Relaxed),
            keep_new: of(&c.keep_new),
            lamp_most: of(&c.lamp_most),
            reflections: share(&c.reflections),
            own_colour: of(&c.own_colour),
            indoors: c.indoors.load(Relaxed),
            outdoors: c.outdoors.load(Relaxed),
            fill: c.fill.load(Relaxed),
            glass: c.glass.load(Relaxed),
            glass_sky: of(&c.glass_sky),
            remembers: c.remembers.load(Relaxed),
            smoke: share(&c.smoke),
            fog: share(&c.fog),
            dark_rooms: c.dark_rooms.load(Relaxed),
        }
    }

    /// Whether reflections get any of it.
    pub(crate) fn reflects(&self) -> bool {
        self.reflections > 0.0 && (self.indoors || self.outdoors)
    }

    /// Whether what is around is remembered, for whatever reads it.
    pub(crate) fn remembering(&self) -> bool {
        self.share > 0.0 && self.probes || self.reflects() && self.remembers
    }

    /// Whether anything of ours follows the title's program. (The limits go by the cells and the
    /// points, which are kept and gathered for them alone if need be.)
    pub(crate) fn follows(&self, role: Role) -> bool {
        match role {
            Role::Resolves | Role::ResolvesFurther | Role::Keeps => {
                self.share > 0.0 || self.reflects() || self.smoke > 0.0 || self.fog > 0.0
            }
            Role::Probes => self.share > 0.0 && self.probes,
            Role::Measures => self.share > 0.0,
            Role::Air => self.fog > 0.0,
            Role::Transparent => self.smoke > 0.0,
            Role::Misses => self.reflects(),
        }
    }

    /// The shader's switches (`how`) for reflections and the air, and in the second byte how much of the sky goes from glass outdoors.
    fn how(&self) -> u32 {
        let bit = |on: bool, bit: u32| if on { bit } else { 0 };
        bit(self.indoors, 1) | bit(self.outdoors, 2) | bit(self.remembers, 4) | bit(shows(), 8) | bit(self.dark_rooms, 16)
            | ((1.0 - self.glass_sky) * 255.0).round() as u32 * 256
    }
}

/// `LARP_REFLECTION_SHOW_ROOMS=1`: paints in the reflections what the title says is indoors
/// (orange) and outdoors (blue).
fn shows() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_REFLECTION_SHOW_ROOMS").is_ok_and(|v| v.trim() == "1"))
}

// ---- The camera ---------------------------------------------------------------------------

/// The title's camera, from its constants of 480 bytes (Darner's `render/rr.rs`): its axes in
/// the world (it looks along -back), where it is, its near plane, and half the picture's width
/// and height at a distance of one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Camera {
    axes: [[f32; 3]; 3],
    eye: [f32; 3],
    reach: [f32; 3],
}

pub(crate) const CAMERA_BYTES: usize = 480;

impl Camera {
    /// `None`: they are no camera's.
    pub(crate) fn of(bytes: &[u8; CAMERA_BYTES]) -> Option<Camera> {
        type Matrix = [[f32; 4]; 4];
        let word = |i: usize| f32::from_le_bytes([bytes[4 * i], bytes[4 * i + 1], bytes[4 * i + 2], bytes[4 * i + 3]]);
        let block = |at: usize| -> Matrix { std::array::from_fn(|r| std::array::from_fn(|c| word(at + 4 * r + c))) };
        let (turned, projection, back) = (block(0), block(16), block(32));
        let along = |i: usize, j: usize| (0..3).map(|k| turned[i][k] * turned[j][k]).sum::<f32>();
        let axes = (0..3)
            .all(|i| (0..3).all(|j| (along(i, j) - f32::from(u8::from(i == j))).abs() < 1e-3 && (turned[i][j] - back[j][i]).abs() < 1e-4));
        let last = [0.0, 0.0, 0.0, 1.0];
        let still = [&turned, &back].iter().all(|m| (0..3).all(|i| m[i][3] == 0.0) && m[3] == last);
        let offset = [word(48), word(49), word(50)];
        let numbers = offset.iter().chain(projection.iter().flatten()).all(|v| v.is_finite());
        let fits = axes
            && still
            && numbers
            && projection[0][0] > 0.0
            && projection[1][1] > 0.0
            && projection[2][3] == -1.0
            && projection[3][3] == 0.0
            && projection[3][2] > 0.0;
        fits.then(|| Camera {
            axes: std::array::from_fn(|axis| std::array::from_fn(|i| turned[i][axis])),
            eye: offset.map(|v| -v),
            reach: [projection[3][2], projection[0][0].recip(), projection[1][1].recip()],
        })
    }
}

// ---- The passes ---------------------------------------------------------------------------

/// Ours, in the order of [`CODE`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    Keep,
    Mean,
    Place,
    Gather,
    GatherMore,
    Raise,
    Air,
    Reflect,
    Bound,
    Measured,
    View,
    Remember,
    Surround,
    KeepDepth,
}
const CODE: [&[u8]; 14] = [
    include_bytes!("estimate/keep.dxil"),
    include_bytes!("estimate/mean.dxil"),
    include_bytes!("estimate/place.dxil"),
    include_bytes!("estimate/gather.dxil"),
    include_bytes!("estimate/gather_more.dxil"),
    include_bytes!("estimate/raise.dxil"),
    include_bytes!("estimate/clear_air.dxil"),
    include_bytes!("estimate/reflect_light.dxil"),
    include_bytes!("estimate/bound_light.dxil"),
    include_bytes!("estimate/measured.dxil"),
    include_bytes!("estimate/view.dxil"),
    include_bytes!("estimate/remember.dxil"),
    include_bytes!("estimate/surround.dxil"),
    include_bytes!("estimate/keep_depth.dxil"),
];
const ANSWER: &[u8] = include_bytes!("estimate/answer.dxil");

/// The bytes of what is kept from frame to frame, as `estimate.hlsl` has it: the cells (behind
/// them the camera, where it was, and the light from 32x32 directions and how far off it is, now
/// and in the frame before), and the points.
const CELLS: u64 = 64 * 36;
const CELL_BYTES: u64 = (79 * CELLS + 2 + 5 + 4 * 32 * 32) * 16;
const POINT_BYTES: u64 = (160 * 90 * 16 + 2) * 16;

/// The words of the shader's `Set`, and the bits of its `has`.
const WORDS: usize = 28;
const HAS_CAMERA: u32 = 1;
const HAS_RAYS: u32 = 2;

/// What our passes are given.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Given {
    level: f32,
    other: f32,
    /// Of the depth.
    size: [u32; 2],
    count: u32,
    camera: Option<Camera>,
    /// Without a camera, the one known before is not gone by any longer.
    forgets: bool,
    rays: bool,
    wanted: Wanted,
}

impl Given {
    fn new([level, other]: [f32; 2], size: [u32; 2], wanted: Wanted) -> Given {
        Given { level, other, size, count: 0, camera: None, forgets: false, rays: false, wanted }
    }

    fn words(&self) -> [u32; WORDS] {
        let mut words = [0; WORDS];
        words[..5].copy_from_slice(&[self.level.to_bits(), self.other.to_bits(), self.size[0], self.size[1], self.count]);
        words[6] = if self.camera.is_some() { HAS_CAMERA } else { 0 } | if self.rays { HAS_RAYS } else { 0 };
        if let Some(v) = &self.camera {
            let [near, half_x, half_y] = v.reach;
            let rows = v.axes.into_iter().chain([v.eye]).zip([near, half_x, half_y, 0.0]);
            for (to, ([x, y, z], w)) in words[8..24].chunks_exact_mut(4).zip(rows) {
                to.copy_from_slice(&[x, y, z, w].map(f32::to_bits));
            }
        }
        words[24] = self.wanted.keep_new.to_bits();
        words[25] = self.wanted.lamp_most.to_bits();
        words[26] = self.wanted.how();
        words
    }
}

/// Where the card has what they read and write, in the view heap of the list: the depth, the
/// rays (the depth again if there are none), and the picture; with the picture's size (and its
/// slices, a volume's) and the depth's.
#[derive(Clone, Copy)]
pub(crate) struct Views {
    pub(crate) depth: D3D12_GPU_DESCRIPTOR_HANDLE,
    pub(crate) rays: Option<D3D12_GPU_DESCRIPTOR_HANDLE>,
    pub(crate) image: D3D12_GPU_DESCRIPTOR_HANDLE,
    pub(crate) size: [u32; 2],
    pub(crate) slices: u32,
    pub(crate) depth_size: [u32; 2],
}

/// A pass and its thread groups.
type Groups = (Part, [u32; 3]);

struct Passes {
    signature: ID3D12RootSignature,
    parts: Vec<ID3D12PipelineState>,
    /// The program that answers the rays of the title's probes, which has a signature of its own.
    answers: (ID3D12RootSignature, ID3D12PipelineState),
    cells: ID3D12Resource,
    points: ID3D12Resource,
}
// SAFETY: D3D12 objects are free-threaded.
unsafe impl Send for Passes {}
// SAFETY: as above.
unsafe impl Sync for Passes {}

fn code(bytes: &[u8]) -> D3D12_SHADER_BYTECODE {
    D3D12_SHADER_BYTECODE { pShaderBytecode: bytes.as_ptr().cast(), BytecodeLength: bytes.len() }
}

impl Passes {
    fn new(device: &ID3D12Device, buffer: impl Fn(u64) -> Option<ID3D12Resource>) -> windows::core::Result<Passes> {
        let buffer = |bytes| buffer(bytes).ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_OUTOFMEMORY));
        // SAFETY: plain creations; programs of ours, whose root signature stands in each of them.
        unsafe {
            let signature: ID3D12RootSignature = device.CreateRootSignature(0, CODE[0])?;
            let own: ID3D12RootSignature = device.CreateRootSignature(0, ANSWER)?;
            let make = |signature: &ID3D12RootSignature, bytes: &[u8]| {
                let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::ManuallyDrop::new(Some(signature.clone())),
                    CS: code(bytes),
                    ..Default::default()
                };
                let made = device.CreateComputePipelineState::<ID3D12PipelineState>(&desc);
                std::mem::ManuallyDrop::drop(&mut desc.pRootSignature);
                made
            };
            let parts = CODE.iter().map(|c| make(&signature, c)).collect::<windows::core::Result<Vec<_>>>()?;
            let answer = make(&own, ANSWER)?;
            // (New memory of the card's is nought: nothing is kept yet, which the programs ask first.)
            Ok(Passes { signature, parts, answers: (own, answer), cells: buffer(CELL_BYTES)?, points: buffer(POINT_BYTES)? })
        }
    }

    /// Records passes of ours. The list's state for dispatches is ours then.
    ///
    /// # Safety
    /// An open list with the views' heap set; the views show what the parts read and write, in the
    /// layouts they need.
    unsafe fn record(&self, l: &ID3D12GraphicsCommandList7, compute: bool, given: &Given, at: &Views, parts: &[Groups]) {
        let words = given.words();
        // SAFETY: the caller's; buffers and programs that live as long as the process.
        unsafe {
            order(l, SHADES);
            l.SetComputeRootSignature(&self.signature);
            l.SetComputeRoot32BitConstants(0, WORDS as u32, words.as_ptr().cast(), 0);
            l.SetComputeRootDescriptorTable(1, at.depth);
            l.SetComputeRootDescriptorTable(2, at.image);
            l.SetComputeRootUnorderedAccessView(3, self.cells.GetGPUVirtualAddress());
            l.SetComputeRootUnorderedAccessView(4, self.points.GetGPUVirtualAddress());
            l.SetComputeRootDescriptorTable(5, at.rays.unwrap_or(at.depth));
            let camera: &[Groups] = if given.camera.is_some() || given.forgets { &[(Part::View, [1, 1, 1])] } else { &[] };
            let last = camera.len() + parts.len();
            for (i, &(part, [x, y, z])) in camera.iter().chain(parts).enumerate() {
                l.SetPipelineState(&self.parts[part as usize]);
                l.Dispatch(x, y, z);
                order(l, if i + 1 == last { after(compute) } else { SHADES });
            }
        }
    }

    /// Gives the light of what was seen where they go to up to `most` rays, by the addresses of
    /// what [`READ_OF_PROBES`] names and of the light of the rays.
    ///
    /// # Safety
    /// An open list; buffers of the sizes the title's program takes them for, which the card may
    /// read, and write the last.
    unsafe fn answer(&self, l: &ID3D12GraphicsCommandList7, compute: bool, given: &Given, at: [u64; 7], most: u32) {
        let words = given.words();
        // SAFETY: the caller's; a program of ours that lives as long as the process.
        unsafe {
            order(l, SHADES);
            l.SetComputeRootSignature(&self.answers.0);
            l.SetComputeRoot32BitConstants(0, WORDS as u32, words.as_ptr().cast(), 0);
            l.SetComputeRootUnorderedAccessView(1, self.cells.GetGPUVirtualAddress());
            for (i, &at) in at[..6].iter().enumerate() {
                l.SetComputeRootShaderResourceView(2 + i as u32, at);
            }
            l.SetComputeRootUnorderedAccessView(8, at[6]);
            l.SetPipelineState(&self.answers.1);
            l.Dispatch(most.div_ceil(32).clamp(1, 65535), 1, 1);
            order(l, after(compute));
        }
    }

    /// The light the title measured at `count` places from `at` on is no less than the light around.
    ///
    /// # Safety
    /// As [`Self::answer`]. `depth`: any table of the list's heap (it is not read).
    unsafe fn measured(&self, l: &ID3D12GraphicsCommandList7, compute: bool, given: &Given, at: u64, table: D3D12_GPU_DESCRIPTOR_HANDLE) {
        let words = given.words();
        // SAFETY: the caller's.
        unsafe {
            order(l, SHADES);
            l.SetComputeRootSignature(&self.signature);
            l.SetComputeRoot32BitConstants(0, WORDS as u32, words.as_ptr().cast(), 0);
            for parameter in [1, 2, 5] {
                l.SetComputeRootDescriptorTable(parameter, table);
            }
            l.SetComputeRootUnorderedAccessView(3, self.cells.GetGPUVirtualAddress());
            l.SetComputeRootUnorderedAccessView(4, at);
            l.SetPipelineState(&self.parts[Part::Measured as usize]);
            l.Dispatch(given.count.div_ceil(32), 1, 1);
            order(l, after(compute));
        }
    }
}

/// What the work after ours does, for the barrier in front of it.
type After = (D3D12_BARRIER_SYNC, D3D12_BARRIER_ACCESS);
const SHADES: After = (D3D12_BARRIER_SYNC_COMPUTE_SHADING, D3D12_BARRIER_ACCESS_UNORDERED_ACCESS);

/// What the last barrier orders our writes before: on a direct list every shading stage; on a
/// list of the host's compute queue compute work, the only shading there (D3D12 refuses
/// graphics stages in its barriers).
fn after(compute: bool) -> After {
    let sync = if compute { D3D12_BARRIER_SYNC_COMPUTE_SHADING } else { D3D12_BARRIER_SYNC_ALL_SHADING };
    (sync, D3D12_BARRIER_ACCESS_UNORDERED_ACCESS | D3D12_BARRIER_ACCESS_SHADER_RESOURCE)
}

/// What compute work wrote before is there for `after`. Names no resource, so it touches no
/// texture's layout.
fn order(list: &ID3D12GraphicsCommandList7, after: After) {
    let global = D3D12_GLOBAL_BARRIER { SyncBefore: SHADES.0, SyncAfter: after.0, AccessBefore: SHADES.1, AccessAfter: after.1 };
    let group = D3D12_BARRIER_GROUP {
        Type: D3D12_BARRIER_TYPE_GLOBAL,
        NumBarriers: 1,
        Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: &raw const global },
    };
    // SAFETY: an open list; the barrier outlives the call.
    unsafe { list.Barrier(&[group]) };
}

/// Whether the card reads R11G11B10_FLOAT and R32_UINT through typed unordered access views,
/// which D3D12 leaves open for the first (`TypedUAVLoadAdditionalFormats`).
fn typed_loads(device: &ID3D12Device) -> bool {
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS::default();
    let mut support = D3D12_FEATURE_DATA_FORMAT_SUPPORT { Format: DXGI_FORMAT_R11G11B10_FLOAT, ..Default::default() };
    // SAFETY: plain queries into structs of their sizes.
    let asked = unsafe {
        device
            .CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS, (&raw mut options).cast(), size_of_val(&options) as u32)
            .and_then(|()| device.CheckFeatureSupport(D3D12_FEATURE_FORMAT_SUPPORT, (&raw mut support).cast(), size_of_val(&support) as u32))
    };
    asked.is_ok() && options.TypedUAVLoadAdditionalFormats.as_bool() && support.Support2.0 & D3D12_FORMAT_SUPPORT2_UAV_TYPED_LOAD.0 != 0
}

static PASSES: OnceLock<Option<Passes>> = OnceLock::new();

fn build() -> Option<Passes> {
    let host = crate::host::host()?;
    if !typed_loads(&host.device) {
        tracing::warn!("light estimate: off, the card reads no R11G11B10_FLOAT through unordered access views");
        return None;
    }
    Passes::new(&host.device, |bytes| host.uav_buffer(crate::hostmem::Pool::Bind, bytes))
        .inspect_err(|e| tracing::warn!(error = %e, "light estimate: off, its passes could not be made"))
        .ok()
}

/// The passes, once made: on a thread of ours at the first look, and left out until they are
/// (made by a list's thread, they could stand behind the driver's work on the title's own
/// pipelines, for longer than the title's watchdog waits).
fn passes() -> Option<&'static Passes> {
    static ASKED: std::sync::Once = std::sync::Once::new();
    ASKED.call_once(|| {
        let made = std::thread::Builder::new().name("larp-estimate".into()).spawn(|| {
            let began = std::time::Instant::now();
            if PASSES.get_or_init(build).is_some() {
                tracing::info!(
                    ms = began.elapsed().as_millis() as u64,
                    kib = (CELL_BYTES + POINT_BYTES) >> 10,
                    choices = ?Wanted::now(),
                    "light estimate: its passes are made (Darner v2026.12.28.01's, with the light by probes)"
                );
            }
        });
        if let Err(e) = made {
            tracing::warn!(error = %e, "light estimate: off, no thread to make its passes");
            let _ = PASSES.set(None);
        }
    });
    PASSES.get()?.as_ref()
}

// ---- What follows a program ---------------------------------------------------------------

/// The frame the rays of the title's probes last were answered in, one more than it is.
static ANSWERED: AtomicU64 = AtomicU64::new(0);
/// The frame the points were last gathered in by the scene's depth, one more than it is.
static GATHERED: AtomicU64 = AtomicU64::new(0);

/// Whether `noted` was within the last `frames`.
fn lately(noted: &AtomicU64, frames: u64) -> bool {
    let at = noted.load(Relaxed);
    at != 0 && (crate::frame::current() + 1).abs_diff(at) <= frames
}
fn note_now(noted: &AtomicU64) {
    noted.store(crate::frame::current() + 1, Relaxed);
}

const GATHERS: [Groups; 3] = [(Part::Place, [8, 9, 1]), (Part::Gather, [5, 90, 1]), (Part::GatherMore, [450, 1, 1])];

/// The parts behind a program of `role` for a picture of `size` and `slices`, in order.
/// `answered`: the title's probes had their rays answered, and it has made the light itself.
/// `gathered`: the points are of the depth `reflect_light` goes by.
fn parts(role: Role, wanted: &Wanted, size: [u32; 2], slices: u32, answered: bool, gathered: bool) -> Vec<Groups> {
    let whole = [size[0].div_ceil(8), size[1].div_ceil(8), 1];
    match role {
        Role::Keeps => {
            let mut parts = vec![(Part::Keep, [64, 36, 1]), (Part::Mean, [1, 1, 1])];
            if wanted.remembering() {
                parts.extend([(Part::Remember, [32, 1, 1]), (Part::Surround, [32, 1, 1])]);
            }
            parts
        }
        Role::Resolves | Role::ResolvesFurther => {
            let mut parts = GATHERS.to_vec();
            if wanted.share > 0.0 && !answered {
                parts.push((Part::Raise, whole));
            }
            parts
        }
        Role::Air | Role::Transparent => vec![(Part::Air, [whole[0], whole[1], slices.div_ceil(2)])],
        Role::Misses => {
            let mut parts = if gathered { Vec::new() } else { GATHERS.to_vec() };
            parts.push((Part::Reflect, whole));
            parts
        }
        Role::Probes | Role::Measures => Vec::new(),
    }
}

/// After the title's program of `role` in `list`, with the program's view heap set and `views`
/// made in it: the passes. `camera`: the title's, where its program has one. For
/// [`Role::Misses`], `scene`: the depth is the one the light of surfaces was last resolved by, as
/// [`record_depth`] kept it beside the points of the same picture.
/// False if nothing was recorded; else the list's compute root signature and pipeline are ours.
pub(crate) fn record(list: &HostList, role: Role, wanted: &Wanted, camera: Option<Camera>, scene: bool, views: &Views) -> bool {
    let Some(p) = passes() else { return false };
    let numbers = match role {
        Role::Misses => [wanted.reflections, wanted.own_colour],
        Role::Air => [wanted.share, wanted.fog],
        Role::Transparent => [wanted.share, wanted.smoke],
        _ => [wanted.share, 0.0],
    };
    // (Lists are translated on several threads: a frame's list with its probes may be later than
    // the one that resolves its light.)
    let answered = lately(&ANSWERED, 2) && wanted.probes;
    let parts = parts(role, wanted, views.size, views.slices, answered, scene && lately(&GATHERED, 2));
    let given = Given {
        camera,
        forgets: role.resolves() && !wanted.remembering(),
        rays: views.rays.is_some(),
        ..Given::new(numbers, views.depth_size, *wanted)
    };
    let (zone, name) = match role {
        Role::Keeps => ("layer: light estimate (keep)", "light estimate: keep"),
        Role::Misses => ("layer: reflection estimate", "reflection estimate"),
        Role::Air => ("layer: light estimate (fog's limit)", "light estimate: fog's limit"),
        Role::Transparent => ("layer: light estimate (smoke's limit)", "light estimate: smoke's limit"),
        _ => ("layer: light estimate (gather, raise)", "light estimate: gather, raise"),
    };
    crate::cardzones::own(list, zone);
    event(list, Some(name));
    // SAFETY: an open list with the views' heap set; the title's program has just used what the
    // views show, or the caller has asked their layouts.
    unsafe { p.record(&list.list7, list.compute, &given, views, &parts) };
    event(list, None);
    if role.resolves() || role == Role::Misses && scene {
        note_now(&GATHERED);
    } else if role == Role::Misses {
        // (The points are of what is seen through now.)
        GATHERED.store(0, Relaxed);
    }
    if role.resolves() {
        if wanted.share > 0.0 {
            count(if answered { Count::Lit } else { Count::Raised });
        }
    } else {
        count(match role {
            Role::Keeps => Count::Kept,
            Role::Misses => Count::Reflected,
            Role::Air => Count::Fog,
            _ => Count::Smoke,
        });
    }
    true
}

/// A texture for [`record_depth`]. Its layout is always the common one, in which the card may
/// both read and write a texture of simultaneous access.
pub(crate) fn kept_depth(size: [u32; 2]) -> Option<ID3D12Resource> {
    // (A title that kept changing the size would have one made each time.)
    static MADE: AtomicU32 = AtomicU32::new(0);
    if MADE.fetch_add(1, Relaxed) >= 64 {
        MADE.store(64, Relaxed);
        return None;
    }
    let made = kept_depth_on(&crate::host::host()?.device, size)
        .inspect_err(|e| tracing::warn!(error = %e, ?size, "light estimate: no texture to keep the scene's depth in; reflections go by the light around"))
        .ok()?;
    crate::made::at("the light estimate's depth", u64::from(size[0]) * u64::from(size[1]) * 4);
    Some(made)
}

fn kept_depth_on(device: &ID3D12Device, [width, height]: [u32; 2]) -> windows::core::Result<ID3D12Resource> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: width.into(),
        Height: height,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: DXGI_FORMAT_R32_FLOAT,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS | D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS,
        ..Default::default()
    };
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let mut made = None;
    // SAFETY: a plain creation.
    unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut made)? };
    made.ok_or_else(|| windows::Win32::Foundation::E_OUTOFMEMORY.into())
}

/// After the passes behind a program that resolves the light of surfaces: the depth it went by,
/// for the reflections, which are found where the title may be drawing into it. `views.image`: a
/// texture of [`kept_depth`]. As [`record`].
pub(crate) fn record_depth(list: &HostList, wanted: &Wanted, views: &Views) -> bool {
    let Some(p) = passes() else { return false };
    let given = Given::new([0.0; 2], views.depth_size, *wanted);
    let groups = [views.size[0].div_ceil(8), views.size[1].div_ceil(8), 1];
    crate::cardzones::own(list, "layer: reflection estimate (depth)");
    event(list, Some("reflection estimate: depth"));
    // SAFETY: as in `record`; the texture's one layout is open to both reading and writing.
    unsafe { p.record(&list.list7, list.compute, &given, views, &[(Part::KeepDepth, groups)]) };
    event(list, None);
    true
}

/// After the program of [`Role::Misses`] where the scene's depth is not to be had: the light
/// around, whatever its direction (Darner's `Bound`). As [`record`].
pub(crate) fn record_around(list: &HostList, wanted: &Wanted, views: &Views) -> bool {
    let Some(p) = passes() else { return false };
    let given = Given { rays: views.rays.is_some(), ..Given::new([wanted.reflections, wanted.own_colour], views.size, *wanted) };
    let groups = [views.size[0].div_ceil(8), views.size[1].div_ceil(8), 1];
    crate::cardzones::own(list, "layer: reflection estimate (the light around)");
    event(list, Some("reflection estimate: the light around"));
    // SAFETY: as in `record`; the depth's view is not read.
    unsafe { p.record(&list.list7, list.compute, &given, views, &[(Part::Bound, groups)]) };
    event(list, None);
    count(Count::Around);
    true
}

/// After the program of [`Role::Probes`]: its rays that found nothing get the light of what was
/// seen where they go. `at`: the host addresses of what [`READ_OF_PROBES`] names and of the
/// rays' light; `which`: the number of the list of rays; `most`: how many there may be; `size`:
/// the picture's. As [`record`].
pub(crate) fn record_answer(list: &HostList, wanted: &Wanted, camera: Camera, size: [u32; 2], which: u32, at: [u64; 7], most: u32) -> bool {
    let Some(p) = passes() else { return false };
    let given = Given { count: which, camera: Some(camera), ..Given::new([wanted.share, 0.0], size, *wanted) };
    crate::cardzones::own(list, "layer: light estimate (probes' rays)");
    event(list, Some("light estimate: probes' rays"));
    // SAFETY: an open list; the title's program has just read and written these buffers.
    unsafe { p.answer(&list.list7, list.compute, &given, at, most) };
    event(list, None);
    note_now(&ANSWERED);
    count(Count::Answered);
    true
}

/// After the program of [`Role::Measures`]: `places` of measured light at the host address `at`.
/// `table`: any table of the list's view heap. As [`record`].
pub(crate) fn record_measured(list: &HostList, wanted: &Wanted, at: u64, places: u32, table: D3D12_GPU_DESCRIPTOR_HANDLE) -> bool {
    let Some(p) = passes().filter(|_| places != 0) else { return false };
    let given = Given { count: places, ..Given::new([wanted.share * MEASURED_TIMES, 0.0], [0; 2], *wanted) };
    crate::cardzones::own(list, "layer: light estimate (measured light)");
    // SAFETY: as in `record_answer`.
    unsafe { p.measured(&list.list7, list.compute, &given, at, table) };
    count(Count::Measured);
    true
}

/// A PIX event around the passes, so a capture shows them by name.
fn event(list: &HostList, text: Option<&str>) {
    // SAFETY: an open list; the text is copied when recorded.
    unsafe {
        match text {
            Some(text) => {
                let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
                list.list.BeginEvent(0, Some(text.as_ptr().cast()), 2 * text.len() as u32);
            }
            None => list.list.EndEvent(),
        }
    }
}

// ---- The log ------------------------------------------------------------------------------

/// What ran, for the line every ten seconds.
#[derive(Clone, Copy)]
enum Count {
    Kept,
    /// The light of surfaces the title made itself, its probes' rays answered.
    Lit,
    /// The same with the estimate put over the picture.
    Raised,
    Answered,
    Reflected,
    Around,
    Smoke,
    Fog,
    Measured,
}
static COUNTS: [AtomicU64; 9] = [const { AtomicU64::new(0) }; 9];

/// The same as bits, since the last line and between the two before it ([`status`]).
static RAN: AtomicU32 = AtomicU32::new(0);
static RAN_BEFORE: AtomicU32 = AtomicU32::new(0);

fn count(what: Count) {
    COUNTS[what as usize].fetch_add(1, Relaxed);
    let bit = 1 << what as u32;
    if RAN.load(Relaxed) & bit == 0 {
        RAN.fetch_or(bit, Relaxed);
    }
}

/// Once a frame (`crate::frame`): what ran in the last ten seconds, at info level for the first
/// ten minutes and once a minute after.
pub(crate) fn tick() {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    static SAID: AtomicU64 = AtomicU64::new(0);
    static STARTED: OnceLock<std::time::Instant> = OnceLock::new();
    static FRAME: AtomicU64 = AtomicU64::new(0);
    let now = STARTED.get_or_init(std::time::Instant::now).elapsed().as_secs();
    let next = NEXT.load(Relaxed);
    if now < next || NEXT.compare_exchange(next, now + if now < 600 { 10 } else { 60 }, Relaxed, Relaxed).is_err() {
        return;
    }
    let ran: [u64; 9] = std::array::from_fn(|i| COUNTS[i].swap(0, Relaxed));
    RAN_BEFORE.store(RAN.swap(0, Relaxed), Relaxed);
    let (programs, misses) = crate::rt::rays_missed_counts();
    let frame = crate::frame::current();
    let frames = frame.wrapping_sub(FRAME.swap(frame, Relaxed));
    if ran.iter().all(|&n| n == 0) && (misses == 0 || SAID.load(Relaxed) == misses) {
        return;
    }
    let missed = misses - SAID.swap(misses, Relaxed);
    let [kept, lit, raised, answered, reflected, around, smoke, fog, measured] = ran;
    tracing::info!(
        frames, kept, lit_by_probes = lit, painted_over = raised, probes_answered = answered, reflections = reflected,
        reflections_around = around, smoke, fog, measured, ray_programs = programs, ray_dispatches = missed,
        "light estimate: passes since the last line"
    );
}

// ---- What the title's tables must show ----------------------------------------------------

/// Whether a title shader view's description (a `D3D12_SHADER_RESOURCE_VIEW_DESC` whose union
/// starts at word 4) shows the stencil plane of a depth texture. A depth made of that puts every
/// point far away.
pub(crate) fn stencil_view(words: Option<&[u32; 10]>) -> bool {
    words.is_some_and(|d| matches!(crate::resource::pc_format(d[0]), 22 | 47) || (d[1] == 4 && d[6] == 1))
}

/// The first mip level a title view's description shows, for a 2D view (dimension 4): a shader
/// view's `MostDetailedMip` (word 4), an unordered view's `MipSlice` (word 2).
pub(crate) fn first_level(words: Option<&[u32; 10]>, unordered: bool) -> u32 {
    match words {
        Some(d) if d[1] == 4 => d[if unordered { 2 } else { 4 }],
        _ => 0,
    }
}

/// Whether a title unordered view's description shows a volume whole from its first level.
pub(crate) fn whole_volume(words: Option<&[u32; 10]>) -> bool {
    words.is_none_or(|d| d[1] == 8 && d[2] == 0 && d[3] == 0)
}

/// The format the passes read the depth plane of a texture of `format` in; `None` for one that
/// is no depth.
pub(crate) fn depth_read_format(format: DXGI_FORMAT) -> Option<DXGI_FORMAT> {
    match format {
        DXGI_FORMAT_R32G8X24_TYPELESS | DXGI_FORMAT_D32_FLOAT_S8X24_UINT => Some(DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS),
        // (The last is ours, `kept_depth`.)
        DXGI_FORMAT_R32_TYPELESS | DXGI_FORMAT_D32_FLOAT | DXGI_FORMAT_R32_FLOAT => Some(DXGI_FORMAT_R32_FLOAT),
        DXGI_FORMAT_R24G8_TYPELESS | DXGI_FORMAT_D24_UNORM_S8_UINT => Some(DXGI_FORMAT_R24_UNORM_X8_TYPELESS),
        _ => None,
    }
}

/// Whether the host texture at the place of a program's picture is one the passes take: one
/// sample, open to unordered access, R32_UINT (holding R9G9B9E5) for the light of surfaces and
/// R11G11B10_FLOAT for the others, a volume for the air's and the smoke's.
pub(crate) fn image_fits(role: Role, d: &D3D12_RESOURCE_DESC) -> bool {
    let format = if role.resolves() { DXGI_FORMAT_R32_UINT } else { DXGI_FORMAT_R11G11B10_FLOAT };
    let shape = if role.volume() {
        d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE3D && d.DepthOrArraySize > 0
    } else {
        d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D && d.DepthOrArraySize == 1
    };
    shape
        && d.Format == format
        && d.SampleDesc.Count == 1
        && d.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS)
        && d.Width > 0
        && d.Width <= u64::from(u32::MAX)
        && d.Height > 0
}

/// Whether a host texture is a depth shaders may read of the picture `image`: of its size, or
/// for `reflections` twice it (they are traced for every other point) or its own (for every
/// point, `full_reflections`).
pub(crate) fn depth_fits(d: &D3D12_RESOURCE_DESC, image: &D3D12_RESOURCE_DESC, reflections: bool) -> bool {
    let times: &[u64] = if reflections { &[2, 1] } else { &[1] };
    let slack = u64::from(reflections);
    d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && depth_read_format(d.Format).is_some()
        && d.SampleDesc.Count == 1
        && !d.Flags.contains(D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE)
        && times.iter().any(|t| d.Width.abs_diff(image.Width * t) <= slack && u64::from(d.Height).abs_diff(u64::from(image.Height) * t) <= slack)
}

/// Whether a host texture is a picture of a 32-bit word a texel, of the size of `image`, and the
/// format to view it in (a typed texture's own: the title writes the words as floats).
pub(crate) fn rays_fit(d: &D3D12_RESOURCE_DESC, image: &D3D12_RESOURCE_DESC) -> Option<DXGI_FORMAT> {
    let read = match d.Format {
        DXGI_FORMAT_R32_UINT | DXGI_FORMAT_R32_TYPELESS => DXGI_FORMAT_R32_UINT,
        DXGI_FORMAT_R32_FLOAT => DXGI_FORMAT_R32_FLOAT,
        _ => return None,
    };
    let fits = d.Dimension == D3D12_RESOURCE_DIMENSION_TEXTURE2D
        && d.DepthOrArraySize == 1
        && d.SampleDesc.Count == 1
        && !d.Flags.contains(D3D12_RESOURCE_FLAG_DENY_SHADER_RESOURCE)
        && (d.Width, d.Height) == (image.Width, image.Height);
    fits.then_some(read)
}

#[cfg(test)]
#[path = "estimate/tests.rs"]
mod tests;
