//! What is put right on top of VIPT 0.4.2 (`FIX_ROUND` and on of `shared.hlsli`): the sums behind it, worked out here as the programs do, and that the
//! sources still have them so, each behind its own bit.
use super::settings::{FIXES, PROFILES};

macro_rules! source {
    ($name:literal) => {
        ($name, include_str!(concat!("../../../shaders/vipt/", $name)))
    };
}
const SHARED: (&str, &str) = source!("shared.hlsli");
const TRACE: (&str, &str) = source!("trace.hlsl");
const SOURCES: [(&str, &str); 16] = [
    SHARED,
    TRACE,
    source!("path.hlsl"),
    source!("stages.hlsl"),
    source!("cache.hlsli"),
    source!("hints.hlsli"),
    source!("glass.hlsl"),
    source!("colour.hlsli"),
    source!("lamp.hlsli"),
    source!("lamps.hlsl"),
    source!("gather.hlsl"),
    source!("matter.hlsl"),
    source!("instead.hlsl"),
    source!("sun.hlsl"),
    source!("materials.hlsl"),
    source!("pane.hlsl"),
];

/// The lines without what is said about them.
fn code((_, text): (&str, &str)) -> String {
    text.lines().map(|line| line.split("//").next().unwrap().trim_end()).collect::<Vec<_>>().join("\n")
}

/// A number that `shared.hlsli` defines.
fn defined(name: &str) -> u32 {
    let text = code(SHARED);
    let value = text.lines().find_map(|line| line.strip_prefix("#define ")?.strip_prefix(name)?.strip_prefix(' ')).unwrap_or_else(|| panic!("{name}"));
    let value = value.trim().trim_end_matches('u');
    value.strip_prefix("0x").map_or_else(|| value.parse(), |hex| u32::from_str_radix(hex, 16)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn says(source: (&str, &str), what: &str) {
    assert!(code(source).contains(what), "{} no longer has: {what}", source.0);
}

#[test]
fn each_has_a_bit_of_its_own_and_goes_by_it() {
    let shared = code(SHARED);
    let names: Vec<&str> = shared.lines().filter_map(|line| line.strip_prefix("#define ").filter(|d| d.starts_with("FIX_"))?.split(' ').next()).collect();
    let bits = names.iter().fold(0u32, |all, name| {
        let bit = defined(name);
        assert!(bit.is_power_of_two() && all & bit == 0, "{name}");
        all | bit
    });
    assert_eq!(bits, FIXES);
    assert!(FIXES << 8 >> 8 == FIXES, "there is room above the eight lowest bits of the word");
    for name in names {
        assert!(SOURCES.iter().any(|s| code(*s).contains(&format!("FIX({name})"))), "{name} is asked nowhere");
    }
    // The word has more in it than whether there is a second scene: nobody takes it for that.
    for source in SOURCES.iter().filter(|s| !["colour.hlsli", "instead.hlsl"].contains(&s.0)) {
        for line in code(*source).lines().filter(|line| line.split(|c: char| !c.is_alphanumeric() && c != '_').any(|word| word == "second")) {
            assert!(line.starts_with("#define ") || line.trim() == "uint mode, second;", "{}: {line}", source.0);
        }
    }
}

/// What this renderer has otherwise than the builds these repairs come from stays so.
#[test]
fn the_programs_keep_to_this_renderer() {
    says(TRACE, "#define NOBODY 0xfffffffeu");
    for source in SOURCES {
        let code = code(source);
        assert!(!code.contains("999990u") && !code.contains("off == 0xffffffffu"), "{}", source.0);
        // (Beside the engine's programs our memory is at a register of its own.)
        if ["gather.hlsl", "matter.hlsl", "instead.hlsl", "sun.hlsl", "lamps.hlsl", "materials.hlsl", "pane.hlsl"].contains(&source.0) {
            assert!(code.contains("RWByteAddressBuffer world : register(u247, space1);"), "{}", source.0);
        }
    }
}

fn unit([x, y, z]: [f32; 3]) -> [f32; 3] {
    let l = (x * x + y * y + z * z).sqrt();
    [x / l, y / l, z / l]
}

/// `octDecode` of `shared.hlsli`.
fn oct_decode([u, v]: [f32; 2]) -> [f32; 3] {
    let [x, y] = [u * 2.0 - 1.0, v * 2.0 - 1.0];
    let z = 1.0 - x.abs() - y.abs();
    let t = (-z).clamp(0.0, 1.0);
    unit([x + if x >= 0.0 { -t } else { t }, y + if y >= 0.0 { -t } else { t }, z])
}

/// As whoever packs such a normal does it: each of the two parts from 0 to 1, in so many steps.
fn oct_encode([x, y, z]: [f32; 3], steps: f32) -> [f32; 2] {
    let sum = x.abs() + y.abs() + z.abs();
    let [x, y] = [x / sum, y / sum];
    let sign = |v: f32| if v >= 0.0 { 1.0 } else { -1.0 };
    let e = if z < 0.0 { [(1.0 - y.abs()) * sign(x), (1.0 - x.abs()) * sign(y)] } else { [x, y] };
    e.map(|v| ((v * 0.5 + 0.5) * steps).round())
}

/// The corners' normals come out as they went in. (As it was before, spread from -1 to 1 twice, they did not.)
#[test]
fn a_corner_s_normal_is_unpacked_once() {
    let (mut worst, mut as_it_was) = (1f32, 1f32);
    for i in 0..400 {
        let (z, a) = (1.0 - (2 * i + 1) as f32 / 400.0, i as f32 * 2.399_963);
        let r = (1.0 - z * z).sqrt();
        let n = [r * a.cos(), r * a.sin(), z];
        let like = |m: [f32; 3]| n[0] * m[0] + n[1] * m[1] + n[2] * m[2];
        for steps in [1023.0, 255.0] {
            let w = oct_encode(n, steps);
            worst = worst.min(like(oct_decode(w.map(|v| v / steps))));
            as_it_was = as_it_was.min(like(oct_decode(w.map(|v| v * (2.0 / steps) - 1.0))));
        }
    }
    assert!(worst > 0.9998, "{worst}");
    assert!(as_it_was < 0.0, "{as_it_was}");
    says(TRACE, "return octDecode(float2(w & 1023u, (w >> 10) & 1023u) / 1023.0);");
    says(TRACE, "return octDecode(float2(w & 255u, (w >> 8) & 255u) / 255.0);");
    says(SHARED, "float2 e = uv * 2.0 - 1.0;");
}

/// `roundFaces` of `trace.hlsl`.
fn round_faces(c: f32, s2: f32) -> f32 {
    let s2 = s2.clamp(1e-4, 0.9999);
    if c > 0.0 && c * c > s2 {
        return c.min(1.0);
    }
    let sine = (1.0 - c * c).max(1e-6).sqrt();
    let x = (1.0 / s2 - 1.0).sqrt();
    let y = (-x * c / sine).clamp(-1.0, 1.0);
    let k = sine * (1.0 - y * y).max(0.0).sqrt();
    let e = (c * y.acos() - x * k) * s2 + (k / x.max(1e-4)).atan();
    e.max(0.0) * std::f32::consts::FRAC_1_PI / s2
}

/// The same by adding up the ball as it stands over the surface: the mean cosine over the patch of the sky it covers, seen as a flat disc.
fn summed(c: f32, s2: f32) -> f32 {
    let (edge, sine) = ((1.0 - s2).sqrt(), (1.0 - c * c).max(0.0).sqrt());
    let (rings, turns) = (400, 720);
    let mut sum = 0f64;
    for i in 0..rings {
        let along = edge + (1.0 - edge) * (i as f32 + 0.5) / rings as f32;
        let across = (1.0 - along * along).sqrt();
        for j in 0..turns {
            let a = (j as f32 + 0.5) / turns as f32 * std::f32::consts::TAU;
            sum += f64::from((c * along + sine * across * a.cos()).max(0.0));
        }
    }
    // (Solid angle of the patch, over pi times the share it covers.)
    (sum / f64::from(rings * turns)) as f32 * 2.0 * (1.0 - edge) / s2
}

#[test]
fn a_ball_lights_what_is_turned_away_from_its_middle() {
    for s2 in [0.01f32, 0.1, 0.3, 0.7, 0.95] {
        for i in -20..=20 {
            let c = i as f32 / 20.0;
            let (ours, right) = (round_faces(c, s2), summed(c, s2));
            assert!((ours - right).abs() < 0.01, "cosine {c}, share {s2}: {ours} for {right}");
        }
        // No step where the ball begins to dip below the horizon, and none of it once all has.
        let edge = s2.sqrt();
        assert!((round_faces(edge + 1e-4, s2) - round_faces(edge - 1e-4, s2)).abs() < 2e-3, "{s2}");
        assert!(round_faces(-edge - 0.02, s2) < 1e-3 && round_faces(0.0, s2) > 0.0, "{s2}");
    }
    // Far off it is a point: the plain cosine, so the highlight is divided by what it was multiplied with.
    for c in [0.05f32, 0.5, 1.0] {
        assert_eq!(round_faces(c, 1e-6), c);
    }
    // At the two ends of what it is asked for it stays a number.
    for c in [-1.0f32, -0.5, 0.0, 0.5, 1.0] {
        for s2 in [0.0f32, 1.0, 1e8] {
            assert!((0.0..=1.0).contains(&round_faces(c, s2)), "{c} {s2}");
        }
    }
    says(TRACE, "float e = (c * acos(y) - x * k) * s2 + atan(k / max(x, 1e-4));");
    says(TRACE, "return max(e, 0.0) * INV_PI / s2;");
}

/// `leafStamp` and `leafFresh` of `shared.hlsli`.
fn stamp(tick: u32) -> u32 {
    if tick & 0xffff == 0 { 0xffff } else { tick & 0xffff }
}
fn fresh(stamp: u32, tick: u32) -> bool {
    stamp != 0 && tick.wrapping_sub(stamp) & 0xffff < 4
}

/// Both halves of a tile's word of leaves, over the turn of their 16 bits too: each tells of its own frames, and for as long as the whole word did.
#[test]
fn a_tile_remembers_its_leaves_in_two_halves() {
    for start in [1u32, 2, 77, 0xfffd, 0xfffe, 0xffff, 0x1_0000, 0x1_0001, u32::MAX - 1, u32::MAX, 0] {
        for age in 0..8u32 {
            let now = start.wrapping_add(age);
            // (The one frame whose own number there is none for counts as the one before it.)
            assert_eq!(fresh(stamp(start), now), age < if start & 0xffff == 0 { 3 } else { 4 }, "{start:#x} after {age}");
        }
        let by_stencil = (0xabcd_0000 | 0x1234) & 0xffff_0000 | stamp(start);
        let by_matter = by_stencil & 0xffff | stamp(start.wrapping_sub(1)) << 16;
        assert_eq!((by_stencil >> 16, by_matter & 0xffff), (0xabcd, stamp(start)));
        assert!(fresh(by_matter & 0xffff, start) && fresh(by_matter >> 16, start));
    }
    assert!((0..0x2_0000).step_by(7).all(|tick| !fresh(0, tick)), "a tile that was never told has none");
    says(SHARED, "uint leafStamp(uint tick) { uint t = tick & 0xffffu; return t ? t : 0xffffu; }");
    says(SHARED, "return stamp != 0u && ((tick - stamp) & 0xffffu) < 4u;");
    // Who writes one half leaves the other.
    for (name, keeps) in [("gather.hlsl", "0xffff0000u) | leafStamp(world.Load(0))"), ("instead.hlsl", "0xffff0000u) | leafStamp(tick)"), ("matter.hlsl", "0xffffu) | leafStamp(world.Load(0)) << 16")] {
        let source = SOURCES.into_iter().find(|s| s.0 == name).unwrap();
        says(source, keeps);
        assert_eq!(code(source).matches("OFF_LEAF").count(), 1, "{name}");
    }
}

/// The first word of a lamp at `OFF_CLIP`: what it is asked for has bits of its own, and the share that bounces stays whole above them.
#[test]
fn the_marks_of_a_lamp_do_not_meet() {
    let (plain, outdoors) = (defined("LAMP_PLAIN"), defined("LAMP_OUTDOORS"));
    let marks = [255u32, 256, 512, 1024, 2048, plain, outdoors];
    assert_eq!(marks.iter().fold(0u32, |all, m| if all & m == 0 { all | m } else { panic!("{m} twice") }), 0x3fff);
    says(SOURCES[8], "((w24 & 0x200000u) ? LAMP_OUTDOORS : 0u) | (f32tof16(min(bounce, 1000.0)) << 16)");
    // The last word at `OFF_BEAM`: how much goes through what is thin below, where the title's rays end above it.
    let word = |sends: u32, ends: u32| sends & 255 | (ends & 0xffff) << 8;
    for (sends, ends) in [(0, 0), (255, 0x3599), (17, 0xffff)] {
        assert_eq!((word(sends, ends) & 255, word(sends, ends) >> 8 & 0xffff), (sends, ends));
    }
    says(SOURCES[8], "((lightWord(at + 60) >> 16) & 255u) | (lightWord(at + 104) & 65535u) << 8)");
    says(TRACE, "f16tof32((world.Load(OFF_BEAM + i * 32u + 28u) >> 8) & 65535u)");
    // Nobody reads that word but through these two.
    let readers: usize = SOURCES.iter().map(|s| code(*s).matches("32u + 28u").count()).sum();
    assert_eq!(readers, 2);
}

/// How far a ray of the water's went lies in fifteen bits below a mark. One that met nothing is told from all that met something, and without the bit from none.
#[test]
fn water_knows_which_of_its_rays_met_nothing() {
    // (`f16tof32` for what is neither nought nor endless.)
    let far = |bits: u32| (1.0 + (bits & 0x3ff) as f32 / 1024.0) * 2f32.powi((bits >> 10 & 31) as i32 - 15);
    let (nothing, without, nought) = (0x70e2u32, 0x6ce2u32, 9000.0);
    assert_eq!((far(nothing), far(without)), (10000.0, 5000.0));
    for mark in [0, 0x8000] {
        assert!(far((nothing | mark) & 0x7fff) >= nought && far((without | mark) & 0x7fff) < nought);
    }
    assert!(PROFILES.iter().all(|p| p.reach < far(without)));
    let of = |name| SOURCES.into_iter().find(|s| s.0 == name).unwrap();
    says(of("path.hlsl"), "away = 10000.0; face = -d;");
    says(of("glass.hlsl"), "#define LIT 0x8000u");
    says(of("glass.hlsl"), "away = min(away, FIX(FIX_SHORE) ? 65000.0 : 5000.0);");
    says(of("pane.hlsl"), "#define MET_NOTHING 9000.0");
    says(of("pane.hlsl"), "raw.x == 0xffffffffu ? 0.0 : f16tof32(raw.y & 0x7fffu);");
}

/// The sun's rays ask whose frame the records are of before they go by them, as the other passes do.
#[test]
fn the_sun_goes_by_records_of_now() {
    says(TRACE, "if (FIX(FIX_HOLES) && (fresh.x == 0u || gTick - world.Load(OFF_SILH + 16u) > 1u)) fresh = world.Load2(32);");
    // (Who names them says when, at that very place.)
    let sun = SOURCES.into_iter().find(|s| s.0 == "sun.hlsl").unwrap();
    assert_eq!(defined("OFF_SILH") + 16, 9808);
    says(sun, "world.Store(9808, world.Load(0));");
}
