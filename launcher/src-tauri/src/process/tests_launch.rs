// Adapted from VK 94ca6b8 (GPL-3.0-or-later).
use super::*;
use std::ffi::OsStr;

#[test]
fn auto_ultrawide_leaves_the_native_display_size_to_the_game() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::write(root.join(GAME_EXE), b"exe").unwrap();
    let mut cfg = Config::default();
    cfg.paths.game_dir = root.into();
    cfg.paths.larp_exe = root.join("tequila.exe");
    cfg.paths.cache_dir = root.join("cache");
    cfg.paths.data_dir = root.join("data");
    cfg.launch.prepare_mode = "balanced".into();
    for console in ["series-s", "series-x"] {
        cfg.launch.console = console.into();
        for ultrawide in [true, false] {
            cfg.launch.ultrawide = ultrawide;
            for resolution in [DEFAULT, "3440x1440"] {
                cfg.launch.resolution = resolution.into();
                let cmd = prepare_command(&cfg, root, Kind::Play).unwrap();
                let env = |name: &str| {
                    cmd.get_envs()
                        .find(|(k, _)| *k == OsStr::new(name))
                        .and_then(|(_, v)| v)
                };
                // (Auto without Ultrawide goes by the screen of whoever runs the tests.)
                let auto = crate::hardware::auto_size(&cfg.launch, crate::hardware::current_display(&cfg.launch));
                assert!(!ultrawide || auto.is_none());
                let size = if resolution == DEFAULT { auto } else { Some(resolution.to_owned()) };
                assert_eq!(env("LARP_RESOLUTION"), size.as_deref().map(OsStr::new));
                assert_eq!(
                    env("LARP_ULTRAWIDE"),
                    ultrawide.then(|| OsStr::new("1"))
                );
            }
        }
    }
}

#[test]
fn play_makes_the_players_files_readable_for_the_game() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::write(root.join(GAME_EXE), b"exe").unwrap();
    let mut cfg = Config::default();
    cfg.paths.game_dir = root.into();
    cfg.paths.larp_exe = root.join("tequila.exe");
    cfg.paths.cache_dir = root.join("cache");
    cfg.paths.data_dir = root.join("data");
    let settings = crate::settings::path(&cfg.paths.data_dir);
    let bindings = root.join("bindings.ini");
    fs::create_dir_all(settings.parent().unwrap()).unwrap();
    let wide = |text: &str| [vec![0xff, 0xfe], text.encode_utf16().flat_map(u16::to_le_bytes).collect()].concat();
    let (picture, keys) = ("[picture]\r\nupscaler = fsr ; für mich\r\n", "# größer\r\nMoveUp = Up\r\n");
    fs::write(&settings, wide(picture)).unwrap();
    fs::write(&bindings, wide(keys)).unwrap();
    // A look at the command changes nothing.
    {
        let _dry_run = DryRunGuard::enter();
        prepare_command(&cfg, root, Kind::Play).unwrap();
    }
    assert_eq!((fs::read(&settings).unwrap(), fs::read(&bindings).unwrap()), (wide(picture), wide(keys)));
    prepare_command(&cfg, root, Kind::Play).unwrap();
    assert_eq!(fs::read_to_string(&settings).unwrap(), picture);
    assert_eq!(fs::read_to_string(&bindings).unwrap(), keys);
}

#[test]
fn auto_leaves_a_resolution_chosen_in_the_game_alone() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::write(root.join(GAME_EXE), b"exe").unwrap();
    let mut cfg = Config::default();
    cfg.paths.game_dir = root.into();
    cfg.paths.larp_exe = root.join("tequila.exe");
    cfg.paths.cache_dir = root.join("cache");
    cfg.paths.data_dir = root.join("data");
    cfg.launch.console = "series-x".into();
    let file = crate::settings::path(&cfg.paths.data_dir);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let auto = crate::hardware::auto_size(&cfg.launch, crate::hardware::current_display(&cfg.launch));
    for (text, chosen) in [
        ("[picture]\nresolution = 3840x2160 # mine\n", Some("3840x2160")),
        ("[picture]\nresolution = 3200x1350\n", Some("3200x1350")),
        ("[picture]\nresolution = 2560X1440\n", Some("2560x1440")),
        ("[picture]\nresolution = 1920x1080\nresolution = nonsense\n", Some("1920x1080")),
        ("[picture]\nresolution = 1920x1080\nresolution = default\n", None),
        ("[picture]\nresolution = 1\n", None),
        ("[picture]\nhdr = on\n", None),
    ] {
        fs::write(&file, text).unwrap();
        assert_eq!(crate::settings::chosen_resolution(&cfg.paths.data_dir).unwrap().as_deref(), chosen, "{text}");
        let told = |cfg: &Config| {
            let cmd = prepare_command(cfg, root, Kind::Play).unwrap();
            cmd.get_envs().find(|(k, _)| *k == OsStr::new("LARP_RESOLUTION")).and_then(|(_, v)| v).map(|v| v.to_string_lossy().into_owned())
        };
        cfg.launch.resolution = DEFAULT.into();
        assert_eq!(told(&cfg), auto.clone().filter(|_| chosen.is_none()), "{text}");
        // One chosen in the launcher counts first, as before.
        cfg.launch.resolution = "2560x1080".into();
        assert_eq!(told(&cfg).as_deref(), Some("2560x1080"), "{text}");
    }
}

#[test]
fn a_resolution_chosen_in_the_game_outlives_a_change_in_the_launcher() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::write(root.join(GAME_EXE), b"exe").unwrap();
    let mut cfg = Config::default();
    cfg.paths.game_dir = root.into();
    cfg.paths.larp_exe = root.join("tequila.exe");
    cfg.paths.cache_dir = root.join("cache");
    cfg.paths.data_dir = root.join("data");
    cfg.launch.console = "series-x".into();
    let dir = cfg.paths.data_dir.clone();
    let file = crate::settings::path(&dir);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let chosen = || crate::settings::chosen_resolution(&dir).unwrap();
    let hdr = crate::settings::Values::from([("hdr".into(), "off".into())]);
    let changes: [(&str, &dyn Fn()); 3] = [
        ("one option", &|| drop(crate::settings::save(&dir, &hdr).unwrap())),
        ("options with a backup", &|| drop(crate::settings::save_with_backup(&dir, &hdr).unwrap())),
        ("a console's preset", &|| drop(crate::settings::apply_console_preset(&dir, "series-x").unwrap())),
    ];
    for (what, change) in changes {
        fs::write(&file, "[picture]\nresolution = 3200x1350 # mine\nhdr = on\n").unwrap();
        change();
        assert_eq!(chosen().as_deref(), Some("3200x1350"), "{what}");
        let cmd = prepare_command(&cfg, root, Kind::Play).unwrap();
        assert!(!cmd.get_envs().any(|(k, v)| k == OsStr::new("LARP_RESOLUTION") && v.is_some()), "{what}");
    }
    // "Reset all" puts this one back too, and its undo brings it again.
    crate::settings::reset(&dir, true).unwrap();
    assert_eq!(chosen(), None);
    crate::settings::restore_settings_backup(&dir).unwrap();
    assert_eq!(chosen().as_deref(), Some("3200x1350"));
}

#[test]
fn a_stream_budget_brought_along_must_fit_a_small_card() {
    let fit = |budget: Option<u64>, vram_mib: u64, keep: bool| {
        let mut launch = config::LaunchOptions { stream_budget: budget, card_budget: Some(5000), ..Default::default() };
        let said = fit_stream_budget(&mut launch, vram_mib << 20, keep);
        assert_eq!(said.is_some(), launch.stream_budget != budget);
        assert_eq!(launch.card_budget, Some(5000));
        launch.stream_budget
    };
    // A laptop's RTX 4050 (6 GB), an RTX 4060 (8 GB): too much goes, what fits stays.
    for (vram, too_much, fits) in [(5921, 6236, 3000), (5921, 4096, 3947), (8188, 6236, 5458)] {
        assert_eq!(fit(Some(too_much), vram, false), None, "{vram}");
        assert_eq!(fit(Some(too_much), vram, true), Some(too_much), "{vram}: LARP_STREAM_BUDGET_FIT=0");
        assert_eq!(fit(Some(fits), vram, false), Some(fits), "{vram}");
    }
    // Nothing is known of the card, it shares the PC's memory, or it is large.
    for vram in [0, 128, 2048, 10_240, 12_282, 24_564] {
        assert_eq!(fit(Some(20_000), vram, false), Some(20_000), "{vram}");
    }
    assert_eq!(fit(None, 5921, false), None);
}

#[test]
fn a_budget_left_out_reaches_neither_program() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    fs::write(root.join(GAME_EXE), b"exe").unwrap();
    let mut cfg = Config::default();
    cfg.paths.game_dir = root.into();
    cfg.paths.larp_exe = root.join("tequila.exe");
    cfg.paths.cache_dir = root.join("cache");
    cfg.paths.data_dir = root.join("data");
    cfg.launch.stream_budget = Some(6236);
    let given = |cfg: &Config| {
        let starter = prepare_command(cfg, root, Kind::Play).unwrap().get_args().any(|arg| arg == "--stream-budget");
        let game = native::environment(cfg, root, None).iter().any(|(name, _)| *name == "LARP_STREAM_BUDGET_MB");
        (starter, game)
    };
    assert_eq!(given(&cfg), (true, true));
    assert!(fit_stream_budget(&mut cfg.launch, 5921 << 20, false).is_some());
    assert_eq!(given(&cfg), (false, false));
}
