//! The settings file: an ini of `key = value` lines under `[section]`
//! headers, with `;` or `#` comments. Kept as its lines, so that a value
//! changed from the menu replaces its one line and every comment stays.

use larp_game::settings::{Page, SETTINGS, Setting, When};

pub(super) struct File {
    bom: bool,
    newline: &'static str,
    lines: Vec<String>,
}

/// One `key = value` line: its number (from 1), the key and the value,
/// trimmed, without an inline comment.
pub(super) struct Entry<'a> {
    pub(super) line: usize,
    pub(super) key: &'a str,
    pub(super) value: &'a str,
}

/// A line's key and value, if it is a `key = value` line.
fn entry(line: &str) -> Option<(&str, &str)> {
    let t = line.trim();
    if t.is_empty() || t.starts_with([';', '#', '[']) {
        return None;
    }
    let (key, value) = t.split_once('=')?;
    let value = value.split([';', '#']).next().unwrap_or("");
    Some((key.trim(), value.trim()))
}

/// Keys that other programs with this same file have for one of our options:
/// theirs, ours, and what a value of theirs is here (none: it is no value of
/// theirs). They count only while the file has no line of ours, which is the
/// one the menu writes.
type Alias = (&'static str, &'static str, fn(&str) -> Option<&'static str>);
const ALIASES: &[Alias] = &[
    ("color_filter", "yellow_filter", tint_left),
    ("overlay_opacity", "panel_opacity", panel_opacity),
    // (Our own until v1.1.0, with the two upper corners.)
    ("panel_side", "panel_corner", panel_side),
    ("dlss_rr", "ray_reconstruction", ray_reconstruction),
];

/// Keys of other programs, seen in players' files, that nothing here answers
/// to. The lines stay; that they do nothing is no news to warn of.
const OBSOLETE: &[&str] = &[
    // The scale of Ray Reconstruction alone: here it goes by `upscaler_mode`.
    "rr_mode",
    // The menu opens with F1 and F10.
    "panel_key",
    // Always so here, unless LARP_ANISO_ALL=0.
    "anisotropic_all",
    // (What it chose there is not known well enough to choose it here.)
    "raw_reflections",
    // `menu_style.ini` has the one of that name.
    "perf_overlay",
    "menu_scale",
    // Nothing here has these by these names.
    "controller_cop_scanner",
    "controller_wanted_stars",
    "controller_mute_button",
    "controller_connection",
    "controller_haptics_boost",
    "controller_speaker",
    "controller_speaker_volume",
    "controller_speaker_phone",
    "neural_rendering_auto_mask",
    "neural_rendering_passes",
    "neural_rendering_preset",
    "neural_rendering_style",
    "texture_sharpness",
    "fast_simulation",
];

/// A whole percentage of 0 to 100, with its sign or without.
fn percent(text: &str) -> Option<u32> {
    text.trim_end_matches('%').trim_end().parse().ok().filter(|&n| n <= 100)
}

/// Vodka's `color_filter` is how much of the yellow tint is taken away, ours
/// how much of it stays.
fn tint_left(theirs: &str) -> Option<&'static str> {
    nearest("yellow_filter", 100 - percent(theirs)?)
}

fn panel_opacity(theirs: &str) -> Option<&'static str> {
    nearest("panel_opacity", percent(theirs)?)
}

fn panel_side(theirs: &str) -> Option<&'static str> {
    match theirs.to_ascii_lowercase().as_str() {
        "left" => Some("top-left"),
        "right" => Some("top-right"),
        _ => None,
    }
}

/// The option's choice nearest to so many percent; of two the higher one.
fn nearest(key: &str, percent: u32) -> Option<&'static str> {
    let of = SETTINGS.iter().find(|s| s.key == key)?;
    let choices = of.choices.iter().map(|c| ((c.value * 100.0).round() as u32, c.text));
    choices.min_by_key(|&(n, _)| (n.abs_diff(percent), std::cmp::Reverse(n))).map(|(_, text)| text)
}

fn ray_reconstruction(theirs: &str) -> Option<&'static str> {
    match theirs.to_ascii_lowercase().as_str() {
        "0" | "off" | "false" | "no" => Some("off"),
        "1" | "on" | "true" | "yes" => Some("on"),
        _ => None,
    }
}

/// The section a page's options are in.
pub(super) fn section(page: Page) -> &'static str {
    match page {
        Page::Picture => "picture",
        Page::Untested => "untested",
    }
}

impl File {
    pub(super) fn parse(text: &str) -> File {
        let bom = text.starts_with('\u{feff}');
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let file = File {
            bom,
            newline: if text.contains("\r\n") { "\r\n" } else { "\n" },
            lines: text.lines().map(str::to_owned).collect(),
        };
        for (i, line) in file.lines.iter().enumerate() {
            let Some((key, value)) = entry(line) else { continue };
            match file.meant(key, value) {
                Some((k, v)) if k != key => tracing::debug!("settings: line {}: {key} = {value} counts as {k} = {v}", i + 1),
                None => tracing::debug!("settings: line {}: {key} is another program's, and does nothing here", i + 1),
                _ => {}
            }
        }
        file
    }

    fn has(&self, key: &str) -> bool {
        self.lines.iter().any(|l| entry(l).is_some_and(|(k, _)| k == key))
    }

    /// The key and value a line counts as here ([`ALIASES`]); none: it does
    /// not count ([`OBSOLETE`], or the file has our own key too).
    fn meant<'a>(&self, key: &'a str, value: &'a str) -> Option<(&'a str, &'a str)> {
        if OBSOLETE.contains(&key) {
            return None;
        }
        let Some(&(_, ours, of)) = ALIASES.iter().find(|(theirs, ..)| *theirs == key) else {
            return Some((key, value));
        };
        if self.has(ours) {
            return None;
        }
        if value.eq_ignore_ascii_case("default") {
            return Some((ours, "default"));
        }
        // (A value that is none of theirs stays as it is, and the log names it.)
        Some(of(value).map_or((key, value), |v| (ours, v)))
    }

    /// Lines that are not entries, comments, blank or a section header.
    pub(super) fn strays(&self) -> impl Iterator<Item = usize> + '_ {
        self.lines.iter().enumerate().filter_map(|(i, l)| {
            let t = l.trim();
            let plain = t.is_empty()
                || t.starts_with([';', '#'])
                || (t.starts_with('[') && t.ends_with(']'));
            (!plain && entry(l).is_none()).then_some(i + 1)
        })
    }

    /// The entries that count, by our own keys.
    pub(super) fn entries(&self) -> impl Iterator<Item = Entry<'_>> {
        self.lines.iter().enumerate().filter_map(|(i, l)| {
            let (key, value) = entry(l)?;
            let (key, value) = self.meant(key, value)?;
            Some(Entry { line: i + 1, key, value })
        })
    }

    /// `key = value` in place of the key's last line; a key the file does
    /// not have goes at the end of its section, a section it does not have
    /// at the end of the file.
    pub(super) fn set(&mut self, key: &str, value: &str, section: &str) {
        let line = format!("{key} = {value}");
        if let Some(i) = self
            .lines
            .iter()
            .rposition(|l| entry(l).is_some_and(|(k, _)| k == key))
        {
            self.lines[i] = line;
            return;
        }
        let header = format!("[{section}]");
        match self.lines.iter().position(|l| l.trim() == header) {
            Some(start) => {
                // After the section's last entry, or its header.
                let end = self.lines[start + 1..]
                    .iter()
                    .position(|l| l.trim().starts_with('['))
                    .map_or(self.lines.len(), |n| start + 1 + n);
                let after = (start + 1..end)
                    .rev()
                    .find(|&i| entry(&self.lines[i]).is_some())
                    .unwrap_or(start);
                self.lines.insert(after + 1, line);
            }
            None => {
                self.lines.push(String::new());
                self.lines.push(header);
                self.lines.push(line);
            }
        }
    }

    pub(super) fn text(&self) -> String {
        let mut text = String::from(if self.bom { "\u{feff}" } else { "" });
        text.push_str(&self.lines.join(self.newline));
        text.push_str(self.newline);
        text
    }
}

/// The values an option takes, for its comment and for a warning.
pub(super) fn values(setting: &Setting) -> String {
    match setting.key {
        "color_temperature" => return "default, -100% to +100%".into(),
        "darkening_strength" => return "default, custom, 0% to 100%".into(),
        _ => {}
    }
    let numbers: Vec<Option<i64>> = setting
        .choices
        .iter()
        .map(|c| c.text.parse::<i64>().ok().filter(|&n| n as f64 == c.value))
        .collect();
    let consecutive = numbers.len() > 4
        && numbers.iter().all(Option::is_some)
        && numbers
            .windows(2)
            .all(|w| w[1].unwrap() == w[0].unwrap() + 1);
    if consecutive {
        return format!(
            "default, {} to {}",
            setting.choices[0].text,
            setting.choices[setting.choices.len() - 1].text
        );
    }
    let mut out = String::from("default");
    for c in setting.choices {
        out.push_str(", ");
        out.push_str(c.text);
    }
    out
}

/// When a change takes effect, as the file's comments and the menu say it.
pub(super) fn when(when: When) -> String {
    match when {
        When::Now => "Takes effect at once.".into(),
        When::Reset => "Takes effect at once: the title makes its renderer's resources again.".into(),
        When::Start(why) => format!("Takes effect at the next start ({why})."),
    }
}

/// The file as it is written when there is none: every option at its
/// default, which leaves the title's own values.
pub(super) fn default_text() -> String {
    let mut out = String::from(
        "; The settings of this game's PC version: those of the game's own graphics that its console version has no menu
; for, and ours.
;
; `default` leaves a setting as the game has it (or we do, for one of ours): with every one at default this file
; changes nothing. The menu over the game (F10) shows the same settings and writes each change here at once. Where a
; comment names an environment variable, that wins over this file. What nobody knows, and values that are not among
; those listed, the log names.
",
    );
    for page in [Page::Picture, Page::Untested] {
        out.push('\n');
        match page {
            Page::Picture => out.push_str("; Settings whose effect was read in the title's code.\n"),
            Page::Untested => out.push_str(
                "; Untested: settings the title reads whose effect on this host is not known. Quality levels:\n\
                 ; low, medium, high, ultra.\n",
            ),
        }
        out.push_str(&format!("[{}]\n", section(page)));
        for s in SETTINGS.iter().filter(|s| s.page == page && !s.at_launch() && !s.ini_only() && !super::once_chosen(s)) {
            out.push('\n');
            out.push_str(&format!("; {}. {}\n", s.label, s.about));
            let timing = match s.key {
                "path_tracing" | "standalone_rtao" | "vipt" | "vipt_split" => "Off by default.".to_owned(),
                _ => when(s.when),
            };
            let mut tail = format!("Values: {}. {timing}", values(s));
            if let Some(var) = s.env {
                tail.push_str(&format!(" {var} wins over it."));
            }
            out.push_str(&format!("; {tail}\n"));
            out.push_str(&format!("{} = default\n", s.key));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Vec<(String, String)> {
        File::parse(text).entries().map(|e| (e.key.to_owned(), e.value.to_owned())).collect()
    }

    fn one(text: &str) -> (String, String) {
        let mut all = read(text);
        assert_eq!(all.len(), 1, "{text}");
        all.remove(0)
    }

    #[test]
    fn another_programs_key_counts_as_ours() {
        for (theirs, ours) in [
            // (What is taken away there is what stays here.)
            ("color_filter = 25%", ("yellow_filter", "75%")),
            ("color_filter = 0%", ("yellow_filter", "100%")),
            ("color_filter = 100", ("yellow_filter", "0%")),
            ("color_filter = default", ("yellow_filter", "default")),
            ("overlay_opacity = 40%", ("panel_opacity", "50%")),
            ("overlay_opacity = 85%", ("panel_opacity", "90%")),
            ("overlay_opacity = 80%", ("panel_opacity", "80%")),
            ("panel_side = right", ("panel_corner", "top-right")),
            ("panel_side = Left", ("panel_corner", "top-left")),
            ("panel_side = default", ("panel_corner", "default")),
            ("dlss_rr = on", ("ray_reconstruction", "on")),
            ("dlss_rr = 0", ("ray_reconstruction", "off")),
            // Nothing they have: named in the log as it stands.
            ("dlss_rr = banana", ("dlss_rr", "banana")),
            ("color_filter = 300%", ("color_filter", "300%")),
        ] {
            let (key, value) = one(theirs);
            assert_eq!((key.as_str(), value.as_str()), ours, "{theirs}");
        }
    }

    #[test]
    fn the_options_have_what_another_programs_keys_say() {
        let file = File::parse("[picture]
color_filter = 25%
overlay_opacity = 40%
dlss_rr = on
rr_mode = quality
");
        let opts = super::super::options(std::path::Path::new("settings.ini"), &file);
        for (key, value) in [("yellow_filter", "75%"), ("panel_opacity", "50%"), ("ray_reconstruction", "on")] {
            let o = opts.iter().find(|o| o.def.key == key).unwrap();
            assert_eq!(o.pick.map(|i| o.def.choices[i].text), Some(value), "{key}");
        }
        assert_eq!(opts.iter().filter(|o| o.pick.is_some()).count(), 3);
    }

    #[test]
    fn our_own_key_goes_before_theirs_wherever_it_stands() {
        for text in ["color_filter = 25%\nyellow_filter = 25%", "yellow_filter = 25%\ncolor_filter = 25%"] {
            assert_eq!(one(text), ("yellow_filter".into(), "25%".into()));
        }
        // `default` is a choice too: it is what the menu writes.
        assert_eq!(one("dlss_rr = on\nray_reconstruction = default").1, "default");
        let mut file = File::parse("[picture]\ncolor_filter = 25%\n");
        file.set("yellow_filter", "default", "picture");
        assert_eq!(file.text(), "[picture]\ncolor_filter = 25%\nyellow_filter = default\n");
        assert_eq!(file.entries().map(|e| (e.key, e.value)).collect::<Vec<_>>(), [("yellow_filter", "default")]);
    }

    #[test]
    fn keys_that_do_nothing_here_are_left_out_and_stay_in_the_file() {
        let text = "[picture]\nrr_mode = quality\npanel_key = f1\nraw_reflections = on\nanisotropic_all = on\nsomething_new = 7\n";
        assert_eq!(one(text), ("something_new".into(), "7".into()));
        assert_eq!(File::parse(text).text(), text);
    }

    #[test]
    fn no_option_of_ours_is_taken_for_another_programs() {
        for s in SETTINGS {
            assert!(!OBSOLETE.contains(&s.key) && !ALIASES.iter().any(|a| a.0 == s.key), "{}", s.key);
        }
        for (_, ours, _) in ALIASES {
            assert!(SETTINGS.iter().any(|s| s.key == *ours), "{ours}");
        }
        for key in OBSOLETE.iter().chain(ALIASES.iter().map(|(theirs, ..)| theirs)) {
            assert!(!tequila_input::pad_bindings::is_key(key), "{key}");
        }
    }
}
