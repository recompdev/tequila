//! What a program reads, written as the renderer reads it (`tequila-pc`, `render/bindings.rs`: tag `VSH5`).
//!
//! It is the entry of the classic version's shader cache (`larp-gpu`, `shader_cache.rs`, `encode`) without the code: the same lists in the
//! same order with the same numbers. What differs is what the two renderers serve, and stands at each list below.
use larp_shader::emit::sites::{RTAS_VIEWS, SLOT_POOL, SLOT_RTAS, SLOT_RT_COUNTS, USER_RTAS};
use larp_shader::emit::{
    EVERY_ENTRY, HostShader, PROMOTED_CBV_BASE, PROMOTED_SRV_BASE, PROMOTED_TABLE_SRV_SPACE, ROOT_CBV_SPACE, SAMPLER_SPACE, SLOT_FAULTS, SLOT_MEMORY,
    USER_DATA_SPACE, USER_GROUP_BASE, USER_MEMORY_BASE, USER_PROMOTED_SRV_SHIFTS, USER_QUAD_MASK, USER_VIEW_ADDRESS, USER_VIEW_BIAS, USER_ZERO,
};
use larp_shader::{Container, FourCC, HwStage, NativeProgram, ResourceType, RootType};

/// Words of a view's record in a table.
const RECORD: u32 = 8;
const FROM_US: u32 = 6;

/// A structure for rays a program traces: `t<248 + k>`, at an entry of a table. `places`: it looks up the triangles it hits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Structure {
    pub k: u8,
    pub slot: u8,
    pub entry: u32,
    pub places: bool,
}

struct Words(Vec<u8>);

impl Words {
    fn word(&mut self, w: u32) {
        self.0.extend(w.to_le_bytes());
    }

    fn rows<const N: usize>(&mut self, rows: impl IntoIterator<Item = [u32; N]>) {
        let rows: Vec<_> = rows.into_iter().collect();
        self.word(rows.len() as u32);
        rows.iter().flatten().for_each(|&w| self.word(w));
    }

    fn bytes(&mut self, b: &[u8]) {
        self.word(b.len() as u32);
        self.0.extend(b);
    }
}

/// The entries of the views in table `slot` the game's program says it uses, without those of constants.
fn entries(native: &NativeProgram, slot: u8) -> impl Iterator<Item = u32> + '_ {
    let views = native.used.iter().filter(move |u| u.root == RootType::Table && u.slot == slot && matches!(u.kind, ResourceType::Srv | ResourceType::Uav));
    views.map(|u| u.table_offset_dwords / RECORD)
}

/// The structures `s` traces, from the words that name them.
fn structures(s: &HostShader) -> Vec<Structure> {
    let mut out: Vec<Structure> = Vec::new();
    for u in &s.user_data {
        let RootType::Other(n) = u.root else { continue };
        let Some(k) = n.checked_sub(USER_RTAS).filter(|&k| k < u32::from(RTAS_VIEWS)) else { continue };
        let k = k as u8;
        if s.root_srvs.contains(&(SLOT_RTAS + k)) && !out.iter().any(|t| t.k == k) {
            out.push(Structure { k, slot: u.slot, entry: u.dword / RECORD, places: s.root_uavs.contains(&(SLOT_RTAS + k)) });
        }
    }
    out
}

/// The binding data of `s`, made from `native`. An error where the renderer has nothing for what the program reads.
pub fn written(s: &HostShader, native: &NativeProgram) -> Result<Vec<u8>, String> {
    written_for(s, native, None)
}

/// Only the selected RenoDX compute and pixel translations may bind our live calibration buffer.
/// It is a host descriptor in a separate space, never a game root CBV.
pub(crate) fn written_for(s: &HostShader, native: &NativeProgram, hash: Option<u64>) -> Result<Vec<u8>, String> {
    let is_hdr = matches!(s.stage, HwStage::Cs | HwStage::Ps)
        && hash.is_some_and(larp_shader::emit::hdr_join::needs_layer_constants);
    let stage = match s.stage {
        HwStage::Vs => 4,
        HwStage::Ps => 5,
        HwStage::Ms => 6,
        HwStage::Cs => 7,
        other => return Err(format!("a program of stage {other:?}")),
    };
    if s.root_uavs.contains(&SLOT_FAULTS) || s.root_srvs.contains(&SLOT_MEMORY) {
        return Err("it reads the game's memory by address, which the renderer has no list for".to_owned());
    }
    let declarations = declared(&s.dxil)?;
    let calibration = is_hdr && declarations.iter().any(is_reno4_cbv);
    if let Some(what) = missing_register(s, &declarations, calibration) {
        return Err(format!("its code binds {what}, which nothing here fills"));
    }
    let structures = structures(s);
    let traced = s.root_srvs.iter().filter(|&&r| (SLOT_RTAS..SLOT_RTAS + RTAS_VIEWS).contains(&r)).count();
    if traced != structures.len() {
        return Err(format!("{traced} structures for rays, of which {} say where they are", structures.len()));
    }
    let mut user = Vec::with_capacity(s.user_data.len());
    for u in &s.user_data {
        let (from, dword) = match u.root {
            RootType::Constants => (0, u.dword),
            RootType::Table => (2, u.dword),
            // (Not read: they name the structures, which have rows of their own below.)
            RootType::Other(n) if (USER_RTAS..USER_RTAS + u32::from(RTAS_VIEWS)).contains(&n) => (FROM_US + USER_ZERO, 0),
            // How far a root view begins early: nought, the renderer binds the very address.
            RootType::Other(USER_VIEW_BIAS) => (FROM_US + USER_ZERO, 0),
            // Where the game's memory begins, left from a translation ours stands in for: without `t254` (above) nothing is read with it.
            RootType::Other(USER_MEMORY_BASE) => (FROM_US + USER_ZERO, 0),
            RootType::Other(n @ (USER_GROUP_BASE | USER_QUAD_MASK | USER_ZERO | USER_PROMOTED_SRV_SHIFTS)) => (FROM_US + n, 0),
            RootType::Other(n) if n == USER_VIEW_ADDRESS || n == USER_VIEW_ADDRESS + 1 => (FROM_US + n, u.dword),
            other => return Err(format!("a word from {other:?}")),
        };
        user.push([u.index, u32::from(u.slot), from, dword]);
    }
    let mut uavs = s.root_uavs.clone();
    // (The counters are for the classic version's log; no code of a pack binds them, `undeclared` has seen to that.)
    uavs.retain(|&u| u != SLOT_RT_COUNTS);
    let mut slot_views = Vec::new();
    for &(slot, entry) in &s.slot_views {
        if entry != EVERY_ENTRY {
            slot_views.push([u32::from(slot), entry]);
        } else {
            slot_views.extend(entries(native, slot).map(|e| [u32::from(slot), e]));
        }
    }
    slot_views.sort_unstable();
    slot_views.dedup();

    let mut out = Words(b"VSH5".to_vec());
    out.word(stage);
    out.bytes(&[]);
    out.rows(user);
    out.rows(s.samplers.iter().copied());
    out.rows(s.static_samplers.iter().map(|t| {
        let [u, v, w] = t.address;
        [t.filter, u, v, w, t.mip_lod_bias.to_bits(), t.max_anisotropy, t.comparison, t.border, t.min_lod.to_bits(), t.max_lod.to_bits()]
    }));
    out.bytes(&s.root_cbvs);
    out.bytes(&s.root_srvs);
    out.bytes(&uavs);
    // (Views chosen by a root constant: every view is in its slot at all times here, so nobody has to know them before.)
    out.rows::<5>([]);
    out.rows(s.half_views.iter().map(|&(slot, word)| [u32::from(slot), word]));
    out.word(s.half_accesses);
    s.lds_meetings.iter().for_each(|&n| out.word(n));
    out.rows(s.constant_reads.iter().map(|&(slot, word, end, more)| [u32::from(slot), word, end, more]));
    out.rows(slot_views);
    out.rows(s.promoted_cbvs.iter().map(|&(b, slot, entry)| [u32::from(b), u32::from(slot), entry]));
    // (Raw buffers bound by their address, and the structures.)
    let addressed = s.promoted_srvs.iter().map(|&(t, slot, entry, end)| [u32::from(t), u32::from(slot), entry, end]);
    out.rows(addressed.chain(structures.iter().map(|t| [u32::from(SLOT_RTAS + t.k), u32::from(t.slot), t.entry, u32::from(t.places)])));
    // By rising register, the reader wants them; and those that share a table are the last of the list, which are the highest.
    let four = |rows: &[(u8, u8, u32, u8)]| -> Vec<[u32; 4]> {
        rows.iter().map(|&(register, slot, entry, kind)| [u32::from(register), u32::from(slot), entry, u32::from(kind)]).collect()
    };
    let sorted = |rows: &[(u8, u8, u32, u8)]| {
        let mut rows = four(rows);
        rows.sort_unstable();
        rows
    };
    out.rows(four(&s.promoted_table_srvs));
    out.word(u32::from(s.promoted_bundle));
    out.rows(sorted(&s.promoted_samplers));
    out.rows(sorted(&s.promoted_table_uavs));
    // VSH5 bit 2 requests b13, space50 in tequila-pc's graphics or compute root signature.
    // A translation without that descriptor keeps the original root signature.
    out.word(u32::from(s.packed_shifts) | (u32::from(calibration) << 2));
    out.word(u32::from(s.raw_uav_shift_base));
    // (The classic version's digest is keyed by its cache; nobody checks one here.)
    out.0.extend([0; 32]);
    Ok(out.0)
}

/// A resource a compiled program binds by register, as its `PSV0` lists it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Declared {
    /// 1 a sampler, 2 constants, 3 to 5 read (typed, raw, structured), 6 to 9 written (the same, and with a counter).
    pub(crate) kind: u32,
    pub(crate) space: u32,
    first: u32,
    last: u32,
    /// DXIL's kind of resource.
    shape: Option<u32>,
}

/// DXIL's kind of a structure for rays.
const STRUCTURE: u32 = 16;

impl Declared {
    pub(crate) fn registers(&self) -> std::ops::RangeInclusive<u32> {
        self.first..=self.last
    }

    pub(crate) fn structure(&self) -> bool {
        self.shape == Some(STRUCTURE)
    }

    /// Whether `other` is among its registers, as the same kind of view.
    pub(crate) fn has(&self, other: &Self) -> bool {
        (self.kind, self.space, self.shape) == (other.kind, other.space, other.shape) && self.first <= other.first && other.last <= self.last
    }

    /// Whether it is a view of `shape`, as the lists of a [`HostShader`] have it.
    fn is(&self, shape: u8) -> bool {
        let shape = u32::from(shape & 0x7f);
        matches!(self.kind, 4 | 7) == (shape == 11) && self.shape.is_none_or(|k| k == shape)
    }
}

impl std::fmt::Display for Declared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "register {} of space {} as a resource of kind {}", self.first, self.space, self.kind)
    }
}

/// What `code` binds.
pub(crate) fn declared(code: &[u8]) -> Result<Vec<Declared>, String> {
    let c = Container::parse(code).map_err(|e| e.to_string())?;
    let psv = c.part(FourCC::PSV0).ok_or("the code does not say what it binds")?.data;
    let word = |at: usize| psv.get(at..at + 4).map(|b| u32::from_le_bytes(b.try_into().expect("four"))).ok_or("the code's list of what it binds is cut short");
    let at = 4 + word(0)? as usize;
    let count = word(at)? as usize;
    let size = if count == 0 { 0 } else { word(at + 4)? as usize };
    (0..count)
        .map(|n| {
            let row = |b: usize| word(at + 8 + n * size + b);
            Ok(Declared { kind: row(0)?, space: row(4)?, first: row(8)?, last: row(12)?, shape: if size >= 24 { Some(row(16)?) } else { None } })
        })
        .collect()
}

/// The first register `s`'s code binds that its lists do not have. (After `larp-gpu`, `shader_replace.rs`, `declared`.)
pub(crate) fn undeclared(s: &HostShader) -> Result<Option<String>, String> {
    Ok(missing_register(s, &declared(&s.dxil)?, false))
}

fn is_reno4_cbv(d: &Declared) -> bool {
    (d.kind, d.space, d.first, d.last) == (2, 50, 13, 13)
}

fn missing_register(s: &HostShader, declarations: &[Declared], calibration: bool) -> Option<String> {
    let named = |d: &Declared, r: u32| {
        let Ok(r) = u8::try_from(r) else { return false };
        let table = |rows: &[(u8, u8, u32, u8)]| d.space == PROMOTED_TABLE_SRV_SPACE && rows.iter().any(|v| v.0 == r && d.is(v.3));
        let root = |rows: &[u8]| d.space == ROOT_CBV_SPACE && rows.contains(&r);
        match d.kind {
            1 if d.space == SAMPLER_SPACE => usize::from(r) < s.static_samplers.len(),
            1 => d.space == PROMOTED_TABLE_SRV_SPACE && s.promoted_samplers.iter().any(|v| (u32::from(v.0)..u32::from(v.0) + u32::from(v.3)).contains(&u32::from(r))),
            2 => (d.space == USER_DATA_SPACE && r == 0 && s.user_data_dwords() > 0) || (root(&s.root_cbvs) && (r < PROMOTED_CBV_BASE || s.promoted_cbvs.iter().any(|v| v.0 == r))),
            3 => table(&s.promoted_table_srvs),
            4 if d.structure() => root(&s.root_srvs) && (SLOT_RTAS..SLOT_RTAS + RTAS_VIEWS).contains(&r),
            4 => table(&s.promoted_table_srvs) || (root(&s.root_srvs) && (!(PROMOTED_SRV_BASE..SLOT_RTAS).contains(&r) || s.promoted_srvs.iter().any(|v| v.0 == r))),
            6 => table(&s.promoted_table_uavs),
            7 => (root(&s.root_uavs) && r != SLOT_RT_COUNTS) || table(&s.promoted_table_uavs),
            _ => false,
        }
    };
    for d in declarations {
        if calibration && is_reno4_cbv(d) {
            continue;
        }
        let endless = d.last < d.first || d.last - d.first > 255;
        if let Some(r) = if endless { Some(d.first) } else { d.registers().find(|&r| !named(d, r)) } {
            return Some(format!("register {r} of space {} as a resource of kind {}", d.space, d.kind));
        }
    }
    None
}

/// Takes from `s` the root views its code does not bind. For our own programs, which stand in for a translation that may bind more.
pub(crate) fn only_declared(s: &mut HostShader) -> Result<(), String> {
    let all = declared(&s.dxil)?;
    let binds = |kinds: &[u32], space: u32, r: u8| all.iter().any(|d| kinds.contains(&d.kind) && d.space == space && d.registers().contains(&u32::from(r)));
    // (A structure's row stands for the place of its triangles too, which a program that looks those up binds.)
    s.root_cbvs.retain(|&r| binds(&[2], ROOT_CBV_SPACE, r));
    s.root_srvs.retain(|&r| binds(&[4], ROOT_CBV_SPACE, r));
    s.root_uavs.retain(|&r| binds(&[7], ROOT_CBV_SPACE, r));
    if s.root_uavs.contains(&SLOT_POOL) != s.root_uavs.iter().any(|r| (SLOT_RTAS..SLOT_RTAS + RTAS_VIEWS).contains(r)) {
        return Err("it looks up triangles, but not where they are".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod reno4_tests {
    use super::*;

    #[test]
    fn only_the_exact_calibration_cbv_is_supported() {
        let cbv = Declared { kind: 2, space: 50, first: 13, last: 13, shape: Some(13) };
        assert!(is_reno4_cbv(&cbv));
        for other in [
            Declared { kind: 4, ..cbv },
            Declared { space: 1, ..cbv },
            Declared { first: 12, ..cbv },
            Declared { last: 14, ..cbv },
        ] {
            assert!(!is_reno4_cbv(&other));
        }
    }
}
