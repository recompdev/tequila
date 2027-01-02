//! Checked EngineHook to Native binding translation. See docs/EH_DECOMPILER_ABI_MAP.md.
//!
//! Stock VSH5 is authoritative. This module never edits a container's reflection
//! to make it fit. A writer must emit the mapped handles and loads in its IR.
//! Planning and checking reflection are useful independently of selection.

use super::{Container, FourCC, Made, Stage, USUAL, emit};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    StageOrForm,
    Malformed,
    UnsupportedBinding,
    Ambiguous,
    RootBudget,
    FeatureOrWave,
    Signature,
    Executable,
}

type Checked<T> = Result<T, Refusal>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Class {
    Cbv,
    Srv,
    Uav,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Register {
    pub class: Class,
    pub space: u32,
    pub index: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Descriptor {
    pub enginehook: Register,
    pub native: Register,
    /// Native root parameter for this compute pipeline.
    pub parameter: u32,
    /// Offset in a Native descriptor table, or None for a root view.
    pub offset: Option<u32>,
    /// DXIL shape with the VSH5 integer bit preserved.
    pub shape: u8,
    /// Exclusive upper byte bound of a promoted CBV.
    pub end: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Constant {
    /// EngineHook reads b<slot> space2 at source_word.
    pub slot: u32,
    pub source_word: u32,
    /// Native reads b0 space0 at native_word, parameter zero.
    pub native_word: u32,
}

/// Only compute has a complete root layout without another stage and its PSO.
#[derive(Debug)]
pub struct Translation {
    descriptors: Vec<Descriptor>,
    constants: Vec<Constant>,
    words: u32,
    cost: u32,
    threads: [u32; 3],
}

impl Translation {
    pub fn descriptors(&self) -> &[Descriptor] {
        &self.descriptors
    }
    pub fn constants(&self) -> &[Constant] {
        &self.constants
    }
    pub fn word_count(&self) -> u32 {
        self.words
    }
    pub fn root_cost(&self) -> u32 {
        self.cost
    }
    pub fn threads(&self) -> [u32; 3] {
        self.threads
    }

    /// Exact, bidirectional PSV coverage. A register alone cannot establish
    /// which dwords the program loads or its component types.
    pub fn check_enginehook(&self, code: &[u8]) -> Checked<()> {
        self.check(code, true)
    }

    pub fn check_native(&self, code: &[u8]) -> Checked<()> {
        self.check(code, false)
    }

    fn check(&self, code: &[u8], source: bool) -> Checked<()> {
        let signature = reflect(code)?;
        if signature.threads != self.threads || signature.resources != self.resources(source) {
            return Err(Refusal::Signature);
        }
        Ok(())
    }

    fn resources(&self, source: bool) -> BTreeSet<(Register, u8)> {
        let mut set = BTreeSet::new();
        for c in &self.constants {
            let (space, index) = if source { (2, c.slot) } else { (emit::USER_DATA_SPACE, 0) };
            set.insert((
                Register {
                    class: Class::Cbv,
                    space,
                    index,
                },
                13,
            ));
        }
        for d in &self.descriptors {
            set.insert((if source { d.enginehook } else { d.native }, d.shape & 0x7f));
        }
        set
    }
}

// No allocation from a count until its bound has been checked. VSH5's root
// lists are byte arrays, so even the following u32 fields can be unaligned.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Checked<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n).ok_or(Refusal::Malformed)?;
        self.0 = rest;
        Ok(head)
    }

    fn word(&mut self) -> Checked<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().map_err(|_| Refusal::Malformed)?))
    }

    fn count(&mut self, limit: u32) -> Checked<usize> {
        let n = self.word()?;
        if n > limit {
            return Err(Refusal::UnsupportedBinding);
        }
        Ok(n as usize)
    }

    fn bytes(&mut self) -> Checked<&'a [u8]> {
        let n = self.count(64)?;
        self.take(n)
    }

    fn row<const N: usize>(&mut self) -> Checked<[u32; N]> {
        let mut row = [0; N];
        for value in &mut row {
            *value = self.word()?;
        }
        Ok(row)
    }

    fn rows<const N: usize>(&mut self, limit: u32) -> Checked<Vec<[u32; N]>> {
        (0..self.count(limit)?).map(|_| self.row()).collect()
    }

    fn zero(&mut self, n: usize) -> Checked<()> {
        if self.take(n)?.iter().any(|&b| b != 0) {
            return Err(Refusal::UnsupportedBinding);
        }
        Ok(())
    }
}

fn table(class: Class, slot: u32, entry: u32) -> Checked<Register> {
    if slot >= 64 || entry > 0xffff {
        return Err(Refusal::UnsupportedBinding);
    }
    Ok(Register {
        class,
        space: 0x100 + slot,
        index: entry,
    })
}

/// A deliberately narrow reader for the subset that needs no heap, shift,
/// sampler, scene, stage linkage, calibration or vendor-specific host service.
fn layout(data: &[u8]) -> Checked<Translation> {
    let mut r = Reader(data.strip_prefix(b"VSH5").ok_or(Refusal::Malformed)?);
    if r.word()? != 7 {
        return Err(Refusal::StageOrForm);
    }
    r.zero(4)?; // embedded code
    let mut constants = Vec::new();
    let mut words = 0;
    for [native_word, slot, from, source_word] in r.rows::<4>(64)? {
        if from != 0 || native_word >= 64 || slot >= 64 || source_word >= 64 {
            return Err(Refusal::UnsupportedBinding);
        }
        // The recorder addresses a single context block, ignoring the slot.
        if constants
            .iter()
            .any(|c: &Constant| c.slot != slot || c.native_word == native_word || c.source_word == source_word)
        {
            return Err(Refusal::Ambiguous);
        }
        words = words.max(native_word + 1);
        constants.push(Constant {
            slot,
            source_word,
            native_word,
        });
    }
    let words = words.next_multiple_of(4);
    r.zero(8)?; // console and static sampler lists
    let (cbvs, srvs, uavs) = (r.bytes()?, r.bytes()?, r.bytes()?);
    r.zero(20)?; // dynamic and half views, half accesses and LDS counters
    let mut reads = r.rows::<4>(64)?;
    r.zero(4)?; // slot views
    let promoted = r.rows::<3>(64)?;
    r.zero(4)?; // promoted raw addresses and acceleration structures
    let textures = r.rows::<4>(256)?;
    let bundle = r.count(textures.len() as u32)?;
    r.zero(4)?; // sampler runs
    let writes = r.rows::<4>(256)?;
    r.zero(8 + 32)?; // flags, raw UAV shift base, unkeyed pack trailer
    if !r.0.is_empty() {
        return Err(Refusal::Malformed);
    }

    // Follow render/rootsig.rs::uncached. Reject spill rather than guess how a
    // constant load was lowered. A table costs one, a root address two.
    let mut parameter = u32::from(words != 0);
    let mut cost = words;
    let mut descriptors = Vec::new();
    let mut roots = BTreeSet::new();
    let mut tables = BTreeSet::new();
    if let Some(c) = constants.first() {
        roots.insert(c.slot);
    }
    let mut remaining: BTreeSet<_> = cbvs.iter().copied().collect();
    if remaining.len() != cbvs.len() {
        return Err(Refusal::Ambiguous);
    }
    for [index, slot, entry] in promoted {
        let enginehook = table(Class::Cbv, slot, entry)?;
        let b = u8::try_from(index).map_err(|_| Refusal::Malformed)?;
        if b < emit::PROMOTED_CBV_BASE || !remaining.remove(&b) {
            return Err(Refusal::Signature);
        }
        let pos = reads
            .iter()
            .position(|v| (v[0], v[1]) == (slot, entry * 8))
            .ok_or(Refusal::Signature)?;
        let [_, _, end, dynamic] = reads.swap_remove(pos);
        if dynamic != 0 || !(1..=65536).contains(&end) {
            return Err(Refusal::UnsupportedBinding);
        }
        tables.insert(slot);
        let native = Register {
            class: Class::Cbv,
            space: emit::ROOT_CBV_SPACE,
            index,
        };
        descriptors.push(Descriptor {
            enginehook,
            native,
            parameter,
            offset: None,
            shape: 13,
            end: Some(end),
        });
        parameter += 1;
        cost += 2;
    }
    // A title root CBV receives the recorder's null address.
    if !remaining.is_empty() || !reads.is_empty() {
        return Err(Refusal::UnsupportedBinding);
    }
    for (class, views) in [(Class::Srv, srvs), (Class::Uav, uavs)] {
        for &slot in views {
            let index = u32::from(slot);
            if index >= 64 || !roots.insert(index) {
                return Err(Refusal::UnsupportedBinding);
            }
            let native = Register {
                class,
                space: emit::ROOT_CBV_SPACE,
                index,
            };
            descriptors.push(Descriptor {
                enginehook: Register { space: 1, ..native },
                native,
                parameter,
                offset: None,
                shape: 11,
                end: None,
            });
            parameter += 1;
            cost += 2;
        }
    }
    for (class, views, shared) in [(Class::Srv, &textures, bundle), (Class::Uav, &writes, writes.len())] {
        let first_shared = views.len() - shared;
        let mut previous = None;
        let mut base = 0;
        for (i, &[index, slot, entry, shape]) in views.iter().enumerate() {
            let shape = u8::try_from(shape).map_err(|_| Refusal::Malformed)?;
            if index > 255 || previous.is_some_and(|p| p >= index) || !matches!(shape & 0x7f, 1..=10) {
                return Err(Refusal::UnsupportedBinding);
            }
            if i <= first_shared {
                base = index;
                parameter += 1;
                cost += 1;
            }
            let enginehook = table(class, slot, entry)?;
            tables.insert(slot);
            let native = Register {
                class,
                space: emit::PROMOTED_TABLE_SRV_SPACE,
                index,
            };
            descriptors.push(Descriptor {
                enginehook,
                native,
                parameter: parameter - 1,
                offset: Some(index - base),
                shape,
                end: None,
            });
            previous = Some(index);
        }
    }
    let mut entries = BTreeSet::new();
    if !roots.is_disjoint(&tables)
        || tables.len() > 4
        || descriptors
            .iter()
            .any(|d| !entries.insert((d.enginehook.space, d.enginehook.index)))
    {
        return Err(Refusal::Ambiguous);
    }
    // A title slot costs at least one DWORD even if this stage skips it.
    // Root views each cost one more, as do extra source constant words.
    // Check the lower bound only. Unused title declarations are unavailable.
    let title = roots.iter().chain(&tables).max().map_or(0, |i| *i + 1)
        + (srvs.len() + uavs.len()) as u32
        + constants.iter().map(|c| c.source_word).max().unwrap_or(0);
    let appended = if tables.is_empty() { 0 } else { 2 + tables.len() as u32 + 1 }; // view words, tables, mask
    if cost > 64 || title + appended > 64 {
        return Err(Refusal::RootBudget);
    }
    Ok(Translation {
        descriptors,
        constants,
        words,
        cost,
        threads: [0; 3],
    })
}

struct Signature<'a> {
    threads: [u32; 3],
    resources: BTreeSet<(Register, u8)>,
    executable: &'a [u8],
}

// SM 6.6, compute, no signatures or feature requirements. Check the entire
// directory before trusting a part (including the absence of an embedded root).
fn reflect(code: &[u8]) -> Checked<Signature<'_>> {
    let c = Container::parse(code).map_err(|_| Refusal::Malformed)?;
    let expected = [FourCC::SFI0, FourCC::ISG1, FourCC::OSG1, FourCC::PSV0, FourCC::HASH, FourCC::DXIL];
    let mut offset = 32 + 4 * expected.len();
    if c.version != (1, 0) || c.size != code.len() || c.parts.len() != expected.len() {
        return Err(Refusal::Malformed);
    }
    for (part, tag) in c.parts.iter().zip(expected) {
        if part.fourcc != tag || part.offset != offset {
            return Err(Refusal::Malformed);
        }
        offset += 8 + part.data.len();
    }
    if offset != code.len() || c.digest != emit::container_digest(code) {
        return Err(Refusal::Malformed);
    }
    let [features, inputs, outputs, psv, hash, dxil] = c.parts.as_slice() else {
        return Err(Refusal::Malformed);
    };
    if features.data != [0; 8] {
        return Err(Refusal::FeatureOrWave);
    }
    let empty = [0, 0, 0, 0, 8, 0, 0, 0];
    if inputs.data != empty || outputs.data != empty || hash.data != [0; 20] {
        return Err(Refusal::Signature);
    }
    let mut program = Reader(dxil.data);
    let [model, length, magic, version, start, size] = program.row::<6>()?;
    if (model, magic, version, start) != (0x50066, u32::from_le_bytes(*b"DXIL"), 0x106, 16)
        || length.checked_mul(4) != Some(dxil.data.len() as u32)
        || size as usize != program.0.len()
        || !program.0.starts_with(b"BC\xc0\xde")
    {
        return Err(Refusal::Malformed);
    }

    let mut r = Reader(psv.data);
    if r.word()? != 48 {
        return Err(Refusal::Malformed);
    }
    r.zero(16)?;
    if r.row::<2>()? != [0, u32::MAX] {
        return Err(Refusal::FeatureOrWave);
    }
    if r.word()? != 5 {
        return Err(Refusal::StageOrForm);
    }
    r.zero(8)?;
    let threads = r.row::<3>()?;
    if threads.contains(&0) || threads[2] > 64 || threads.into_iter().try_fold(1u32, u32::checked_mul).is_none_or(|n| n > 1024) {
        return Err(Refusal::Signature);
    }
    let count = r.count(64 + 256 * 2)?;
    if count != 0 && r.word()? != 24 {
        return Err(Refusal::Malformed);
    }
    let mut resources = BTreeSet::new();
    for _ in 0..count {
        let [kind, space, index, last, shape, flags] = r.row::<6>()?;
        if index != last || flags != 0 {
            return Err(Refusal::UnsupportedBinding);
        }
        let class = match (kind, shape) {
            (2, 13) => Class::Cbv,
            (3, 1..=10) | (4, 11) => Class::Srv,
            (6, 1..=10) | (7, 11) => Class::Uav,
            _ => return Err(Refusal::UnsupportedBinding),
        };
        if !resources.insert((Register { class, space, index }, shape as u8)) {
            return Err(Refusal::Ambiguous);
        }
    }
    if r.row::<3>()? != [4, 0, 0] || !r.0.is_empty() {
        return Err(Refusal::Malformed);
    }
    Ok(Signature {
        threads,
        resources,
        executable: dxil.data,
    })
}

/// Build the mapping from a stock translation and independently verify it
/// against the compiled program. Never infer an entry from a register number.
pub fn translation(stock: &Made) -> Checked<Translation> {
    verified(stock).map(|(plan, _)| plan)
}

fn verified(stock: &Made) -> Checked<(Translation, &[u8])> {
    if stock.stage != Stage::Compute || stock.form != USUAL || stock.ours {
        return Err(Refusal::StageOrForm);
    }
    let mut plan = layout(&stock.bindings)?;
    let signature = reflect(&stock.code)?;
    if signature.resources != plan.resources(false) {
        return Err(Refusal::Signature);
    }
    plan.threads = signature.threads;
    Ok((plan, signature.executable))
}

/// Original EngineHook container and the writer's independent Native emission.
pub struct Emission {
    pub enginehook: Vec<u8>,
    pub native: Made,
}

/// Called with the title container, the stock translation and its verified map.
/// Install once before pack workers start. No writer is included or enabled
/// by default. A second registration leaves the first in place.
pub type Writer = fn(&[u8], &Made, &Translation) -> Option<Emission>;
static WRITER: std::sync::OnceLock<Writer> = std::sync::OnceLock::new();

pub fn install(writer: Writer) -> Result<(), Writer> {
    WRITER.set(writer)
}

pub(crate) fn translate_or_stock(stock: Made, container: &[u8]) -> Made {
    let Some(writer) = WRITER.get() else { return stock };
    let enabled = std::env::var("LARP_PACK_EH_ABI").as_deref() == Ok("1");
    select(stock, enabled, |s, plan| writer(container, s, plan))
}

fn select(mut stock: Made, enabled: bool, write: impl FnOnce(&Made, &Translation) -> Option<Emission>) -> Made {
    if !enabled {
        return stock;
    }
    let attempt = || {
        let (plan, executable) = verified(&stock).ok()?;
        let candidate = write(&stock, &plan)?;
        plan.check_enginehook(&candidate.enginehook).ok()?;
        check_emission(&stock, &candidate.native, &plan, executable).ok()?;
        Some(candidate.native.code)
    };
    if let Ok(Some(code)) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(attempt)) {
        stock.code = code;
    }
    stock
}

/// Final Native eligibility is stronger than reflection. PSV omits component
/// type, coherence, actual CBV offsets and lane operations. Until a writer can
/// supply an independent proof, require the stock DXIL program itself.
pub fn compatible(stock: &Made, candidate: &Made) -> Checked<()> {
    let (plan, executable) = verified(stock)?;
    check_emission(stock, candidate, &plan, executable)
}

fn check_emission(stock: &Made, candidate: &Made, plan: &Translation, executable: &[u8]) -> Checked<()> {
    if stock.hash != candidate.hash || stock.stage != candidate.stage || stock.form != candidate.form || candidate.ours {
        return Err(Refusal::StageOrForm);
    }
    if stock.bindings != candidate.bindings {
        return Err(Refusal::Signature);
    }
    let signature = reflect(&candidate.code)?;
    if signature.threads != plan.threads || signature.resources != plan.resources(false) {
        return Err(Refusal::Signature);
    }
    if executable != signature.executable {
        return Err(Refusal::Executable);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ENTRY, Entry, HEAD, ROOM, TAG, mark};
    use std::io::{Read, Seek, SeekFrom};

    const FIXED: u64 = 0x01e0_0844_d8ae_6819;
    const BUNDLE: u64 = 0x17f1_1dd0_8620_363c;
    const WORDS: u64 = 0x407e_2119_439e_40e1;
    const COPY: u64 = 0x1284_e5cc_4106_687f;
    const SHIFTS: u64 = 0x00e6_aef2_68b1_ef81;

    fn bytes(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    // Extracted VSH5 bodies and PSV0 words from the 0.7.1 pack. The only
    // unaligned field in these samples is a one-byte b128 list. The corpus
    // test compares both sections byte for byte, including the zero trailer.
    #[rustfmt::skip]
    fn metadata(hash: u64) -> (Vec<u8>, Vec<u8>) {
        let (b128, binding, psv): (bool, &[u32], &[u32]) = match hash {
            SHIFTS => (false, &[7, 0, 2, 5, 1, 2, 0, 6, 0, 273, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 1, 0, 11, 1, 1, 1, 10, 0, 0], &[48, 0, 0, 0, 0, 0, 4294967295, 5, 0, 0, 1, 1, 1, 3, 24, 2, 0, 0, 0, 13, 0, 6, 2, 1, 1, 10, 0, 7, 2, 0, 0, 11, 0, 4, 0, 0]),
            FIXED => (true, &[7, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 16, 8, 0, 0, 1, 128, 0, 2, 0, 1, 0, 0, 0, 2, 0, 0, 1, 0, 0, 1, 2, 0, 0], &[48, 0, 0, 0, 0, 0, 4294967295, 5, 0, 0, 16, 1, 1, 3, 24, 2, 1, 128, 128, 13, 0, 3, 2, 0, 0, 2, 0, 6, 2, 0, 0, 2, 0, 4, 0, 0]),
            COPY => (false, &[7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 1, 0, 0, 1, 2, 0, 0], &[48, 0, 0, 0, 0, 0, 4294967295, 5, 0, 0, 1, 1, 1, 2, 24, 3, 2, 0, 0, 2, 0, 6, 2, 0, 0, 2, 0, 4, 0, 0]),
            BUNDLE => (true, &[7, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 40, 108, 0, 0, 1, 128, 0, 5, 0, 3, 0, 0, 2, 2, 1, 0, 0, 2, 2, 0, 1, 130, 3, 0, 1, 0, 0, 4, 2, 0, 0], &[48, 0, 0, 0, 0, 0, 4294967295, 5, 0, 0, 16, 16, 1, 5, 24, 2, 1, 128, 128, 13, 0, 3, 2, 2, 2, 2, 0, 3, 2, 0, 0, 2, 0, 3, 2, 1, 1, 2, 0, 6, 2, 0, 0, 2, 0, 4, 0, 0]),
            WORDS => (false, &[7, 0, 2, 5, 1, 0, 0, 6, 1, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0], &[48, 0, 0, 0, 0, 0, 4294967295, 5, 0, 0, 8, 8, 1, 2, 24, 2, 0, 0, 0, 13, 0, 6, 2, 0, 0, 2, 0, 4, 0, 0]),
            _ => unreachable!(),
        };
        let mut data = b"VSH5".to_vec();
        data.extend(bytes(binding));
        if b128 { data.insert(28, 128); }
        data.extend([0; 32]);
        (data, bytes(psv))
    }

    // Synthetic envelope for reflection tests only. No game bytecode stored.
    fn container(psv: &[u8]) -> Vec<u8> {
        let empty = bytes(&[0, 8]);
        let body = bytes(&[0x50066, 8, u32::from_le_bytes(*b"DXIL"), 0x106, 16, 8, 0xdec04342, 0]);
        let parts: [(&[u8; 4], &[u8]); 6] = [
            (b"SFI0", &[0; 8]),
            (b"ISG1", &empty),
            (b"OSG1", &empty),
            (b"PSV0", psv),
            (b"HASH", &[0; 20]),
            (b"DXIL", &body),
        ];
        let mut code = b"DXBC".to_vec();
        code.extend([0; 16]);
        code.extend(bytes(&[1, 0, 6]));
        code.resize(56, 0);
        for (i, (name, data)) in parts.into_iter().enumerate() {
            let at = code.len() as u32;
            put(&mut code, 32 + i * 4, at);
            code.extend(name);
            code.extend((data.len() as u32).to_le_bytes());
            code.extend(data);
        }
        let size = code.len() as u32;
        put(&mut code, 24, size);
        seal(&mut code);
        code
    }

    fn put(data: &mut [u8], offset: usize, word: u32) {
        data[offset..offset + 4].copy_from_slice(&word.to_le_bytes());
    }

    fn seal(code: &mut [u8]) {
        let digest = emit::container_digest(code);
        code[4..20].copy_from_slice(&digest);
    }

    fn sample(hash: u64) -> Made {
        let (bindings, psv) = metadata(hash);
        Made {
            hash,
            stage: Stage::Compute,
            form: USUAL,
            bindings,
            code: container(&psv),
            ours: false,
            note: None,
        }
    }

    #[test]
    fn fixed_views_use_entry_in_the_title_and_register_in_native() {
        let plan = translation(&sample(FIXED)).unwrap();
        assert_eq!(plan.threads(), [16, 1, 1]);
        assert_eq!(plan.root_cost(), 4);
        let routes: Vec<_> = plan
            .descriptors()
            .iter()
            .map(|d| {
                (
                    d.enginehook.class,
                    d.enginehook.space,
                    d.enginehook.index,
                    d.native.space,
                    d.native.index,
                    d.parameter,
                    d.offset,
                    d.end,
                )
            })
            .collect();
        assert_eq!(
            routes,
            [
                (Class::Cbv, 256, 2, 1, 128, 0, None, Some(8)),
                (Class::Srv, 256, 0, 2, 0, 1, Some(0), None),
                (Class::Uav, 256, 1, 2, 0, 2, Some(0), None),
            ]
        );
        let plan = translation(&sample(BUNDLE)).unwrap();
        let routes: Vec<_> = plan
            .descriptors()
            .iter()
            .map(|d| (d.enginehook.index, d.parameter, d.offset, d.shape))
            .collect();
        assert_eq!(
            routes,
            [
                (5, 0, None, 13),
                (2, 1, Some(0), 2),
                (0, 1, Some(1), 2),
                (1, 1, Some(2), 130),
                (4, 2, Some(0), 2)
            ]
        );
        assert_eq!(plan.root_cost(), 4);
        assert_eq!(translation(&sample(SHIFTS)).unwrap_err(), Refusal::UnsupportedBinding);
    }

    #[test]
    fn constant_words_relocate_and_reserve_whole_rows() {
        let mut stock = sample(WORDS);
        let plan = translation(&stock).unwrap();
        assert_eq!(
            plan.constants(),
            [
                Constant {
                    slot: 1,
                    source_word: 0,
                    native_word: 5
                },
                Constant {
                    slot: 1,
                    source_word: 1,
                    native_word: 6
                },
            ]
        );
        assert_eq!((plan.word_count(), plan.root_cost(), plan.descriptors()[0].parameter), (8, 9, 1));
        let (_, mut psv) = metadata(WORDS);
        put(&mut psv, 64, 2);
        put(&mut psv, 68, 1);
        put(&mut psv, 72, 1);
        put(&mut psv, 88, 256);
        plan.check_enginehook(&container(&psv)).unwrap();
        for (at, bad) in [(16, 6), (16, 64), (20, 0), (20, 64), (28, 1), (28, 64), (36, 2)] {
            let mut b = stock.bindings.clone();
            put(&mut b, at, bad);
            assert!(layout(&b).is_err());
        }
        for from in [1, 2, 3, 4, 5, 263, 264, 266, 271, 272, 273, u32::MAX] {
            put(&mut stock.bindings, 24, from);
            assert!(translation(&stock).is_err());
        }
        put(&mut stock.bindings, 24, 0);
        put(&mut stock.bindings, 16, 63);
        assert_eq!(translation(&stock).unwrap_err(), Refusal::RootBudget);
    }

    #[test]
    fn lengths_flags_ranges_and_origins_fail_closed() {
        for hash in [FIXED, BUNDLE, WORDS, COPY] {
            let stock = sample(hash);
            for i in 0..stock.bindings.len() {
                assert!(layout(&stock.bindings[..i]).is_err());
            }
            for i in 0..stock.code.len() {
                assert!(reflect(&stock.code[..i]).is_err());
            }
            let mut extra = stock.bindings.clone();
            extra.push(0);
            assert!(layout(&extra).is_err());
        }
        let (b, p) = metadata(COPY);
        for at in (4..=72).step_by(4).chain([92, 96, 100, 120, 124]) {
            let mut bad = b.clone();
            put(&mut bad, at, u32::MAX);
            assert!(layout(&bad).is_err(), "{at}");
        }
        for (at, value) in [
            (80, 64),
            (84, 65536),
            (88, 11),
            (88, 16),
            (112, 0),
            (116, 12),
            (120, 1),
            (120, 2),
            (120, 4),
        ] {
            let mut bad = b.clone();
            put(&mut bad, at, value);
            assert!(layout(&bad).is_err(), "{at}");
        }
        let plan = translation(&sample(COPY)).unwrap();
        for at in (0..p.len()).step_by(4) {
            let mut bad = p.clone();
            put(&mut bad, at, u32::MAX - 1);
            assert!(plan.check_native(&container(&bad)).is_err(), "{at}");
        }
        for at in [0, 4, 20, 24, 28, 32, 36, 56, 72, 80, 96, 104, 112] {
            let mut code = sample(COPY).code;
            code[at] ^= 1;
            if at != 4 {
                seal(&mut code);
            }
            assert!(plan.check_native(&code).is_err(), "{at}");
        }
        for bit in 0..64 {
            let mut code = sample(COPY).code;
            code[64 + bit / 8] |= 1 << (bit % 8);
            seal(&mut code);
            assert_eq!(plan.check_native(&code), Err(Refusal::FeatureOrWave));
        }
    }

    #[test]
    fn cbv_pairing_bounds_and_table_coverage() {
        let (fixed, _) = metadata(FIXED);
        // After the b128 byte at offset 28, DWORDs are unaligned.
        for (at, value) in [
            (61, 1),
            (65, 17),
            (69, 0),
            (69, 65537),
            (73, 1),
            (85, 127),
            (85, 129),
            (89, 1),
            (93, 3),
        ] {
            let mut bad = fixed.clone();
            put(&mut bad, at, value);
            assert!(layout(&bad).is_err(), "{at}");
        }
        let mut full = fixed;
        put(&mut full, 69, 65536);
        assert_eq!(layout(&full).unwrap().descriptors()[0].end, Some(65536));
        let (mut copy, _) = metadata(COPY);
        put(&mut copy, 80, 63);
        assert_eq!(layout(&copy).unwrap_err(), Refusal::RootBudget);
        put(&mut copy, 80, 1);
        put(&mut copy, 84, 65535);
        assert_eq!(layout(&copy).unwrap().descriptors()[0].enginehook.index, 65535);
    }

    #[test]
    fn title_root_views_and_sparse_runs_follow_parameter_order() {
        let (mut b, _) = metadata(COPY);
        // Add raw t3/u4 root slots, then another typed UAV at u7 in
        // the same run as u0. The six unused offsets stay holes.
        put(&mut b, 100, 2);
        b.splice(120..120, bytes(&[7, 0, 2, 2]));
        put(&mut b, 32, 1);
        b.insert(36, 4);
        put(&mut b, 28, 1);
        b.insert(32, 3);
        let plan = layout(&b).unwrap();
        let routes: Vec<_> = plan
            .descriptors()
            .iter()
            .map(|d| (d.enginehook.space, d.enginehook.index, d.parameter, d.offset))
            .collect();
        assert_eq!(
            routes,
            [
                (1, 3, 0, None),
                (1, 4, 1, None),
                (256, 0, 2, Some(0)),
                (256, 1, 3, Some(0)),
                (256, 2, 3, Some(7))
            ]
        );
        assert_eq!(plan.root_cost(), 6);
        for slot in [0, 4, 64, 128, 248, 251, 252, 253, 254, 255] {
            b[32] = slot;
            assert!(layout(&b).is_err(), "slot {slot}");
        }
    }

    fn source_copy() -> Vec<u8> {
        // t0 and u1, both in the title table of parameter 0.
        let (_, mut psv) = metadata(COPY);
        put(&mut psv, 64, 256);
        put(&mut psv, 88, 256);
        put(&mut psv, 92, 1);
        put(&mut psv, 96, 1);
        container(&psv)
    }

    #[test]
    fn source_and_destination_are_distinct_contracts() {
        let stock = sample(COPY);
        let plan = translation(&stock).unwrap();
        let source = source_copy();
        plan.check_enginehook(&source).unwrap();
        plan.check_native(&stock.code).unwrap();
        assert_eq!(plan.check_native(&source), Err(Refusal::Signature));
        assert_eq!(plan.check_enginehook(&stock.code), Err(Refusal::Signature));
        for stage in [Stage::Vertex, Stage::Mesh, Stage::Quad, Stage::Pixel] {
            let mut other = sample(COPY);
            other.stage = stage;
            assert!(translation(&other).is_err());
        }
        for form in [
            1,
            crate::JOINED,
            crate::PACKED,
            crate::REFLECTIONS,
            crate::RAW,
            crate::TITLES,
            crate::NATIVE,
            crate::NATIVE_PACKED,
            255,
        ] {
            let mut other = sample(COPY);
            other.form = form;
            assert!(translation(&other).is_err());
        }
        let mut other = sample(COPY);
        other.ours = true;
        assert!(translation(&other).is_err());
        other.ours = false;
        other.hash ^= 1;
        assert_eq!(compatible(&stock, &other), Err(Refusal::StageOrForm));
        // Same native registers, wrong title slot. Reflection cannot see this.
        let mut other = sample(COPY);
        put(&mut other.bindings, 80, 1);
        assert!(translation(&other).is_ok());
        assert_eq!(compatible(&stock, &other), Err(Refusal::Signature));
        let mut other = sample(COPY);
        *other.code.last_mut().unwrap() ^= 1;
        seal(&mut other.code);
        assert_eq!(compatible(&stock, &other), Err(Refusal::Executable));
        compatible(&stock, &stock).unwrap();
    }

    #[test]
    fn selection_preserves_stock_on_refusal_and_is_lazy() {
        let source = source_copy();
        for (enabled, hash) in [(false, COPY), (true, SHIFTS)] {
            let mut called = false;
            let result = select(sample(hash), enabled, |_, _| {
                called = true;
                None
            });
            assert!(!called);
            assert_eq!(result.code, sample(hash).code);
        }
        for fail in 0..4 {
            let result = select(sample(COPY), true, |_, _| match fail {
                0 => None,
                1 => Some(Emission {
                    enginehook: source.clone(),
                    native: sample(WORDS),
                }),
                2 => Some(Emission {
                    enginehook: Vec::new(),
                    native: sample(COPY),
                }),
                _ => panic!("failed emitter"),
            });
            assert_eq!(result.code, sample(COPY).code);
            assert_eq!(result.bindings, sample(COPY).bindings);
        }
        let candidate = sample(COPY);
        let ptr = candidate.code.as_ptr();
        let result = select(sample(COPY), true, |_, _| {
            Some(Emission {
                enginehook: source,
                native: candidate,
            })
        });
        assert_eq!(result.code.as_ptr(), ptr);
    }

    #[test]
    #[ignore = "requires EH_RENDER_PACK pointing at the 0.7.1 reference render.pack"]
    fn reference_pack() {
        let mut file = std::fs::File::open(std::env::var_os("EH_RENDER_PACK").unwrap()).unwrap();
        let mut head = [0; HEAD as usize];
        file.read_exact(&mut head).unwrap();
        assert_eq!(&head[..8], TAG);
        let count = u32::from_le_bytes(head[8..12].try_into().unwrap());
        assert_eq!(count, 38269);
        assert!(u64::from(count) <= ROOM);
        let mut entries = Vec::new();
        for _ in 0..count {
            let mut row = [0; ENTRY as usize];
            file.read_exact(&mut row).unwrap();
            entries.push(Entry::read(&row).unwrap());
        }
        entries.sort_by_key(|(_, e)| e.at);
        let mut fixtures = BTreeSet::new();
        let mut stages = [0; 5];
        let mut mapped = 0;
        let mut carried = 0;
        let mut counts = [0; 3];
        for ((hash, stage, form), entry) in entries {
            assert!(entry.bindings < 1 << 20 && entry.code < 1 << 24);
            file.seek(SeekFrom::Start(entry.at)).unwrap();
            let mut bindings = vec![0; entry.bindings as usize];
            let mut code = vec![0; entry.code as usize];
            file.read_exact(&mut bindings).unwrap();
            file.read_exact(&mut code).unwrap();
            if bindings.is_empty() {
                assert_eq!(form, crate::JOINED);
                carried += 1;
            } else {
                assert!(bindings.starts_with(b"VSH5"));
                let id = u32::from_le_bytes(bindings[4..8].try_into().unwrap());
                assert_eq!(id, [5, 4, 5, 7, 6][stage as usize]);
            }
            if form == USUAL {
                stages[stage as usize] += 1;
                if matches!(hash, FIXED | BUNDLE | WORDS | COPY | SHIFTS) {
                    let (b, p) = metadata(hash);
                    assert_eq!(bindings, b);
                    assert_eq!(Container::parse(&code).unwrap().part(FourCC::PSV0).unwrap().data, p);
                    fixtures.insert(hash);
                }
            }
            // HUSTLER2 doesn't store the 'ours' bit. This measures structural
            // coverage only, without using the census to select any shader.
            let stock = Made {
                hash,
                stage,
                form,
                ours: false,
                bindings,
                code,
                note: None,
            };
            // No registered writer. Check the real pack-maker handoff on all
            // rows, including forms that borrow the usual binding record.
            let stock = translate_or_stock(stock, &[]);
            assert_eq!((stock.hash, stock.stage, stock.form), (hash, stage, form));
            assert_eq!(stock.bindings.len(), entry.bindings as usize);
            assert_eq!(stock.code.len(), entry.code as usize);
            assert_eq!(mark(&stock.bindings, &stock.code), entry.mark, "{hash:016x}");
            match translation(&stock) {
                Ok(plan) => {
                    assert_eq!((stage, form), (Stage::Compute, USUAL));
                    assert!(plan.root_cost() <= 64);
                    compatible(&stock, &stock).unwrap();
                    for d in plan.descriptors() {
                        counts[d.native.class as usize] += 1;
                        assert!(d.parameter < plan.root_cost());
                    }
                    // Independently check all correspondences against the packer's PSV reader.
                    let declared = crate::bindings::declared(&stock.code).unwrap();
                    assert_eq!(declared.len(), plan.descriptors().len() + usize::from(plan.word_count() > 0));
                    for d in plan.descriptors() {
                        let kinds: &[u32] = match d.native.class {
                            Class::Cbv => &[2],
                            Class::Srv => &[3, 4],
                            Class::Uav => &[6, 7],
                        };
                        assert!(declared.iter().any(|row| kinds.contains(&row.kind)
                            && row.space == d.native.space
                            && row.registers().contains(&d.native.index)));
                    }
                    mapped += 1;
                }
                Err(_) => {
                    assert!(!matches!(hash, FIXED | BUNDLE | WORDS | COPY) || form != USUAL);
                    assert!(compatible(&stock, &stock).is_err());
                }
            }
        }
        assert_eq!(stages, [12067, 2192, 12067, 2682, 8765]);
        assert_eq!(carried, 326);
        assert_eq!(fixtures.len(), 5);
        // Independent VSH5 and PSV0 census of this specific pack.
        assert_eq!((mapped, counts), (71, [48, 62, 83]));
    }
}
