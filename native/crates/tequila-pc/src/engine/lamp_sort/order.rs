//! The sort of the game's library, comparison for comparison, over keys of eight bytes in place of rows of 32. It is not stable, so only the same
//! steps put lamps that begin at the same place in the same order.
//!
//! Every key is a number ([`super::keys::work_out`] sees to that), so the comparisons never contradict each other.
use super::Row;

/// Where a lamp's light begins, and which row it is.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Key {
    pub near: f32,
    pub row: u32,
}

/// So many or fewer are put in order one by one.
const FEW: usize = 32;
/// From more than so many on, the middle one is looked for among nine.
const MANY: usize = 40;

/// Puts `keys` in order. `depth` is how many keys the game allows its halves to come to; no: that is used up, and the game's sort would go on in
/// another way. (`keys` are in no order then.)
pub(super) fn sort(mut keys: &mut [Key], mut depth: isize) -> bool {
    loop {
        if keys.len() <= FEW {
            one_by_one(keys);
            return true;
        }
        if depth <= 0 {
            return false;
        }
        let (same, after) = part(keys);
        depth = (depth >> 1) + (depth >> 2);
        let (before, rest) = std::mem::take(&mut keys).split_at_mut(same);
        let rest = &mut rest[after - same..];
        // (The shorter half first. Which one it is changes nothing of the order.)
        let (short, long) = if before.len() < rest.len() { (before, rest) } else { (rest, before) };
        if !sort(short, depth) {
            return false;
        }
        keys = long;
    }
}

/// Each key goes in front of those before it that are larger.
fn one_by_one(keys: &mut [Key]) {
    for n in 1..keys.len() {
        let key = keys[n];
        let mut to = n;
        while to > 0 && key.near < keys[to - 1].near {
            keys[to] = keys[to - 1];
            to -= 1;
        }
        keys[to] = key;
    }
}

/// Puts the keys at three places in order.
fn three(keys: &mut [Key], a: usize, b: usize, c: usize) {
    if keys[b].near < keys[a].near {
        keys.swap(b, a);
    }
    if keys[c].near < keys[b].near {
        keys.swap(c, b);
        if keys[b].near < keys[a].near {
            keys.swap(b, a);
        }
    }
}

/// Parts the keys by one of them: smaller ones, those the same as it, and larger ones. Returns where the same begin and end.
fn part(keys: &mut [Key]) -> (usize, usize) {
    let (len, last, middle) = (keys.len(), keys.len() - 1, keys.len() / 2);
    if last > MANY {
        let step = (last + 1) / 8;
        three(keys, 0, step, step * 2);
        three(keys, middle - step, middle, middle + step);
        three(keys, last - step * 2, last - step, last);
        three(keys, step, middle, last - step);
    } else {
        three(keys, 0, middle, last);
    }

    // The same as the middle one are `same..after`. It grows while its neighbours are the same.
    let (mut same, mut after) = (middle, middle + 1);
    while same > 0 && keys[same - 1].near == keys[same].near {
        same -= 1;
    }
    while after < len && keys[after].near == keys[same].near {
        after += 1;
    }
    // Behind it `after..right` are larger, and in front of it `left..same` are smaller.
    let (mut right, mut left) = (after, same);
    loop {
        while right < len {
            let (by, key) = (keys[same].near, keys[right].near);
            if key < by {
                break;
            }
            if key == by {
                keys.swap(after, right);
                after += 1;
            }
            right += 1;
        }
        while left > 0 {
            let (by, key) = (keys[same].near, keys[left - 1].near);
            if by < key {
                break;
            }
            if key == by {
                same -= 1;
                keys.swap(same, left - 1);
            }
            left -= 1;
        }
        match (left == 0, right == len) {
            (true, true) => return (same, after),
            // No room in front: the same move on by one.
            (true, false) => {
                if after != right {
                    keys.swap(same, after);
                }
                after += 1;
                keys.swap(same, right);
                same += 1;
                right += 1;
            }
            // None behind: they move back by one.
            (false, true) => {
                left -= 1;
                same -= 1;
                keys.swap(left, same);
                after -= 1;
                keys.swap(same, after);
            }
            (false, false) => {
                left -= 1;
                keys.swap(right, left);
                right += 1;
            }
        }
    }
}

/// Moves each row to where its key is, once. `keys` name every row once; afterwards they name themselves.
pub(super) fn carry_out(keys: &mut [Key], rows: &mut [Row]) {
    for first in 0..keys.len() {
        if keys[first].row as usize == first {
            continue;
        }
        let held = rows[first];
        let mut to = first;
        loop {
            let from = std::mem::replace(&mut keys[to].row, to as u32) as usize;
            if from == first {
                rows[to] = held;
                break;
            }
            rows[to] = rows[from];
            to = from;
        }
    }
}
