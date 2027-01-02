//! Buffers the engine changes without a word (`LARP_PC_BUFFER_UNSAID=1`, off by default).
//!
//! The card's copy of a buffer is made when the buffer is made, and again at each unlock ([`super::buffers`]). On the console the card reads the
//! processor's memory itself, so code of the engine's that keeps a pointer and writes through it, with no lock, works there and leaves old bytes on
//! the card here. This looks for such writes: it keeps a sum of each small buffer's bytes as they were last sent, compares some of them at each
//! frame's end, names a buffer that differs and who made it, and sends its bytes. It is for finding the place in the engine, not for playing.

use std::collections::{BTreeMap, HashMap};
use std::hash::Hasher;
use std::ops::Bound::{Excluded, Unbounded};
use std::sync::{Mutex, MutexGuard};

use super::files;

/// Larger buffers are not looked at: what the engine draws lines and signs with is small.
const LARGEST: u64 = 256 << 10;
/// How much is looked at in one frame.
const A_FRAME: u64 = 8 << 20;
/// How many makers are named in the log, and how often each.
const MAKERS: usize = 200;
const EACH: u64 = 3;

struct Kept {
    address: u64,
    len: u64,
    bind: u16,
    flags: u16,
    sum: u64,
    makers: Vec<usize>,
}

#[derive(Default)]
struct Books {
    kept: BTreeMap<usize, Kept>,
    /// The object looked at last.
    last: usize,
    told: HashMap<Vec<usize>, u64>,
    bytes: Vec<u8>,
}

#[derive(Default)]
pub(super) struct Unsaid(Mutex<Books>);

fn sum(bytes: &[u8]) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    h.write(bytes);
    h.finish()
}

impl Unsaid {
    pub(super) fn configured() -> Option<Unsaid> {
        super::screen::on("LARP_PC_BUFFER_UNSAID").then(|| {
            tracing::warn!("PC renderer: looking for buffers that are written without a lock (LARP_PC_BUFFER_UNSAID). This costs time in every frame");
            Unsaid::default()
        })
    }

    fn books(&self) -> MutexGuard<'_, Books> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The card was sent the whole of a buffer as it lies in the processor's memory. `makers`: who made it, if it is new.
    pub(super) fn sent(&self, object: usize, address: u64, len: u64, [bind, flags]: [u16; 2], makers: Vec<usize>) {
        if len == 0 || len > LARGEST {
            return;
        }
        let mut b = self.books();
        let mut bytes = std::mem::take(&mut b.bytes);
        bytes.resize(len as usize, 0);
        if files::copied(address, &mut bytes) {
            b.kept.insert(object, Kept { address, len, bind, flags, sum: sum(&bytes), makers });
        }
        b.bytes = bytes;
    }

    /// Somebody is about to send or to release it. Returns who made it. (After this returns, [`Self::frame`] does not touch its bytes.)
    pub(super) fn forget(&self, object: usize) -> Option<Vec<usize>> {
        self.books().kept.remove(&object).map(|k| k.makers)
    }

    /// Somebody is about to send these bytes by their address, and not as a buffer (`larp_refresh`, which mods call): that is no write without a
    /// word. Before the bytes are read, so that a later write still shows. (What else changed in the same buffer until now is not told of.)
    pub(super) fn refreshed(&self, address: u64, len: u64) {
        let mut b = self.books();
        let Books { kept, bytes, .. } = &mut *b;
        for k in kept.values_mut().filter(|k| k.address < address.saturating_add(len) && address < k.address + k.len) {
            bytes.resize(k.len as usize, 0);
            if files::copied(k.address, bytes) {
                k.sum = sum(bytes);
            }
        }
    }

    /// Looks at the next ones in turn. `send` takes an address and the bytes the card is to have there. Under the lock: until it is done the
    /// buffer cannot be released, nor an unlock's newer bytes be overtaken by these.
    pub(super) fn frame(&self, mut send: impl FnMut(u64, &[u8])) -> u64 {
        let mut b = self.books();
        let Books { kept, last, told, bytes } = &mut *b;
        let (mut left, mut found) = (A_FRAME, 0);
        for _ in 0..kept.len() {
            let next = kept.range((Excluded(*last), Unbounded)).next().or_else(|| kept.iter().next()).map(|(&o, _)| o);
            let Some(object) = next else { break };
            *last = object;
            let Some(k) = kept.get_mut(&object) else { break };
            bytes.resize(k.len as usize, 0);
            if files::copied(k.address, bytes) {
                let now = sum(bytes);
                if now != k.sum {
                    k.sum = now;
                    found += 1;
                    send(k.address, bytes);
                    if told.len() < MAKERS || told.contains_key(&k.makers) {
                        let n = told.entry(k.makers.clone()).or_default();
                        *n += 1;
                        if *n <= EACH {
                            tracing::warn!(
                                "PC renderer: a buffer changed without an unlock: object {object:#x}, {} bytes at {:#x}, bind {:#x}, flags {:#x}, made by {:x?} (time {n} for this maker)",
                                k.len, k.address, k.bind, k.flags, k.makers
                            );
                        }
                    }
                }
            }
            left = left.saturating_sub(k.len);
            if left == 0 {
                break;
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_write_nobody_told_of_is_found_once_and_a_told_one_is_not() {
        let u = Unsaid::default();
        let mut data = vec![1u8; 256];
        let at = data.as_mut_ptr() as u64;
        let look = || {
            let mut sent = Vec::new();
            let n = u.frame(|a, b| sent.push((a, b.to_vec())));
            (n, sent)
        };
        u.sent(1, at, 256, [1, 0], vec![0x10]);
        assert_eq!(look(), (0, vec![]));
        // SAFETY: the vector's own bytes.
        unsafe { (at as *mut u8).add(7).write_volatile(9) };
        let (n, sent) = look();
        assert_eq!((n, sent[0].0, sent[0].1[7]), (1, at, 9));
        assert_eq!(look().0, 0);
        // An unlock: taken out, sent, and noted again with the same maker.
        unsafe { (at as *mut u8).write_volatile(5) };
        let makers = u.forget(1).unwrap();
        assert_eq!(makers, [0x10]);
        u.sent(1, at, 256, [1, 0], makers);
        assert_eq!(look().0, 0);
        // Sent by its address, by who changed a part of it. What lies beside it is not meant.
        unsafe { (at as *mut u8).add(200).write_volatile(3) };
        u.refreshed(at + 256, 16);
        u.refreshed(at - 16, 16);
        assert_eq!(look().0, 1);
        unsafe { (at as *mut u8).add(200).write_volatile(4) };
        u.refreshed(at + 200, 1);
        assert_eq!(look().0, 0);
        // Released: never read again.
        unsafe { (at as *mut u8).write_volatile(6) };
        u.forget(1);
        assert_eq!(look().0, 0);
        drop(data);
    }

    #[test]
    fn every_buffer_gets_its_turn_and_large_ones_are_left_out() {
        let u = Unsaid::default();
        let data: Vec<Vec<u8>> = (0..40).map(|_| vec![0u8; LARGEST as usize]).collect();
        for (i, d) in data.iter().enumerate() {
            u.sent(i + 1, d.as_ptr() as u64, LARGEST, [2, 0], vec![]);
        }
        u.sent(99, data[0].as_ptr() as u64, LARGEST + 1, [2, 0], vec![]);
        assert_eq!(u.books().kept.len(), 40);
        // SAFETY: the vectors' own bytes.
        data.iter().for_each(|d| unsafe { d.as_ptr().cast_mut().write_volatile(1) });
        // 32 of them are 8 MiB.
        assert_eq!([u.frame(|_, _| {}), u.frame(|_, _| {}), u.frame(|_, _| {})], [32, 8, 0]);
    }
}
