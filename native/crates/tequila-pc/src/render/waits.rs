//! The engine's own waits, as it says them: what must be over (stages, and what they did to memory) and what goes on behind it.
//!
//! The engine writes them down as Direct3D's enhanced barriers do, in the same numbers. They are given to the card as they are said, as barriers
//! for all memory: a buffer of the engine's is a piece of one of ours, so the buffer itself does not matter. "Wait for everything" in the place of
//! each, which came first here, is right too, but the card then stood still between many small dispatches that have nothing to do with each other.
//! The rules are those of Tequila's classic renderer (`larp-gpu`'s `barriers.rs`).
use std::sync::OnceLock;

use windows::Win32::Graphics::Direct3D12::*;

/// Stages and accesses, before and after.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Wait {
    pub(crate) sync: [u32; 2],
    pub(crate) access: [u32; 2],
}

const ALL: u32 = D3D12_BARRIER_SYNC_ALL.0 as u32;
const INDEX_INPUT: u32 = D3D12_BARRIER_SYNC_INDEX_INPUT.0 as u32;
const VERTEX: u32 = D3D12_BARRIER_SYNC_VERTEX_SHADING.0 as u32;
const PIXEL: u32 = D3D12_BARRIER_SYNC_PIXEL_SHADING.0 as u32;
const COMPUTE: u32 = D3D12_BARRIER_SYNC_COMPUTE_SHADING.0 as u32;
const SHADING: u32 = D3D12_BARRIER_SYNC_ALL_SHADING.0 as u32;
const INDIRECT: u32 = D3D12_BARRIER_SYNC_EXECUTE_INDIRECT.0 as u32;
const COPY: u32 = D3D12_BARRIER_SYNC_COPY.0 as u32;
/// Any access.
const COMMON: u32 = 0;
const WRITTEN: u32 = D3D12_BARRIER_ACCESS_UNORDERED_ACCESS.0 as u32;
const READ: u32 = D3D12_BARRIER_ACCESS_SHADER_RESOURCE.0 as u32;
const NUMBERS: u32 = D3D12_BARRIER_ACCESS_INDIRECT_ARGUMENT.0 as u32;
const VERTICES: u32 = (D3D12_BARRIER_ACCESS_VERTEX_BUFFER.0 | D3D12_BARRIER_ACCESS_INDEX_BUFFER.0) as u32;
const COPIES: u32 = (D3D12_BARRIER_ACCESS_COPY_DEST.0 | D3D12_BARRIER_ACCESS_COPY_SOURCE.0) as u32;
const NO_ACCESS: u32 = D3D12_BARRIER_ACCESS_NO_ACCESS.0 as u32;

pub(super) fn home_scope() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says("LARP_PC_RENDER_HOME_SCOPE"))
}

/// Global accesses not already covered by the texture-specific returns. Include
/// readers too: the following list may overwrite a buffer in the same execution.
#[derive(Clone, Copy, Default, Debug)]
pub(super) struct Dirty {
    sync: u32,
    access: u32,
    pub(super) unknown: bool,
}

impl Dirty {
    #[inline]
    pub(super) fn shaders(&mut self, graphics: bool, vertices: bool, indices: bool, indirect: bool, uav: bool, rays: bool) {
        self.sync |= if graphics { VERTEX | PIXEL } else { COMPUTE };
        self.access |= READ | D3D12_BARRIER_ACCESS_CONSTANT_BUFFER.0 as u32;
        if vertices {
            self.access |= D3D12_BARRIER_ACCESS_VERTEX_BUFFER.0 as u32;
        }
        if indices {
            self.sync |= INDEX_INPUT;
            self.access |= D3D12_BARRIER_ACCESS_INDEX_BUFFER.0 as u32;
        }
        if indirect {
            self.sync |= INDIRECT;
            self.access |= NUMBERS;
        }
        if uav {
            self.access |= WRITTEN;
        }
        if rays {
            self.access |= D3D12_BARRIER_ACCESS_RAYTRACING_ACCELERATION_STRUCTURE_READ.0 as u32;
        }
    }

    pub(super) fn copied(&mut self) {
        self.sync |= COPY;
        self.access |= COPIES;
    }

    /// The next list is independently recorded and may use *any* stage or
    /// access (including copies or AS builds). It can share this Execute call.
    pub(super) fn finish(self, waits: &mut Waits) {
        if self.unknown {
            waits.all();
        } else if self.sync != 0 {
            waits.add(Wait { sync: [self.sync, ALL], access: [self.access, COMMON] });
        }
    }
}

/// The stages and accesses the engine has words for.
const STAGES: u32 = 0x1 | 0x4 | 0x8 | 0x10 | 0x20 | 0x40 | 0x80 | 0x200 | 0x400 | 0x800 | 0x1000;
const ACCESSES: u32 = 0x1 | 0x2 | 0x4 | 0x8 | 0x10 | 0x20 | 0x40 | 0x80 | 0x200 | 0x400 | 0x800 | 0x1000 | 0x2000 | 0x1_0000;

/// What may be done to a texture in each layout that no other contains. A barrier for all memory changes no layout: what it names of a texture's
/// accesses, before and after, must go with one of them, or the list does not close.
const TOGETHER: [u32; 5] = [0x80 | 0x400 | 0x800 | 0x10, 0x80 | 0x800 | 0x40 | 0x2000 | 0x1_0000, 0x8, 0x20 | 0x40, 0x1000];

/// More different waits than this at one place, and it is waited for everything.
pub(super) const MOST: usize = 6;

/// The engine's bits, by the stages Direct3D takes them with. A union of stages permits the union of their accesses.
fn valid(sync: u32, access: u32) -> bool {
    if sync == 0 {
        return access == NO_ACCESS;
    }
    if sync & ALL != 0 || access == COMMON || access == NO_ACCESS {
        return true;
    }
    let mut left = access;
    if sync & INDEX_INPUT != 0 {
        left &= !0x4;
    }
    if sync & (VERTEX | SHADING) != 0 {
        left &= !0x1;
    }
    if sync & (PIXEL | SHADING) != 0 {
        left &= !0x1_0000;
    }
    if sync & (VERTEX | PIXEL | COMPUTE | SHADING) != 0 {
        left &= !(0x2 | WRITTEN | READ);
    }
    if sync & 0x20 != 0 {
        left &= !(0x20 | 0x40);
    }
    if sync & 0x40 != 0 {
        left &= !0x8;
    }
    if sync & COPY != 0 {
        left &= !COPIES;
    }
    if sync & 0x400 != 0 {
        left &= !(0x1000 | 0x2000);
    }
    if sync & INDIRECT != 0 {
        left &= !NUMBERS;
    }
    left == 0
}

impl Wait {
    /// Everything before, for everything after.
    pub(crate) const FULL: Wait = Wait { sync: [ALL; 2], access: [COMMON; 2] };

    /// For the distant windows' lights, whose own barriers do not suffice: the dispatch in front of them wrote which are drawn, and what of them.
    pub(crate) const WINDOWS: Wait = Wait { sync: [COMPUTE, INDIRECT | SHADING], access: [WRITTEN, NUMBERS | READ] };

    /// For the sums of the exposure's histogram ([`super::recorder::sums_exposure`]): the dispatch in front of them empties it.
    pub(crate) const SUMS: Wait = Wait { sync: [COMPUTE; 2], access: [WRITTEN, WRITTEN | READ] };

    /// Behind a copy, for whatever comes.
    pub(crate) const COPIED: Wait = Wait { sync: [COPY, ALL], access: [COPIES, COMMON] };

    /// A barrier of the engine's. `None`: it waits for nothing, or nothing waits.
    pub(crate) fn of(sync: [u32; 2], access: [u32; 2]) -> Option<Wait> {
        let known = sync.iter().all(|s| s & !STAGES == 0) && access.iter().all(|&a| a == NO_ACCESS || a & !ACCESSES == 0);
        if !known || !valid(sync[0], access[0]) || !valid(sync[1], access[1]) {
            return Some(Wait::FULL);
        }
        if sync.contains(&0) {
            return None;
        }
        // (`ALL` stands alone.)
        let mut w = Wait { sync: sync.map(|s| if s & ALL != 0 { ALL } else { s }), access };
        // Some shaders read vertices or indices, and the dispatch that cuts parts reads their numbers.
        // They wait for writes, and another write has to wait for them. ALL covers their stages but not their accesses.
        for (s, a) in w.sync.iter_mut().zip(&mut w.access) {
            if *s & INDEX_INPUT != 0 {
                *s |= VERTEX;
            }
            if *s & INDIRECT != 0 {
                *s |= COMPUTE;
            }
            if *a & (VERTICES | NUMBERS) != 0 {
                *a |= READ;
            }
        }
        if !w.goes_together() {
            w.access = [COMMON; 2];
        }
        Some(w)
    }

    /// Whether Direct3D takes its accesses in a barrier for all memory.
    fn goes_together(&self) -> bool {
        let [before, after] = self.access;
        if before == COMMON || after == COMMON {
            // (Any access before has any behind it. The other way round is taken.)
            return after == COMMON && before != NO_ACCESS;
        }
        if before == NO_ACCESS || after == NO_ACCESS {
            // An explicit ordering edge, never a substitute for an incompatible
            // access pair or a texture transition. Keep both execution scopes.
            return before == NO_ACCESS && after == NO_ACCESS && home_scope();
        }
        let of_textures = (before | after) & TOGETHER.iter().fold(0, |all, l| all | l);
        TOGETHER.iter().any(|l| of_textures & !l == 0)
    }

    fn covers(&self, o: &Wait) -> bool {
        let stages = |s: u32| if s & SHADING != 0 { s | VERTEX | PIXEL | COMPUTE } else { s };
        (0..2).all(|i| {
            (self.sync[i] == ALL || stages(self.sync[i]) & stages(o.sync[i]) == stages(o.sync[i]))
                && (self.access[i] == COMMON || o.access[i] != COMMON && self.access[i] & o.access[i] == o.access[i])
        })
    }

    /// The two in one, where it asks for no pair of stages that neither does.
    fn with(&self, o: &Wait) -> Option<Wait> {
        if self.sync != o.sync || self.access.contains(&NO_ACCESS) || o.access.contains(&NO_ACCESS) {
            return None;
        }
        let either = |i: usize| if self.access[i] == COMMON || o.access[i] == COMMON { COMMON } else { self.access[i] | o.access[i] };
        let w = Wait { sync: self.sync, access: [either(0), either(1)] };
        w.goes_together().then_some(w)
    }

    fn api(&self) -> D3D12_GLOBAL_BARRIER {
        D3D12_GLOBAL_BARRIER {
            SyncBefore: D3D12_BARRIER_SYNC(self.sync[0] as i32),
            SyncAfter: D3D12_BARRIER_SYNC(self.sync[1] as i32),
            AccessBefore: D3D12_BARRIER_ACCESS(self.access[0] as i32),
            AccessAfter: D3D12_BARRIER_ACCESS(self.access[1] as i32),
        }
    }
}

/// Whether the engine's waits are given on as they are said (`LARP_PC_RENDER_EXACT_WAITS=0`: for each it is waited for everything).
pub(crate) fn exact() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| std::env::var("LARP_PC_RENDER_EXACT_WAITS").map_or(true, |v| v.trim() != "0"))
}

/// The waits in front of the next command.
#[derive(Default)]
pub(crate) struct Waits(Vec<Wait>);

impl Waits {
    pub(crate) fn add(&mut self, w: Wait) {
        if self.0.iter().any(|o| o.covers(&w)) {
            return;
        }
        self.0.retain(|o| !w.covers(o));
        if let Some((o, both)) = self.0.iter_mut().find_map(|o| o.with(&w).map(|both| (o, both))) {
            *o = both;
        } else if self.0.len() == MOST {
            self.all();
        } else {
            self.0.push(w);
        }
    }

    /// For everything.
    pub(crate) fn all(&mut self) {
        self.0.clear();
        self.0.push(Wait::FULL);
    }

    pub(crate) fn none(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }

    pub(crate) fn api(&self) -> impl Iterator<Item = D3D12_GLOBAL_BARRIER> + '_ {
        self.0.iter().map(Wait::api)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_engines_waits_are_given_on_as_they_are_said() {
        let w = |s0, s1, a0, a1| Wait::of([s0, s1], [a0, a1]);
        // Shaders wrote, shaders read.
        assert_eq!(w(COMPUTE, PIXEL, WRITTEN, READ), Some(Wait { sync: [COMPUTE, PIXEL], access: [WRITTEN, READ] }));
        // Nothing waits, or nothing is waited for.
        assert_eq!(w(0, COMPUTE, NO_ACCESS, READ), None);
        assert_eq!(w(COMPUTE, 0, WRITTEN, NO_ACCESS), None);
        // Words nobody knows: everything.
        assert_eq!(w(0x4_0000, COMPUTE, WRITTEN, READ), Some(Wait::FULL));
        assert_eq!(w(COMPUTE, PIXEL, 0x4000, READ), Some(Wait::FULL));
        // A target that shaders read is another layout: the stages stay, the accesses are any.
        assert_eq!(w(0x40, PIXEL, 0x8, READ), Some(Wait { sync: [0x40, PIXEL], access: [0, 0] }));
        assert_eq!(w(COMPUTE, PIXEL, 0, READ).unwrap().access, [0, 0]);
        // Numbers of groups, and indices, are read by shaders too.
        let numbers = w(COMPUTE, INDIRECT, WRITTEN, NUMBERS).unwrap();
        assert_eq!((numbers.sync[1], numbers.access[1]), (INDIRECT | COMPUTE, NUMBERS | READ));
        let indices = w(COMPUTE, INDEX_INPUT, WRITTEN, 0x4).unwrap();
        assert_eq!((indices.sync[1], indices.access[1]), (INDEX_INPUT | VERTEX, 0x4 | READ));
    }

    #[test]
    fn ordering_alone_never_combines_no_access_with_cache_bits() {
        let edge = Wait::of([COMPUTE, PIXEL], [NO_ACCESS; 2]).unwrap();
        assert_eq!(edge.access, if home_scope() { [NO_ACCESS; 2] } else { [COMMON; 2] });
        assert_eq!(Wait::of([COMPUTE, PIXEL], [NO_ACCESS, READ]).unwrap().access, [COMMON; 2]);
        let mut waits = Waits::default();
        waits.add(edge);
        waits.add(Wait::of(edge.sync, [WRITTEN, READ]).unwrap());
        assert!(waits.0.iter().all(|w| w.access.iter().all(|&a| a == NO_ACCESS || a & NO_ACCESS == 0)));
        assert!(waits.0.iter().any(|w| w.covers(&Wait { sync: edge.sync, access: [WRITTEN, READ] })));
    }

    #[test]
    fn closing_scope_includes_readers_writers_and_unknown_work() {
        let mut dirty = Dirty::default();
        let mut waits = Waits::default();
        dirty.finish(&mut waits);
        assert!(waits.none());
        dirty.shaders(false, false, false, true, true, false);
        dirty.finish(&mut waits);
        assert_eq!(waits.0, [Wait { sync: [COMPUTE | INDIRECT, ALL], access: [READ | WRITTEN | NUMBERS | 2, COMMON] }]);
        dirty.shaders(true, true, true, false, false, false);
        dirty.copied();
        dirty.finish(&mut waits);
        assert_eq!(waits.0.len(), 1);
        assert_eq!(waits.0[0].sync[0], VERTEX | PIXEL | INDEX_INPUT | COMPUTE | INDIRECT | COPY);
        assert_eq!(waits.0[0].access[0], READ | WRITTEN | NUMBERS | 2 | VERTICES | COPIES);
        dirty.unknown = true;
        dirty.finish(&mut waits);
        assert_eq!(waits.0, [Wait::FULL]);
    }

    #[test]
    fn known_bits_can_still_name_an_access_outside_its_stages() {
        assert_eq!(Wait::of([COPY, PIXEL], [WRITTEN, READ]), Some(Wait::FULL));
        assert_eq!(Wait::of([COMPUTE, PIXEL], [WRITTEN, NUMBERS]), Some(Wait::FULL));
        assert_eq!(Wait::of([COMPUTE, 0], [WRITTEN, READ]), Some(Wait::FULL));
    }

    #[test]
    fn shader_reads_of_indices_and_arguments_count_on_both_sides() {
        for (stage, access, shader) in [(INDEX_INPUT, 4, VERTEX), (VERTEX, 1, VERTEX), (INDIRECT, NUMBERS, COMPUTE)] {
            let before = Wait::of([stage, COMPUTE], [access, WRITTEN]).unwrap();
            assert_eq!((before.sync[0], before.access[0]), (stage | shader, access | READ));
            let after = Wait::of([COMPUTE, ALL], [WRITTEN, access]).unwrap();
            assert_eq!((after.sync[1], after.access[1]), (ALL, access | READ));
        }
    }

    #[test]
    fn waits_of_one_place_become_few_and_none_is_lost() {
        let mut all = Waits::default();
        let one = Wait::of([COMPUTE, COMPUTE], [WRITTEN, READ]).unwrap();
        all.add(one);
        all.add(one);
        assert_eq!(all.0, [one]);
        all.add(Wait::of([COMPUTE, COMPUTE], [WRITTEN, WRITTEN]).unwrap());
        assert_eq!(all.0, [Wait { sync: [COMPUTE; 2], access: [WRITTEN, READ | WRITTEN] }]);
        // Other stages: beside it.
        all.add(Wait::of([COMPUTE, PIXEL], [WRITTEN, READ]).unwrap());
        assert_eq!(all.0.len(), 2);
        // All shaders' covers both.
        all.add(Wait::of([SHADING, SHADING], [WRITTEN, READ | WRITTEN]).unwrap());
        assert_eq!(all.0.len(), 1);
        all.add(Wait::FULL);
        assert_eq!(all.0, [Wait::FULL]);
        all.add(one);
        assert_eq!(all.0, [Wait::FULL]);
        all.clear();
        assert!(all.none());
        for i in 0..=MOST as u32 {
            all.add(Wait { sync: [1 << [2, 3, 4, 5, 6, 7, 9][i as usize], 0x400], access: [0, 0] });
        }
        assert_eq!(all.0, [Wait::FULL]);
    }
}
