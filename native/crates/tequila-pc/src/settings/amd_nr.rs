//! Bind the game's DLSS 5 switch to the same saved setting as NR Control.
//! Only the selected Radeon with an enabled ASI gets this binding.
#[path = "../../../../../shared/dlssnr_ini.rs"]
mod ini;

use super::{Opt, Setting, Target};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

static FILE: OnceLock<PathBuf> = OnceLock::new();
static ON: AtomicBool = AtomicBool::new(false);
static PRESENT: AtomicBool = AtomicBool::new(false);
static LAST: Mutex<Option<(Instant, bool)>> = Mutex::new(None);

pub(crate) fn selected() -> Option<bool> {
    FILE.get().map(|_| ON.load(Relaxed))
}

/// Placement owns Present synchronization and the private HUD-less target.
/// NeuralUplift only changes inference inside the ASI. An enabled RenoDX
/// layer can still process the frame when its network is off.
pub(crate) fn at_present() -> bool {
    PRESENT.load(Relaxed)
}

// Mirror the plugin's LayerConfig order, including NR Control's single-layer
// mode. The legacy hook point may be stale after saving a layer in NR Control.
pub(super) fn present_stage(text: &str) -> bool {
    #[derive(Clone, Copy)]
    struct Stage { enabled: bool, renodx: bool, present: bool }
    impl Stage {
        fn active(self) -> bool { self.enabled && self.renodx && self.present }
    }
    let default = Stage { enabled: true, renodx: true, present: true };
    let mut legacy = default;
    let mut layers = std::collections::BTreeMap::<u16, Stage>::new();
    let (mut many, mut has_legacy) = (false, false);
    let mut scope = String::new();
    let mut layer = None;
    for line in text.lines() {
        if let Some(s) = ini::section(line) {
            layer = s.strip_prefix("layer")
                .filter(|n| n.len() <= 4 && n.bytes().all(|c| c.is_ascii_digit()))
                .and_then(|n| n.parse::<u16>().ok()).filter(|n| *n > 0);
            if let Some(n) = layer { layers.insert(n, default); }
            has_legacy |= s == "renodx";
            scope = s;
            continue;
        }
        let Some((key, value)) = ini::pair(line) else { continue };
        let flag = |prior| match value.to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => true,
            "0" | "false" | "no" | "off" => false,
            _ => prior,
        };
        if let Some(stage) = layer.and_then(|n| layers.get_mut(&n)) {
            if key.eq_ignore_ascii_case("Enabled") { stage.enabled = flag(stage.enabled); }
            if key.eq_ignore_ascii_case("Processing") { stage.renodx = value.eq_ignore_ascii_case("renodx"); }
            if key.eq_ignore_ascii_case("Placement") { stage.present = value.eq_ignore_ascii_case("present"); }
        } else if scope == "renodx" {
            if key.eq_ignore_ascii_case("Enabled") { legacy.enabled = flag(legacy.enabled); }
            if key.eq_ignore_ascii_case("NRHookPoint") { legacy.present = value == "2"; }
        } else if scope == "nrcontrol" && key.eq_ignore_ascii_case("Layers") {
            many = flag(many);
        }
    }
    if layers.is_empty() { return has_legacy && legacy.active(); }
    layers.into_values().take(if many { usize::MAX } else { 1 }).any(Stage::active)
}

fn observe(text: &str) -> bool {
    PRESENT.store(present_stage(text), Relaxed);
    ini::enabled(text)
}

fn read(path: &Path) -> Result<String, String> {
    let meta = path.symlink_metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() > 2 * 1024 * 1024 {
        return Err("Invalid dlssnr-amd.ini".into());
    }
    let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    if text.trim().is_empty() || text.contains('\0') {
        return Err("Invalid dlssnr-amd.ini".into());
    }
    Ok(text)
}

fn apply(opts: &mut [Opt], on: bool) {
    if let Some(o) = opts.iter_mut().find(|o| o.def.target == Target::NeuralRendering) {
        static DEF: OnceLock<Setting> = OnceLock::new();
        let def = o.def;
        o.def = DEF.get_or_init(|| Setting {
            choices: &def.choices[..2],
            env: None,
            about: "DLSSNR-AMD: [RenoDX] NeuralUplift (dlssnr-amd.ini). End: NR Control.",
            ..*def
        });
        o.env = None;
        o.select(Some(usize::from(on)));
        ON.store(on, Relaxed);
    }
}

pub(super) fn bind(opts: &mut [Opt]) {
    if std::env::var("TEQUILA_NATIVE_AMD_NR").as_deref() != Ok("1")
        || std::env::var("TEQUILA_NATIVE_OPTI_NGX").as_deref() != Ok("1") {
        return;
    }
    let Ok(exe) = std::env::current_exe() else { return };
    let path = FILE.get_or_init(|| exe.with_file_name("dlssnr-amd.ini"));
    let on = match read(path) {
        Ok(text) => observe(&text),
        Err(why) => {
            tracing::warn!("DLSSNR-AMD: {}: {why}, check the plugin in Runtimes", path.display());
            true // An absent setting defaults to on in the ASI.
        }
    };
    apply(opts, on);
    *LAST.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), on));
    tracing::info!("DLSSNR-AMD: [RenoDX] NeuralUplift={}, native NGX NR disabled, source={}", u8::from(on), path.display());
}

// The panel thread also polls when no game menu is open. End opens the
// plugin's own UI and can change Placement without changing NeuralUplift.
pub(crate) fn refresh() {
    let Some(path) = FILE.get() else { return };
    let Ok(mut last) = LAST.try_lock() else { return };
    if last.is_some_and(|(at, _)| at.elapsed() < Duration::from_millis(500)) { return; }
    let previous = last.map(|(_, on)| on);
    *last = Some((Instant::now(), previous.unwrap_or(false)));
    let Ok(text) = read(path) else { return };
    let on = observe(&text);
    if previous != Some(on) {
        if let Some(s) = super::state().as_mut() { apply(&mut s.opts, on); }
        *last = Some((Instant::now(), on));
    }
}

// Called under settings' writer lock, with the latest menu choice. Use the
// existing atomic replace and conflict check. Keep all other INI contents.
pub(super) fn save(on: bool) -> Result<(), String> {
    let path = FILE.get().ok_or("DLSSNR-AMD is not selected")?;
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    let before = read(path).map_err(|e| format!("dlssnr-amd.ini: {e}"))?;
    let next = ini::set_enabled(&before, on);
    if before != next {
        super::write(path, Some(&before), &next).map_err(|e| format!("dlssnr-amd.ini: {e}"))?;
    }
    ON.store(on, Relaxed);
    *last = Some((Instant::now(), on));
    tracing::info!("DLSSNR-AMD: saved [RenoDX] NeuralUplift={}", u8::from(on));
    Ok(())
}
