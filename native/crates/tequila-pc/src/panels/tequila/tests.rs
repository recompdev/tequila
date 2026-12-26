use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use tequila_overlay::Now;

use super::*;
use crate::panels::{Pane, Panels, f1};
use crate::settings;

/// The tests of the imported menu want its keys.
pub(in crate::panels) static OTHERS: AtomicBool = AtomicBool::new(false);
/// (The panels are there once in a program.)
static ONE: Mutex<()> = Mutex::new(());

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

#[test]
fn f10_opens_tequilas_menu_and_what_is_chosen_is_kept() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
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

#[test]
fn the_mouse_turns_pages_and_changes_rows() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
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
    own.input(f1::TOGGLE, &[]);
    own.input(0, &[]);
    assert!(!overlay::menu_shown());
    std::fs::remove_dir_all(folder).ok();
}

#[test]
fn f9_shows_a_little_then_all_then_nothing() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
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
    let mut run = |millis: u64| {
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

#[test]
fn the_start_shows_how_many_pipelines_there_are() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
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


#[test]
fn f10_gyro_activates_persists_and_hides_via_controls_page() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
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
