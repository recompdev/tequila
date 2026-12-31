//! `ultrawide\uw-options.ini` beside `tequila.exe`, or beside this program: the classic version's file (`crates/larp-ultrawide/src/options.rs`, after VI-Ultrawide by outcome), made
//! once and never written over. What is empty or missing changes nothing. The window (`display_mode`, `aspect_ratio`) and the upscaler have settings of
//! their own here, so those lines are not looked at.
use std::path::Path;

const TEXT: &str = "// Ultrawide options (LARP_ULTRAWIDE=1). Edit, save, then start the game again.
// Anything left empty (or missing) is ignored: its effect is simply not applied.

// true = while res_x and res_y below are empty, use the monitor's own resolution. false or empty = off.
auto_res = true

// Output resolution in pixels (640-7680 x 360-4320). Set both, or leave both empty.
res_x =
res_y =

// Field of view multiplier: 1.2 = 20% wider, 0.8 = 20% narrower (0.5 - 2). Empty = unchanged.
fov_scale =

// HUD and menu size. Empty or 1 = 4K proportions, 0.8 = 20% smaller, 2 = twice as large (0.8 - 2).
hud_scale =

// Loading screen artwork on screens that are not 16:9. fit = the whole picture with black bars at the sides,
// fill = the game's own way (zoomed to fill the screen, top and bottom cut off). Empty = fit.
loading_art = fit
";

#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Options {
    pub(super) res: Option<(u32, u32)>,
    /// How much more the camera sees.
    pub(super) fov: Option<f64>,
    pub(super) hud_scale: Option<f64>,
    /// The art of the loading screens fills the picture, as the engine has it.
    pub(super) loading_fill: bool,
}

impl Options {
    /// Whether there is something to do at a size the engine lists itself.
    pub(super) fn changes_more(&self) -> bool {
        self.fov.is_some() || self.hud_scale.is_some_and(|k| k != 1.0)
    }
}

/// `key = value`; `//`, `;` and `#` begin a comment.
fn value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().find_map(|line| {
        let (k, v) = line.split("//").next()?.split([';', '#']).next()?.split_once('=')?;
        (k.trim().eq_ignore_ascii_case(key) && !v.trim().is_empty()).then(|| v.trim())
    })
}

fn number(text: &str, key: &str, from: f64, to: f64) -> Option<f64> {
    let said = value(text, key)?;
    let n = said.parse().ok().filter(|n| (from..=to).contains(n));
    if n.is_none() {
        tracing::warn!("uw-options.ini: {key} = {said} is not a number from {from} to {to}");
    }
    n
}

/// `screen`: the size of the monitor.
fn parse(text: &str, screen: impl FnOnce() -> Option<(u32, u32)>) -> Options {
    let of = |key, from, to| number(text, key, from, to);
    let res = match (of("res_x", 640.0, 7680.0), of("res_y", 360.0, 4320.0)) {
        (Some(x), Some(y)) => Some((x as u32, y as u32)),
        (None, None) if value(text, "auto_res").is_some_and(|v| ["true", "1", "yes", "on"].contains(&&*v.to_ascii_lowercase())) => screen(),
        (None, None) => None,
        _ => {
            tracing::warn!("uw-options.ini: res_x and res_y count only together");
            None
        }
    };
    Options {
        res,
        fov: of("fov_scale", 0.5, 2.0).filter(|f| *f != 1.0),
        hud_scale: of("hud_scale", 0.8, 2.0),
        loading_fill: value(text, "loading_art").is_some_and(|v| v.eq_ignore_ascii_case("fill")),
    }
}

/// The main monitor's size in its own pixels, whatever Windows makes everything larger by.
fn screen() -> Option<(u32, u32)> {
    use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
    // SAFETY: plain questions; the thread is as it was afterwards.
    let (w, h) = unsafe {
        let was = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let size = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        if !was.is_null() {
            SetThreadDpiAwarenessContext(was);
        }
        size
    };
    ((640..=7680).contains(&w) && (360..=4320).contains(&h)).then_some((w as u32, h as u32))
}

fn read_in(folder: &Path) -> Options {
    let path = folder.join("uw-options.ini");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|why| {
        if why.kind() == std::io::ErrorKind::NotFound
            && let Err(why) = std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&path, TEXT))
        {
            tracing::warn!("{}: {why}", path.display());
        }
        TEXT.to_owned()
    });
    let o = parse(&text, screen);
    tracing::info!("ultrawide: {}: {o:?}", path.display());
    o
}

pub(super) fn read() -> Options {
    crate::mods::beside("ultrawide").map(|folder| read_in(&folder)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_is_made_once_and_read_as_the_classic_version_does() {
        let folder = std::env::temp_dir().join(format!("tequila-uw-{}", std::process::id()));
        let made = read_in(&folder);
        assert_eq!(made, Options { res: screen(), ..Options::default() });
        let path = folder.join("uw-options.ini");
        let own = "RES_X = 3440 // wide\nres_y=1440\nfov_scale = 1.1\nhud_scale = 9\nloading_art = Fill\nborderless_fullscreen = true\n";
        std::fs::write(&path, own).unwrap();
        assert_eq!(read_in(&folder), Options { res: Some((3440, 1440)), fov: Some(1.1), hud_scale: None, loading_fill: true });
        assert_eq!(std::fs::read_to_string(&path).unwrap(), own);
        let _ = std::fs::remove_dir_all(&folder);
        let none = || panic!("the monitor was asked");
        assert_eq!(parse("auto_res = true\nres_x = 100\nres_y = 1440\n", none).res, None);
        assert_eq!(parse("fov_scale = 1\n", none), Options::default());
    }
}
