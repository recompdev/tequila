//! The alias pool's copies at rest: how much of the card they hold, for the
//! memory line, and with `LARP_COLD_TARGETS` (off by default) that memory
//! back while the card is short of it.
//!
//! The title makes the 640 or so members of its alias pool ahead, on the same
//! pages in turn, and takes one into use by a barrier out of the undefined
//! layout. On a card with room each has a host copy with memory of its own
//! (`crate::poolheap` shares it on small cards only), made at that first use
//! and kept until the title makes its pool anew. So what a map, a scope or
//! one effect took stays for the session: the pool `Textures` grew by 0.55
//! to 1 GB in played ones (it did not in scripted ones whose copies shared
//! memory).
//!
//! Once a second while the title draws its world, [`tick`] looks which copies
//! were used since the last look ([`HostTexture::named`]): named by a barrier
//! of the title's, or used by a list (`crate::host::HostList::uses`). The
//! others rest. With the switch on, the largest that rested long enough
//! ([`Rest::due`]) has its memory evicted, one a look. Its views and its
//! address stay good. The next use asks the memory back before its list is
//! sent, and the queues wait for it (`crate::residency::gate`): what the card
//! gave to others meanwhile is copied back from the PC's memory.
//!
//! Only a copy the title left whole in the undefined layout is evicted: the
//! title has to state its next use by a barrier. A shader that reads a member
//! the title has in no layout finds some other member's bytes on the console,
//! and would fault the card here. One that its tables declare is a use, and
//! keeps its memory; one picked out of the heap by an index the shader
//! computes is not seen. That is why it is off until played.

use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};

use crate::cardmem::Figures;
use crate::resource::HostTexture;

/// The looks a copy rests for before it may be evicted: a minute of play.
const REST: u32 = 60;
/// A smaller copy is not worth a call into the graphics kernel.
const LEAST: u64 = 4 << 20;
/// The trim's ticks to a look: a second.
const TICKS: u32 = 1000 / crate::cardmem::trim::rules::TICK_MS as u32;

/// When copies at rest are evicted (`LARP_COLD_TARGETS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Never,
    /// `1`: while the card is nearly full ([`short`]).
    Short,
    /// `always`: whatever the card has free, to try it standing still.
    Always,
}

#[cfg(test)]
fn mode_of(value: Option<&str>) -> Mode {
    mode_for(value, 0, true)
}

fn mode_for(value: Option<&str>, dedicated: u64, guard_on: bool) -> Mode {
    match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("0" | "off" | "false" | "no") => Mode::Never,
        Some("1" | "on" | "true" | "yes" | "auto") => Mode::Short,
        Some("always") => Mode::Always,
        _ if guard_on && dedicated != 0 && dedicated < (10 << 30) => Mode::Short,
        _ => Mode::Never,
    }
}

fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let guard_on = !std::env::var("LARP_VRAM_GUARD")
            .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"));
        let mode = mode_for(std::env::var("LARP_COLD_TARGETS").ok().as_deref(), crate::cardmem::dedicated_bytes(), guard_on);
        tracing::info!(
            ?mode,
            "alias pool: copies at rest evicted (LARP_COLD_TARGETS, default Short under 10 GiB; 0 off, 1 while the card is nearly full, always)"
        );
        mode
    })
}

/// Nine tenths of the target: below it an eviction would win nothing and
/// could cost the frame that needs the copy again.
fn short(f: Figures) -> bool {
    f.budget != 0 && f.used >= f.target() / 10 * 9
}

/// What the looks so far say of a copy.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Rest {
    /// The looks that found it named since the one before.
    used: u32,
    /// The times its memory was asked back.
    returns: u32,
    away: bool,
}

impl Rest {
    /// Look `n` finds the copy last named in look `named` (0: never) and its
    /// memory evicted or not: the looks it rests for.
    fn look(&mut self, n: u32, named: u32, away: bool) -> u32 {
        let rests = n.saturating_sub(named);
        self.used = self.used.saturating_add(u32::from(rests == 0));
        self.returns += u32::from(self.away && !away);
        self.away = away;
        rests
    }

    /// Whether it rested long enough: [`REST`] looks, twice as many after
    /// each return, and never fewer than it was in use for. So a target of
    /// the world's own frame outlasts a menu, and one that comes back soon
    /// does not come and go.
    fn due(&self, rests: u32) -> bool {
        rests >= (REST << self.returns.min(5)).max(self.used)
    }
}

struct Member {
    copy: Weak<HostTexture>,
    /// Never evicted: it has twins, or the title fills it.
    stays: bool,
    rest: Rest,
}

static MEMBERS: Mutex<Vec<Member>> = Mutex::new(Vec::new());

fn members() -> MutexGuard<'static, Vec<Member>> {
    MEMBERS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The look to come, what a use notes ([`HostTexture::named`]); never 0.
static LOOK: AtomicU32 = AtomicU32::new(1);
/// The submissions started by the last look.
static STARTED: AtomicU64 = AtomicU64::new(0);
/// The evicted copies' bytes; evictions; returns.
static AWAY: AtomicU64 = AtomicU64::new(0);
static EVICTED: AtomicU64 = AtomicU64::new(0);
static RETURNED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn now() -> u32 {
    LOOK.load(Relaxed)
}

/// The bytes of evicted copies: in the account of `Textures`, not on the card.
pub(crate) fn away_bytes() -> u64 {
    AWAY.load(Relaxed)
}

/// A copy of `bytes` was evicted.
pub(crate) fn away(bytes: u64) {
    AWAY.fetch_add(bytes, Relaxed);
    EVICTED.fetch_add(1, Relaxed);
}

/// A copy of `bytes` is evicted no more: its memory was asked back
/// (`returned`), or the copy goes.
pub(crate) fn not_away(bytes: u64, returned: bool) {
    AWAY.fetch_sub(bytes, Relaxed);
    RETURNED.fetch_add(u64::from(returned), Relaxed);
}

/// The title's texture object at `at` (0: at no address) got its host copy:
/// looked at from now on if it is a member of the alias pool with memory of
/// its own.
pub(crate) fn made(at: usize, copy: &Arc<HostTexture>, stays: bool) {
    if at != 0 && !copy.pooled() && crate::regions::pool_range_of(at).is_some() {
        members().push(Member { copy: Arc::downgrade(copy), stays, rest: Rest::default() });
    }
}

/// What the last look found, in MB, for the memory line.
#[derive(Clone, Copy, Debug, Default)]
#[allow(dead_code)] // Read by its `Debug` alone.
pub(crate) struct Found {
    copies: u32,
    mb: u64,
    /// Used since the look before.
    in_use_mb: u64,
    /// Not used for a minute of play (one picked by an index may be in use
    /// all the same); of these, those that could be evicted and those that
    /// are.
    resting_mb: u64,
    could_go_mb: u64,
    away_mb: u64,
    /// Made because something asked for them, and never used.
    never_named_mb: u64,
    evicted: u64,
    returned: u64,
}

static FOUND: Mutex<Found> = Mutex::new(Found {
    copies: 0,
    mb: 0,
    in_use_mb: 0,
    resting_mb: 0,
    could_go_mb: 0,
    away_mb: 0,
    never_named_mb: 0,
    evicted: 0,
    returned: 0,
});

pub(crate) fn summary() -> Found {
    let found = *FOUND.lock().unwrap_or_else(|e| e.into_inner());
    Found {
        away_mb: away_bytes() >> 20,
        evicted: EVICTED.load(Relaxed),
        returned: RETURNED.load(Relaxed),
        ..found
    }
}

/// Called by the trim's thread every tick. A menu or a loading screen is no
/// look: the world's targets do not rest because of one.
pub(crate) fn tick(figures: Option<Figures>) {
    static TICK: AtomicU32 = AtomicU32::new(0);
    if TICK.fetch_add(1, Relaxed) % TICKS == 0 && crate::draw::world_drawn_for().is_some() {
        look(figures);
    }
}

fn look(figures: Option<Figures>) {
    let n = LOOK.fetch_add(1, Relaxed);
    let (started, finished) = crate::host::submissions();
    // What used a copy at rest was sent before the last look: once that has
    // finished, the card runs nothing that uses the copy.
    let idle = finished >= STARTED.swap(started, Relaxed);
    let mode = mode();
    let evicts = idle && (mode == Mode::Always || mode == Mode::Short && figures.is_some_and(short));
    // Out of the lock for the walk: a thread that records a list and makes a
    // copy does not wait for it.
    let mut all = std::mem::take(&mut *members());
    let [mut bytes, mut in_use, mut resting, mut could_go, mut never] = [0u64; 5];
    let mut kept = 0;
    let mut largest: Option<(Arc<HostTexture>, u32, usize)> = None;
    all.retain_mut(|m| {
        let Some(copy) = m.copy.upgrade() else { return false };
        let at = kept;
        kept += 1;
        let (named, size) = (copy.named(), copy.bytes());
        let rests = m.rest.look(n, named, copy.away());
        bytes += size;
        if named == 0 {
            never += size;
        } else if rests == 0 {
            in_use += size;
        } else if rests >= REST {
            resting += size;
            if size >= LEAST && !m.stays && !copy.fed() && !m.rest.away && copy.in_no_layout() {
                could_go += size;
                if evicts && m.rest.due(rests) && largest.as_ref().is_none_or(|(l, ..)| l.bytes() < size) {
                    largest = Some((copy, named, at));
                }
            }
        }
        true
    });
    if let Some((copy, named, at)) = largest
        && copy.evict_at_rest(named)
    {
        let rest = &mut all[at].rest;
        // Now, for by the next look it may be back.
        rest.away = true;
        tracing::info!(
            texture = copy.said(),
            mb = copy.bytes() >> 20,
            rested_s = n - named,
            used_s = rest.used,
            returns = rest.returns,
            away_mb = away_bytes() >> 20,
            "alias pool: a copy at rest evicted"
        );
    }
    {
        let mut members = members();
        all.append(&mut members);
        *members = all;
    }
    *FOUND.lock().unwrap_or_else(|e| e.into_inner()) = Found {
        copies: kept as u32,
        mb: bytes >> 20,
        in_use_mb: in_use >> 20,
        resting_mb: resting >> 20,
        could_go_mb: could_go >> 20,
        never_named_mb: never >> 20,
        ..Found::default()
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_named_at_every_look_is_never_due_and_outlasts_a_menu_as_long_as_its_use() {
        let mut world = Rest::default();
        for n in 1..=300 {
            assert_eq!(world.look(n, n, false), 0);
            assert!(!world.due(0));
        }
        assert_eq!(world.look(500, 300, false), 200);
        assert!(!world.due(200) && !world.due(299), "in use for 300 looks");
        assert!(world.due(300));
    }

    #[test]
    fn an_effect_used_once_is_due_after_a_minute_and_each_return_doubles_the_wait() {
        let mut effect = Rest::default();
        assert_eq!(effect.look(10, 10, false), 0);
        assert_eq!(effect.look(69, 10, false), 59);
        assert!(!effect.due(59) && effect.due(60));
        // Evicted, then named again: one return, however many looks see it.
        effect.look(71, 10, true);
        effect.look(72, 10, true);
        assert_eq!((effect.look(73, 73, false), effect.returns), (0, 1));
        effect.look(74, 73, false);
        assert_eq!(effect.returns, 1);
        // Evicted and back between two looks: a return as well.
        let mut soon = Rest { away: true, ..Rest::default() };
        soon.look(101, 101, false);
        assert_eq!(soon.returns, 1);
        assert!(!effect.due(119) && effect.due(120));
        for _ in 0..20 {
            effect.look(80, 73, true);
            effect.look(81, 81, false);
        }
        assert_eq!(effect.returns, 21);
        assert!(!effect.due(32 * REST - 1) && effect.due(32 * REST), "and no longer than half an hour");
    }

    #[test]
    fn a_use_noted_while_a_look_runs_is_no_rest() {
        // The look's number moves on before the walk: a use may note either.
        let mut rest = Rest::default();
        assert_eq!(rest.look(7, 8, false), 0);
        assert_eq!(rest.look(8, 8, false), 0);
        assert_eq!(rest.used, 2);
    }

    #[test]
    fn nothing_is_evicted_unless_asked_for() {
        for v in [None, Some(""), Some("0"), Some("off"), Some("2"), Some("maybe")] {
            assert_eq!(mode_of(v), Mode::Never, "{v:?}");
        }
        for v in ["1", "on", " TRUE ", "yes"] {
            assert_eq!(mode_of(Some(v)), Mode::Short, "{v}");
        }
        assert_eq!(mode_of(Some("Always")), Mode::Always);
        assert_eq!(mode_for(None, 6 << 30, true), Mode::Short);
        assert_eq!(mode_for(None, 8 << 30, true), Mode::Short);
        assert_eq!(mode_for(None, 6 << 30, false), Mode::Never);
        assert_eq!(mode_for(Some("0"), 6 << 30, true), Mode::Never);
        assert_eq!(mode_for(None, 12 << 30, true), Mode::Never);
    }

    #[test]
    fn only_a_card_near_its_target_is_short() {
        let f = Figures { budget: 15 << 30, system: 15 << 30, used: 0 };
        let near = f.target() / 10 * 9;
        assert!(!short(f));
        assert!(!short(Figures { used: near - 1, ..f }));
        assert!(short(Figures { used: near, ..f }));
        assert!(!short(Figures { budget: 0, used: 14 << 30, ..f }), "no budget known");
    }
}
