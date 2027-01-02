//! What starts the upscaler's history anew without the engine's asking, for the log: a step of more than one frame between two pictures, and a
//! number beside a picture that had to be replaced. A film steps over many frames, and that is right. A few frames, or a step back, in play mean
//! that lists are recorded beside each other and the frame's number is not that of the picture: the history is then lost for nothing.
use std::sync::Mutex;
use std::thread::ThreadId;

use super::dlss_inputs::Numbers;

/// So many of each kind are told one by one, then every so many.
const FIRST: u64 = 8;
const THEN: u64 = 256;
/// A step up to this is none of a film's.
const SHORT: u64 = 8;
/// After so many pictures the log has the sums, whatever they are, and then every so many.
const SUMS_AT: u64 = 600;
const SUMS_EVERY: u64 = 18_000;

/// A picture as the engine asked for it.
pub(super) struct Picture {
    pub(super) context: usize,
    pub(super) frame: u64,
    /// The frame of the picture before it in this context.
    pub(super) last: Option<u64>,
    /// The engine itself wants the history anew.
    pub(super) asked: bool,
    pub(super) supplied: Numbers,
    pub(super) sound: Numbers,
}

struct Resets {
    pictures: u64,
    /// Steps back, short ones and long ones; pictures with a number replaced.
    back: u64,
    short: u64,
    long: u64,
    numbers: u64,
    /// Pictures of the same frame as the one before (that keeps the history), and those another thread recorded than the one before.
    same: u64,
    threads: u64,
    thread: Option<ThreadId>,
}

static RESETS: Mutex<Resets> = Mutex::new(Resets { pictures: 0, back: 0, short: 0, long: 0, numbers: 0, same: 0, threads: 0, thread: None });

fn told(count: &mut u64) -> bool {
    *count += 1;
    *count <= FIRST || count.is_multiple_of(THEN)
}

/// The numbers that were replaced, as the engine gave them.
fn replaced(supplied: &Numbers, sound: &Numbers) -> String {
    let all = |n: &Numbers| [n.jitter[0], n.jitter[1], n.vectors_scale[0], n.vectors_scale[1], n.milliseconds, n.before_exposure];
    let names = ["jitter x", "jitter y", "vectors' scale x", "vectors' scale y", "milliseconds", "exposure before"];
    let bad = names.iter().zip(all(supplied)).zip(all(sound)).filter(|((_, was), is)| was != is);
    let text = |((name, was), is): ((&&str, f32), f32)| format!("{name} {was:e} ({}) -> {is}", if was.is_finite() { "out of range" } else { "not finite" });
    bad.map(text).collect::<Vec<_>>().join(", ")
}

impl Resets {
    /// What the log has to say of this picture; `true`: nothing in play should do that.
    fn picture(&mut self, p: &Picture, thread: ThreadId) -> Vec<(bool, String)> {
        let mut lines = Vec::new();
        self.pictures += 1;
        let before = self.thread.replace(thread);
        let moved = before.is_some_and(|t| t != thread);
        self.threads += u64::from(moved);
        let place = format!("context {:#x}, {thread:?} (the picture before: {before:?}), the engine's own reset: {}", p.context, p.asked);
        if let Some(last) = p.last {
            let step = i128::from(p.frame) - i128::from(last);
            self.same += u64::from(step == 0);
            if step.unsigned_abs() > 1 {
                let (count, kind) = if step < 0 {
                    (&mut self.back, "back")
                } else if step <= i128::from(SHORT) {
                    (&mut self.short, "short")
                } else {
                    (&mut self.long, "long")
                };
                if told(count) {
                    lines.push((kind != "long", format!("frame gap ({kind}, number {count}): frame {last} -> {} (step {step}), {place}", p.frame)));
                }
            }
        }
        if p.supplied != p.sound && told(&mut self.numbers) {
            lines.push((true, format!("bad number (number {}): {}, frame {}, {place}", self.numbers, replaced(&p.supplied, &p.sound), p.frame)));
        }
        if self.pictures == SUMS_AT || self.pictures.is_multiple_of(SUMS_EVERY) {
            let Resets { pictures, back, short, long, numbers, same, threads, .. } = self;
            let sums = format!("{pictures} pictures: frame gaps back {back}, short {short}, long {long}; bad numbers {numbers}; same frame twice {same}; another thread {threads}");
            lines.push((false, sums));
        }
        lines
    }
}

pub(super) fn watch(p: &Picture) {
    crate::journal::upscaled(p.frame, p.last, p.asked, p.supplied != p.sound);
    let lines = RESETS.lock().unwrap_or_else(|e| e.into_inner()).picture(p, std::thread::current().id());
    for (odd, line) in lines {
        if odd {
            tracing::warn!("DLSS history reset: {line}");
        } else {
            tracing::info!("DLSS history reset: {line}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: Numbers = Numbers { jitter: [0.25, -0.25], vectors_scale: [1.0; 2], milliseconds: 16.0, before_exposure: 1.0 };

    fn none() -> Resets {
        Resets { pictures: 0, back: 0, short: 0, long: 0, numbers: 0, same: 0, threads: 0, thread: None }
    }

    fn at(frame: u64, last: Option<u64>, supplied: Numbers) -> Picture {
        Picture { context: 0x10, frame, last, asked: false, supplied, sound: supplied.sound() }
    }

    #[test]
    fn dlss_resets_say_which_step_it_was_and_do_not_fill_the_log() {
        let (mut r, thread) = (none(), std::thread::current().id());
        assert!(r.picture(&at(5, None, GOOD), thread).is_empty());
        assert!(r.picture(&at(6, Some(5), GOOD), thread).is_empty() && r.picture(&at(6, Some(6), GOOD), thread).is_empty());
        let one = |r: &mut Resets, frame, last| r.picture(&at(frame, Some(last), GOOD), thread).pop().unwrap();
        let (odd, line) = one(&mut r, 8, 6);
        assert!(odd && line.contains("(short, number 1): frame 6 -> 8 (step 2)"), "{line}");
        let (odd, line) = one(&mut r, 5, 8);
        assert!(odd && line.contains("(back, number 1): frame 8 -> 5 (step -3)"), "{line}");
        let (odd, line) = one(&mut r, 1200, 5);
        assert!(!odd && line.contains("(long, number 1)"), "{line}");
        let lines = (0..512 - 1).filter(|_| r.picture(&at(8, Some(6), GOOD), thread).iter().any(|(odd, _)| *odd)).count();
        assert_eq!((r.short, lines), (512, 7 + 2));
        assert_eq!((r.back, r.long, r.same, r.numbers, r.threads), (1, 1, 1, 0, 0));
    }

    #[test]
    fn dlss_resets_name_the_number_and_the_thread() {
        let (mut r, thread) = (none(), std::thread::current().id());
        let bad = Numbers { jitter: [f32::NAN, 0.0], before_exposure: 0.0, ..GOOD };
        let line = r.picture(&at(1, None, bad), thread).pop().unwrap().1;
        assert!(line.contains("jitter x NaN (not finite) -> 0") && line.contains("exposure before 0e0 (out of range) -> 1"), "{line}");
        assert!(!line.contains("jitter y") && !line.contains("milliseconds"), "{line}");
        let other = std::thread::spawn(|| std::thread::current().id()).join().unwrap();
        assert!(r.picture(&at(2, Some(1), GOOD), other).is_empty());
        assert_eq!(r.threads, 1);
        // The sums come whatever happened.
        let sums = (2..SUMS_AT).filter_map(|n| r.picture(&at(n + 1, Some(n), GOOD), other).pop()).collect::<Vec<_>>();
        assert!(matches!(&sums[..], [(false, line)] if line.starts_with("600 pictures: ") && line.contains("bad numbers 1;")), "{sums:?}");
    }
}
