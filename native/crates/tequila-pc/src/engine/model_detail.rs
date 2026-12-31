//! Model transitions depend on output height. The engine rebuilds the factors for each view
//! (+0x3E571F0) from the world table, zoom and draw distance, without accounting for pixel size.
//! Change only the table inputs, after the original draw_distance::START has initialized them.
//!
//! Adapted from LarpSandwich Native by MochaMishu (engine/model_detail.rs, draw_distance.rs
//! and trees.rs, GPL-3.0-or-later).
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use super::{image, patch_pair::SavedPatch, people};

const MODELS: usize = 0xA15_E0A8;
const BUILDINGS: usize = 0xA15_E0AC;
const FRAME_DRAW: usize = 0xA15_E100;
const FRAME_MODELS: usize = 0xA15_E128;

fn factor(raw: Option<&str>, max: f32) -> Option<f32> {
    let word = raw?.trim().to_ascii_lowercase();
    match word.as_str() {
        "game" | "off" | "0" => Some(1.0),
        _ => word.strip_suffix('x').unwrap_or(&word).parse().ok().filter(|v| (1.0..=max).contains(v)),
    }
}

#[derive(Debug, PartialEq)]
struct Detail {
    models: f32,
    buildings: f32,
    people: f32,
}

fn detail(_height: u32, models: Option<&str>, buildings: Option<&str>, people: Option<&str>) -> Detail {
    let models = factor(models, 2.0).unwrap_or(1.0);
    Detail { models, buildings: factor(buildings, 3.0).unwrap_or(1.0), people: factor(people, 2.0).unwrap_or(models) }
}

struct Table {
    base: usize,
    models: f32,
    buildings: f32,
    draws: Option<[Draw; 3]>,
}

static TABLE: OnceLock<Table> = OnceLock::new();

/// START resets both inputs to 1. Leave a foreign value or an uninitialized table alone.
fn apply(at: &AtomicU32, factor: f32) {
    if factor != 1.0 {
        let _ = at.compare_exchange(1.0f32.to_bits(), factor.to_bits(), Relaxed, Relaxed);
    }
}

/// Called after the engine starts each world, on the thread which initialized the table.
pub(super) fn started() {
    let Some(table) = TABLE.get() else { return };
    // SAFETY: install recorded the verified image. Both fields are aligned, read whole and
    // remain mapped for the lifetime of the program.
    unsafe {
        apply(AtomicU32::from_ptr((table.base + MODELS) as *mut u32), table.models);
        apply(AtomicU32::from_ptr((table.base + BUILDINGS) as *mut u32), table.buildings);
    }
}

// The scalar selector (+0xB0760) already multiplies the tree factor by FRAME_MODELS.
// Group members and shadows get distances which include FRAME_DRAW and tree_quality's
// best fit. Supply only the missing ratio. A zoomed view may omit the model factor.
fn ratio(draw: f32, models: f32) -> f32 {
    if draw <= 0.0 || draw == models {
        return 1.0;
    }
    let scale = models / draw;
    if (0.25..=4.0).contains(&scale) { scale } else { 1.0 }
}

fn transitions(ends: &mut [f32; 4], last: usize, scale: f32) {
    if scale == 1.0 || !(1..=3).contains(&last) {
        return;
    }
    let mut prev = 0.0;
    for &end in &ends[..=last] {
        if !end.is_finite() || end <= prev {
            return;
        }
        prev = end;
    }
    // The last end is the hand-off, not another detail step. If a transition would
    // fall past it, keep it as far out as possible without inverting the distances.
    let mut limit = ends[last];
    for end in ends[..last].iter_mut().rev() {
        let farther = *end * scale;
        *end = if farther < limit { farther } else { limit.next_down() };
        limit = *end;
    }
}

type Draw = unsafe extern "win64" fn(*const u8, *mut f32, *mut f32) -> u32;
const SLOTS: [usize; 3] = [0x0646_D1E8, 0x0646_D858, 0x0646_DEB8];

unsafe extern "win64" fn distances<const SLOT: usize>(obj: *const u8, out: *mut f32, fades: *mut f32) -> u32 {
    let Some(Table { base, draws: Some(draws), .. }) = TABLE.get() else { return 0 };
    // SAFETY: the slot is one of tree_quality's three verified Draw callbacks. It writes
    // four distances and returns the index of the last model.
    let last = unsafe { draws[SLOT](obj, out, fades) };
    if (1..=3).contains(&last) {
        // SAFETY: the verified image's frame factors are aligned and loaded whole.
        let [draw, models] = [FRAME_DRAW, FRAME_MODELS].map(|rva| f32::from_bits(unsafe { AtomicU32::from_ptr((base + rva) as *mut u32) }.load(Relaxed)));
        // SAFETY: the two Draw implementations write four aligned floats (vmovaps).
        transitions(unsafe { &mut *out.cast::<[f32; 4]>() }, last as usize, ratio(draw, models));
    }
    last
}

/// # Safety
/// Immediately after tree_quality::install returned true, while the image is idle.
/// It checked the retail pointers and verified every replacement by readback.
unsafe fn groups(base: usize) -> Result<Option<[Draw; 3]>, String> {
    let wrappers: [Draw; 3] = [distances::<0>, distances::<1>, distances::<2>];
    // SAFETY: all three slots were just written and verified by tree_quality.
    let old = SLOTS.map(|rva| unsafe { ((base + rva) as *const usize).read() });
    if old[0] != old[1] || old.contains(&0) {
        return Ok(None);
    }
    for (i, rva) in SLOTS.into_iter().enumerate() {
        let new = (wrappers[i] as usize).to_le_bytes();
        // SAFETY: same signature as the installed callback. A refused patch changes no bytes.
        if let Err(why) = unsafe { super::change(base, rva, &old[i].to_le_bytes(), &new, "group model distances") } {
            for j in (0..i).rev() {
                let saved = SavedPatch { addr: base + SLOTS[j], orig: old[j].to_le_bytes().to_vec() };
                // SAFETY: this slot was changed above, before any engine code can run.
                unsafe { saved.restore() }?;
            }
            tracing::warn!("{why}; keeping the engine's model distances");
            return Ok(None);
        }
    }
    // SAFETY: the addresses are the verified callbacks, published before the engine runs.
    Ok(Some(old.map(|at| unsafe { std::mem::transmute::<usize, Draw>(at) })))
}

/// # Safety
/// The verified title is mapped at base and idle. `trees` is the result of the immediately
/// preceding tree_quality installation. `start` indicates ownership of the world start hook.
pub(super) unsafe fn install(base: usize, start: bool, trees: bool) -> Result<(), String> {
    if crate::title::BUILD != image::BUILD {
        return Ok(());
    }
    // Output is a launch setting. DLSS render height and the separate UI plane do not count.
    let height = crate::settings::output().map_or(0, |(_, h)| h);
    let requested = detail(
        height,
        std::env::var("LARP_MODEL_DETAIL").ok().as_deref(),
        std::env::var("LARP_NEAR_BUILDINGS").ok().as_deref(),
        std::env::var("LARP_PEOPLE_DETAIL").ok().as_deref(),
    );
    // SAFETY: only a successful tree installation owns the slots. The pedestrian
    // data loader has its own verified entry and is independent of START.
    let table = unsafe { prepare(base, &requested, start, trees) }?;
    unsafe { people::install(base, requested.people) };
    if let Some(table) = table {
        tracing::info!("the engine: output height {height}, model distances {}x, near buildings {}x", table.models, table.buildings);
        TABLE.set(table).map_err(|_| "model distances already installed")?;
    }
    Ok(())
}

/// # Safety
/// As for `install`. Without the matching group callbacks the selector must stay at 1.
unsafe fn prepare(base: usize, requested: &Detail, start: bool, trees: bool) -> Result<Option<Table>, String> {
    if !start {
        return Ok(None);
    }
    // SAFETY: by contract, all three slots are tree_quality's when trees is true.
    let draws = if requested.models > 1.0 && trees { unsafe { groups(base) }? } else { None };
    let models = if draws.is_some() { requested.models } else { 1.0 };
    if requested.models != models {
        tracing::warn!("the engine: group distances unavailable, leaving model detail at 1");
    }
    let buildings = requested.buildings;
    Ok((models > 1.0 || buildings > 1.0).then_some(Table { base, models, buildings, draws }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_detail_is_one_at_every_output_height() {
        for height in [0, 720, 1080, 1440, 1620, 2160, 4320] {
            assert_eq!(detail(height, None, None, None), Detail { models: 1.0, buildings: 1.0, people: 1.0 });
        }
        assert_eq!(detail(1080, Some("1.5"), None, None), Detail { models: 1.5, buildings: 1.0, people: 1.5 });
    }

    #[test]
    fn overrides_and_independent_rollbacks() {
        for off in ["0", "1", "1.0x", " OFF ", "Game"] {
            assert_eq!(detail(2160, Some(off), Some(off), None), Detail { models: 1.0, buildings: 1.0, people: 1.0 });
            assert_eq!(detail(2160, Some("2"), Some("3"), Some(off)), Detail { models: 2.0, buildings: 3.0, people: 1.0 });
            assert_eq!(detail(2160, None, Some("3"), Some(off)), Detail { models: 1.0, buildings: 3.0, people: 1.0 });
        }
        assert_eq!(detail(720, Some(" 1.25X "), Some("2.75x"), None), Detail { models: 1.25, buildings: 2.75, people: 1.25 });
        assert_eq!(detail(1440, Some("off"), None, Some("2x")), Detail { models: 1.0, buildings: 1.0, people: 2.0 });
        for invalid in ["", "auto", "garbage", "nan", "inf", "-2", "0.9", "4", "2xx"] {
            assert_eq!(detail(1620, Some(invalid), Some(invalid), Some(invalid)), Detail { models: 1.0, buildings: 1.0, people: 1.0 });
        }
        assert_eq!(detail(1620, Some("2.1"), Some("3.01"), Some("2.1")), Detail { models: 1.0, buildings: 1.0, people: 1.0 });
    }

    #[test]
    fn write_only_initialized_retail_values_once_per_world() {
        let field = AtomicU32::new(0);
        for value in [0.0f32, 0.75, 1.75, f32::NAN] {
            field.store(value.to_bits(), Relaxed);
            apply(&field, 1.5);
            assert_eq!(field.load(Relaxed), value.to_bits());
        }
        for _ in 0..2 {
            field.store(1.0f32.to_bits(), Relaxed);
            apply(&field, 1.0);
            assert_eq!(f32::from_bits(field.load(Relaxed)), 1.0);
            apply(&field, 1.5);
            apply(&field, 1.5);
            assert_eq!(f32::from_bits(field.load(Relaxed)), 1.5);
        }
    }

    #[test]
    fn a_missing_start_or_tree_fix_cannot_enable_partial_model_scaling() {
        let high = detail(2160, Some("2"), None, None);
        let opt_in = detail(2160, Some("2"), Some("2.5"), None);
        // SAFETY: no callback slots are accessed without both hooks and a model factor above 1.
        unsafe {
            assert!(prepare(0, &opt_in, false, false).unwrap().is_none());
            assert!(prepare(0, &high, true, false).unwrap().is_none());
            assert!(prepare(0, &detail(1080, None, None, None), true, false).unwrap().is_none());
            let buildings = prepare(0, &opt_in, true, false).unwrap().unwrap();
            assert_eq!((buildings.models, buildings.buildings), (1.0, 2.5));
            assert!(buildings.draws.is_none());
        }
    }

    #[test]
    fn groups_get_only_the_factor_missing_in_this_view() {
        assert_eq!(ratio(1.5, 3.0), 2.0);
        assert_eq!(ratio(0.5, 0.75), 1.5);
        assert_eq!(ratio(1.5, 1.0), 1.0 / 1.5);
        for (draw, models) in [(1.5, 1.5), (0.0, 1.0), (1.0, 0.0), (1.0, 5.0), (f32::NAN, 1.0), (1.0, f32::INFINITY)] {
            assert_eq!(ratio(draw, models), 1.0);
        }
        // The tree callback already extended the three inner distances by 1.5.
        let mut tree = [27.0, 45.0, 67.5, 9998.0];
        transitions(&mut tree, 3, ratio(1.5, 1.5)); // zoom
        assert_eq!(tree, [27.0, 45.0, 67.5, 9998.0]);
        transitions(&mut tree, 3, ratio(1.5, 3.0));
        assert_eq!(tree, [54.0, 90.0, 135.0, 9998.0]);
        let mut pair = [10.0, 50.0, 0.0, 0.0];
        transitions(&mut pair, 1, 1.5);
        assert_eq!(pair, [15.0, 50.0, 0.0, 0.0]);
    }

    #[test]
    fn no_transition_may_cross_the_handoff_or_reorder_the_levels() {
        let mut tree = [18.0, 30.0, 45.0, 55.0];
        transitions(&mut tree, 3, 2.0);
        assert_eq!(tree[0], 36.0);
        assert!(tree.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(tree[3], 55.0);
        for (last, second) in [(0, 30.0), (4, 30.0), (3, 0.0), (3, 60.0), (3, f32::INFINITY), (3, f32::NAN)] {
            let mut row = [18.0, second, 45.0, 9998.0];
            let was = row.map(f32::to_bits);
            transitions(&mut row, last, 2.0);
            assert_eq!(row.map(f32::to_bits), was);
        }
    }

    unsafe extern "win64" fn tree<const LAST: u32>(_: *const u8, out: *mut f32, fades: *mut f32) -> u32 {
        // SAFETY: four writable floats in each test output.
        unsafe {
            out.cast::<[f32; 4]>().write([27.0, 45.0, 67.5, 9998.0]);
            fades.cast::<[f32; 4]>().write([5.0, 5.0, 7.5, -1.0]);
        }
        LAST
    }

    fn stand_in() -> &'static [AtomicU32] {
        const DRAW_SCALE: usize = 0xA15_E200;
        const WORDS: usize = (DRAW_SCALE - MODELS) / 4 + 1;
        static FIELDS: [AtomicU32; WORDS] = [const { AtomicU32::new(0) }; WORDS];
        let base = FIELDS.as_ptr() as usize - MODELS;
        let table = TABLE.get_or_init(|| Table { base, models: 1.5, buildings: 2.0, draws: Some([tree::<3>, tree::<3>, tree::<2>]) });
        assert_eq!(table.base, base);
        &FIELDS
    }

    #[test]
    fn restarting_a_world_and_querying_all_three_group_slots() {
        let fields = stand_in();
        let at = |rva: usize| &fields[(rva - MODELS) / 4];
        let draw = super::super::places().unwrap().lod_scale.unwrap();
        at(draw).store(0.75f32.to_bits(), Relaxed);
        at(FRAME_DRAW).store(0.75f32.to_bits(), Relaxed);
        at(FRAME_MODELS).store(1.125f32.to_bits(), Relaxed);
        for _ in 0..2 {
            for rva in [MODELS, BUILDINGS] {
                at(rva).store(1.0f32.to_bits(), Relaxed);
            }
            started();
            let read = |rva| f32::from_bits(at(rva).load(Relaxed));
            assert_eq!([MODELS, BUILDINGS, draw, FRAME_DRAW, FRAME_MODELS].map(read), [1.5, 2.0, 0.75, 0.75, 1.125]);
        }
        let invoke = |callback: Draw| {
            let (mut ends, mut fades) = ([0.0; 4], [0.0; 4]);
            // SAFETY: stand-in callbacks ignore the object and fill two four-element arrays.
            let last = unsafe { callback(std::ptr::null(), ends.as_mut_ptr(), fades.as_mut_ptr()) };
            assert_eq!(fades, [5.0, 5.0, 7.5, -1.0]);
            (last, ends)
        };
        for callback in [distances::<0> as Draw, distances::<1>] {
            assert_eq!(invoke(callback), (3, [40.5, 67.5, 101.25, 9998.0]));
        }
        assert_eq!(invoke(distances::<2>), (2, [40.5, 67.5f32.next_down(), 67.5, 9998.0]));
        at(FRAME_MODELS).store(0.75f32.to_bits(), Relaxed);
        assert_eq!(invoke(distances::<0>), (3, [27.0, 45.0, 67.5, 9998.0]));
    }

    #[test]
    #[ignore = "measurement: run alone in an optimized test build with --nocapture"]
    fn group_callback_cost() {
        use std::hint::black_box;
        use std::time::Instant;
        let fields = stand_in();
        fields[(FRAME_DRAW - MODELS) / 4].store(0.75f32.to_bits(), Relaxed);
        fields[(FRAME_MODELS - MODELS) / 4].store(1.125f32.to_bits(), Relaxed);
        let run = |callback: Draw| {
            let (mut ends, mut fades) = ([0.0; 4], [0.0; 4]);
            let callback = black_box(callback);
            let start = Instant::now();
            for _ in 0..1_000_000 {
                // SAFETY: same stand-in and outputs as the group test.
                black_box(unsafe { callback(std::ptr::null(), ends.as_mut_ptr(), fades.as_mut_ptr()) });
                black_box((&ends, &fades));
            }
            start.elapsed().as_secs_f64() * 1e3
        };
        let mut pairs: [_; 9] = std::array::from_fn(|_| (run(tree::<3>), run(distances::<0>)));
        pairs.sort_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)));
        let (plain, wrapped) = pairs[4];
        println!("Group callback, median paired overhead {:.2} ns ({plain:.2} ns plain, {wrapped:.2} ns wrapped)", wrapped - plain);
    }

    #[test]
    #[ignore = "needs TEQUILA_TEST_PROGRAM, maps the retail image without running it"]
    fn retail_start_tree_and_pedestrian_hooks_coexist() {
        use super::super::{draw_distance, places, program_tests, tree_quality};
        let base = program_tests::lay_out().base;
        // SAFETY: a verified, private image. No title code runs.
        unsafe {
            let start = draw_distance::install(base, places().unwrap()).unwrap();
            let trees = tree_quality::install(crate::title::BUILD, base).unwrap();
            let slots = || SLOTS.map(|at| ((base + at) as *const usize).read());
            let tree = slots();
            let requested = detail(1620, Some("1.5"), None, None);
            let table = prepare(base, &requested, start, trees).unwrap().unwrap();
            assert_eq!((table.models, table.buildings), (1.5, 1.0));
            assert_eq!(table.draws.unwrap().map(|draw| draw as usize), tree);
            assert!(slots().into_iter().zip(tree).all(|(now, was)| now != was));
            people::install(base, requested.people);
            assert_eq!(((base + 0x2BC_2DC0) as *const u8).read(), 0xE9);
        }
    }
}
