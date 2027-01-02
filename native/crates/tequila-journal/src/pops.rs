//! What kind of a pop a change is, for the fix is another one for each. Worked out from the file, so that a better rule can be tried on old ones.
use std::collections::HashMap;

/// A change as the file has it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Change {
    /// Nanoseconds.
    pub time: u64,
    pub thing: u64,
    /// It is the thing itself that changed, not its shadow or its reflection.
    pub itself: bool,
    /// It is a shadow.
    pub shadow: bool,
    pub from: u64,
    pub to: u64,
    /// Metres, and metres a second.
    pub distance: f64,
    pub border: f64,
    pub speed: f64,
    /// Frames in which both were drawn, and frames before it in which the thing was in sight and not drawn.
    pub faded: f64,
    pub missed: f64,
    /// What there is to choose from was another a frame before. (That alone says little: the engine gives a group only what it needs just now.)
    pub new_rule: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Kind {
    /// Where the game wants it, over some frames.
    ByTheRules,
    /// Where the game wants it, but over so few frames that nobody sees a fade.
    Jump,
    Late,
    LeftOut,
    BackAndForth,
    ShadowOnly,
    /// A shadow or a reflection that changed together with its thing.
    WithIt,
}

impl Kind {
    pub const ALL: [Kind; 7] = [Kind::ByTheRules, Kind::Jump, Kind::Late, Kind::LeftOut, Kind::BackAndForth, Kind::ShadowOnly, Kind::WithIt];

    pub const fn says(self) -> &'static str {
        match self {
            Kind::ByTheRules => "by the rules: where the game wants it, faded",
            Kind::Jump => "by the rules, but without a fade to speak of",
            Kind::Late => "late: not where the game wants it, or the detail came only then",
            Kind::LeftOut => "gone for some frames and back: left out, or hidden behind something",
            Kind::BackAndForth => "back and forth at the border",
            Kind::ShadowOnly => "only its shadow or reflection changed",
            Kind::WithIt => "its shadow or reflection, together with it",
        }
    }
}

/// Fewer frames than this are no fade to the eye. (A guess.)
pub(crate) const FEW: f64 = 4.0;
/// So far from its border a change is still at it, in metres, and what the camera goes in so many seconds is added. (A guess.)
const NEAR: f64 = 3.0;
const LAG: f64 = 0.1;
/// A change that is undone within this is back and forth, and a shadow that changes within this of its thing goes with it, in nanoseconds.
const SOON: u64 = 3_000_000_000;
const TOGETHER: u64 = 1_000_000_000;

/// The kind of each, which are in the order of their time.
pub fn kinds(changes: &[Change]) -> Vec<Kind> {
    let mut own: HashMap<u64, Vec<u64>> = HashMap::new();
    changes.iter().filter(|c| c.itself).for_each(|c| own.entry(c.thing).or_default().push(c.time));
    let with_it = |c: &Change| {
        own.get(&c.thing).is_some_and(|times| {
            let from = times.partition_point(|&t| t + TOGETHER < c.time);
            times.get(from).is_some_and(|&t| t <= c.time + TOGETHER)
        })
    };
    let mut last: HashMap<(u64, bool, bool), (u64, u64, u64)> = HashMap::new();
    changes
        .iter()
        .map(|c| {
            let before = last.insert((c.thing, c.itself, c.shadow), (c.time, c.from, c.to));
            let undone = before.is_some_and(|(time, from, to)| (from, to) == (c.to, c.from) && c.time - time <= SOON);
            if !c.itself {
                if with_it(c) { Kind::WithIt } else { Kind::ShadowOnly }
            } else if c.missed > 0.0 {
                Kind::LeftOut
            } else if if c.border.is_nan() { c.new_rule } else { (c.distance - c.border).abs() > NEAR + c.speed * LAG } {
                Kind::Late
            } else if undone {
                Kind::BackAndForth
            } else if c.faded < FEW {
                Kind::Jump
            } else {
                Kind::ByTheRules
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;

    /// A tree that went from its mesh to its flat picture where it should.
    fn tree() -> Change {
        Change { time: 5000 * MS, thing: 7, itself: true, from: 1, to: 4, distance: 121.0, border: 120.0, speed: 20.0, faded: 12.0, ..Change::default() }
    }

    fn only(change: Change) -> Kind {
        kinds(&[change])[0]
    }

    #[test]
    fn each_kind_by_what_it_is_known_by() {
        assert_eq!(only(tree()), Kind::ByTheRules);
        assert_eq!(only(Change { faded: 1.0, ..tree() }), Kind::Jump);
        assert_eq!(only(Change { distance: 80.0, ..tree() }), Kind::Late);
        assert_eq!(only(Change { new_rule: true, ..tree() }), Kind::ByTheRules, "what there is to choose from changes at a border too");
        assert_eq!(only(Change { new_rule: true, border: f64::NAN, ..tree() }), Kind::Late);
        assert_eq!(only(Change { missed: 3.0, faded: 0.0, ..tree() }), Kind::LeftOut);
        assert_eq!(only(Change { itself: false, shadow: true, ..tree() }), Kind::ShadowOnly);
        // (At 60 m/s a frame's way is longer.)
        assert_eq!([20.0, 60.0].map(|speed| only(Change { distance: 126.0, speed, ..tree() })), [Kind::Late, Kind::ByTheRules]);
    }

    #[test]
    fn what_is_undone_soon_is_back_and_forth() {
        let back = |time| Change { time, from: 4, to: 1, ..tree() };
        assert_eq!(kinds(&[tree(), back(6000 * MS)]), [Kind::ByTheRules, Kind::BackAndForth]);
        assert_eq!(kinds(&[tree(), back(9000 * MS)])[1], Kind::ByTheRules, "that is somebody who turned round");
        assert_eq!(kinds(&[tree(), Change { thing: 8, ..back(6000 * MS) }])[1], Kind::ByTheRules, "another tree");
        assert_eq!(kinds(&[tree(), Change { from: 4, to: 5, ..back(6000 * MS) }])[1], Kind::ByTheRules, "it went on");
    }

    #[test]
    fn a_shadow_belongs_to_the_change_of_its_tree() {
        let shadow = |time, thing| Change { time, thing, itself: false, shadow: true, ..tree() };
        let all = [shadow(4500 * MS, 7), tree(), shadow(5900 * MS, 7), shadow(5900 * MS, 9), shadow(6500 * MS, 7)];
        assert_eq!(kinds(&all), [Kind::WithIt, Kind::ByTheRules, Kind::WithIt, Kind::ShadowOnly, Kind::ShadowOnly]);
    }
}
