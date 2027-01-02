//! Whole frames written down as lists alone, one after the other ([`crate::journal`], level 5): what the contact sheet does for one frame, without its pictures.
//! The sheet goes first. Nothing in [`super::sheet`] or [`super::listing`] knows of these.
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::listing::{self, Listing};
use super::recorder::Recorder;
use super::sheet::Programs;

/// Frames until the card is through with one for certain.
const FRAMES: u32 = 8;

/// Not yet begun.
static ASKED: Mutex<VecDeque<Wanted>> = Mutex::new(VecDeque::new());
/// Not yet in their files.
static OPEN: AtomicU32 = AtomicU32::new(0);
static LISTS: Mutex<Lists> = Mutex::new(Lists { programs: None, now: None, done: Vec::new() });
/// The card's lists in the order they went to its queues, with the queue, while any of ours is open. (The listing keeps one such order, for one frame.)
static RAN: Mutex<Vec<(u64, usize)>> = Mutex::new(Vec::new());
/// A frame is being written down for us.
static NOW: AtomicBool = AtomicBool::new(false);

/// A list somebody wants, until it is written or cannot be had.
struct Wanted(PathBuf);

impl Drop for Wanted {
    fn drop(&mut self) {
        if OPEN.fetch_sub(1, Relaxed) == 1 {
            all(&RAN).clear();
        }
    }
}

struct Lists {
    programs: Option<Programs>,
    now: Option<Wanted>,
    /// Those the card may still be at, and the frames since.
    done: Vec<(u32, Wanted, Listing)>,
}

fn all<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Wants the list of a frame, as `<path>-list.txt`. Several that are asked for at once are of frames in a row.
pub(crate) fn ask(path: &Path) {
    OPEN.fetch_add(1, Relaxed);
    all(&ASKED).push_back(Wanted(path.to_owned()));
}

/// How many are still on their way to their files.
pub(crate) fn open() -> u32 {
    OPEN.load(Relaxed)
}

/// List `list` goes to a queue of the card.
#[inline]
pub(super) fn ran(list: u64, queue: usize) {
    if open() != 0 {
        all(&RAN).push((list, queue));
    }
}

/// A frame ends, and nobody has looked at it yet: ends the list of it, if there is one, and begins the next.
///
/// # Safety
/// As [`Recorder::begin`].
pub(crate) unsafe fn frame(r: &mut Recorder) {
    if open() == 0 {
        return;
    }
    let mut lists = all(&LISTS);
    lists.done.iter_mut().for_each(|l| l.0 += 1);
    for (_, wanted, listing) in lists.done.extract_if(.., |l| l.0 >= FRAMES) {
        let _ = std::thread::Builder::new().name("pc-list".into()).spawn(move || write(wanted, listing));
    }
    let device = r.renderer().device.clone();
    if let Some(wanted) = lists.now.take() {
        NOW.store(false, Relaxed);
        // SAFETY: the caller's.
        unsafe { r.keep_rays() };
        if let Some(listing) = listing::end()
            // SAFETY: the caller's; the listing is kept until the card is through.
            && unsafe { r.aside(&[], |list| listing.resolve(list, &device)) }
        {
            lists.done.push((0, wanted, listing));
        }
    }
    // (A sheet that is asked for begins right after this, and one that has begun ends then.)
    if listing::on() || super::sheet::tap::asked() {
        return;
    }
    let Some(wanted) = all(&ASKED).pop_front() else { return };
    if lists.programs.is_none() {
        lists.programs = Programs::new(&device).inspect_err(|why| tracing::warn!("PC renderer: {why}")).ok();
    }
    let Some(programs) = &lists.programs else { return };
    match listing::begin(&device, programs) {
        Ok(()) => {
            lists.now = Some(wanted);
            NOW.store(true, Relaxed);
        }
        Err(why) => tracing::warn!("PC renderer: no list of the frame: {why}"),
    }
}

/// Whether a frame is being written down for us. Then nobody needs the files that lie beside a sheet's list: the text of all buffers alone takes 2.5 s of a
/// frame, for Windows is asked about each of them.
pub(super) fn ours() -> bool {
    NOW.load(Relaxed)
}

/// Whether a frame is being written down, for us or for a sheet: then nothing of the journal's own may be recorded into it.
pub(crate) fn written_down() -> bool {
    ours() || listing::on()
}

fn write(wanted: Wanted, listing: Listing) {
    let mut name = wanted.0.file_name().unwrap_or_default().to_owned();
    name.push("-list.txt");
    let name = wanted.0.with_file_name(name);
    let done = listing.text().and_then(|text| std::fs::write(&name, in_order(&text, &all(&RAN))).map_err(|e| e.to_string()));
    if let Err(why) = done {
        tracing::warn!("PC renderer: {}: {why}", name.display());
    }
}

/// The text with its first line, the order the lists ran in, as we heard it.
fn in_order(text: &str, ran: &[(u64, usize)]) -> String {
    let lines = text.strip_prefix("RAN ").and_then(|rest| rest.split_once('\n')).map_or(text, |(_, lines)| lines);
    let known: HashSet<u64> = lines.lines().filter_map(|l| l.split(['.', ' ']).next()?.parse().ok()).collect();
    let ran: Vec<String> = ran.iter().filter(|(n, _)| known.contains(n)).map(|(n, q)| format!("{}{n}", if *q == 0 { "" } else { "c" })).collect();
    format!("RAN {}\n{lines}", ran.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_says_in_which_order_its_parts_ran() {
        let ran = [(6, 0), (12, 0), (11, 2), (13, 0)];
        assert_eq!(in_order("RAN 12\n11.0 a\n12.4 b\n12 LEFT tex1: c\n", &ran), "RAN 12 c11\n11.0 a\n12.4 b\n12 LEFT tex1: c\n");
        assert_eq!(in_order("11.0 a\n", &ran), "RAN c11\n11.0 a\n");
        assert_eq!(in_order("", &ran), "RAN \n");
    }
}
