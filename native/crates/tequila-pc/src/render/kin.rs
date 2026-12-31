//! Which pipelines a drive is likely to want next, made before a draw stands still for them.
//!
//! The engine never says what it will draw with. But it creates its pipelines in an order: pass by pass, and in each pass the materials one after the
//! other, those of a kind side by side. So the lists of them ([`super::created`]) say more than what there is: pipelines with the same state are a
//! *group*, and when play draws with one nobody ever drew with, those that stand beside it in its group are likely to come soon, and so are the same
//! programs in another state that is in use. They are taken from disk before what else is made ahead. Nothing is compiled for a guess, and none is made while
//! memory is short ([`super::programs::Programs::guess`]); those nobody drew with are the first to go again.
//!
//! From LarpSandwich Native (`render/kin.rs`, GPL-3.0-or-later), whose guesses in play this has: what the start makes ahead is
//! [`super::preload`]'s. Classic has the same (`larp-gpu/src/pipeline/kin.rs`). `LARP_SHADER_KIN=0` turns it off.
use std::collections::HashMap;
use std::fs::File;
use std::os::windows::fs::FileExt as _;
use std::path::Path;

use super::ahead::{Wanted, name_of};
use super::compiled::Name;
use super::created;
use super::desc::Pipeline;

/// So many on each side are neighbours of what was just met.
const BESIDE: usize = 2;
/// The most a run guesses. (Of 557 pipelines a drive drew with for the first time, 114 would have been there with these two numbers. Six on each side and no
/// limit find 199, but make 4,178 for them.)
pub(super) const MOST: u64 = 1024;

struct One<T> {
    group: u32,
    place: u32,
    programs: u64,
    drawn: bool,
    is: T,
}

#[derive(Default)]
struct Group {
    of: Vec<u32>,
    drawn: bool,
}

/// The pipelines in the order they were created in, by group.
pub(super) struct Kin<T> {
    all: Vec<One<T>>,
    groups: Vec<Group>,
    states: HashMap<u64, u32>,
    programs: HashMap<u64, Vec<u32>>,
    names: HashMap<Name, u32>,
}

impl<T> Kin<T> {
    pub(super) fn new() -> Self {
        Self { all: Vec::new(), groups: Vec::new(), states: HashMap::new(), programs: HashMap::new(), names: HashMap::new() }
    }

    /// One more was created, unless `name` was before.
    pub(super) fn add(&mut self, name: Name, state: u64, programs: u64, is: T) {
        let n = self.all.len() as u32;
        if *self.names.entry(name).or_insert(n) != n {
            return;
        }
        let groups = &mut self.groups;
        let group = *self.states.entry(state).or_insert_with(|| {
            groups.push(Group::default());
            groups.len() as u32 - 1
        });
        let members = &mut groups[group as usize].of;
        self.all.push(One { group, place: members.len() as u32, programs, drawn: false, is });
        members.push(n);
        self.programs.entry(programs).or_default().push(n);
    }

    /// Something is drawn with this one. Whether that is new.
    pub(super) fn draws(&mut self, name: Name) -> bool {
        let Some(&n) = self.names.get(&name) else { return false };
        let one = &mut self.all[n as usize];
        self.groups[one.group as usize].drawn = true;
        !std::mem::replace(&mut one.drawn, true)
    }

    /// What is likely to be drawn with soon after this one, the nearest first.
    pub(super) fn beside(&self, name: Name) -> Vec<&T> {
        self.within(name, BESIDE)
    }

    fn within(&self, name: Name, reach: usize) -> Vec<&T> {
        let Some(&n) = self.names.get(&name) else { return Vec::new() };
        let one = &self.all[n as usize];
        let (group, place) = (&self.groups[one.group as usize].of, one.place as usize);
        let from = place.saturating_sub(reach);
        let mut near: Vec<(usize, u32)> =
            group[from..(place + reach + 1).min(group.len())].iter().enumerate().map(|(i, &n)| ((from + i).abs_diff(place), n)).collect();
        let same = self.programs.get(&one.programs).into_iter().flatten();
        near.extend(same.filter(|&&n| self.groups[self.all[n as usize].group as usize].drawn).map(|&n| (0, n)));
        near.sort_unstable();
        near.dedup_by_key(|(_, n)| *n);
        near.into_iter().map(|(_, n)| &self.all[n as usize]).filter(|one| !one.drawn).map(|one| &one.is).collect()
    }
}

/// Where one of a list's descriptions stands: in which list, from which byte, how many.
type Place = (u8, u32, u32);

/// The lists' pipelines, which are read again when one is wanted: all of them take 80 MB.
pub(super) struct Listed {
    lists: Vec<File>,
    kin: Kin<Place>,
}

/// The state and which kinds of programs it has; and its programs.
fn family(p: &Pipeline) -> (u64, u64) {
    use std::hash::{Hash as _, Hasher as _};
    let nameless = |hash: Option<u64>| hash.map(|_| 0);
    let state = Pipeline { compute: nameless(p.compute), mesh: nameless(p.mesh), vertex: nameless(p.vertex), pixel: nameless(p.pixel), ..p.clone() };
    let (mut group, mut programs) = (std::hash::DefaultHasher::new(), std::hash::DefaultHasher::new());
    name_of(&state, false).hash(&mut group);
    [p.compute, p.mesh, p.vertex, p.pixel].hash(&mut programs);
    (group.finish(), programs.finish())
}

impl Listed {
    /// The pipelines of these files that draw, as far as they can be read, and that something was drawn with these before.
    pub(super) fn of<'a>(lists: impl IntoIterator<Item = &'a Path>, before: &[Wanted]) -> Listed {
        let mut all = Listed { lists: Vec::new(), kin: Kin::new() };
        for path in lists {
            let (Ok(file), Ok(data)) = (File::open(path), std::fs::read(path)) else { continue };
            let list = all.lists.len() as u8;
            all.lists.push(file);
            for (at, words) in created::records(&data) {
                if let Ok(p) = created::pipeline(words)
                    && p.compute.is_none()
                {
                    let (group, programs) = family(&p);
                    all.kin.add(name_of(&p, false), group, programs, (list, at as u32, words.len() as u32));
                }
            }
        }
        before.iter().for_each(|(of, _)| _ = all.kin.draws(name_of(of, false)));
        all
    }

    /// Play draws with this one, and nobody ever did. What is likely to be drawn with soon, the nearest first.
    pub(super) fn met(&mut self, of: &Pipeline) -> Vec<Pipeline> {
        let name = name_of(of, false);
        if !self.kin.draws(name) {
            return Vec::new();
        }
        self.kin.beside(name).into_iter().filter_map(|&place| self.read(place)).collect()
    }

    fn read(&self, (list, at, len): Place) -> Option<Pipeline> {
        let mut words = vec![0; len as usize];
        let mut done = 0;
        while done < words.len() {
            match self.lists[usize::from(list)].seek_read(&mut words[done..], u64::from(at) + done as u64) {
                Ok(more) if more > 0 => done += more,
                _ => return None,
            }
        }
        created::pipeline(&words).ok()
    }
}

/// On unless `LARP_SHADER_KIN=0`.
pub(super) fn wanted() -> bool {
    super::dlss_inputs::says("LARP_SHADER_KIN")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::compiled::tests::folder;

    /// The words of a vertex and a pixel program that draw into a target of this format, and of a compute program.
    fn pair(vertex: u64, pixel: u64, format: u32) -> Vec<u8> {
        let targets: Vec<u8> = [15, 36, format, 0, 0, 0, 0, 0, 0, 0, 1].iter().flat_map(|w: &u32| w.to_le_bytes()).collect();
        [&[2, 0][..], &vertex.to_le_bytes(), &[1], &pixel.to_le_bytes(), &[1], &targets].concat()
    }
    fn compute(hash: u64) -> Vec<u8> {
        [&[1, 5][..], &hash.to_le_bytes(), &[0]].concat()
    }
    fn of(words: &[u8]) -> Pipeline {
        created::pipeline(words).expect("a description")
    }
    fn vertices(all: &[Pipeline]) -> Vec<u64> {
        all.iter().map(|p| p.vertex.unwrap()).collect()
    }

    #[test]
    fn those_created_beside_it_come_soon() {
        // Two groups with a program of computing between them, and the first one's programs in a third state.
        let mut all: Vec<_> = (100..200).map(|n| pair(n, n, 28)).collect();
        all.push(compute(7));
        all.extend((300..400).map(|n| pair(n, n, 10)));
        all.extend((100..110).map(|n| pair(n, n, 24)));
        let mut list = created::TAG.to_vec();
        all.iter().for_each(|words| list.extend([&(words.len() as u32).to_le_bytes()[..], words].concat()));
        // (The end of the run cut the last one short.)
        list.extend([200, 0, 0, 0, 1, 2]);
        let at = folder("kin");
        std::fs::create_dir_all(&at).unwrap();
        std::fs::write(at.join("list"), list).unwrap();
        let mut kin = Listed::of([at.join("none").as_path(), at.join("list").as_path()], &[(of(&pair(149, 149, 28)), false)]);
        assert_eq!(kin.kin.all.len(), 210, "what computes is all made ahead anyway");
        let met = kin.met(&of(&pair(150, 150, 28)));
        assert!(!met.is_empty() && !vertices(&met).contains(&149), "an earlier run drew with that one");
        let near: Vec<u64> = (1..=BESIDE as u64).flat_map(|far| [150 - far, 150 + far]).filter(|n| *n != 149).collect();
        assert_eq!(vertices(&met), near);
        assert_eq!(name_of(&met[0], false), name_of(&of(&pair(near[0], near[0], 28)), false), "as the list describes it");
        assert!(kin.met(&of(&pair(150, 150, 28))).is_empty() && kin.met(&of(&pair(149, 149, 28))).is_empty(), "known by now");
        assert!(kin.met(&of(&pair(1, 1, 28))).is_empty(), "no list has it");
        // The same programs in a state that is in use since.
        kin.met(&of(&pair(109, 109, 24)));
        assert_eq!(kin.met(&of(&pair(104, 104, 28)))[0].graphics.as_ref().unwrap().targets.RTFormats[0].0, 24);
        let _ = std::fs::remove_dir_all(&at);
    }
}
