use std::path::Path;

use anyhow::{Context, Result};

use crate::{Console, Unimplemented};

#[path = "gi_ultra.rs"]
mod gi_ultra;

// Match title_opt's defaults and explicit switches. Verification alone does not
// enable the cache, and turning off all four bit-exact defaults skips install.
fn title_opt_requested(mut get: impl FnMut(&str) -> Option<String>) -> bool {
    let mut flag = |key: &str| match get(key)?.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "on" | "yes" => Some(true),
        "0" | "false" | "off" | "no" => Some(false),
        _ => None,
    };
    let cas_on = flag("LARP_CAS_TO_LOCK_ADD")
        .or_else(|| flag("LARP_RAGE_REFCOUNT_PATCH"))
        .unwrap_or(true);
    let default_on = [
        "LARP_PSO_CACHE",
        "LARP_DIV4_PATCH",
        "LARP_FAST_SCAN_4DA9EC0",
    ]
    .iter()
    .any(|key| flag(key).unwrap_or(true));
    let opt_in = [
        "LARP_FAST_TANF",
        "LARP_RT_COLLECTOR_PREFETCH",
        "LARP_FAST_SCAN_4D9D9F0",
    ]
    .iter()
    .any(|key| flag(key) == Some(true));
    cas_on || default_on || opt_in
}

#[test]
fn title_optimizations_default_on_for_bit_exact_levers_and_respect_opt_outs() {
    let requested = |vars: &[(&str, &str)]| {
        title_opt_requested(|key| vars.iter().find(|(name, _)| *name == key).map(|(_, v)| v.to_string()))
    };
    let all_defaults_off = [
        ("LARP_CAS_TO_LOCK_ADD", "0"),
        ("LARP_PSO_CACHE", "0"),
        ("LARP_DIV4_PATCH", "0"),
        ("LARP_FAST_SCAN_4DA9EC0", "0"),
    ];
    assert!(requested(&[]));
    assert!(!requested(&all_defaults_off));
    let mut with_verify_only = all_defaults_off.to_vec();
    with_verify_only.push(("LARP_PSO_CACHE_VERIFY", "1"));
    assert!(!requested(&with_verify_only));
    let mut with_opt_in = all_defaults_off.to_vec();
    with_opt_in.push(("LARP_FAST_SCAN_4D9D9F0", " YES "));
    assert!(requested(&with_opt_in));
}

// VODKA v0.7.7 1e913fe (skuzadev, GPL-3.0-or-later). TerminateProcess
// bypasses the LLVM profile runtime's normal exit handler. In every build, as
// `larp_core::pgo` explains: an ordinary one leaves at the first line.
fn start_pgo_flusher() {
    if larp_core::pgo::write_profile().is_none() {
        return;
    }
    let started = std::thread::Builder::new().name("pgo-flush".into()).spawn(|| {
        let _policy = larp_core::thread_policy::apply_background_thread("pgo-flush");
        loop {
            std::thread::sleep(std::time::Duration::from_secs(30));
            let rc = larp_core::pgo::write_profile();
            tracing::info!(?rc, "pgo: flushed LLVM profile data");
        }
    });
    if let Err(error) = started {
        tracing::warn!(%error, "pgo: could not start the profile writer");
    }
}

// The GPU callback switches between in-world work and bulk loading. Keep the
// original thread selection until the worker returns to bulk loading.
fn background_worker(background: bool) {
    use larp_core::thread_policy::{BackgroundThreadPolicy, apply_background_thread};
    thread_local! {
        static POLICY: std::cell::RefCell<Option<BackgroundThreadPolicy>> = const { std::cell::RefCell::new(None) };
    }
    POLICY.with_borrow_mut(|policy| {
        if background {
            policy.get_or_insert_with(|| apply_background_thread("gpu worker"));
        } else {
            *policy = None;
        }
    });
}

pub fn run(
    exe: &Path,
    unimplemented: Unimplemented,
    strict: bool,
    execute: bool,
    console: Console,
    stream_budget: Option<u64>,
    card_budget: Option<u64>,
    title_args: &[String],
    deferred_mods: crate::mods::DeferredMods,
) -> Result<()> {
    use std::sync::Arc;
    use larp_hle::{HleResolver, HostPolicy};
    use larp_loader::{BindReport, UnimplementedPolicy, WithTitleDlls};

    // A title that relaunched itself: the old process must be gone first.
    larp_hle::modules::lifecycle::wait_for_previous();
    let cfg = larp_core::Config::load()?;
    let original = std::fs::read(exe).with_context(|| format!("reading {}", exe.display()))?;
    let mut prepared = larp_loader::prepare(&original)?;
    let hash = prepared.original_hash.to_hex();
    match larp_game::identify(&hash) {
        Some(build) => println!("build          {} ({hash})", build.label),
        None => println!("build          unknown ({hash})"),
    }

    // Patch only the loader's private copy. The original hash selects the
    // supported image, and both ends of each span must be file-backed.
    if hash.as_str() == gi_ultra::BUILD {
        let mut repair = |rva: u32, len: usize, fix: fn(&mut [u8]) -> bool| {
            let start = prepared.info.rva_to_file_offset(rva);
            let end = prepared.info.rva_to_file_offset(rva + len as u32 - 1);
            start.zip(end)
                .and_then(|(lo, hi)| prepared.bytes.get_mut(lo as usize..=hi as usize))
                .is_some_and(fix)
        };
        if repair(gi_ultra::TABLE, gi_ultra::SIZE, gi_ultra::repair) {
            tracing::info!("reflections: restored finite Ultra GI ranges in the prepared image");
        } else {
            tracing::warn!("reflections: unrecognized GI table, leaving ranges unchanged");
        }
    }
    let images = cfg.cache_subdir("images")?;
    larp_hle::modules::d3d12x::use_shader_cache(cfg.cache_subdir("shaders")?);
    // Our replacement shaders, before the title starts. Beer RR leaves one out.
    let title_dir = exe.parent().unwrap_or(Path::new("."));
    larp_hle::settings::prepare_beer(&crate::translate::settings_path(&cfg, &[title_dir.to_owned()]));
    larp_hle::modules::d3d12x::shader_replace::open().map_err(anyhow::Error::msg)?;
    // DirectStorage's decoded results, beside the translations.
    match cfg.cache_subdir("dstorage") {
        Ok(dir) => larp_hle::modules::dstorage::use_cache(dir),
        Err(error) => tracing::warn!(%error, "dstorage store: cache unavailable, decoding directly"),
    }
    // The image takes its place first: the libraries that come with the
    // device would take addresses and TLS indices before it.
    let mapped = larp_loader::map(&prepared, &images)?;
    let image_file = images.join(prepared.file_name());
    // A missing manifest leaves id 0 and no storage quota.
    let manifest =
        std::fs::read_to_string(title_dir.join("MicrosoftGame.config")).unwrap_or_default();
    let title = larp_hle::runtime::Title::from_manifest(&manifest);
    let storage = cfg.data_subdir(&format!("{:08X}/storage", title.id))?;
    println!(
        "title          {:08X}, storage {} ({} MB)",
        title.id,
        storage.display(),
        title.storage_bytes >> 20
    );
    // The console's fixed drives: the package as `G:`, temporary files `T:`.
    larp_hle::modules::files::mount_at('G', title_dir);
    let temp = cfg.data_subdir(&format!("{:08X}/temp", title.id))?;
    larp_hle::modules::files::mount_at('T', &temp);
    larp_hle::runtime::set_title(larp_hle::runtime::Title { storage, ..title });
    larp_hle::console::set(match console {
        Console::SeriesX => larp_hle::console::Console::SeriesX,
        Console::SeriesS => larp_hle::console::Console::SeriesS,
    });
    println!("console        {}", larp_hle::console::current().name());
    larp_hle::cardmem::ask(card_budget.map(|mb| mb << 20));
    // Made on its own thread while this one readies the title's code and
    // hooks; the upscalers' set-up below waits for it.
    let _device = execute.then(|| {
        before_the_device(&temp);
        larp_gpu::make_device_ahead()
    });
    let image = mapped.finish()?;
    if execute {
        // SAFETY: load finished TLS redirection and clzero patching. This
        // thread exclusively owns the mapped image until the hooks below.
        unsafe { larp_ultrawide::apply_now(image.base()) }.context("applying ultrawide patches")?;
        if larp_ultrawide::settle()
            && hash.as_str() == larp_wide::PROGRAM
            && let Some(target) = crate::mods::ultrawide_target()
        {
            // SAFETY: as above, and the patches for this picture are in.
            unsafe { crate::wide_interface::install(image.base(), target.output, target.ui) };
        }
    }
    // The title's watchdog is fed while a draw or dispatch waits for its
    // pipeline (`larp_gpu::pipeline`, "wait for every pipeline").
    if let Some(heartbeat) = larp_loader::watchdog_heartbeat(image.base(), &prepared.original_hash) {
        larp_hle::modules::d3d12x::feed_watchdog_at(heartbeat);
    }
    // The program is mapped from the copy `load` wrote: the file's bytes
    // and their patched copy are not read again, and were held for the
    // whole run (two blocks of 114.7 MB each for the title, in
    // physical memory: one run's memory map).
    drop(prepared);
    drop(original);
    larp_hle::runtime::set_main_image(image.base());
    larp_hle::runtime::set_image_path(image.base(), exe);
    larp_hle::modules::kernel::set_title_args(exe, title_args);
    println!(
        "mapped at      {:#x} (preferred {:#x})",
        image.base(),
        image.info().image_base
    );
    let resolver = HleResolver::new(if strict {
        HostPolicy::none()
    } else {
        HostPolicy::default()
    });
    let wanted = |dll: &str| title_dll(&resolver.host, dll);
    let dlls = larp_loader::load_title_dlls(image.info(), title_dir, &images, &wanted)?;
    for (name, dll) in &dlls {
        println!("title dll      {name} at {:#x}", dll.base());
        larp_hle::runtime::set_image_path(dll.base(), &title_dir.join(name));
    }

    let policy = match unimplemented {
        Unimplemented::Trap => UnimplementedPolicy::Trap,
        Unimplemented::Zero => UnimplementedPolicy::ReturnZero,
    };
    let with_dlls = WithTitleDlls {
        inner: &resolver,
        dlls: &dlls,
    };
    let show = |name: &str, report: BindReport| {
        println!(
            "bound          {name}: {} hle, {} host, {} title, {} missing",
            report.hle,
            report.host,
            report.title,
            report.missing.len()
        );
        for m in &report.missing {
            println!("  missing      {}!{}", m.dll, m.symbol);
        }
    };
    for (name, dll) in &dlls {
        show(name, dll.bind_imports(&with_dlls, policy)?);
    }
    let exe_name = exe.file_name().unwrap_or_default().to_string_lossy();
    let black_movies = larp_hle::modules::bink::BlackMovies { inner: &with_dlls };
    show(&exe_name, image.bind_imports(&black_movies, policy)?);
    if !execute {
        println!("not executing (pass --execute to start the title)");
        return Ok(());
    }
    // Issue #121 / #96: prevent Windows display sleep and screensavers while playing
    // (especially on gamepad / cutscenes where no mouse/keyboard events arrive).
    struct SleepInhibitGuard;
    impl Drop for SleepInhibitGuard {
        fn drop(&mut self) {
            unsafe extern "system" {
                fn SetThreadExecutionState(es_flags: u32) -> u32;
            }
            const ES_CONTINUOUS: u32 = 0x8000_0000;
            // SAFETY: resets this thread's execution-state request on exit.
            unsafe {
                SetThreadExecutionState(ES_CONTINUOUS);
            }
        }
    }
    let _sleep_guard = {
        unsafe extern "system" {
            fn SetThreadExecutionState(es_flags: u32) -> u32;
        }
        const ES_CONTINUOUS: u32 = 0x8000_0000;
        const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;
        const ES_DISPLAY_REQUIRED: u32 = 0x0000_0002;
        // SAFETY: Win32 kernel32 call with valid documented flags.
        unsafe {
            SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED);
        }
        SleepInhibitGuard
    };
    // TrueKeys is one of the title's DLLs here, so it is there only if the
    // loader it stands in for has brought the renamed original along.
    match larp_modman::truekeys::asked() {
        Some(true) => larp_hle::modules::gameinput::yield_to_truekeys("LARP_TRUEKEYS=1"),
        asked if dlls.iter().any(|(name, _)| name == larp_modman::truekeys::ORIGINAL)
            && larp_modman::truekeys::stand_in(title_dir).is_some() =>
        {
            tracing::info!("TrueKeys: found in the game's folder and mapped with the title's DLLs");
            if asked.is_none() {
                larp_hle::modules::gameinput::yield_to_truekeys("found in the game's folder");
            }
        }
        _ => {}
    }
    // On-screen button prompts (PC keyboard key caps, PlayStation, or stock Xbox):
    //   LARP_PROMPTS env var overrides; otherwise `Prompts` in `bindings.ini`
    //   (`auto` selects PC keyboard key caps whenever `bindings.ini` is active).
    {
        use larp_game::prompts::Style;
        use larp_hle::modules::gameinput::mnk::{self, PromptMode};
        let env_style = std::env::var("LARP_PROMPTS")
            .ok()
            .map(|s| s.trim().to_ascii_lowercase());
        enum SelectedPrompts {
            Auto,
            Fixed(Style),
            Off,
        }
        let selected = match env_style.as_deref() {
            Some("0" | "off" | "xbox" | "none") => SelectedPrompts::Off,
            Some("playstation" | "ps" | "dualsense") => SelectedPrompts::Fixed(Style::PlayStation),
            Some("keys" | "keycaps" | "keyboard" | "kb") => SelectedPrompts::Fixed(Style::KeyCaps),
            Some("auto") => SelectedPrompts::Auto,
            _ => match mnk::prompt_mode() {
                PromptMode::Auto => SelectedPrompts::Auto,
                PromptMode::Keys => SelectedPrompts::Fixed(Style::KeyCaps),
                PromptMode::PlayStation => SelectedPrompts::Fixed(Style::PlayStation),
                PromptMode::Xbox => SelectedPrompts::Off,
            },
        };
        if mnk::enabled() {
            larp_game::prompts::use_bound_keys(mnk::bound_keys());
        }
        if let Some(b) = larp_game::identify(&hash) {
            match selected {
                SelectedPrompts::Auto => {
                    let at_start = if larp_hle::modules::gameinput::playstation::connected() {
                        Some(Style::PlayStation)
                    } else if larp_hle::modules::gameinput::xinput_connected() {
                        None
                    } else if mnk::enabled() {
                        Some(Style::KeyCaps)
                    } else {
                        None
                    };
                    let pick: larp_game::prompts::hook::Pick = Box::new(move || {
                        use larp_hle::modules::gameinput::LastInput;
                        match larp_hle::modules::gameinput::last_input() {
                            None => at_start,
                            // (TrueKeys puts its own key caps in the title's pictures.)
                            Some(LastInput::KeyboardMouse) if larp_hle::modules::gameinput::truekeys() => None,
                            Some(LastInput::KeyboardMouse) => Some(Style::KeyCaps),
                            Some(LastInput::PlayStationPad) => Some(Style::PlayStation),
                            Some(LastInput::Pad) => None,
                        }
                    });
                    // SAFETY: image is mapped and no title threads run yet.
                    match unsafe {
                        larp_game::prompts::hook::install(
                            &image,
                            b.key_prompts,
                            vec![Style::KeyCaps, Style::PlayStation],
                            pick,
                        )
                    } {
                        Ok(()) => println!("prompts        live auto (KBM / PlayStation / Xbox): hook placed"),
                        Err(refused) => println!("prompts        live auto: {refused}"),
                    }
                }
                SelectedPrompts::Fixed(style) => {
                    let label = match style {
                        Style::PlayStation => "PlayStation symbols",
                        Style::KeyCaps => "Keyboard key caps",
                    };
                    let pick: larp_game::prompts::hook::Pick = Box::new(move || Some(style));
                    // SAFETY: image is mapped and no title threads run yet.
                    match unsafe {
                        larp_game::prompts::hook::install(&image, b.key_prompts, vec![style], pick)
                    } {
                        Ok(()) => println!("prompts        {label}: hook placed"),
                        Err(refused) => println!("prompts        {label}: {refused}"),
                    }
                }
                SelectedPrompts::Off => {}
            }
        }
    }
    // DualSense adaptive triggers, R2 notch, PS5 rumble curve, light bar and
    // USB haptics (ported from larpcity/larp #1525/#1380/#1672): hooks into
    // the title before it runs, and their release when `run` returns.
    if larp_hle::modules::gameinput::DUALSENSE_MOD
        .iter()
        .any(|known| deferred_mods.contains_mod(known))
    {
        larp_hle::modules::gameinput::defer_dualsense_haptics_to_mod();
    }
    larp_hle::modules::gameinput::install_dualsense_triggers();
    struct PadReleaseGuard;
    impl Drop for PadReleaseGuard {
        fn drop(&mut self) {
            larp_hle::modules::gameinput::shutdown();
            larp_hdr::end();
        }
    }
    let _pad_release = PadReleaseGuard;
    // It takes one call of one mission, by its program, its place in it and its arguments: nothing else is changed.
    if std::env::var("LARP_PARACHUTE_GUARD").is_ok_and(|v| v.trim() == "0") {
        tracing::info!("parachute mission guard: off (LARP_PARACHUTE_GUARD=0)");
    } else if larp_loader::enable_parachute_guard(&hash, image.base()) {
        tracing::info!("parachute mission guard enabled");
    } else {
        tracing::info!("parachute mission guard unavailable for this title image");
    }
    if std::env::var("LARP_KIND_LOOKUP_GUARD").is_ok_and(|v| v.trim() == "0") {
        tracing::info!("kind lookup guard: off (LARP_KIND_LOOKUP_GUARD=0)");
    } else if larp_loader::enable_kind_lookup_guard(&hash, image.base()) {
        tracing::info!("kind lookup guard enabled (LARP_KIND_LOOKUP_GUARD=0 turns it off)");
    }
    // A script that asks a field of no object goes on instead of ending the title.
    if std::env::var("LARP_SCRIPT_GUARD").is_ok_and(|v| v.trim() == "0") {
        tracing::info!("script guard: off (LARP_SCRIPT_GUARD=0)");
    } else {
        if larp_loader::enable_script_guard(&hash, image.base()) {
            tracing::info!("script guard: a field of no object reads as zero (LARP_SCRIPT_GUARD=0 turns it off)");
        } else {
            tracing::info!("script guard: not for this build of the title");
        }
        if larp_loader::enable_script_list_guard(&hash, image.base()) {
            tracing::info!("script missing-list guard on");
        }
    }
    if larp_loader::enable_script_null_guard(&hash, image.base()) {
        tracing::info!("script null guard on (LARP_SCRIPT_NULL=0 disables)");
    }
    larp_hle::modules::kernel::save_pipelines_on_console_close();
    // Every thread's stack when the title stops for good (the stall observer).
    larp_hle::modules::d3d12x::stacks_at_stall(larp_loader::dump_stacks);
    #[cfg(feature = "diagnostics")]
    diagnostics();
    // Before any hook: it aims the title's instructions at moved arrays, and a detour's copy of some would not follow.
    crate::subrender::recording_threads(&hash, image.base());
    bvh_builder(&image, &hash)?;
    crate::hooks::constant_uploads(&hash, image.base());
    crate::csm_tuning::install(&hash, image.base());
    crate::hooks::fence_wait(&hash, image.base());
    crate::hooks::spatial_audio_init(&hash, image.base());
    // SAFETY: the image matches the original hash and the title has not started.
    unsafe { crate::hooks::audio_mix_unlock(&hash, image.base()) };
    if larp_game::hooks::hooks(&hash).is_some() {
        crate::audio_cmd_ring::start(image.base());
    }
    crate::hooks::capacities(&hash, image.base());
    // SAFETY: this is the mapped image for this hash, before the title runs.
    unsafe { crate::hooks::range_allocator(&hash, image.base()) };
    // Pool guards (larp-more-better v0.6.3, Wave 6L): more parallel-for batch
    // contexts, the long-session record pools, the pool-full trap, and the
    // vehicle free list's cycle/out-of-bounds checks and lock.
    crate::jobpool::install(&hash, image.base());
    crate::poolfix::install(&hash, image.base());
    // VODKA #3802 (GPL-3.0-or-later). Pool sizing defaults on, but the
    // scratch fallback can omit textures on overflow and is opt-in only.
    if std::env::var_os("LARP_RECORD_POOL_FALLBACK").is_some_and(|v| v == "1") {
        crate::record_room::install_fallback(&hash, image.base());
    }
    crate::poolfull::install(&hash, image.base());
    // SAFETY: the mapped title image; no title thread runs yet.
    unsafe { crate::object_room::install(&hash, image.base()) };
    crate::vehfree::install(&hash, image.base(), image.info().size_of_image as usize);
    crate::vehlock::install();
    // SAFETY: the mapped title image; no title thread runs yet.
    unsafe { larp_hle::crashguard::install(&hash, image.base()) };
    // SAFETY: the mapped title image; no title thread runs yet.
    unsafe { larp_hle::repairguard::install(&hash, image.base()) };
    // Record-set overflow guard (larp-more-better v0.6.3): only acts on the
    // retail build whose bytes it verifies; `LARP_RECSET_GUARD=0` disables it.
    let known_build = larp_game::hooks::hooks(&hash).is_some();
    // SAFETY: the mapped title image of that size; no title thread runs yet.
    unsafe { larp_hle::recguard::install(image.base(), image.info().size_of_image as usize, known_build) };
    // SAFETY: the mapped title image; no title thread runs yet.
    unsafe { larp_hle::viewwatch::install(&hash, image.base()) };
    // SAFETY: the mapped title image; no title thread runs yet.
    unsafe { larp_hle::exit_game::install(&hash, image.base()) };
    // RT Ultra (larp-more-better v0.6.3): always-on Q3 ray-tracing guards plus the opt-in
    // `LARP_RT_ULTRA`/`LARP_RT_EXPERIMENTAL` tuning. It writes retail-build globals, so only the
    // known build gets it; there is no per-frame settings hook here, so a 250 ms thread re-applies it.
    if known_build {
        larp_hle::rtultra::install(image.base());
        // SAFETY: the mapped title image, for good, and the build those places are of.
        unsafe { larp_rays::install(image.base()) };
        let started = std::thread::Builder::new().name("larp-rt-ultra".to_owned()).spawn(|| loop {
            larp_hle::rtultra::frame();
            larp_rays::frame();
            crate::jobpool::say_waits();
            std::thread::sleep(std::time::Duration::from_millis(250));
        });
        if let Err(error) = started {
            tracing::warn!("RT Ultra: fallback thread did not start: {error}");
        }
    } else {
        tracing::warn!("RT Ultra: skipped (not the retail build)");
    }
    crate::pieces::install(&hash, image.base()).map_err(anyhow::Error::msg)?;
    crate::hooks::stream_pager(&hash, image.base(), stream_budget.map(|mb| mb << 20)).map_err(anyhow::Error::msg)?;
    crate::mips::install(&hash, image.base()).map_err(anyhow::Error::msg)?;
    crate::hooks::streamed_final(&hash, image.base());
    larp_hle::mouselook::install_for(&hash, image.base());
    larp_hle::mapmark::install_for(&hash, image.base());
    larp_hle::vehicle::install_for(&hash, image.base());
    larp_hle::native_actions::install_for(&hash, image.base());
    larp_hle::modules::achievements::install_for(&hash, image.base());
    // Task-graph join wake (`LARP_JOIN_WAKE`, `LARP_JOINWAKE_5DF640`): it
    // compares `Job_PoolWakeWorkers` and `Job_QueuePop` byte for byte, so it
    // goes in before the SysDependency futex detours the one and the spin
    // fixes replace the other; at run time its wakes go through the futex.
    // SAFETY: the mapped title image; no title thread runs yet.
    unsafe { larp_hle::joinwake::install(&hash, image.base(), None) };
    crate::hooks::render_phases(&hash, image.base());
    crate::hooks::render_phases_create(&hash, image.base());
    crate::hooks::reflex(&hash, image.base());
    // SysDependency worker futex (`LARP_JOB_FUTEX`, `LARP_PHASE_AWARE_SPIN`,
    // `LARP_SYSDEP_EXACT_WAKE`, `LARP_SYSDEP_LINKED_RECHECK`).
    crate::hooks::sysdep_futex(&hash, image.base());
    crate::hooks::global_tables(&hash, image.base());
    crate::hooks::descriptor_tables(&hash, image.base());
    crate::hooks::wcheap_final(&hash, image.base());
    let rr_at_start = dlss(&hash, &image)?;
    // The upscaler is optional. The GPU is required for CPU-addressed
    // textures, including the first water readback. Stop before spawn_main
    // with the original initialization error instead of aborting there.
    larp_gpu::require_gameplay_device().map_err(anyhow::Error::msg)?;
    if larp_gpu::rayregen::asked() {
        match larp_gpu::rayregen::prepare() {
            Ok(line) => {
                println!("dlss           FSR Ray Regeneration: {line}");
                if !larp_hle::dlss::wanted() {
                    println!("dlss           FSR Ray Regeneration: LARP_UPSCALER=off; jitter stays [0,0], inverted depth is assumed, and frame resets are not hooked");
                }
            }
            Err(why) => println!("dlss           FSR Ray Regeneration not there: {why}"),
        }
    }
    apply_denoiser_patches(&hash, image.base(), rr_at_start);
    crate::hooks::view_pool_free(&hash, image.base());
    crate::hooks::stream_band_choice(&hash, image.base());
    // Trees above the title's own quality vanish without it (`tree_quality`).
    // SAFETY: the mapped title image of this hash; no title thread runs yet.
    if larp_hle::settings::trees_asked() && unsafe { crate::tree_quality::install(&hash, image.base()) }? {
        larp_hle::settings::trees_fixed();
    }
    crate::hooks::settings(&hash, image.base());
    // Beer RR raw reflections (LARP_RR_RAW_TITLE=beer, off by default): checks the boot and
    // writes the title's Beer sites; any refusal leaves the title on its stock path.
    if known_build {
        larp_hle::rrtitle::arm_at_boot(image.base(), rr_at_start).map_err(anyhow::Error::msg)?;
    } else {
        larp_hle::rrtitle::refuse_at_boot("unknown_build");
    }
    crate::hooks::first_person(&hash, image.base());
    crate::hooks::turn_limit(&hash, image.base());
    crate::hooks::sun_shadow_layers(&hash, image.base());
    crate::hooks::population(&hash, image.base());
    // SAFETY: the mapped title image; no title thread runs yet.
    unsafe { larp_hle::color_filter::install(&hash, image.base()) };
    crate::hooks::aim_vignette(&hash, image.base());
    crate::phone_exposure::install(&hash, image.base());
    // SAFETY: this image is mapped for the original hash, before any title thread starts.
    unsafe { gi_ultra::full_reflections(&hash, image.base()) };
    crate::hooks::rain_height_range(&hash, image.base());
    crate::weather::install(&hash, image.base());
    crate::rain::install(&hash, image.base(), image.info().size_of_image as usize, crate::weather::installed());
    crate::copyback::install(&hash, image.base()).map_err(anyhow::Error::msg)?;
    crate::hair::install(image.base(), image.info().size_of_image as usize);
    // The streets' globe lamps light the road from afar as well (`LARP_STREET_LAMPS`).
    // SAFETY: the mapped title image; no title thread runs yet.
    unsafe { crate::street_lamps::install(&hash, image.base()) };
    // The ripples and foam of small waters against their turn of every frame
    // (`LARP_WATER_DISTURBER_ORDER`): before the lock it compares is replaced.
    // SAFETY: the mapped title image; no title thread runs yet.
    unsafe { larp_hle::water_order::install(&hash, image.base(), image.info().size_of_image as usize) };
    // The waves of shallow water at one speed at any frame rate (`LARP_WATER_STEP`).
    // SAFETY: the mapped title image; no title thread runs yet.
    unsafe { crate::water_step::install(&hash, image.base()) };
    crate::hooks::mip_counts(&hash, image.base());
    // Saves wait as long for memory at 240 fps as at 30 (`LARP_BUFFER_DEADLINE`).
    // SAFETY: the mapped title image; no title thread runs yet.
    unsafe { crate::buffer_deadline::install(&hash, image.base()) }.map_err(anyhow::Error::msg)?;
    #[cfg(feature = "diagnostics")]
    crate::hooks::speech(&hash, image.base());
    crate::hooks::video_planes(&hash, image.base());
    crate::heap_events::heap_events(&hash, image.base());
    // Other hooks check the entry bytes of the lock and
    // the job pop these replace (`LARP_TTAS_SPINFIX`).
    crate::hooks::spin_fixes(&hash, image.base());
    // larp-more-better v0.6.3 (GPL-3.0-or-later): after all detours, before title threads.
    if title_opt_requested(|key| std::env::var(key).ok()) {
        crate::title_opt::install(&hash, image.base(), image.info());
    }
    let late = LateDlls {
        host: resolver.host.clone(),
        title_dir: title_dir.to_owned(),
        cache_dir: images,
        policy,
        mapped: std::sync::Mutex::new(dlls.clone()),
        lock: LoaderLock::default(),
    };
    larp_hle::runtime::set_title_dll_loader(Box::new(move |file| {
        late.load(file, show).map_err(|e| format!("{e:#}"))
    }));
    // Title image mapping, TLS rewrites, import binding, and all Tequila hooks
    // are complete while no title thread runs yet. Load deferred native mods
    // and plugin hosts now so they see the final image without racing hooks.
    deferred_mods.load(&image_file, image.base(), image.info().size_of_image);
    // After the mods: one may have the title's script update already.
    // SAFETY: the mapped title image; no title thread runs yet.
    unsafe { larp_hle::modules::gameinput::install_impulse_triggers(&hash, image.base()) };
    // SAFETY: imports are bound; from here on we run title code.
    let main = unsafe { Arc::new(image).spawn_main(dlls, larp_hle::modules::placement::title_thread)? };
    let code = main
        .join()
        .map_err(|_| anyhow::anyhow!("title main thread panicked"))??;
    // A direct entry-point return bypasses the CRT exit hook. Drain before
    // the loader's atexit handler ends the other threads.
    larp_hle::modules::lifecycle::drain_saves();
    crate::audio_cmd_ring::report("exit");
    println!("title exited with {code}");
    Ok(())
}

/// What must be in place before the device is made: the settings, the
/// placement of threads, the reports of a crash inside the driver, the low
/// addresses the driver could take, and the timers.
fn before_the_device(temp: &Path) {
    larp_core::thread_policy::init();
    // Register before placement::start's legacy background callback. Priority
    // only and disabled modes preserve the existing worker placement.
    if larp_core::thread_policy::soft_background_enabled() {
        larp_gpu::on_background_thread(background_worker);
    }
    start_pgo_flusher();
    // Host device creation (including upscaler setup) can map driver caches
    // before the title has a chance to reserve its 32-bit graphics heap.
    larp_hle::modules::xmem::reserve_low4g_cushion();
    #[cfg(windows)]
    {
        // mimalloc reads its Windows page-size options before main. Supply
        // a dedicated arena after the low-address guest reservation instead.
        unsafe extern "C" {
            fn mi_manage_os_memory(
                start: *mut std::ffi::c_void,
                size: usize,
                committed: bool,
                pinned: bool,
                zero: bool,
                numa_node: i32,
            ) -> bool;
        }
        // SAFETY: the global allocator links mimalloc v3 with this exact ABI.
        unsafe { larp_core::large_pages::init(mi_manage_os_memory) };
    }
    // Which processors title threads run on, before anything starts one.
    larp_hle::modules::placement::start();
    // A copy of the saves, before the title has them.
    larp_backups::make(&larp_hle::runtime::title().saves());
    // The settings file before the hooks that read it.
    larp_hle::settings::load(larp_hle::runtime::title().settings_file());
    larp_loader::report_crashes();
    larp_loader::log_crashes_to(temp.with_file_name("crashes.log"));
    // Before anybody asks for a screen in HDR; every end turns it back.
    larp_hdr::begin(&larp_hle::runtime::title().settings_file(), larp_gpu::hdr::wanted(), None);
    larp_loader::before_a_crash_ends_it(larp_hdr::end);
    larp_hle::modules::kernel::report_host_aborts();
    larp_hle::runtime::use_console_timers();
}

/// The title's calls into the console's ray-tracing structure builder
/// (`XboxBvhBuilder.dll`) go to `larp_gpu::bvh`, which answers the prebuild with the host's
/// sizes and the build, rehydrate and copy calls with host structures alone (the prebuild with
/// the DLL's own when the host has no ray tracing), and the title's structure memory is the
/// layer's buffers (`crate::hooks::bvh_memory`). Only if all four imports are there and both
/// memory functions are detoured; else no import is touched (a detour placed runs the function
/// as it was), and nothing builds the title's structures.
fn bvh_builder(image: &larp_loader::LoadedImage, hash: &str) -> Result<()> {
    use larp_hle::bvh;
    const DLL: &str = "xboxbvhbuilder";
    const PREBUILD: &str = "?GetRaytracingAccelerationStructurePrebuildInfo@XboxBvhBuilder@@";
    let imports = [
        (PREBUILD, bvh::prebuild as *const () as usize),
        ("?BuildRaytracingAccelerationStructureBatched2X@XboxBvhBuilder@@", bvh::build as *const () as usize),
        ("?RehydrateRaytracingAccelerationStructureBatched2X@XboxBvhBuilder@@", bvh::rehydrate as *const () as usize),
        ("?CopyRaytracingAccelerationStructure@XboxBvhBuilder@@", bvh::copy as *const () as usize),
    ];
    // All four first: one missing, or bound to nothing (the prebuild's is called without host
    // ray tracing), leaves every slot as it was.
    let bound = |symbol: &str| image.bound_import(DLL, symbol).is_some_and(|(_, at)| at != 0);
    if let Some((missing, _)) = imports.iter().find(|(symbol, _)| !bound(symbol)) {
        tracing::warn!("hook: none for the ray-tracing structure builder: no bound import {missing}");
        return Ok(());
    }
    if !crate::hooks::bvh_memory(hash, image.base()) {
        tracing::warn!("hook: none for the ray-tracing structure builder: its structure memory's functions are not detoured");
        return Ok(());
    }
    let mut console_prebuild = 0;
    for (symbol, entry) in imports {
        let original = image.hook_import(DLL, symbol, entry)?;
        if symbol == PREBUILD {
            console_prebuild = original.unwrap_or(0);
        }
        tracing::debug!("hook: {symbol} (host ray tracing)");
    }
    bvh::now_hooked(console_prebuild);
    Ok(())
}

/// Unless `LARP_UPSCALER=off`: the title's FidelityFX upscaler is answered
/// by DLSS or FSR (`larp_gpu::dlss`, `larp_gpu::fsr`): the four
/// FidelityFX imports go to the layer and the title's upscaler pick is
/// detoured to the FidelityFX path. Everything is checked first (the build's
/// hooks, the imports, NGX and AMD's runtime on the host device); each of
/// the two missing is said, and with neither the title is left as it is.
fn dlss(hash: &str, image: &larp_loader::LoadedImage) -> Result<bool> {
    use larp_hle::dlss;
    let mode = larp_game::hooks::hooks(hash).and_then(|h| h.upscaler_mode);
    if !dlss::wanted() {
        if let Some(mode) = mode {
            crate::hooks::upscaler_fallback(image.base(), &mode);
        }
        return Ok(false);
    }
    let not_used = |why: &str| {
        println!("dlss           not used: {why}");
        dlss::not_used(why);
    };
    const DLL: &str = "amd_fidelityfx_loader_xbox";
    let Some(mode) = mode else {
        not_used("no hooks for this build (the upscaler's pick)");
        return Ok(false);
    };
    let imports = [
        ("ffxCreateContext", dlss::create_context as *const () as usize),
        ("ffxDestroyContext", dlss::destroy_context as *const () as usize),
        ("ffxDispatch", dlss::dispatch as *const () as usize),
        ("ffxQuery", dlss::query as *const () as usize),
    ];
    if let Some((missing, _)) = imports.iter().find(|(symbol, _)| image.bound_import(DLL, symbol).is_none()) {
        not_used(&format!("no import {missing}"));
        return Ok(false);
    }
    // Each upscaler readied by itself: one missing leaves the other.
    let mut ready = false;
    for (upscaler, name, prepared) in [
        (dlss::DLSS, "DLSS", dlss::prepare()),
        (dlss::FSR, "FSR", larp_hle::fsr::prepare()),
        (dlss::XESS, "XeSS", larp_hle::xess::prepare()),
    ] {
        match prepared {
            Ok(line) => {
                println!("dlss           {name}: {line}");
                ready = true;
            }
            Err(why) => {
                println!("dlss           {name} not there: {why}");
                dlss::missing(upscaler, &why);
            }
        }
    }
    if !ready {
        crate::hooks::upscaler_fallback(image.base(), &mode);
        not_used("none of DLSS, FSR and XeSS is there");
        return Ok(false);
    }
    // The imports first: only the FidelityFX path calls them, and it is not
    // taken until the pick is detoured. The console's FidelityFX code is
    // never called.
    for (symbol, entry) in imports {
        image.hook_import(DLL, symbol, entry)?;
        tracing::debug!("hook: {symbol} (LARP_UPSCALER)");
    }
    let hooked = crate::hooks::upscaler_mode(image.base(), &mode);
    if hooked {
        // Frame generation goes by the upscaler dispatch's inputs.
        crate::hooks::camera_source(hash, image.base());
        // Each generator's answer: DLSS's where Streamline is set up,
        // AMD's where its runtime loads (`larp_hle::ffx::prepare`).
        for line in larp_hle::dlssfg::prepare() {
            println!("dlss           {line}");
        }
    }
    Ok(hooked && dlss::rr_at_start() && larp_hle::rr::asked())
}

fn apply_denoiser_patches(hash: &str, base: usize, _rr_active: bool) {
    let Some(build) = larp_game::identify(hash) else {
        return;
    };
    let setting = std::env::var("LARP_TITLE_DENOISERS").unwrap_or_default();
    let setting = setting.trim();
    // Keep the title's reflection & shadow denoisers intact by default even
    // when Ray Reconstruction is active: disabling the reflection spatial
    // filters causes car-window red/salmon reflection artifacts and up to
    // 16-34% reflective-scene GPU regressions (PR #930 A/B). Explicit opt-in
    // remains available via `LARP_TITLE_DENOISERS=0` or `=reflections`.
    let (why, lists): (&str, &[&[larp_game::CodePatch]]) = if setting == "0" {
        ("LARP_TITLE_DENOISERS=0", &[build.denoiser_filters, build.denoiser_histories])
    } else if setting.eq_ignore_ascii_case("reflections") {
        ("LARP_TITLE_DENOISERS=reflections", &[build.denoiser_filters])
    } else {
        ("", &[])
    };
    let mut patched = 0usize;
    for list in lists {
        for p in *list {
            // SAFETY: checked `expect` bytes inside the mapped title image before title threads start.
            match unsafe { larp_loader::patch(base + p.rva, p.expect, p.write) } {
                Ok(()) => patched += 1,
                Err(e) => tracing::warn!(patch = p.name, rva = format_args!("{:#x}", p.rva), "{why}: denoiser patch skipped: {e}"),
            }
        }
    }
    if patched > 0 {
        println!("dlss           {why}: patched {patched} title denoiser site(s)");
    }
}

/// The debugging aids (README): scheduled stack dumps.
#[cfg(feature = "diagnostics")]
fn diagnostics() {
    larp_loader::dump_stacks_on_schedule();
    larp_hle::modules::audio::timing_probe();
}

/// DLLs the host or our runtime provide are never taken from the title.
fn title_dll(host: &larp_hle::HostPolicy, dll: &str) -> bool {
    !host.allows(dll) && !larp_hle::registry().iter().any(|m| m.serves(dll))
}

/// Title DLLs the title loads itself (`LoadLibrary`) that nothing imports,
/// e.g. The title's upscaler behind its FidelityFX loader.
struct LateDlls {
    host: larp_hle::HostPolicy,
    title_dir: std::path::PathBuf,
    cache_dir: std::path::PathBuf,
    policy: larp_loader::UnimplementedPolicy,
    /// Every title DLL mapped so far, to bind new ones against.
    mapped: std::sync::Mutex<Vec<(String, larp_loader::LoadedImage)>>,
    lock: LoaderLock,
}

impl LateDlls {
    /// Every `LoadLibrary` of the title comes here first. Returns a title
    /// image called `file`, mapping it and the title DLLs it needs first,
    /// binding them and running their `DllMain` on the calling thread, as
    /// the Windows loader would; `None` if `file` is no title image.
    fn load(
        &self,
        file: &str,
        show: impl Fn(&str, larp_loader::BindReport),
    ) -> Result<Option<usize>> {
        use larp_hle::runtime::{forget_image, image_named, set_image_path};
        // Waits while another thread initialises a DLL; a `DllMain` that
        // loads another DLL re-enters.
        self.lock.hold(|| {
            if let Some(base) = image_named(file) {
                return Ok(Some(base));
            }
            let new = {
                let mut mapped = self.mapped.lock().unwrap_or_else(|e| e.into_inner());
                let wanted = |dll: &str| title_dll(&self.host, dll) && image_named(dll).is_none();
                let new = larp_loader::load_title_dll(
                    file,
                    &self.title_dir,
                    &self.cache_dir,
                    &wanted,
                )?;
                let hle = larp_hle::HleResolver::new(self.host.clone());
                let old = larp_loader::WithTitleDlls {
                    inner: &hle,
                    dlls: &mapped,
                };
                let resolver = larp_loader::WithTitleDlls {
                    inner: &old,
                    dlls: &new,
                };
                for (name, dll) in &new {
                    println!(
                        "title dll      {name} at {:#x} (loaded by the title)",
                        dll.base()
                    );
                    show(name, dll.bind_imports(&resolver, self.policy)?);
                    set_image_path(dll.base(), &self.title_dir.join(name));
                }
                // Visible before their `DllMain`s run, which may load more.
                mapped.extend(new.iter().cloned());
                new
            };
            let failed = new.iter().enumerate().find_map(|(i, (name, dll))| {
                // SAFETY: bound above, dependencies attached first.
                let attached = unsafe { dll.attach() };
                attached
                    .err()
                    .map(|e| (i, e.context(format!("attaching {name}"))))
            });
            let Some((i, error)) = failed else {
                return Ok(new.last().map(|(_, dll)| dll.base()));
            };
            // As `LoadLibrary` does when a `DllMain` fails: detach what this
            // load attached (the failed one too) and unmap all of it.
            let bases: Vec<_> = new.iter().map(|(_, d)| d.base()).collect();
            self.mapped
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .retain(|(_, d)| !bases.contains(&d.base()));
            for (_, done) in new[..=i].iter().rev() {
                // SAFETY: attached (or failing to) on this thread just now.
                unsafe { done.detach() };
            }
            for (_, dll) in new {
                forget_image(dll.base());
                // SAFETY: detached, and no title code holds it yet.
                unsafe { dll.unload() };
            }
            Err(error)
        })
    }
}

/// The Windows loader lock's shape: one thread at a time, re-entered by
/// the thread that holds it.
#[derive(Default)]
struct LoaderLock {
    owner: std::sync::Mutex<(Option<std::thread::ThreadId>, usize)>,
    free: std::sync::Condvar,
}

impl LoaderLock {
    fn hold<T>(&self, f: impl FnOnce() -> T) -> T {
        let me = std::thread::current().id();
        let lock = || self.owner.lock().unwrap_or_else(|e| e.into_inner());
        {
            let mut owner = lock();
            while owner.0.is_some_and(|o| o != me) {
                owner = self.free.wait(owner).unwrap_or_else(|e| e.into_inner());
            }
            *owner = (Some(me), owner.1 + 1);
        }
        let result = f();
        let mut owner = lock();
        owner.1 -= 1;
        if owner.1 == 0 {
            owner.0 = None;
            self.free.notify_one();
        }
        result
    }
}
