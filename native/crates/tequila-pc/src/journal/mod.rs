//! The journal of a session (`tequila-journal`): here the engine and it meet, and nowhere else. Off unless somebody asks for it.
//!
//! `TEQUILA_JOURNAL=<level>` (0: none, 1: totals and long frames, 2: also each frame, what its threads did and
//! where they stood when it did not end, 3: also each tree and object that changes its detail, each shadow of
//! a lamp that comes or goes, each texture that is coarser than wanted, the way of each from its file to the
//! screen, and the life of each texture the engine draws into, 4: also the card's time for each part of a frame, and after a mark one second of everything it
//! is given, [`burst`], 5: the lab, which disturbs: after that burst some frames in which each draw has the card for itself, [`lab`]),
//! `TEQUILA_JOURNAL_EVERY=frame|10|1s|5s` (1s if nothing is said),
//! `TEQUILA_JOURNAL_AREAS=vram,card,..` (all), `TEQUILA_JOURNAL_KEY=insert` (the key that marks a moment, [`mark`]). The files are in the folder `journal` beside the settings: `journal-<date>.tqj`, and with the same name
//! as `.txt` what it says in plain words.
//!
//! Up to level 4 it only watches: nothing is written into the engine's memory and nothing is decided another way. What stands at a moment is asked for
//! on the journal's own thread; in the engine's threads there are only single lines. A file for each area, and where Tequila has a number already, that
//! one is taken.
//!
//! What has to sit inside a module of the engine, to see what is private there, is in `taps/`: a file for each such module, which names it with two lines
//! (`mod tap`). So the engine's own files keep single lines only, and changes to them do not meet ours.
use std::path::Path;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tequila_journal::{Options, Start};

use crate::render;
use inside::{Inside, Part};

mod all_programs;
mod always;
mod births;
mod buffers;
mod burst;
mod bytes;
mod card;
mod cars;
mod drive;
mod heat;
mod inside;
mod kept;
mod lab;
mod mark;
mod names;
mod near;
mod objects;
mod picture;
mod places;
mod processor;
mod ram;
mod shaders;
mod shadows;
mod sharing;
mod sight;
mod ssd;
mod stacks;
mod stages;
mod take;
mod targets;
mod textures;
mod things;
mod threads;
mod trees;
mod vram;
mod watch;
mod way;
mod world;

/// How long the end of the game waits for the file and its summary, at the most. (The file is closed at once. The summary of a long session on level 3 takes some
/// seconds, for the game still keeps the processor busy.)
const PATIENCE: Duration = Duration::from_secs(10);

/// What was known before there was a journal.
static EARLIER: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());

fn earlier(what: &str, said: impl FnOnce() -> String) {
    if !asked().is_ok_and(|options| options.level > 0) {
        return;
    }
    let said = said();
    EARLIER.lock().unwrap_or_else(PoisonError::into_inner).push((what.to_owned(), said));
}

/// Something is not measured in this session, for the engine is not as we know it there: the log says so, and the file.
fn not_available(why: &str) {
    tracing::warn!("journal: {why}");
    tequila_journal::fact("not available", why);
}

/// What the player has set.
pub(crate) fn settings(set: &[(&str, String)]) {
    earlier("settings", || set.iter().map(|(key, value)| format!("{key}={value}")).collect::<Vec<_>>().join(", "));
}

/// The card's driver.
pub(crate) fn driver(version: &str) {
    earlier("driver", || version.to_owned());
}

/// What the variables say.
fn asked() -> Result<Options, String> {
    let said = |name| std::env::var(name).ok();
    Options::read(said("TEQUILA_JOURNAL").as_deref(), said("TEQUILA_JOURNAL_EVERY").as_deref(), said("TEQUILA_JOURNAL_AREAS").as_deref())
}

/// Whether the card's memory is to be written down by who makes it. (The card is there before the journal is.)
pub(crate) fn asks_who_makes_memory() -> bool {
    use tequila_journal::kinds::{Kind, MemoryMaker};
    asked().is_ok_and(|options| options.level >= MemoryMaker::LEVEL && options.areas.contains(&MemoryMaker::AREA))
}

/// Whether the card is to say how long each part of a frame took. (The same goes for this.)
pub(crate) fn asks_what_parts_cost() -> bool {
    use tequila_journal::kinds::{Kind, PassTime};
    asked().is_ok_and(|options| options.level >= PassTime::LEVEL && options.areas.contains(&PassTime::AREA))
}

/// Begins one, if it is asked for, in the player's folder `data`. `version`: what the game's program was made as.
pub(crate) fn begins(data: &Path, version: &str) {
    let options = asked().unwrap_or_else(|why| {
        tracing::warn!("journal: there is none: {why}");
        Options::off()
    });
    if options.level == 0 {
        return;
    }
    let mut facts = vec![
        ("Tequila".to_owned(), option_env!("TEQUILA_BUILD_ID").unwrap_or("dev").to_owned()),
        ("game program".to_owned(), version.to_owned()),
        ("PC".to_owned(), crate::panels::pc()),
        ("card".to_owned(), render::figures::card_name().unwrap_or_else(|| "?".into())),
    ];
    facts.append(&mut EARLIER.lock().unwrap_or_else(PoisonError::into_inner));
    facts.push(("variables".to_owned(), variables(std::env::vars())));
    let (began, ahead) = now();
    // (The name of a unit, and what its numbers stand for.)
    let list = |unit: &str, names: &[&str]| (unit.to_owned(), names.iter().map(|&name| name.to_owned()).collect());
    let lists = vec![list("held", &render::slow::NAMES), list("view", &trees::VIEWS), list("detail", &trees::DETAILS), list("shadow", &shadows::SIZES), list("texture", &textures::STATES), list("answer", &targets::ANSWERS), list("begins", &targets::BEGINS), list("maker", &targets::MAKERS), list("why", &sharing::WHY), list("group", &buffers::GROUPS), list("use", &buffers::USES), list("role", &threads::ROLES), list("standing", &all_programs::STANDINGS), list("program", &all_programs::PROGRAMS), list("source", &shaders::SOURCES), list("slowed", &heat::SLOWED), list("thing", &world::THINGS), list("lost", &picture::LOST), list("generates", &picture::GENERATES), list("became", &things::BECAME), list("mirrored", &things::MIRRORED), list("work", &burst::WORKS), list("part", &inside::PARTS)];
    let mut before = Before::default();
    let start = Start { options, folder: data.join("journal"), began, ahead, facts, lists, sample: Box::new(move || sample(&mut before)) };
    match tequila_journal::start(start) {
        Ok(path) => {
            tracing::info!("journal: {}", path.display());
            mark::begins(&path);
            kept::begins();
        }
        Err(why) => tracing::warn!("journal: there is none: {why}"),
    }
}

/// What the launcher and the player ask of Tequila by variables.
fn variables(all: impl Iterator<Item = (String, String)>) -> String {
    let mut all: Vec<_> = all.filter(|(name, _)| ["LARP_", "TEQUILA_"].iter().any(|ours| name.starts_with(ours))).map(|(name, value)| format!("{name}={value}")).collect();
    all.sort_unstable();
    all.join(", ")
}

/// Milliseconds since 1970, and how many minutes local time is ahead of that clock.
fn now() -> (u64, i64) {
    use windows_sys::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
    // SAFETY: plain questions, with room for the answers.
    let [there, here] = unsafe {
        let (mut there, mut here) = (std::mem::zeroed(), std::mem::zeroed());
        GetSystemTime(&mut there);
        GetLocalTime(&mut here);
        [there, here]
    };
    let minutes = |t: &windows_sys::Win32::Foundation::SYSTEMTIME| i64::from(t.wDay) * 1440 + i64::from(t.wHour) * 60 + i64::from(t.wMinute);
    let began = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |gone| gone.as_millis() as u64);
    (began, ahead(minutes(&here) - minutes(&there)))
}

/// The difference of two days of the month with their times in minutes: where a month ends it is weeks, and only the time of day counts. To a quarter of
/// an hour, for the two clocks were not asked at once.
fn ahead(difference: i64) -> i64 {
    let day = difference.rem_euclid(1440);
    let near = if day > 840 { day - 1440 } else { day };
    (near as f64 / 15.0).round() as i64 * 15
}

/// What the last look left for the next one.
#[derive(Default)]
struct Before {
    always: always::Before,
    textures: textures::Before,
    targets: targets::Before,
    load: crate::panels::load::Load,
    parts: card::Parts,
    heat: heat::Before,
    tests: u64,
}

/// How everything stands now. On the journal's own thread.
fn sample(before: &mut Before) {
    always::sample(&mut before.always);
    picture::sample();
    vram::sample(&mut before.targets);
    let (processor, memory, busy) = if card::asks() || processor::asks() || ram::asks() { crate::panels::load::of_this_moment(&mut before.load) } else { (None, None, None) };
    card::sample(busy);
    card::parts(&mut before.parts);
    card::stretches(&mut before.parts);
    heat::sample(&mut before.heat);
    processor::sample(processor);
    ram::sample(memory);
    ssd::sample();
    shaders::sample();
    world::sample();
    sight::sample();
    trees::sample();
    objects::sample();
    things::sample(&mut before.tests);
    shadows::sample();
    textures::sample(&mut before.textures);
    inside::sample();
}

/// A frame of the engine's own is over.
#[inline]
pub(crate) fn frame() {
    if tequila_journal::is_on() {
        let began = Instant::now();
        always::frame();
        sight::frame();
        things::frame();
        targets::frame();
        near::frame();
        burst::frame();
        lab::frame();
        watch::frame();
        take::frame();
        stages::frame();
        tequila_journal::frame(render::frames::now(), began);
    } else if tequila_journal::was_on() {
        burst::nobody_asks();
        lab::nobody_asks();
        kept::nobody_asks();
        take::nobody_asks();
        stages::nobody_asks();
        render::lives::nobody_asks();
    }
}

/// Listens where the engine itself has to be asked, and only what the level needs. After [`begins`].
///
/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
pub(crate) unsafe fn listens(base: usize) {
    // SAFETY: the caller's.
    unsafe {
        world::install(base);
        objects::install(base);
        things::install(base);
        cars::install(base);
        shadows::install(base);
        textures::install(base);
    }
    threads::install(base);
    births::install(base);
    drive::install();
}

/// The same moment, while the engine's thread can still have the card do something for the journal.
///
/// # Safety
/// As [`render::recorder::Recorder::begin`].
#[inline]
pub(crate) unsafe fn frame_records(rec: &mut render::recorder::Recorder) {
    if tequila_journal::is_on() {
        // SAFETY: the caller's.
        unsafe {
            if !render::lists::written_down() {
                bytes::frame(rec);
            }
            render::lists::frame(rec);
        }
    }
}

/// The engine has made a buffer there, for what its bind bits say, or makes its object anew: then the one before is [`buffer_gone`].
#[inline]
pub(crate) fn buffer_made(object: usize, at: u64, bytes: u64, what: u64) {
    if tequila_journal::is_on() {
        births::made(object, at, bytes, what);
    }
}

#[inline]
pub(crate) fn buffer_gone(object: usize, bytes: u64) {
    if tequila_journal::is_on() {
        births::gone(object, bytes);
    }
}

/// The engine has made an object for a texture the card writes.
#[inline]
pub(crate) fn texture_made(object: usize, address: u64) {
    if tequila_journal::is_on() {
        births::texture(object, address);
    }
}

/// The engine gives the card work for a program: in so many pieces, or as many as are written at a title address.
///
/// # Safety
/// `rec` is at that dispatch, as its context says now, on the thread that records it. Its arguments are set: before that its tables are those of the
/// dispatch before.
#[inline]
pub(crate) unsafe fn dispatched(rec: &mut render::recorder::Recorder, pipe: render::engine::Pipe, program: Option<u64>, pieces: u32, at: Option<u64>) {
    if tequila_journal::wants::<tequila_journal::kinds::TreeChange>()
        && program.is_some_and(trees::chooses)
    {
        let _inside = Inside::of(Part::Trees);
        // SAFETY: the caller's.
        unsafe { trees::given(rec, pipe, pieces, at) };
    }
}

/// Whether each draw is written down now, and each dispatch.
#[inline]
pub(crate) fn bursts() -> bool {
    burst::on()
}

/// Whether everything around the camera is told of now ([`near`]).
#[inline]
pub(crate) fn tells_all() -> bool {
    near::on()
}

pub(crate) use near::scanned as near_rays;

/// Whether each draw is to have the card for itself now, and each dispatch ([`lab`]).
#[inline]
pub(crate) fn lab() -> bool {
    lab::on() || watch::on()
}

/// Whether each draw is kept in memory for a mark that may come ([`kept`]).
#[inline]
pub(crate) fn keeps() -> bool {
    kept::before()
}

/// Whether a frame that is written down keeps its pictures at full size.
pub(crate) fn keeps_whole() -> bool {
    tequila_journal::wants::<tequila_journal::kinds::DrawAlone>()
}

pub(crate) use burst::Mix;
pub(crate) use lab::prepare as lab_prepare;

/// The next thing this thread records into `list` is a draw or a dispatch, while [`lab`].
#[cold]
pub(crate) fn lab_before(list: &windows::Win32::Graphics::Direct3D12::ID3D12GraphicsCommandList7) {
    if watch::on() { watch::before(list) } else { lab::before(list) }
}

/// A draw or a dispatch of the [`lab`] is recorded. As [`given_to_card`].
#[cold]
pub(crate) fn lab_after(list: &windows::Win32::Graphics::Direct3D12::ID3D12GraphicsCommandList7, of: &Given, forms: impl FnOnce() -> String, into: Option<(u64, impl FnOnce() -> String)>) {
    let what = || {
        let (program, into) = burst::numbers(of, || programs(of, forms()), into);
        lab::Drawn::new(of.list as u64, of.work, program, into)
    };
    if watch::on() { watch::after(list, what) } else { lab::after(list, what) }
}

/// Whether the card's times are wanted list by list.
#[inline]
pub(crate) fn wants_stretches() -> bool {
    burst::card()
}

pub(crate) use burst::Given;

/// A draw or a dispatch, while [`bursts`]. `forms`: in which form its programs are, if not in the usual one; `into`: what tells its targets apart, and what they are.
/// Its number, for [`had_bound`].
#[cold]
pub(crate) fn given_to_card(of: &Given, forms: impl FnOnce() -> String, into: Option<(u64, impl FnOnce() -> String)>) -> u32 {
    let _inside = Inside::of(Part::Burst);
    let numbers = burst::given(of, || programs(of, forms()), into);
    kept::of_burst(of, numbers)
}

/// All that such a draw had bound: `each` puts it into the list.
#[cold]
pub(crate) fn had_bound(each: impl FnOnce(&mut Vec<tequila_journal::raw::Bound>)) {
    thread_local! { static ALL: std::cell::RefCell<Vec<tequila_journal::raw::Bound>> = const { std::cell::RefCell::new(Vec::new()) } }
    let _inside = Inside::of(Part::Burst);
    ALL.with_borrow_mut(|all| {
        all.clear();
        each(all);
        kept::bound(all);
    });
}

/// A draw or a dispatch, while [`keeps`]. `mix`: of its programs and what tells its targets apart; the rest as in [`given_to_card`].
#[inline]
pub(crate) fn kept(of: &Given, mix: u64, forms: impl FnOnce() -> String, into: impl FnOnce() -> Option<(u64, String)>) {
    /// One of so many is timed.
    const TIMED: u32 = 64;
    thread_local! { static TURN: std::cell::Cell<u32> = const { std::cell::Cell::new(0) } }
    let turn = TURN.get().wrapping_add(1);
    TURN.set(turn);
    let began = (turn % TIMED == 0).then(Instant::now);
    let numbers = burst::quickly(mix, || burst::numbers(of, || programs(of, forms()), into().map(|(key, name)| (key, || name))));
    kept::drawn(of, numbers);
    if let Some(began) = began {
        inside::one_of(Part::Before, TIMED.into(), began.elapsed());
    }
}

/// Its programs, with their names and what is unusual about their form.
fn programs(of: &Given, forms: String) -> String {
    let [compute, mesh, vertex, pixel] = of.programs;
    let numbers = [("cs", compute), ("ms", mesh), ("vs", vertex), ("ps", pixel)];
    let said: Vec<_> = numbers.iter().filter_map(|(stage, program)| Some(format!("{stage}={:016x}", (*program)?))).collect();
    let named = with_names(said.join(" "), of.programs.into_iter().flatten());
    if forms.is_empty() { named } else { format!("{named} {forms}") }
}

/// The engine makes a pipeline with this program, whose container that is.
#[inline]
pub(crate) fn program_met(program: u64, container: &[u8]) {
    names::met(program, container);
}

/// `said`, and behind it what the game calls those of these programs that have a name.
pub(crate) fn with_names(said: String, programs: impl IntoIterator<Item = u64>) -> String {
    names::with_names(said, programs)
}

/// A texture of the game's files gets other levels: whose handle and texture of the card's, its file's path and its place there, how many levels it had, gets
/// and can have.
#[inline]
pub(crate) fn texture_opens(whose: (u64, usize), content: (u32, u32), had: Option<u32>, gets: u32, levels: u32) {
    if tequila_journal::wants::<tequila_journal::kinds::TextureWay>() {
        let _inside = Inside::of(Part::Ways);
        way::opens(whose, content, had, gets, levels);
    }
}

/// Whether it is written down how the textures of the game's files come.
#[inline]
pub(crate) fn follows_textures() -> bool {
    tequila_journal::wants::<tequila_journal::kinds::TextureWay>()
}

/// When the read was begun whose bytes this thread has just handed on.
#[inline]
pub(crate) fn read_began() -> Option<Instant> {
    way::read_began()
}

/// All of one of its reads is there.
#[inline]
pub(crate) fn texture_came(whose: (u64, usize), bytes: u64, pieces: u64, began: Option<Instant>) {
    if tequila_journal::wants::<tequila_journal::kinds::TextureWay>() {
        let _inside = Inside::of(Part::Ways);
        way::came(whose, bytes, pieces, began);
    }
}

/// Another texture of the card's has the same already, and is shown in its place.
#[inline]
pub(crate) fn texture_is(whose: (u64, usize), other: usize) {
    if tequila_journal::wants::<tequila_journal::kinds::TextureWay>() {
        let _inside = Inside::of(Part::Ways);
        way::is(whose, other);
    }
}

/// It is shown from now on, or came to nothing.
#[inline]
pub(crate) fn texture_arrives(whose: (u64, usize), ok: bool) {
    if tequila_journal::wants::<tequila_journal::kinds::TextureWay>() {
        let _inside = Inside::of(Part::Ways);
        way::arrives(whose, ok);
    }
}

pub(crate) use ssd::readers;

/// So many reads wait for a thread from now on.
#[inline]
pub(crate) fn reads_wait(reads: usize) {
    if tequila_journal::is_on() {
        ssd::waits(reads);
    }
}

/// One of them has a thread, which is at it as long as this lives.
#[inline]
pub(crate) fn reader_at_work() -> Option<impl Drop> {
    tequila_journal::is_on().then(ssd::at_work)
}

/// What time it is, if there is a journal: without one the clock is not asked.
#[inline]
pub(crate) fn moment() -> Option<Instant> {
    tequila_journal::is_on().then(Instant::now)
}

/// Whether there is a journal.
#[inline]
pub(crate) fn is_on() -> bool {
    tequila_journal::is_on()
}

/// The window shows another frame of the engine's own, `number` by its count, that took so long. `usual`: if that is long, what is usual. `held`: for each
/// of [`render::slow::NAMES`] the longest wait, for how long there was any, and how many.
#[inline]
pub(crate) fn shown(number: u64, took: Duration, usual: Option<Duration>, held: impl FnMut(usize) -> (Duration, Duration, u64)) {
    if tequila_journal::is_on() {
        always::shown(number, took, usual, held);
    }
}

pub(crate) use mark::{is_key as is_mark_key, pressed as marked};
pub(crate) use ssd::Read;

/// Something was read for the game from its files.
#[inline]
pub(crate) fn read(of: &Read) {
    if tequila_journal::is_on() {
        ssd::read(of);
    }
}

/// The read the calling thread is at was at the SSD from then until now.
#[inline]
pub(crate) fn disk(began: Instant) {
    if tequila_journal::is_on() {
        ssd::disk(began.elapsed());
    }
}

/// The game begins the thread `id`, with the function at that address.
pub(crate) fn thread_begins(id: u32, at: usize) {
    if tequila_journal::is_on() {
        threads::begins(id, at);
    }
}

/// A draw waited so long for a program of the card's. `from_disk`: it was there (none: it cannot be made); `at_work`: percent of the time its thread worked.
pub(crate) fn program_waited(name: &impl std::fmt::Display, from_disk: Option<bool>, took: Duration, at_work: f64) {
    if tequila_journal::is_on() {
        shaders::waited(&name.to_string(), from_disk.map_or(2, |there| usize::from(!there)), took, at_work);
    }
}

/// Tequila gives back the texture of the engine's object, though the engine still has that.
pub(crate) fn given_back(object: usize) {
    targets::given_back(object);
}

/// Tequila has made the texture `id` for that object, in that time. Whether it had given the one before back.
pub(crate) fn made(object: usize, id: u32, bytes: u64, took: Duration) -> bool {
    if !tequila_journal::is_on() {
        return false;
    }
    let again = targets::made(object, id, bytes, took);
    births::is(object, id, bytes, took, again);
    again
}

/// The recorder leaves work out that the engine asked for, and writes this line of it.
#[inline]
pub(crate) fn left_out(call: &str) {
    if tequila_journal::is_on() {
        picture::left_out(call);
    }
}

/// The upscaler makes a picture of `frame`; the one before was of `last`. `asked`: the engine wants it to begin anew. A number beside it was bad.
#[inline]
pub(crate) fn upscaled(frame: u64, last: Option<u64>, asked: bool, bad_number: bool) {
    if tequila_journal::is_on() {
        picture::upscaled(frame, last, asked, bad_number);
    }
}

/// Ray Reconstruction made a picture.
#[inline]
pub(crate) fn by_rays() {
    if tequila_journal::is_on() {
        picture::by_rays();
    }
}

/// Ray Reconstruction does without something it wants, or leaves a picture to the upscaler.
pub(crate) fn without_rays(why: &str) {
    if tequila_journal::is_on() {
        picture::without_rays(why);
    }
}

/// So many generated pictures are asked for to a frame, and so many are made or why none. `elsewhere`: a library makes and shows them itself.
pub(crate) fn generates(asked: u32, made: &Result<u32, String>, elsewhere: bool) {
    if tequila_journal::is_on() {
        picture::generates(asked, made, elsewhere);
    }
}

/// The window is given so many of the engine's own pictures, and generated ones.
#[inline]
pub(crate) fn given(own: u32, generated: u32) {
    if tequila_journal::is_on() {
        picture::shown(own, generated);
    }
}

/// A frame gets no generated pictures though they are made: 0: nothing to make them from, 1: just after a cut, 2: it went wrong.
pub(crate) fn none_generated(why: usize) {
    if tequila_journal::is_on() {
        picture::none_for_this(why);
    }
}

/// The engine's size test for the ray-traced scene begins (`after`: is over) for some things, each of which `each` tells: its sort, the thing itself if
/// that is known, and whether the scene does without it.
#[inline]
pub(crate) fn scanned(after: bool, each: impl FnOnce(&mut dyn FnMut(u32, usize, bool))) {
    if tequila_journal::wants::<tequila_journal::kinds::InReflections>() {
        things::scanned(after, each);
    }
}

/// The player has set something.
pub(crate) fn changed(key: &str, to: &str) {
    if tequila_journal::is_on() {
        tequila_journal::fact(key, to);
    }
}

/// The game ends.
pub(crate) fn ends() {
    tequila_journal::ends(PATIENCE);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_time_is_some_quarters_of_an_hour_from_the_worlds() {
        assert_eq!([0, 59, 61, -300, 345, 840].map(ahead), [0, 60, 60, -300, 345, 840]);
        // The first of a month here, the 31st or the 28th there, and the other way.
        assert_eq!([(1 - 31) * 1440 + 60, (1 - 28) * 1440 + 60, 30 * 1440 - 300].map(ahead), [60, 60, -300]);
        let (began, ahead) = now();
        assert!(began > 1_700_000_000_000 && (-720..=840).contains(&ahead));
    }

    #[test]
    fn only_our_variables_are_told() {
        let all = [("PATH", "x"), ("TEQUILA_JOURNAL", "1"), ("LARP_VSYNC", "1"), ("USERNAME", "me")].map(|(a, b)| (a.to_owned(), b.to_owned()));
        assert_eq!(variables(all.into_iter()), "LARP_VSYNC=1, TEQUILA_JOURNAL=1");
    }
}
