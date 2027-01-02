//! All the reasons a program is refused for, not the first alone. A line that
//! nobody can read yet is passed over: what it writes gets a value that stands
//! for nothing and owes its reason. The reasons that count are those of lines
//! with an effect, and those owed by what such a line needs. Only the tool asks
//! for this; a program with a reason is never given out.

use super::*;

#[derive(Default)]
pub(super) struct Causes {
    pub(super) found: Vec<Refused>,
    /// What stands in for a number that has no value.
    stand: HashMap<Num, Value>,
    owed: HashMap<Value, Refused>,
}

impl Lift<'_, '_> {
    /// Notes why a line, or a way out of a node, is not read, and goes on; the
    /// reader of a program stops there.
    pub(super) fn pass_over(&mut self, why: Refused, line: &Line) -> Result<(), Refused> {
        let Some(causes) = &mut self.causes else { return Err(why) };
        self.missing.extend(line.writes.iter().map(|w| (w.1, why.clone())));
        causes.found.push(why);
        Ok(())
    }

    /// The value a number without one has, where the reading goes on.
    pub(super) fn stand_in(&mut self, n: Num, reg: Reg, why: Refused) -> Result<Value, Refused> {
        let ty = if reg.is_flag() { Ty::BOOL } else { Ty::U32 };
        if let Some(&v) = self.causes.as_ref().map_or(Err(why.clone()), |c| Ok(c.stand.get(&n)))? {
            return Ok(v);
        }
        let v = self.define(Op::Undefined, ty, &[], None);
        if let Some(causes) = &mut self.causes {
            causes.stand.insert(n, v);
            causes.owed.insert(v, why);
        }
        Ok(v)
    }

    /// The reason a value owes.
    pub(super) fn owed(&self, v: Value) -> Option<&Refused> {
        self.causes.as_ref()?.owed.get(&v)
    }

    /// Once each, in the order of the code.
    pub(super) fn all_causes(&mut self) -> Vec<Refused> {
        let mut found = self.causes.take().map_or(vec![], |c| c.found);
        found.sort_by_key(|why| if let Refused::NotYet { offset, .. } = why { *offset } else { 0 });
        once_each(&mut found);
        found
    }
}

/// Keeps the first of each name.
pub fn once_each(all: &mut Vec<Refused>) {
    let mut seen = crate::hash::Set::default();
    all.retain(|why| seen.insert(why.name()));
}
