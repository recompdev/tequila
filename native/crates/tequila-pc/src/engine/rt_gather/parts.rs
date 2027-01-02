//! An entity whose strands are parts of their own: before its pieces the
//! walk goes over the strands once and gives each either to the title's
//! simple-model function or to the ordinary strands' path, by a set of
//! 256 bits.

use super::entry::Entry;
use super::mem::Memory;
use super::sse;
use super::tail::sizes;
use super::world::World;

mod at {
    /// Entity: the count of strands, their width, the byte whose bit 1
    /// says the strands are live, the list of its own, the byte whose bit
    /// 4 says the list is its own, the levels by strand (a byte each, FFh
    /// = none), the number whose sign closes the entity.
    pub const COUNT: u64 = 0x228;
    pub const WIDTH: u64 = 0x25C;
    pub const LIVE: u64 = 0x2A8;
    pub const OWN_LIST: u64 = 0x298;
    pub const FLAGS_33D: u64 = 0x33D;
    pub const LEVELS: u64 = 0x350;
    pub const CLOSED: u64 = 0x360;
    /// Entity: where each strand's pose is (a number each; there when bit 2
    /// of [`FLAGS_33D`] is set), and the number of the model as it was made.
    pub const POSES: u64 = 0x310;
    pub const UNPOSED: u64 = 0x338;
    /// Scene: the switch of the simple models and their margin.
    pub const SIMPLE_ON: u64 = 0x313;
    pub const SIMPLE_MARGIN: u64 = 0x318;
    pub const STRAND: u64 = 0x40;
}

/// One strand the first pass hands to the title's simple-model function, with
/// what it hands over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PartCall {
    pub record: u64,
    /// The strand's number.
    pub index: u32,
    /// The strand's own level, or the entity's working level without one.
    pub level: u32,
    /// The handle's answer and bit 4 of the entity's byte 12Ah.
    pub a6: u8,
    pub a7: u8,
}

/// What the walk keeps of the first pass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Parts {
    /// The strands, of the first 256, that go on as ordinary strands.
    pub set: [u32; 8],
    /// The square of the last strand's distance from the camera: the pass
    /// leaves it where the walk keeps the entity's own, and the rest of
    /// the entity's work reads it there.
    pub distance2: f32,
}

/// Where the poses of the strands are, and the number that stands for none, when each strand is asked for itself whether it is posed.
///
/// The engine keeps one bit for the whole entity ([`at::CLOSED`]). Each strand writes it as it is added, several threads add them, and the last one
/// stands. With an open gate and a shut one of the same model in one entity the bit changed from frame to frame, and with it the open gate's shadow:
/// by the simple-model function it is posed, as an ordinary strand it is the model as it was made, which is shut.
///
/// Only where some of the strands are posed and some are not. Where they are all alike the bit is the engine's: it also tells things that are posed
/// as they were made (91 in one entity were seen), and those need no geometry each.
#[inline(always)]
fn poses<M: Memory>(m: &M, w: &World, ent: u64) -> Option<(u64, u32)> {
    if !w.own_poses || m.u32(ent + at::COUNT) < 2 || m.u8(ent + at::FLAGS_33D) & 4 == 0 {
        return None;
    }
    let (list, unposed) = (m.u64(ent + at::POSES), m.u32(ent + at::UNPOSED));
    if list == 0 {
        return None;
    }
    let posed = |i: u32| m.u32(list + 4 * u64::from(i)) != unposed;
    let first = posed(0);
    (1..m.u32(ent + at::COUNT)).any(|i| posed(i) != first).then_some((list, unposed))
}

/// The first pass over the strands (`t` is the entity's reach angle,
/// `Reach::v5ac`). An empty set: the walk leaves the entity.
#[inline(always)]
pub fn parts<M: Memory>(m: &M, w: &World, s: u64, e: &Entry, t: f32, calls: &mut Vec<PartCall>) -> Parts {
    let ent = e.entity;
    let mut out = Parts { set: [0; 8], distance2: e.distance2 };
    let list = m.u64(ent + at::OWN_LIST);
    if m.u8(ent + at::FLAGS_33D) & 0x10 == 0 || m.u8(ent + at::LIVE) & 2 == 0 || list == 0 {
        return out;
    }
    let forced = e.handle_flag as u8 | (e.flags_12a & 0x10) >> 4;
    let shared = u8::from(m.u32(ent + at::CLOSED) as i32 >= 0);
    let poses = poses(m, w, ent);
    let simple = m.u8(s + at::SIMPLE_ON) == 1;
    let levels = m.u64(ent + at::LEVELS);
    for i in 0..m.u32(ent + at::COUNT) {
        let r = list + u64::from(i) * at::STRAND;
        let centre = [m.f32(r + 0x0C), m.f32(r + 0x1C), m.f32(r + 0x2C)];
        let sq = |k: usize| {
            let d = w.camera[k] - centre[k];
            d * d
        };
        let d2 = (sq(0) + sq(1)) + (sq(2) + 0.0);
        out.distance2 = d2;
        if simple {
            let both = sizes(m, r);
            let size = sse::max(both.0, both.1) * m.f32(ent + at::WIDTH);
            let level = if levels == 0 { 0xFF } else { m.u8(levels + u64::from(i)) };
            let open = forced
                | match poses {
                    Some((list, unposed)) => u8::from(m.u32(list + 4 * u64::from(i)) != unposed),
                    None => shared,
                };
            let taken = if level != 0xFF || e.always {
                open != 0
            } else {
                let reach = size + m.f32(s + at::SIMPLE_MARGIN);
                open & u8::from(reach * reach >= d2) != 0
            };
            if taken {
                // Too thin for the entity's reach: no instance at all.
                if !(d2 * t > size * size) {
                    let mut level = if level == 0xFF { e.level } else { level.into() };
                    if w.high_detail_lod0_m > 0.0 && d2 <= w.high_detail_lod0_m * w.high_detail_lod0_m && level > 0 && m.u64(e.model + 0x50) != 0 {
                        level = 0;
                    }
                    calls.push(PartCall { record: e.record, index: i, level, a6: e.handle_flag as u8, a7: e.flags_12a >> 4 & 1 });
                }
                continue;
            }
        }
        if i < 0x100 {
            out.set[(i >> 5) as usize] |= 1 << (i & 31);
        }
    }
    out
}

#[cfg(test)]
#[path = "tests/parts.rs"]
mod tests;
