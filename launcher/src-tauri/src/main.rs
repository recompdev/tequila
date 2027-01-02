#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio;
mod benchmark;
mod bindings;
mod budget;
mod config;
mod cpu_profile;
mod debug_vars;
mod devmode;
mod discord_rpc;
mod external;
mod flicker_test;
mod foreground;
mod game_state;
mod hardware;
mod journal;
mod marketplace;
mod migrate;
mod mods;
mod native;
mod notes_cache;
mod optiscaler_xefg;
mod pcinfo;
mod pcsetup;
#[cfg(windows)]
mod platform {
    pub(crate) mod windows;
    pub(crate) use windows::dll_search;
}
mod players;
mod playtime;
mod prepare;

#[cfg(not(test))]
mod process;
#[cfg(test)]
mod process {
    // Keep launch regressions next to the private command builder in test builds.
    include!("process.rs");
    mod tests_launch;
}
mod release_notes;
mod recomp;
mod report;
mod runtimes;
mod saves;
mod sessions;
mod settings;
mod shader_cache;
mod share;
mod profile;
mod support;
mod test_lock;
mod trophies;
mod updater;
mod version_switch;
mod xemfg;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
};

use anyhow::{Context, Result, ensure};
use config::{Config, LaunchOptions, validate_path};
use serde::{Deserialize, Serialize};
use settings::Values;
use tauri::{AppHandle, Listener, Manager, State, WindowEvent, async_runtime};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

#[derive(Clone)]
struct Launcher {
    base: PathBuf,
    operations: Arc<Mutex<()>>,
    settings_io: Arc<Mutex<()>>,
    runner: process::Runner,
    discord: discord_rpc::DiscordRpcService,
    playtime: playtime::Tracker,
    auto_play: bool,
    /// The launcher is shown in Chinese (`marketplace::marketplace_use_language`).
    market_in_chinese: Arc<std::sync::atomic::AtomicBool>,
}

type Reply<T> = std::result::Result<T, String>;

fn reply<T>(result: Result<T>) -> Reply<T> {
    result.map_err(|error| format!("{error:#}"))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Bootstrap {
    app_version: String,
    config: Config,
    config_path: PathBuf,
    default_launch: LaunchOptions,
    definitions: Vec<settings::Definition>,
    notice: Option<String>,
    playtime: playtime::PlaytimeSnapshot,
    auto_play: bool,
    /// The player went back to this version: a newer one is not announced at the start.
    chosen_version: bool,
    /// The version that was switched to and did not start, for which this one is back.
    failed_version: Option<String>,
    /// The player had the classic version, and this release has none: to be said once.
    left_classic: bool,
    /// RecompLauncher installs and updates this copy, and chose its folders ([`recomp`]).
    managed: bool,
    /// It keeps the saves in its own folder, that has none, and there are some where this launcher had them before.
    saves_left_behind: bool,
}

/// Takes over what the game's own menu changed since the last start, and what an older version kept elsewhere.
fn settle(base: &Path, config: &mut Config) {
    // The choice made in the game's menu is shown, and saved, so that the next save is no change of it.
    if config.follow_pad_menu().unwrap_or(false)
        && let Err(error) = config.save(base)
    {
        eprintln!("launcher: the controller combination could not be saved: {error:#}");
    }
    if config.follow_steady_light().unwrap_or(false)
        && let Err(error) = config.save(base)
    {
        eprintln!("launcher: Steady Indirect Light could not be saved: {error:#}");
    }
    // (Left as it is where the settings cannot be written: the game still gets the variable.)
    let moved = config::data_dir(&config.paths.data_dir)
        .and_then(|dir| settings::take_over_rr_force(&dir, &mut config.launch));
    match moved {
        Ok(true) => {
            if let Err(error) = config.save(base) {
                eprintln!("launcher: Force Ray Reconstruction could not be saved: {error:#}");
            }
        }
        Ok(false) => {}
        Err(error) => eprintln!("launcher: Force Ray Reconstruction stays a switch of its own: {error:#}"),
    }
}

#[tauri::command]
fn bootstrap(state: State<'_, Launcher>) -> Bootstrap {
    let _lock = state.settings_io.lock().unwrap();
    let mut left_classic = false;
    let (config, notice) = match Config::load(&state.base) {
        Ok(mut config) => {
            if config.launch.left_classic {
                config.launch.left_classic = false;
                match config.save(&state.base) {
                    Ok(()) => left_classic = true,
                    Err(error) => eprintln!("launcher: that the classic version is gone is not said: {error:#}"),
                }
            }
            settle(&state.base, &mut config);
            (config, None)
        }
        Err(error) => (Config::initial(&state.base), Some(format!("{error:#}"))),
    };
    Bootstrap {
        app_version: updater::CURRENT_VERSION.to_owned(),
        config,
        config_path: state.base.join("launcher-config.json"),
        default_launch: LaunchOptions::default(),
        definitions: settings::definitions(),
        notice,
        playtime: state.playtime.snapshot(),
        auto_play: state.auto_play,
        chosen_version: version_switch::is_chosen(&state.base),
        failed_version: version_switch::failed_version(std::env::args_os()),
        left_classic,
        managed: recomp::host().is_some(),
        saves_left_behind: recomp::data().is_some_and(saves::left_behind),
    }
}

#[tauri::command]
fn get_playtime(state: State<'_, Launcher>) -> playtime::PlaytimeSnapshot {
    state.playtime.snapshot()
}

// `(async)` = off the window's own thread, here and below. These read and write files (each save waits for the disk) or
// ask Windows about the card: on a busy PC that takes seconds, and the window did not move or close meanwhile. The page
// already waits for one save before it asks for the next.
#[tauri::command(async)]
fn hardware_info(state: State<'_, Launcher>) -> hardware::Hardware {
    let mut hw = hardware::detect();
    hw.developer_mode_tip = devmode::tip(hw.vendor_id);
    let _lock = state.settings_io.lock().unwrap();
    // Read a snapshot without running config migrations during hardware detection.
    let config = match fs::read(state.base.join("launcher-config.json")) {
        Ok(bytes) => serde_json::from_slice::<Config>(&bytes).ok().map(|mut config| {
            recomp::impose(&mut config);
            config
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(Config::initial(&state.base)),
        Err(_) => None,
    };
    if let Some(config) = config {
        let values = settings::load(&config.paths.data_dir).unwrap_or_default();
        let in_file = Some(&config.paths.data_dir).filter(|dir| dir.is_absolute()).and_then(|dir| settings::chosen_resolution(dir).ok()?);
        hw.estimated_vram_mib = Some(budget::estimate(&hw, &config, &values, in_file.as_deref()));
    }
    hw
}

#[tauri::command]
fn check_path(key: String, path: PathBuf) -> Reply<()> {
    reply(validate_path(&key, &path))
}

/// What the Debug tab's text comes to: the variables a start sets, and the lines it cannot take.
#[tauri::command]
fn read_debug_vars(text: String) -> debug_vars::Read {
    process::debug_vars(&text)
}

#[tauri::command(async)]
fn save_config(state: State<'_, Launcher>, mut config: Config) -> Reply<Option<String>> {
    recomp::keep_folders(&mut config);
    let _lock = state.settings_io.lock().unwrap();
    reply(config.save(&state.base))?;
    // Saved either way. The page is told when OptiScaler is off and its files would not go.
    let mut left_behind = None;
    if let Ok(root) = process::runtime_dir(&config.paths.larp_exe) {
        if let Some(warning) = process::sync_optiscaler_xefg(&root, &config, hardware::detect().vendor_id) {
            eprintln!("OptiScaler XeFG: {warning}");
            left_behind = (!config.launch.optiscaler_xefg).then_some(warning);
        }
    }
    state.discord.update_config(config.discord);
    Ok(left_behind)
}

/// The controller combination as it is now, after the game's menu may have changed it: `(on, combination)`, or nothing new.
#[tauri::command(async)]
fn sync_pad_menu(state: State<'_, Launcher>) -> Reply<Option<(bool, String)>> {
    let _lock = state.settings_io.lock().unwrap();
    let mut config = reply(Config::load(&state.base))?;
    if !reply(config.follow_pad_menu())? {
        return Ok(None);
    }
    reply(config.save(&state.base))?;
    Ok(Some((config.launch.pad_menu, config.launch.pad_menu_chord)))
}

/// Steady Indirect Light as it is now, after the game's menu may have changed it, or nothing new.
#[tauri::command(async)]
fn sync_steady_light(state: State<'_, Launcher>) -> Reply<Option<bool>> {
    let _lock = state.settings_io.lock().unwrap();
    let mut config = reply(Config::load(&state.base))?;
    if !reply(config.follow_steady_light())? {
        return Ok(None);
    }
    reply(config.save(&state.base))?;
    Ok(Some(config.launch.steady_light))
}

#[tauri::command]
fn discord_rpc_status(state: State<'_, Launcher>) -> discord_rpc::RpcStatus {
    state.discord.status()
}

#[tauri::command]
fn open_discord_regions(state: State<'_, Launcher>) -> Reply<()> {
    reply((|| {
        let path = state.base.join("discord-regions.json");
        if !path.is_file() {
            let template = "[\n  {\n    \"name\": \"Example District\",\n    \"parent\": \"Vice City\",\n    \"rect\": [-500.0, -500.0, 500.0, 500.0]\n  }\n]\n";
            fs::write(&path, template).context("Creating discord-regions.json")?;
        }
        process::show_in_folder(&path).context("Opening discord-regions.json")
    })())
}

#[tauri::command(async)]
fn ps5_pro_preset_values() -> Reply<Values> {
    reply(settings::ps5_pro_preset_values())
}

#[tauri::command(async)]
fn ps5_pro_rt_preset_values() -> Reply<Values> {
    reply(settings::ps5_pro_rt_preset_values())
}

/// The page says how it looks: Liquid Glass has round corners cut out of the window, Classic the frame Windows gives it.
#[tauri::command]
fn launcher_look(window: tauri::WebviewWindow, classic: bool) -> Reply<()> {
    reply(window.set_shadow(classic).map_err(Into::into))?;
    #[cfg(windows)]
    {
        CLASSIC_LOOK.store(classic, std::sync::atomic::Ordering::Relaxed);
        round_launcher(reply(window.hwnd().map_err(Into::into))?.0.cast());
    }
    Ok(())
}

#[tauri::command(async)]
fn share_game_profile(state: State<'_, Launcher>, profile: profile::Profile) -> Reply<()> {
    let _lock = state.settings_io.lock().unwrap();
    reply(profile::copy(&state.base, profile))
}

#[tauri::command(async)]
fn read_game_profile(path: PathBuf, current: profile::Profile) -> Reply<profile::Profile> {
    reply(profile::read(&path, current))
}

#[tauri::command(async)]
fn export_settings(state: State<'_, Launcher>, path: PathBuf, data_dir: PathBuf, launch: LaunchOptions) -> Reply<()> {
    let _lock = state.settings_io.lock().unwrap();
    reply(config::data_dir(&data_dir).and_then(|dir| share::export(&path, &dir, &launch)))
}

#[tauri::command(async)]
fn import_settings(
    state: State<'_, Launcher>,
    path: PathBuf,
    data_dir: PathBuf,
    config: Config,
) -> Reply<share::Imported> {
    let _lock = state.settings_io.lock().unwrap();
    reply(config::data_dir(&data_dir).and_then(|dir| share::import(&state.base, &path, &dir, config)))
}

#[tauri::command(async)]
fn load_settings(state: State<'_, Launcher>, data_dir: PathBuf) -> Reply<Values> {
    let _lock = state.settings_io.lock().unwrap();
    reply(config::data_dir(&data_dir).and_then(|dir| settings::load(&dir)))
}

/// The Resolution chosen in the game's menu, which counts while the launcher's is on Auto.
#[tauri::command(async)]
fn chosen_resolution(state: State<'_, Launcher>, data_dir: PathBuf) -> Reply<Option<String>> {
    let _lock = state.settings_io.lock().unwrap();
    reply(config::data_dir(&data_dir).and_then(|dir| settings::chosen_resolution(&dir)))
}

#[tauri::command(async)]
fn save_settings(state: State<'_, Launcher>, data_dir: PathBuf, changes: Values) -> Reply<Values> {
    let _lock = state.settings_io.lock().unwrap();
    reply(config::data_dir(&data_dir).and_then(|dir| settings::save(&dir, &changes)))
}

#[tauri::command(async)]
fn has_settings_backup(state: State<'_, Launcher>, data_dir: PathBuf) -> Reply<bool> {
    let _lock = state.settings_io.lock().unwrap();
    reply(config::data_dir(&data_dir).and_then(|dir| settings::has_settings_backup(&dir)))
}

#[tauri::command(async)]
fn apply_ps5_pro_preset(state: State<'_, Launcher>, data_dir: PathBuf) -> Reply<Values> {
    let _lock = state.settings_io.lock().unwrap();
    reply(config::data_dir(&data_dir).and_then(|dir| settings::apply_ps5_pro_preset(&dir)))
}

#[tauri::command(async)]
fn apply_ps5_pro_rt_preset(state: State<'_, Launcher>, data_dir: PathBuf) -> Reply<Values> {
    let _lock = state.settings_io.lock().unwrap();
    reply(config::data_dir(&data_dir).and_then(|dir| settings::apply_ps5_pro_rt_preset(&dir)))
}

#[tauri::command(async)]
fn apply_console_preset(state: State<'_, Launcher>, data_dir: PathBuf, console: String) -> Reply<Values> {
    let _lock = state.settings_io.lock().unwrap();
    reply(config::data_dir(&data_dir).and_then(|dir| settings::apply_console_preset(&dir, &console)))
}

#[tauri::command(async)]
fn reset_settings(state: State<'_, Launcher>, data_dir: PathBuf, launch_too: bool) -> Reply<Option<Values>> {
    let _lock = state.settings_io.lock().unwrap();
    reply(config::data_dir(&data_dir).and_then(|dir| settings::reset(&dir, launch_too)))
}

#[tauri::command(async)]
fn restore_settings_backup(state: State<'_, Launcher>, data_dir: PathBuf) -> Reply<Values> {
    let _lock = state.settings_io.lock().unwrap();
    reply(config::data_dir(&data_dir).and_then(|dir| settings::restore_settings_backup(&dir)))
}

#[tauri::command(async)]
fn load_bindings(
    state: State<'_, Launcher>,
    bindings_path: PathBuf,
    game_dir: PathBuf,
) -> Reply<bindings::BindingsPayload> {
    let _lock = state.settings_io.lock().unwrap();
    let target = bindings::resolve_path(&bindings_path, &game_dir, &state.base);
    reply(bindings::load(&target, config::third_party_bindings()))
}

#[tauri::command(async)]
fn save_bindings(
    state: State<'_, Launcher>,
    bindings_path: PathBuf,
    game_dir: PathBuf,
    bindings: bindings::Bindings,
) -> Reply<bindings::BindingsPayload> {
    let _lock = state.settings_io.lock().unwrap();
    let target = bindings::resolve_path(&bindings_path, &game_dir, &state.base);
    reply(bindings::save(&target, bindings))
}

#[tauri::command(async)]
fn reset_bindings(
    state: State<'_, Launcher>,
    bindings_path: PathBuf,
    game_dir: PathBuf,
) -> Reply<bindings::BindingsPayload> {
    let _lock = state.settings_io.lock().unwrap();
    let target = bindings::resolve_path(&bindings_path, &game_dir, &state.base);
    reply(bindings::save(&target, bindings::Bindings::default()))
}

#[tauri::command]
fn start_process(
    app: AppHandle,
    state: State<'_, Launcher>,
    config: Config,
    kind: process::Kind,
    changes: Values,
    benchmark: Option<bool>,
) -> Reply<()> {
    let _operation = state
        .operations
        .try_lock()
        .map_err(|_| "Another launcher operation is in progress".to_owned())?;
    let _settings = state.settings_io.lock().unwrap();
    reply(state.runner.start(app, &state.base, config, kind, changes, benchmark.unwrap_or(false), None))
}

/// Whether this is a closed test whose password has not been entered yet.
#[tauri::command]
fn test_locked(state: State<'_, Launcher>) -> bool {
    test_lock::locked(&state.base)
}

#[tauri::command(async)]
fn unlock_test(state: State<'_, Launcher>, password: String) -> Reply<bool> {
    reply(test_lock::unlock(&state.base, &password))
}

/// Off the main thread: the player's data is copied first.
#[tauri::command]
async fn start_flicker_test(
    app: AppHandle,
    state: State<'_, Launcher>,
    config: Config,
    scene_path: Option<PathBuf>,
    scene_ids: Option<Vec<String>>,
    length_scale: Option<f32>,
) -> Reply<()> {
    let state = state.inner().clone();
    async_runtime::spawn_blocking(move || {
        let _operation = state
            .operations
            .try_lock()
            .map_err(|_| "Another launcher operation is in progress".to_owned())?;
        let _settings = state.settings_io.lock().unwrap();
        let request = flicker_test::Request { scene: scene_path, scene_ids, length_scale };
        reply(state.runner.start(app, &state.base, config, process::Kind::Play, Values::default(), false, Some(&request)))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
fn stop_process(state: State<'_, Launcher>) -> Reply<()> {
    reply(state.runner.stop())
}

#[tauri::command]
fn preview_launch_command(
    state: State<'_, Launcher>,
    config: Config,
) -> Reply<process::LaunchCommandPreview> {
    reply(process::preview_launch_command(&config, &state.base))
}

#[tauri::command]
fn create_direct_shortcut() -> Reply<String> {
    reply(create_desktop_play_shortcut())
}

#[cfg(windows)]
fn create_desktop_play_shortcut() -> Result<String> {
    let exe = std::env::current_exe().context("Locating current launcher executable")?;
    let desktop = desktop_dir()?;
    let link_path = desktop.join("TEQUILA (Direct Launch).lnk");
    create_shortcut_at(&link_path, &exe, "--play")?;
    Ok(link_path.display().to_string())
}

#[cfg(not(windows))]
fn create_desktop_play_shortcut() -> Result<String> {
    anyhow::bail!("Desktop shortcuts are only supported on Windows")
}

#[cfg(windows)]
fn desktop_dir() -> Result<PathBuf> {
    use windows::Win32::{
        System::Com::CoTaskMemFree,
        UI::Shell::{FOLDERID_Desktop, KF_FLAG_DEFAULT, SHGetKnownFolderPath},
    };
    // SAFETY: `SHGetKnownFolderPath` allocates a wide string freed via `CoTaskMemFree`.
    unsafe {
        let raw = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None)
            .context("Locating Windows Desktop folder")?;
        let text = raw.to_string().context("Decoding Desktop path");
        CoTaskMemFree(Some(raw.0.cast()));
        Ok(PathBuf::from(text?))
    }
}

#[cfg(windows)]
fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{unc}"))
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

#[cfg(windows)]
fn create_shortcut_at(link_path: &Path, target_exe: &Path, args: &str) -> Result<()> {
    if let Some(parent) = link_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)
            .with_context(|| format!("Creating shortcut folder {}", parent.display()))?;
    }
    let link = strip_verbatim_prefix(link_path);
    let target = strip_verbatim_prefix(target_exe);
    let arguments = args.to_owned();
    std::thread::spawn(move || -> Result<()> {
        use std::os::windows::ffi::OsStrExt;
        use windows::{
            Win32::{
                System::Com::{
                    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance,
                    CoInitializeEx, CoUninitialize, IPersistFile,
                },
                UI::Shell::{IShellLinkW, ShellLink},
            },
            core::{Interface, PCWSTR},
        };
        let to_wide = |s: &std::ffi::OsStr| -> Vec<u16> {
            s.encode_wide().chain(Some(0)).collect()
        };
        let target_w = to_wide(target.as_os_str());
        let args_w = to_wide(std::ffi::OsStr::new(&arguments));
        let desc_w = to_wide(std::ffi::OsStr::new("Launch TEQUILA directly into the game"));
        let work_dir = target.parent().unwrap_or_else(|| Path::new(""));
        let work_w = to_wide(work_dir.as_os_str());
        let link_w = to_wide(link.as_os_str());
        // SAFETY: dedicated thread initializes STA COM, creates ShellLink, saves `.lnk`, and uninitializes COM.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED)
                .ok()
                .context("Initializing COM for shortcut creation")?;
            let result = (|| -> Result<()> {
                let shell_link: IShellLinkW =
                    CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
                        .context("Creating Windows ShellLink object")?;
                shell_link
                    .SetPath(PCWSTR(target_w.as_ptr()))
                    .context("Setting shortcut target")?;
                shell_link
                    .SetArguments(PCWSTR(args_w.as_ptr()))
                    .context("Setting shortcut arguments")?;
                shell_link
                    .SetDescription(PCWSTR(desc_w.as_ptr()))
                    .context("Setting shortcut description")?;
                if !work_dir.as_os_str().is_empty() {
                    shell_link
                        .SetWorkingDirectory(PCWSTR(work_w.as_ptr()))
                        .context("Setting shortcut working directory")?;
                }
                shell_link
                    .SetIconLocation(PCWSTR(target_w.as_ptr()), 0)
                    .context("Setting shortcut icon")?;
                let persist: IPersistFile = shell_link
                    .cast()
                    .context("Querying IPersistFile on ShellLink")?;
                persist
                    .Save(PCWSTR(link_w.as_ptr()), true)
                    .with_context(|| format!("Saving shortcut to {}", link.display()))?;
                Ok(())
            })();
            CoUninitialize();
            result
        }
    })
    .join()
    .map_err(|_| anyhow::anyhow!("Shortcut thread panicked"))?
}

#[cfg(all(windows, test))]
#[test]
fn creates_direct_launch_lnk_file() {
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        Win32::{
            Storage::FileSystem::WIN32_FIND_DATAW,
            System::Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance,
                CoInitializeEx, CoUninitialize, IPersistFile, STGM_READ,
            },
            UI::Shell::{IShellLinkW, ShellLink},
        },
        core::{Interface, PCWSTR},
    };

    let dir = tempfile::tempdir().unwrap();
    let tricky = dir.path().join("O'Neil \u{2018}Test\u{2019} $var `tick café_日本語");
    fs::create_dir_all(&tricky).unwrap();
    let target = tricky.join("tequila-launcher.exe");
    fs::write(&target, b"MZ").unwrap();
    let lnk = tricky.join("TEQUILA (Direct Launch).lnk");
    let verbatim_target = PathBuf::from(format!(r"\\?\{}", target.display()));
    create_shortcut_at(&lnk, &verbatim_target, "--play").unwrap();
    let meta = fs::metadata(&lnk).unwrap();
    assert!(meta.is_file() && meta.len() > 64);

    // Read the `.lnk` back via COM to confirm exact Unicode target and `--play` args.
    let link_w: Vec<u16> = lnk.as_os_str().encode_wide().chain(Some(0)).collect();
    let (resolved_path, resolved_args) = std::thread::spawn(move || -> (String, String) {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
            let shell_link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            let persist: IPersistFile = shell_link.cast().unwrap();
            persist.Load(PCWSTR(link_w.as_ptr()), STGM_READ).unwrap();
            let mut path_buf = [0u16; 1024];
            let mut find_data = WIN32_FIND_DATAW::default();
            shell_link.GetPath(&mut path_buf, &mut find_data, 0).unwrap();
            let mut args_buf = [0u16; 256];
            shell_link.GetArguments(&mut args_buf).unwrap();
            CoUninitialize();
            let to_str = |buf: &[u16]| {
                let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                String::from_utf16_lossy(&buf[..len])
            };
            (to_str(&path_buf), to_str(&args_buf))
        }
    })
    .join()
    .unwrap();
    assert_eq!(resolved_args, "--play");
    assert!(
        !resolved_path.starts_with(r"\\?\")
            && resolved_path.eq_ignore_ascii_case(&target.display().to_string()),
        "got {resolved_path:?}, expected {:?}",
        target.display()
    );
}

#[tauri::command]
async fn runtime_status(larp_exe: PathBuf) -> Reply<Vec<runtimes::Status>> {
    async_runtime::spawn_blocking(move || {
        let root = process::runtime_dir(&larp_exe).ok();
        runtimes::list(root.as_deref())
    })
    .await
    .map_err(|error| error.to_string())
}

fn runtime_operation(
    state: &Launcher,
    exe: &Path,
    action: impl FnOnce(&Path) -> Result<()>,
) -> Result<Vec<runtimes::Status>> {
    let _operation = state
        .operations
        .try_lock()
        .map_err(|_| anyhow::anyhow!("Another launcher operation is in progress"))?;
    ensure!(
        !state.runner.busy(),
        "Stop the current LARP operation before installing runtimes"
    );
    native::none_runs()?;
    let root = process::runtime_dir(exe)?;
    action(&root)?;
    if let Ok(config) = Config::load(&state.base) {
        if config.launch.optiscaler_xefg {
            if let Some(warning) = process::sync_optiscaler_xefg(&root, &config, hardware::detect().vendor_id) {
                eprintln!("OptiScaler XeFG: {warning}");
            }
        } else {
            process::renew_xemfg_pair(&root, &config);
        }
    }
    Ok(runtimes::list(Some(&root)))
}

#[tauri::command]
async fn install_runtimes(
    app: AppHandle,
    state: State<'_, Launcher>,
    larp_exe: PathBuf,
    id: Option<String>,
) -> Reply<Vec<runtimes::Status>> {
    let state = state.inner().clone();
    async_runtime::spawn_blocking(move || {
        let optiscaler_xefg_active = Config::load(&state.base)
            .is_ok_and(|config| config.launch.optiscaler_xefg);
        reply(runtime_operation(&state, &larp_exe, |root| {
            runtimes::install(&app, root, id.as_deref(), optiscaler_xefg_active)
        }))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn import_runtime(
    app: AppHandle,
    state: State<'_, Launcher>,
    larp_exe: PathBuf,
    id: String,
    files: Vec<PathBuf>,
) -> Reply<Vec<runtimes::Status>> {
    let state = state.inner().clone();
    async_runtime::spawn_blocking(move || {
        reply(runtime_operation(&state, &larp_exe, |root| {
            runtimes::import(&app, root, &id, &files)
        }))
    })
    .await
    .map_err(|error| error.to_string())?
}

/// "Allow dev updates" as it is saved now.
fn allow_dev_updates(state: &Launcher) -> bool {
    let _lock = state.settings_io.lock().unwrap();
    saved_allow_dev_updates(&state.base)
}

/// Nothing saved yet: the default. A file that does not read allows nothing, and neither does the old default
/// (on) in a file that is not reviewed yet.
fn saved_allow_dev_updates(base: &Path) -> bool {
    match fs::read(base.join("launcher-config.json")) {
        Ok(bytes) => Config::parse_saved(&bytes).is_ok_and(|config| {
            config.launch.allow_dev_updates && config.launch.dev_updates_reviewed
        }),
        Err(error) => {
            error.kind() == std::io::ErrorKind::NotFound && LaunchOptions::default().allow_dev_updates
        }
    }
}

#[test]
fn dev_updates_are_allowed_only_where_the_player_turned_them_on() {
    let tmp = tempfile::tempdir().unwrap();
    assert!(!saved_allow_dev_updates(tmp.path()));
    for (saved, allowed) in [
        (r#"{}"#, false),
        (r#"{"launch":{"vsync":true}}"#, false),
        (r#"{"launch":{"allowDevUpdates":true}}"#, false),
        (r#"{"launch":{"allowDevUpdates":true,"devUpdatesReviewed":true}}"#, true),
        (r#"{"launch":{"allowDevUpdates":false}}"#, false),
        (r#"{"launch":{"allowDevUpdates":fal"#, false),
    ] {
        fs::write(tmp.path().join("launcher-config.json"), saved).unwrap();
        assert_eq!(saved_allow_dev_updates(tmp.path()), allowed, "{saved}");
    }
}

/// A build for testing alone (`TEQUILA_TEST_BUILD` set while it is made) never replaces itself or anything else.
fn ensure_updates() -> Reply<()> {
    if option_env!("TEQUILA_TEST_BUILD").is_some() { Err("This test build does not update.".into()) } else { Ok(()) }
}

#[tauri::command]
async fn check_update(state: State<'_, Launcher>) -> Reply<updater::UpdateInfo> {
    ensure_updates()?;
    let state = state.inner().clone();
    async_runtime::spawn_blocking(move || reply(updater::check(allow_dev_updates(&state))))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn install_update(
    app: AppHandle,
    state: State<'_, Launcher>,
    larp_exe: PathBuf,
) -> Reply<updater::UpdateInfo> {
    ensure_updates()?;
    let state = state.inner().clone();
    async_runtime::spawn_blocking(move || {
        reply((|| {
            let _operation = state
                .operations
                .try_lock()
                .map_err(|_| anyhow::anyhow!("Another launcher operation is in progress"))?;
            ensure!(
                !state.runner.busy(),
                "Stop TEQUILA before installing an update"
            );
            native::none_runs()?;
            if let Some(folder) = native::folder(&larp_exe) {
                native::stop_later(&folder)?;
            }
            updater::install_and_restart(&app, &state.base, &larp_exe, allow_dev_updates(&state))
        })())
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Downloads files of this version that an older launcher left out when it installed it. True: some were added.
#[tauri::command]
async fn complete_release(larp_exe: PathBuf) -> Reply<bool> {
    ensure_updates()?;
    async_runtime::spawn_blocking(move || reply(updater::complete_release(&larp_exe)))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn list_releases(
    state: State<'_, Launcher>,
    for_menu: Option<bool>,
    again: Option<bool>,
) -> Reply<updater::ReleaseList> {
    let state = state.inner().clone();
    let look = updater::Look::new(true, again.unwrap_or(false));
    async_runtime::spawn_blocking(move || {
        let allow = allow_dev_updates(&state);
        updater::list_releases(allow, for_menu.unwrap_or(false), look, || release_notes::known_releases(allow))
    })
    .await
    .map_err(|error| error.to_string())
}

#[tauri::command]
async fn install_release(
    app: AppHandle,
    state: State<'_, Launcher>,
    larp_exe: PathBuf,
    tag: String,
    asset_url: String,
    checksums_url: String,
    from_menu: Option<bool>,
) -> Reply<updater::UpdateInfo> {
    ensure_updates()?;
    let state = state.inner().clone();
    async_runtime::spawn_blocking(move || {
        reply((|| {
            let _operation = state
                .operations
                .try_lock()
                .map_err(|_| anyhow::anyhow!("Another launcher operation is in progress"))?;
            ensure!(
                !state.runner.busy(),
                "Stop TEQUILA before switching versions"
            );
            native::none_runs()?;
            if let Some(folder) = native::folder(&larp_exe) {
                native::stop_later(&folder)?;
            }
            updater::install_release(
                &app,
                &state.base,
                &larp_exe,
                tag,
                asset_url,
                checksums_url,
                allow_dev_updates(&state),
                from_menu.unwrap_or(false),
            )
        })())
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Community links the launcher may open. Only these fixed URLs are accepted.
const COMMUNITY_LINKS: &[(&str, &str)] = &[
    ("bmc", "https://buymeacoffee.com/recompdev"),
    ("kofi", "https://buymeacoffee.com/recompdev"),
    ("fluxer", "https://fluxer.gg/bRXXJq3X"),
    ("larpcity-releases", "https://github.com/larpcity/larp/releases"),
    // The last version with Classic, for cards that cannot run the native one.
    ("legacy", "https://github.com/recompdev/tequila/releases"),
    ("nvidia-driver", "https://www.nvidia.com/en-us/geforce/drivers/"),
    ("discord-dev", "https://discord.com/developers/applications"),
    // Shown on the Mods page in Chinese only (src/mods/community.js).
    ("vre-zh", "https://vreone.cn/"),
    // Runtimes: ANR is the player's own download (runtimes.rs, `Source::ByHand`).
    ("anr", "https://github.com/apex-compute/ANR/releases/tag/v0.2.0"),
];

/// The folder `tequila.exe` runs from (its runtimes, the MFG ini), or the
/// launcher's own folder when tequila.exe is not chosen yet.
fn runtime_root(state: &Launcher, config: &Config) -> PathBuf {
    process::runtime_dir(&config.paths.larp_exe).unwrap_or_else(|_| state.base.clone())
}

#[tauri::command]
async fn pc_checks(
    state: State<'_, Launcher>,
    config: Config,
    console: String,
    texture: String,
    upscaler: Option<String>,
    upscaler_mode: Option<String>,
) -> Reply<Vec<pcsetup::Check>> {
    let root = runtime_root(&state, &config);
    async_runtime::spawn_blocking(move || {
        pcsetup::run_checks(
            &config,
            &root,
            &console,
            &texture,
            upscaler.as_deref().unwrap_or(""),
            upscaler_mode.as_deref().unwrap_or(""),
        )
    })
    .await
    .map_err(|error| error.to_string())
}

/// The row of PC Setup about the game folder alone: it takes no time, unlike the others.
#[tauri::command]
async fn check_game_folder(game_dir: PathBuf) -> Reply<pcsetup::Check> {
    async_runtime::spawn_blocking(move || pcsetup::check_game_files(&game_dir))
        .await
        .map_err(|error| error.to_string())
}

#[tauri::command]
async fn pc_fix(state: State<'_, Launcher>, config: Config, id: String) -> Reply<String> {
    let root = runtime_root(&state, &config);
    let result = async_runtime::spawn_blocking(move || pcsetup::apply(&id, &config, &root))
        .await
        .map_err(|error| error.to_string())?;
    reply(result)
}

#[tauri::command]
async fn native_state(config: Config) -> Reply<native::State> {
    async_runtime::spawn_blocking(move || reply(native::state(&config)))
        .await
        .map_err(|error| error.to_string())?
}

/// Whether a game runs: this launcher's, or one it did not start. The page rests while one does.
#[tauri::command(async)]
fn game_running(state: State<'_, Launcher>) -> bool {
    match state.runner.kind() {
        Some(process::Kind::Play) => true,
        // (That `tequila.exe` is at work for the launcher.)
        Some(_) => native::running(),
        None => game_state::sample(None, None).is_some(),
    }
}

#[tauri::command(async)]
fn mfg_status(config: Config) -> process::MfgStatus {
    process::mfg_status(&config)
}

/// What OptiScaler and MFG-Unlocker have in their own files, for the frame generation page.
#[tauri::command(async)]
fn external_settings(state: State<'_, Launcher>, config: Config) -> external::External {
    let _lock = state.settings_io.lock().unwrap();
    external::load(&config)
}

#[tauri::command(async)]
fn save_external_setting(state: State<'_, Launcher>, config: Config, id: String, value: String) -> Reply<external::External> {
    let _lock = state.settings_io.lock().unwrap();
    reply((|| {
        // (The tools write their files too while a game runs, and would take this back.)
        let busy = state.runner.kind().is_some() || game_state::sample(None, None).is_some();
        ensure!(!busy, "Close the game first: while it runs, change this in the tool's own menu.");
        external::save(&config, &id, &value)
    })())
}

/// Deletes what the native version made from the game's files. Returns the bytes freed.
#[tauri::command]
async fn clean_native(state: State<'_, Launcher>, config: Config) -> Reply<u64> {
    let state = state.inner().clone();
    async_runtime::spawn_blocking(move || {
        reply((|| {
            let _operation = state
                .operations
                .try_lock()
                .map_err(|_| anyhow::anyhow!("Another launcher operation is in progress"))?;
            ensure!(!state.runner.busy(), "Stop TEQUILA before deleting its files");
            native::clean(&config)
        })())
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Deletes the shaders and pipelines both versions of the game keep. Saves, settings and mods stay.
#[tauri::command]
async fn clear_shader_cache(state: State<'_, Launcher>, config: Config) -> Reply<shader_cache::Cleared> {
    let state = state.inner().clone();
    async_runtime::spawn_blocking(move || {
        reply((|| {
            let _operation = state
                .operations
                .try_lock()
                .map_err(|_| anyhow::anyhow!("Another launcher operation is in progress"))?;
            ensure!(!state.runner.busy(), "Stop TEQUILA before clearing the shader cache");
            shader_cache::clear(&config)
        })())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
fn find_saves(data_dir: PathBuf, extra: Option<PathBuf>) -> Vec<pcsetup::SaveSource> {
    pcsetup::find_saves(&data_dir, extra.as_deref())
}

#[derive(Clone, Copy)]
enum SaveAccess {
    Inspect,
    Replace,
}

// Take the same lock as start_process *before* checking the runner. Keep it
// through promotion and rollback. Readers must not see a half-finished swap.
fn with_saves<T>(state: &Launcher, access: SaveAccess, action: impl FnOnce() -> Result<T>) -> Result<T> {
    let _operation = state
        .operations
        .try_lock()
        .map_err(|_| anyhow::anyhow!("Another launcher operation is in progress"))?;
    if matches!(access, SaveAccess::Replace) {
        ensure!(!state.runner.busy(), "Stop TEQUILA before replacing saves");
        // (Also one that an earlier launcher started.)
        native::none_runs()?;
    }
    action()
}

#[test]
fn save_replacement_excludes_launch_and_scan_until_rollback_finishes() {
    let state = Launcher {
        base: PathBuf::new(),
        operations: Arc::default(),
        settings_io: Arc::default(),
        runner: process::Runner::default(),
        discord: discord_rpc::DiscordRpcService::inert(),
        playtime: playtime::Tracker::load(PathBuf::new()),
        auto_play: false,
        market_in_chinese: Arc::default(),
    };
    let result: Result<()> = with_saves(&state, SaveAccess::Replace, || {
        assert!(state.operations.try_lock().is_err());
        for access in [SaveAccess::Inspect, SaveAccess::Replace] {
            assert!(with_saves(&state, access, || Ok(())).is_err());
        }
        anyhow::bail!("simulated rollback")
    });
    assert!(result.is_err());
    with_saves(&state, SaveAccess::Inspect, || Ok(())).unwrap();
}

async fn save_operation<T: Send + 'static>(
    state: State<'_, Launcher>,
    access: SaveAccess,
    action: impl FnOnce(&Launcher) -> Result<T> + Send + 'static,
) -> Reply<T> {
    let state = state.inner().clone();
    async_runtime::spawn_blocking(move || reply(with_saves(&state, access, || action(&state))))
        .await
        .map_err(|error| error.to_string())?
}

#[tauri::command]
async fn discover_external_saves(
    state: State<'_, Launcher>,
    data_dir: PathBuf,
    larp_exe: Option<PathBuf>,
    extra: Option<PathBuf>,
) -> Reply<saves::Scan> {
    save_operation(state, SaveAccess::Inspect, move |state| {
        let root = larp_exe.as_deref().and_then(Path::parent).unwrap_or(&state.base);
        saves::scan_save_sources(&data_dir, root, extra.as_slice())
    })
    .await
}

#[tauri::command]
async fn import_external_save(state: State<'_, Launcher>, source: PathBuf, data_dir: PathBuf) -> Reply<String> {
    save_operation(state, SaveAccess::Replace, move |_| {
        saves::import_saves_universal(&source, &data_dir)
    })
    .await
}

#[tauri::command]
async fn list_save_backups(state: State<'_, Launcher>, data_dir: PathBuf) -> Reply<Vec<saves::Backup>> {
    save_operation(state, SaveAccess::Inspect, move |_| saves::list_save_backups(&data_dir)).await
}

#[tauri::command]
async fn restore_save_backup(state: State<'_, Launcher>, data_dir: PathBuf, name: String) -> Reply<String> {
    save_operation(state, SaveAccess::Replace, move |_| saves::restore_save_backup(&data_dir, &name)).await
}

#[tauri::command]
async fn open_saves_folder(state: State<'_, Launcher>, data_dir: PathBuf) -> Reply<()> {
    save_operation(state, SaveAccess::Inspect, move |_| saves::open_saves_folder(&data_dir)).await
}

/// The folder `chosen` stands for, as the game reads `screenshot_folder`, and whether it is the default one.
fn screenshots_dir(chosen: &str, data_dir: &Path, profile: Option<PathBuf>) -> Result<(PathBuf, bool)> {
    let profile = || profile.context("The user folder could not be located");
    Ok(match chosen.trim().to_ascii_lowercase().as_str() {
        "" | "default" | "tequila" => (data_dir.join(saves::TITLE).join("screenshots"), true),
        "pictures" => (profile()?.join("Pictures").join("Tequila"), false),
        "captures" => (profile()?.join("Videos").join("Captures"), false),
        _ => {
            let path = PathBuf::from(chosen.trim());
            ensure!(path.is_absolute(), "The screenshots folder must be a full path");
            (path, false)
        }
    })
}

/// Rejects files and links; makes the folder only when it is the default one.
fn check_screenshots_dir(path: &Path, default: bool) -> Result<()> {
    if default {
        fs::create_dir_all(path).map_err(runtimes::file_error(path))?;
    }
    let meta = fs::symlink_metadata(path)
        .with_context(|| format!("The screenshots folder does not exist yet: {}", path.display()))?;
    ensure!(meta.is_dir(), "The screenshots folder is a file or a link: {}", path.display());
    Ok(())
}

#[tauri::command(async)]
fn open_screenshots_folder(state: State<'_, Launcher>, dir: Option<String>) -> Reply<()> {
    reply((|| {
        let config = {
            let _lock = state.settings_io.lock().unwrap();
            Config::load(&state.base).unwrap_or_else(|_| Config::initial(&state.base))
        };
        let data_dir = config::data_dir(&config.paths.data_dir)?;
        let chosen = match dir.filter(|dir| !dir.trim().is_empty()) {
            Some(dir) => dir,
            None => settings::load(&data_dir)?.remove("screenshot_folder").unwrap_or_default(),
        };
        let profile = std::env::var_os("USERPROFILE").map(PathBuf::from);
        let (path, default) = screenshots_dir(&chosen, &data_dir, profile)?;
        check_screenshots_dir(&path, default)?;
        saves::open_in_explorer(&path).context("Opening the screenshots folder")
    })())
}

#[derive(Serialize)]
struct ControllerStatus {
    xinput_slots: Vec<u8>,
    remap_apps: Vec<String>,
    steam_running: bool,
}

#[tauri::command(async)]
fn controller_status() -> Reply<ControllerStatus> {
    let (apps, steam_running) = pcsetup::controller_programs();
    Ok(ControllerStatus {
        xinput_slots: pcsetup::xinput_slots(),
        remap_apps: apps.into_iter().map(str::to_owned).collect(),
        steam_running,
    })
}

#[tauri::command]
async fn import_saves(state: State<'_, Launcher>, source: PathBuf, data_dir: PathBuf) -> Reply<String> {
    save_operation(state, SaveAccess::Replace, move |state| {
        let _settings = state.settings_io.lock().unwrap();
        pcsetup::import_saves(&source, &data_dir)
    })
    .await
}

// Previous-install imports from Ememas07/tequila b42fc01 and dc78ab6 (GPL-3.0-or-later).
fn launcher_folder() -> Option<PathBuf> {
    std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_owned))
}

#[tauri::command]
async fn inspect_tequila_install(
    state: State<'_, Launcher>,
    data_dir: PathBuf,
    cache_dir: Option<PathBuf>,
    custom_dir: Option<PathBuf>,
) -> Reply<migrate::TequilaInstallPreview> {
    let base = state.base.clone();
    async_runtime::spawn_blocking(move || {
        migrate::inspect_tequila_install(&base, &data_dir, launcher_folder().as_deref(), cache_dir.as_deref(), custom_dir.as_deref())
    })
    .await
    .map_err(|error| error.to_string())
}

#[tauri::command]
async fn import_from_tequila(
    state: State<'_, Launcher>,
    config: Config,
    source_dir: PathBuf,
    options: migrate::TequilaImportOptions,
) -> Reply<migrate::TequilaImportReport> {
    save_operation(state, SaveAccess::Replace, move |state| {
        let _settings = state.settings_io.lock().unwrap();
        let install_dir = launcher_folder();
        if options.shaders && let Some(install) = &install_dir {
            native::stop_later(&install.join("native"))?;
        }
        migrate::import_from_tequila(&state.base, install_dir.as_deref(), config, &source_dir, &options)
    })
    .await
}

#[tauri::command]
fn inspect_vk_profile(
    state: State<'_, Launcher>,
    data_dir: PathBuf,
    custom_dir: Option<PathBuf>,
) -> migrate::VkProfilePreview {
    migrate::inspect_vk_profile(&state.base, &data_dir, custom_dir.as_deref())
}

#[tauri::command]
async fn import_from_vk(
    state: State<'_, Launcher>,
    config: Config,
    source_dir: PathBuf,
    options: migrate::VkImportOptions,
) -> Reply<migrate::VkImportReport> {
    let access = if options.saves { SaveAccess::Replace } else { SaveAccess::Inspect };
    save_operation(state, access, move |state| {
        let _settings = state.settings_io.lock().unwrap();
        migrate::import_from_vk(&state.base, config, &source_dir, &options)
    })
    .await
}

#[tauri::command]
fn open_link(name: String) -> Reply<()> {
    reply((|| {
        let url = COMMUNITY_LINKS
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, url)| *url)
            .context("Unknown link")?;
        let explorer = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .context("The Windows folder could not be located")?
            .join("explorer.exe");
        process::command(explorer)
            .arg(url)
            .spawn()
            .context("Opening the link in your browser")?;
        Ok(())
    })())
}

#[tauri::command]
fn native_progress_action(state: State<'_, Launcher>, action: String) -> Reply<()> {
    reply(state.runner.native_progress_action(&action))
}

#[tauri::command]
fn open_logs(state: State<'_, Launcher>) -> Reply<()> {
    reply((|| {
        let logs = state.base.join("logs");
        fs::create_dir_all(&logs).context("Creating the logs folder")?;
        let explorer = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .context("The Windows folder could not be located")?
            .join("explorer.exe");
        process::command(explorer)
            .arg(logs)
            .spawn()
            .context("Opening the logs folder")?;
        Ok(())
    })())
}

/// What the native engine's journals take on the disk, in bytes.
#[tauri::command]
async fn journals_size(data_dir: PathBuf) -> u64 {
    async_runtime::spawn_blocking(move || journal::size(&data_dir)).await.unwrap_or(0)
}

/// The folder of the native engine's journals ([`journal`]).
#[tauri::command]
fn open_journals(data_dir: PathBuf) -> Reply<()> {
    reply((|| {
        let folder = journal::folder(&config::data_dir(&data_dir)?)?;
        let explorer = std::env::var_os("WINDIR").map(PathBuf::from).context("The Windows folder could not be located")?.join("explorer.exe");
        process::command(explorer).arg(folder).spawn().context("Opening the journals' folder")?;
        Ok(())
    })())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SupportBundle {
    text: String,
    saved_to: String,
}

#[tauri::command]
fn support_bundle(state: State<'_, Launcher>) -> Reply<SupportBundle> {
    reply((|| {
        let hardware = hardware::detect();
        let env = state.runner.last_launch_env();
        let (text, saved_to) =
            support::collect(&state.base, &hardware, &env, env!("TEQUILA_BUILD_ID"))?;
        Ok(SupportBundle { text, saved_to })
    })())
}

/// Makes the zip of "Report a problem". It stays on this PC until the player pastes or sends it somewhere.
#[tauri::command]
async fn make_report(state: State<'_, Launcher>) -> Reply<report::Report> {
    let state = state.inner().clone();
    async_runtime::spawn_blocking(move || {
        let config = Config::load(&state.base).unwrap_or_else(|_| Config::initial(&state.base));
        let checks = {
            let config = config.clone();
            std::thread::spawn(move || {
                let values = settings::load(&config.paths.data_dir).unwrap_or_default();
                let value = |key: &str| values.get(key).map(String::as_str).unwrap_or_default();
                pcsetup::quiet_checks(&config, &config.launch.console, value("texture_detail"), value("upscaler"), value("upscaler_mode"))
            })
        };
        let hardware = hardware::detect();
        let pc = pcinfo::look(&hardware, &config.paths.cache_dir);
        let _settings = state.settings_io.lock().unwrap();
        reply(report::make(&report::Request {
            base: &state.base,
            hardware: &hardware,
            pc: &pc,
            launch_env: &state.runner.last_launch_env(),
            build_id: env!("TEQUILA_BUILD_ID"),
            checks: checks.join().unwrap_or_default(),
            anonymizer: &support::Anonymizer::from_env(),
        }))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
fn copy_report(state: State<'_, Launcher>, name: String) -> Reply<()> {
    reply(report::copy(&state.base, &name))
}

#[tauri::command]
fn show_report(state: State<'_, Launcher>, name: String) -> Reply<()> {
    reply(report::show(&state.base, &name))
}

/// The build's identity (`build.rs`), kept in the executable as
/// `TEQUILA-BUILD-ID:<id>;`.
#[used]
static BUILD_ID: &str = concat!("TEQUILA-BUILD-ID:", env!("TEQUILA_BUILD_ID"), ";");

// Adapted from VK v0.8.1 (da4549a), GPL-3.0-or-later.
fn portable_directory(dir: &Path) -> bool {
    // Native Windows file lookup accepts mixed-case marker names.
    ["tequila-portable.txt", "vodka-portable.txt", "launcher-config.json"]
        .iter()
        .any(|name| dir.join(name).is_file())
}

#[test]
fn portable_markers_and_existing_config_each_enable_portable_mode() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    for name in ["tequila-portable.txt", "vodka-portable.txt", "launcher-config.json"] {
        let path = dir.join(name);
        fs::write(&path, b"").unwrap();
        assert!(portable_directory(dir), "{name}");
        fs::remove_file(path).unwrap();
        assert!(!portable_directory(dir));
    }
}

#[test]
fn portable_mode_requires_a_marker_file_or_config() {
    let tmp = tempfile::tempdir().unwrap();
    assert!(!portable_directory(tmp.path()));
    fs::create_dir(tmp.path().join("tequila-portable.txt")).unwrap();
    fs::write(tmp.path().join("launcher-config.json.bak"), b"").unwrap();
    assert!(!portable_directory(tmp.path()));
}

#[cfg(windows)]
#[test]
fn portable_marker_accepts_mixed_case_on_windows() {
    let tmp = tempfile::tempdir().unwrap();
    fs::write(tmp.path().join("Tequila-Portable.TXT"), b"").unwrap();
    assert!(portable_directory(tmp.path()));
}

#[test]
fn portable_defaults_use_the_launcher_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("vodka-portable.txt"), b"").unwrap();
    let base = Some(dir).filter(|dir| portable_directory(dir)).unwrap();
    let paths = Config::initial(base).paths;
    let overridden = |key| std::env::var_os(key).is_some_and(|value| !value.is_empty());
    // Like VK #709, explicit overrides and packaged game data take precedence.
    let packaged = paths.game_dir.join("data");
    if !overridden("LARP_DATA_DIR") && !(packaged.is_absolute() && packaged.is_dir()) {
        assert_eq!(paths.data_dir, dir.join("data"));
    }
    if !overridden("LARP_CACHE_DIR") {
        assert_eq!(paths.cache_dir, dir.join("cache"));
    }
}

#[test]
fn play_flag_is_found_among_the_arguments_only() {
    let wants = |args: &[&str]| recomp::arguments(args.iter().map(std::ffi::OsString::from)).play;
    assert!(wants(&["tequila-launcher.exe", "--play"]));
    assert!(wants(&["tequila-launcher.exe", "--other", "--PLAY"]));
    for args in [
        &[][..],
        &["tequila-launcher.exe"],
        &["--play"],
        &["tequila-launcher.exe", "play"],
        &["tequila-launcher.exe", "-play"],
        &["tequila-launcher.exe", "--player"],
        &["tequila-launcher.exe", "--play=1"],
    ] {
        assert!(!wants(args), "{args:?}");
    }
}

/// What `--play` needs of the runner's `process-status`.
#[derive(Deserialize)]
struct PlayStatus {
    active: bool,
    failed: bool,
    message: String,
    code: Option<i32>,
}

/// How the game ended, from a `process-status`; nothing while it runs.
fn play_ended(payload: &str) -> Option<Result<()>> {
    let status: PlayStatus = serde_json::from_str(payload).ok()?;
    match status {
        PlayStatus { active: true, .. } => None,
        PlayStatus { failed: true, message, code, .. } => Some(Err(recomp::GameFailed { code, why: message }.into())),
        _ => Some(Ok(())),
    }
}

#[test]
fn play_waits_for_the_end_of_the_game_and_keeps_its_failure() {
    let status = |active, failed| {
        format!(r#"{{"kind":"play","active":{active},"message":"why","done":null,"total":null,"failed":{failed},"code":7}}"#)
    };
    assert!(play_ended(&status(true, false)).is_none());
    assert!(play_ended(&status(false, false)).unwrap().is_ok());
    let failed = play_ended(&status(false, true)).unwrap();
    assert_eq!(recomp::exit_code(&failed), 7);
    assert_eq!(failed.unwrap_err().to_string(), "why");
    assert!(play_ended("null").is_none());
}

/// Plays with the saved settings, and returns once the game has ended: its output comes through this process, and
/// Steam counts the time for as long as this one runs.
fn play_saved(app: &AppHandle, config: Result<Config>) -> Result<()> {
    let state = app.state::<Launcher>();
    let (send, ended) = mpsc::channel();
    app.listen("process-status", move |event| {
        if let Some(end) = play_ended(event.payload()) {
            let _ = send.send(end);
        }
    });
    config
        .and_then(|config| state.runner.start(app.clone(), &state.base, config, process::Kind::Play, Values::new(), false, None))
        .inspect_err(|error| log_play_error(&state.base, error))
        .context("The game could not be started. Open the launcher without --play to check its settings")?;
    // (What fails from here on is in the log already.)
    ended.recv().context("The game is no longer watched")?
}

fn log_play_error(base: &Path, error: &anyhow::Error) {
    use std::io::Write;
    let logs = base.join("logs");
    let _ = fs::create_dir_all(&logs);
    if let Ok(mut log) = fs::OpenOptions::new().create(true).append(true).open(logs.join("launcher.log")) {
        let _ = writeln!(log, "[launcher] --play: {error:#}");
    }
}

/// `--play` for RecompLauncher: what the window does before a start, and no message box, which would keep it waiting
/// behind its own window. It tells the player why by the exit code.
fn play_managed(app: &AppHandle, config: Result<Config>) -> Result<()> {
    let base = app.state::<Launcher>().base.clone();
    let config = config
        .and_then(|mut config| {
            recomp::may_start(&config)?;
            settle(&base, &mut config);
            // (The game folder it named, for a window opened by hand.)
            if let Err(error) = config.save(&base) {
                eprintln!("launcher: the settings could not be saved: {error:#}");
            }
            Ok(config)
        })
        .inspect_err(|error| log_play_error(&base, error))?;
    play_saved(app, Ok(config))
}

/// `--play` from start to end, off the main thread, which the message box needs.
fn play_and_exit(app: AppHandle, config: Result<Config>) {
    if recomp::host().is_some() {
        let result = play_managed(&app, config);
        if let Err(error) = &result {
            eprintln!("{error:#}");
        }
        app.state::<Launcher>().discord.shutdown();
        app.exit(recomp::exit_code(&result));
        return;
    }
    let result = play_saved(&app, config);
    if let Err(error) = &result {
        app.dialog()
            .message(format!("{error:#}"))
            .title("TEQUILA")
            .kind(MessageDialogKind::Error)
            .blocking_show();
    }
    app.state::<Launcher>().discord.shutdown();
    app.exit(i32::from(result.is_err()));
}

fn main() {
    #[cfg(windows)]
    platform::dll_search::restrict();
    std::hint::black_box(BUILD_ID);
    if version_switch::watch(std::env::args_os()) {
        return;
    }
    let arguments = recomp::arguments(std::env::args_os());
    let beside = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_owned));
    recomp::begin(beside.as_deref().and_then(|dir| recomp::detect(|name| std::env::var_os(name), dir)), arguments.game.clone());
    if arguments.prepare {
        std::process::exit(prepare::run(&arguments));
    }
    let play = arguments.play && !arguments.window;
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(move |app| {
            // (What an update of this launcher left would go over the files of another one's.)
            if recomp::host().is_none() {
                updater::recover_installation()?;
                updater::cleanup_old_launcher();
            }
            let user_data = Path::new("F:/UserData");
            let portable = beside.filter(|dir| portable_directory(dir));
            let base = if let Some(dir) = recomp::data() {
                dir.to_owned()
            } else if let Some(dir) = portable {
                dir
            } else if user_data.is_dir() {
                user_data.join("tequila-launcher")
            } else {
                app.path().app_config_dir()?
            };
            let webview_data = base.join("webview");
            fs::create_dir_all(&webview_data)?;
            if let Err(error) = version_switch::arrive(&base) {
                eprintln!("launcher: the settings from before the switch could not be taken over: {error:#}");
            }
            let config = Config::load(&base);
            let initial_discord = config
                .as_ref()
                .map(|c| c.discord.clone())
                .unwrap_or_default();
            let playtime = playtime::Tracker::load(base.clone());
            let discord = discord_rpc::DiscordRpcService::start(
                app.handle().clone(),
                base.clone(),
                initial_discord,
                playtime.clone(),
            );
            marketplace::installer::set_manifest(base.join("marketplace-installed.json"));
            updater::open_notes_cache(base.join("release-notes.json"));
            app.manage(Launcher {
                base,
                operations: Arc::default(),
                settings_io: Arc::default(),
                runner: process::Runner::default(),
                discord,
                playtime,
                auto_play: play,
                market_in_chinese: Arc::default(),
            });
            if play {
                let app = app.handle().clone();
                std::thread::Builder::new()
                    .name("play".into())
                    .spawn(move || play_and_exit(app, config))?;
                return Ok(());
            }
            let window = &app.config().app.windows[0];
            let win = tauri::WebviewWindowBuilder::from_config(app, window)?
                .data_directory(webview_data)
                .center()
                .build()?;
            #[cfg(windows)]
            match win.hwnd() {
                Ok(hwnd) => {
                    round_launcher(hwnd.0.cast());
                    if !platform::windows::icon::apply(hwnd.0.cast()) {
                        eprintln!("launcher: the window taskbar icon could not be applied");
                    }
                }
                Err(error) => eprintln!("launcher: window handle unavailable for icon: {error}"),
            }
            let _ = win.center();
            Ok(())
        })
        .register_asynchronous_uri_scheme_protocol(marketplace::PICTURES, |context, request, answer| {
            marketplace::answer_picture(context.app_handle(), &request, answer);
        })
        .on_window_event(|window, event| {
            #[cfg(windows)]
            if window.label() == "main" && matches!(event, WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }) {
                if let Ok(hwnd) = window.hwnd() {
                    round_launcher(hwnd.0.cast());
                }
            }
            if matches!(event, WindowEvent::CloseRequested { .. }) {
                let state = window.state::<Launcher>();
                state.playtime.end(None);
                state.discord.shutdown();
                let _ = state.runner.stop();
            }
        })
        .invoke_handler(tauri::generate_handler![
            bootstrap,
            get_playtime,
            hardware_info,
            audio::audio_outputs,
            check_path,
            read_debug_vars,
            save_config,
            sync_pad_menu,
            test_locked,
            unlock_test,
            sync_steady_light,
            load_settings,
            chosen_resolution,
            save_settings,
            export_settings,
            launcher_look,
            share_game_profile,
            read_game_profile,
            ps5_pro_preset_values,
            ps5_pro_rt_preset_values,
            import_settings,
            has_settings_backup,
            apply_ps5_pro_preset,
            apply_ps5_pro_rt_preset,
            apply_console_preset,
            reset_settings,
            restore_settings_backup,
            load_bindings,
            save_bindings,
            reset_bindings,
            start_process,
            stop_process,
            preview_launch_command,
            create_direct_shortcut,
            native_progress_action,
            runtime_status,
            install_runtimes,
            import_runtime,
            check_update,
            install_update,
            list_releases,
            release_notes::release_notes,
            release_notes::open_release_link,
            install_release,
            complete_release,
            open_logs,
            open_journals,
            journals_size,
            support_bundle,
            make_report,
            copy_report,
            show_report,
            open_link,
            discord_rpc_status,
            open_discord_regions,
            devmode::developer_mode,
            devmode::open_developer_settings,
            pc_checks,
            check_game_folder,
            pc_fix,
            native_state,
            clean_native,
            clear_shader_cache,
            game_running,
            mfg_status,
            external_settings,
            save_external_setting,
            find_saves,
            import_saves,
            discover_external_saves,
            import_external_save,
            list_save_backups,
            restore_save_backup,
            open_saves_folder,
            open_screenshots_folder,
            controller_status,
            inspect_tequila_install,
            import_from_tequila,
            inspect_vk_profile,
            import_from_vk,
            mods::list_mods,
            mods::mods_overview,
            mods::set_mod_profile,
            mods::manage_library,
            mods::preview_mods,
            mods::read_mod_settings,
            mods::set_mod_enabled,
            mods::install_mods,
            mods::remove_mod,
            mods::move_mod,
            mods::set_mods_off,
            mods::open_mods_folder,
            mods::mod_tool_status,
            mods::open_mod_tool,
            marketplace::marketplace_use_language,
            marketplace::marketplace_browse,
            marketplace::marketplace_mod_detail,
            marketplace::marketplace_install,
            marketplace::marketplace_cancel_download,
            marketplace::marketplace_uninstall,
            marketplace::marketplace_toggle_mod,
            marketplace::marketplace_list_installed,
            marketplace::marketplace_check_updates,
            marketplace::marketplace_list_sources,
            marketplace::marketplace_probe_source,
            marketplace::marketplace_add_source,
            marketplace::marketplace_add_default_sources,
            marketplace::marketplace_edit_source,
            marketplace::marketplace_enable_source,
            marketplace::marketplace_remove_source,
            marketplace::marketplace_sync_source,
            marketplace::marketplace_open_page,
            marketplace::marketplace_open_folder,
            trophies::list_trophies,
            benchmark::benchmark_available,
            benchmark::open_benchmark_results,
            benchmark::latest_benchmark_result,
            start_flicker_test,
            flicker_test::flicker_test_history,
            flicker_test::flicker_test_scenes,
            flicker_test::open_flicker_test_folder,
        ])
        .run(tauri::generate_context!())
        .expect("LARP Launcher failed to start");
}

#[cfg(test)]
mod screenshots_tests {
    use super::*;

    #[test]
    fn screenshots_folder_follows_the_setting_and_rejects_files() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path();
        let profile = Some(data.join("profile"));
        let (path, default) = screenshots_dir("tequila", data, profile.clone()).unwrap();
        assert_eq!((path.clone(), default), (data.join(saves::TITLE).join("screenshots"), true));
        check_screenshots_dir(&path, default).unwrap();
        assert!(path.is_dir());
        let (pictures, default) = screenshots_dir("pictures", data, profile.clone()).unwrap();
        assert_eq!(pictures, data.join("profile").join("Pictures").join("Tequila"));
        assert!(check_screenshots_dir(&pictures, default).is_err());
        assert!(!pictures.exists());
        assert!(screenshots_dir("relative\\folder", data, profile).is_err());
        let file = data.join("file");
        fs::write(&file, "x").unwrap();
        assert!(check_screenshots_dir(&file, false).is_err());
    }
}

/// The launcher looks as it did before Liquid Glass (`launcher_look`). The window opens in Liquid Glass,
/// rounded and without a Windows shadow (`tauri.conf.json`), until the page asks for Classic.
#[cfg(windows)]
static CLASSIC_LOOK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

// Clip the actual WebView host so the desktop is visible through the corners.
#[cfg(windows)]
fn round_launcher(hwnd: *mut std::ffi::c_void) {
    use std::ffi::c_void;
    use std::sync::Mutex;
    use windows::Win32::Foundation::{HWND, POINT, RECT};
    use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, GetWindowRect};

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetDpiForWindow(hwnd: *mut c_void) -> u32;
        fn IsZoomed(hwnd: *mut c_void) -> i32;
        fn SetWindowRgn(hwnd: *mut c_void, region: *mut c_void, redraw: i32) -> i32;
        fn ClientToScreen(hwnd: *mut c_void, point: *mut POINT) -> i32;
    }
    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn CreateRectRgn(x: i32, y: i32, right: i32, bottom: i32) -> *mut c_void;
        fn CreateRoundRectRgn(x: i32, y: i32, right: i32, bottom: i32, dx: i32, dy: i32) -> *mut c_void;
        fn DeleteObject(obj: *mut c_void) -> i32;
    }

    static LAST: Mutex<(usize, [i32; 5])> = Mutex::new((0, [0; 5]));
    if CLASSIC_LOOK.load(std::sync::atomic::Ordering::Relaxed) {
        // No real size is negative, so Liquid Glass always cuts its corners again after this.
        let whole = (hwnd as usize, [-1; 5]);
        {
            let Ok(mut last) = LAST.lock() else { return };
            // Only once: without a region the window is whole, whatever its size.
            if *last == whole {
                return;
            }
            *last = whole;
        }
        // SAFETY: as below. No region: the whole window shows.
        if unsafe { SetWindowRgn(hwnd, std::ptr::null_mut(), 1) } == 0
            && let Ok(mut last) = LAST.lock()
        {
            // Tried again at the next change of size.
            *last = (0, [0; 5]);
        }
        return;
    }
    // SAFETY: the main window owns this live handle for the duration of the callback.
    unsafe {
        let mut rect = RECT::default();
        if GetWindowRect(HWND(hwnd), &mut rect).is_err() {
            return;
        }
        // Restoring and maximizing use different invisible resize margins.
        let mut client = RECT::default();
        let mut origin = POINT::default();
        if GetClientRect(HWND(hwnd), &mut client).is_err() || ClientToScreen(hwnd, &mut origin) == 0 {
            return;
        }
        let (x, y) = (origin.x - rect.left, origin.y - rect.top);
        let (w, h) = (client.right, client.bottom);
        if w <= 0 || h <= 0 {
            return;
        }
        let diameter = if IsZoomed(hwnd) != 0 { 0 } else { (44 * GetDpiForWindow(hwnd) as i32 + 48) / 96 };
        let size = (hwnd as usize, [x, y, w, h, diameter]);
        {
            // SetWindowRgn can send another size notification synchronously.
            let Ok(mut last) = LAST.lock() else { return };
            if *last == size {
                return;
            }
            *last = size;
        }
        let region = if diameter == 0 {
            CreateRectRgn(x, y, x + w, y + h)
        } else {
            CreateRoundRectRgn(x, y, x + w + 1, y + h + 1, diameter, diameter)
        };
        if region.is_null() || SetWindowRgn(hwnd, region, 1) == 0 {
            // Windows takes ownership only on success.
            if !region.is_null() {
                DeleteObject(region);
            }
            if let Ok(mut last) = LAST.lock() {
                *last = (0, [0; 5]);
            }
        }
    }
}
