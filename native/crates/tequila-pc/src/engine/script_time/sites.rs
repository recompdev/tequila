//! Retail interpreter windows and the script update call. All RVAs are
//! checked before forming any live address, including RIP-relative targets.

use super::super::image;
use super::rows::Table;

pub(super) const SITES: &str = include_str!("script-time.toml");

// Hook the function entry, leaving the store's call (+0x2994acf) available
// to independent script repairs. Four register pushes, no RIP operands.
pub(super) const CONSTRUCT: usize = 0x3e0_91c0;
pub(super) const ENTRY: [u8; 5] = [0x41, 0x56, 0x56, 0x57, 0x53];
const UPDATE_ENTRY: &[u8] = &[0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x53];

pub(super) struct Sites {
    pub probes: Vec<(usize, Vec<u8>)>,
    pub call: (usize, [u8; 5]),
    pub update: usize,
    pub step: usize,
    pub next: [usize; 2],
    pub spare: [(usize, usize); 3],
}

pub(super) fn parse(text: &str, build: &str) -> Option<Sites> {
    let mut input = Table(text);
    input.take("# Site table of the seam policy/script-time.")?;
    input.take("format = 1")?;
    input.take("[image]")?;
    if build != image::BUILD
        || input.string("blake3")? != build
        || input.string("sha256")?
            != "e95020b2fa4a721db3df59fdecf75621730ac559d8835252f6c3b658d5a08993"
        || input.number("size")? != 120181760
    {
        return None;
    }

    let mut probes = vec![(CONSTRUCT, ENTRY.to_vec())];
    let mut site = |name: &str, form: &str, code: Option<usize>| {
        input.take("[[site]]")?;
        if input.string("seam")? != "policy/script-time" || input.string("name")? != name {
            return None;
        }
        let rva = input.number("rva")?;
        let bytes = input.bytes("bytes")?;
        let end = rva.checked_add(bytes.len())?;
        if end > image::BYTES
            || blake3::hash(&bytes) != blake3::Hash::from_hex(input.string("blake3")?).ok()?
        {
            return None;
        }
        input.take("kind = \"patch\"")?;
        let patch = form == "call";
        input.take(if patch {
            "point = \"patch\""
        } else {
            "point = \"probe\""
        })?;
        input.take("injection = \"bytes\"")?;
        input.take(if patch {
            r#"flags = ["whole-instructions", "writes-code", "reviewed"]"#
        } else {
            r#"flags = ["whole-instructions", "reviewed"]"#
        })?;
        input.take("[site.fields]")?;
        if input.string("form")? != form {
            return None;
        }
        let target = if form == "code" {
            if let Some(expected) = code {
                if input.number("code")? != expected {
                    return None;
                }
            }
            rva
        } else {
            let rel = i32::from_le_bytes(*bytes.last_chunk()?);
            let target = end.checked_add_signed(rel as isize)?;
            if input.number("target_rva")? != target {
                return None;
            }
            target
        };
        probes.push((rva, bytes));
        Some(target)
    };
    let update = site("script_update", "call", None)?;
    let table = site("code_table", "reaches", None)?;
    let step = site("frame_step", "reaches", None)?;
    let next = [
        site("next_of_3", "code", None)?,
        site("next_of_6", "code", None)?,
    ];
    let three = site("spare_of_3", "code", Some(264))?;
    let six = site("spare_of_6", "code", Some(411))?;
    let field = site("spare_for_field", "code", Some(108))?;
    if !input.0.trim().is_empty()
        || table.checked_add(530 * 8)? > image::BYTES
        || step.checked_add(4)? > image::BYTES
        || step % 4 != 0
        || update.checked_add(UPDATE_ENTRY.len())? > image::BYTES
    {
        return None;
    }
    let (rva, bytes) = probes.get(1)?;
    let call = (*rva, <[u8; 5]>::try_from(bytes.as_slice()).ok()?);
    if call.1[0] != 0xe8 {
        return None;
    }
    probes.push((update, UPDATE_ENTRY.to_vec()));
    let spare = [
        (table + 264 * 8, three),
        (table + 411 * 8, six),
        (table + 108 * 8, field),
    ];
    Some(Sites {
        probes,
        call,
        update,
        step,
        next,
        spare,
    })
}

impl Sites {
    pub fn matches(&self, base: usize) -> bool {
        base != 0
            && base.checked_add(image::BYTES).is_some()
            && self
                .probes
                .iter()
                .all(|(at, bytes)| image::matches(base, *at, bytes))
            && self
                .spare
                .iter()
                .all(|&(at, rva)| image::matches(base, at, &(base + rva).to_le_bytes()))
            && image::read(base + self.step, &mut [0; 4])
    }
}
