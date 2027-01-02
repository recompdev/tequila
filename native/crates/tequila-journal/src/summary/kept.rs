//! The numbers the summary says, kept beside its words: a comparison of two journals pairs them by part and name, so nothing is worked out twice.
use super::Summary;

/// Where in a comparison a number stands. In this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    /// What says whether the two can be compared at all.
    Can,
    Frames,
    Long,
    Ssd,
    Card,
    Makers,
    Targets,
    Buffers,
    Textures,
    PopIn,
    World,
    Reflections,
    Picture,
    Shaders,
}

/// What a file needs to have for a number it lacks to be none, and not unknown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Witness {
    /// Records of this kind, which is written whether or not anything happened.
    Has(&'static str),
    /// This kind asked for: it is only written when something happens.
    Asked(&'static str),
}

#[derive(Clone, Debug)]
pub(crate) struct Kept {
    pub part: Part,
    /// Two numbers are the same one if their part, name and unit are. So no number of a session's own may be in it.
    pub name: String,
    pub value: f64,
    pub unit: &'static str,
    /// For a number a minute: how many things that was.
    pub count: Option<f64>,
    /// None: a file without it did not record it.
    pub none: Option<Witness>,
}

impl Summary<'_> {
    fn push(&mut self, part: Part, name: String, value: f64, unit: &'static str, count: Option<f64>, none: Option<Witness>) {
        if value.is_finite() {
            self.kept.push(Kept { part, name, value, unit, count, none });
        }
    }

    /// Something that was looked at.
    pub(super) fn state(&mut self, part: Part, name: impl Into<String>, value: f64, unit: &'static str) {
        self.push(part, name.into(), value, unit, None, None);
    }

    /// The same, of one of several of which a session need not have each: one that is missing is none.
    pub(super) fn one_of(&mut self, part: Part, name: impl Into<String>, value: f64, unit: &'static str, none: Witness) {
        self.push(part, name.into(), value, unit, None, Some(none));
    }

    /// So many things happened: kept as a number a minute in the world, for two sessions are seldom as long as each other.
    pub(super) fn events(&mut self, part: Part, name: impl Into<String>, count: f64, none: Witness) {
        if self.minutes_in_world > 0.0 {
            let each = count / self.minutes_in_world;
            self.push(part, name.into(), each, "a minute", Some(count), Some(none));
        }
    }

    /// Something with a name that is the same in every session.
    pub(super) fn seen(&mut self, what: &'static str, name: u64) {
        self.seen.entry(what).or_default().insert(name);
    }
}
