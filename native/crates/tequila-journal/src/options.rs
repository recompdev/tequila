//! What is asked of the journal: how much detail, how often, about what.
use std::time::Duration;

use crate::Area;

/// How often what stands at a moment is written down. (What happens is always written down when it happens, or sums would be wrong.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Every {
    Frames(u32),
    Time(Duration),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    /// 0: nothing. 1: totals and long frames, 2: frames, 3: objects, 4: everything, 5: also what disturbs the game.
    pub level: u8,
    pub every: Every,
    /// What it is about; [`Area::Always`] is always in it.
    pub areas: Vec<Area>,
    /// The file grows no larger than this.
    pub most_bytes: u64,
    /// So many records fit into memory until they are written.
    pub room: usize,
}

/// The highest level there is.
pub const HIGHEST: u8 = 5;

impl Options {
    /// Nothing is written.
    pub fn off() -> Options {
        Options { level: 0, every: Every::Time(Duration::from_secs(1)), areas: Area::ALL.to_vec(), most_bytes: 1 << 30, room: 1 << 14 }
    }

    /// From what the player or the launcher says: a level, `frame`, `10` (frames), `1s` or `5s`, and areas with commas between them. What is not
    /// understood turns the journal off, and is said.
    pub fn read(level: Option<&str>, every: Option<&str>, areas: Option<&str>) -> Result<Options, String> {
        let mut options = Options::off();
        let said = |text: Option<&str>| text.map(str::trim).filter(|text| !text.is_empty()).map(str::to_ascii_lowercase);
        let Some(level) = said(level) else { return Ok(options) };
        let wanted = level.parse().ok().filter(|&level| level <= HIGHEST).ok_or_else(|| format!("there is no level {level:?} (0 to {HIGHEST})"))?;
        if let Some(every) = said(every) {
            options.every = often(&every).ok_or_else(|| format!("{every:?} says not how often (frame, 10, 1s, 5s)"))?;
        }
        if let Some(areas) = said(areas).filter(|areas| areas != "all") {
            let named = |name: &str| Area::named(name).ok_or_else(|| format!("there is no area {name:?}"));
            options.areas = areas.split(',').map(named).collect::<Result<_, _>>()?;
            if !options.areas.contains(&Area::Always) {
                options.areas.insert(0, Area::Always);
            }
        }
        options.level = wanted;
        // (From there on a second of everything the card is given may be written: some hundred thousand records, and the ring is emptied four times a second.)
        if wanted >= 4 {
            options.room = 1 << 18;
        }
        Ok(options)
    }
}

fn often(text: &str) -> Option<Every> {
    if text == "frame" {
        return Some(Every::Frames(1));
    }
    if let Some(seconds) = text.strip_suffix('s') {
        return seconds.parse().ok().filter(|s| (1..=3600).contains(s)).map(|s| Every::Time(Duration::from_secs(s)));
    }
    text.parse().ok().filter(|n| (1..=10_000).contains(n)).map(Every::Frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_not_understood_turns_it_off() {
        let read = |level, every, areas| Options::read(level, every, areas);
        assert_eq!(read(None, Some("rubbish"), Some("rubbish")), Ok(Options::off()));
        assert_eq!(read(Some(" "), None, None).unwrap().level, 0);
        for (level, every, areas) in [("6", "1s", "all"), ("-1", "1s", "all"), ("x", "1s", "all"), ("1", "0", "all"), ("1", "0s", "all"), ("1", "often", "all"), ("1", "1s", "vram,sound")] {
            assert!(read(Some(level), Some(every), Some(areas)).is_err(), "{level} {every} {areas}");
        }
    }

    #[test]
    fn a_level_how_often_and_areas() {
        let all = Options::read(Some("1"), None, None).unwrap();
        assert_eq!((all.level, all.every, all.areas.len()), (1, Every::Time(Duration::from_secs(1)), Area::ALL.len()));
        let some = Options::read(Some("3"), Some("Frame"), Some("vram, Card")).unwrap();
        assert_eq!((some.every, some.areas), (Every::Frames(1), vec![Area::Always, Area::Vram, Area::Card]));
        let often = |every| Options::read(Some("1"), Some(every), None).unwrap().every;
        assert_eq!([often("10"), often("5s")], [Every::Frames(10), Every::Time(Duration::from_secs(5))]);
    }
}
