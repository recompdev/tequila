//! The memory of the lamps' ray-traced shadows, beside their atlas (`rt_local_shadows` above Low).
//!
//! The engine keeps how much light comes through and how many frames that is the mean of in one byte of the shadows' atlas, and the light's programs
//! take the whole byte for the light. So the count shows as light, in blocks of 8 x 8 pixels along every edge of a shadow. Our traces and blurs
//! (`shaders/native-replace/07c93bfb77fecebb.compute.hlsl` and its like) leave the byte to the light. What the next frame wants to know goes into
//! a second texture of 32-bit numbers behind each atlas ([`Textures::lamp_history`]), and the programs are told its place in words the engine's do
//! not read ([`add_words`]). Nought: there is none, and they do without a history.
//!
//! Which texture is whose is asked at each dispatch, by the views it binds: nothing here goes by the order in which the engine swaps its atlases.
//! Its own waits for an atlas hold for the texture behind it, too, but for one dispatch after another in a queue: hence a barrier for each.
//!
//! From Fidelity (808squigg, `lamp_history.rs`, 2998ab1, GPL-3.0-or-later).
use std::sync::Arc;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::super::bindings::Bindings;
use super::super::plan::Source;
use super::{Commands, Pipe, Recorder, Says, Tex, commands};

/// A word of ours for the programs of the lamps' shadows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Word {
    /// [`RAW`] where Ray Reconstruction is to get the rays as they are ([`super::super::raw_shadows`]).
    Raw,
    /// The number of the frame: what another one than the last left is no history.
    Frame,
    /// Places in the view heap: behind the last frame's atlas, and behind the two that are written.
    Source,
    Target,
    Twin,
    /// The same behind the tables that hold one number for a tile that is lit alike all over.
    TableSource,
    TableTarget,
    /// The same behind what a blur reads and writes.
    BlurSource,
    BlurTarget,
}

/// What the programs know the mark by.
const RAW: u32 = 0x5252_3173;

/// (The engine's own are words 4, 5 and 7.)
const TRACE: &[(u32, Word)] =
    &[(0, Word::Raw), (1, Word::Frame), (2, Word::Source), (3, Word::Target), (6, Word::Twin), (8, Word::TableSource), (9, Word::TableTarget)];
const BLUR: &[(u32, Word)] = &[(0, Word::BlurSource), (1, Word::BlurTarget), (2, Word::Frame)];

/// The words of ours program `hash` reads.
fn words(hash: u64) -> &'static [(u32, Word)] {
    match hash {
        0x96cc_b14e_f981_fd85 | 0x0e64_f14f_ae06_0d04 | 0x002e_93a6_cc2a_a355 | 0xdbdb_f362_9872_7135 | 0x07c9_3bfb_77fe_cebb => TRACE,
        0xb1eb_5db3_61c1_0621 | 0xc078_2359_1d4c_66c0 => BLUR,
        _ => &[],
    }
}

/// Adds the words of ours to what compute program `hash` binds. (A pack of before has programs that do not look at them.)
pub(in crate::render) fn add_words(hash: u64, to: &mut Bindings) {
    for &(at, word) in words(hash) {
        if to.words.iter().all(|w| w.0 != at) {
            to.words.push((at, Source::Lamps(word)));
        }
    }
}

/// What the words of one dispatch say. (Cut into parts, it sets them for each.)
#[derive(Default)]
pub(super) struct Dispatch {
    pub(super) raw: bool,
    /// Of the atlas and of the table of tiles.
    places: [Option<Places>; 2],
    /// It goes on with a row the engine has run at once ([`super::super::parts::Row`]).
    pub(super) follows: bool,
}

/// The histories (their addresses) the last dispatch of a row had, of the atlas and of the table of tiles: those that go on with it need not wait for
/// them again. Each writes the tiles of its own list alone, there as in the atlas, and the engine sets no wait between them either.
pub(super) type Waited = [[usize; 3]; 2];

/// Places in the view heap, for this dispatch.
#[derive(Clone, Copy, Default)]
struct Places {
    source: u32,
    target: u32,
    twin: u32,
}

/// The kinds of textures that have a history behind them, by where the programs find them.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Of {
    Trace,
    Blur,
    Table,
}

impl Of {
    /// The entries of the table at the engine's root parameter 1: what is read, what is written, and what is written with the same.
    fn entries(self) -> (u32, u32, Option<u32>) {
        match self {
            Of::Trace => (7, 18, Some(19)),
            Of::Blur => (4, 9, None),
            Of::Table => (10, 20, None),
        }
    }

    fn has(self, format: DXGI_FORMAT) -> bool {
        match self {
            Of::Trace | Of::Blur => format == DXGI_FORMAT_R8_UINT,
            Of::Table => matches!(format, DXGI_FORMAT_R16_UINT | DXGI_FORMAT_R32_UINT),
        }
    }
}

impl Recorder {
    /// The texture an entry shows, if it is one that can have a history. `written`: it is bound to be written.
    ///
    /// # Safety
    /// As [`Self::says`].
    unsafe fn lamp_atlas(&mut self, pipe: Pipe, of: Of, entry: u32, written: bool) -> Option<Arc<Tex>> {
        // SAFETY: the caller's.
        let (record, slot) = unsafe { self.bound_entry(pipe, 1, entry) }.filter(|&(record, _)| record != 0)?;
        let views = &self.shared().views;
        // SAFETY: a record of this dispatch.
        let says = unsafe { views.read(record) }?;
        let unordered = match &says {
            Says::Shader { .. } => false,
            Says::Unordered { .. } => true,
            Says::Placed { unordered, .. } => *unordered,
            _ => return None,
        };
        let shown = self.shown_record(Some(says), "an atlas of the lamps' shadows").ok()??;
        // (A slot that shows another one yet, or none, is not this one's.)
        let stale = slot < super::TITLE && views.texture_in(slot) != shown.tex.id;
        let t = &shown.tex.title;
        (unordered == written && !stale && of.has(shown.format) && t.slices() == 1 && t.samples <= 1 && !shown.tex.depth()).then_some(shown.tex)
    }

    /// What a word of ours says for the dispatch whose tables are bound.
    ///
    /// # Safety
    /// As [`Self::says`].
    pub(super) unsafe fn lamp_word(&mut self, list: Commands<'_>, pipe: Pipe, word: Word) -> u32 {
        let of = match word {
            Word::Raw => return if self.lamps.raw { RAW } else { 0 },
            Word::Frame => return self.frame as u32,
            Word::Source | Word::Target | Word::Twin => Of::Trace,
            Word::BlurSource | Word::BlurTarget => Of::Blur,
            Word::TableSource | Word::TableTarget => Of::Table,
        };
        let i = usize::from(of == Of::Table);
        let places = match self.lamps.places[i] {
            Some(places) => places,
            None => {
                // SAFETY: the caller's. (Raw rays neither read a history nor leave one.)
                let places = if self.lamps.raw { None } else { unsafe { self.lamp_places(list, pipe, of) } }.unwrap_or_default();
                *self.lamps.places[i].insert(places)
            }
        };
        match word {
            Word::Source | Word::BlurSource | Word::TableSource => places.source,
            Word::Twin => places.twin,
            _ => places.target,
        }
    }

    /// Shows the program the histories behind its atlases, and has it wait for whoever wrote them.
    ///
    /// # Safety
    /// As [`Self::says`].
    unsafe fn lamp_places(&mut self, list: Commands<'_>, pipe: Pipe, of: Of) -> Option<Places> {
        let (source, target, twin) = of.entries();
        // SAFETY: the caller's.
        let (source, target, twin) = unsafe {
            let target = self.lamp_atlas(pipe, of, target, true)?;
            (self.lamp_atlas(pipe, of, source, false), target, twin.and_then(|entry| self.lamp_atlas(pipe, of, entry, true)))
        };
        // (None is written twice, or read while it is written.)
        let twin = twin.filter(|t| t.id != target.id);
        let source = source.filter(|s| s.id != target.id && twin.as_ref().is_none_or(|t| t.id != s.id));
        let r = self.shared();
        let target = r.textures.lamp_history(&target)?;
        // (Whoever only reads makes none: there would be nothing in it.)
        let all = [source.as_ref().and_then(|t| t.lamp_history()), Some(target), twin.as_ref().and_then(|t| r.textures.lamp_history(t))];
        let mut places = [0; 3];
        let mut barriers = std::array::from_fn::<_, 3, _>(|_| D3D12_TEXTURE_BARRIER::default());
        let mut count = 0;
        for (place, history) in places.iter_mut().zip(&all) {
            let &Some(history) = history else { continue };
            *place = self.ring_slots(1);
            r.views.lamp_history(*place, history);
            barriers[count] = D3D12_TEXTURE_BARRIER {
                SyncBefore: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
                SyncAfter: D3D12_BARRIER_SYNC_COMPUTE_SHADING,
                AccessBefore: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
                AccessAfter: D3D12_BARRIER_ACCESS_UNORDERED_ACCESS,
                LayoutBefore: D3D12_BARRIER_LAYOUT_UNORDERED_ACCESS,
                LayoutAfter: D3D12_BARRIER_LAYOUT_UNORDERED_ACCESS,
                // SAFETY: borrowed for the call below.
                pResource: unsafe { std::mem::transmute_copy::<ID3D12Resource, _>(history) },
                Subresources: D3D12_BARRIER_SUBRESOURCE_RANGE { IndexOrFirstMipLevel: u32::MAX, ..Default::default() },
                Flags: D3D12_TEXTURE_BARRIER_FLAG_NONE,
            };
            count += 1;
        }
        let group = D3D12_BARRIER_GROUP {
            Type: D3D12_BARRIER_TYPE_TEXTURE,
            NumBarriers: count as u32,
            Anonymous: D3D12_BARRIER_GROUP_0 { pTextureBarriers: barriers.as_ptr() },
        };
        let i = usize::from(of == Of::Table);
        let these = all.map(|t| t.map_or(0, |t| windows::core::Interface::as_raw(t) as usize));
        if !self.lamps.follows || self.waited[i] != these {
            // SAFETY: different textures, which stay in this layout as long as they live.
            unsafe { commands(&self.open, list)?.Barrier(&[group]) };
            self.waited[i] = these;
        }
        Some(Places { source: places[0], target: places[1], twin: places[2] })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_programs_find_their_atlases_where_the_engine_binds_them() {
        // (Bytes from the table's start, as the shaders have them.)
        let bytes = |of: Of| {
            let (source, target, twin) = of.entries();
            (32 * source, 32 * target, twin.map(|n| 32 * n))
        };
        assert_eq!(bytes(Of::Trace), (0xe0, 0x240, Some(0x260)));
        assert_eq!(bytes(Of::Table), (0x140, 0x280, None));
        assert_eq!(bytes(Of::Blur), (0x80, 0x120, None));
        for of in [Of::Trace, Of::Blur] {
            assert!(of.has(DXGI_FORMAT_R8_UINT) && !of.has(DXGI_FORMAT_R8_UNORM) && !of.has(DXGI_FORMAT_R32_UINT));
        }
        assert!(Of::Table.has(DXGI_FORMAT_R16_UINT) && Of::Table.has(DXGI_FORMAT_R32_UINT) && !Of::Table.has(DXGI_FORMAT_R8_UINT));
    }

    #[test]
    fn the_words_leave_the_engines_alone() {
        use super::super::super::bindings::tests::{COMPUTE, Data};
        let with = |hash| {
            let mut b = Data { words: vec![[4, 0, 2, 0], [5, 1, 2, 0], [7, 0, 0x10a, 0]], ..Data::of(COMPUTE) }.read().unwrap();
            let before = b.words.clone();
            add_words(hash, &mut b);
            assert_eq!(b.words[..3], before[..]);
            b
        };
        for hash in [0x96cc_b14e_f981_fd85, 0x0e64_f14f_ae06_0d04, 0x002e_93a6_cc2a_a355, 0xdbdb_f362_9872_7135, 0x07c9_3bfb_77fe_cebb] {
            let b = with(hash);
            assert_eq!((b.words.len(), b.word_count()), (7 + 3, 12), "{hash:016x}");
        }
        for hash in [0xb1eb_5db3_61c1_0621, 0xc078_2359_1d4c_66c0] {
            let b = with(hash);
            assert_eq!((b.words.len(), b.word_count()), (6, 8), "{hash:016x}");
        }
        assert_eq!(with(7).words.len(), 3);
    }
}
