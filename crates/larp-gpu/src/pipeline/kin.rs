//! Which pipelines a drive is likely to want next, made before a draw stands still for them.
//!
//! The title never says what it will draw with. But it creates its pipelines in an order: pass by pass, and in each pass the
//! materials one after the other, those of a kind side by side. Pipelines with the same state are a *group* here. When play draws
//! with one nobody ever drew with, those created beside it in its group are likely to come soon, and so are the same shaders in
//! another state that is in use. They are loaded from their blobs behind everything a draw waits for. Nothing is ever compiled for
//! a guess, and only a few are made while memory is short ([`super::make::guess`]).
//!
//! From LarpSandwich Native (`render/kin.rs`, GPL-3.0-or-later), whose guesses in play this has. `LARP_SHADER_KIN=0` turns it off.
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, OnceLock};

use super::make::{self, Pending};

/// So many on each side are neighbours of what was just met.
const BESIDE: usize = 2;
/// The most a run guesses. (Of 557 pipelines a drive drew with for the first time, 114 would have been there with these two numbers. Six on each side and no
/// limit find 199, but make 4,178 for them.)
const MOST: u64 = 1024;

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
    names: HashMap<usize, u32>,
}

impl<T> Kin<T> {
    pub(super) fn new() -> Self {
        Self { all: Vec::new(), groups: Vec::new(), states: HashMap::new(), programs: HashMap::new(), names: HashMap::new() }
    }

    /// One more was created, unless `name` was before.
    pub(super) fn add(&mut self, name: usize, state: u64, programs: u64, is: T) {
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
    pub(super) fn draws(&mut self, name: usize) -> bool {
        let Some(&n) = self.names.get(&name) else { return false };
        let one = &mut self.all[n as usize];
        self.groups[one.group as usize].drawn = true;
        !std::mem::replace(&mut one.drawn, true)
    }

    /// What is likely to be drawn with soon after this one, the nearest first.
    pub(super) fn beside(&self, name: usize) -> Vec<&T> {
        self.within(name, BESIDE)
    }

    fn within(&self, name: usize, reach: usize) -> Vec<&T> {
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

/// What the thread that guesses hears.
enum News {
    Created(Arc<Pending>),
    Drawn(Arc<Pending>),
}

static GUESSED: AtomicU64 = AtomicU64::new(0);
static MET: AtomicU64 = AtomicU64::new(0);

fn news() -> Option<&'static Sender<News>> {
    static NEWS: OnceLock<Option<Sender<News>>> = OnceLock::new();
    NEWS.get_or_init(|| {
        if !wanted(std::env::var("LARP_SHADER_KIN").ok().as_deref()) {
            return None;
        }
        let (tell, hear) = channel();
        std::thread::Builder::new().name("larp-pipelines-kin".into()).spawn(move || follow(&hear)).ok()?;
        Some(tell)
    })
    .as_ref()
}

fn wanted(setting: Option<&str>) -> bool {
    !setting.is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
}

/// The title created a pipeline.
pub(super) fn created(p: &Arc<Pending>) {
    if !p.computes() && let Some(news) = news() {
        let _ = news.send(News::Created(p.clone()));
    }
}

/// A draw wants a pipeline for the first time in this run.
pub(super) fn drawn(p: &Arc<Pending>) {
    if let Some(news) = news() {
        let _ = news.send(News::Drawn(p.clone()));
    }
}

fn name(p: &Arc<Pending>) -> usize {
    Arc::as_ptr(p) as usize
}

fn follow(hear: &Receiver<News>) {
    let mut kin = Kin::new();
    for news in hear {
        match news {
            News::Created(p) => {
                let (state, programs) = p.family();
                kin.add(name(&p), state, programs, p);
            }
            // (What an earlier run drew with was there from the start, and so was what stands beside it.)
            News::Drawn(p) => {
                if kin.draws(name(&p)) && !make::drew_before(&p) && make::in_play_now() {
                    let left = MOST.saturating_sub(GUESSED.load(Relaxed)) as usize;
                    let made = kin.beside(name(&p)).into_iter().take(left).filter(|p| make::guess(p)).count();
                    GUESSED.fetch_add(made as u64, Relaxed);
                    let met = MET.fetch_add(1, Relaxed) + 1;
                    if met.is_power_of_two() {
                        let (short_of_ram, no_room) = make::guesses_short_of_ram();
                        let (commit_free_mb, ram_free_mb) = make::free_mb();
                        tracing::info!(met, guessed = GUESSED.load(Relaxed), short_of_ram, no_room, commit_free_mb, ram_free_mb, "pipelines: new ones met in play, and their neighbours made ahead (LARP_SHADER_KIN)");
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Three groups: a hundred of state 1, a hundred of state 2, and ten of state 3 with programs of the first.
    fn three() -> Kin<usize> {
        let mut kin = Kin::new();
        (100..200).for_each(|n| kin.add(n, 1, n as u64, n));
        (300..400).for_each(|n| kin.add(n, 2, n as u64, n));
        (500..510).for_each(|n| kin.add(n, 3, n as u64 - 400, n));
        kin
    }
    fn of(all: Vec<&usize>) -> Vec<usize> {
        all.into_iter().copied().collect()
    }

    #[test]
    fn those_created_beside_it_come_soon() {
        let mut kin = three();
        assert!(kin.draws(150));
        assert_eq!(of(kin.beside(150)), [149, 151, 148, 152]);
        // At the end of a group nothing of another one, and nothing that was drawn with.
        assert!(kin.draws(198) && kin.draws(199));
        assert_eq!(of(kin.beside(199)), [197]);
        assert!(!kin.draws(150), "it is known by now");
        assert!(!kin.draws(7) && kin.beside(7).is_empty(), "nobody created it");
    }

    #[test]
    fn the_same_programs_come_in_a_state_that_is_in_use() {
        let mut kin = three();
        kin.draws(105);
        assert!(!of(kin.beside(105)).contains(&505), "nothing was drawn in that state");
        kin.draws(509);
        assert_eq!(of(kin.beside(105))[0], 505);
    }

    #[test]
    fn one_created_twice_keeps_its_place() {
        let mut kin = three();
        kin.add(150, 2, 9, 150);
        kin.draws(399);
        assert!(!of(kin.beside(399)).contains(&150));
    }

    #[test]
    fn it_can_be_turned_off() {
        assert!(wanted(None) && wanted(Some("1")));
        assert!([" 0", "off", "No", "false"].iter().all(|v| !wanted(Some(v))));
    }

    /// How many of what a last run drew with for the first time would have been guessed. `TEQUILA_TEST_LISTS`: a folder with
    /// `created-pipelines.bin`, `drawn-pipelines.txt` and `drawn-runs.txt`; nothing is written there.
    #[test]
    #[ignore = "needs the lists of somebody's play (TEQUILA_TEST_LISTS)"]
    fn what_a_run_drew_with_would_have_been_there() {
        let folder = std::path::PathBuf::from(std::env::var("TEQUILA_TEST_LISTS").expect("a folder"));
        let lines = |file: &str| std::fs::read_to_string(folder.join(file)).unwrap().lines().map(str::to_owned).collect::<Vec<_>>();
        let (mut kin, mut at) = (Kin::new(), HashMap::new());
        for (n, (key, state, programs)) in super::super::created::families(&std::fs::read(folder.join("created-pipelines.bin")).unwrap()).into_iter().enumerate() {
            kin.add(n, state, programs, n);
            at.entry(key).or_insert(n);
        }
        let mut first: HashMap<String, u32> = HashMap::new();
        for line in lines("drawn-runs.txt") {
            if let Some((key, run)) = line.split_once(' ') {
                first.entry(key.into()).or_insert(run.trim().parse().unwrap());
            }
        }
        let last = *first.values().max().unwrap();
        let drawn = lines("drawn-pipelines.txt");
        let (new, before): (Vec<_>, Vec<_>) = drawn.iter().filter_map(|key| Some((first.get(key).copied()?, *at.get(key)?))).partition(|(run, _)| *run == last);
        before.iter().for_each(|(_, n)| _ = kin.draws(*n));
        println!("{} created in {} groups; {} drawn with before run {last}, {} new in it", kin.all.len(), kin.groups.len(), before.len(), new.len());
        let mut would = |reach: usize, most: usize| {
            let marks: Vec<bool> = kin.all.iter().map(|one| one.drawn).collect();
            let groups: Vec<bool> = kin.groups.iter().map(|g| g.drawn).collect();
            let (mut there, mut coming) = (std::collections::HashSet::new(), std::collections::VecDeque::new());
            let (mut found, mut guesses) = (0, 0);
            for (_, n) in &new {
                // (What was guessed for the last eighteen is not there yet: that many came in one frame.)
                while coming.len() > 18 {
                    there.extend::<Vec<usize>>(coming.pop_front().unwrap());
                }
                found += usize::from(there.contains(n));
                kin.draws(*n);
                let more = kin.within(*n, reach).into_iter().copied().filter(|g| !there.contains(g) && !coming.iter().flatten().any(|c| c == g));
                let more: Vec<usize> = more.take(most - guesses).collect();
                guesses += more.len();
                coming.push_back(more);
            }
            kin.all.iter_mut().zip(marks).for_each(|(one, was)| one.drawn = was);
            kin.groups.iter_mut().zip(groups).for_each(|(g, was)| g.drawn = was);
            println!("{reach} on each side, at most {most}: {found} would have been there, for {guesses} guesses");
            found
        };
        if std::env::var_os("TEQUILA_TEST_ALL").is_some() {
            [0, 1, 2, 3, 4, 6, 12].iter().for_each(|&reach| _ = [1024, usize::MAX].map(|most| would(reach, most)));
        }
        let found = would(BESIDE, MOST as usize);
        assert!(found * 10 > new.len(), "guesses find at least a tenth");
    }
}
