use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use tequila_overlay::Now;

use super::*;
use crate::panels::{Pane, Panels, f1};
use crate::settings;

/// The tests of the imported menu want its keys.
pub(in crate::panels) static OTHERS: AtomicBool = AtomicBool::new(false);
pub(in crate::panels) struct Theirs;

impl Theirs {
    pub(in crate::panels) fn new() -> Self {
        OTHERS.store(true, Relaxed);
        Self
    }
}

impl Drop for Theirs {
    fn drop(&mut self) {
        OTHERS.store(false, Relaxed);
    }
}

fn pictures() -> Option<PathBuf> {
    std::env::var_os("LARP_TEST_PICTURES").map(PathBuf::from)
}

/// What the renderer would lay over a picture of this size, as one pane; also as a file if somebody wants to see it.
fn seen(name: &str, output: [u32; 2]) -> Vec<Laid> {
    let laid = overlay::lay(output);
    for l in &laid {
        assert_eq!(l.image.texels.len() as u32, l.image.size[0] * l.image.size[1], "{name}");
        assert!(l.at[0] + l.image.size[0] <= output[0] && l.at[1] + l.image.size[1] <= output[1], "{name}: outside");
    }
    if let Some(to) = pictures() {
        let mut all = Pane { at: [0, 0], size: output, texels: vec![0; (output[0] * output[1]) as usize] };
        for l in &laid {
            for (row, line) in l.image.texels.chunks(l.image.size[0] as usize).enumerate() {
                let at = (l.at[1] as usize + row) * output[0] as usize + l.at[0] as usize;
                all.texels[at..at + line.len()].copy_from_slice(line);
            }
        }
        f1::tests::png(&to.join(format!("{name}.png")), output, &all);
    }
    laid
}

fn pick(key: &str) -> Option<usize> {
    settings::shown().into_iter().find(|o| o.def.key == key).unwrap_or_else(|| panic!("{key} is not shown")).pick
}

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("tequila-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// Feed the renderer's status to the same panel the overlay parses, without
/// arming the engine or depending on the test machine's GPU.
fn max_rt_panel(state: &str, value: &str, badge: &str) {
    let mut menu = menu::Menu::default();
    menu.cursor[menu::PICTURE_PAGE] = menu.rows().iter().position(|&key| key == "beer_rr").unwrap();
    menu.scroll();
    let panel = menu.panel(state);
    let selected = panel.rows.iter().find(|r| r.band == overlay::Band::Selected).unwrap();
    assert_eq!(selected.spans[0].text, "Max Ray Tracing");
    assert_eq!(selected.spans[1].text, value);
    assert_eq!(selected.spans[2].text, badge);
    let details = &panel.rows[panel.rows.len() - 5..];
    assert_eq!(details[2].spans[0].text, state);
    let tone = match badge {
        "active" | "ready" => overlay::Tone::Now,
        "off" => overlay::Tone::Dim,
        _ => overlay::Tone::Later,
    };
    assert_eq!(selected.spans[2].tone, tone);
    assert_eq!(details[2].spans[0].tone, tone);
    assert_eq!(details[0].spans[0].text.contains("next launch"), badge == "next start");
    if pictures().is_some() {
        overlay::show(panel);
        seen(&format!("f10-max-rt-{badge}-{value}"), [1600, 900]);
        overlay::hide();
    }
}

#[test]
fn max_rt_distinguishes_active_ready_and_blocked_without_changing_the_file() {
    // (The panels and the settings are there once in a program.)
    let _one = settings::alone();
    let folder = folder("max-rt");
    let file = folder.join("settings.ini");
    let original = "[picture]\nbeer_rr = on\nray_reconstruction = on\n";
    std::fs::write(&file, original).unwrap();
    settings::load(file.clone());
    max_rt_panel("Active: Ray Reconstruction gets the raw reflection rays.", "on", "active");
    max_rt_panel("Ready, not used in this picture.", "on", "ready");
    max_rt_panel("Waiting for Ray Reconstruction: turn it on to use Max Ray Tracing.", "Saved on", "inactive");
    max_rt_panel(render::raw::LOW_VRAM, "Saved on", "paused");
    let mut menu = menu::Menu::default();
    menu.cursor[menu::PICTURE_PAGE] = menu.rows().iter().position(|&key| key == "ray_reconstruction").unwrap();
    menu.scroll();
    let panel = menu.panel(render::raw::LOW_VRAM);
    let selected = panel.rows.iter().find(|r| r.band == overlay::Band::Selected).unwrap();
    assert_eq!(selected.spans[1].text, "Paused");
    assert_eq!(selected.spans[2].text, "low VRAM");
    assert!(panel.rows.iter().flat_map(|row| &row.spans).any(|s| s.text == render::raw::LOW_VRAM));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), original);

    let blocked = original.replace("reconstruction = on", "reconstruction = off");
    std::fs::write(&file, &blocked).unwrap();
    settings::load(file.clone());
    max_rt_panel("Not active: turn on DLSS and Ray Reconstruction, then restart the game.", "Saved on", "inactive");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), blocked);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn exit_game_needs_a_second_press_and_never_writes_a_setting() {
    let _one = settings::alone();
    let folder = folder("exit-game");
    let file = folder.join("settings.ini");
    let original = "[picture]\nsomebodys_own = 7\n";
    std::fs::write(&file, original).unwrap();
    settings::load(file.clone());
    let mut menu = menu::Menu::default();
    let press = |menu: &mut menu::Menu, key| {
        menu.poll(key, &[]);
        menu.poll(0, &[]);
    };
    press(&mut menu, f1::TOGGLE);
    press(&mut menu, menu::LEFT);
    assert_eq!(menu.page, menu::NATIVE_PAGE);
    press(&mut menu, menu::UP);
    assert_eq!(menu.rows()[menu.cursor[menu.page]], "exit_game");
    let value = |menu: &mut menu::Menu| {
        let panel = menu.panel("");
        let selected = panel.rows.iter().find(|r| r.band == overlay::Band::Selected).unwrap();
        assert_eq!(selected.spans[0].text, "Exit Game");
        selected.spans[1].text.clone()
    };
    assert_eq!(value(&mut menu), "To desktop");
    menu.poll(menu::CONFIRM, &[]);
    menu.poll(menu::CONFIRM, &[]);
    menu.poll(0, &[]);
    assert_eq!(value(&mut menu), "Confirm exit?");
    if pictures().is_some() {
        seen("f10-exit-confirm", [1600, 900]);
    }
    press(&mut menu, menu::BACK);
    assert!(menu.open);
    assert_eq!(value(&mut menu), "To desktop");
    for (away, back) in [(menu::DOWN, menu::UP), (menu::RIGHT, menu::LEFT), (f1::TOGGLE, f1::TOGGLE)] {
        press(&mut menu, menu::CONFIRM);
        press(&mut menu, away);
        press(&mut menu, back);
        assert_eq!(value(&mut menu), "To desktop");
    }
    press(&mut menu, menu::CONFIRM);
    let mut requested = false;
    menu.exit_action(menu::CONFIRM, |_| requested = true);
    assert!(requested && !menu.open && !overlay::menu_shown());
    assert_eq!(std::fs::read_to_string(&file).unwrap(), original);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn max_rt_only_marks_effective_changes_until_reverted_or_reloaded() {
    let _one = settings::alone();
    let folder = folder("max-rt-change");
    let file = folder.join("settings.ini");
    std::fs::write(&file, "[picture]\nbeer_rr = off\nray_reconstruction = on\n").unwrap();
    settings::load(file.clone());
    let set = |value| settings::choose("beer_rr", settings::named("beer_rr", value).unwrap()).unwrap();
    set("default");
    max_rt_panel("Off.", "default (off)", "off");
    set("on");
    max_rt_panel("Off.", "on", "next start");
    set("off");
    max_rt_panel("Off.", "off", "off");
    set("on");
    settings::load(file);
    let active = "Active: Ray Reconstruction gets the raw reflection rays.";
    max_rt_panel(active, "on", "active");
    set("off");
    max_rt_panel(active, "off", "next start");
    set("on");
    max_rt_panel(active, "on", "active");
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn f10_changes_the_pad_shortcut_live_and_the_camera_only_for_this_session() {
    use crate::panels::notice::take_brief;
    use tequila_input::pad_camera::{Bind, binding};
    let _one = settings::alone();
    let folder = folder("pad-camera");
    let file = folder.join("settings.ini");
    std::fs::write(&file, "[controls]\npad_first_person = off\nfirst_person = off\n").unwrap();
    settings::load(file.clone());
    let mut menu = menu::Menu::default();
    let press = |m: &mut menu::Menu, key| {
        m.poll(key, &[]);
        m.poll(0, &[]);
    };
    press(&mut menu, f1::TOGGLE);
    menu.page = menu::HDR_FX_PAGE;
    menu.cursor[menu.page] = menu.rows().iter().position(|&key| key == "pad_first_person").unwrap();
    assert_eq!(binding(), Bind::Off);
    for (bind, text) in [
        (Bind::SquareDpadDown, "square_dpad_down"),
        (Bind::StickClicks, "stick_clicks"),
        (Bind::SteamGrip, "steam_grip"),
        (Bind::Off, "off"),
    ] {
        press(&mut menu, menu::CONFIRM);
        press(&mut menu, menu::RIGHT);
        press(&mut menu, menu::CONFIRM);
        assert_eq!(binding(), bind);
        let saved = std::fs::read_to_string(&file).unwrap();
        assert!(saved.contains(&format!("pad_first_person = {text}")));
        settings::load(file.clone());
        assert_eq!(binding(), bind);
        for on in [true, false] {
            crate::panels::asked(tequila_input::Asked::FirstPersonSession);
            assert_eq!(crate::engine::first_person::on(), on);
            assert_eq!(pick("first_person"), Some(usize::from(on)));
            assert_eq!(take_brief().as_deref(), Some(if on { "First person" } else { "Third person" }));
            assert_eq!(std::fs::read_to_string(&file).unwrap(), saved);
        }
    }
    // Turn off just the message and reload the file before using both shortcuts.
    press(&mut menu, menu::DOWN);
    assert_eq!(menu.rows()[menu.cursor[menu.page]], "first_person_key");
    press(&mut menu, menu::DOWN);
    assert_eq!(menu.rows()[menu.cursor[menu.page]], "camera_notice");
    press(&mut menu, menu::CONFIRM);
    press(&mut menu, menu::RIGHT);
    press(&mut menu, menu::CONFIRM);
    assert_eq!(pick("camera_notice"), Some(0));
    if pictures().is_some() {
        overlay::show(menu.panel(""));
        seen("f10-camera-notice-off", [1600, 900]);
        overlay::hide();
    }
    press(&mut menu, f1::TOGGLE);
    settings::load(file.clone());
    assert_eq!(pick("camera_notice"), Some(0));

    // F7 saves asynchronously. A pad toggle before its writer finishes must
    // change the live view without changing the value F7 asked it to save.
    let writer = settings::hold_writes();
    settings::change_first_person();
    assert!(crate::engine::first_person::on());
    assert_eq!(take_brief(), None);
    crate::panels::asked(tequila_input::Asked::FirstPersonSession);
    assert!(!crate::engine::first_person::on());
    assert_eq!(take_brief(), None);
    assert_eq!(pick("first_person"), Some(0));
    drop(writer);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !std::fs::read_to_string(&file).unwrap().lines().any(|line| line == "first_person = on") {
        assert!(std::time::Instant::now() < until, "F7's choice was not saved");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn f10_opens_tequilas_menu_and_what_is_chosen_is_kept() {
    let _one = settings::alone();
    let folder = folder("own-menu");
    let file = folder.join("settings.ini");
    std::fs::write(&file, "[picture]\nsomebodys_own = 7\n").unwrap();
    settings::load(file.clone());
    let output = [2560, 1440];
    let mut own = Tequila { size: output, ..Tequila::default() };
    fn press(own: &mut Tequila, what: u32) -> bool {
        own.input(what, &[]);
        own.input(0, &[])
    }
    assert!(!own.input(0, &[]) && !overlay::menu_shown());
    assert!(press(&mut own, f1::TOGGLE) && overlay::menu_shown());
    for page in 0..menu::PAGE_COUNT {
        assert_eq!(own.menu.page, page);
        assert!(!seen(&format!("f10-{page}"), output).is_empty());
        press(&mut own, menu::RIGHT);
    }
    assert_eq!(own.menu.page, 0);

    // A choice is kept, and the rest of the file is as it was.
    let list = |own: &Tequila| own.menu.rows();
    let to = list(&own).iter().position(|&k| k == "upscaler_mode").expect("on the first page");
    own.menu.cursor[0] = to;
    press(&mut own, menu::CONFIRM);
    press(&mut own, menu::DOWN);
    seen("f10-choosing", output);
    assert_eq!(pick("upscaler_mode"), None, "not before it is confirmed");
    press(&mut own, menu::CONFIRM);
    assert_eq!(pick("upscaler_mode"), Some(0));
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("somebodys_own = 7") && text.contains("upscaler_mode = "), "{text}");

    // What is only tried out goes again.
    own.menu.page = menu::HDR_FX_PAGE;
    own.menu.cursor[1] = list(&own).iter().position(|&k| k == "first_person_fov").unwrap();
    press(&mut own, menu::CONFIRM);
    press(&mut own, menu::RIGHT);
    press(&mut own, menu::RIGHT);
    assert_eq!(pick("first_person_fov"), Some(1), "to be seen at once");
    own.menu.scroll();
    own.menu.show();
    seen("f10-angle", output);
    press(&mut own, menu::BACK);
    assert_eq!(pick("first_person_fov"), None);
    assert!(!std::fs::read_to_string(&file).unwrap().contains("first_person_fov ="));

    // Every row can be painted, and says something of itself.
    for page in 0..menu::PAGE_COUNT {
        own.menu.page = page;
        for at in 0..list(&own).len() {
            own.menu.cursor[page] = at;
            own.menu.scroll();
            own.menu.show();
        }
        seen(&format!("f10-{page}-end"), output);
    }
    assert!(press(&mut own, menu::BACK) || !overlay::menu_shown());
    assert!(!overlay::menu_shown() && !own.input(0, &[]));
    std::fs::remove_dir_all(folder).ok();
}

/// Quality to Native and on through the others, by Enter and by F10 while the value is being chosen: what is seen is there after a restart.
#[test]
fn an_upscaler_mode_chosen_in_f10_is_there_after_a_restart() {
    let _one = settings::alone();
    let folder = folder("upscaler-mode");
    let file = folder.join("settings.ini");
    let original = "[picture]\nupscaler = dlss\nupscaler_mode = quality\nunchanged = 7\n";
    let press = |m: &mut menu::Menu, key| {
        m.poll(key, &[]);
        m.poll(0, &[]);
    };
    let edit = || {
        let mut m = menu::Menu::default();
        press(&mut m, f1::TOGGLE);
        m.cursor[menu::PICTURE_PAGE] = m.rows().iter().position(|&key| key == "upscaler_mode").unwrap();
        press(&mut m, menu::CONFIRM);
        m
    };
    let kept = || std::fs::read_to_string(&file).unwrap();
    for by in [menu::CONFIRM, f1::TOGGLE] {
        // (To the left of quality, one after the other.)
        for (steps, word) in ["ultra quality", "native", "default", "ultra performance", "performance", "balanced"].into_iter().enumerate() {
            std::fs::write(&file, original).unwrap();
            settings::load(file.clone());
            let mut m = edit();
            for _ in 0..=steps {
                press(&mut m, menu::LEFT);
            }
            assert_eq!(kept(), original, "not before it is confirmed");
            press(&mut m, by);
            assert_eq!(m.open, by == menu::CONFIRM);
            assert_eq!(kept(), original.replace("= quality", &format!("= {word}")));
            settings::load(file.clone());
            assert_eq!(pick("upscaler_mode"), settings::named("upscaler_mode", word).unwrap(), "{word}");
        }
    }
    // B leaves it as it was, and F10 writes nothing where nothing was chosen.
    std::fs::write(&file, original).unwrap();
    settings::load(file.clone());
    let mut m = edit();
    press(&mut m, menu::LEFT);
    press(&mut m, menu::BACK);
    assert_eq!((m.open, m.edit), (true, None));
    press(&mut m, f1::TOGGLE);
    let mut m = edit();
    press(&mut m, f1::TOGGLE);
    assert!(!m.open && kept() == original);
    // What cannot be saved is said, not dropped: the menu stays.
    let mut m = edit();
    press(&mut m, menu::LEFT);
    std::fs::remove_file(&file).unwrap();
    std::fs::create_dir(&file).unwrap();
    press(&mut m, f1::TOGGLE);
    assert!(m.open && m.note.as_ref().is_some_and(|note| note.contains("Could not save")));
    press(&mut m, f1::TOGGLE);
    assert!(!m.open);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn tracing_cycles_from_off_without_duplicate_defaults() {
    let _one = settings::alone();
    let folder = folder("tracing");
    let file = folder.join("settings.ini");
    let original = "[picture]\nunchanged = 7\n";
    std::fs::write(&file, original).unwrap();
    settings::load(file.clone());
    let mut m = menu::Menu::default();
    let press = |m: &mut menu::Menu, key| {
        m.poll(key, &[]);
        m.poll(0, &[]);
    };
    press(&mut m, f1::TOGGLE);
    let page = menu::PICTURE_PAGE;
    assert_eq!(m.page, page);
    for (key, values) in [
        ("path_tracing", &["lite", "full", "off"][..]),
        ("standalone_rtao", &["on", "off"][..]),
    ] {
        assert_eq!(pick(key), None);
        m.cursor[page] = m.rows().iter().position(|&k| k == key).unwrap();
        m.scroll();
        m.show();
        press(&mut m, menu::CONFIRM);
        press(&mut m, menu::RIGHT);
        press(&mut m, menu::BACK);
        assert_eq!(pick(key), None);
        for &value in values {
            press(&mut m, menu::CONFIRM);
            press(&mut m, menu::RIGHT);
            press(&mut m, menu::CONFIRM);
            assert_eq!(pick(key), settings::named(key, value).unwrap());
            let saved = std::fs::read_to_string(&file).unwrap();
            assert!(saved.contains(&format!("{key} = {value}")));
            assert!(saved.contains("unchanged = 7"));
        }
    }
    press(&mut m, f1::TOGGLE);
    std::fs::write(&file, original).unwrap();
    settings::load(file);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn the_resolution_of_dlss_5_is_a_slider_in_steps_of_5_percent() {
    let _one = settings::alone();
    let folder = folder("nr-resolution");
    let file = folder.join("settings.ini");
    let original = "[picture]\nunchanged = 7\n";
    std::fs::write(&file, original).unwrap();
    settings::load(file.clone());
    let mut m = menu::Menu::default();
    let press = |m: &mut menu::Menu, key| {
        m.poll(key, &[]);
        m.poll(0, &[]);
    };
    press(&mut m, f1::TOGGLE);
    let (page, key) = (menu::PICTURE_PAGE, "neural_rendering_scale");
    assert_eq!(m.page, page);
    m.cursor[page] = m.rows().iter().position(|&k| k == key).unwrap();
    m.scroll();
    m.show();
    // The default is what the renderer takes, and its place is on the track.
    let usual = larp_game::settings::SETTINGS.iter().find(|s| s.key == key).unwrap();
    let part = usual.choices.iter().find(|c| Some(c.text) == usual.target.layer_default()).unwrap().value;
    assert_eq!(part as f32, crate::render::neural::USUAL_PART);
    press(&mut m, menu::CONFIRM);
    press(&mut m, menu::LEFT);
    assert_eq!(pick(key), settings::named(key, "65%").unwrap());
    press(&mut m, menu::BACK);
    assert_eq!(pick(key), None);
    // Its marks have names that fit before the track, and exist among the steps.
    let named: Vec<_> = usual.choices.iter().filter_map(|c| larp_game::settings::nr_scale_name(c.text).map(|name| (c.text, name))).collect();
    assert_eq!(named, [("50%", "Performance"), ("60%", "Balanced"), ("70%", "Quality")]);
    assert!(named.iter().all(|(text, name)| usize::from(menu::SCALE_AT) + text.len() + 1 + name.len() <= usize::from(menu::VALUE_AT)));
    press(&mut m, menu::CONFIRM);
    for _ in 0..2 {
        press(&mut m, menu::LEFT);
    }
    press(&mut m, menu::CONFIRM);
    assert_eq!(pick(key), settings::named(key, "60%").unwrap());
    assert!(std::fs::read_to_string(&file).unwrap().contains("neural_rendering_scale = 60%"));
    // It goes no lower than 25%.
    press(&mut m, menu::CONFIRM);
    for _ in 0..12 {
        press(&mut m, menu::LEFT);
    }
    press(&mut m, menu::CONFIRM);
    assert_eq!(pick(key), settings::named(key, "25%").unwrap());
    press(&mut m, f1::TOGGLE);
    std::fs::write(&file, original).unwrap();
    settings::load(file);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn native_visual_controls_preview_cancel_and_save_independently() {
    let _one = settings::alone();
    let folder = folder("native-visuals");
    let file = folder.join("settings.ini");
    let original = "[picture]\nunchanged = 7\n";
    std::fs::write(&file, original).unwrap();
    settings::load(file.clone());
    let mut m = menu::Menu::default();
    let press = |m: &mut menu::Menu, key| {
        m.poll(key, &[]);
        m.poll(0, &[]);
    };
    press(&mut m, f1::TOGGLE);
    press(&mut m, menu::LEFT);
    let page = menu::NATIVE_PAGE;
    assert_eq!(m.page, page);
    let rows = m.rows();
    let at = |key| rows.iter().position(|&k| k == key).unwrap();
    let select = |m: &mut menu::Menu, key| {
        m.cursor[page] = at(key);
        m.scroll();
        m.show();
        press(m, menu::CONFIRM);
    };
    select(&mut m, "color_temperature");
    press(&mut m, menu::LEFT);
    assert_eq!(pick("color_temperature"), settings::named("color_temperature", "-1%").unwrap());
    press(&mut m, menu::BACK);
    assert_eq!(pick("color_temperature"), None);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), original);

    for (key, direction, value) in [
        ("color_temperature", menu::RIGHT, "+1%"),
        ("darkening_strength", menu::RIGHT, "0%"),
        ("nr_color_tone", menu::LEFT, "95%"),
        ("nr_passes", menu::RIGHT, "2"),
        ("sharper_textures", menu::RIGHT, "on"),
    ] {
        select(&mut m, key);
        press(&mut m, direction);
        press(&mut m, menu::CONFIRM);
        assert_eq!(pick(key), settings::named(key, value).unwrap(), "{key}");
        assert!(std::fs::read_to_string(&file).unwrap().contains(&format!("{key} = {value}")));
    }
    // All three sliders are visible at once. The pointer must move only the one it hit.
    let size = [1920, 1080];
    let _ = seen("f10-native-visuals", size);
    let hit = |target| {
        (0..180).flat_map(|y| (0..320).map(move |x| [x as f32 / 320.0, y as f32 / 180.0]))
            .find(|&point| overlay::menu_hit((size[0], size[1]), point) == Some(target)).expect("visible slider")
    };
    for (key, lo, hi) in [("darkening_strength", "0%", "100%"), ("nr_color_tone", "0%", "100%"), ("color_temperature", "-100%", "+100%")] {
        let slot = at(key) - m.top[page];
        let start = hit(overlay::MenuHit::SliderTrack(slot));
        m.click(size, start, false);
        assert!(m.drags());
        m.dragged(size, Some([0.0, start[1]]), true);
        assert_eq!(pick(key), settings::named(key, lo).unwrap());
        m.dragged(size, Some([1.0, start[1]]), false);
        assert_eq!(pick(key), settings::named(key, hi).unwrap());
        assert!(!m.drags());
    }
    let reset = hit(overlay::MenuHit::SliderReset(at("darkening_strength") - m.top[page]));
    m.click(size, reset, false);
    assert_eq!(pick("darkening_strength"), None);
    press(&mut m, f1::TOGGLE);
    settings::load(file.clone());
    assert_eq!(pick("color_temperature"), settings::named("color_temperature", "+100%").unwrap());
    assert_eq!(pick("darkening_strength"), None);
    assert_eq!(pick("nr_color_tone"), settings::named("nr_color_tone", "100%").unwrap());
    assert!(std::fs::read_to_string(&file).unwrap().contains("unchanged = 7"));
    std::fs::write(&file, original).unwrap();
    settings::load(file);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn the_mouse_turns_pages_and_changes_rows() {
    let _one = settings::alone();
    let folder = folder("own-mouse");
    settings::load(folder.join("settings.ini"));
    let output = [2560, 1440];
    let mut own = Tequila { size: output, ..Tequila::default() };
    own.input(f1::TOGGLE, &[]);
    own.input(0, &[]);
    // (Where a thing is, the panel itself says.)
    let find = |want: overlay::MenuHit| {
        let step = |n: u32| (0..n).map(move |i| (i as f32 + 0.5) / n as f32);
        step(180).flat_map(|y| step(320).map(move |x| [x, y])).find(|&at| overlay::menu_hit((output[0], output[1]), at) == Some(want))
    };
    let mut click = |at, right| own.clicked(Click { at, right });
    let tab = find(overlay::MenuHit::Tab(1)).expect("a tab");
    click(tab, false);
    let first = find(overlay::MenuHit::Row(0)).expect("a row");
    let third = find(overlay::MenuHit::Row(2)).expect("another");
    click(third, false);
    click([0.001, 0.999], false);
    click(first, false);
    assert_eq!((own.menu.page, own.menu.cursor[1]), (1, 0));
    let key = own.menu.rows()[0];
    let was = pick(key);
    own.clicked(Click { at: first, right: false });
    assert_ne!(pick(key), was, "{key}: the next one");
    own.clicked(Click { at: first, right: true });
    assert_eq!(pick(key), was, "{key}: and back");
    let native = find(overlay::MenuHit::Tab(menu::NATIVE_PAGE)).expect("Native tab");
    own.clicked(Click { at: native, right: false });
    own.input(menu::UP, &[]);
    own.input(0, &[]);
    let at = find(overlay::MenuHit::Row(menu::VISIBLE - 1)).expect("Exit Game");
    own.clicked(Click { at, right: false });
    let confirms = |own: &mut Tequila| own.menu.panel("").rows.iter().flat_map(|row| &row.spans).any(|s| s.text == "Confirm exit?");
    assert!(confirms(&mut own));
    own.clicked(Click { at, right: true });
    assert!(!confirms(&mut own) && own.menu.open);
    own.input(f1::TOGGLE, &[]);
    own.input(0, &[]);
    assert!(!overlay::menu_shown());
    std::fs::remove_dir_all(folder).ok();
}

#[test]
fn f9_shows_a_strip_then_a_little_then_all_then_nothing() {
    let _one = settings::alone();
    let output = [3840, 2160];
    const GB: u64 = 1 << 30;
    tequila_overlay::tell(Now {
        drawn_for: Some([2560, 1440, 3840, 2160]),
        output: Some((3840, 2160)),
        upscaler: tequila_overlay::DLSS,
        model: Some("K".into()),
        ray_reconstruction: true,
        generated_each: 1,
        generator: Some("DLSS"),
        hdr: true,
        memory: Some([[15 * GB, 11 * GB], [31 * GB, GB]]),
        card_memory: 16 * GB,
        card: "NVIDIA GeForce RTX 4080".into(),
        pipelines: [4200, 0, 0],
        world_for: Some(Duration::from_secs(90)),
        ..Now::default()
    });
    let mut own = Panels { picture: output, ..Panels::default() };
    let run = |millis: u64| {
        for n in 0..millis / 16 {
            tequila_overlay::generated_frame();
            tequila_overlay::frame(n * 5000);
            if n % 60 == 59 {
                tequila_overlay::second(Some(97.0));
            }
            std::thread::sleep(Duration::from_millis(16));
        }
    };
    let off = overlay::lay(output).len();
    more_figures();
    // (The painter hears how large the picture is when the figures show for the first time.)
    run(700);
    overlay::lay(output);
    run(4000);
    assert_eq!(seen("f9-strip", output).len(), off + 1);
    more_figures();
    run(1500);
    assert_eq!(seen("f9-small", output).len(), off + 1);
    more_figures();
    run(1500);
    assert_eq!(seen("f9-full", output).len(), off + 1);
    own.tequila.size = output;
    own.lay();
    assert!(!own.ours.is_empty(), "the renderer has it");
    more_figures();
    run(200);
    assert_eq!(seen("f9-off", output).len(), off);
    // The card's memory is over what Windows gives for longer than an alert waits: it comes by itself, and goes with the memory.
    let full = |used: u64| tequila_overlay::tell(Now { output: Some((3840, 2160)), memory: Some([[15 * GB, used], [31 * GB, GB]]), card_memory: 16 * GB, world_for: Some(Duration::from_secs(90)), ..Now::default() });
    full(17 * GB);
    run(9000);
    assert_eq!(seen("alert", output).len(), off + 1);
    full(9 * GB);
    run(6000);
    assert_eq!(seen("alert-gone", output).len(), off);
}

/// The file once the thread that writes it is done.
fn saved(file: &std::path::Path, line: &str) -> String {
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        let text = std::fs::read_to_string(file).unwrap_or_default();
        if text.lines().any(|l| l == line) {
            return text;
        }
        assert!(Instant::now() < until, "no `{line}` in {text}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn the_overlays_mode_is_the_same_at_the_next_start() {
    use perf::Size::{Full, Mini, Off, Simple};
    let _one = settings::alone();
    let folder = folder("overlay-mode");
    let file = folder.join("settings.ini");
    std::fs::write(&file, "; mine\n[picture]\noverlay_mode = simple\nsomebodys_own = 7\n").unwrap();
    settings::load(file.clone());
    assert_eq!(perf::size(), Simple);
    let mut own = Tequila { size: [1920, 1080], ..Tequila::default() };
    for (mode, word) in [(Full, "full"), (Off, "off"), (Mini, "mini"), (Simple, "simple")] {
        TOGGLES.fetch_add(1, Relaxed);
        own.refresh(Instant::now(), false);
        assert_eq!(perf::size(), mode);
        let text = saved(&file, &format!("overlay_mode = {word}"));
        assert!(text.starts_with("; mine\n") && text.contains("somebodys_own = 7"), "{text}");
        // Another start, whatever was there before it.
        perf::set_size(if mode == Off { Full } else { Off });
        settings::load(file.clone());
        assert_eq!(perf::size(), mode, "{word}");
    }
    // The menu's row says the same, and changes it at once.
    assert_eq!(pick("overlay_mode"), settings::named("overlay_mode", "simple").unwrap());
    settings::choose("overlay_mode", settings::named("overlay_mode", "full").unwrap()).unwrap();
    assert_eq!(perf::size(), Full);
    settings::choose("overlay_mode", None).unwrap();
    assert_eq!(perf::size(), Off, "as the launcher says");
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn f10_gives_the_overlay_another_key_and_passes_over_those_that_are_taken() {
    let _one = settings::alone();
    let folder = folder("overlay-key");
    let file = folder.join("settings.ini");
    std::fs::write(&file, "[picture]\noverlay_key = f6\n").unwrap();
    settings::load(file.clone());
    let is = crate::panels::is_overlay_key;
    assert!(is(0x75) && !is(0x78));
    let mut m = menu::Menu::default();
    let press = |m: &mut menu::Menu, key| {
        m.poll(key, &[]);
        m.poll(0, &[]);
    };
    press(&mut m, f1::TOGGLE);
    m.page = menu::HDR_FX_PAGE;
    let next = |m: &mut menu::Menu, key: &str| {
        m.cursor[m.page] = m.rows().iter().position(|&k| k == key).unwrap();
        m.scroll();
        for what in [menu::CONFIRM, menu::RIGHT, menu::CONFIRM] {
            press(m, what);
        }
    };
    // F7 has the camera.
    next(&mut m, "overlay_key");
    assert!(is(0x77) && std::fs::read_to_string(&file).unwrap().contains("overlay_key = f8"));
    // Freed (default, F7, Off), it is to be had, and the camera's no more.
    next(&mut m, "first_person_key");
    next(&mut m, "first_person_key");
    assert!(!crate::panels::first_person_key());
    settings::choose("overlay_key", settings::named("overlay_key", "f6").unwrap()).unwrap();
    next(&mut m, "overlay_key");
    assert!(is(0x76));
    // Every row says its key as people do.
    let panel = m.panel("");
    assert!(panel.rows.iter().flat_map(|r| &r.spans).any(|s| s.text == "F7"));
    press(&mut m, f1::TOGGLE);
    std::fs::write(&file, "[picture]\n").unwrap();
    settings::load(file);
    assert!(is(0x78) && crate::panels::first_person_key());
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn the_start_shows_how_many_pipelines_there_are() {
    let _one = settings::alone();
    let mut starts = Starts::default();
    assert!(!starts.look(100, 5, false, true), "a few come all the time");
    assert!(starts.look(100, 900, false, true) && starts.look(400, 600, false, true));
    assert_eq!(starts.shown, Some((300, 900)));
    assert!(!seen("pipelines", [2560, 1440]).is_empty());
    assert!(!starts.look(500, 500, true, true), "not over the world");
    assert_eq!(starts.shown, None);
    assert!(!starts.look(1000, 0, false, true));
    // Hide Pipeline Banner: they are made all the same, and nothing is shown.
    let before = overlay::lay([2560, 1440]).len();
    assert!(starts.look(100, 900, false, false) && starts.look(400, 600, false, false));
    assert_eq!((starts.shown, overlay::lay([2560, 1440]).len()), (None, before));
}

/// The panels say which Tequila this is.
#[test]
fn the_panels_have_the_programs_version() {
    let root = include_str!("../../../../../../Cargo.toml");
    let own = include_str!("../../../../tequila-overlay/Cargo.toml");
    let version = |text: &str| text.lines().find_map(|l| l.strip_prefix("version = ").map(|v| v.trim().to_owned())).unwrap();
    assert_eq!(version(own), version(root));
}
