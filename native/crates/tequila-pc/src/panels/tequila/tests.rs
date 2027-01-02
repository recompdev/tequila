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
    menu.page = menu::RAY_TRACING_PAGE;
    menu.cursor[menu::RAY_TRACING_PAGE] = menu.rows().iter().position(|&key| key == "beer_rr").unwrap();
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
    menu.page = menu::RAY_TRACING_PAGE;
    menu.cursor[menu::RAY_TRACING_PAGE] = menu.rows().iter().position(|&key| key == "ray_reconstruction").unwrap();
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
fn reno4_reset_single_press_preserves_hdr_and_overlay() {
    let _one = settings::alone();
    let folder = folder("reno4-reset");
    let file = folder.join("settings.ini");
    let original = "[picture]\nhdr = renodx\nhdr_paper_white = 150\nhdr_ui_nits = 500\nhdr_game_nits = 300\nreno4_peak_nits = 1000\nhdr_tonemap = psychov\nhdr_bloom = 30\n";
    std::fs::write(&file, original).unwrap();
    settings::load(file.clone());
    let mut menu = menu::Menu::default();
    let press = |menu: &mut menu::Menu, key| {
        menu.poll(key, &[]);
        menu.poll(0, &[]);
    };
    press(&mut menu, f1::TOGGLE);
    menu.page = menu::HDR_FX_PAGE;
    let keys = menu.rows();
    let at = keys.iter().position(|&k| k == "reset_reno4").unwrap();
    assert_eq!(keys[at - 1], "hdr_vignette");
    menu.cursor[menu.page] = at;
    menu.scroll();
    let panel = menu.panel("");
    let row = panel.rows.iter().find(|r| r.band == overlay::Band::Selected).unwrap();
    assert_eq!(row.spans[0].text, "Reset RenoDX Settings");
    std::fs::write(&file, format!("{original}; external edit\nframe_rate = 60\n")).unwrap();
    assert!(pick("hdr_ui_nits").is_some());
    press(&mut menu, menu::CONFIRM);
    assert!(menu.open);
    for k in ["hdr_ui_nits", "hdr_tonemap", "reno4_peak_nits", "hdr_bloom"] {
        assert_eq!(pick(k), None, "{k}");
    }
    let saved = std::fs::read_to_string(&file).unwrap();
    for line in ["hdr = renodx", "hdr_paper_white = 150", "hdr_game_nits = 203", "; external edit", "frame_rate = 60"] {
        assert!(saved.lines().any(|s| s == line), "{line} in {saved}");
    }
    let words = crate::reno4::constants(true, 446., 150., 203.).map(f32::from_bits);
    assert_eq!(&words[..3], &[0., 446., 203.]);
    press(&mut menu, f1::TOGGLE);
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir(folder).unwrap();
}

/// After two starts that ended early nothing but the player brings Streamline back, and this menu is where.
#[test]
fn streamline_is_turned_on_again_where_it_was_left_out() {
    let _one = settings::alone();
    let folder = folder("streamline-again");
    let file = folder.join("settings.ini");
    std::fs::write(&file, "[picture]\nframe_generation = 2x\n").unwrap();
    settings::load(file.clone());
    let mut menu = menu::Menu::default();
    menu.page = menu::page_of_key("frame_generation").unwrap();
    assert!(!menu.rows().contains(&"streamline"), "there is nothing to turn on again");
    render::streamline::keep_out(Some(&folder));
    let keys = menu.rows();
    let at = keys.iter().position(|&k| k == "streamline").unwrap();
    assert_eq!(keys[at - 1], "frame_generation");
    assert_eq!(keys.iter().filter(|&&k| k == "streamline").count(), 1);
    (menu.open, menu.cursor[menu.page]) = (true, at);
    menu.scroll();
    let shown = |menu: &mut menu::Menu| {
        let panel = menu.panel("");
        let row = panel.rows.iter().find(|r| r.band == overlay::Band::Selected).unwrap();
        let row = [0, 1, 2].map(|i| row.spans[i].text.clone());
        overlay::show(panel);
        seen(&format!("f10-streamline-{}", row[1]), [1600, 900]);
        row
    };
    assert_eq!(shown(&mut menu), ["NVIDIA Streamline", "off", "next start"]);
    // Twice, and the second time changes nothing.
    for _ in 0..2 {
        menu.poll(menu::CONFIRM, &[]);
        menu.poll(0, &[]);
        assert!(menu.open && menu.edit.is_none());
        assert_eq!(shown(&mut menu), ["NVIDIA Streamline", "on", "next start"]);
        assert_eq!(std::fs::read_to_string(folder.join("streamline-tries.txt")).unwrap(), "0 0\n");
    }
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "[picture]\nframe_generation = 2x\n");
    menu.close(menu::BACK);
    overlay::hide();
    render::streamline::keep_out(None);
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
    menu.page = menu::INTERFACE_PAGE;
    menu.cursor[menu.page] = menu.rows().len() - 1;
    menu.scroll();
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
    menu.page = menu::CAMERA_WORLD_PAGE;
    menu.cursor[menu.page] = menu.rows().iter().position(|&key| key == "pad_first_person").unwrap();
    assert_eq!(binding(), Bind::Off);
    for (bind, text) in [
        (Bind::SquareDpadDown, "square_dpad_down"),
        (Bind::StickClicks, "stick_clicks"),
        (Bind::SteamGrip, "steam_grip"),
        (Bind::TriangleDpadDown, "triangle_dpad_down"),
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
    assert_eq!(menu.rows()[menu.cursor[menu.page]], "first_person_prompt");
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
fn the_titles_prompt_is_followed_for_this_run_and_offered_from_a_start_on() {
    use crate::engine::first_person;
    let _one = settings::alone();
    let folder = folder("fp-prompt");
    let file = folder.join("settings.ini");
    let saved = "[picture]\nfirst_person = off\n";
    std::fs::write(&file, saved).unwrap();
    settings::load(file.clone());
    assert!(!first_person::offered(), "off unless asked for");
    for on in [true, false] {
        first_person::prompted(on);
        settings::follow_first_person();
        assert_eq!(pick("first_person"), Some(usize::from(on)));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), saved, "the startup view is not rewritten");
    }
    // Chosen while the game runs, it counts at the next start only.
    settings::choose("first_person_prompt", Some(1)).unwrap();
    assert!(!first_person::offered());
    settings::load(file.clone());
    assert!(first_person::offered());
    assert!(!first_person::on(), "asking for the prompt does not switch the view");
    std::fs::write(&file, saved).unwrap();
    first_person::offer(false);
    settings::load(file);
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
    own.menu.page = menu::UPSCALING_PAGE;
    let to = list(&own).iter().position(|&k| k == "upscaler_mode").expect("on Upscaling page");
    own.menu.cursor[menu::UPSCALING_PAGE] = to;
    own.menu.scroll();
    press(&mut own, menu::CONFIRM);
    press(&mut own, menu::DOWN);
    seen("f10-choosing", output);
    assert_eq!(pick("upscaler_mode"), None, "not before it is confirmed");
    press(&mut own, menu::CONFIRM);
    assert_eq!(pick("upscaler_mode"), Some(0));
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("somebodys_own = 7") && text.contains("upscaler_mode = "), "{text}");

    // What is only tried out goes again.
    own.menu.page = menu::CAMERA_WORLD_PAGE;
    own.menu.cursor[menu::CAMERA_WORLD_PAGE] = list(&own).iter().position(|&k| k == "first_person_fov").unwrap();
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
        m.page = menu::UPSCALING_PAGE;
        m.cursor[menu::UPSCALING_PAGE] = m.rows().iter().position(|&key| key == "upscaler_mode").unwrap();
        m.scroll();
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
    let page = menu::RAY_TRACING_PAGE;
    m.page = page;
    assert_eq!(m.page, page);
    assert!(!m.rows().contains(&"path_tracing"), "legacy path_tracing is replaced by VIPT");
    for (key, values) in [
        ("standalone_rtao", &["on", "off"][..]),
        // (Not "vipt" itself: once on it counts as seen, and its own tests look at it as nobody asked for it.)
        ("vipt_split", &["on", "off"][..]),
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

/// VIPT's three rows say in their card what it does now, in the renderer's own words, and its profiles are written as the other names are.
#[test]
fn the_rows_of_vipt_say_what_it_does() {
    let _one = settings::alone();
    let folder = folder("vipt");
    let file = folder.join("settings.ini");
    std::fs::write(&file, "[picture]\nvipt_profile = high\n").unwrap();
    settings::load(file.clone());
    for (key, value) in [("vipt", "Off"), ("vipt_profile", "High"), ("vipt_split", "Off")] {
        let mut menu = menu::Menu::default();
        menu.page = menu::RAY_TRACING_PAGE;
        menu.cursor[menu::RAY_TRACING_PAGE] = menu.rows().iter().position(|&k| k == key).unwrap();
        menu.scroll();
        let panel = menu.panel("");
        let selected = panel.rows.iter().find(|r| r.band == overlay::Band::Selected).unwrap();
        assert_eq!(selected.spans[1].text, value, "{key}");
        let details = &panel.rows[panel.rows.len() - 5..];
        assert_eq!(details[0].spans[0].text, render::vipt::status(), "{key}");
        assert_eq!(details[0].spans[0].tone, overlay::Tone::Dim, "{key}");
    }
    std::fs::write(&file, "[picture]\n").unwrap();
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
    press(&mut m, menu::NEXT_PAGE);
    let (page, key) = (menu::UPSCALING_PAGE, "neural_rendering_scale");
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
    for (key, direction, value) in [
        ("color_temperature", menu::RIGHT, "+1%"),
        ("darkening_strength", menu::RIGHT, "0%"),
        ("nr_color_tone", menu::LEFT, "95%"),
        ("nr_passes", menu::RIGHT, "2"),
        ("sharper_textures", menu::RIGHT, "on"),
    ] {
        let page = menu::page_of_key(key).unwrap();
        m.page = page;
        let rows = m.rows();
        let at = rows.iter().position(|&k| k == key).unwrap();
        m.cursor[page] = at;
        m.scroll();
        m.show();
        press(&mut m, menu::CONFIRM);
        if key == "color_temperature" {
            press(&mut m, menu::LEFT);
            assert_eq!(pick("color_temperature"), settings::named("color_temperature", "-1%").unwrap());
            press(&mut m, menu::BACK);
            assert_eq!(pick("color_temperature"), None);
            assert_eq!(std::fs::read_to_string(&file).unwrap(), original);
            press(&mut m, menu::CONFIRM);
        }
        press(&mut m, direction);
        press(&mut m, menu::CONFIRM);
        assert_eq!(pick(key), settings::named(key, value).unwrap(), "{key}");
        assert!(std::fs::read_to_string(&file).unwrap().contains(&format!("{key} = {value}")));
    }
    // Drag each slider independently on its own category page.
    let size = [1920, 1080];
    let hit = |target| {
        (0..180).flat_map(|y| (0..320).map(move |x| [x as f32 / 320.0, y as f32 / 180.0]))
            .find(|&point| overlay::menu_hit((size[0], size[1]), point) == Some(target)).expect("visible slider")
    };
    for (key, lo, hi) in [("darkening_strength", "0%", "100%"), ("nr_color_tone", "0%", "100%"), ("color_temperature", "-100%", "+100%")] {
        let page = menu::page_of_key(key).unwrap();
        m.page = page;
        let at = m.rows().iter().position(|&k| k == key).unwrap();
        m.cursor[page] = at;
        m.scroll();
        m.show();
        let _ = seen(&format!("f10-slider-{key}"), size);
        let slot = at - m.top[page];
        let start = hit(overlay::MenuHit::SliderTrack(slot));
        m.click(size, start, false);
        assert!(m.drags());
        m.dragged(size, Some([0.0, start[1]]), true);
        assert_eq!(pick(key), settings::named(key, lo).unwrap());
        m.dragged(size, Some([1.0, start[1]]), false);
        assert_eq!(pick(key), settings::named(key, hi).unwrap());
        assert!(!m.drags());
    }
    let page = menu::page_of_key("darkening_strength").unwrap();
    m.page = page;
    let at_dark = m.rows().iter().position(|&k| k == "darkening_strength").unwrap();
    m.cursor[page] = at_dark;
    m.scroll();
    m.show();
    let _ = seen("f10-native-visuals", size);
    let reset = hit(overlay::MenuHit::SliderReset(at_dark - m.top[page]));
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
    let iface = find(overlay::MenuHit::Tab(menu::INTERFACE_PAGE)).expect("Interface tab");
    own.clicked(Click { at: iface, right: false });
    own.input(menu::UP, &[]);
    own.input(0, &[]);
    let exit_slot = own.menu.cursor[menu::INTERFACE_PAGE] - own.menu.top[menu::INTERFACE_PAGE];
    let at = find(overlay::MenuHit::Row(exit_slot)).expect("Exit Game");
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
#[ignore = "requires a supported Radeon and driver"]
fn anti_lag_persists_in_upscaling() {
    let _one = settings::alone();
    let folder = folder("anti-lag");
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
    let page = menu::FRAME_GEN_PAGE;
    m.page = page;
    assert!(!m.rows().contains(&"amd_anti_lag2"));
    let driver = render::antilag::menu_test_driver();
    let i = m.rows().iter().position(|&k| k == "amd_anti_lag2").unwrap();
    assert_eq!(m.rows()[i - 1], "reflex");
    m.cursor[page] = i;
    m.scroll();
    m.show();
    let original_state = render::antilag::requested().unwrap();
    assert!(!original_state);
    let mut driver = driver;
    for (key, confirm, expected) in [
        (menu::RIGHT, menu::BACK, original_state),
        (menu::RIGHT, menu::CONFIRM, !original_state),
        (menu::LEFT, menu::CONFIRM, original_state),
    ] {
        press(&mut m, menu::CONFIRM);
        press(&mut m, key);
        press(&mut m, confirm);
        assert_eq!(render::antilag::requested(), Some(expected));
        let saved = std::fs::read_to_string(&file).unwrap();
        assert!(saved.contains("unchanged = 7"));
        if confirm == menu::BACK {
            assert_eq!(saved, original);
        } else {
            assert!(saved.contains(if expected { "amd_anti_lag2 = on" } else { "amd_anti_lag2 = off" }));
            drop(driver);
            render::antilag::request(!expected);
            settings::load(file.clone());
            driver = render::antilag::menu_test_driver();
            assert_eq!(render::antilag::requested(), Some(expected));
        }
    }
    press(&mut m, f1::TOGGLE);
    drop(driver);
    assert!(!m.rows().contains(&"amd_anti_lag2"));
    std::fs::remove_dir_all(folder).unwrap();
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
    m.page = menu::INTERFACE_PAGE;
    let next = |m: &mut menu::Menu, key: &str| {
        m.page = menu::page_of_key(key).unwrap();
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
    assert!(!crate::panels::is_first_person_key(0x76, 0));
    settings::choose("overlay_key", settings::named("overlay_key", "f6").unwrap()).unwrap();
    next(&mut m, "overlay_key");
    assert!(is(0x76));
    // Every row says its key as people do.
    let panel = m.panel("");
    assert!(panel.rows.iter().flat_map(|r| &r.spans).any(|s| s.text == "F7"));
    press(&mut m, f1::TOGGLE);
    std::fs::write(&file, "[picture]\n").unwrap();
    settings::load(file);
    assert!(is(0x78) && crate::panels::is_first_person_key(0x76, 0));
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

#[test]
fn the_lamps_in_water_are_set_below_max_ray_tracing() {
    let keys = ["beer_rr", "water_steady", "water_brightness", "water_sharpness"];
    let all = larp_game::settings::SETTINGS;
    let of = |key: &str| all.iter().find(|s| s.key == key).unwrap();
    assert!(keys.iter().all(|key| menu::page_of_key(key) == Some(menu::RAY_TRACING_PAGE)));
    assert!(keys[1..].iter().all(|key| of(key).when == larp_game::settings::When::Now));
    // (Each step of the slider is one the renderer knows: quarters up to four times.)
    assert!(of("water_brightness").choices.iter().enumerate().all(|(i, c)| c.value == 1.0 + i as f64 / 4.0 && c.text == format!("{:.0}%", c.value * 100.0)));
    assert!(of("water_brightness").choices.len() == 13 && of("water_sharpness").choices.iter().any(|c| c.text == "normal" && c.value == 2.0));
}

/// Every visible setting in `settings::shown()` must map explicitly to one
/// of the 11 F10 categories (zero dropped or silently uncategorized settings).
#[test]
fn every_shown_setting_lands_in_a_category() {
    let _one = settings::alone();
    let folder = folder("all-categories");
    settings::load(folder.join("settings.ini"));
    let shown = settings::shown();
    let mut unmapped = Vec::new();
    for o in &shown {
        if o.def.at_launch() {
            continue;
        }
        if menu::page_of_key(o.def.key).is_none() {
            unmapped.push(o.def.key);
        }
    }
    assert!(unmapped.is_empty(), "uncategorized shown settings: {unmapped:?}");
    // Verify supersampling is in Display and f10_style is in Interface.
    assert_eq!(menu::page_of_key("supersampling"), Some(menu::DISPLAY_PAGE));
    assert_eq!(menu::page_of_key("f10_style"), Some(menu::INTERFACE_PAGE));
    assert_eq!(menu::page_of_key("audio_volume"), Some(menu::AUDIO_PAGE));
    assert_eq!(menu::page_names().len(), 13);
    // Frame generation and what keeps its delay low are together, apart from the upscalers.
    for key in ["frame_generator", "frame_generation", "reflex", "amd_anti_lag2", "frame_warp", "frame_warp_reach"] {
        assert_eq!(menu::page_of_key(key), Some(menu::FRAME_GEN_PAGE), "{key}");
    }
    assert_eq!(menu::page_of_key("dlss_preset"), Some(menu::UPSCALING_PAGE));
    std::fs::remove_dir_all(folder).ok();
}

/// `f10_style` switches live between Tequila glass and Game monochrome style.
#[test]
fn f10_style_switches_live_in_native() {
    let _one = settings::alone();
    let folder = folder("f10-style-live");
    let file = folder.join("settings.ini");
    std::fs::write(&file, "[picture]\nf10_style = tequila\n").unwrap();
    settings::load(file.clone());
    assert_eq!(overlay::menu_style(), overlay::MenuStyle::Tequila);
    settings::choose("f10_style", settings::named("f10_style", "game").unwrap()).unwrap();
    assert_eq!(overlay::menu_style(), overlay::MenuStyle::Game);
    settings::choose("f10_style", None).unwrap();
    assert_eq!(overlay::menu_style(), overlay::MenuStyle::Tequila);
    std::fs::remove_dir_all(folder).ok();
}

#[test]
fn the_menu_opens_with_the_key_chosen_and_says_it() {
    let _one = settings::alone();
    let folder = folder("menu-key");
    let file = folder.join("settings.ini");
    std::fs::write(&file, "[picture]\nmenu_key = home\n").unwrap();
    settings::load(file.clone());
    let is = crate::panels::is_menu_key;
    assert!(is(0x24) && !is(0x79));
    let mut m = menu::Menu::default();
    let press = |m: &mut menu::Menu, key| {
        m.poll(key, &[]);
        m.poll(0, &[]);
    };
    press(&mut m, f1::TOGGLE);
    let says = |m: &mut menu::Menu, text: &str| m.panel("").rows.iter().flat_map(|r| &r.spans).any(|s| s.text.contains(text));
    m.page = menu::INTERFACE_PAGE;
    assert!(says(&mut m, "Home hide") && !says(&mut m, "F10 hide"));
    let next = |m: &mut menu::Menu, key: &str| {
        m.cursor[m.page] = m.rows().iter().position(|&k| k == key).unwrap();
        m.scroll();
        for what in [menu::CONFIRM, menu::RIGHT, menu::CONFIRM] {
            press(m, what);
        }
    };
    // F7 has the camera and F9 the overlay; F8 follows F6.
    settings::choose("menu_key", settings::named("menu_key", "f8").unwrap()).unwrap();
    next(&mut m, "menu_key");
    assert!(is(0x79) && std::fs::read_to_string(&file).unwrap().contains("menu_key = f10"));
    settings::choose("menu_key", settings::named("menu_key", "f6").unwrap()).unwrap();
    next(&mut m, "menu_key");
    assert!(is(0x77));
    // The overlay's row passes over the menu's key in turn: after F6 come F7 (the camera's), F8 and F9.
    settings::choose("overlay_key", settings::named("overlay_key", "f6").unwrap()).unwrap();
    next(&mut m, "overlay_key");
    assert!(crate::panels::is_overlay_key(0x78));
    // No key at all, or one that is none: F10.
    for word in ["off", "none", "0", "W"] {
        std::fs::write(&file, format!("[picture]\nmenu_key = {word}\n")).unwrap();
        settings::load(file.clone());
        assert!(is(0x79), "{word}");
    }
    std::fs::write(&file, "[picture]\n").unwrap();
    settings::load(file);
    assert!(is(0x79) && says(&mut m, "F10 hide"));
    press(&mut m, f1::TOGGLE);
    assert!(!m.open);
    std::fs::remove_dir_all(folder).unwrap();
}

/// The panels say which Tequila this is.
#[test]
fn the_panels_have_the_programs_version() {
    let root = include_str!("../../../../../../Cargo.toml");
    let own = include_str!("../../../../tequila-overlay/Cargo.toml");
    let version = |text: &str| text.lines().find_map(|l| l.strip_prefix("version = ").map(|v| v.trim().to_owned())).unwrap();
    assert_eq!(version(own), version(root));
}

#[test]
fn f10_controls_turn_the_pad_hotkey_on_capture_clear_and_keep_it() {
    use crate::settings::pad_menu;
    use std::time::{Duration, Instant};
    use tequila_input::pad::{A, LEFT_SHOULDER, RIGHT_SHOULDER};
    const BOTH: u32 = LEFT_SHOULDER | RIGHT_SHOULDER;
    let _one = settings::alone();
    let folder = folder("pad-menu");
    let file = folder.join("settings.ini");
    std::fs::write(&file, "[controls]\n").unwrap();
    settings::load(file.clone());
    let read = || std::fs::read_to_string(&file).unwrap();
    let mut menu = menu::Menu::default();
    let press = |m: &mut menu::Menu, key| {
        m.poll(key, &[]);
        m.poll(0, &[]);
    };
    press(&mut menu, f1::TOGGLE);
    menu.page = menu::CONTROLS_PAGE;
    let list = controls::all();
    let toggle = list.iter().position(|&c| c == controls::Control::PadMenu).unwrap();
    assert_eq!(list[toggle + 1], controls::Control::PadMenuKey);
    assert_eq!(pad_menu::now(), (false, 0), "off by default");

    menu.cursor[menu.page] = toggle;
    press(&mut menu, menu::CONFIRM);
    press(&mut menu, menu::RIGHT);
    press(&mut menu, menu::CONFIRM);
    assert_eq!(pad_menu::now(), (true, 0));
    assert!(read().contains("pad_menu = on"));

    // Capture: A has to be let go first, then what was held together counts on release.
    press(&mut menu, menu::DOWN);
    menu.poll(menu::CONFIRM, &[]);
    assert!(menu.capture.is_some());
    let now = Instant::now();
    menu.captures(A, menu::CONFIRM, &[], now);
    menu.captures(0, 0, &[], now);
    menu.captures(LEFT_SHOULDER, 0, &[], now);
    menu.captures(BOTH, 0, &[], now);
    menu.captures(RIGHT_SHOULDER, 0, &[], now);
    assert!(menu.capture.is_some());
    menu.captures(0, 0, &[], now);
    assert!(menu.capture.is_none());
    assert_eq!(pad_menu::now(), (true, BOTH));
    assert!(read().contains("pad_menu_chord = LB+RB"));
    settings::load(file.clone());
    assert_eq!(pad_menu::now(), (true, BOTH), "after a restart");

    menu.poll(0, &[]);
    // Escape and waiting too long change nothing.
    for (keys, later) in [(&[0x1B_u8][..], 0), (&[][..], 16)] {
        press(&mut menu, menu::CONFIRM);
        assert!(menu.capture.is_some());
        menu.captures(0, 0, keys, Instant::now() + Duration::from_secs(later));
        assert!(menu.capture.is_none());
        assert_eq!(pad_menu::now(), (true, BOTH));
    }

    // X, Delete and Backspace clear.
    for clear in [None, Some(0x2E_u8), Some(0x08)] {
        pad_menu::set(true, BOTH).unwrap();
        match clear {
            None => press(&mut menu, f1::RESET),
            Some(vk) => {
                menu.poll(0, &[vk]);
                menu.poll(0, &[]);
            }
        }
        assert_eq!(pad_menu::now(), (false, 0), "{clear:?}");
        assert!(read().contains("pad_menu = off"));
    }

    // Closing the menu ends a capture.
    press(&mut menu, menu::CONFIRM);
    press(&mut menu, f1::TOGGLE);
    assert!(menu.capture.is_none() && !menu.open);
    tequila_input::set_menu_chord(None);
    std::fs::remove_dir_all(folder).unwrap();
}

/// How strongly the controller vibrates and how hard keys press the triggers: the F1 menu's rows, without the F1 menu.
#[test]
fn f10_controls_set_vibration_and_key_strength_and_keep_them() {
    use controls::{Control, Strength};
    use tequila_input::{strength, vibration};
    let _one = settings::alone();
    let folder = folder("strengths");
    std::fs::write(folder.join("settings.ini"), "[controls]\n").unwrap();
    settings::load(folder.join("settings.ini"));
    let file = folder.join("controls.ini");
    std::fs::write(&file, "; the player's\nsensitivity = 1.5\nvibration_strength = 62\n").unwrap();
    // SAFETY: Windows guards its environment, and nothing else here reads this name meanwhile.
    unsafe { std::env::set_var("LARP_CONTROLS_INI", &file) };
    let read = || std::fs::read_to_string(&file).unwrap();
    vibration::set_strength(vibration::STRENGTH_KEY, 62.0);

    let mut menu = menu::Menu::default();
    let press = |m: &mut menu::Menu, key| {
        m.poll(key, &[]);
        m.poll(0, &[]);
    };
    press(&mut menu, f1::TOGGLE);
    menu.page = menu::CONTROLS_PAGE;
    let list = controls::all();
    let row = |s: Strength| list.iter().position(|&c| c == Control::Strength(s)).unwrap();
    let shown = |m: &mut menu::Menu| format!("{:?}", m.controls_panel());
    let go_to = |m: &mut menu::Menu, s: Strength| {
        m.cursor[menu::CONTROLS_PAGE] = row(s);
        m.top[menu::CONTROLS_PAGE] = row(s);
    };

    // A number between two steps is shown as it is; a choice begins at the nearest.
    go_to(&mut menu, Strength::Vibration);
    assert!(shown(&mut menu).contains("62%"));
    press(&mut menu, menu::CONFIRM);
    assert!(shown(&mut menu).contains("< 60% >"));
    press(&mut menu, menu::LEFT);
    assert_eq!(vibration::strength(), 62.0, "nothing before it is confirmed");
    press(&mut menu, menu::CONFIRM);
    assert_eq!(vibration::strength(), 55.0);
    assert!(read().contains("vibration_strength = 55"));

    // The grips go on past the game's own strength, and from the end to the start.
    let grips = Control::Strength(Strength::Vibration);
    assert_eq!((grips.choices().0.len(), grips.choices().0.last().unwrap().as_str()), (41, "200%"));
    assert!(grips.choose(40).contains("200%"));
    assert_eq!(vibration::strength(), 200.0);
    assert!(read().contains("\nvibration_strength = 200"));
    go_to(&mut menu, Strength::Vibration);
    press(&mut menu, menu::CONFIRM);
    press(&mut menu, menu::RIGHT);
    press(&mut menu, menu::CONFIRM);
    assert_eq!(vibration::strength(), 0.0);
    grips.choose(11);
    assert_eq!(Control::Strength(Strength::TriggerVibration).choices().0.last().unwrap(), "100%");

    go_to(&mut menu, Strength::TriggerVibration);
    press(&mut menu, menu::CONFIRM);
    press(&mut menu, menu::RIGHT);
    press(&mut menu, menu::CONFIRM);
    assert_eq!((vibration::trigger_strength(), vibration::strength()), (0.0, 55.0), "from 100% on to 0%, and only the triggers");
    assert!(read().contains("trigger_vibration_strength = 0"));

    // Keys always press a little: at 0% they would be unbound.
    assert_eq!(Control::Strength(Strength::LeftKeys).choices().0.first().unwrap(), "5%");
    for (which, now, line) in [
        (Strength::LeftKeys, strength::lt as fn() -> f32, "lt_strength = 95"),
        (Strength::RightKeys, strength::rt, "rt_strength = 95"),
    ] {
        let said = Control::Strength(which).choose(18);
        assert!(said.contains("95%") && said.contains("controls.ini"), "{said}");
        assert_eq!(now(), 95.0);
        assert!(read().contains(line), "{}", read());
    }
    assert!(read().contains("; the player's") && read().contains("sensitivity = 1.5"), "the rest stays");

    // Without mouse and keyboard the controller's rows still work; those of the keys say why they do not.
    if !tequila_input::mnk::enabled() {
        go_to(&mut menu, Strength::LeftKeys);
        press(&mut menu, menu::CONFIRM);
        assert!(menu.edit.is_none() && menu.note.is_some());
    }

    for key in [vibration::STRENGTH_KEY, vibration::TRIGGER_KEY] {
        vibration::set_strength(key, vibration::FULL);
    }
    for key in [strength::LT_KEY, strength::RT_KEY] {
        strength::set(key, strength::FULL);
    }
    unsafe { std::env::remove_var("LARP_CONTROLS_INI") };
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn f10_gyro_activates_persists_and_hides_via_controls_page() {
    let _one = settings::alone();
    let root = folder("gyro-f10");
    let file = root.join("settings.ini");
    std::fs::write(&file, "[controller]\nbind_a = pad:b\n").unwrap();
    settings::load(file.clone());
    let previous = tequila_input::gyro::settings();
    tequila_input::gyro::set_settings(Default::default());
    let mut own = Tequila { size: [1280,720], ..Tequila::default() };
    fn press(own: &mut Tequila, what: u32) {
        own.input(what, &[]);
        own.input(0, &[]);
    }
    press(&mut own, f1::TOGGLE);
    for _ in 0..menu::CONTROLS_PAGE { press(&mut own, menu::RIGHT); }
    assert_eq!(own.menu.page, menu::CONTROLS_PAGE);
    let find = |what| controls::all().iter().position(|row| *row == controls::Control::Gyro(what)).unwrap();
    let activation = find(controls::Gyro::Activation);
    let count_off = controls::all().len();
    own.menu.cursor[menu::CONTROLS_PAGE] = activation;
    press(&mut own, menu::CONFIRM);
    press(&mut own, menu::RIGHT);
    press(&mut own, menu::CONFIRM);
    assert_eq!(tequila_input::gyro::settings().mode,1);
    assert!(controls::all().len() > count_off);
    assert!(std::fs::read_to_string(&file).unwrap().contains("gyro_activation = always"));
    own.menu.cursor[menu::CONTROLS_PAGE] = find(controls::Gyro::Horizontal);
    press(&mut own, menu::CONFIRM);
    press(&mut own, menu::RIGHT);
    press(&mut own, menu::CONFIRM);
    assert!((tequila_input::gyro::settings().sensitivity-2.1).abs() < 1e-6);
    assert!(std::fs::read_to_string(&file).unwrap().contains("gyro_sensitivity_x = 2.1"));
    own.menu.cursor[menu::CONTROLS_PAGE] = activation;
    press(&mut own, menu::CONFIRM);
    press(&mut own, menu::LEFT);
    press(&mut own, menu::CONFIRM);
    assert_eq!(controls::all().len(),count_off);
    let kept = std::fs::read_to_string(&file).unwrap();
    assert!(kept.contains("gyro_activation = off") && kept.contains("bind_a = pad:b"));
    press(&mut own, f1::TOGGLE);
    tequila_input::gyro::set_settings(previous);
    std::fs::remove_dir_all(root).unwrap();
}
