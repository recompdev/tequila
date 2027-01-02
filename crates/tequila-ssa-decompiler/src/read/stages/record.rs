//! The part of a graphics program's record that says what the console does
//! around the code: which registers it fills, which exports it patches.

use super::super::Refused;
use super::super::container::{bad, bytes, u32_at};

/// An interpolated value as the code names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Attribute {
    /// Its row in the signature.
    pub row: u8,
    /// Where halves are packed, two to a channel: the row of the last value in
    /// it that has more than one. `None`: there is none. See [`super::params`].
    pub second: Option<u8>,
    /// The components the program reads, where no halves are packed.
    pub mask: u8,
    /// 16-bit values.
    pub half: bool,
    /// The program reads it vertex by vertex.
    pub by_vertex: bool,
}

/// What the vector registers of a pixel start with, in the order of its bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Begins {
    /// The place in the triangle: its part, as the interpolation takes it.
    Place { perspective: bool, at: crate::clean::At, part: u8 },
    Position(u8),
    FrontFace,
    /// Something no program was seen with.
    Other(&'static str),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Pixel {
    pub attributes: Vec<Attribute>,
    pub begins: Vec<Begins>,
    pub early_depth: bool,
    /// The console's own depth order is an early one: the test comes first where
    /// the program neither kills nor stores.
    pub early_order: bool,
    /// The program throws pixels away.
    pub kills: bool,
}

/// A row of the input assembler: where the program finds it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fetched {
    /// Its row in the signature.
    pub row: u8,
    /// The components the program reads.
    pub mask: u8,
    /// The vector register of the first component.
    pub register: u8,
}

/// A value for the rasteriser: which row the export to `param` has first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Exported {
    /// Its row in the signature.
    pub row: u8,
    pub param: u8,
    /// Clip or cull distances, which the card also gets as a position.
    pub distance: bool,
    /// 16-bit values: one a channel, or two where `packed` is said. Both are
    /// of the first value; the record is silent on others beside it: see
    /// [`super::params`].
    pub half: bool,
    pub packed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Vertex {
    /// Empty where the program fetches nothing.
    pub fetched: Vec<Fetched>,
    pub exported: Vec<Exported>,
    /// A geometry program comes behind it: what it exports goes to the group
    /// memory both read, and its registers start elsewhere.
    pub feeds: bool,
}

/// The scalar registers of its user data are not counted from s0 in the
/// container, as the other stages have them, but from s8: number 9 is s17.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Mesh {
    pub exported: Vec<Exported>,
    pub threads: u32,
    pub vertices: u32,
    pub primitives: u32,
    /// The hardware's word: 2 is a triangle.
    pub topology: u8,
    pub group_bytes: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Record {
    Compute,
    Pixel(Pixel),
    Vertex(Vertex),
    Mesh(Mesh),
    /// All there is to say of it stands in [`super::signature::Signature`].
    Geometry,
}

const ATTRIBUTES: usize = 0x24;
const ATTRIBUTE_COUNT: usize = 0x124;
const FETCHED: usize = 0x24;
const FETCHED_COUNT: usize = 0xC4;
const EXPORTED: usize = 0xC8;
const EXPORTED_COUNT: usize = 0x188;
const MESH_COUNTS: usize = 0x448;
/// The usages of clip and of cull distances.
const DISTANCES: [u8; 2] = [7, 8];
/// Rows of a signature.
const ROWS: usize = 32;
const INPUT_ADDR: usize = 0x134;
const DEPTH_CONTROL: usize = 0x138;
const PATCH_WORDS: usize = 0x148;
const PATCHES: usize = 0x14C;
/// Words of one form of an export. The forms are numbered as the hardware's
/// formats of a target: 0 nothing, 1 to 3 one or two channels, 4 to 8 halves and
/// 16-bit numbers, 9 all channels as the registers have them. The others take the
/// same registers and only convert them, which is the target's business here.
const FORM: usize = 10;
const FORMS: usize = 10;
const TARGETS: usize = 8;

/// The facts of a pixel program. `code` gets each colour export in its plain
/// form: the console puts the one its target needs there when it links.
pub fn pixel(data: &[u8], code: &mut [u8]) -> Result<Pixel, Refused> {
    let count = u32_at(data, ATTRIBUTE_COUNT)? as usize;
    if count > ROWS {
        return Err(bad("implausible attribute count"));
    }
    let entry = |k: usize| {
        let e = bytes(data, (ATTRIBUTES + 8 * k) as u64, 8)?;
        let flag = |bit: u8| e[7] >> bit & 1 == 1;
        Ok((e[3], Attribute { row: e[1], mask: e[2], second: flag(4).then_some(e[5]), half: flag(3), by_vertex: flag(2) }))
    };
    let mut attributes = (0..count).map(entry).collect::<Result<Vec<_>, _>>()?;
    attributes.sort_by_key(|a| a.0);
    if attributes.iter().enumerate().any(|(k, a)| usize::from(a.0) != k) {
        return Err(bad("attributes that do not count up"));
    }
    let depth = u32_at(data, DEPTH_CONTROL)?;
    exports(data, code)?;
    Ok(Pixel {
        attributes: attributes.into_iter().map(|a| a.1).collect(),
        begins: begins(u32_at(data, INPUT_ADDR)?),
        early_depth: depth >> 12 & 1 == 1,
        early_order: matches!(depth >> 4 & 3, 1 | 3),
        kills: depth >> 6 & 1 == 1,
    })
}

/// `s_swappc_b64 s[4:5], s[4:5]`: the call of the console's own program that
/// loads the rows of the input assembler. Nothing but waits and the like is in
/// front of it.
const FETCH: [u8; 4] = 0xBE84_2104u32.to_le_bytes();
const NO_OPERATION: [u8; 4] = 0xBF80_0000u32.to_le_bytes();
const FETCH_WITHIN: usize = 16;

/// The facts of a vertex program. `code` loses the call that fetches its rows.
pub fn vertex(data: &[u8], code: &mut [u8]) -> Result<Vertex, Refused> {
    fetches(data, code, FETCH)
}

fn fetches(data: &[u8], code: &mut [u8], fetch: [u8; 4]) -> Result<Vertex, Refused> {
    let count = u32_at(data, FETCHED_COUNT)? as usize;
    if count > ROWS {
        return Err(bad("implausible attribute count"));
    }
    let fetched = bytes(data, FETCHED as u64, 5 * count as u64)?
        .chunks_exact(5)
        .map(|e| Fetched { row: e[1], mask: e[2] & 15, register: e[3] })
        .collect::<Vec<_>>();
    if !fetched.is_empty() {
        let call = code.chunks_exact_mut(4).take(FETCH_WITHIN).find(|w| **w == fetch);
        call.ok_or(bad("vertex rows that nobody fetches"))?.copy_from_slice(&NO_OPERATION);
    }
    Ok(Vertex { fetched, exported: exported(data)?, feeds: false })
}

/// The same call in a program that a geometry program comes behind:
/// `s_swappc_b64 s[12:13], s[12:13]`.
const FETCH_BEFORE_GEOMETRY: [u8; 4] = 0xBE8C_210Cu32.to_le_bytes();
const BARRIER: [u8; 4] = 0xBF8A_0000u32.to_le_bytes();
const END: [u8; 4] = 0xBF81_0000u32.to_le_bytes();
/// `s_setpc_b64 s[n:n+1]`, without its register.
const JUMP: [u8; 3] = [0x20, 0x80, 0xBE];

/// The facts of a vertex program that a geometry program comes behind. The
/// console runs the two as one; `code` loses what joins them: the choice of the
/// lanes in front, and the way into the other program at the end.
pub fn vertex_before_geometry(data: &[u8], code: &mut [u8]) -> Result<Vertex, Refused> {
    let v = Vertex { feeds: true, ..fetches(data, code, FETCH_BEFORE_GEOMETRY)? };
    lanes_chosen(code, 0)?;
    let words = code.as_chunks_mut::<4>().0;
    let goes_on = |w: &[[u8; 4]]| w[0] == BARRIER && w[1][1..] == JUMP;
    let at = words.windows(2).rposition(goes_on).ok_or(bad("a vertex program that does not go on to its geometry program"))?;
    (words[at], words[at + 1]) = (NO_OPERATION, END);
    Ok(v)
}

/// Whether the console runs the program more than once for a primitive.
const INSTANCES: usize = 0x2C;

/// What there is to refuse of a geometry program. `code` loses the choice of
/// the lanes in front.
pub fn geometry(data: &[u8], code: &mut [u8]) -> Result<Record, Refused> {
    if u32_at(data, INSTANCES)? != 0 {
        return Err(Refused::not_yet(0, "a geometry program with several instances"));
    }
    lanes_chosen(code, 8)?;
    Ok(Record::Geometry)
}

/// `s_bfe_i32 n, s3, first | 8 << 16`, `s_bfm_b64 exec, n, 0`,
/// `s_cmp_eq_u32 n, 64`, `s_cselect_b64 exec, -1, exec`: of the two programs
/// that run as one, each runs as many lanes as it has vertices or primitives.
/// The count of this one stands at bit `first` of s3.
fn lanes_chosen(code: &mut [u8], first: u32) -> Result<(), Refused> {
    let is = |w: &[[u8; 4]]| {
        let n = u32::from(w[0][2] & 0x7F);
        let all = [0x9400_FF03 | n << 16, 0x0008_0000 | first, 0x92FE_8000 | n, 0xBF06_C000 | n, 0x85FE_7EC1];
        w.iter().zip(all).all(|(w, k)| *w == k.to_le_bytes())
    };
    let words = code.as_chunks_mut::<4>().0;
    let at = words.windows(5).take(FETCH_WITHIN).position(is);
    let at = at.ok_or(bad("one of two programs in one that does not choose its lanes"))?;
    words[at..at + 5].fill(NO_OPERATION);
    Ok(())
}

pub fn mesh(data: &[u8], group_bytes: u32) -> Result<Mesh, Refused> {
    let info = bytes(data, MESH_COUNTS as u64, 8)?;
    let half = |k: usize| u32::from(u16::from_le_bytes([info[2 * k], info[2 * k + 1]]));
    Ok(Mesh {
        exported: exported(data)?,
        threads: half(0),
        vertices: half(1),
        primitives: half(2),
        topology: info[7],
        group_bytes,
    })
}

fn exported(data: &[u8]) -> Result<Vec<Exported>, Refused> {
    let count = u32_at(data, EXPORTED_COUNT)? as usize;
    if count > ROWS {
        return Err(bad("implausible count of exports"));
    }
    let one = |e: &[u8]| Exported {
        row: e[1],
        param: e[2],
        distance: DISTANCES.contains(&e[0]),
        half: e[5] & 1 != 0,
        packed: e[5] & 2 != 0,
    };
    Ok(bytes(data, EXPORTED as u64, 6 * count as u64)?.chunks_exact(6).map(one).collect())
}

/// `filled`: the hardware's word that says which registers a pixel starts with.
pub fn begins(filled: u32) -> Vec<Begins> {
    use crate::clean::At::*;
    let place = |perspective, at| (0..2).map(move |part| Begins::Place { perspective, at, part }).collect();
    let all: [Vec<Begins>; 16] = [
        place(true, Sample),
        place(true, Center),
        place(true, Centroid),
        vec![Begins::Other("the place in the triangle by three factors"); 3],
        place(false, Sample),
        place(false, Center),
        place(false, Centroid),
        vec![Begins::Other("a line's pattern")],
        vec![Begins::Position(0)],
        vec![Begins::Position(1)],
        vec![Begins::Position(2)],
        vec![Begins::Position(3)],
        vec![Begins::FrontFace],
        vec![Begins::Other("the sample's number")],
        vec![Begins::Other("the pixel's coverage")],
        vec![Begins::Other("the pixel as whole numbers")],
    ];
    all.into_iter().enumerate().filter(|(bit, _)| filled >> bit & 1 == 1).flat_map(|(_, v)| v).collect()
}

fn exports(data: &[u8], code: &mut [u8]) -> Result<(), Refused> {
    let words = u32_at(data, PATCH_WORDS)? as usize;
    if words > FORM {
        return Err(bad("implausible size of an export"));
    }
    for target in 0..TARGETS {
        let at = PATCHES + target * (4 + FORMS * FORM * 4);
        let to = u32_at(data, at)?;
        if to == u32::MAX {
            continue;
        }
        let plain = bytes(data, (at + 4 + (FORMS - 1) * FORM * 4) as u64, 4 * words as u64)?;
        let to = to as usize * 4;
        code.get_mut(to..to + plain.len()).ok_or(bad("an export outside the code"))?.copy_from_slice(plain);
    }
    Ok(())
}
