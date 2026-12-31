//! Targets made ahead (`docs/PC_RENDER.md`, "Targets made ahead").
//!
//! The title has some hundred shadow maps for its lamps, in a handful of sizes, and first draws into one when a lamp comes near. The recording thread
//! made the texture for it then, and waited: 0.1 ms as a rule, but up to 87 ms when Windows was busy with the card's memory. So one or two of each
//! description that comes again lie ready here. They are *unused*: nothing was ever recorded with them, so what is handed out is exactly what
//! [`super::committed`] would have made, empty as Windows gives it, and one that is not wanted can go at any time, without a word to the card.
//!
//! That a request takes what lies ready and a thread of its own makes up for it, that the reserve has a limit which follows the card's memory, that it
//! goes when nobody asks, and that a taker never waits for the lock are EngineHook's (`resource/alloc/{reserve,reserve_thread}.rs`,
//! `resource/recycle.rs`, GPL-3.0-or-later), which keeps heaps so. This is written anew: whole textures, and no texture's place is used twice.

use std::borrow::Cow;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT;

use super::super::limit::{self, Pressure};

/// Descriptions that are remembered.
const LINES: usize = 64;
/// Nobody asked for one for so long: it may go for another, and after the longer time it goes in any case.
const OLD: Duration = Duration::from_secs(5);
const GOES: Duration = Duration::from_secs(60);
/// So often the thread looks after what lies ready.
const LOOKS: Duration = Duration::from_millis(250);
/// Requests that wait for the thread. One more is forgotten: it was only a guess.
const WAITING: usize = 16;
/// So many times a taker looks at the lock before it makes its texture itself.
const TRIES: usize = 64;

/// All that a texture is made from. Two that are equal make the same texture.
#[derive(Clone)]
pub(super) struct Recipe {
    pub(super) desc: D3D12_RESOURCE_DESC1,
    /// The layout it begins in: another one with AMD's cards ([`super::Textures::on_one_queue`]).
    pub(super) layout: D3D12_BARRIER_LAYOUT,
    pub(super) casts: Cow<'static, [DXGI_FORMAT]>,
    pub(super) clear: Option<D3D12_CLEAR_VALUE>,
    /// The clear's format and value, to the bit. (Only the part of the union that is meant.)
    cleared: Option<[u32; 5]>,
}

impl PartialEq for Recipe {
    fn eq(&self, other: &Self) -> bool {
        self.desc == other.desc && self.layout == other.layout && self.cleared == other.cleared && self.casts == other.casts
    }
}

impl Recipe {
    pub(super) fn new(desc: D3D12_RESOURCE_DESC1, layout: D3D12_BARRIER_LAYOUT, casts: Cow<'static, [DXGI_FORMAT]>, clear: Option<D3D12_CLEAR_VALUE>) -> Self {
        let cleared = clear.as_ref().map(|value| {
            let [a, b, c, d] = if desc.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL) {
                // SAFETY: a depth texture's clear is made of this part, or of noughts altogether.
                let value = unsafe { value.Anonymous.DepthStencil };
                [value.Depth.to_bits(), value.Stencil.into(), 0, 0]
            } else {
                // SAFETY: any other's is four numbers.
                unsafe { value.Anonymous.Color }.map(f32::to_bits)
            };
            [value.Format.0 as u32, a, b, c, d]
        });
        Self { desc, layout, casts, clear, cleared }
    }

    /// After so many were made there will be more. The lamps' shadow maps come in sets, so one is enough. Of anything else it takes two: what the engine
    /// makes when its settings change is mostly one of a kind.
    fn after(&self) -> u32 {
        let d = &self.desc;
        let lamp = d.Flags.contains(D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL) && d.Width == u64::from(d.Height) && d.Width <= 1024 && d.SampleDesc.Count == 1;
        if lamp { 1 } else { 2 }
    }
}

/// What may lie ready, by the card's memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Limit {
    /// In all.
    bytes: u64,
    /// Of one description, if it is small.
    each: usize,
}

impl Limit {
    /// Two of one description only up to this size.
    const SMALL: u64 = 1 << 20;

    pub(super) fn of(pressure: Pressure, full: bool) -> Self {
        match pressure {
            _ if full => Self { bytes: 0, each: 0 },
            Pressure::Normal => Self { bytes: 24 << 20, each: 2 },
            Pressure::Small => Self { bytes: 6 << 20, each: 1 },
            Pressure::Tight => Self { bytes: 2 << 20, each: 1 },
        }
    }

    fn now() -> Self {
        Self::of(limit::pressure(), limit::copies_full())
    }

    /// How many of `bytes` each may lie ready: none of those that would take more than a third of all there is.
    fn count(self, bytes: u64) -> usize {
        match bytes {
            0 => 0,
            _ if bytes > self.bytes / 3 => 0,
            _ if bytes > Self::SMALL => self.each.min(1),
            _ => self.each,
        }
    }
}

struct Line<R> {
    recipe: Recipe,
    bytes: u64,
    ready: Vec<R>,
    /// How many the engine had made, and when the last.
    seen: u32,
    asked: Instant,
}

impl<R> Line<R> {
    fn held(&self) -> u64 {
        self.bytes * self.ready.len() as u64
    }
}

/// What lies ready, by description, and what was asked for before. Only the thread adds to it or makes room. Whatever leaves it is handed to the caller, so
/// that nothing is given back to the driver under the lock.
struct Shelf<R> {
    lines: Vec<Line<R>>,
}

impl<R> Default for Shelf<R> {
    fn default() -> Self {
        Self { lines: Vec::new() }
    }
}

impl<R> Shelf<R> {
    fn held(&self) -> u64 {
        self.lines.iter().map(Line::held).sum()
    }

    fn take(&mut self, recipe: &Recipe) -> Option<(R, u64)> {
        let line = self.lines.iter_mut().find(|l| !l.ready.is_empty() && l.recipe == *recipe)?;
        line.ready.pop().map(|r| (r, line.bytes))
    }

    /// The engine had one made.
    #[must_use]
    fn ask(&mut self, recipe: &Recipe, bytes: u64, now: Instant) -> Vec<R> {
        if let Some(line) = self.lines.iter_mut().find(|l| l.recipe == *recipe) {
            line.seen = line.seen.saturating_add(1);
            line.asked = now;
            return Vec::new();
        }
        let mut gone = Vec::new();
        if self.lines.len() >= LINES
            && let Some((oldest, _)) = self.lines.iter().enumerate().min_by_key(|(_, l)| l.asked)
        {
            gone = self.lines.swap_remove(oldest).ready;
        }
        self.lines.push(Line { recipe: recipe.clone(), bytes, ready: Vec::new(), seen: 1, asked: now });
        gone
    }

    /// Whether one more is to be made, and what goes for it: of descriptions nobody asked for lately, those first that wait longest. (If all are wanted,
    /// none goes. They would only take turns.)
    #[must_use]
    fn make_room(&mut self, recipe: &Recipe, limit: Limit, now: Instant) -> (bool, Vec<R>) {
        let Some(line) = self.lines.iter().find(|l| l.recipe == *recipe) else { return (false, Vec::new()) };
        let bytes = line.bytes;
        if line.seen < recipe.after() || line.ready.len() >= limit.count(bytes) {
            return (false, Vec::new());
        }
        let mut free = limit.bytes.saturating_sub(self.held());
        if free >= bytes {
            return (true, Vec::new());
        }
        let mut old: Vec<&mut Line<R>> =
            self.lines.iter_mut().filter(|l| !l.ready.is_empty() && now.saturating_duration_since(l.asked) >= OLD).collect();
        if free + old.iter().map(|l| l.held()).sum::<u64>() < bytes {
            return (false, Vec::new());
        }
        old.sort_unstable_by_key(|l| l.asked);
        let mut gone = Vec::new();
        for line in old {
            if free >= bytes {
                break;
            }
            free += line.held();
            gone.append(&mut line.ready);
        }
        (true, gone)
    }

    /// One was made. It comes back if there is no place for it any more.
    fn put(&mut self, recipe: &Recipe, made: R, limit: Limit) -> Option<R> {
        let held = self.held();
        match self.lines.iter_mut().find(|l| l.recipe == *recipe) {
            Some(line) if held + line.bytes <= limit.bytes && line.ready.len() < limit.count(line.bytes) => {
                line.ready.push(made);
                None
            }
            _ => Some(made),
        }
    }

    /// It could not be made: it is as if it had never been asked for.
    fn forget(&mut self, recipe: &Recipe) {
        self.lines.retain(|l| l.recipe != *recipe || !l.ready.is_empty());
    }

    /// What nobody asked for in a minute, and what is over the limit, those first that wait longest.
    #[must_use]
    fn trim(&mut self, limit: Limit, now: Instant) -> Vec<R> {
        let mut held = self.held();
        let mut all: Vec<&mut Line<R>> = self.lines.iter_mut().filter(|l| !l.ready.is_empty()).collect();
        all.sort_unstable_by_key(|l| l.asked);
        let mut gone = Vec::new();
        for line in all {
            if held > limit.bytes || now.saturating_duration_since(line.asked) >= GOES {
                held -= line.held();
                gone.append(&mut line.ready);
            }
        }
        gone
    }

    #[must_use]
    fn empty(&mut self) -> Vec<R> {
        self.lines.iter_mut().flat_map(|l| std::mem::take(&mut l.ready)).collect()
    }
}

fn lock<R>(shelf: &Mutex<Shelf<R>>) -> MutexGuard<'_, Shelf<R>> {
    shelf.lock().unwrap_or_else(|e| e.into_inner())
}

/// (Whoever has the lock moves a few words. If he was put to sleep with it, nobody waits for him.)
fn glance<R>(shelf: &Mutex<Shelf<R>>) -> Option<MutexGuard<'_, Shelf<R>>> {
    for _ in 0..TRIES {
        match shelf.try_lock() {
            Ok(shelf) => return Some(shelf),
            Err(TryLockError::Poisoned(e)) => return Some(e.into_inner()),
            Err(TryLockError::WouldBlock) => std::hint::spin_loop(),
        }
    }
    None
}

struct Ask {
    recipe: Recipe,
    bytes: u64,
}

/// The thread: until nobody can ask any more. Everything is made and given back outside the lock.
fn serve<R>(asked: Receiver<Ask>, shelf: &Mutex<Shelf<R>>, limit: impl Fn() -> Limit, mut make: impl FnMut(&Recipe) -> Option<R>, made: &AtomicU64) {
    let mut holds = false;
    loop {
        let next = if holds { asked.recv_timeout(LOOKS) } else { asked.recv().map_err(|_| RecvTimeoutError::Disconnected) };
        if matches!(next, Err(RecvTimeoutError::Disconnected)) {
            return;
        }
        let gone = lock(shelf).trim(limit(), Instant::now());
        drop(gone);
        if let Ok(Ask { recipe, bytes }) = next {
            let gone = lock(shelf).ask(&recipe, bytes, Instant::now());
            drop(gone);
            loop {
                let (more, gone) = lock(shelf).make_room(&recipe, limit(), Instant::now());
                drop(gone);
                if !more {
                    break;
                }
                let Some(one) = make(&recipe) else {
                    lock(shelf).forget(&recipe);
                    break;
                };
                // (The card's memory may have become short while the driver was at it.)
                let back = lock(shelf).put(&recipe, one, limit());
                if back.is_some() {
                    drop(back);
                    break;
                }
                made.fetch_add(1, Relaxed);
            }
        }
        holds = lock(shelf).held() != 0;
    }
}

/// See the module.
pub(super) struct Spares {
    shelf: Arc<Mutex<Shelf<ID3D12Resource>>>,
    asks: Option<SyncSender<Ask>>,
    worker: Option<std::thread::JoinHandle<()>>,
    made: Arc<AtomicU64>,
    used: AtomicU64,
}

impl Spares {
    /// `LARP_PC_TARGET_SPARE=0`: every target is made by the thread that needs it, when it needs it.
    pub(super) fn wanted() -> bool {
        super::super::dlss_inputs::says("LARP_PC_TARGET_SPARE")
    }

    pub(super) fn new(device: &ID3D12Device10) -> Option<Self> {
        Self::within(device, Limit::now)
    }

    fn within(device: &ID3D12Device10, limit: impl Fn() -> Limit + Send + 'static) -> Option<Self> {
        let (shelf, made) = <(Arc<Mutex<Shelf<ID3D12Resource>>>, Arc<AtomicU64>)>::default();
        let (asks, asked) = sync_channel(WAITING);
        let (device, on, count) = (device.clone(), shelf.clone(), made.clone());
        let make = move |r: &Recipe| match super::committed(&device, &r.desc, r.layout, &r.casts, r.clear.as_ref(), true) {
            Ok(Some(resource)) => Some(resource),
            other => {
                tracing::warn!("PC renderer: could not make a target ahead: {other:?}");
                None
            }
        };
        match std::thread::Builder::new().name("pc-target-spares".into()).spawn(move || serve(asked, &on, limit, make, &count)) {
            Ok(worker) => Some(Self { shelf, asks: Some(asks), worker: Some(worker), made, used: AtomicU64::new(0) }),
            Err(why) => {
                tracing::warn!("PC renderer: cannot make targets ahead: {why}");
                None
            }
        }
    }

    /// One that lies ready, and its bytes. Never waits.
    pub(super) fn take(&self, recipe: &Recipe) -> Option<(ID3D12Resource, u64)> {
        let taken = glance(&self.shelf)?.take(recipe)?;
        self.used.fetch_add(1, Relaxed);
        Some(taken)
    }

    /// The engine had one made of `bytes`, from here or not: the thread makes up for it. Never waits.
    pub(super) fn ask(&self, recipe: Recipe, bytes: u64) {
        if let Some(asks) = &self.asks {
            let _ = asks.try_send(Ask { recipe, bytes });
        }
    }

    /// Memory was refused: all of it goes, now.
    pub(super) fn release(&self) {
        let gone = lock(&self.shelf).empty();
        drop(gone);
    }

    /// For the log.
    pub(super) fn line(&self) -> String {
        let held = lock(&self.shelf).held();
        format!("; {} targets made ahead, {} used, {} KiB ready", self.made.load(Relaxed), self.used.load(Relaxed), held >> 10)
    }
}

impl Drop for Spares {
    fn drop(&mut self) {
        drop(self.asks.take());
        if let Some(worker) = self.worker.take()
            && worker.join().is_err()
        {
            tracing::warn!("PC renderer: the thread that makes targets ahead panicked");
        }
    }
}

#[cfg(test)]
#[path = "spare_tests.rs"]
mod tests;
