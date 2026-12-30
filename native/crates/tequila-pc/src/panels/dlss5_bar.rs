//! Modern square bottom-right Pro card for live DLSS 5, Color, Iconic Look Presets,
//! Smart Target FPS (`Adaptive NR`), Auto Day/Sunset/Night, A/B Compare (`Space`),
//! and 3 persistent Profile Slots (`S`).
//! Every control updates live with zero restart, and `F10` stays completely untouched.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::{Mutex, Once};
use std::thread;
use std::time::{Duration, Instant};

use larp_game::settings::SETTINGS;
use tequila_overlay::overlay::{self, Band, Panel, Row, Span, Tone};

use crate::render::frames;
use crate::settings;

const VK_TAB: usize = 0x09;
const VK_RETURN: usize = 0x0D;
const VK_ESCAPE: usize = 0x1B;
const VK_SPACE: usize = 0x20;
const VK_LEFT: usize = 0x25;
const VK_UP: usize = 0x26;
const VK_RIGHT: usize = 0x27;
const VK_DOWN: usize = 0x28;
const VK_S: usize = 0x53;
const VK_Q: usize = 0x51;
const VK_E: usize = 0x45;
#[allow(dead_code)]
pub(super) const VK_F2: usize = 0x71;

/// 1-click live visual presets combining DLSS 5 + Color Grading (including iconic game LUTs).
struct LookPreset {
    name: &'static str,
    values: &'static [(&'static str, &'static str)],
}

const LOOK_PRESETS: [LookPreset; 9] = [
    LookPreset { name: "Custom", values: &[] },
    LookPreset {
        name: "Clean Day",
        values: &[
            ("neural_rendering", "on"),
            ("nr_style", "natural"),
            ("nr_auto_mask", "on"),
            ("nr_intensity", "85%"),
            ("nr_structure", "60%"),
            ("nr_tone", "0%"),
            ("nr_skin", "auto"),
            ("yellow_filter", "20%"),
            ("upscaler_sharpener", "rcas"),
        ],
    },
    LookPreset {
        name: "Miami Sunset",
        values: &[
            ("neural_rendering", "on"),
            ("nr_style", "cinematic"),
            ("nr_auto_mask", "on"),
            ("nr_intensity", "90%"),
            ("nr_structure", "60%"),
            ("nr_tone", "20%"),
            ("nr_skin", "auto"),
            ("yellow_filter", "60%"),
            ("upscaler_sharpener", "rcas"),
        ],
    },
    LookPreset {
        name: "Night Neon",
        values: &[
            ("neural_rendering", "on"),
            ("nr_style", "cinematic"),
            ("nr_auto_mask", "on"),
            ("nr_intensity", "100%"),
            ("nr_structure", "70%"),
            ("nr_tone", "30%"),
            ("nr_skin", "auto"),
            ("yellow_filter", "0%"),
            ("upscaler_sharpener", "cas"),
        ],
    },
    LookPreset {
        name: "Natural Max",
        values: &[
            ("neural_rendering", "on"),
            ("nr_style", "natural"),
            ("nr_auto_mask", "on"),
            ("nr_intensity", "100%"),
            ("nr_structure", "80%"),
            ("nr_tone", "10%"),
            ("nr_skin", "40%"),
            ("yellow_filter", "40%"),
            ("upscaler_sharpener", "rcas"),
        ],
    },
    // --- Option 2: Iconic game-inspired looks ---
    LookPreset {
        name: "RDR2 Golden Hour",
        values: &[
            ("neural_rendering", "on"),
            ("nr_style", "cinematic"),
            ("nr_auto_mask", "on"),
            ("nr_intensity", "90%"),
            ("nr_structure", "65%"),
            ("nr_tone", "25%"),
            ("nr_skin", "30%"),
            ("yellow_filter", "75%"),
            ("upscaler_sharpener", "rcas"),
            ("gamma", "18"),
        ],
    },
    LookPreset {
        name: "Cyberpunk Neon",
        values: &[
            ("neural_rendering", "on"),
            ("nr_style", "cinematic"),
            ("nr_auto_mask", "on"),
            ("nr_intensity", "100%"),
            ("nr_structure", "80%"),
            ("nr_tone", "40%"),
            ("nr_skin", "auto"),
            ("yellow_filter", "0%"),
            ("upscaler_sharpener", "cas"),
            ("gamma", "16"),
        ],
    },
    LookPreset {
        name: "Vice City Retro",
        values: &[
            ("neural_rendering", "on"),
            ("nr_style", "standard"),
            ("nr_auto_mask", "on"),
            ("nr_intensity", "95%"),
            ("nr_structure", "55%"),
            ("nr_tone", "30%"),
            ("nr_skin", "auto"),
            ("yellow_filter", "50%"),
            ("upscaler_sharpener", "rcas"),
            ("gamma", "20"),
        ],
    },
    LookPreset {
        name: "True Natural",
        values: &[
            ("neural_rendering", "on"),
            ("nr_style", "natural"),
            ("nr_auto_mask", "on"),
            ("nr_intensity", "75%"),
            ("nr_structure", "50%"),
            ("nr_tone", "0%"),
            ("nr_skin", "auto"),
            ("yellow_filter", "0%"),
            ("upscaler_sharpener", "rcas"),
            ("gamma", "15"),
        ],
    },
];

/// Option 5: Smart Target FPS options (real rendered FPS, `0` = Adaptive NR off).
const TARGET_FPS_OPTS: [u32; 7] = [0, 30, 35, 40, 45, 50, 60];

const AUTO_LOOK_MODES: [&str; 2] = ["off", "auto (clock)"];

/// Keys persisted in `dlss5_slots.ini` for Slots 1–3.
const SLOT_KEYS: [&str; 15] = [
    "neural_rendering",
    "neural_rendering_scale",
    "nr_style",
    "nr_preset",
    "nr_passes",
    "nr_color_tone",
    "nr_intensity",
    "nr_structure",
    "nr_tone",
    "nr_skin",
    "yellow_filter",
    "color_temperature",
    "upscaler_sharpening",
    "upscaler_sharpener",
    "gamma",
];

/// Rows shown in Tab 0 ("DLSS 5") of the bottom-right Pro card (20 rows).
const ITEMS_DLSS5: [(&str, &str); 20] = [
    ("__look_preset", "Look Preset"),
    ("__auto_look", "Auto Day/Night"),
    ("__target_fps", "Target FPS"),
    ("__ab_compare", "A/B Compare"),
    ("__profile_slot", "Profile Slot"),
    ("frame_generation", "Frame Gen"),
    ("neural_rendering", "Neural Rendering"),
    ("neural_rendering_scale", "NR Scale"),
    ("nr_style", "Style"),
    ("nr_preset", "Preset"),
    ("nr_passes", "NR Passes"),
    ("nr_color_tone", "NR Color Tone"),
    ("nr_intensity", "Intensity"),
    ("nr_structure", "Structure"),
    ("nr_tone", "Tone"),
    ("nr_skin", "Skin Detail"),
    ("yellow_filter", "Yellow Filter"),
    ("color_temperature", "Color Temp"),
    ("upscaler_sharpening", "Sharpening"),
    ("gamma", "Gamma"),
];

/// Rows shown in Tab 1 ("PRO / RT") of the bottom-right Pro card (13 rows).
const ITEMS_PRO_RT: [(&str, &str); 13] = [
    ("upscaler_mode", "Upscaler Mode"),
    ("upscaler_sharpener", "Sharpener"),
    ("full_reflections", "Full Reflections"),
    ("ray_reconstruction", "Ray Reconst."),
    ("beer_rr", "Beer RR"),
    ("path_tracing", "Path Tracing"),
    ("standalone_rtao", "Standalone RTAO"),
    ("frame_rate", "Frame Rate Cap"),
    ("reflex", "NVIDIA Reflex"),
    ("exposure", "Exposure"),
    ("motion_blur", "Motion Blur"),
    ("vignette", "Vignette"),
    ("first_person", "First Person"),
];

fn active_items() -> &'static [(&'static str, &'static str)] {
    if TAB.load(Relaxed) == 0 { &ITEMS_DLSS5 } else { &ITEMS_PRO_RT }
}

static OPEN: AtomicBool = AtomicBool::new(false);
static TAB: AtomicUsize = AtomicUsize::new(0);
static CURSOR: AtomicUsize = AtomicUsize::new(0);
static PRESET_IDX: AtomicUsize = AtomicUsize::new(0);
static AUTO_LOOK: AtomicBool = AtomicBool::new(false);
static TARGET_FPS_IDX: AtomicUsize = AtomicUsize::new(0); // 0 = off, else TARGET_FPS_OPTS[idx]
static LIVE_FPS_X10: AtomicU32 = AtomicU32::new(0);
static AB_RAW: AtomicBool = AtomicBool::new(false);
static SLOT_IDX: AtomicUsize = AtomicUsize::new(0);
static WORKER_STARTED: Once = Once::new();
static AB_SAVED: Mutex<Option<Vec<(&'static str, Option<usize>)>>> = Mutex::new(None);

fn current_local_hour() -> u32 {
    #[cfg(windows)]
    {
        #[repr(C)]
        #[derive(Default)]
        struct SystemTimeWin {
            w_year: u16,
            w_month: u16,
            w_day_of_week: u16,
            w_day: u16,
            w_hour: u16,
            w_minute: u16,
            w_second: u16,
            w_milliseconds: u16,
        }
        unsafe extern "system" {
            fn GetLocalTime(lp: *mut SystemTimeWin);
        }
        let mut st = SystemTimeWin::default();
        unsafe { GetLocalTime(&mut st) };
        return st.w_hour as u32;
    }
    #[cfg(not(windows))]
    {
        let secs = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        ((secs / 3600) % 24) as u32
    }
}

fn ensure_worker() {
    WORKER_STARTED.call_once(|| {
        thread::spawn(|| {
            let mut last_drawn = frames::now();
            let mut last_at = Instant::now();
            let mut slow_streak = 0u32;
            let mut fast_streak = 0u32;
            let mut last_auto_preset = usize::MAX;
            let scales = ["50%", "75%", "default"];
            let mut scale_pos: usize = 2; // 100%

            loop {
                thread::sleep(Duration::from_millis(1200));

                // 1. Auto Day / Sunset / Night Look (based on local clock)
                if AUTO_LOOK.load(Relaxed) && !AB_RAW.load(Relaxed) {
                    let h = current_local_hour();
                    let want = if (7..17).contains(&h) {
                        1 // Clean Day
                    } else if (17..20).contains(&h) {
                        5 // RDR2 Golden Hour
                    } else {
                        6 // Cyberpunk Neon
                    };
                    if want != last_auto_preset {
                        last_auto_preset = want;
                        apply_preset(want);
                        if is_open() {
                            render();
                        }
                    }
                } else {
                    last_auto_preset = usize::MAX;
                }

                // 2. Smart Target FPS Adaptive NR Scale (real rendered FPS from frames::drawn_count())
                let now = Instant::now();
                let cur_drawn = frames::now();
                let dt = now.duration_since(last_at).as_secs_f64();
                let df = cur_drawn.saturating_sub(last_drawn);
                last_drawn = cur_drawn;
                last_at = now;

                if dt > 0.4 && df > 0 {
                    let fps = df as f64 / dt;
                    LIVE_FPS_X10.store((fps * 10.0).round() as u32, Relaxed);

                    let tidx = TARGET_FPS_IDX.load(Relaxed).min(TARGET_FPS_OPTS.len() - 1);
                    let target = TARGET_FPS_OPTS[tidx] as f64;
                    if target > 0.0 && !AB_RAW.load(Relaxed) && df > 4 {
                        if fps < target * 0.93 {
                            slow_streak += 1;
                            fast_streak = 0;
                            if slow_streak >= 2 && scale_pos > 0 {
                                scale_pos -= 1;
                                apply_value("neural_rendering_scale", scales[scale_pos]);
                                slow_streak = 0;
                            }
                        } else if fps > target * 1.12 {
                            fast_streak += 1;
                            slow_streak = 0;
                            if fast_streak >= 3 && scale_pos < 2 {
                                scale_pos += 1;
                                apply_value("neural_rendering_scale", scales[scale_pos]);
                                fast_streak = 0;
                            }
                        } else {
                            slow_streak = 0;
                            fast_streak = 0;
                        }
                    }
                    if is_open() {
                        render();
                    }
                }
            }
        });
    });
}

pub(super) fn is_open() -> bool {
    OPEN.load(Relaxed)
}

pub(super) fn toggle() {
    ensure_worker();
    if OPEN.load(Relaxed) {
        tracing::info!("DLSS 5 PRO card: closing (F2)");
        close();
    } else {
        tracing::info!("DLSS 5 PRO card: opening (F2)");
        OPEN.store(true, Relaxed);
        render();
    }
}

pub(super) fn close() {
    OPEN.store(false, Relaxed);
    overlay::hide_bottom();
}

/// Handles a key-down while the card is open. Returns `true` if consumed.
pub(super) fn handle_key(vk: usize) -> bool {
    if !is_open() {
        return false;
    }
    match vk {
        VK_ESCAPE | VK_F2 => {
            close();
            true
        }
        VK_SPACE => {
            toggle_ab_compare();
            render();
            true
        }
        VK_S => {
            save_slot(SLOT_IDX.load(Relaxed));
            render();
            true
        }
        VK_Q => {
            TAB.store(0, Relaxed);
            CURSOR.store(0, Relaxed);
            render();
            true
        }
        VK_E => {
            TAB.store(1, Relaxed);
            CURSOR.store(0, Relaxed);
            render();
            true
        }
        VK_UP => {
            let len = active_items().len();
            let cur = CURSOR.load(Relaxed).min(len - 1);
            CURSOR.store(if cur == 0 { len - 1 } else { cur - 1 }, Relaxed);
            render();
            true
        }
        VK_DOWN | VK_TAB => {
            let len = active_items().len();
            let cur = (CURSOR.load(Relaxed) + 1) % len;
            CURSOR.store(cur, Relaxed);
            render();
            true
        }
        VK_RIGHT | VK_RETURN => {
            step(CURSOR.load(Relaxed), 1);
            true
        }
        VK_LEFT => {
            step(CURSOR.load(Relaxed), -1);
            true
        }
        _ => false,
    }
}

fn current_pick(key: &str) -> (usize, Vec<&'static str>) {
    let Some(def) = SETTINGS.iter().find(|s| s.key == key) else {
        return (0, vec!["?"]);
    };
    let choices: Vec<&'static str> = def.choices.iter().map(|c| c.text).collect();
    if choices.is_empty() {
        return (0, vec!["?"]);
    }
    let shown = settings::shown();
    let pick = shown
        .iter()
        .find(|s| s.def.key == key)
        .and_then(|s| s.pick.or_else(|| {
            let usual = s.usual.as_str();
            choices.iter().position(|&c| c == usual)
        }))
        .unwrap_or(0);
    (pick.min(choices.len() - 1), choices)
}

fn apply_value(key: &str, want: &str) {
    let Some(def) = SETTINGS.iter().find(|s| s.key == key) else {
        return;
    };
    if let Some(pos) = def.choices.iter().position(|c| c.text.eq_ignore_ascii_case(want)) {
        let _ = settings::choose(key, Some(pos));
    }
}

fn apply_preset(idx: usize) {
    let Some(preset) = LOOK_PRESETS.get(idx) else {
        return;
    };
    AB_RAW.store(false, Relaxed);
    PRESET_IDX.store(idx, Relaxed);
    for &(key, want) in preset.values {
        apply_value(key, want);
    }
}

fn toggle_ab_compare() {
    let was_raw = AB_RAW.load(Relaxed);
    if !was_raw {
        let keys = ["neural_rendering", "yellow_filter", "upscaler_sharpening"];
        let saved: Vec<(&'static str, Option<usize>)> = keys
            .iter()
            .map(|&k| {
                let (p, _) = current_pick(k);
                (k, Some(p))
            })
            .collect();
        if let Ok(mut g) = AB_SAVED.lock() {
            *g = Some(saved);
        }
        apply_value("neural_rendering", "off");
        apply_value("yellow_filter", "100%");
        AB_RAW.store(true, Relaxed);
    } else {
        if let Ok(mut g) = AB_SAVED.lock() {
            if let Some(saved) = g.take() {
                for (k, p) in saved {
                    let _ = settings::choose(k, p);
                }
            }
        }
        AB_RAW.store(false, Relaxed);
    }
}

fn slots_path() -> Option<PathBuf> {
    settings::home().map(|dir| dir.join("dlss5_slots.ini"))
}

fn load_all_slots() -> HashMap<usize, HashMap<String, String>> {
    let mut out: HashMap<usize, HashMap<String, String>> = HashMap::new();
    let Some(path) = slots_path() else {
        return out;
    };
    let Ok(text) = fs::read_to_string(path) else {
        return out;
    };
    let mut cur_slot: Option<usize> = None;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("[slot") && t.ends_with(']') {
            cur_slot = t[5..t.len() - 1].parse::<usize>().ok();
            continue;
        }
        if let (Some(slot), Some((k, v))) = (cur_slot, t.split_once('=')) {
            out.entry(slot).or_default().insert(k.trim().to_owned(), v.trim().to_owned());
        }
    }
    out
}

fn save_slot(slot: usize) {
    let Some(path) = slots_path() else {
        return;
    };
    let mut all = load_all_slots();
    let mut map = HashMap::new();
    for &key in &SLOT_KEYS {
        let (p, choices) = current_pick(key);
        if let Some(val) = choices.get(p) {
            map.insert(key.to_owned(), (*val).to_owned());
        }
    }
    all.insert(slot + 1, map);
    let mut buf = String::new();
    for s in 1..=3 {
        if let Some(entries) = all.get(&s) {
            buf.push_str(&format!("[slot{s}]\n"));
            for &key in &SLOT_KEYS {
                if let Some(v) = entries.get(key) {
                    buf.push_str(&format!("{key}={v}\n"));
                }
            }
            buf.push('\n');
        }
    }
    let _ = fs::write(path, buf);
}

fn load_slot(slot: usize) {
    let all = load_all_slots();
    let Some(entries) = all.get(&(slot + 1)) else {
        return;
    };
    AB_RAW.store(false, Relaxed);
    PRESET_IDX.store(0, Relaxed);
    for (k, v) in entries {
        apply_value(k, v);
    }
}

fn step(idx: usize, delta: isize) {
    let Some(&(key, _)) = active_items().get(idx) else {
        return;
    };
    match key {
        "__look_preset" => {
            AUTO_LOOK.store(false, Relaxed);
            let len = LOOK_PRESETS.len() as isize;
            let cur = PRESET_IDX.load(Relaxed) as isize;
            let next = (cur + delta).rem_euclid(len) as usize;
            apply_preset(next);
            render();
            return;
        }
        "__auto_look" => {
            let next = !AUTO_LOOK.load(Relaxed);
            AUTO_LOOK.store(next, Relaxed);
            render();
            return;
        }
        "__target_fps" => {
            ensure_worker();
            let len = TARGET_FPS_OPTS.len() as isize;
            let cur = TARGET_FPS_IDX.load(Relaxed) as isize;
            let next = (cur + delta).rem_euclid(len) as usize;
            TARGET_FPS_IDX.store(next, Relaxed);
            render();
            return;
        }
        "__ab_compare" => {
            toggle_ab_compare();
            render();
            return;
        }
        "__profile_slot" => {
            let cur = SLOT_IDX.load(Relaxed) as isize;
            let next = (cur + delta).rem_euclid(3) as usize;
            SLOT_IDX.store(next, Relaxed);
            load_slot(next);
            render();
            return;
        }
        _ => {}
    }
    let (cur, choices) = current_pick(key);
    let len = choices.len() as isize;
    if len <= 1 {
        return;
    }
    let next = (cur as isize + delta).rem_euclid(len) as usize;
    let _ = settings::choose(key, Some(next));
    PRESET_IDX.store(0, Relaxed);
    render();
}

fn render() {
    let items = active_items();
    let cur = CURSOR.load(Relaxed).min(items.len() - 1);
    let preset_idx = PRESET_IDX.load(Relaxed).min(LOOK_PRESETS.len() - 1);
    let slot_idx = SLOT_IDX.load(Relaxed);
    let tidx = TARGET_FPS_IDX.load(Relaxed).min(TARGET_FPS_OPTS.len() - 1);
    let tfps = TARGET_FPS_OPTS[tidx];
    let live_fps = LIVE_FPS_X10.load(Relaxed) as f32 / 10.0;
    let rows = items
        .iter()
        .enumerate()
        .map(|(i, &(key, label))| {
            let val: String = match key {
                "__look_preset" => LOOK_PRESETS[preset_idx].name.into(),
                "__auto_look" => AUTO_LOOK_MODES[usize::from(AUTO_LOOK.load(Relaxed))].into(),
                "__target_fps" => {
                    if tfps == 0 {
                        if live_fps > 1.0 { format!("off ({live_fps:.0})") } else { "off".into() }
                    } else if live_fps > 1.0 {
                        format!("{tfps} (now {live_fps:.0})")
                    } else {
                        format!("{tfps} FPS")
                    }
                }
                "__ab_compare" => if AB_RAW.load(Relaxed) { "RAW (Space)" } else { "TUNED (Space)" }.into(),
                "__profile_slot" => format!("Slot {} (S:Save)", slot_idx + 1),
                _ => {
                    let (pick, choices) = current_pick(key);
                    choices.get(pick).copied().unwrap_or("?").into()
                }
            };
            let selected = i == cur;
            Row {
                band: if selected { Band::Selected } else { Band::Plain },
                spans: vec![
                    Span { column: 0, tone: Tone::Text, text: label.into() },
                    Span { column: 1, tone: Tone::Value, text: val },
                ],
            }
        })
        .collect();
    let tab_idx = TAB.load(Relaxed).min(1);
    overlay::show_at_bottom(Panel {
        columns: 52,
        rows,
        tabs: vec!["DLSS 5".into(), "PRO / RT".into()],
        active_tab: tab_idx,
    });
}
