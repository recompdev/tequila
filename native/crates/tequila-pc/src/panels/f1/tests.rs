use super::*;

/// One picture as a PNG file, over a grey that stands for the game.
pub(in crate::panels) fn png(path: &Path, output: [u32; 2], pane: &crate::panels::Pane) {
    let [w, h] = output;
    let mut rows = Vec::new();
    for y in 0..h {
        rows.push(0u8);
        for x in 0..w {
            let (px, py) = (x.wrapping_sub(pane.at[0]), y.wrapping_sub(pane.at[1]));
            let texel = if px < pane.size[0] && py < pane.size[1] { pane.texels[(py * pane.size[0] + px) as usize] } else { 0 };
            let under = 96 * (255 - (texel >> 24)) / 255;
            rows.extend([16, 8, 0].map(|at| ((texel >> at & 255) + under).min(255) as u8));
        }
    }
    let crc = |bytes: &[u8]| {
        !bytes.iter().fold(!0u32, |c, &b| (0..8).fold(c ^ u32::from(b), |c, _| if c & 1 != 0 { c >> 1 ^ 0xedb8_8320 } else { c >> 1 }))
    };
    let (a, b) = rows.iter().fold((1u32, 0u32), |(a, b), &v| ((a + u32::from(v)) % 65521, (b + (a + u32::from(v)) % 65521) % 65521));
    let mut packed = vec![0x78, 1];
    let last = rows.chunks(65535).count() - 1;
    for (i, part) in rows.chunks(65535).enumerate() {
        packed.push(u8::from(i == last));
        packed.extend((part.len() as u16).to_le_bytes());
        packed.extend((!(part.len() as u16)).to_le_bytes());
        packed.extend(part);
    }
    packed.extend((b << 16 | a).to_be_bytes());
    let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
    let head = [&w.to_be_bytes()[..], &h.to_be_bytes(), &[8, 2, 0, 0, 0]].concat();
    for (kind, data) in [(b"IHDR", head), (b"IDAT", packed), (b"IEND", Vec::new())] {
        let chunk = [&kind[..], &data].concat();
        file.extend((data.len() as u32).to_be_bytes());
        file.extend(&chunk);
        file.extend(crc(&chunk).to_be_bytes());
    }
    std::fs::write(path, file).unwrap();
}

/// (The menu and its settings are there once in a program, so all of it is one test.)
#[test]
fn the_menu_opens_changes_what_it_shows_and_closes() {
    let _alone = crate::settings::alone();
    let _theirs = crate::panels::tequila::tests::Theirs::new();
    let folder = std::env::temp_dir().join(format!("tequila-menu-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("menu_style.ini"), "language = en\n").unwrap();
    let file = folder.join("settings.ini");
    // (As an older version left them: DLSS 5's levels in a file of their own.)
    let neural_file = folder.join("dlss5.ini");
    std::fs::write(&neural_file, "style = 2\nintensity = 60%\ntone = 0%\nstructure = 35%\nskin = 20%\n").unwrap();
    std::fs::write(&file, "[picture]\nnr_structure = 80%\n").unwrap();
    crate::settings::load(file.clone());
    load(file.clone());
    let level = |row| neural::row(row).values[neural::row(row).at].clone();
    let levels = || ["intensity", "tone", "structure", "skin", "style"].map(level);
    assert_eq!(levels(), ["60%", "0%", "80%", "20%", "Cinematic"]);
    let [kept_levels, theirs] = [&file, &neural_file].map(|f| std::fs::read_to_string(f).unwrap());
    assert!(["nr_intensity = 60%", "nr_structure = 80%", "nr_skin = 20%", "nr_style = cinematic"].iter().all(|line| kept_levels.contains(line)), "{kept_levels}");
    assert!(!["style", "intensity", "tone", "structure", "skin"].iter().any(|row| theirs.contains(row)), "{theirs}");
    // (Chosen in F10, seen in F1, and the other way round.)
    crate::settings::choose("nr_tone", crate::settings::named("nr_tone", "45%").unwrap()).unwrap();
    neural::set(&file, "intensity", None).unwrap();
    neural::set(&file, "skin", Some(0)).unwrap();
    assert_eq!(levels(), ["100%", "45%", "80%", "Auto", "Cinematic"]);
    let output = [2560, 1440];
    let press = |what| {
        input_with_state(what, 0, &[]);
        input_with_state(0, 0, &[])
    };
    assert!(!input_with_state(0, 0, &[]) && overlay::painted((output[0], output[1])).is_none());
    assert!(press(TOGGLE) && menu_open());

    let pictures = std::env::var_os("LARP_TEST_PICTURES").map(PathBuf::from);
    for page in 0..12 {
        let pane = overlay::painted((output[0], output[1])).expect("the menu can be painted");
        assert!(pane.texels.iter().any(|t| t >> 24 == 255) && pane.at[0] + pane.size[0] <= output[0] && pane.at[1] + pane.size[1] <= output[1]);
        if let Some(to) = &pictures {
            png(&to.join(format!("menu-{page:02}.png")), output, &pane);
        }
        press(NEXT_PAGE);
    }

    // A key that goes down and up at once counts once, however long nobody looks.
    let mut panels = crate::panels::Panels::default();
    let mut key = |vk, down| panels.turn(Some(crate::panels::Event::Key { vk, down }), std::time::Instant::now());
    let page = || look::page_now(state().as_ref().unwrap());
    let before = page();
    key(0x22, true);
    key(0x22, false);
    assert_eq!(page(), before + 1);
    key(0x21, true);
    key(0x21, false);
    assert_eq!(page(), before);

    // What is chosen in it is in the settings, and in their file.
    let option = |key: &str| state().as_ref().unwrap().opts.iter().position(|o| o.def.key == key).unwrap();
    let kept = || std::fs::read_to_string(&file).unwrap();
    let crowd = option("crowd_density");
    menu::change(state().as_mut().unwrap(), crowd, Some(0));
    let word = SETTINGS[crowd].choices[0].text;
    assert!(kept().contains(&format!("crowd_density = {word}")), "{}", kept());
    // (Every mode of the upscaler, native too, is there again after a restart.)
    let mode = option("upscaler_mode");
    for pick in (0..SETTINGS[mode].choices.len()).rev().map(Some).chain([None, Some(0)]) {
        menu::change(state().as_mut().unwrap(), mode, pick);
        let word = pick.map_or("default", |i| SETTINGS[mode].choices[i].text);
        assert!(kept().lines().any(|l| l == format!("upscaler_mode = {word}")), "{}", kept());
        crate::settings::load(file.clone());
        let is = crate::settings::shown().into_iter().find(|o| o.def.key == "upscaler_mode").unwrap();
        assert_eq!(same_choice(is.def, is.pick, &SETTINGS[mode]), pick, "{word}");
        assert_eq!(Some(is.usual.as_str()), SETTINGS[mode].target.layer_default());
    }
    let row = extra::start("vignette").unwrap();
    let before = extra::current(state().as_ref().unwrap(), row);
    extra::set(state().as_mut().unwrap(), row, 1 - before);
    assert_eq!(extra::current(state().as_ref().unwrap(), row), 1 - before);
    // The sound's rows are kept in the same file, and all but the last two count at once.
    let audio = [
        ("audio_volume", "35%", true),
        ("audio_mute_background", "on", true),
        ("audio_speakers", "7.1", true),
        ("audio_latency", "safe", true),
        ("audio_cores", "primary", false),
        ("audio_realtime", "on", false),
    ];
    for (key, value, live) in audio {
        let row = extra::start(key).unwrap();
        assert!(base::ready::start(key) && extra::live_row(key) == live, "{key}");
        assert_eq!(extra::current(state().as_ref().unwrap(), row), 0, "{key}: what it is by itself comes first");
        let word = if value == "on" { "1" } else { value };
        let to = extra::values(row).iter().position(|(v, _)| *v == word).unwrap();
        extra::set(state().as_mut().unwrap(), row, to);
        assert_eq!(extra::current(state().as_ref().unwrap(), row), to, "{key}");
        assert!(kept().contains(&format!("{key} = {value}")), "{}", kept());
        extra::set(state().as_mut().unwrap(), row, 0);
        assert_eq!(extra::current(state().as_ref().unwrap(), row), 0, "{key}");
    }
    // The outputs are this PC's, by their names; there may be none.
    let outputs = extra::start("audio_device").unwrap();
    assert!(base::ready::start("audio_device") && extra::live_row("audio_device"));
    let there = extra::values(outputs);
    assert!((1..=13).contains(&there.len()) && there[0].0 == "default");
    assert_eq!(extra::current(state().as_ref().unwrap(), outputs), 0);
    assert_eq!(picture::value_name("audio_device", there[0].0, there[0].1), i18n::text("look.audio.default"));
    if there.len() > 1 {
        extra::set(state().as_mut().unwrap(), outputs, 1);
        assert_eq!(extra::current(state().as_ref().unwrap(), outputs), 1);
        assert!(kept().contains("audio_device = {") && !picture::value_name("audio_device", "#1", "#1").starts_with('#'), "{}", kept());
        extra::set(state().as_mut().unwrap(), outputs, 0);
        assert!(kept().contains("audio_device = default"), "{}", kept());
    }
    // (An export for another PC leaves the output out, and has the rest.)
    let shared = share::render(&share::snapshot(state().as_ref().unwrap()));
    assert!(!shared.contains("audio_device") && shared.contains("audio_volume = "), "{shared}");
    for (page, row, why) in look::dim_rows(state().as_ref().unwrap()) {
        println!("dim: {page} / {row}: {why}");
    }
    // The language of its texts is chosen in it, and kept.
    let language = option("language");
    let german = SETTINGS[language].choices.iter().position(|c| c.text == "de");
    menu::change(state().as_mut().unwrap(), language, german);
    assert_eq!(i18n::language(), "de");
    assert!(std::fs::read_to_string(folder.join("menu_style.ini")).unwrap().contains("language = de"));
    let english = SETTINGS[language].choices.iter().position(|c| c.text == "en");
    menu::change(state().as_mut().unwrap(), language, english);
    // The trainer's rows are the trainer's.
    let trainer = crate::trainer::action_index("invincible_vehicle").unwrap();
    assert!(base::ready::not_ready(state().as_ref().unwrap(), look::Item::Trainer(trainer)).is_none());
    trainer::set(&file, trainer, true);
    assert!(crate::trainer::is_on(trainer));
    trainer::set(&file, trainer, false);

    assert!(!press(TOGGLE) && !menu_open() && overlay::painted((output[0], output[1])).is_none());
    // (That the menu is closed is known to the window too.)
    key(0x21, false);
    assert!(!crate::panels::open());
    std::fs::remove_dir_all(&folder).unwrap();
}

/// A choice of the menu goes to the settings; a list that differs would write another value than the one picked.
/// (Of the menu's live list: `DARNERS` keeps choices this program has nothing for.)
#[test]
fn every_shared_setting_offers_the_same_choices() {
    let mut shared = 0;
    for of in SETTINGS.iter() {
        let Some(ours) = larp_game::settings::SETTINGS.iter().find(|o| o.key == of.key) else { continue };
        shared += 1;
        let choices: Vec<_> = of.choices.iter().map(|c| (c.text, c.value)).collect();
        assert_eq!(choices, ours.choices.iter().map(|c| (c.text, c.value)).collect::<Vec<_>>(), "{}", of.key);
    }
    assert!(shared > larp_game::settings::SETTINGS.len() / 2, "{shared}");
    // This program's own rows are in the menu too, among its start rows, and off or automatic unless chosen.
    for (key, usual) in [("fog_filter", None), ("path_tracing", Some("off")), ("standalone_rtao", Some("off")), ("rr_preset", Some("auto"))] {
        assert!(extra::STARTS.iter().any(|row| row.key == key), "{key}");
        let ours = larp_game::settings::SETTINGS.iter().find(|s| s.key == key);
        assert_eq!(ours.and_then(|s| s.target.layer_default()), usual, "{key}");
    }
    let rate = SETTINGS.iter().find(|s| s.key == "frame_rate").unwrap();
    assert!(rate.choices.windows(2).any(|pair| [pair[0].text, pair[1].text] == ["25", "30"]));
}

#[test]
fn lighting_that_breaks_when_changed_during_play_waits_for_the_next_start() {
    use super::base::game::settings::DARNERS;
    for key in ["rt_local_shadows", "global_illumination_quality"] {
        let shown = SETTINGS.iter().find(|s| s.key == key).unwrap();
        let table = DARNERS.iter().find(|s| s.key == key).unwrap();
        assert!(matches!(shown.when, When::Start(_)), "{key}");
        assert_eq!(shown.when, table.when, "{key}");
        assert!(super::file::when(shown.when).starts_with("Takes effect at the next start ("), "{key}");
    }
}

/// Darner's own table as v0.7.2 has it, with what only Darner's program can do.
#[test]
fn darners_table_keeps_all_of_its_choices() {
    use super::base::game::settings::DARNERS;
    let size = larp_game::settings::size;
    let expected: [(&str, &[(&str, f64)]); 6] = [
        (
            "resolution",
            &[
                ("3840x2160", size(3840, 2160)),
                ("5120x1440", size(5120, 1440)),
                ("3440x1440", size(3440, 1440)),
                ("2560x1440", size(2560, 1440)),
                ("1920x1080", size(1920, 1080)),
                ("1664x936", size(1664, 936)),
                ("1280x720", size(1280, 720)),
            ],
        ),
        (
            "frame_rate",
            &[("30", 30.0), ("40", 40.0), ("60", 60.0), ("80", 80.0), ("100", 100.0), ("120", 120.0), ("144", 144.0), ("240", 240.0), ("unlimited", 1000.0)],
        ),
        ("upscaler", &[("off", 0.0), ("dlss", 1.0), ("fsr", 2.0), ("dittosr", 3.0)]),
        ("frame_generation", &[("off", 0.0), ("2x", 1.0), ("3x", 2.0), ("4x", 3.0), ("5x", 4.0), ("6x", 5.0)]),
        ("frame_generator", &[("dlss", 1.0), ("fsr", 2.0), ("mvfg", 3.0), ("ditto", 4.0)]),
        ("frame_warp_reach", &[("1.0°", 1.0), ("1.5°", 1.5), ("1.9°", 1.9), ("2.5°", 2.5), ("3.0°", 3.0), ("4.0°", 4.0)]),
    ];
    for (key, choices) in expected {
        let row = DARNERS.iter().find(|s| s.key == key).unwrap();
        assert_eq!(row.choices.iter().map(|c| (c.text, c.value)).collect::<Vec<_>>(), choices, "{key}");
    }
}

#[test]
fn a_choice_is_found_by_its_text_and_not_by_its_place() {
    let ours = larp_game::settings::SETTINGS.iter().find(|s| s.key == "resolution").unwrap();
    let turned: Vec<_> = SETTINGS.iter().find(|s| s.key == "resolution").unwrap().choices.iter().rev().copied().collect();
    let menus = Setting { choices: turned.leak(), ..*SETTINGS.iter().find(|s| s.key == "resolution").unwrap() };
    for (i, c) in ours.choices.iter().enumerate() {
        assert_eq!(menus.choices[same_choice(ours, Some(i), &menus).unwrap()].text, c.text);
    }
    assert_eq!(same_choice(ours, None, &menus), None);
    // Each choice of the menu names the one of the settings.
    for of in SETTINGS.iter().filter(|s| s.target != Target::Language) {
        for (i, c) in of.choices.iter().enumerate() {
            assert_eq!(settings::named(of.key, c.text), Ok(Some(i)), "{} = {}", of.key, c.text);
        }
        assert_eq!(settings::named(of.key, "default"), Ok(None), "{}", of.key);
    }
}

/// The goals that want no cap get the highest one there is, under a name the settings know. (A pair whose value the setting does not have is left
/// out without a word, and the player's own cap would stay.)
#[test]
fn a_goal_without_a_cap_takes_the_highest_there_is() {
    use super::look::studio;
    let opts = SETTINGS.iter().map(|def| Opt { def, wanted: None, running: None, title: None, env: None, ready: true }).collect();
    let path = std::env::temp_dir().join(format!("tequila-goals-{}", std::process::id())).join("settings.ini");
    let s = State { path, file: file::File::parse(""), opts, menu: menu::Menu::default(), live: true };
    let rates = SETTINGS.iter().find(|s| s.key == "frame_rate").unwrap().choices;
    let (_, at) = studio::option(&s, "frame_rate", "unlimited").unwrap();
    assert_eq!(rates[menu::pick(at).unwrap()].text, "240");
    assert!(studio::option(&s, "frame_rate", "45").is_none());
    assert!(studio::option(&s, "upscaler", "unlimited").is_none());
    for goal in 0..=6 {
        let job = studio::bench_job(&s, goal, false, &studio::Choices::default(), "");
        let rate = |pairs: &[(String, String)]| pairs.iter().find(|(key, _)| key == "frame_rate").map(|(_, value)| value.clone());
        assert_eq!(rate(&job.fixed).as_deref(), Some("240"), "{goal}");
        let kept = [Some("30"), Some("240"), None, None, None, Some("240"), Some("60")][goal];
        assert_eq!(rate(&job.keep).as_deref(), kept, "{goal}");
        for (key, value) in job.fixed.iter().chain(&job.keep).filter(|(key, _)| !key.starts_with('+')) {
            assert!(settings::named(key, value).is_ok(), "{key} = {value}");
        }
    }
}

/// The leaves of a JSON file, as the path to each. (A list is one leaf: `aliases` has as many tags as the language needs.)
/// The locales hold only objects, lists and strings; anything else, and a key that is there twice, is an error.
struct Leaves<'a> {
    rest: &'a str,
    found: std::collections::BTreeSet<String>,
}

impl<'a> Leaves<'a> {
    fn of(text: &'a str) -> Result<std::collections::BTreeSet<String>, String> {
        let mut json = Leaves { rest: text, found: Default::default() };
        json.value("")?;
        json.space();
        if json.rest.is_empty() { Ok(json.found) } else { Err(json.wrong("the end")) }
    }

    fn wrong(&self, wanted: &str) -> String {
        format!("{wanted} expected at {:?}", self.rest.chars().take(40).collect::<String>())
    }

    fn space(&mut self) {
        self.rest = self.rest.trim_start_matches([' ', '\t', '\r', '\n']);
    }

    fn take(&mut self, sign: char) -> bool {
        self.space();
        let rest = self.rest.strip_prefix(sign);
        self.rest = rest.unwrap_or(self.rest);
        rest.is_some()
    }

    fn need(&mut self, sign: char) -> Result<(), String> {
        if self.take(sign) { Ok(()) } else { Err(self.wrong(&format!("{sign:?}"))) }
    }

    fn string(&mut self) -> Result<&'a str, String> {
        self.need('"')?;
        let text = self.rest;
        let mut letters = text.char_indices();
        while let Some((at, c)) = letters.next() {
            match c {
                '"' => {
                    self.rest = &text[at + 1..];
                    return Ok(&text[..at]);
                }
                '\\' => match letters.next() {
                    Some((_, '"' | '\\' | '/' | 'b' | 'f' | 'n' | 'r' | 't')) => {}
                    Some((_, 'u')) if letters.by_ref().take(4).filter(|(_, c)| c.is_ascii_hexdigit()).count() == 4 => {}
                    _ => return Err(self.wrong("a string with proper escapes")),
                },
                '\0'..='\x1f' => return Err(self.wrong("a string on one line")),
                _ => {}
            }
        }
        Err(self.wrong("the end of a string"))
    }

    /// What stands between two brackets, with commas between and none at the end.
    fn each(&mut self, end: char, mut one: impl FnMut(&mut Self) -> Result<(), String>) -> Result<(), String> {
        if self.take(end) {
            return Ok(());
        }
        loop {
            one(self)?;
            if !self.take(',') {
                return self.need(end);
            }
        }
    }

    fn value(&mut self, path: &str) -> Result<(), String> {
        if self.take('{') {
            let mut keys = std::collections::BTreeSet::new();
            return self.each('}', |json| {
                let key = json.string()?;
                if !keys.insert(key) {
                    return Err(format!("{path}/{key} is there twice"));
                }
                json.need(':')?;
                json.value(&format!("{path}/{key}"))
            });
        }
        if self.take('[') {
            self.each(']', |json| json.string().map(drop))?;
        } else {
            self.string()?;
        }
        self.found.insert(path.to_owned());
        Ok(())
    }
}

/// A text a language lacks is shown in English without a word, so a missing one is seen here only.
#[test]
fn every_language_has_exactly_the_texts_of_the_english_one() {
    for (text, leaves) in [
        (r#"{"a": {"b.c": "\u00e9 \"", "d": ""}, "e": ["x", "y"]}"#, Some(&["/a/b.c", "/a/d", "/e"][..])),
        (r#"{"a": "", "a": ""}"#, None),
        (r#"{"a": "",}"#, None),
        (r#"{"a": "\x"}"#, None),
        (r#"{"a": ""} {"#, None),
    ] {
        assert_eq!(Leaves::of(text).ok(), leaves.map(|all| all.iter().map(|&leaf| leaf.to_owned()).collect()), "{text}");
    }

    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../locales");
    let mut languages = std::collections::BTreeMap::new();
    for file in std::fs::read_dir(folder).unwrap() {
        let path = file.unwrap().path();
        if path.extension().is_some_and(|e| e == "json") {
            let name = path.file_stem().unwrap().to_string_lossy().into_owned();
            let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
            let leaves = Leaves::of(&text).unwrap_or_else(|e| panic!("{name}: {e}"));
            languages.insert(name, leaves);
        }
    }
    let english = languages.remove("en").unwrap();
    assert!(english.len() > 2000 && languages.len() >= 11, "{} texts, {} other languages", english.len(), languages.len());
    let mut differ = String::new();
    for (name, leaves) in &languages {
        let missing: Vec<_> = english.difference(leaves).collect();
        let extra: Vec<_> = leaves.difference(&english).collect();
        if !missing.is_empty() || !extra.is_empty() {
            differ += &format!("\n{name}: missing {missing:?}, extra {extra:?}");
        }
    }
    assert!(differ.is_empty(), "{differ}");
}

/// What the panel writes for a key, `bindings.ini` is read with.
#[test]
fn every_key_the_panel_names_is_read_as_that_key() {
    for vk in 1..=0xFE {
        let name = base::mouse::vk_name(vk);
        assert_eq!(tequila_input::mnk::key_of(&name), Some(vk), "{name}");
    }
}
