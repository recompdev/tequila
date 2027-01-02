//! The dark edges: three colours from the top of the screen to the bottom and
//! three from left to right, each blended by the place, and the picture times
//! both. Both products become the picture. The program that measures the picture
//! for its exposure has a copy of it, which goes with it.

use crate::clean::{Clean, Op, ResourceId, Stage, Stmt, Value, each_line};
use crate::constants::word;
use crate::edit::replace;

/// Words of the block in the constant buffer: the six colours, and where each
/// blend starts and how fast it goes.
const WORDS: u32 = 36;
/// The first word of each of the six colours, from that of the block: three down
/// the screen, three across it.
const COLOURS: [u32; 6] = [0, 4, 8, 17, 21, 25];
/// Where the block starts: in the composites, and in the measuring program.
fn start(p: &Clean) -> Option<u32> {
    match p.stage {
        Stage::Pixel { .. } => Some(164),
        Stage::Compute { .. } => Some(20),
        _ => None,
    }
}

/// The buffer that holds the block: every colour of it is read.
fn block(p: &Clean, start: u32) -> Option<ResourceId> {
    let mut read = Vec::new();
    each_line(p, p.main, &mut |s| {
        if let Stmt::Let(v) = s {
            read.extend(word(p, v));
        }
    });
    let whole = |on: ResourceId| COLOURS.iter().all(|n| read.contains(&(on, start + n)));
    read.iter().map(|r| r.0).find(|&on| whole(on))
}

/// What a value is made of: a bit for red, green and blue of each colour, and
/// one for any word of the block.
type Made = u32;
const BLOCK: Made = 1 << 31;

fn made_of(word: u32) -> Made {
    let colour = COLOURS.iter().enumerate().find(|c| (*c.1..c.1 + 3).contains(&word));
    BLOCK | colour.map_or(0, |(n, first)| 1 << (n as u32 * 3 + word - first))
}

/// One part of the three colours down the screen (0) or across it (1).
fn blend(way: u32, part: u32) -> Made {
    BLOCK | 0b001_001_001 << (way * 9 + part)
}

/// The products of the picture by a blend, each with the picture: red, green and
/// blue, by the blend down the screen and by the one across it, in any order.
fn products(p: &Clean, on: ResourceId, start: u32) -> Option<Vec<(Value, Value)>> {
    let mut made: Vec<Made> = vec![0; p.values.len()];
    let mut lines = Vec::new();
    let mut found = Vec::new();
    let mut blends = Vec::new();
    // What a line does besides making a value.
    let mut other = Vec::new();
    each_line(p, p.main, &mut |s| {
        let v = match s {
            Stmt::Let(v) => v,
            Stmt::Do(v) => return p.each_arg(v, |a| other.push(a)),
            Stmt::Set(_, v) | Stmt::If { when: v, .. } => return other.push(v),
            _ => return,
        };
        // The second product of a part: by the one blend what is by the other.
        if let Some((first, picture, by)) = second(p, v, &made) {
            found.extend([(first, picture), (v, picture)]);
            blends.extend(by);
            return;
        }
        made[v.0 as usize] = match word(p, v) {
            Some((of, n)) if of == on && (start..start + WORDS).contains(&n) => made_of(n - start),
            Some(_) => 0,
            None => {
                let mut all = 0;
                p.each_arg(v, |a| all |= made[a.0 as usize]);
                if all != 0 {
                    lines.push(v);
                }
                all
            }
        };
    });
    // Nothing else is made of the block: that would be an effect we do not know.
    let mut inside = vec![false; p.values.len()];
    let mut next = blends;
    while let Some(v) = next.pop() {
        if !std::mem::replace(&mut inside[v.0 as usize], true) {
            p.each_arg(v, |a| next.push(a));
        }
    }
    let known = |v: &Value| inside[v.0 as usize] || found.iter().any(|f| f.0 == *v);
    let whole = found.len() == 6 && lines.iter().all(known) && other.iter().all(|v| made[v.0 as usize] == 0);
    whole.then_some(found)
}

/// Whether `v` is the picture by both blends of one part: the first product, the
/// picture and the blends.
fn second(p: &Clean, v: Value, made: &[Made]) -> Option<(Value, Value, [Value; 2])> {
    let sides = |v: Value| {
        let d = p.def(v);
        let [a, b] = [d.args[0], d.args[1]];
        matches!(d.op, Op::FloatMul | Op::FloatMulZero).then_some([(a, b), (b, a)])
    };
    let is = |v: Value| made[v.0 as usize];
    for (first, by) in sides(v)? {
        let Some((way, part)) = (0..6).map(|n| (n / 3, n % 3)).find(|&(way, part)| is(by) == blend(way, part)) else { continue };
        let of = sides(first).into_iter().flatten().find(|&(picture, by)| is(picture) == 0 && is(by) == blend(1 - way, part));
        if let Some((picture, before)) = of {
            return Some((first, picture, [by, before]));
        }
    }
    None
}

pub(super) fn leave_out(p: &mut Clean) -> bool {
    let found = start(p).and_then(|start| products(p, block(p, start)?, start));
    let Some(found) = found else { return false };
    replace(p, |v| found.iter().find(|f| f.0 == v).map(|f| f.1))
}
