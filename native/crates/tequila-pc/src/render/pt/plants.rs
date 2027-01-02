// Adapted from larp-more-better v0.9.0, GPL-3.0-or-later
use super::switches;
use std::sync::atomic::{
    AtomicBool, AtomicU64,
    Ordering::{Acquire, Relaxed, Release},
};

static SHADOWS: AtomicBool = AtomicBool::new(true);
static WIND_ACTIVE: AtomicBool = AtomicBool::new(false);
static SCENES: AtomicU64 = AtomicU64::new(0);
static WIND_SCENES: AtomicU64 = AtomicU64::new(0);
static DYNAMIC: Usage = Usage::new();
static INSTANCES: Usage = Usage::new();

struct Usage {
    last: AtomicU64,
    peak: AtomicU64,
    limit: AtomicU64,
    scenes_at_limit: AtomicU64,
}

impl Usage {
    const fn new() -> Self {
        Self {
            last: AtomicU64::new(0),
            peak: AtomicU64::new(0),
            limit: AtomicU64::new(0),
            scenes_at_limit: AtomicU64::new(0),
        }
    }

    fn note(&self, [used, limit]: [u32; 2]) {
        self.last.store(used.into(), Relaxed);
        self.peak.fetch_max(used.into(), Relaxed);
        self.limit.store(limit.into(), Relaxed);
        self.scenes_at_limit
            .fetch_add(u64::from(limit != 0 && used >= limit), Relaxed);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FilledScene {
    pub wind: bool,
    pub dynamic_structures: [u32; 2],
    pub instances: [u32; 2],
}

pub fn plant_shadows_enabled() -> bool {
    SHADOWS.load(Acquire)
}

pub fn set_plant_shadows_enabled(on: bool) {
    SHADOWS.store(on, Release);
}

pub fn sun_needs_every_plant() -> bool {
    plant_shadows_enabled()
        && (switches::pt_sun_plant_shadows_enabled()
            || (crate::render::vipt::runs() && !crate::render::vipt::settings::vanilla_sun()))
}

pub fn note_filled_scene(scene: FilledScene) {
    WIND_ACTIVE.store(scene.wind, Relaxed);
    let n = SCENES.fetch_add(1, Relaxed) + 1;
    WIND_SCENES.fetch_add(u64::from(scene.wind), Relaxed);
    DYNAMIC.note(scene.dynamic_structures);
    INSTANCES.note(scene.instances);
    if n == 1 || n == 60 || n.is_multiple_of(600) {
        report();
    }
}

pub fn clear_wind_override() {
    WIND_ACTIVE.store(false, Relaxed);
}

pub(super) fn report() {
    let [dynamic, instances] = [&DYNAMIC, &INSTANCES]
        .map(|usage| [&usage.peak, &usage.limit, &usage.scenes_at_limit].map(|value| value.load(Relaxed)));
    tracing::info!(
        pt_plant_shadows = plant_shadows_enabled(),
        rt_plant_wind_active = WIND_ACTIVE.load(Relaxed),
        scenes = SCENES.load(Relaxed),
        wind_scenes = WIND_SCENES.load(Relaxed),
        dynamic_structures_peak = dynamic[0],
        dynamic_structures_limit = dynamic[1],
        scenes_at_dynamic_limit = dynamic[2],
        instances_peak = instances[0],
        instance_cap = instances[1],
        scenes_at_instance_cap = instances[2],
        "RT plants for path traced sun shadows"
    );
}
