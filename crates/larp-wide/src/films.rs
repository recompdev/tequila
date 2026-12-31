//! Films over the whole screen: cutscenes, the opening credits' cards, the startup films.
//!
//! The title stretches them over the screen. They are shown at their own shape in the middle, with
//! black sides. The cards of the opening credits stand on a plain background, which is carried to
//! the screen's edges instead: they are drawn over the same film stretched until one clean column
//! of it covers the screen. While a film fades, its passes must not overlap (the middle would be
//! covered twice and stand out as a 16:9 patch), so its own edge columns fill the sides.
//!
//! The startup films ("Startup movies": the intro) are drawn by the title's film element, over the
//! whole screen whatever its shape. They too are drawn at their own shape in the middle. Their
//! pictures run to their edges, so the sides are black; while a film shows one colour at both its
//! edges (the logo it ends on) the sides take that colour, coming and going softly.
//!
//! The art of the credits' cards keeps its size and its place in proportion: the free room on its
//! left and right are to each other as they were at 16:9. Art that runs off one side of the film so
//! stands at that side of the screen ([`CREDITS`]).

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use crate::{Loader, PAGE_ASPECT, Put, aspect, base, put, since, title};

pub const PART: &str = "films stand at their own shape in the middle";

/// The title's lookup of an open film by its handle.
const FILM_BY_HANDLE: usize = 0x0005_1b60;
const FILM_BY_HANDLE_CODE: [u8; 8] = [0x48, 0x83, 0xec, 0x28, 0x48, 0x8d, 0x54, 0x24];
/// The draw list's film: its command (rsi) is noted at
/// `mov ecx, [rsi+0x2c]; lea r10, [rsp+0x68]`, and the call that draws it.
const LISTED: usize = 0x029e_3b7d;
const LISTED_CODE: [u8; 8] = [0x8b, 0x4e, 0x2c, 0x4c, 0x8d, 0x54, 0x24, 0x68];
const DRAW_LISTED_SITE: usize = 0x029e_3bce;
const DRAW_LISTED: usize = 0x03a1_b860;
/// A cutscene's film is drawn by one command of its own, which the title
/// hands to the renderer once a frame: the call that does, what it calls,
/// whether there is a command (one byte) and the command, before and after,
/// and the title's plain white picture.
const HAND_OVER_SITE: usize = 0x0261_10c4;
const HAND_OVER: usize = 0x029e_4ed0;
const ASKED: usize = 0x07bc_4c20;
const ASKED_COMMAND: usize = 0x07bc_4c30;
const HANDED: usize = 0x07bc_4c21;
const HANDED_COMMAND: usize = 0x07bc_4c80;
const WHITE: usize = 0x0766_3c80;
/// The film element: its calls that take its film's picture by the film's
/// handle and that draw it ([`DRAW_LISTED`]), in that order, and the flag of
/// the latter that tells the screen from a picture for the interface.
const ELEMENT_PICTURE_SITE: usize = 0x0234_9cd1;
const ELEMENT_PICTURE: usize = 0x025d_7320;
const DRAW_ELEMENT_SITE: usize = 0x0234_9d61;
const TO_SCREEN: u32 = 4;
/// The call that makes a film's planes into its picture, ahead of drawing.
const MAKE_PICTURE_SITE: usize = 0x00db_667d;
/// The cutscene overlay's call that draws a film.
const DRAW_OVERLAY_SITE: usize = 0x03a1_befb;
const DRAW_OVERLAY: usize = 0x03a1_ae00;

static LISTED_COMMAND: AtomicUsize = AtomicUsize::new(0);

/// The code that stands in for [`LISTED_CODE`], with the command kept at
/// `keep`. The stack is one return address deeper here; r11 is dead.
fn listed_stub(keep: usize) -> Vec<u8> {
    let mut code = vec![0x8b, 0x4e, 0x2c]; // mov ecx, [rsi+0x2c]
    code.extend_from_slice(&[0x4c, 0x8d, 0x54, 0x24, 0x70]); // lea r10, [rsp+0x70]
    code.extend_from_slice(&[0x49, 0xbb]); // mov r11, keep
    code.extend_from_slice(&(keep as u64).to_le_bytes());
    code.extend_from_slice(&[0x49, 0x89, 0x33]); // mov [r11], rsi
    code.push(0xc3);
    code
}

/// Whether the corners are those of the whole screen, upright.
fn covers_screen(corners: &[[f32; 2]; 4]) -> bool {
    let on = |v: f32, to: f32| (v - to).abs() < 0.002;
    let sides = |axis: usize| {
        let count = |to: f32| corners.iter().filter(|c| on(c[axis], to)).count();
        count(0.0) == 2 && count(1.0) == 2
    };
    // (bottom left, top left, bottom right, top right)
    sides(0) && sides(1) && on(corners[0][0], corners[1][0]) && on(corners[0][1], corners[2][1])
}

/// What the title's Bink player tells of a film: its shape, and a column
/// (0 to 1) whose picture is one colour between the black bars.
#[derive(Clone, Copy)]
struct Film {
    aspect: f32,
    clean: f32,
    /// Where it stands beside the screen's middle: 0 at its left edge, 0.5
    /// in the middle, 1 at its right edge.
    place: f32,
    /// Whether its first and last columns are one colour between the bars.
    plain: [bool; 2],
}

impl Film {
    /// A film nothing is known of.
    const PLAIN: Self = Self {
        aspect: PAGE_ASPECT,
        clean: 0.999,
        place: 0.5,
        plain: [true; 2],
    };

    /// The share of the screen left free on its left.
    fn left(&self, screen: f32) -> f32 {
        (1.0 - self.aspect / screen) * self.place
    }
}

const GRID: (usize, usize) = (48, 27);

/// What a frame shows on its plain background: which points of a grid are art.
#[derive(Clone, PartialEq)]
struct Look([u64; GRID.1]);

impl Look {
    fn of(width: usize, height: usize, clean: f32, at: impl Fn(usize, usize) -> u8) -> Self {
        /// Further from the background than the film's noise.
        const APART: u8 = 6;
        let plain = ((clean * width as f32) as usize).min(width - 1);
        let mut art = [0; GRID.1];
        for (i, bits) in art.iter_mut().enumerate() {
            // Rows between the bars, a little inside them.
            let y = height * (8 * 2 * GRID.1 + 84 * (2 * i + 1)) / (200 * GRID.1);
            let back = at(plain, y);
            for c in 0..GRID.0 {
                *bits |=
                    u64::from(at(width * (2 * c + 1) / (2 * GRID.0), y).abs_diff(back) > APART)
                        << c;
            }
        }
        Self(art)
    }

    fn points(&self) -> u32 {
        self.0.iter().map(|r| r.count_ones()).sum()
    }

    /// Whether this is another picture than `other`, not it moved a little.
    fn is_other(&self, other: &Self) -> bool {
        const ALIKE: f32 = 0.7;
        let shared: u32 = self
            .0
            .iter()
            .zip(&other.0)
            .map(|(a, b)| (a & b).count_ones())
            .sum();
        (shared as f32) < ALIKE * (self.points() + other.points() - shared) as f32
    }
}

/// The opening credits' films, by handle (a hash of the film's name): the
/// frame each of a film's cards comes up at and its place, as measured from
/// the card in full. So a card stands right from its first, faint frame.
const CREDITS: [(u32, &[(u32, f32)]); 19] = [
    // Titles in the middle; the logo's shape changes while it is built up.
    (0xaf1c_6890, &[(0, 0.5)]),
    (0xff6a_5f42, &[(0, 0.5)]),
    (0x8df7_a647, &[(0, 0.5)]),
    (0xdc30_0b56, &[(0, 0.5)]),
    (0x87f7_27d5, &[(0, 0.5)]),
    (0x3776_d0a7, &[(0, 0.5)]),
    (0xe95e_dd6c, &[(0, 0.048)]),
    (0xee1a_de52, &[(0, 1.0)]),
    (
        0xf803_fa2e,
        &[(0, 0.0), (66, 1.0), (132, 0.0), (196, 0.154)],
    ),
    (0xea2e_5e83, &[(0, 0.193), (67, 1.0)]),
    (0xd4e5_33f1, &[(0, 0.205), (67, 0.919)]),
    (
        0xc6d8_610c,
        &[(0, 1.0), (65, 0.185), (129, 0.902), (193, 0.128)],
    ),
    (
        0x9d5a_c4dd,
        &[
            (0, 0.0),
            (74, 0.885),
            (145, 0.174),
            (218, 0.822),
            (290, 0.0),
            (361, 1.0),
            (433, 0.182),
            (505, 0.736),
            (577, 0.9),
            (649, 0.303),
            (721, 0.817),
            (793, 0.147),
            (865, 0.771),
        ],
    ),
    (0x3734_77a2, &[(0, 1.0)]),
    (0x44b9_b143, &[(0, 0.218)]),
    (0x7517_4670, &[(0, 0.893)]),
    (0x21a4_fbad, &[(0, 1.0)]),
    (0x4829_7ee3, &[(0, 0.298)]),
    (0x571e_a68f, &[(0, 0.815)]),
];

fn credits_cards(handle: u32) -> Option<&'static [(u32, f32)]> {
    CREDITS.iter().find(|c| c.0 == handle).map(|c| c.1)
}

/// The card a film of the credits is showing, followed from frame to frame so
/// it keeps its place while it is up.
struct Card {
    handle: u32,
    frame: u32,
    /// As it was a frame ago.
    last: Option<Look>,
    /// Which of its film's cards it is.
    known: Option<usize>,
}

impl Card {
    const NONE: Self = Self {
        handle: 0,
        frame: 0,
        last: None,
        known: None,
    };

    /// Follows the film with these `cards` to `look`; the place of the one that
    /// is up. The frame number may be off by one or two from the picture at
    /// hand, so near a change the picture tells.
    fn follow(&mut self, cards: &[(u32, f32)], look: Option<Look>) -> f32 {
        let frame = self.frame;
        let by_number = || cards.iter().rposition(|c| c.0 <= frame).unwrap_or(0);
        let now = match self.known {
            Some(i) if frame + 5 >= cards[i].0 => {
                let other = match (&self.last, &look) {
                    (Some(last), Some(look)) => look.is_other(last),
                    _ => false,
                };
                match cards.get(i + 1) {
                    Some(next) if frame >= next.0 + 3 => by_number(),
                    Some(next) if frame + 4 >= next.0 && other => i + 1,
                    _ => i,
                }
            }
            _ => by_number(),
        };
        self.last = look;
        self.known = Some(now);
        cards[now].1
    }
}

/// The credits' films drawn lately, the last drawn last.
static FILMS: std::sync::Mutex<Vec<Card>> = std::sync::Mutex::new(Vec::new());

/// Where the card belongs that is on the film `handle`, one of the credits'
/// with these `cards`, at `frame`.
fn card_place(
    handle: u32,
    cards: &[(u32, f32)],
    frame: u32,
    look: impl FnOnce() -> Option<Look>,
) -> f32 {
    const MOST: usize = 8;
    let mut films = FILMS.lock().unwrap_or_else(|e| e.into_inner());
    let i = films
        .iter()
        .position(|c| c.handle == handle)
        .unwrap_or_else(|| {
            if films.len() == MOST {
                films.remove(0);
            }
            films.push(Card {
                handle,
                frame: u32::MAX,
                ..Card::NONE
            });
            films.len() - 1
        });
    let card = &mut films[i];
    if let Some(now) = card.known.filter(|_| card.frame == frame) {
        return cards[now].1; // a frame shown again counts once
    }
    card.frame = frame;
    card.follow(cards, look())
}

/// The column to carry to the edges, of a plane of `width` x `height`: the
/// first from the right edge inwards, then the left, whose rows between the
/// bars are alike, else the one that differs least.
///
/// Also whether they are alike there.
fn clean_column(width: usize, height: usize, at: impl Fn(usize, usize) -> u8) -> (f32, bool) {
    const COLUMNS: usize = 48;
    const ROWS: usize = 40;
    let place = |c: usize| (width - 1) * (2 * c + 1) / (2 * COLUMNS);
    let spread = |c: usize| {
        let (mut low, mut high) = (u8::MAX, 0);
        for r in 0..ROWS {
            // The bars of a 2:1 picture take 5.6% at the top and bottom.
            let y = height * (8 * ROWS + 84 * r) / (100 * ROWS);
            let v = at(place(c), y);
            (low, high) = (low.min(v), high.max(v));
        }
        high - low
    };
    let mut best = (u8::MAX, COLUMNS - 1);
    for i in 0..COLUMNS {
        let c = if i % 2 == 0 {
            COLUMNS - 1 - i / 2
        } else {
            i / 2
        };
        let s = spread(c);
        if s < best.0 {
            best = (s, c);
        }
        if s <= 3 {
            break;
        }
    }
    ((place(best.1) as f32 + 0.5) / width as f32, best.0 <= 3)
}

/// Whether a column is one colour between the bars.
fn is_plain(height: usize, at: impl Fn(usize) -> u8) -> bool {
    const ROWS: usize = 90;
    let rows = (0..ROWS).map(|r| at(height * (8 * ROWS + 84 * r) / (100 * ROWS)));
    let (low, high) = rows.fold((u8::MAX, 0), |(low, high), v| (low.min(v), high.max(v)));
    high.saturating_sub(low) <= 6
}

/// The film's player.
///
/// # Safety
/// On a title thread that draws films, with the lookup checked at install.
unsafe fn player_of(handle: u32) -> Option<usize> {
    // SAFETY: the title's own lookup, as it calls it on this thread.
    unsafe {
        let lookup: unsafe extern "system" fn(u32) -> usize = title(FILM_BY_HANDLE);
        let entry = lookup(handle);
        if entry == 0 {
            return None;
        }
        Some(((entry + 8) as *const usize).read_unaligned()).filter(|&p| p != 0)
    }
}

/// Which of the player's sets of planes holds the frame decoded last.
const PLAYER_SET: usize = 0x6c;

/// A decoded frame of a film: its brightness, a byte a point.
#[derive(Clone, Copy)]
struct Planes {
    player: usize,
    luma: usize,
    pitch: usize,
    width: usize,
    height: usize,
}

impl Planes {
    fn at(&self, x: usize, y: usize) -> u8 {
        debug_assert!(x < self.width && y < self.height);
        // SAFETY: inside the plane, which lives as long as the film; it is
        // made only for a use at once on a thread that draws the film.
        unsafe { ((self.luma + y * self.pitch + x) as *const u8).read_volatile() }
    }
}

/// The set of planes `set` of the film (else the one decoded last).
///
/// # Safety
/// As [`player_of`].
unsafe fn planes(handle: u32, set: Option<u32>) -> Option<Planes> {
    // SAFETY: the fields are those the title uses to give its decoded frames
    // to the GPU (Bink's frame buffers, at +0x58 of its player).
    unsafe {
        let player = player_of(handle)?;
        let field = |at: usize| ((player + at) as *const u32).read_unaligned();
        let (frames, width, height, now) = (
            field(0x58),
            field(0x5c) as usize,
            field(0x60) as usize,
            set.unwrap_or(field(PLAYER_SET)),
        );
        if !(1..=3).contains(&frames)
            || now >= frames
            || !(64..=8192).contains(&width)
            || !(64..=8192).contains(&height)
        {
            return None;
        }
        let plane = 0x70 + now as usize * 80;
        let luma = ((player + plane) as *const usize).read_unaligned();
        let pitch = field(plane + 12) as usize;
        (luma != 0 && field(plane + 8) != 0 && pitch >= width).then_some(Planes {
            player,
            luma,
            pitch,
            width,
            height,
        })
    }
}

/// What the film shows in the set of planes `set` (else in the last).
///
/// # Safety
/// As [`player_of`].
unsafe fn film(handle: u32, set: Option<u32>) -> Option<Film> {
    // SAFETY: by contract; the movie's fields are Bink's own.
    unsafe {
        let shown = planes(handle, set)?;
        let Planes {
            player,
            width,
            height,
            ..
        } = shown;
        let at = |x: usize, y: usize| shown.at(x, y);
        let (clean, plain) = clean_column(width, height, at);
        // Bink's own movie, at +0x50: its width, height, count of frames and
        // the frame it is at.
        let movie = ((player + 0x50) as *const usize).read_unaligned();
        let told = |at: usize| ((movie + at) as *const u32).read_unaligned();
        let known =
            movie != 0 && told(0) as usize <= width && told(4) as usize <= height && told(0) > 0;
        let frame = if known { told(12) } else { 0 };
        let place = credits_cards(handle).map_or(0.5, |cards| {
            card_place(handle, cards, frame, || {
                plain.then(|| Look::of(width, height, clean, at))
            })
        });
        let edge = |x: usize| is_plain(height, |y| at(x, y));
        Some(Film {
            aspect: width as f32 / height as f32,
            clean,
            place,
            plain: [edge(1), edge(width - 2)],
        })
    }
}

/// The two passes' corners: the background's, then the film's.
fn passes(corners: &[[f32; 2]; 4], film: &Film, screen: f32) -> Option<[[[f32; 2]; 4]; 2]> {
    /// How much wider than the screen the background pass is.
    const STRETCH: f32 = 960.0;
    let share = film.aspect / screen;
    if !(0.05..0.99).contains(&share) {
        return None;
    }
    let left = film.left(screen);
    let map = |f: &dyn Fn(f32) -> f32| corners.map(|[x, y]| [f(x), y]);
    Some([
        map(&|x| (x - film.clean) * STRETCH + 0.5),
        map(&|x| left + x * share),
    ])
}

/// The three passes' corners of a film that is fading, which do not
/// overlap: beside the film on the left its last column, on the right its
/// first, then the film. Where art runs off that edge of the film the other
/// edge's column stands in, the film turned by half (a mirrored one is not
/// drawn), which a column of one colour does not show.
fn fading_passes(corners: &[[f32; 2]; 4], film: &Film, screen: f32) -> Option<[[[f32; 2]; 4]; 3]> {
    const STRETCH: f32 = 480.0;
    let [_, own] = passes(corners, film, screen)?;
    let left = film.left(screen);
    let right = left + film.aspect / screen;
    let map = |f: &dyn Fn(f32) -> f32| corners.map(|[x, y]| [f(x), y]);
    let turned = |f: &dyn Fn(f32) -> f32| corners.map(|[x, y]| [f(x), 1.0 - y]);
    let [first, last] = film.plain;
    let on_left = if last || !first {
        map(&|x| left - (1.0 - x) * STRETCH)
    } else {
        turned(&|x| left - x * STRETCH)
    };
    let on_right = if first || !last {
        map(&|x| right + x * STRETCH)
    } else {
        turned(&|x| right + (1.0 - x) * STRETCH)
    };
    Some([on_left, on_right, own])
}

/// The corners to draw a film with in turn; as they are when it does not
/// fill the screen or is not understood.
///
/// # Safety
/// As [`film`].
unsafe fn turns(
    corners: [[f32; 2]; 4],
    handle: u32,
    on_screen: bool,
    solid: bool,
) -> ([[[f32; 2]; 4]; 3], usize) {
    let as_is = ([corners; 3], 1);
    if !on_screen || !covers_screen(&corners) {
        return as_is;
    }
    // SAFETY: by contract.
    let film = pictured(handle)
        .or_else(|| unsafe { film(handle, None) })
        .unwrap_or(Film::PLAIN);
    let screen = aspect();
    if solid {
        passes(&corners, &film, screen).map(|[back, own]| ([back, own, own], 2))
    } else {
        fading_passes(&corners, &film, screen).map(|three| (three, 3))
    }
    .unwrap_or(as_is)
}

/// What the films drawn lately have in their pictures. A film's planes are
/// made into the picture that is drawn before it is drawn, and its next frame
/// may be decoded in between: a card's place taken from the planes at the
/// draw could be the next card's, one frame early.
static PICTURED: std::sync::Mutex<Vec<(u32, Option<Film>)>> = std::sync::Mutex::new(Vec::new());

/// What is in the film's picture. Notes the film, so that is known from now.
fn pictured(handle: u32) -> Option<Film> {
    const MOST: usize = 8;
    let mut all = PICTURED.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(p) = all.iter().find(|p| p.0 == handle) {
        return p.1;
    }
    if all.len() == MOST {
        all.remove(0);
    }
    all.push((handle, None));
    None
}

type Corner2 = *const [f32; 2];

unsafe extern "system" fn draw_listed(
    flags: u32,
    a: Corner2,
    b: Corner2,
    c: Corner2,
    d: Corner2,
    colour: u32,
    texture: usize,
) {
    // SAFETY: the title's arguments, at its call; the command was noted just
    // before by the same thread and holds the film's handle and the render
    // target it is for (0: the screen).
    unsafe {
        let original: unsafe extern "system" fn(
            u32,
            Corner2,
            Corner2,
            Corner2,
            Corner2,
            u32,
            usize,
        ) = title(DRAW_LISTED);
        let command = LISTED_COMMAND.load(Ordering::Relaxed);
        let field = |at: usize| ((command + at) as *const u32).read_unaligned();
        let corners = [a, b, c, d].map(|p| p.read_unaligned());
        if command != 0
            && HOLDING.load(Ordering::Relaxed) == field(0x3c)
            && HOLDING.load(Ordering::Relaxed) != 0
        {
            // Its picture went with it: the cards' background stands in.
            let white = ((base() + WHITE) as *const usize).read_unaligned();
            if white != 0 {
                original(flags, a, b, c, d, CARD_COLOUR, white);
            }
            return;
        }
        let (all, n) = if command == 0 {
            ([corners; 3], 1)
        } else {
            turns(corners, field(0x3c), field(0x20) == 0, colour >> 24 == 0xff)
        };
        // The film itself is drawn last.
        let sides = if n > 1 && credits_cards(field(0x3c)).is_none() {
            dimmed(colour, 0.0)
        } else {
            colour
        };
        for (i, p) in all[..n].iter().enumerate() {
            original(
                flags,
                &p[0],
                &p[1],
                &p[2],
                &p[3],
                if i + 1 < n { sides } else { colour },
                texture,
            );
        }
    }
}

/// The film the element's picture was last taken of.
static ELEMENT_FILM: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn element_picture(handle: u32) -> usize {
    ELEMENT_FILM.store(handle, Ordering::Relaxed);
    // SAFETY: the title's argument, at its call.
    unsafe {
        let original: unsafe extern "system" fn(u32) -> usize = title(ELEMENT_PICTURE);
        original(handle)
    }
}

/// How much of its edges' colour is on the sides of a startup film.
struct Sides {
    handle: u32,
    level: f32,
    at: Option<std::time::Instant>,
}

impl Sides {
    /// The level now: towards all of it while the edges are `plain`.
    fn follow(&mut self, handle: u32, plain: bool, now: std::time::Instant) -> f32 {
        /// Seconds from none to all and back.
        const COMING: f32 = 0.5;
        const GOING: f32 = 0.2;
        let passed = match self.at {
            Some(at) if self.handle == handle => {
                now.saturating_duration_since(at).as_secs_f32().min(0.1)
            }
            _ => {
                self.level = if plain { 1.0 } else { 0.0 };
                0.0
            }
        };
        (self.handle, self.at) = (handle, Some(now));
        let step = if plain {
            passed / COMING
        } else {
            -passed / GOING
        };
        self.level = (self.level + step).clamp(0.0, 1.0);
        self.level
    }
}

static SIDES: std::sync::Mutex<Sides> = std::sync::Mutex::new(Sides {
    handle: 0,
    level: 0.0,
    at: None,
});

/// The colour (alpha, blue, green, red) that lets through `level` of a picture.
fn dimmed(colour: u32, level: f32) -> u32 {
    colour & 0xff00_0000 | ((level.clamp(0.0, 1.0) * 255.0).round() as u32 * 0x01_0101)
}

/// Whether both edges of a picture are one colour, the same, over all rows.
fn plain_edges(width: usize, height: usize, at: impl Fn(usize, usize) -> u8) -> bool {
    const ROWS: usize = 90;
    let (low, high) = (0..ROWS)
        .flat_map(|r| [1, width - 2].map(|x| at(x, height * (2 * r + 1) / (2 * ROWS))))
        .fold((u8::MAX, 0), |(low, high), v| (low.min(v), high.max(v)));
    high.saturating_sub(low) <= 6
}

unsafe extern "system" fn draw_element(
    flags: u32,
    a: Corner2,
    b: Corner2,
    c: Corner2,
    d: Corner2,
    colour: u32,
    texture: usize,
) {
    // SAFETY: the title's arguments, at its call; the film's picture was
    // taken just before by the same thread.
    unsafe {
        let original: unsafe extern "system" fn(
            u32,
            Corner2,
            Corner2,
            Corner2,
            Corner2,
            u32,
            usize,
        ) = title(DRAW_LISTED);
        let corners = [a, b, c, d].map(|p| p.read_unaligned());
        let handle = ELEMENT_FILM.load(Ordering::Relaxed);
        let screen = aspect();
        let shown = if flags & TO_SCREEN != 0 {
            planes(handle, None)
        } else {
            None
        };
        let drawn = shown.and_then(|shown| {
            let film = Film {
                aspect: shown.width as f32 / shown.height as f32,
                ..Film::PLAIN
            };
            let own = element_passes(&corners, &film, screen)?;
            let plain = plain_edges(shown.width, shown.height, |x, y| shown.at(x, y));
            Some((
                own,
                SIDES.lock().unwrap_or_else(|e| e.into_inner()).follow(
                    handle,
                    plain,
                    std::time::Instant::now(),
                ),
            ))
        });
        let Some(([left, right, own], level)) = drawn else {
            original(flags, a, b, c, d, colour, texture);
            return;
        };
        for (p, colour) in [
            (left, dimmed(colour, level)),
            (right, dimmed(colour, level)),
            (own, colour),
        ] {
            original(flags, &p[0], &p[1], &p[2], &p[3], colour, texture);
        }
    }
}

/// The passes of a film whose corners, wherever they are, are the screen's:
/// its last column on the left, its first on the right, the film.
fn element_passes(corners: &[[f32; 2]; 4], film: &Film, screen: f32) -> Option<[[[f32; 2]; 4]; 3]> {
    // (bottom left, top left, bottom right, top right)
    let ([x, y], [width, height]) = (
        corners[0],
        [corners[3][0] - corners[0][0], corners[3][1] - corners[0][1]],
    );
    if width == 0.0 || height == 0.0 {
        return None;
    }
    let share = corners.map(|c| [(c[0] - x) / width, (c[1] - y) / height]);
    if !covers_screen(&share) {
        return None;
    }
    Some(
        fading_passes(&share, film, screen)?
            .map(|p| p.map(|c| [x + c[0] * width, y + c[1] * height])),
    )
}

/// A corner as the title's aligned vector.
#[repr(C, align(16))]
#[derive(Clone, Copy)]
struct Corner4([f32; 4]);

unsafe extern "system" fn draw_overlay(
    handle: u32,
    target: usize,
    a: *const Corner4,
    b: *const Corner4,
    c: *const Corner4,
    d: *const Corner4,
    alpha: f32,
    context: usize,
) {
    // SAFETY: the title's arguments, at its call.
    unsafe {
        let original: unsafe extern "system" fn(
            u32,
            usize,
            *const Corner4,
            *const Corner4,
            *const Corner4,
            *const Corner4,
            f32,
            usize,
        ) = title(DRAW_OVERLAY);
        let whole = [a, b, c, d].map(|p| p.read());
        let (all, n) = turns(
            whole.map(|p| [p.0[0], p.0[1]]),
            handle,
            true,
            alpha >= 0.999,
        );
        for p in &all[..n] {
            let mut q = whole;
            for (q, p) in q.iter_mut().zip(p) {
                (q.0[0], q.0[1]) = (p[0], p[1]);
            }
            original(handle, target, &q[0], &q[1], &q[2], &q[3], alpha, context);
        }
    }
}

/// Films of the credits that another follows at once, and that one. The title
/// takes the one's command back when it ends and has the other's a frame or
/// three later; the scene behind them flashes up between. Both stand on the
/// same background, so that alone in between is a plain cut.
const FOLLOWED: [(u32, u32); 1] = [(0xe95e_dd6c, 0xee1a_de52)];

/// The cards' background (33, 32, 43 on the screen), as the title has colours:
/// alpha, blue, green, red, in linear light.
const CARD_COLOUR: u32 = 0xff06_0404;

type Command = [u8; 0x50];

/// The last command of a film of [`FOLLOWED`], and when it was there.
static HELD: std::sync::Mutex<Option<(Command, f32)>> = std::sync::Mutex::new(None);
/// The film whose place is being filled although its command was taken back (0: none).
static HOLDING: AtomicU32 = AtomicU32::new(0);

/// What to hand over in place of nothing: `held`, brought up to date with the
/// command asked for in this frame.
fn hold(held: &mut Option<(Command, f32)>, asked: Option<&Command>, now: f32) -> Option<Command> {
    /// How long a film is held at the most, in seconds.
    const LONGEST: f32 = 0.15;
    // One without a film is asked for while the next is not open yet.
    if let Some(c) = asked.filter(|c| film_of(c) != 0) {
        let opaque = c[0x2f] == 0xff;
        *held = (opaque && FOLLOWED.iter().any(|f| f.0 == film_of(c))).then_some((*c, now));
        return None;
    }
    if held.is_some_and(|h| now - h.1 > LONGEST) {
        *held = None;
    }
    held.map(|h| h.0)
}

/// The film a command draws (0: none).
fn film_of(c: &Command) -> u32 {
    if c[0x38] & 0x80 == 0 {
        0
    } else {
        u32::from_le_bytes([c[0x3c], c[0x3d], c[0x3e], c[0x3f]])
    }
}

/// In place of the call that hands the film's command to the renderer.
unsafe extern "system" fn hand_over() {
    // SAFETY: the title's own call, at the point of a frame where neither
    // side uses the commands; the addresses are its variables.
    unsafe {
        let base = base();
        let original: unsafe extern "system" fn() = title(HAND_OVER);
        original();
        let asked = ((base + ASKED) as *const u8).read_volatile() != 0;
        let command = ((base + ASKED_COMMAND) as *const Command).read_unaligned();
        let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
        let film = hold(&mut held, asked.then_some(&command), since());
        HOLDING.store(film.as_ref().map_or(0, film_of), Ordering::Relaxed);
        if let Some(c) = film {
            ((base + HANDED_COMMAND) as *mut Command).write_unaligned(c);
            ((base + HANDED) as *mut u8).write_volatile(1);
        }
    }
}

/// In place of the call that makes a film's planes into its picture.
unsafe extern "system" fn make_picture(
    handle: u32,
    target: usize,
    a: *const Corner4,
    b: *const Corner4,
    c: *const Corner4,
    d: *const Corner4,
    alpha: f32,
    context: usize,
) {
    // SAFETY: the title's arguments, at its call.
    unsafe {
        let original: unsafe extern "system" fn(
            u32,
            usize,
            *const Corner4,
            *const Corner4,
            *const Corner4,
            *const Corner4,
            f32,
            usize,
        ) = title(DRAW_OVERLAY);
        let noted = PICTURED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|p| p.0 == handle);
        let set = if noted {
            player_of(handle).map(|p| ((p + PLAYER_SET) as *const u32).read_volatile())
        } else {
            None
        };
        original(handle, target, a, b, c, d, alpha, context);
        // The set stays as it is while the next ones are decoded.
        if let Some(shown) = set.and_then(|set| film(handle, Some(set))) {
            let mut all = PICTURED.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(p) = all.iter_mut().find(|p| p.0 == handle) {
                p.1 = Some(shown);
            }
        }
    }
}

/// # Safety
/// As [`crate::install`].
pub(crate) unsafe fn install(base: usize, loader: &Loader) -> Result<(), String> {
    // SAFETY: by contract, in the program.
    let lookup = unsafe {
        std::slice::from_raw_parts(
            (base + FILM_BY_HANDLE) as *const u8,
            FILM_BY_HANDLE_CODE.len(),
        )
    };
    if lookup != FILM_BY_HANDLE_CODE {
        return Err(format!(
            "the title's code at +{FILM_BY_HANDLE:#x} is another"
        ));
    }
    let keep = LISTED_COMMAND.as_ptr() as usize;
    let all = vec![
        Put::Stub(LISTED, &LISTED_CODE, listed_stub(keep)),
        Put::Call(
            DRAW_LISTED_SITE,
            DRAW_LISTED,
            draw_listed as *const () as usize,
        ),
        Put::Call(HAND_OVER_SITE, HAND_OVER, hand_over as *const () as usize),
        Put::Call(
            ELEMENT_PICTURE_SITE,
            ELEMENT_PICTURE,
            element_picture as *const () as usize,
        ),
        Put::Call(
            DRAW_ELEMENT_SITE,
            DRAW_LISTED,
            draw_element as *const () as usize,
        ),
        Put::Call(
            MAKE_PICTURE_SITE,
            DRAW_OVERLAY,
            make_picture as *const () as usize,
        ),
        Put::Call(
            DRAW_OVERLAY_SITE,
            DRAW_OVERLAY,
            draw_overlay as *const () as usize,
        ),
    ];
    // SAFETY: by contract; each of ours has the signature of the function it stands in for, and
    // the code keeps every register that is read after it.
    unsafe { put(base, loader, all) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::call_code;

    const WHOLE: [[f32; 2]; 4] = [[0.0, 1.0], [0.0, 0.0], [1.0, 1.0], [1.0, 0.0]];

    #[test]
    fn a_whole_screen_film_is_drawn_at_its_shape_over_its_clean_column() {
        assert!(covers_screen(&WHOLE));
        assert!(!covers_screen(&WHOLE.map(|[x, y]| [x * 0.5, y])));
        let film = Film {
            aspect: 16.0 / 9.0,
            clean: 0.99,
            place: 0.5,
            plain: [true; 2],
        };
        let [back, own] = passes(&WHOLE, &film, 32.0 / 9.0).unwrap();
        assert_eq!(own, [[0.25, 1.0], [0.25, 0.0], [0.75, 1.0], [0.75, 0.0]]);
        // Which part of the film the screen's two edges show.
        let shown = |x: f32| (x - back[0][0]) / (back[2][0] - back[0][0]);
        assert!((shown(0.0) - 0.99).abs() < 0.001 && (shown(1.0) - 0.99).abs() < 0.001);
        assert!(passes(&WHOLE, &film, 16.0 / 9.0).is_none());
    }

    #[test]
    fn a_film_is_held_until_the_one_that_follows() {
        let film = |handle: u32, alpha: u8| -> Command {
            let mut c = [0; 0x50];
            (c[0x2f], c[0x38]) = (alpha, 0x84);
            c[0x3c..0x40].copy_from_slice(&handle.to_le_bytes());
            c
        };
        let (a, b) = FOLLOWED[0];
        let mut held = None;
        assert_eq!(hold(&mut held, None, 0.0), None);
        // Drawn as it is while the title asks for it, then held over the gap.
        assert_eq!(hold(&mut held, Some(&film(a, 255)), 1.0), None);
        assert_eq!(hold(&mut held, None, 1.02), Some(film(a, 255)));
        assert_eq!(hold(&mut held, Some(&[0; 0x50]), 1.06), Some(film(a, 255)));
        assert_eq!(hold(&mut held, Some(&film(b, 255)), 1.07), None);
        assert_eq!(hold(&mut held, None, 1.08), None);
        // Not one that faded, nor for long, nor another film.
        for (c, at) in [
            (film(a, 254), 2.01),
            (film(a, 255), 2.2),
            (film(0xaf1c_6890, 255), 2.01),
        ] {
            assert_eq!(hold(&mut held, Some(&c), 2.0), None);
            assert_eq!(hold(&mut held, None, at), None);
        }
        assert_eq!(
            call_code(HAND_OVER_SITE, HAND_OVER),
            [0xe8, 0x07, 0x3e, 0x3d, 0x00]
        );
    }

    #[test]
    fn a_fading_film_covers_the_screen_once() {
        // As many turns as a drawn quad has: positive for one not mirrored.
        let turn = |p: &[[f32; 2]; 4]| (p[2][0] - p[0][0]) * (p[0][1] - p[1][1]);
        for (place, plain) in [
            (0.0, [false, true]),
            (0.5, [true; 2]),
            (1.0, [true, false]),
            (0.5, [false; 2]),
        ] {
            let film = Film {
                aspect: 16.0 / 9.0,
                clean: 0.5,
                place,
                plain,
            };
            let all = fading_passes(&WHOLE, &film, 32.0 / 9.0).unwrap();
            assert!(
                all.iter().all(|p| turn(p) * turn(&WHOLE) > 0.0),
                "none is mirrored"
            );
            // Beside art that runs off the film stands its other edge.
            if place == 1.0 {
                assert_eq!(
                    all[0][0][0], 0.5,
                    "the film's first column at its left edge"
                );
            }
            if place == 0.0 {
                assert_eq!(
                    all[1][2][0], 0.5,
                    "the film's last column at its right edge"
                );
            }
            let span = all.map(|p| (p[0][0].min(p[2][0]), p[0][0].max(p[2][0])));
            assert_eq!(span[2], (place / 2.0, place / 2.0 + 0.5));
            for i in 0..200 {
                let x = (i as f32 + 0.5) / 200.0;
                assert_eq!(
                    span.iter().filter(|(l, r)| (*l..*r).contains(&x)).count(),
                    1,
                    "{x}"
                );
            }
        }
    }

    /// A frame with art in `x` (of 1920), between the bars.
    fn frame(art: std::ops::Range<usize>) -> Look {
        let clean = if art.end < 1920 { 0.99 } else { 0.01 };
        Look::of(1920, 1080, clean, |x: usize, y: usize| match y {
            0..60 | 1020.. => 16,
            200..900 if art.contains(&x) => 125,
            _ => 45,
        })
    }

    #[test]
    fn a_known_cards_place_changes_with_its_picture() {
        let cards = credits_cards(0xf803_fa2e).unwrap();
        let (a, b) = (frame(0..900), frame(1000..1920));
        // The number the picture is first the next card's at, about the 66
        // it was seen at.
        for change in 64..=68 {
            let mut card = Card::NONE;
            for f in 2..=100 {
                card.frame = f;
                let next = f >= change;
                let place = card.follow(cards, Some(if next { b.clone() } else { a.clone() }));
                assert_eq!(place, if next { 1.0 } else { 0.0 }, "{f} of {change}");
            }
        }
        // One that fades in is in place from the first.
        let mut card = Card {
            frame: 2,
            ..Card::NONE
        };
        assert_eq!(
            card.follow(credits_cards(0x4829_7ee3).unwrap(), Some(frame(0..0))),
            0.298
        );
        // The logo grows to its left, and stays in the middle.
        let mut card = Card::NONE;
        for f in 2..250 {
            card.frame = f;
            let from = if f < 60 { 900 } else { 960 - f as usize * 2 };
            assert_eq!(
                card.follow(credits_cards(0x8df7_a647).unwrap(), Some(frame(from..1300))),
                0.5
            );
        }
        // The film starts over, or skips on.
        let mut card = Card {
            frame: 200,
            ..Card::NONE
        };
        assert_eq!(card.follow(cards, None), 0.154);
        card.frame = 3;
        assert_eq!(card.follow(cards, None), 0.0);
        card.frame = 140;
        assert_eq!(card.follow(cards, None), 0.0);
        assert_eq!(card.known, Some(2));
        for (_, cards) in CREDITS {
            assert!(cards[0].0 == 0 && cards.is_sorted_by(|a, b| a.0 + 40 < b.0));
        }
    }

    #[test]
    fn art_keeps_its_place_in_proportion_at_any_width() {
        for (from, to) in [(0.1, 0.6), (0.4, 0.95), (0.2, 0.5)] {
            let place = from / (from + 1.0 - to);
            for screen in [64.0 / 27.0, 43.0 / 18.0, 32.0 / 9.0, 48.0 / 9.0] {
                let film = Film {
                    place,
                    ..Film::PLAIN
                };
                let share = film.aspect / screen;
                let left = film.left(screen) + from * share;
                let right = 1.0 - film.left(screen) - to * share;
                assert!(
                    (left / right - from / (1.0 - to)).abs() < 0.01,
                    "{from} {to} {screen}"
                );
                assert!(film.left(screen) >= 0.0 && film.left(screen) + share <= 1.0001);
            }
        }
    }

    #[test]
    fn the_clean_column_avoids_the_picture_but_not_the_bars() {
        let picture = |busy: std::ops::Range<usize>| {
            move |x: usize, y: usize| match y {
                0..60 | 1020.. => 16,
                _ if busy.contains(&x) => (x + y) as u8,
                _ => 45,
            }
        };
        assert!(clean_column(1920, 1080, picture(0..1000)).0 > 0.9);
        assert!(clean_column(1920, 1080, picture(900..1920)).0 < 0.1);
        let middle = clean_column(1920, 1080, |x, y| {
            if (800..1100).contains(&x) {
                45
            } else {
                (x * y) as u8
            }
        })
        .0;
        assert!((0.4..0.6).contains(&middle), "{middle}");
    }

    #[test]
    fn a_startup_film_stands_in_the_middle_with_sides_that_meet_it() {
        // As the title gives them: the element's place, in points.
        let whole = [[0.0, 0.0], [0.0, 2160.0], [7680.0, 0.0], [7680.0, 2160.0]];
        let [left, right, own] = element_passes(&whole, &Film::PLAIN, 32.0 / 9.0).unwrap();
        let near = |a: f32, b: f32| (a - b).abs() < 1.0;
        assert!(
            near(own[0][0], 1920.0)
                && near(own[3][0], 5760.0)
                && own[0][1] == 0.0
                && own[3][1] == 2160.0
        );
        // The left side ends, and the right one begins, where the film does.
        assert!(near(left[3][0], 1920.0) && left[0][0] < -7680.0 * 100.0);
        assert!(near(right[0][0], 5760.0) && right[3][0] > 7680.0 * 100.0);
        // Points that are not a screen's, and a screen of the film's shape.
        assert!(element_passes(&[[0.0, 0.0]; 4], &Film::PLAIN, 32.0 / 9.0).is_none());
        assert!(element_passes(&whole, &Film::PLAIN, 16.0 / 9.0).is_none());
    }

    #[test]
    fn a_startup_films_sides_take_a_plain_edges_colour_softly() {
        assert!(plain_edges(640, 360, |x, _| if (200..440).contains(&x) {
            200
        } else {
            34
        }));
        assert!(!plain_edges(640, 360, |x, _| if x < 320 { 34 } else { 60 }));
        assert!(!plain_edges(640, 360, |_, y| (y / 2) as u8));
        let start = std::time::Instant::now();
        let at = |ms: u64| start + std::time::Duration::from_millis(ms);
        let mut sides = Sides {
            handle: 0,
            level: 0.0,
            at: None,
        };
        assert_eq!(sides.follow(7, false, at(0)), 0.0);
        let half = (1..=5)
            .map(|i| sides.follow(7, true, at(i * 50)))
            .last()
            .unwrap();
        assert!((half - 0.5).abs() < 0.01);
        assert_eq!(
            (6..=12).map(|i| sides.follow(7, true, at(i * 50))).last(),
            Some(1.0)
        );
        assert_eq!(
            (13..=17).map(|i| sides.follow(7, false, at(i * 50))).last(),
            Some(0.0)
        );
        assert_eq!(
            (dimmed(0x80ff_ffff, 0.0), dimmed(0x80ff_ffff, 1.0)),
            (0x8000_0000, 0x80ff_ffff)
        );
    }

    #[test]
    fn calls_are_encoded_as_the_title_has_them() {
        assert_eq!(
            call_code(0x029e_3bce, 0x03a1_b860),
            [0xe8, 0x8d, 0x7c, 0x03, 0x01]
        );
        assert_eq!(
            call_code(0x0020_adcb, 0x0020_afa0),
            [0xe8, 0xd0, 0x01, 0x00, 0x00]
        );
        assert_eq!(
            call_code(ELEMENT_PICTURE_SITE, ELEMENT_PICTURE),
            [0xe8, 0x4a, 0xd6, 0x28, 0x00]
        );
        assert_eq!(
            call_code(DRAW_ELEMENT_SITE, DRAW_LISTED),
            [0xe8, 0xfa, 0x1a, 0x6d, 0x01]
        );
        assert_eq!(
            call_code(0x00db_667d, 0x03a1_ae00),
            [0xe8, 0x7e, 0x47, 0xc6, 0x02]
        );
        assert_eq!(
            call_code(0x03a1_befb, 0x03a1_ae00),
            [0xe8, 0x00, 0xef, 0xff, 0xff]
        );
    }
}
