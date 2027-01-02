//! What the summary says of the card's memory thing by thing: who made it, which of the engine's own textures could go, what grew, what could share.
use std::collections::HashMap;
use std::fmt::Write as _;

use super::{MIB, Part, Row, Summary, TOLD, Witness, grown, middle};

/// Each of so many bytes has a line with its name, its age and an answer.
const LARGE: f64 = 10e6;
/// So many lines at the most.
const LINES: usize = 60;
const MINUTE: u64 = 60_000_000_000;
const NEEDED: f64 = 3.0;
const SHOWN: f64 = 4.0;
/// How long something is unused, in nanoseconds, for the question whether it comes back after that.
const UNUSED: [f64; 4] = [10e9, 60e9, 120e9, 180e9];
/// So many shapes of the small ones.
const SMALL: usize = 10;

/// One of the engine's textures through the session.
struct Texture {
    name: String,
    bytes: f64,
    came: u64,
    gone: Option<u64>,
}

/// Bytes, how many, and what is said of them.
#[derive(Default)]
struct Group {
    bytes: f64,
    count: i64,
    age: f64,
    idle: f64,
    needed: usize,
}

/// A format of the card's by its number (`DXGI_FORMAT`), as far as targets have them.
fn format(n: f64) -> String {
    let named = match n as u32 {
        1 | 2 => "RGBA32F",
        3 | 4 => "RGBA32 whole numbers",
        9..=14 => "RGBA16",
        15..=18 => "RG32",
        19..=22 => "D32S8",
        23..=25 => "RGB10A2",
        26 => "R11G11B10F",
        27..=32 => "RGBA8",
        33..=38 => "RG16",
        39..=43 => "R32",
        44..=47 => "D24S8",
        48..=52 => "RG8",
        53..=59 => "R16",
        60..=65 => "R8",
        67 => "RGB9E5",
        70..=72 => "BC1",
        73..=75 => "BC2",
        76..=78 => "BC3",
        79..=81 => "BC4",
        82..=84 => "BC5",
        87 | 90 | 91 => "BGRA8",
        94..=96 => "BC6",
        97..=99 => "BC7",
        n => return format!("format {n}"),
    };
    named.into()
}

/// A shape is the same in every session, a number is not: that is the name.
fn shape(r: &Row<10>) -> Option<String> {
    let [_, Some(width), Some(height), Some(depth), Some(mips), Some(of), Some(samples), Some(flags), ..] = r.is else { return None };
    let mut name = format!("{width:.0}x{height:.0}");
    if depth > 1.0 {
        let _ = write!(name, "x{depth:.0}");
    }
    let _ = write!(name, " {}", format(of));
    if mips != 1.0 {
        let _ = write!(name, ", {mips:.0} levels");
    }
    if samples > 1.0 {
        let _ = write!(name, ", {samples:.0} samples");
    }
    let flags = flags as u64;
    name += match (flags & 2 != 0, flags & 1 != 0, flags & 4 != 0) {
        (true, ..) => ", depth",
        (_, true, true) => ", drawn and computed",
        (_, true, _) => ", drawn",
        (.., true) => ", computed",
        _ => ", copied into",
    };
    Some(name)
}

pub(super) fn time(ns: f64) -> String {
    if ns < 90e9 { format!("{:.0} s", ns / 1e9) } else { format!("{:.1} min", ns / 60e9) }
}

/// The middle one of a field since then.
fn usual<const N: usize>(rows: &[Row<N>], at: usize, since: u64) -> f64 {
    middle(rows.iter().filter(|r| r.time >= since).filter_map(|r| r.is[at]).collect())
}

fn least<const N: usize>(rows: &[Row<N>], at: usize, since: u64) -> f64 {
    rows.iter().filter(|r| r.time >= since).filter_map(|r| r.is[at]).fold(f64::NAN, f64::min)
}

impl Summary<'_> {
    pub(super) fn memory(&mut self) {
        let played = self.played();
        let (Some(since), Some(end)) = (played.first().map(|r| r.time), played.last().map(|r| r.time)) else { return };
        self.makers(since);
        self.holes(since);
        self.own_textures(since, end);
        self.sharing(since);
        self.mistakes(since);
        self.geometry(since, end);
    }

    /// Who has it, by the calls that made it. What Windows counts beyond that is the driver's.
    fn makers(&mut self, since: u64) {
        let rows = self.rows("MemoryMaker", ["maker", "card", "card_pieces", "beside", "beside_pieces"]);
        let used = self.j.rows("CardMemory", ["used"]);
        let mut makers: Vec<f64> = rows.iter().filter_map(|r| r.is[0]).collect();
        makers.sort_by(f64::total_cmp);
        makers.dedup();
        if makers.is_empty() {
            return;
        }
        self.title("Who made the card's memory");
        let mut all = 0.0;
        for maker in makers {
            let own: Vec<_> = rows.iter().filter(|r| r.is[0] == Some(maker)).copied().collect();
            let [card, pieces, beside] = [1, 2, 3].map(|at| usual(&own, at, since));
            if !card.is_nan() {
                all += card;
                let name = self.name("maker", maker);
                self.one_of(Part::Makers, name, card / MIB, "MiB", Witness::Has("MemoryMaker"));
                says!(self, "  {:<34} {:>6.0} MiB in {pieces:.0} pieces, and {:.0} MiB beside the card", self.name("maker", maker), card / MIB, beside / MIB);
            }
        }
        let used = usual(&used, 0, since);
        self.state(Part::Makers, "nobody of these: the driver's own", (used - all) / MIB, "MiB");
        says!(self, "  {:<34} {:>6.0} MiB", "nobody of these: the driver's own", (used - all) / MIB);
    }

    fn holes(&mut self, since: u64) {
        let rows = self.rows("CardHoles", ["buffer_heaps", "buffers", "empty_heaps", "ray_heaps", "rays"]);
        let free = self.j.rows("CardPools", ["free"]);
        let buffers = self.rows("Buffers", ["buffers", "bytes", "large", "large_bytes"]);
        if rows.iter().all(|r| r.time < since) {
            return;
        }
        self.title("Reserved but empty");
        let [heaps, used, empty, rays, rays_used] = std::array::from_fn(|at| usual(&rows, at, since) / MIB);
        self.state(Part::Buffers, "heaps for buffers: reserved and empty", heaps - used, "MiB");
        self.state(Part::Buffers, "memory for rays: reserved and empty", rays - rays_used, "MiB");
        self.state(Part::Card, "heaps for the files' textures: reserved and empty", usual(&free, 0, since) / MIB, "MiB");
        says!(self, "  heaps for buffers: {:.0} of {heaps:.0} MiB, {empty:.0} of it in heaps with nothing in them", heaps - used);
        says!(self, "  memory for rays: {:.0} of {rays:.0} MiB", rays - rays_used);
        says!(self, "  heaps for the files' textures: {:.0} MiB", usual(&free, 0, since) / MIB);
        let [count, _, large, bytes] = std::array::from_fn(|at| usual(&buffers, at, since));
        if !count.is_nan() {
            says!(self, "The engine has {count:.0} buffers; {large:.0} of 4 MiB and more have {:.0} MiB together.", bytes / MIB);
        }
    }

    /// Every texture the session has a record of, by its number.
    fn textures_there(&mut self) -> HashMap<u64, Texture> {
        let rows = self.rows("Target", ["target", "width", "height", "depth", "mips", "format", "samples", "flags", "bytes", "used"]);
        let gone = self.rows("TargetGone", ["target", "bytes", "lived", "idle"]);
        let mut all: HashMap<u64, Texture> = HashMap::new();
        for r in &rows {
            let (Some(id), Some(bytes), Some(name)) = (r.is[0], r.is[8], shape(r)) else { continue };
            all.entry(id as u64).and_modify(|t| t.bytes = bytes).or_insert(Texture { name, bytes, came: r.time, gone: None });
        }
        for r in &gone {
            if let Some(t) = r.is[0].and_then(|id| all.get_mut(&(id as u64))) {
                t.gone = Some(r.time);
            }
        }
        all
    }

    fn own_textures(&mut self, since: u64, end: u64) {
        let totals = self.rows("Targets", ["targets", "bytes", "idle", "idle_bytes", "unsure", "unsure_bytes", "freed", "freed_bytes", "needed", "needed_bytes"]);
        let looks = self.rows("TargetLook", ["target", "answer", "bytes", "age", "idle", "first", "last", "begins", "lists", "frames", "aside", "stays"]);
        let turns = self.rows("TargetIdle", ["target", "answer", "bytes", "idle", "idle_frames"]);
        let all = self.textures_there();
        if totals.iter().all(|r| r.time < since) {
            return;
        }
        self.title("The engine's own textures: what could go (a dry run, nothing was freed)");
        let of = |at| (usual(&totals, at, since), least(&totals, at, since));
        let ((count, _), (bytes, _), (idle, _), (idle_bytes, idle_least)) = (of(0), of(1), of(2), of(3));
        let ((unsure, _), (unsure_bytes, unsure_least)) = (of(4), of(5));
        self.state(Part::Targets, "usually there", count, "count");
        self.state(Part::Targets, "usually there, with", bytes / MIB, "MiB");
        self.state(Part::Targets, "unused for 300 frames and could go", idle_bytes / MIB, "MiB");
        self.state(Part::Targets, "unused but unsure", unsure_bytes / MIB, "MiB");
        says!(self, "There are usually {count:.0}, with {:.0} MiB. Of these nothing had used for 300 frames:", bytes / MIB);
        says!(self, "  {idle:4.0} with {:5.0} MiB (never less than {:.0}) that could go", idle_bytes / MIB, idle_least / MIB);
        says!(self, "  {unsure:4.0} with {:5.0} MiB (never less than {:.0}) that are unsure: a view that stays shows them, and not every use of it is heard", unsure_bytes / MIB, unsure_least / MIB);
        if let Some([.., freed, freed_bytes, needed, needed_bytes]) = grown(&totals, since) {
            self.events(Part::Targets, "became idle", freed, Witness::Has("Targets"));
            self.events(Part::Targets, "idle and needed again", needed, Witness::Has("Targets"));
            let after = middle(turns.iter().filter(|r| r.time >= since && r.is[1] == Some(NEEDED)).filter_map(|r| r.is[3]).collect());
            let after = if after.is_nan() { String::new() } else { format!(", usually after {}", time(after)) };
            says!(self, "{freed:.0} times one became idle ({:.0} MiB), {needed:.0} times one of them was needed again after all ({:.0} MiB){after}.", freed_bytes / MIB, needed_bytes / MIB);
        }
        // (A look at each is some seconds after the last one, and all of one are within a second.)
        let mut each: Vec<(u64, [f64; 4])> = Vec::new();
        for r in looks.iter().filter(|r| (since..=end).contains(&r.time) && r.is[1] != Some(SHOWN)) {
            if each.last().is_none_or(|last| r.time > last.0 + 1_000_000_000) {
                each.push((r.time, [0.0; 4]));
            }
            let sums = &mut each.last_mut().unwrap().1;
            UNUSED.iter().zip(sums).filter(|(least, _)| r.is[4] >= Some(**least)).for_each(|(_, sum)| *sum += r.is[2].unwrap_or(0.0));
        }
        if !each.is_empty() {
            says!(self, "How long they are unused, and whether they came back after that (those of 1 MiB and more; usually, and at the end):");
            for (at, least) in UNUSED.into_iter().enumerate() {
                let back = turns.iter().filter(|r| r.time >= since && r.is[1] == Some(NEEDED) && r.is[3] >= Some(least));
                let (count, bytes) = back.fold((0, 0.0), |(n, all), r| (n + 1, all + r.is[2].unwrap_or(0.0)));
                let (usual, last) = (middle(each.iter().map(|look| look.1[at]).collect()), each[each.len() - 1].1[at]);
                says!(self, "  {:>7} and longer: {:5.0} MiB, {:5.0} at the end; {count} times one of any size was needed after that ({:.0} MiB)", time(least), usual / MIB, last / MIB, bytes / MIB);
            }
        }
        // As it was at the end of the world, each with its last look.
        let mut last: HashMap<u64, [Option<f64>; 12]> = HashMap::new();
        looks.iter().filter(|r| r.time <= end).for_each(|r| _ = r.is[0].map(|id| last.insert(id as u64, r.is)));
        let there = |t: &Texture, at: u64| t.came <= at && t.gone.is_none_or(|gone| gone > at);
        let mut again: HashMap<u64, usize> = HashMap::new();
        turns.iter().filter(|r| r.is[1] == Some(NEEDED)).for_each(|r| *again.entry(r.is[0].unwrap_or(0.0) as u64).or_default() += 1);
        let mut groups: HashMap<(&str, u64), Group> = HashMap::new();
        let (mut small, mut small_bytes) = (0, 0.0);
        let mut smaller: HashMap<&str, (f64, usize)> = HashMap::new();
        for (id, t) in all.iter().filter(|(_, t)| there(t, end)) {
            let Some(look) = last.get(id).filter(|_| t.bytes >= LARGE) else {
                (small, small_bytes) = (small + 1, small_bytes + t.bytes);
                let sum = smaller.entry(&t.name).or_default();
                *sum = (sum.0 + t.bytes, sum.1 + 1);
                continue;
            };
            let g = groups.entry((&t.name, look[1].unwrap_or(0.0) as u64)).or_default();
            (g.bytes, g.count, g.needed) = (g.bytes + t.bytes, g.count + 1, g.needed + again.get(id).copied().unwrap_or(0));
            (g.age, g.idle) = (g.age.max(look[3].unwrap_or(0.0)), g.idle.max(look[4].unwrap_or(0.0)));
        }
        let mut groups: Vec<_> = groups.into_iter().collect();
        groups.sort_by(|a, b| b.1.bytes.total_cmp(&a.1.bytes).then(a.0.cmp(&b.0)));
        if !groups.is_empty() {
            says!(self, "Each of 10 MB and more at the end: MiB together, how many, the shape, the answer, the oldest one's age, the longest one is unused:");
        }
        for ((name, answer), g) in groups.iter().take(LINES) {
            let needed = if g.needed > 0 { format!("; idle and needed again {} times", g.needed) } else { String::new() };
            says!(self, "  {:5.0}  {:3} x {name}: {}; there {}, unused {}{needed}", g.bytes / MIB, g.count, self.name("answer", *answer as f64), time(g.age), time(g.idle));
        }
        if small > 0 {
            says!(self, "  {:5.0}  {small:3} smaller ones, most of all:", small_bytes / MIB);
            let mut smaller: Vec<_> = smaller.into_iter().collect();
            smaller.sort_by(|a, b| b.1.0.total_cmp(&a.1.0).then(a.0.cmp(b.0)));
            for (name, (bytes, count)) in smaller.iter().take(SMALL) {
                says!(self, "    {:5.0}  {count:3} x {name}", bytes / MIB);
            }
        }
        self.grew(since, end, &all, &last);
        self.missing.push("memory: uses of a texture that a program takes by a number out of the game's data, uses of a buffer by the number of a view out of that data (each large one says whether there are such views), and when a structure for rays or a file's texture was last used".into());
    }

    /// What is there at the end and was not a minute after the world came, shape by shape: a texture that only took another's place is no growth.
    fn grew(&mut self, since: u64, end: u64, all: &HashMap<u64, Texture>, last: &HashMap<u64, [Option<f64>; 12]>) {
        let large = self.rows("LargeBuffer", ["buffer", "bytes", "there", "lived"]);
        let from = since + MINUTE;
        if end < from + MINUTE {
            return;
        }
        let mut groups: HashMap<String, Group> = HashMap::new();
        for (id, t) in all {
            let [before, after] = [from, end].map(|at| t.came <= at && t.gone.is_none_or(|gone| gone > at));
            if before != after {
                let (g, sign) = (groups.entry(t.name.clone()).or_default(), if after { 1 } else { -1 });
                (g.bytes, g.count) = (g.bytes + sign as f64 * t.bytes, g.count + sign);
                g.idle = g.idle.max(last.get(id).filter(|_| after).and_then(|look| look[4]).unwrap_or(0.0));
            }
        }
        // (Each comes and goes by its address: what is open at a moment is there.)
        for r in &large {
            let (Some(bytes), Some(there), true) = (r.is[1], r.is[2], (from..=end).contains(&r.time)) else { continue };
            let (g, sign) = (groups.entry(format!("buffer of {:.0} MiB", bytes / MIB)).or_default(), if there > 0.0 { 1 } else { -1 });
            (g.bytes, g.count) = (g.bytes + sign as f64 * bytes, g.count + sign);
        }
        let less = groups.values().filter(|g| g.bytes < 0.0).map(|g| g.bytes).sum::<f64>();
        let mut groups: Vec<_> = groups.into_iter().filter(|(_, g)| g.bytes >= MIB).collect();
        let net = groups.iter().map(|g| g.1.bytes).sum::<f64>() + less;
        self.state(Part::Card, "of targets and large buffers: came after the first minute and stayed", net / MIB, "MiB");
        groups.sort_by(|a, b| b.1.bytes.total_cmp(&a.1.bytes).then(a.0.cmp(&b.0)));
        self.title("What came after the world's first minute and did not go again");
        if groups.is_empty() {
            says!(self, "Nothing of the engine's own textures, and no large buffer.");
        }
        for (name, g) in groups.iter().take(TOLD) {
            let unused = if g.idle >= 10e9 { format!("; one is unused for {}", time(g.idle)) } else { String::new() };
            says!(self, "  {:+5.0} MiB  {:+3} x {name}{unused}", g.bytes / MIB, g.count);
        }
        if groups.len() > TOLD {
            says!(self, "  {:+5.0} MiB  in {} other shapes", groups[TOLD..].iter().map(|g| g.1.bytes).sum::<f64>() / MIB, groups.len() - TOLD);
        }
        if less <= -MIB {
            says!(self, "  {:+5.0} MiB  of shapes there are fewer of now", less / MIB);
        }
        // Given up, and one of the same shape made soon after: that was for nothing.
        let mut came: HashMap<&str, Vec<u64>> = HashMap::new();
        all.values().for_each(|t| came.entry(&t.name).or_default().push(t.came));
        let anew = all.values().filter(|t| t.gone.is_some_and(|gone| gone >= since && came[&*t.name].iter().any(|&at| at > t.came && at + 2_000_000_000 >= gone && at <= gone + MINUTE)));
        let (count, bytes) = anew.fold((0, 0.0), |(n, all), t| (n + 1, all + t.bytes));
        if count > 0 {
            says!(self, "{count} textures of the engine's went, and one of the same shape came within a minute ({:.0} MiB in all).", bytes / MIB);
        }
    }

    /// Geometry, and everything else in buffers.
    fn geometry(&mut self, since: u64, end: u64) {
        let kinds = self.rows("BufferKind", ["what", "pieces", "bytes", "beside", "alone", "idle_10", "idle_60", "idle_180", "never", "came_bytes", "went_bytes"]);
        let uses = self.rows("BufferUse", ["what", "ranges", "pieces", "bytes", "wide"]);
        let sizes = self.rows("BufferSize", ["what", "least", "pieces", "bytes", "idle_60"]);
        let looks = self.rows("LargeBufferLook", ["buffer", "bytes", "what", "bound", "alone", "uses", "age", "idle", "touched", "program_high", "program_low"]);
        let rays = self.rows("RayStructures", ["structures", "bytes", "beside", "small", "bare", "dealt"]);
        let within = |time: u64| (since..=end).contains(&time);
        if !kinds.iter().any(|r| within(r.time)) {
            return;
        }
        self.title("Geometry and other buffers (no byte counted twice)");
        says!(self, "Unused is what nobody heard a use of, in one watched frame a second. A program that takes the number of a view out of the game's data is not heard.");
        for what in 0..64 {
            let own: Vec<_> = kinds.iter().filter(|r| within(r.time) && r.is[0] == Some(f64::from(what))).copied().collect();
            let (Some(first), Some(last)) = (own.iter().find(|r| r.time >= since + MINUTE).or(own.first()), own.last()) else { continue };
            let of = |at: usize| usual(&own, at, since) / MIB;
            let of_end = |at: usize| last.is[at].unwrap_or(0.0) / MIB;
            if of(2) < 0.5 && of_end(2) < 0.5 {
                continue;
            }
            let group = self.name("group", f64::from(what));
            self.one_of(Part::Buffers, group.clone(), of(2), "MiB", Witness::Has("BufferKind"));
            self.one_of(Part::Buffers, format!("{group}, unused for 180 s"), of(7), "MiB", Witness::Has("BufferKind"));
            says!(
                self,
                "  {}: {:.0} MiB in {:.0} pieces ({:.0} beside the card, {:.0} the card's alone); after the first minute {:.0}, at the end {:.0}",
                self.name("group", f64::from(what)), of(2), usual(&own, 1, since), of(3), of(4), first.is[2].unwrap_or(0.0) / MIB, of_end(2)
            );
            says!(
                self,
                "    unused for 10 s {:.0}, 60 s {:.0}, 180 s {:.0} (at the end {:.0}); never used {:.0}. Came {:.0} MiB, went {:.0}",
                of(5), of(6), of(7), of_end(7), of(8), (last.is[9].unwrap_or(0.0) - first.is[9].unwrap_or(0.0)) / MIB, (last.is[10].unwrap_or(0.0) - first.is[10].unwrap_or(0.0)) / MIB
            );
        }
        if uses.iter().any(|r| within(r.time)) {
            says!(self, "What a frame uses of them:");
        }
        for what in 0..64 {
            let own: Vec<_> = uses.iter().filter(|r| within(r.time) && r.is[0] == Some(f64::from(what))).copied().collect();
            if own.is_empty() {
                continue;
            }
            let of = |at: usize| usual(&own, at, since);
            says!(self, "  {}: {:.0} MiB of {:.0} pieces, in {:.0} stretches ({:.0} too wide to say), in {} frames", self.name("use", f64::from(what)), of(3) / MIB, of(2), of(1), of(4), own.len());
        }
        // What grew, by size: each class a minute after the world came, and at the end.
        let mut classes: HashMap<(u64, u64), [Option<[f64; 3]>; 2]> = HashMap::new();
        for r in sizes.iter().filter(|r| within(r.time)) {
            let is = r.is.map(|n| n.unwrap_or(0.0));
            let of = classes.entry((is[0] as u64, is[1] as u64)).or_default();
            if r.time >= since + MINUTE && of[0].is_none() {
                of[0] = Some([is[2], is[3], is[4]]);
            }
            of[1] = Some([is[2], is[3], is[4]]);
        }
        let mut classes: Vec<_> = classes.into_iter().filter_map(|(of, [first, last])| Some((of, first?, last?))).collect();
        classes.sort_by(|a, b| (b.2[1] - b.1[1]).total_cmp(&(a.2[1] - a.1[1])).then(a.0.cmp(&b.0)));
        classes.retain(|(_, first, last)| (last[1] - first[1]).abs() >= MIB);
        if !classes.is_empty() {
            says!(self, "What grew or shrank after the first minute, by what it is for and its size:");
        }
        for ((what, least), first, last) in classes.iter().take(TOLD) {
            says!(
                self,
                "  {:+5.0} MiB  {}, {} KiB and more each: {:.0} to {:.0} MiB in {:.0} pieces, {:.0} of it unused for a minute",
                (last[1] - first[1]) / MIB, self.name("group", *what as f64), least >> 10, first[1] / MIB, last[1] / MIB, last[0], last[2] / MIB
            );
        }
        let mut large: HashMap<u64, Row<11>> = HashMap::new();
        looks.iter().filter(|r| r.time <= end).for_each(|r| _ = large.insert(r.is[0].unwrap_or(0.0) as u64, *r));
        let newest = large.values().map(|r| r.time).max().unwrap_or(0);
        // (One look at all of them is over within a second: who is not in the last one is gone.)
        let mut large: Vec<_> = large.into_values().filter(|r| r.time + 1_000_000_000 >= newest).collect();
        large.sort_by(|a, b| b.is[1].partial_cmp(&a.is[1]).unwrap_or(std::cmp::Ordering::Equal).then(a.is[0].partial_cmp(&b.is[0]).unwrap_or(std::cmp::Ordering::Equal)));
        let (makers, changes, numbered) = (self.askers(), self.rewritten(), self.numbered());
        if !large.is_empty() {
            says!(self, "Each of 4 MiB and more at the end: MiB, what it is for, how much of it was ever used and for what, its age, for how long unused:");
        }
        for r in large.iter().take(LINES) {
            let is = r.is.map(|n| n.unwrap_or(0.0));
            let uses: Vec<String> = (0..32).filter(|bit| is[5] as u64 >> bit & 1 == 1).map(|bit| self.name("use", f64::from(bit))).collect();
            let uses = if uses.is_empty() { "nobody heard of a use".into() } else { uses.join(", ") };
            let program = (is[9] as u64) << 32 | is[10] as u64;
            let program = if program == 0 { String::new() } else { format!("; program {program:016x}") };
            let alone = if is[4] > 0.0 { ", the card's alone" } else { "" };
            says!(self, "  {:5.0}  {}{alone} (bits {:#x}): {:.0} % used: {uses}; there {}, unused {}{program}", is[1] / MIB, self.name("group", is[2]), is[3] as u64, is[8], time(is[6]), time(is[7]));
            let at = is[0] as u64;
            let numbered = numbered.get(&at).filter(|_| is[5] == 0.0);
            for line in [makers.get(&at), changes.get(&at), numbered].into_iter().flatten() {
                says!(self, "           {line}");
            }
        }
        if rays.iter().any(|r| within(r.time)) {
            let of = |at: usize| usual(&rays, at, since) / MIB;
            self.state(Part::Buffers, "structures for rays", of(1), "MiB");
            says!(
                self,
                "Structures for rays: {:.0} with {:.0} MiB, and {:.0} beside them; {:.0} made smaller, {:.0} not built, {:.0} in the engine's own stretch.",
                usual(&rays, 0, since), of(1), of(2), of(3), of(4), of(5)
            );
        }
    }

    /// What would have gone wrong with less memory, and what did where Tequila really gave some back.
    fn mistakes(&mut self, since: u64) {
        let frees = self.rows("WrongFree", ["target", "bytes", "idle", "idle_frames", "begins", "aside", "really", "took"]);
        let plans = self.rows("SharePlan", ["plan", "textures", "bytes", "places", "need", "frames", "wrong", "wrong_bytes", "barred", "barred_bytes"]);
        let shares = self.rows("WrongShare", ["plan", "target", "other", "bytes", "why", "held"]);
        let copies = self.rows("DepthCopies", ["made", "again", "went", "went_bytes", "refused"]);
        let all = self.textures_there();
        let name = |id: Option<f64>| id.and_then(|id| all.get(&(id as u64))).map_or("a texture nobody knows", |t| &*t.name);
        let (really, paper): (Vec<_>, Vec<_>) = frees.into_iter().filter(|r| r.time >= since).partition(|r| r.is[6] > Some(0.0));
        if plans.iter().all(|r| r.time < since) {
            return;
        }
        // (What a use does first: read, or written in some way, or nobody knows.)
        let sums = |rows: &[&Row<8>]| {
            let mut sums = [(0, 0.0); 3];
            for r in rows {
                let sum = &mut sums[match r.is[4] { Some(3.0) => 0, Some(0.0 | 1.0) => 1, _ => 2 }];
                *sum = (sum.0 + 1, sum.1 + r.is[1].unwrap_or(0.0) / MIB);
            }
            sums
        };
        let says = |[read, written, unknown]: [(usize, f64); 3]| {
            format!("{} read what was in it ({:.0} MiB: a wrong picture), {} cleared it or wrote it first ({:.0} MiB: only time lost, if all of it is written), {} unknown ({:.0} MiB)", read.0, read.1, written.0, written.1, unknown.0, unknown.1)
        };
        // In a menu or on the map nobody uses the world's textures. That is no sign that one could go, so the time there does not count.
        let mut closed: Vec<(u64, u64)> = Vec::new();
        let mut open = None;
        for r in self.rows("Moment", ["in_a_menu", "loading"]) {
            match (open, r.is.iter().any(|n| *n > Some(0.0))) {
                (None, true) => open = Some(r.time),
                (Some(from), false) => (_, open) = (closed.push((from, r.time)), None),
                _ => {}
            }
        }
        closed.extend(open.map(|from| (from, u64::MAX)));
        let menus = |r: &Row<8>| {
            let from = r.time.saturating_sub(r.is[2].unwrap_or(0.0) as u64);
            closed.iter().map(|&(a, b)| b.min(r.time).saturating_sub(a.max(from))).sum::<u64>() as f64
        };
        self.title("Mistakes on paper: if unused textures had been freed (nothing was)");
        let during = paper.iter().filter(|r| menus(r) > 0.0).count();
        says!(self, "Time in a menu or on the map does not count as unused. {during} of {} came back after one.", paper.len());
        for least in [0.0].into_iter().chain(UNUSED) {
            let own: Vec<_> = paper.iter().filter(|r| r.is[2].unwrap_or(0.0) - menus(r) >= least).collect();
            let after = if least == 0.0 { "300 frames, menus and all".into() } else { time(least) };
            says!(self, "  freed after {after}: {} would have been needed again. {}", own.len(), says(sums(&own)));
        }
        // By shape, of those that would have been seen.
        let mut worst: HashMap<&str, (usize, f64, f64)> = HashMap::new();
        for r in paper.iter().filter(|r| r.is[4] == Some(3.0)) {
            let sum = worst.entry(name(r.is[0])).or_default();
            *sum = (sum.0 + 1, sum.1 + r.is[1].unwrap_or(0.0), sum.2.max(r.is[2].unwrap_or(0.0)));
        }
        let mut worst: Vec<_> = worst.into_iter().collect();
        worst.sort_by(|a, b| b.1.1.total_cmp(&a.1.1).then(a.0.cmp(b.0)));
        if !worst.is_empty() {
            says!(self, "The wrong pictures by shape (times, MiB together, the longest it was unused before):");
        }
        for (name, (count, bytes, idle)) in worst.iter().take(SMALL) {
            says!(self, "  {count:4} x {name}: {:.0} MiB, {}", bytes / MIB, time(*idle));
        }
        self.title("Mistakes on paper: if textures had shared memory (none did)");
        for (plan, said) in [(0.0, "only what is cleared first"), (1.0, "also what is written first")] {
            let own: Vec<_> = plans.iter().filter(|r| r.time >= since && r.is[0] == Some(plan)).copied().collect();
            let Some(last) = own.last().map(|r| r.is.map(|n| n.unwrap_or(0.0))) else { continue };
            let saved = middle(own.iter().filter_map(|r| Some((r.is[2]? - r.is[4]?) / MIB)).collect());
            says!(
                self,
                "Plan with {said}: at the end {:.0} textures with {:.0} MiB in {:.0} places of {:.0} MiB: {:.0} MiB saved (usually {saved:.0}). Held against {:.0} frames.",
                last[1], last[2] / MIB, last[3], last[4] / MIB, (last[2] - last[4]) / MIB, last[5]
            );
            let own: Vec<_> = shares.iter().filter(|r| r.is[0] == Some(plan)).collect();
            says!(self, "  {} mistakes, {:.0} MiB; {:.0} textures with {:.0} MiB may not share any more", own.len(), last[7] / MIB, last[8], last[9] / MIB);
            let mut by_why: HashMap<u64, (usize, f64, f64)> = HashMap::new();
            for r in &own {
                let sum = by_why.entry(r.is[4].unwrap_or(0.0) as u64).or_default();
                *sum = (sum.0 + 1, sum.1 + r.is[3].unwrap_or(0.0), sum.2.max(r.is[5].unwrap_or(0.0)));
            }
            let mut by_why: Vec<_> = by_why.into_iter().collect();
            by_why.sort_unstable_by_key(|w| w.0);
            for (why, (count, bytes, held)) in by_why {
                says!(self, "    {count:4} x {} ({:.0} MiB; one had gone well for {held:.0} frames before)", self.name("why", why as f64), bytes / MIB);
            }
            if let Some(r) = own.last() {
                let with = if r.is[2] > Some(0.0) { format!(" with {}", name(r.is[2])) } else { String::new() };
                let (at, held) = (self.clock(r.time), r.is[5].unwrap_or(0.0));
                says!(self, "    the last one at {at}: {}{with}, after {held:.0} good frames", name(r.is[1]));
            }
        }
        says!(self, "Only one frame a second is watched, and a program that takes a texture by a number is not heard: there can be more mistakes than these.");
        self.title("Memory Tequila really gave back");
        if let Some([made, again, went, bytes, refused]) = grown(&copies, since) {
            says!(self, "Depth copies: {made:.0} made, {again:.0} of them again; {went:.0} went ({:.0} MiB); {refused:.0} times there was no memory for one.", bytes / MIB);
        }
        if really.is_empty() {
            says!(self, "No texture was given back and then needed again.");
        } else {
            let took = really.iter().filter_map(|r| r.is[7]).sum::<f64>() / 1e6;
            says!(self, "{} textures were given back and then needed again: {}. Making them anew took {took:.1} ms.", really.len(), says(sums(&really.iter().collect::<Vec<_>>())));
        }
    }

    /// Which are never needed at the same time.
    fn sharing(&mut self, since: u64) {
        let fields = ["lists", "used", "used_bytes", "unused_bytes", "sure_bytes", "sure_need", "maybe_bytes", "maybe_need", "kept_bytes", "aside_bytes", "stays_bytes"];
        let rows: Vec<_> = self.rows("TargetShare", fields).into_iter().filter(|r| r.time >= since && r.is[1] > Some(0.0)).collect();
        if rows.is_empty() {
            return;
        }
        self.title("The engine's own textures: which could share memory");
        let of = |at: usize| usual(&rows, at, since) / MIB;
        let saves = |all: usize, need: usize| {
            let each: Vec<f64> = rows.iter().filter_map(|r| Some((r.is[all]? - r.is[need]?) / MIB)).collect();
            let mut sorted = each.clone();
            sorted.sort_by(f64::total_cmp);
            (sorted.get(sorted.len() / 10).copied().unwrap_or(f64::NAN), middle(each))
        };
        says!(self, "{} frames were watched, one a second at the most. A usual one has {:.0} lists and uses {:.0} textures with {:.0} MiB; {:.0} MiB are not used in it.", rows.len(), usual(&rows, 0, since), usual(&rows, 1, since), of(2), of(3));
        let (sure, maybe) = (saves(4, 5), saves(6, 7));
        self.state(Part::Targets, "sharing could save (only what is cleared first)", sure.1, "MiB");
        self.state(Part::Targets, "sharing could save (also what is written first)", maybe.1, "MiB");
        says!(self, "  cleared before anything else: {:.0} MiB, and {:.0} are needed at a time: {:.0} could be saved, {:.0} or more in nine frames of ten", of(4), of(5), sure.1, sure.0);
        says!(self, "  with those that are written first: {:.0} MiB, and {:.0} at a time: {:.0} at the most, if nothing old shows through", of(6), of(7), maybe.1);
        says!(self, "  no candidates: {:.0} MiB that keep something from frame to frame or begin in an unknown way, {:.0} MiB that work beside the main queue has", of(8), of(9));
        says!(self, "Of the candidates, {:.0} MiB are shown by a view that stays: a use nobody heard could lie outside of what is counted here.", of(10));
    }
}

#[cfg(test)]
mod tests {
    use crate::UNKNOWN;
    use crate::kinds::{BufferKind, BufferSize, BufferUse, Buffers, CardHoles, DepthCopies, LargeBuffer, LargeBufferLook, MemoryMaker, Moment, RayStructures, SharePlan, Target, TargetGone, TargetIdle, TargetLook, TargetShare, Targets, WrongFree, WrongShare};
    use crate::file::tests::raw;
    use crate::summary::of;
    use crate::summary::tests::session;

    const S: u64 = 1_000_000_000;
    const M: u64 = 1 << 20;

    #[test]
    fn memory_thing_by_thing() {
        let target = |id, width, format, flags, mib| Target { target: id, width, height: width / 2, depth: 1, mips: 1, format, samples: 1, flags, bytes: mib * M, used: 5 };
        let look = |id, answer, mib, age: u64, idle: u64| TargetLook {
            target: id, answer, bytes: mib * M, age: age * S, idle: idle * S, first: f64::NAN, last: f64::NAN, begins: UNKNOWN, lists: 0, frames: 9, aside: 0, stays: 0,
        };
        let totals = |idle: u64, freed, needed| Targets { targets: 5, bytes: 200 * M, idle, idle_bytes: 40 * idle * M, unsure: 1, unsure_bytes: 30 * M, freed, freed_bytes: 40 * freed * M, needed, needed_bytes: 40 * needed * M };
        let share = |need| TargetShare { lists: 80, used: 4, used_bytes: 160 * M, unused_bytes: 40 * M, sure_bytes: 100 * M, sure_need: need * M, maybe_bytes: 120 * M, maybe_need: 50 * M, kept_bytes: 30 * M, aside_bytes: 10 * M, stays_bytes: 20 * M };
        let free = |id, mib, idle: u64, begins, really| WrongFree { target: id, bytes: mib * M, idle: idle * S, idle_frames: 400, begins, aside: 0, really, took: if really == 1 { 3_000_000 } else { UNKNOWN } };
        let moment = |in_a_menu| Moment { hour: 9, minute: 0, weather: 1, next_weather: 1, turned: 0.0, in_a_menu, loading: 0 };
        let plan = |plan, bytes, need, wrong| SharePlan { plan, textures: 9, bytes: bytes * M, places: 2, need: need * M, frames: 50, wrong, wrong_bytes: 16 * wrong * M, barred: wrong, barred_bytes: 16 * wrong * M };
        let kind = |mib, idle, came| BufferKind { what: 1, pieces: 70, bytes: mib * M, beside: M, alone: 30 * M, idle_10: 20 * M, idle_60: 10 * M, idle_180: idle * M, never: 3 * M, came_bytes: came * M, went_bytes: 0 };
        let size = |mib| BufferSize { what: 1, least: 65536, pieces: 12, bytes: mib * M, idle_60: 4 * M };
        let large = LargeBufferLook { buffer: 9 << 32, bytes: 90 * M, what: 4, bound: 0x88, alone: 0, uses: 0b1010, age: 100 * S, idle: 5 * S, touched: 25.0, program_high: 0x34fb51b8, program_low: 0xa0312e82 };
        let more = [
            raw(20 * S, 1, &kind(100, 5, 0)),
            raw(80 * S, 1, &kind(100, 5, 10)),
            raw(180 * S, 1, &kind(140, 9, 60)),
            raw(80 * S, 1, &size(50)),
            raw(180 * S, 1, &size(80)),
            raw(90 * S, 1, &BufferUse { what: 0, ranges: 900, pieces: 40, bytes: 33 * M, wide: 2 }),
            raw(180 * S, 1, &large),
            raw(90 * S, 1, &RayStructures { structures: 800, bytes: 300 * M, beside: 40 * M, small: 100 * M, bare: 0, dealt: 20 * M }),
            raw(S, 1, &target(1, 3840, 10, 1, 64)),
            raw(S, 1, &target(2, 3840, 10, 1, 64)),
            raw(S, 1, &target(3, 2048, 40, 2, 16)),
            raw(S, 1, &target(4, 64, 28, 5, 1)),
            raw(2 * S, 1, &totals(9, 9, 9)),
            raw(20 * S, 1, &totals(1, 10, 9)),
            raw(21 * S, 1, &totals(2, 11, 9)),
            raw(22 * S, 1, &totals(2, 13, 10)),
            raw(22 * S, 1, &TargetIdle { target: 2, answer: 3, bytes: 64 * M, idle: 12 * S, idle_frames: 400 }),
            raw(22 * S, 1, &free(2, 64, 12, 3, 0)),
            raw(32 * S, 1, &moment(1)),
            raw(98 * S, 1, &moment(0)),
            raw(100 * S, 1, &free(3, 16, 70, 1, 0)),
            raw(22 * S, 1, &free(3, 16, 7, UNKNOWN, 0)),
            raw(22 * S, 1, &free(4, 1, 30, 0, 1)),
            raw(22 * S, 1, &DepthCopies { made: 5, again: 0, went: 0, went_bytes: 0, refused: 0 }),
            raw(23 * S, 1, &DepthCopies { made: 8, again: 2, went: 3, went_bytes: 48 * M, refused: 0 }),
            raw(23 * S, 1, &plan(0, 200, 80, 0)),
            raw(24 * S, 1, &plan(0, 184, 80, 1)),
            raw(24 * S, 1, &WrongShare { plan: 0, target: 3, other: 1, bytes: 16 * M, why: 4, held: 7 }),
            raw(23 * S, 1, &share(70)),
            raw(24 * S, 1, &share(40)),
            raw(25 * S, 1, &share(60)),
            raw(30 * S, 1, &MemoryMaker { maker: 1, card: 5000 * M, card_pieces: 70, beside: 300 * M, beside_pieces: 4 }),
            raw(30 * S, 1, &CardHoles { buffer_heaps: 1000 * M, buffers: 900 * M, empty_heaps: 32 * M, ray_heaps: 600 * M, rays: 450 * M }),
            raw(30 * S, 1, &Buffers { buffers: 7000, bytes: 1, large: 3, large_bytes: 50 * M }),
            raw(40 * S, 1, &LargeBuffer { buffer: 9 << 32, bytes: 8 * M, there: 1, lived: 0 }),
            // After the first minute: two of a shape, one of them in the place of number 3; one that goes again; a buffer.
            raw(100 * S, 1, &TargetGone { target: 3, bytes: 16 * M, lived: 99 * S, idle: S }),
            raw(101 * S, 1, &target(5, 2048, 40, 2, 16)),
            raw(102 * S, 1, &target(6, 2048, 40, 2, 16)),
            raw(103 * S, 1, &target(7, 512, 54, 4, 2)),
            raw(110 * S, 1, &TargetGone { target: 7, bytes: 2 * M, lived: 7 * S, idle: S }),
            raw(120 * S, 1, &LargeBuffer { buffer: 5 << 32, bytes: 24 * M, there: 1, lived: 0 }),
            raw(180 * S, 1, &look(1, 1, 64, 179, 150)),
            raw(180 * S, 1, &look(2, 0, 64, 179, 0)),
            raw(180 * S, 1, &look(5, 2, 16, 79, 11)),
            raw(180 * S, 1, &look(6, 2, 16, 78, 40)),
        ];
        let text = of(&session(&more, true));
        for said in [
            "maker 1                              5000 MiB in 70 pieces, and 300 MiB beside the card",
            "heaps for buffers: 100 of 1000 MiB, 32 of it in heaps with nothing in them",
            "memory for rays: 150 of 600 MiB",
            "The engine has 7000 buffers; 3 of 4 MiB and more have 50 MiB together.",
            "There are usually 5, with 200 MiB.",
            "2 with    80 MiB (never less than 40) that could go",
            "1 with    30 MiB (never less than 30) that are unsure",
            "4 times one became idle (160 MiB), 1 times one of them was needed again after all (40 MiB), usually after 12 s.",
            "64    1 x 3840x1920 RGBA16, drawn: answer 1; there 3.0 min, unused 2.5 min",
            "64    1 x 3840x1920 RGBA16, drawn: answer 0; there 3.0 min, unused 0 s; idle and needed again 1 times",
            "32    2 x 2048x1024 R32, depth: answer 2; there 79 s, unused 40 s",
            "1    1 smaller ones, most of all:",
            "1    1 x 64x32 RGBA8, drawn and computed",
            "10 s and longer:    96 MiB,    96 at the end; 1 times one of any size was needed after that (64 MiB)",
            "2.0 min and longer:    64 MiB,    64 at the end; 0 times one of any size was needed after that (0 MiB)",
            "+24 MiB   +1 x buffer of 24 MiB",
            "+16 MiB   +1 x 2048x1024 R32, depth; one is unused for 40 s",
            "1 textures of the engine's went, and one of the same shape came within a minute (16 MiB in all).",
            "Time in a menu or on the map does not count as unused. 1 of 3 came back after one.",
            "freed after 300 frames, menus and all: 3 would have been needed again. 1 read what was in it (64 MiB: a wrong picture), 1 cleared it or wrote it first (16 MiB: only time lost, if all of it is written), 1 unknown (16 MiB)",
            "freed after 10 s: 1 would have been needed again. 1 read what was in it (64 MiB",
            "freed after 60 s: 0 would have been needed again. 0 read what was in it (0 MiB",
            "1 x 3840x1920 RGBA16, drawn: 64 MiB, 12 s",
            "Plan with only what is cleared first: at the end 9 textures with 184 MiB in 2 places of 80 MiB: 104 MiB saved (usually 120). Held against 50 frames.",
            "1 mistakes, 16 MiB; 1 textures with 16 MiB may not share any more",
            "1 x why 4 (16 MiB; one had gone well for 7 frames before)",
            "2048x1024 R32, depth with 3840x1920 RGBA16, drawn, after 7 good frames",
            "Depth copies: 3 made, 2 of them again; 3 went (48 MiB); 0 times there was no memory for one.",
            "1 textures were given back and then needed again: 0 read what was in it (0 MiB: a wrong picture), 1 cleared it or wrote it first (1 MiB: only time lost, if all of it is written), 0 unknown (0 MiB). Making them anew took 3.0 ms.",
            "group 1: 100 MiB in 70 pieces (1 beside the card, 30 the card's alone); after the first minute 100, at the end 140",
            "unused for 10 s 20, 60 s 10, 180 s 5 (at the end 9); never used 3. Came 50 MiB, went 0",
            "use 0: 33 MiB of 40 pieces, in 900 stretches (2 too wide to say), in 1 frames",
            "+30 MiB  group 1, 64 KiB and more each: 50 to 80 MiB in 12 pieces, 4 of it unused for a minute",
            "90  group 4 (bits 0x88): 25 % used: use 1, use 3; there 1.7 min, unused 5 s; program 34fb51b8a0312e82",
            "Structures for rays: 800 with 300 MiB, and 40 beside them; 100 made smaller, 0 not built, 20 in the engine's own stretch.",
            "3 frames were watched, one a second at the most. A usual one has 80 lists and uses 4 textures with 160 MiB; 40 MiB are not used in it.",
            "cleared before anything else: 100 MiB, and 60 are needed at a time: 40 could be saved, 30 or more in nine frames of ten",
            "with those that are written first: 120 MiB, and 50 at a time: 70 at the most",
        ] {
            assert!(text.contains(said), "{said}\n\n{text}");
        }
        assert!(!text.contains("512x256") && !text.contains("NaN") && !text.contains("Everything else"), "{text}");
        assert!(!of(&session(&[], true)).contains("dry run"), "nobody asked for it");
    }
}
