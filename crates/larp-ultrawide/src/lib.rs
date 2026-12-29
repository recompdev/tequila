//! Ultrawide and any-resolution support, built into VODKA.
//!
//! This is VI-Ultrawide v0.1.9 by outcome (<https://github.com/outcome/VI-Ultrawide>,
//! commit 2368fc4), vendored as a library
//! with local changes for the options directory, image selection, VODKA's
//! Resolution option and memory budgets, and outcome's pause map fix (b97f616).
//! Its `dxgi.dll` proxy, Wine check and test pad are left out, and so is its fix
//! for the stretched pages ("LOAD SAVED GAME?"): `larp-wide` has those with all
//! else that the title makes for 16:9.
//!
//! [`start`] reads (or creates) `uw-options.ini` in the given folder and
//! starts the in-memory patcher, which waits for the title image to be mapped.
//! A host that also patches the image calls [`defer_until_image_ready`] first
//! and then [`apply_now`] on its loader thread.
#![allow(unsafe_code, clippy::all)]
mod options;
mod patches;
mod sys;
mod tiles;
mod window;

use std::path::PathBuf;

use sys::{SetEnvironmentVariableW, wide};

fn set_env(k: &str, v: &str) {
    unsafe { SetEnvironmentVariableW(wide(k).as_ptr(), wide(v).as_ptr()) };
}

/// What [`start`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Started {
    /// When set, the host must use this resolution for the overlay plane.
    pub map_plane: Option<(u32, u32)>,
    /// The resolution the title is patched for, when one is set (res_x/res_y or auto_res).
    pub res: Option<(u32, u32)>,
    /// UI target including hud_scale and the pause map adjustment.
    pub ui: Option<(u32, u32)>,
    /// VODKA owns the heap, alias pool and back-buffer sizes.
    pub hosted: bool,
    /// True when memory patches were queued or the patcher thread started.
    pub patching: bool,
    /// The options file.
    pub ini: PathBuf,
}

fn resolve_options(custom: Option<(u32, u32)>, ini: impl FnOnce() -> options::Options) -> options::Options {
    if let Some(res) = custom {
        return options::Options { res: Some(res), hosted: true, ..Default::default() };
    }
    let o = ini();
    options::Options { hosted: patches::host_covers(&o), ..o }
}

/// Reads `uw-options.ini` in `dir` (created there on first start) and starts
/// the patcher and the borderless watcher it asks for. `game_dir` is the
/// title's folder, for the version check (its `MicrosoftGame.Config`).
/// Call once, before the title is mapped.
pub fn start(dir: PathBuf, game_dir: Option<PathBuf>) -> Started {
    start_at(dir, game_dir, None)
}

/// [`start`] uses VODKA's pools where they cover the ini settings. With
/// an explicit `custom` size, always use VODKA's pools and apply only
/// the resolution, aspect and UI patches at that size, for VODKA's own
/// Resolution option asking for a size the title does not list (3440x1440 or 16:10).
/// `uw-options.ini` is then neither read nor made, and the back-buffer
/// block, the render-target heaps and the page pool are left to VODKA
/// ([`options::Options::hosted`]).
pub fn start_at(dir: PathBuf, game_dir: Option<PathBuf>, custom: Option<(u32, u32)>) -> Started {
    let _ = std::fs::create_dir_all(&dir);
    let _ = sys::DIR.set(dir.clone());
    if let Some(game) = game_dir
        && std::env::var_os("VICTORY_GAME_DIR").is_none()
    {
        set_env("VICTORY_GAME_DIR", &game.to_string_lossy());
    }
    patches::restore_exe();
    let mut o = resolve_options(custom, options::options);
    let ui = patches::ui_size(&o);
    o.map_plane = map_plane(custom, ui, std::env::var("LARP_WIDE_MAP").as_deref() != Ok("0"));
    if o.disable_upscaling != options::DisableUpscaling::Off {
        set_env("VICTORY_RENDER_SCALE", "1");
    }
    let patching = patches::wanted(&o) && patches::GATE.start(o.clone());
    if o.borderless != options::Borderless::Off {
        let (mode, res) = (o.borderless, o.res);
        std::thread::Builder::new()
            .name("ultrawide-window".into())
            .spawn(move || window::borderless_watcher(mode, res))
            .ok();
    }
    Started { res: o.res, ui, map_plane: o.map_plane, hosted: o.hosted, patching, ini: dir.join("uw-options.ini") }
}

// Only the host's explicit resolution path owns both the plane and the map
// hooks. Keep independent ini configurations and standard outputs unchanged.
fn map_plane(custom: Option<(u32, u32)>, ui: Option<(u32, u32)>, enabled: bool) -> Option<(u32, u32)> {
    let (w, h) = custom?;
    let (sw, sh) = ui?;
    (enabled && h != 0 && u64::from(w) * 9 > u64::from(h) * 16
        && u64::from(sw) * u64::from(h) == u64::from(sh) * u64::from(w)
        && sw >= w && sh >= h).then_some((sw, sh))
}

#[test]
fn only_use_an_exact_wide_host_plane() {
    let res = Some((3440, 1440));
    let ui = Some((5160, 2160));
    assert_eq!(map_plane(res, ui, true), ui);
    assert_eq!(map_plane(res, ui, false), None);
    assert_eq!(map_plane(None, ui, true), None);
    assert_eq!(map_plane(res, Some((3840, 2160)), true), None);
    assert_eq!(map_plane(Some((1920, 1080)), Some((3840, 2160)), true), None);
}

/// Call before [`start_at`] to queue the options without spawning a memory
/// patcher. The window watcher and pre-load configuration are unaffected.
pub fn defer_until_image_ready() {
    patches::GATE.defer();
}

/// Apply queued patches synchronously, once, to the host's mapped title.
/// Call [`settle`] immediately afterwards, before installing any other hooks.
/// A protection error may leave a partial patch, so the host must stop loading.
///
/// # Safety
/// `base` must be the loaded title's base. The host must keep it mapped and
/// exclude other patchers and title execution for the duration of this call.
pub unsafe fn apply_now(base: usize) -> std::io::Result<()> {
    patches::GATE.apply_now(base)
}

/// VODKA: whether the patches [`start_at`] asked for are in the game, for
/// sizing memory from them: true once every patch of its list is written
/// (waiting while they are being written); otherwise false, and the
/// patcher then writes none for the rest of the run (no late patch to a
/// size the host has already gone without). Call once the game image is
/// loaded, before what depends on the answer.
pub fn settle() -> bool {
    patches::GATE.settle()
}

/// The size the UI is laid out at for a `res` output with the default
/// `hud_scale`, including the pause map adjustment, which the Series S
/// UI plane's target is sized to:
/// VODKA's back-buffer budget for a [`start_at`] `hosted` run makes room for it.
pub fn ui_size(res: (u32, u32)) -> (u32, u32) {
    let o = options::Options {
        res: Some(res),
        ..Default::default()
    };
    patches::ui_size(&o).unwrap_or(res)
}

#[cfg(test)]
mod tests {
    use super::{options, patches, resolve_options};

    #[test]
    fn toggle_path_is_hosted_while_preserving_ini_options() {
        let ini_opts = options::Options {
            res: Some((3440, 1440)),
            fov: Some(1.15),
            hud_scale: Some(0.8),
            loading_fill: true,
            hosted: false,
            ..Default::default()
        };
        let resolved = resolve_options(None, || ini_opts);
        assert!(resolved.hosted);
        assert_eq!(resolved.res, Some((3440, 1440)));
        assert_eq!(resolved.fov, Some(1.15));
        assert_eq!(resolved.hud_scale, Some(0.8));
        assert!(resolved.loading_fill);
        assert_eq!(patches::ui_size(&resolved), Some((6450, 2700)));
    }

    #[test]
    fn oversized_ui_keeps_the_mods_pools_and_scale() {
        let resolved = resolve_options(None, || options::Options {
            res: Some((5120, 2160)),
            hud_scale: Some(0.8),
            ..Default::default()
        });
        assert!(!resolved.hosted);
        assert_eq!(patches::ui_size(&resolved), Some((6400, 2700)));
    }

    #[test]
    fn explicit_hosted_size_ignores_ini_options() {
        let mut called = false;
        let resolved = resolve_options(Some((2560, 1600)), || {
            called = true;
            options::Options { res: Some((3440, 1440)), ..Default::default() }
        });
        assert!(!called);
        assert!(resolved.hosted);
        assert_eq!(resolved.res, Some((2560, 1600)));
        assert_eq!(resolved.hud_scale, None);
        assert_eq!(patches::ui_size(&resolved), Some((3840, 2400)));
    }
}
