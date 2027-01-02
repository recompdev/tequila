//! Asks threads where they stand, on threads of its own.
//!
//! One that waits for the SSD inside Windows can only be stopped when the SSD has answered, and whoever asks it waits as long. When the SSD finishes
//! nothing for half a second, that is just the time somebody wants to look on. So here only a helper waits: the others ask the rest, and who wanted to
//! know goes on without the answer and gets it later.
use std::collections::HashSet;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// A thread's number, how often it had been given a processor when somebody wanted to know, and where it stood (nothing: nobody can say).
pub(super) type Answer = (u32, u32, Vec<u64>);

pub(super) struct Stacks<T> {
    to: Sender<(u32, u32, T)>,
    from: Receiver<Answer>,
    /// Those whose answers are still to come.
    open: HashSet<u32>,
    /// The numbers of the helpers. They must not be asked themselves: two that stop each other would stand for ever.
    pub(super) own: Vec<u32>,
}

impl<T: Send + 'static> Stacks<T> {
    /// `ask`: where a thread is. It is only called on the `helpers` new threads, each of which `begins` prepares.
    pub(super) fn new(helpers: usize, begins: fn(), ask: impl Fn(&T) -> Vec<u64> + Clone + Send + 'static) -> std::io::Result<Self> {
        let (to, asked) = channel::<(u32, u32, T)>();
        let asked = Arc::new(Mutex::new(asked));
        let (answers, from) = channel();
        let (says, numbers) = channel();
        for _ in 0..helpers {
            let (asked, answers, says, ask) = (asked.clone(), answers.clone(), says.clone(), ask.clone());
            std::thread::Builder::new().name("pc-journal-stacks".into()).spawn(move || {
                begins();
                // SAFETY: a plain query.
                let _ = says.send(unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() });
                drop(says);
                loop {
                    // (Whoever waits for a question holds the lock, and the next one waits for that.)
                    let next = asked.lock().unwrap_or_else(PoisonError::into_inner).recv();
                    let Ok((id, switches, thread)) = next else { return };
                    if answers.send((id, switches, ask(&thread))).is_err() {
                        return;
                    }
                }
            })?;
        }
        drop(says);
        Ok(Self { to, from, open: HashSet::new(), own: numbers.iter().collect() })
    }

    /// Asks these, in this order, but for those that have not answered the question before.
    pub(super) fn ask(&mut self, all: impl IntoIterator<Item = (u32, u32, T)>) {
        for (id, switches, thread) in all {
            if self.open.insert(id) && self.to.send((id, switches, thread)).is_err() {
                self.open.remove(&id);
            }
        }
    }

    /// The answers that are there, or come within that time.
    pub(super) fn answers(&mut self, patience: Duration) -> Vec<Answer> {
        let (began, mut all) = (Instant::now(), Vec::new());
        while !self.open.is_empty() {
            let Ok(one) = self.from.recv_timeout(patience.saturating_sub(began.elapsed())) else { break };
            self.open.remove(&one.0);
            all.push(one);
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Helpers for things that are numbers; "2" does not answer until it is let go.
    fn helpers(n: usize) -> (Stacks<u64>, Sender<()>) {
        let (lets_go, stands) = channel::<()>();
        let stands = Arc::new(Mutex::new(stands));
        let ask = move |thing: &u64| {
            if *thing == 2 {
                let _ = stands.lock().unwrap().recv();
            }
            vec![*thing]
        };
        (Stacks::new(n, || (), ask).unwrap(), lets_go)
    }

    #[test]
    fn who_asks_goes_on_when_a_thread_does_not_answer() {
        let (mut stacks, lets_go) = helpers(1);
        stacks.ask([(1, 7, 1), (2, 8, 2), (3, 9, 3)]);
        let began = Instant::now();
        assert_eq!(stacks.answers(Duration::from_millis(300)), [(1, 7, vec![1])]);
        assert!(began.elapsed() < Duration::from_secs(5));
        // Nobody is asked twice.
        stacks.ask([(3, 10, 3)]);
        lets_go.send(()).unwrap();
        assert_eq!(stacks.answers(Duration::from_secs(20)), [(2, 8, vec![2]), (3, 9, vec![3])]);
        stacks.ask([(4, 1, 4)]);
        assert_eq!(stacks.answers(Duration::from_secs(20)), [(4, 1, vec![4])]);
    }

    #[test]
    fn one_that_does_not_answer_holds_up_one_helper_only() {
        let (mut stacks, lets_go) = helpers(3);
        assert_eq!(stacks.own.iter().collect::<HashSet<_>>().len(), 3);
        stacks.ask([(2, 8, 2)].into_iter().chain((10..60).map(|n| (n, 1, u64::from(n)))));
        let mut all = Vec::new();
        let began = Instant::now();
        while all.len() < 50 && began.elapsed() < Duration::from_secs(20) {
            all.extend(stacks.answers(Duration::from_millis(20)));
        }
        assert!(all.len() == 50 && all.iter().all(|a| a.0 >= 10), "{all:?}");
        lets_go.send(()).unwrap();
        assert_eq!(stacks.answers(Duration::from_secs(20)), [(2, 8, vec![2])]);
    }
}
