// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! The passes that only make a program cheaper: each can be left out, and the
//! program computes the same. All others are corrections or forms D3D12 needs,
//! and always run.
//!
//! One list, [`ROWS`], with a name and with which drivers the product has it on.
//! A pass is turned off here when a driver does badly with what it makes, and
//! for one PC under `[shaders.savings]` of the settings file.

use crate::engine::Driver;

/// One pass that may be left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Saving {
    Again,
    Arms,
    Twins,
    OneLane,
    Neighbours,
    Opposites,
    Decided,
    Above,
    Repeats,
    Marks,
    SharedRays,
    Aligned,
    Apart,
    Meetings,
}

/// With which drivers the product has a pass on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum On {
    Every,
    /// Mesa's for AMD cards alone.
    Radv,
    /// NVIDIA's own alone.
    Nvidia,
    /// With none, until the settings file asks for it.
    Nobody,
}

impl On {
    const fn with(self, driver: Driver) -> bool {
        match self {
            On::Every => true,
            On::Radv => matches!(driver, Driver::Radv),
            On::Nvidia => matches!(driver, Driver::Nvidia),
            On::Nobody => false,
        }
    }
}

pub struct Row {
    pub saving: Saving,
    /// What settings and logs call it; it stays.
    pub name: &'static str,
    pub on: On,
    pub what: &'static str,
}

const fn row(saving: Saving, name: &'static str, on: On, what: &'static str) -> Row {
    Row { saving, name, on, what }
}

/// In the order of [`Saving`].
pub const ROWS: [Row; 14] = [
    row(Saving::Again, "again", On::Every, "a question asked again behind its answer is asked once"),
    row(Saving::Arms, "arms", On::Every, "a read of both arms of a question is made once, in front of it"),
    row(Saving::Twins, "twins", On::Every, "what two arms end with alike stands once behind them"),
    row(Saving::OneLane, "one-lane", On::Every, "an atomic one lane does for its wave is not gathered a second time"),
    row(Saving::Neighbours, "neighbours", On::Every, "loads of words side by side are one load of up to four"),
    row(Saving::Opposites, "opposites", On::Every, "a negated compare is the opposite one"),
    row(Saving::Decided, "decided", On::Every, "a question the program has answered already goes"),
    row(Saving::Above, "above", On::Every, "a value several statements make is made once, above them"),
    row(Saving::Repeats, "repeats", On::Every, "memory is not read again where the answer is still there"),
    row(Saving::Marks, "marks", On::Every, "a mask that the way to a descriptor loses anyway goes"),
    // A gain for Mesa's driver only. AMD's for Windows makes the same of both forms.
    row(Saving::SharedRays, "shared-rays", On::Radv, "ray queries never in use together are one object"),
    row(Saving::Aligned, "aligned", On::Nvidia, "reads and writes of several words say what divides their address"),
    row(Saving::Apart, "apart", On::Nvidia, "a wave of 64 whose halves do the same on their own runs as two of 32"),
    // Not measured on a card yet.
    row(Saving::Meetings, "meetings", On::Nobody, "the halves of a wave of 64 are waves of 32 that meet to answer each other"),
];

/// Which of them run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Savings(u32);

impl Savings {
    pub const NONE: Savings = Savings(0);
    pub const ALL: Savings = Savings((1 << ROWS.len()) - 1);

    /// What the product has on with `driver`.
    pub const fn of(driver: Driver) -> Savings {
        let (mut bits, mut n) = (0, 0);
        while n < ROWS.len() {
            bits |= (ROWS[n].on.with(driver) as u32) << ROWS[n].saving as u32;
            n += 1;
        }
        Savings(bits)
    }

    pub const fn has(self, saving: Saving) -> bool {
        self.0 >> saving as u32 & 1 != 0
    }

    /// With the pass called `name` on or off; `None`: no pass has that name.
    pub fn with(self, name: &str, on: bool) -> Option<Savings> {
        let bit = 1 << ROWS.iter().find(|r| r.name == name)?.saving as u32;
        Some(Savings(if on { self.0 | bit } else { self.0 & !bit }))
    }

    /// The names of those that run, which say it whatever the order of the list
    /// is: a host keeps the shaders it stores apart by them.
    pub fn names(self) -> String {
        let on: Vec<&str> = ROWS.iter().filter(|r| self.has(r.saving)).map(|r| r.name).collect();
        on.join(",")
    }
}

/// The options of a list of passes, as far as they say which run.
pub(crate) trait Chosen {
    fn savings(&self) -> Savings;
}

/// A list none of whose passes may be left out.
impl Chosen for () {
    fn savings(&self) -> Savings {
        Savings::ALL
    }
}

impl Chosen for Savings {
    fn savings(&self) -> Savings {
        *self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_pass_has_a_row_and_a_name_of_its_own() {
        for (n, r) in ROWS.iter().enumerate() {
            assert_eq!(r.saving as usize, n, "{}", r.name);
            assert_eq!(ROWS.iter().filter(|o| o.name == r.name).count(), 1, "{}", r.name);
            assert_eq!(Savings::NONE.with(r.name, true).unwrap().names(), r.name);
            assert!(!Savings::ALL.with(r.name, false).unwrap().has(r.saving));
        }
        assert_eq!(Savings::NONE.with("levels", false), None, "a correction is no choice");
        assert_eq!(Savings::NONE.names(), "");
    }

    #[test]
    fn what_helps_one_driver_is_on_with_that_one_alone() {
        for driver in [Driver::Amd, Driver::Radv, Driver::Nvidia, Driver::Intel, Driver::Other] {
            for r in &ROWS {
                let on = match r.name {
                    "shared-rays" => driver == Driver::Radv,
                    "aligned" | "apart" => driver == Driver::Nvidia,
                    "meetings" => false,
                    _ => true,
                };
                assert_eq!(Savings::of(driver).has(r.saving), on, "{} with {driver:?}", r.name);
            }
        }
    }
}
