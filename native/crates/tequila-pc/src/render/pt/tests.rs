// Adapted from larp-more-better v0.9.0, GPL-3.0-or-later
use super::{Lane, camera::*, config::*, gpu};
use std::{
    ffi::OsStr,
    path::PathBuf,
    time::{Duration, SystemTime},
};
use windows::Win32::Graphics::Dxgi::Common::*;
fn no_env(_: &str) -> Option<String> {
    None
}

struct Settings(PathBuf);

impl Settings {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("pt-lite-{}-{name}.ini", std::process::id()));
        let _ = std::fs::remove_file(&path);
        Self(path)
    }

    fn write(&self, text: &str, at: u64) {
        std::fs::write(&self.0, text).unwrap();
        let file = std::fs::File::options().write(true).open(&self.0).unwrap();
        file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + at))
            .unwrap();
    }
}

impl Drop for Settings {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[test]
fn only_an_exact_one_opts_in() {
    let on = |value: Option<&str>| opted_in(value.map(OsStr::new));
    assert!(on(Some("1")));
    for off in [
        None,
        Some(""),
        Some("0"),
        Some("true"),
        Some("on"),
        Some(" 1"),
        Some("1 "),
        Some("01"),
    ] {
        assert!(!on(off), "{off:?}");
    }
}

#[test]
fn an_unknown_word_leaves_the_choice_to_the_settings_file() {
    let says = |value: &str| overrides(OsStr::new(value));
    for counts in ["1", "0", "off", " no ", "FALSE"] {
        assert!(says(counts), "{counts}");
    }
    for ignored in ["", "full", "lite", "on", "true", "2"] {
        assert!(!says(ignored), "{ignored}");
    }
}

#[test]
fn steady_rays_have_a_way_back() {
    for off in ["0", "off", " 0 "] {
        assert_eq!(steady_flag(Some(off)), 0);
    }
    for on in [None, Some(""), Some("1")] {
        assert_eq!(steady_flag(on), STEADY_SAMPLES);
    }
    // Not one of the flags the passes know already, nor the history of the half-size occlusion.
    let taken = AO_SR_HISTORY | (15 << AO_HISTORY_SHIFT) | ((SUN_CLOUDS_BOUND << 1) - 1);
    assert_eq!(STEADY_SAMPLES & taken, 0);
}

#[test]
fn a_file_sets_every_parameter() {
    let text = "\u{feff}# showcase\n[pt]\nmode = \"Sweep\"\nENABLE_SUN = on\nsun_clouds = off\nplant_shadows = off\nsun_spp=9 ; note\nsun_radius_deg = 1.5\n\
                sun_override = zero\nenable_gi = 0\ngi_spp = 2\ngi_radius = 8\ngi_strength = 0.25\n\
                gi_override = ONE\ncontact_mask = 0x58\ngi_bounce_strength = 1.25\ngi_bounce_albedo = 0.5\n\
                gi_bounce_radius = 5\nbounce_sun = off\n\
                enable_guide_fill = no\nguide_roughness = 0.5\nsplit_x = 0.125\n\
                rtao_radius = 1.6\nrtao_strength = 0.75\nao_receiver_begin = 50\nao_receiver_end = 80\n";
    assert_eq!(
        Params::default().with_file(text),
        Ok(Params {
            mode: Mode::Sweep,
            enable_sun: true,
            sun_clouds: false,
            plant_shadows: false,
            sun_spp: 9,
            sun_radius_deg: 1.5,
            sun_override: Override::Zero,
            enable_gi: false,
            gi_spp: 2,
            gi_radius: 8.0,
            gi_strength: 0.25,
            gi_override: Override::One,
            contact_mask: 0x58,
            gi_bounce_strength: 1.25,
            gi_bounce_albedo: 0.5,
            gi_bounce_radius: 5.0,
            bounce_sun: false,
            enable_guide_fill: false,
            guide_roughness: 0.5,
            split_x: 0.125,
            rtao_radius: 1.6,
            rtao_strength: 0.75,
            ao_receiver_begin: 50.0,
            ao_receiver_end: 80.0,
        })
    );
}

#[test]
fn the_defaults_are_the_shipped_settings() {
    assert_eq!(
        Params::default(),
        Params {
            mode: Mode::Final,
            enable_sun: false,
            sun_clouds: true,
            plant_shadows: true,
            sun_spp: 2,
            sun_radius_deg: 0.27,
            sun_override: Override::None,
            enable_gi: true,
            gi_spp: 2,
            gi_radius: 1.75,
            gi_strength: 0.42,
            gi_override: Override::None,
            contact_mask: 0xDA,
            gi_bounce_strength: 0.0,
            gi_bounce_albedo: 0.3,
            gi_bounce_radius: 8.0,
            bounce_sun: true,
            enable_guide_fill: true,
            guide_roughness: 0.25,
            split_x: 0.5,
            rtao_radius: 1.5,
            rtao_strength: 0.70,
            ao_receiver_begin: 60.0,
            ao_receiver_end: 90.0,
        }
    );
}

#[test]
fn every_number_is_clamped_to_its_range() {
    let ranges: [(&str, fn(&Params) -> f32, f32, f32); 14] = [
        ("sun_spp", |p| p.sun_spp as f32, 1.0, 16.0),
        ("sun_radius_deg", |p| p.sun_radius_deg, 0.05, 3.0),
        ("gi_spp", |p| p.gi_spp as f32, 1.0, 8.0),
        ("gi_radius", |p| p.gi_radius, 0.25, 12.0),
        ("gi_strength", |p| p.gi_strength, 0.0, 1.0),
        ("gi_bounce_strength", |p| p.gi_bounce_strength, 0.0, 4.0),
        ("gi_bounce_albedo", |p| p.gi_bounce_albedo, 0.0, 1.0),
        ("gi_bounce_radius", |p| p.gi_bounce_radius, 0.5, 32.0),
        ("guide_roughness", |p| p.guide_roughness, 0.0, 1.0),
        ("split_x", |p| p.split_x, 0.0, 1.0),
        ("rtao_radius", |p| p.rtao_radius, 0.25, 12.0),
        ("rtao_strength", |p| p.rtao_strength, 0.0, 1.0),
        ("ao_receiver_begin", |p| p.ao_receiver_begin, 0.0, 4096.0),
        ("ao_receiver_end", |p| p.ao_receiver_end, 1.0, 4096.0),
    ];
    for (key, read, least, most) in ranges {
        let set = |value: &str| Params::default().with_file(&format!("{key} = {value}")).unwrap();
        assert_eq!(read(&set("0")), least, "{key}");
        assert_eq!(read(&set("10000")), most, "{key}");
    }
}

#[test]
fn values_that_are_not_usable_are_refused() {
    for text in [
        "contact_mask = 0",
        "contact_mask = 0x100",
        "contact_mask = 0xzz",
        "gi_strength = nan",
        "gi_radius = inf",
        "sun_spp = -1",
        "gi_spp = 1.5",
        "mode = best",
        "enable_gi = 2",
        "sun_override = half",
        "x = 1",
        "mode",
    ] {
        assert!(Params::default().with_file(text).is_err(), "{text}");
    }
}

#[test]
fn every_named_environment_value_reaches_its_parameter() {
    let env = |name: &str| {
        let value = match name {
            "LARP_PT_MODE" => "split",
            "LARP_PT_SUN_SPP" => "3",
            "LARP_PT_GI_SPP" => "5",
            "LARP_PT_SUN_RADIUS" => "0.5",
            "LARP_PT_ENABLE_SUN" => "1",
            "LARP_PT_SUN_CLOUDS" => "0",
            "LARP_PT_PLANT_SHADOWS" => "0",
            "LARP_PT_GI_BOUNCE_STRENGTH" => "0.75",
            "LARP_PT_GI_BOUNCE_ALBEDO" => "0.125",
            "LARP_PT_GI_BOUNCE_RADIUS" => "6",
            "LARP_PT_BOUNCE_SUN" => "0",
            "LARP_PT_GUIDE_ROUGHNESS" => "0.5",
            "LARP_PT_GI_STRENGTH" => "0.5",
            "LARP_PT_CONTACT_MASK" => "88",
            _ => return None,
        };
        Some(value.to_owned())
    };
    let expected = Params {
        mode: Mode::Split,
        sun_spp: 3,
        gi_spp: 5,
        sun_radius_deg: 0.5,
        enable_sun: true,
        sun_clouds: false,
        plant_shadows: false,
        gi_strength: 0.5,
        contact_mask: 0x58,
        gi_bounce_strength: 0.75,
        gi_bounce_albedo: 0.125,
        gi_bounce_radius: 6.0,
        bounce_sun: false,
        guide_roughness: 0.5,
        ..Params::default()
    };
    assert_eq!(Params::default().with_env(env), expected);
}

#[test]
fn the_file_wins_over_the_environment_at_boot_and_after_every_edit() {
    let settings = Settings::new("boot");
    settings.write("mode = split\ngi_radius = 2\nenable_sun = 0", 0);
    let env = |name: &str| match name {
        "LARP_PT_MODE" => Some("sweep".to_owned()),
        "LARP_PT_ENABLE_SUN" => Some("1".to_owned()),
        "LARP_PT_SUN_SPP" => Some("99".to_owned()),
        "LARP_PT_GI_STRENGTH" => Some("strong".to_owned()),
        _ => None,
    };
    let environment = Params {
        mode: Mode::Sweep,
        enable_sun: true,
        sun_spp: 16,
        ..Params::default()
    };
    let mut watched = Watched::boot(Some(settings.0.clone()), env, 0);
    let booted = Params {
        mode: Mode::Split,
        gi_radius: 2.0,
        enable_sun: false,
        ..environment
    };
    assert_eq!(watched.poll(0, ProfileMode::Lite), booted);
    settings.write("sun_spp = 3", 10);
    assert_eq!(watched.poll(POLL_FRAMES - 1, ProfileMode::Lite), booted);
    assert_eq!(
        watched.poll(POLL_FRAMES, ProfileMode::Lite),
        Params {
            sun_spp: 3,
            ..environment
        }
    );
    settings.write("", 20);
    assert_eq!(watched.poll(2 * POLL_FRAMES, ProfileMode::Lite), environment);
}

#[test]
fn an_edit_is_seen_only_at_the_next_poll_and_bad_or_missing_files_keep_the_last_settings() {
    let settings = Settings::new("reload");
    let mut watched = Watched::boot(Some(settings.0.clone()), no_env, 100);
    assert_eq!(watched.poll(100, ProfileMode::Lite), Params::default());

    settings.write("gi_strength = 1", 0);
    assert_eq!(
        watched.poll(100 + POLL_FRAMES - 1, ProfileMode::Lite),
        Params::default()
    );
    let first = Params {
        gi_strength: 1.0,
        ..Params::default()
    };
    assert_eq!(watched.poll(100 + POLL_FRAMES, ProfileMode::Lite), first);

    settings.write("gi_strength = lots", 1);
    assert_eq!(watched.poll(200, ProfileMode::Lite), first);
    std::fs::remove_file(&settings.0).unwrap();
    assert_eq!(watched.poll(300, ProfileMode::Lite), first);

    settings.write("gi_strength = 0.5\ngi_bounce_strength = 1", 2);
    assert_eq!(
        watched.poll(500, ProfileMode::Lite),
        Params {
            gi_strength: 0.5,
            gi_bounce_strength: 1.0,
            ..Params::default()
        }
    );
    settings.write("gi_strength = 0.5", 3);
    assert_eq!(
        watched.poll(600, ProfileMode::Lite),
        Params {
            gi_strength: 0.5,
            ..Params::default()
        }
    );
}

#[test]
fn an_explicit_lever_outranks_the_profile_in_both_modes() {
    let settings = Settings::new("levers");
    let env = |name: &str| match name {
        "LARP_PT_ENABLE_SUN" => Some("0".to_owned()),
        "LARP_PT_GI_SPP" => Some("7".to_owned()),
        _ => None,
    };
    let mut watched = Watched::boot(Some(settings.0.clone()), env, 0);
    let full = watched.poll(0, ProfileMode::Full);
    assert!(!full.enable_sun, "the environment turned the sun lane off");
    assert_eq!(full.gi_bounce_strength, 0.75, "the profile fills in what nothing named");
    assert_eq!(full.gi_spp, 7);
    let lite = watched.poll(0, ProfileMode::Lite);
    assert!(!lite.enable_sun);
    assert_eq!(lite.gi_bounce_strength, 0.0);

    settings.write("gi_bounce_strength = 1.5\nenable_guide_fill = 0", 0);
    for mode in [ProfileMode::Lite, ProfileMode::Full] {
        let now = watched.poll(POLL_FRAMES * (1 + mode as u64), mode);
        assert_eq!(now.gi_bounce_strength, 1.5, "{mode:?}");
        assert!(!now.enable_guide_fill && now.enable_gi, "{mode:?}");
    }
    let off = watched.poll(POLL_FRAMES * 4, ProfileMode::Off);
    assert!(!off.enable_gi && !off.enable_sun && !off.enable_guide_fill && !off.bounces());
}

#[test]
fn the_divider_is_off_in_final_follows_the_split_and_sweeps_inside_the_picture() {
    let split = Params {
        mode: Mode::Split,
        split_x: 0.25,
        ..Params::default()
    };
    assert_eq!(
        Params {
            mode: Mode::Final,
            ..split
        }
        .divider(3.0, 1920),
        0.0
    );
    assert_eq!(split.divider(0.0, 1920), 480.0);
    assert_eq!(split.divider(7.0, 1920), 480.0);
    let sweep = Params {
        mode: Mode::Sweep,
        ..split
    };
    let at: Vec<f32> = (0..1100).map(|i| sweep.divider(i as f32 * 0.01, 1000)).collect();
    assert_eq!(at[0], 500.0);
    let (least, most) = at.iter().fold((f32::MAX, f32::MIN), |(l, m), &v| (l.min(v), m.max(v)));
    assert!(
        (least - 50.0).abs() < 0.1 && (most - 950.0).abs() < 0.1,
        "{least} {most}"
    );
}
#[derive(Clone, Copy)]
struct TestCamera {
    axes: [[f64; 3]; 3],
    eye: [f64; 3],
    planes: [f32; 2],
    fov_degrees: f64,
    aspect: f64,
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

fn unit(v: [f64; 3]) -> [f64; 3] {
    v.map(|x| x / dot(v, v).sqrt())
}

impl TestCamera {
    fn looking(forward: [f64; 3], planes: [f32; 2], fov_degrees: f64, aspect: f64) -> Self {
        let forward = unit(forward);
        let right = unit(cross(forward, [0.0, 0.0, 1.0]));
        Self {
            axes: [right, cross(right, forward), forward],
            eye: [0.0; 3],
            planes,
            fov_degrees,
            aspect,
        }
    }

    fn scales(&self) -> [f64; 3] {
        let up = (self.fov_degrees.to_radians() * 0.5).tan();
        [up * self.aspect, up, 1.0]
    }

    fn depth_of(&self, distance: f64) -> f64 {
        let [near, far] = self.planes.map(f64::from);
        near * (far / distance - 1.0) / (far - near)
    }

    fn matrices(&self) -> Matrices {
        let mut to_view = [[0.0; 4]; 4];
        for (c, axis) in self.axes.iter().enumerate() {
            for r in 0..3 {
                to_view[r][c] = axis[r];
            }
            to_view[3][c] = -dot(self.eye, *axis);
        }
        to_view[3][3] = 1.0;
        let [near, far] = self.planes.map(f64::from);
        let [across, up, _] = self.scales().map(f64::recip);
        let to_clip = [
            [across, 0.0, 0.0, 0.0],
            [0.0, up, 0.0, 0.0],
            [0.0, 0.0, -near / (far - near), 1.0],
            [0.0, 0.0, near * far / (far - near), 0.0],
        ];
        [to_view, to_clip].map(|m| m.map(|row| row.map(|v| v as f32)))
    }

    fn project(&self, world: [f64; 3]) -> ([f64; 2], f64) {
        let from_eye = [0, 1, 2].map(|i| world[i] - self.eye[i]);
        let [x, y, z] = self.axes.map(|axis| dot(from_eye, axis));
        let [across, up, _] = self.scales();
        (
            [(x / (z * across) + 1.0) * 0.5, (1.0 - y / (z * up)) * 0.5],
            self.depth_of(z),
        )
    }

    fn title_view(&self, size: [u32; 2]) -> [u8; TITLE_VIEW_BYTES] {
        let mut bytes = [0u8; TITLE_VIEW_BYTES];
        let mut put = |at: usize, value: f64| bytes[at..at + 4].copy_from_slice(&(value as f32).to_le_bytes());
        for (row, (axis, scale)) in self.axes.iter().zip(self.scales()).enumerate() {
            for (i, v) in axis.iter().enumerate() {
                put(0x10 + row * 4 + i * 0x0c, v * scale);
            }
        }
        put(0x34, f64::from(self.planes[0]));
        put(0x38, f64::from(self.planes[1]));
        put(0x4c, f64::from(size[0]).recip());
        put(0x50, f64::from(size[1]).recip());
        bytes
    }

    fn title_lens(&self, size: [u32; 2]) -> Lens {
        Lens::of_title(&self.title_view(size)).expect("usable constants")
    }
}

fn turned_camera(yaw: f64, pitch: f64, eye: [f64; 3]) -> TestCamera {
    let ((sy, cy), (sp, cp)) = (yaw.sin_cos(), pitch.sin_cos());
    TestCamera {
        eye,
        ..TestCamera::looking([-sy * cp, cy * cp, sp], [0.1, 8000.0], 55.0, 1.5)
    }
}

const RENDER: [u32; 2] = [1536, 1024];

fn frame<'a>(lane: Lane, lens: Lens, size: [u32; 2], params: &'a Params) -> Frame<'a> {
    Frame {
        lane,
        lens,
        size,
        to_sun: [0.0, -1.0, 0.0],
        sun_color: [0.0; 3],
        bound: 0,
        index: 77,
        seconds: 0.0,
        params,
        shifts: Shifts::default(),
        near_radius: 150.0,
        eye: None,
        standalone: None,
    }
}

struct Shader([u32; WORDS]);

impl Shader {
    fn f(&self, at: usize) -> f64 {
        f64::from(f32::from_bits(self.0[at]))
    }

    fn position(&self, pixel: [f64; 2], depth: f64) -> [f64; 3] {
        let uv = [0, 1].map(|i| (pixel[i] - self.f(14 + i)) * self.f(12 + i));
        let z = self.f(3) / (self.f(7) * depth + self.f(11));
        [0, 1, 2].map(|i| z * (self.f(i) * (2.0 * uv[0] - 1.0) + self.f(4 + i) * (1.0 - 2.0 * uv[1]) + self.f(8 + i)))
    }
}

#[test]
fn both_lenses_rebuild_the_positions_the_camera_projected() {
    let camera = turned_camera(0.6, -0.2, [1500.25, -820.5, 31.75]);
    let jitter = [0.375, -0.25];
    let title = camera.title_lens(RENDER);
    let upscale = Lens::of_matrices(&camera.matrices(), RENDER, jitter, true).expect("a camera");
    let (eye, axes) = (camera.eye, camera.axes);
    let params = Params::default();
    for (lens, jitter) in [(title, [0.0; 2]), (upscale, jitter)] {
        assert_eq!(lens.width(), RENDER[0]);
        let shader = Shader(frame(Lane::Sun, lens, RENDER, &params).words());
        for distance in [2.0, 25.0, 400.0] {
            for (x, y) in [(0.0, 0.0), (-0.3, 0.2), (0.35, -0.25)] {
                let world: [f64; 3] =
                    [0, 1, 2].map(|i| eye[i] + distance * (axes[2][i] + x * axes[0][i] + y * axes[1][i]));
                let (uv, depth) = camera.project(world);
                let pixel = [0, 1].map(|i| uv[i] * f64::from(RENDER[i]) + f64::from(jitter[i]));
                let position = shader.position(pixel, depth);
                for i in 0..3 {
                    assert!(
                        (position[i] - (world[i] - eye[i])).abs() < 2e-4 * distance,
                        "{position:?} {world:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn title_constants_that_are_not_a_camera_are_refused() {
    let camera = turned_camera(0.6, -0.2, [0.0; 3]);
    let good = camera.title_view(RENDER);
    assert!(Lens::of_title(&good).is_some());
    assert!(Lens::of_title(&[0; TITLE_VIEW_BYTES]).is_none());
    for (at, value) in [
        (0x10, f32::NAN),
        (0x34, 0.0),
        (0x34, -0.1),
        (0x38, camera.planes[0]),
        (0x4c, 0.0),
        (0x50, 1.0),
    ] {
        let mut bad = good;
        bad[at..at + 4].copy_from_slice(&value.to_le_bytes());
        assert!(Lens::of_title(&bad).is_none(), "{at:#x} {value}");
    }
}

#[test]
fn packed_words_carry_the_frame_settings_at_the_shader_offsets() {
    let camera = turned_camera(0.0, 0.0, [0.0; 3]);
    let lens = Lens::of_matrices(&camera.matrices(), RENDER, [0.25, 0.5], true).expect("a camera");
    let shifts = Shifts {
        constants: 16,
        harmonics: 28,
        exposure: 672,
        sun_light: 48,
        sun_scale: 80,
        sun_clouds: 112,
    };
    let params = Params {
        mode: Mode::Split,
        sun_override: Override::One,
        gi_override: Override::Zero,
        gi_bounce_strength: 1.5,
        ..Params::default()
    };
    for (lane, spp) in [(Lane::Sun, 2), (Lane::Indirect, 2), (Lane::Guide, 1)] {
        for bound in [0, FAR_BOUND, STOCK_HITS | IC_BOUND | ALBEDO_BOUND | BOUNCE_SUN] {
            let words = Frame {
                bound,
                shifts,
                sun_color: [1.5, 2.5, 3.5],
                ..frame(lane, lens, RENDER, &params)
            }
            .words();
            let floats = |at: std::ops::Range<usize>| words[at].iter().map(|&w| f32::from_bits(w)).collect::<Vec<_>>();
            assert_eq!(floats(12..16), [1.0 / 1536.0, 1.0 / 1024.0, 0.25, 0.5]);
            assert_eq!(floats(16..20), [0.0, -1.0, 0.0, cone_height(0.27)]);
            assert_eq!(&words[20..25], &[1536, 1024, 77, DEPTH_INVERTED | bound, spp]);
            assert_eq!(floats(25..28), [768.0, 1.75, 0.42]);
            assert_eq!(&words[28..30], &[2, 1]);
            assert_eq!(floats(30..32), [0.25, 1.5]);
            assert_eq!(&words[32..35], &[16, 28, 672]);
            assert_eq!(floats(35..40), [0.3, 1.5, 2.5, 3.5, 8.0]);
            assert_eq!(
                &words[40..48],
                &[48, 80, 112, 0, 130.0f32.to_bits(), 150.0f32.to_bits(), 0, 0]
            );
            assert_eq!(&words[48..], &[0; WORDS - 48]);
        }
    }
}

#[test]
fn the_cone_height_keeps_the_precision_of_a_small_sun() {
    for degrees in [0.05f32, 0.27, 3.0] {
        let exact = 1.0 - f64::from(degrees).to_radians().cos();
        assert!(
            (f64::from(cone_height(degrees)) / exact - 1.0).abs() < 1e-6,
            "{degrees}"
        );
    }
}

#[test]
fn unknown_guide_formats_get_no_view() {
    assert_eq!(
        gpu::guide_view(DXGI_FORMAT_R16G16B16A16_FLOAT),
        Some(DXGI_FORMAT_R16G16B16A16_FLOAT)
    );
    assert_eq!(gpu::guide_view(DXGI_FORMAT_R16_FLOAT), Some(DXGI_FORMAT_R16_FLOAT));
    assert_eq!(gpu::guide_view(DXGI_FORMAT_R8G8B8A8_TYPELESS), None);
    assert_eq!(gpu::guide_view(DXGI_FORMAT_UNKNOWN), None);
}

#[test]
fn title_camera_inverts_back_axis_and_accepts_both_plane_orders() {
    let mut camera = super::Camera {
        matrix: std::array::from_fn(|i| std::array::from_fn(|j| f32::from(i == j))),
        near: 0.1,
        far: 1000.0,
        fov_degrees: 90.0,
        aspect: 2.0,
    };
    let lens = camera.lens([1280, 640], [0.5, -0.25]).unwrap();
    assert_eq!(lens.rays[2], [0.0, 0.0, -1.0]);
    assert!((lens.rays[0][0] - 2.0).abs() < 1e-5);
    std::mem::swap(&mut camera.near, &mut camera.far);
    assert_eq!(camera.lens([1280, 640], [0.5, -0.25]), Some(lens));
    assert!(camera.lens([1280, 640], [f32::NAN, 0.0]).is_none());
    camera.matrix[1] = camera.matrix[0];
    assert!(camera.lens([1280, 640], [0.0; 2]).is_none());
}

#[test]
fn no_profile_does_not_install_or_record_tracing() {
    assert_eq!(ProfileMode::default(), ProfileMode::Off);
    assert!(!super::is_installed());
    assert!(!super::is_active());
    assert!(!super::owns_indirect());
    assert!(!super::rtao_running());
    assert!(!super::wants_targets());
    assert!(!super::wants_lighting());
    assert_eq!(super::lighting_enabled(123), [false, false]);
    assert!(!super::bindless_hit_scene_needed());
    assert!(!super::sun::needed());
    assert!(super::guide_scene(0).is_none());
}

#[test]
fn only_a_zero_turns_the_pass_recording_optimizations_off() {
    use super::switches::gpu_opt_asked;
    assert!(!gpu_opt_asked(Some("0")) && !gpu_opt_asked(Some(" 0 ")));
    for on in [None, Some(""), Some("1")] {
        assert!(gpu_opt_asked(on), "{on:?}");
    }
}
