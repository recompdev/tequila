//! The container of a console program: the parts, the packed native blob and
//! the record that says what the code was built for. What a graphics stage has
//! beside that is in [`super::stages`].

use super::Refused;
use super::stages::unread::{self, Slot};
use super::stages::{Record, params, record, record::{Mesh, Vertex}, signature::{Signature, signature}};

/// How a root parameter or a resource is bound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Root {
    Constants,
    Address,
    Table,
    StaticSampler,
    ResourceHeap,
    SamplerHeap,
}

impl Root {
    fn new(raw: u32) -> Result<Self, Refused> {
        Ok(match raw {
            0 => Root::Constants,
            1 => Root::Address,
            3 => Root::Table,
            4 => Root::StaticSampler,
            5 => Root::ResourceHeap,
            6 => Root::SamplerHeap,
            _ => return Err(bad("a root parameter of a kind that no program has")),
        })
    }
}

/// One root parameter: where its words are in the user data.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Param {
    pub root: Root,
    pub words: u32,
    pub register: u32,
    pub user_data: u8,
    pub slot: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Srv,
    Sampler,
    Cbv,
    Uav,
}

impl Kind {
    fn new(raw: u8) -> Result<Self, Refused> {
        Ok(match raw {
            0 => Kind::Srv,
            1 => Kind::Sampler,
            2 => Kind::Cbv,
            3 => Kind::Uav,
            _ => return Err(bad("a resource of a kind that no program has")),
        })
    }
}

/// One resource the source declared and the code uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Used {
    pub kind: Kind,
    pub root: Root,
    pub table_dword: u32,
    pub register: u32,
    pub stride: u32,
    pub user_data: u8,
    pub slot: u8,
}

/// A native program as the container holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Native {
    pub code: Vec<u8>,
    pub wave64: bool,
    pub vgprs: u16,
    pub threads: [u32; 3],
    /// The hardware's word of a compute program that says which system values it
    /// starts with, and its group memory.
    pub rsrc2: u32,
    pub params: Vec<Param>,
    pub used: Vec<Used>,
    pub stage: Record,
    /// Empty in a compute program.
    pub signature: Signature,
    /// The values of the signature in the attributes of a pixel, and in the
    /// exports of the other stages.
    pub places: params::Places,
}

impl Native {
    /// Finds the places of the signature's values, from the record.
    pub fn placed(&mut self) -> Result<(), Refused> {
        let interface = &self.signature.interface;
        self.places = match &self.stage {
            Record::Pixel(p) => params::read(&interface.inputs, &p.attributes)?,
            Record::Vertex(Vertex { feeds: true, .. }) => vec![],
            Record::Vertex(Vertex { exported, .. }) | Record::Mesh(Mesh { exported, .. }) => params::given(&interface.outputs, exported)?,
            // Their values go through memory.
            Record::Compute | Record::Geometry => vec![],
        };
        Ok(())
    }

    pub fn user_words(&self) -> u8 {
        (self.rsrc2 >> 1 & 0x1F) as u8
    }

    /// The scalar registers of the group id's components and of the group info.
    pub fn system_registers(&self) -> ([Option<u8>; 3], Option<u8>) {
        if self.stage != Record::Compute {
            return ([None; 3], None);
        }
        let mut next = self.user_words();
        let mut take = |bit: u32| {
            (self.rsrc2 >> bit & 1 != 0).then(|| {
                next += 1;
                next - 1
            })
        };
        ([take(7), take(8), take(9)], take(10))
    }

    /// How many components of the thread id the vector registers start with.
    pub fn thread_id_parts(&self) -> u8 {
        (self.rsrc2 >> 11 & 3) as u8 + 1
    }

    pub fn group_bytes(&self) -> u32 {
        (self.rsrc2 >> 15 & 0x1FF) * 512
    }
}

pub(super) fn bad(what: &'static str) -> Refused {
    Refused::Container(what)
}

pub(super) fn bytes(data: &[u8], at: u64, len: u64) -> Result<&[u8], Refused> {
    let end = at.checked_add(len).and_then(|e| usize::try_from(e).ok());
    end.and_then(|e| data.get(at as usize..e)).ok_or(bad("a part of it lies outside the file"))
}

pub(super) fn u32_at(data: &[u8], at: usize) -> Result<u32, Refused> {
    Ok(u32::from_le_bytes(bytes(data, at as u64, 4)?.try_into().expect("4 bytes")))
}

fn u64_at(data: &[u8], at: usize) -> Result<u64, Refused> {
    Ok(u64::from_le_bytes(bytes(data, at as u64, 8)?.try_into().expect("8 bytes")))
}

/// The digest a container carries: the name of its program.
pub fn digest(file: &[u8]) -> Result<[u8; 16], Refused> {
    let whole = file.starts_with(b"DXBC").then(|| file.get(4..20)).flatten();
    whole.and_then(|d| d.try_into().ok()).ok_or(bad("no DXBC container"))
}

/// The program in the bytes of a container.
pub fn native(file: &[u8]) -> Result<Native, Refused> {
    let code = part(file, &[b"DXIL", b"ACCC"])?.ok_or(bad("no DXIL or ACCC part"))?;
    let mut native = packed(code)?;
    if native.stage == Record::Compute && native.params.iter().any(in_memory) {
        return Err(bad("a program of the console's own, with its root parameters in memory: a PC never runs it"));
    }
    if native.stage != Record::Compute {
        native.signature = signature(file)?;
        native.placed()?;
    }
    Ok(native)
}

/// Whether a compute program finds a parameter behind an address and not in a
/// register: s0 to s15 are all it starts with. Only the console's programs that
/// build ray tracing structures are so; on a PC the driver does their work.
fn in_memory(p: &Param) -> bool {
    p.root != Root::StaticSampler && p.user_data >= 16
}

fn packed(part: &[u8]) -> Result<Native, Refused> {
    if part.starts_with(b"FSPX") {
        return Err(bad("the unpacked FSPX form is not read yet"));
    }
    if part.get(0x18..0x1C) != Some(b"XDAT") {
        return Err(bad("no native code in it"));
    }
    for i in 0..u32_at(part, 0x1C)?.min(64) as usize {
        let at = 0x24 + 12 * i;
        let blob = |part| bytes(part, u32_at(part, at + 4)?.into(), u32_at(part, at + 8)?.into());
        match u32_at(part, at)? {
            0x0C => return record(blob(part)?),
            0x0D => return record(&unpack(blob(part)?)?),
            _ => {}
        }
    }
    Err(bad("no native code in it"))
}

/// The first part of one of these names.
pub(super) fn part<'a>(file: &'a [u8], names: &[&[u8; 4]]) -> Result<Option<&'a [u8]>, Refused> {
    if file.get(..4) != Some(b"DXBC") {
        return Err(bad("no DXBC container"));
    }
    let count = u32_at(file, 0x1C)?;
    if count > 256 {
        return Err(bad("implausible part count"));
    }
    for name in names {
        for i in 0..count as usize {
            let at = u32_at(file, 0x20 + 4 * i)? as usize;
            if bytes(file, at as u64, 4)? == *name {
                return bytes(file, at as u64 + 8, u32_at(file, at + 4)?.into()).map(Some);
            }
        }
    }
    Ok(None)
}

fn unpack(blob: &[u8]) -> Result<Vec<u8>, Refused> {
    if blob.get(..4) != Some(b"XBCH") || u32_at(blob, 4)? != 3 {
        return Err(bad("an unknown packed form"));
    }
    let size = u64_at(blob, 16)?;
    if size > 16 << 20 {
        return Err(bad("implausible unpacked size"));
    }
    let packed = bytes(blob, 0x18, u64_at(blob, 8)?)?;
    let mut out = vec![0; size as usize];
    let mut state = zlib_rs::Inflate::new(true, 15);
    let done = state.decompress(packed, &mut out, zlib_rs::InflateFlush::Finish);
    match done {
        Ok(zlib_rs::Status::StreamEnd) if state.total_out() == size => Ok(out),
        _ => Err(bad("the packed code does not unpack to its size")),
    }
}

/// Where the record of a stage starts, by the hardware stage it runs on.
const SLOTS: [(usize, Slot); 6] = [
    (0x60, Slot::Compute),
    (0x30, Slot::Pixel),
    (0x28, Slot::Vertex),
    (0x48, Slot::Mesh),
    (0x18, Slot::BeforeGeometry),
    (0x20, Slot::Geometry),
];
/// The scalar register with the first word of user data of a mesh program, of a
/// geometry program and of the vertex program in front of it: their records count
/// from there, those of the others from s0.
const LATE_USER_DATA: u8 = 8;
const ABSENT: u64 = 0xDEAD_BEEF_DEAD_BEEF;

/// The record of an unpacked blob.
fn record(blob: &[u8]) -> Result<Native, Refused> {
    if blob.get(..4) != Some(b"FSSM") || u32_at(blob, 4)? != 0x101 {
        return Err(bad("an unknown native form"));
    }
    let all = blob.get(0x10..).ok_or(bad("a part of it lies outside the file"))?;
    let mut found = None;
    for (at, slot) in SLOTS {
        let start = u64_at(all, at)?;
        if start != ABSENT {
            found = found.or(Some((slot, start)));
        }
    }
    let (slot, start) = found.ok_or(bad("no compute, pixel, vertex, mesh or geometry program in it"))?;
    let r = bytes(all, start, 0x54)?;
    let table = |at: usize, count: usize| bytes(all, u64_at(r, at)?, 20 * u64::from(u32_at(r, count)?));
    let entries = |t: &[u8]| -> Vec<[u32; 5]> {
        let word = |c: &[u8], k: usize| u32::from_le_bytes(c[4 * k..4 * k + 4].try_into().expect("4 bytes"));
        t.chunks_exact(20).map(|c| std::array::from_fn(|k| word(c, k))).collect()
    };
    let count = |at: usize| if u32_at(r, at)? == 0 { Ok(false) } else { Ok::<_, Refused>(true) };
    let layout = if count(0x38)? { entries(table(0x28, 0x38)?) } else { vec![] };
    let used = if count(0x3C)? { entries(table(0x30, 0x3C)?) } else { vec![] };
    let stage = &all[(start as usize + 0x54).min(all.len())..];
    unread::known(slot, r, stage)?;
    let mut code = bytes(all, u64_at(r, 0)?, u64_at(r, 8)?)?.to_vec();
    let own = match slot {
        Slot::Pixel => Record::Pixel(record::pixel(stage, &mut code)?),
        Slot::Vertex => Record::Vertex(record::vertex(stage, &mut code)?),
        Slot::Mesh => Record::Mesh(record::mesh(stage, u32_at(r, 0x4C)?)?),
        Slot::BeforeGeometry => Record::Vertex(record::vertex_before_geometry(stage, &mut code)?),
        Slot::Geometry => record::geometry(stage, &mut code)?,
        Slot::Compute => Record::Compute,
    };
    let first = if matches!(slot, Slot::Mesh | Slot::BeforeGeometry | Slot::Geometry) { LATE_USER_DATA } else { 0 };
    let compute = |at: usize| if slot == Slot::Compute { u32_at(stage, at) } else { Ok(0) };
    Ok(Native {
        code,
        wave64: u32_at(r, 0x14)? & 1 << 5 == 0,
        vgprs: (u32_at(r, 0x50)? & 0x3FF) as u16,
        threads: [compute(0x28)?, compute(0x2C)?, compute(0x30)?],
        rsrc2: compute(0x24)?,
        params: layout.iter().map(|e| param(e, first)).collect::<Result<_, _>>()?,
        used: used.iter().map(|e| resource(e, first)).collect::<Result<_, _>>()?,
        stage: own,
        signature: Signature::default(),
        places: vec![],
    })
}

/// A line of the root layout. Its second word is where a range starts in its
/// table: the resources say it once more.
fn param(e: &[u32; 5], first: u8) -> Result<Param, Refused> {
    if e[4] >> 16 != 0 {
        return Err(bad("a root parameter with a flag that no program has"));
    }
    Ok(Param {
        root: Root::new(e[0])?,
        words: e[2],
        register: e[3],
        user_data: first.saturating_add(e[4] as u8),
        slot: (e[4] >> 8) as u8,
    })
}

/// A line of the resources. The lowest byte of the last word is how many
/// registers its descriptor takes; behind the root and the slot stand flags: an
/// index made while the program runs, a part of a resource, a root of its own.
fn resource(e: &[u32; 5], first: u8) -> Result<Used, Refused> {
    if e[0] >> 16 != 0 || e[4] >> 24 != 0 || !matches!(e[4] & 0xFF, 4 | 8) {
        return Err(bad("a resource with a flag or a size that no program has"));
    }
    Ok(Used {
        kind: Kind::new(e[0] as u8)?,
        root: Root::new(e[0] >> 8 & 0xFF)?,
        table_dword: e[1],
        register: e[2],
        stride: e[3],
        user_data: first.saturating_add((e[4] >> 8) as u8),
        slot: (e[4] >> 16) as u8,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_parameter_behind_the_registers_is_in_memory() {
        let at = |root, user_data| in_memory(&Param { root, words: 2, register: 0, user_data, slot: 0 });
        assert!(at(Root::Address, 16) && at(Root::Constants, 32));
        assert!(!at(Root::Table, 15) && !at(Root::StaticSampler, 255));
    }

    #[test]
    fn a_line_with_something_no_program_has_is_refused() {
        // A range of buffers behind s2, and the one of them in register 7.
        let layout = [3, 0, 1, 7, 1 << 8 | 2];
        let used = [3 << 8, 16, 7, 4, 1 << 16 | 2 << 8 | 4];
        let p = param(&layout, 8).unwrap();
        assert_eq!((p.root, p.words, p.register, p.user_data, p.slot), (Root::Table, 1, 7, 10, 1));
        let u = resource(&used, 0).unwrap();
        assert_eq!((u.kind, u.root, u.table_dword, u.register, u.stride, u.user_data, u.slot), (Kind::Srv, Root::Table, 16, 7, 4, 2, 1));
        // One bit more: the word, the bit, why.
        let kinds = "a resource of a kind that no program has";
        let odd = "a resource with a flag or a size that no program has";
        for (word, bit, why) in [(0, 2, kinds), (0, 16, odd), (4, 0, odd), (4, 24, odd)] {
            let mut u = used;
            u[word] ^= 1 << bit;
            assert_eq!(resource(&u, 0).unwrap_err(), bad(why), "{word} {bit}");
        }
        let roots = "a root parameter of a kind that no program has";
        for (word, bit, why) in [(0, 3, roots), (4, 16, "a root parameter with a flag that no program has")] {
            let mut p = layout;
            p[word] ^= 1 << bit;
            assert_eq!(param(&p, 0).unwrap_err(), bad(why), "{word} {bit}");
        }
        let two = [2 << 8, 16, 7, 4, 4];
        assert_eq!(resource(&two, 0).unwrap_err(), bad(roots));
    }
}
