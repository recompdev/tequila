use super::*;
use crate::clean::{check, text};
use crate::run::{Memory, run as compute, run_by_waves};

/// A driver that starts the threads one after the other, as these tests run them.
const OPTIONS: Options = Options { threads_in_quads: false, threads_in_line: false, ..crate::write::dxil::tests::OPTIONS };

/// A driver that starts a group of one axis in the order of its numbers.
const IN_LINE: Options = Options { threads_in_line: true, ..OPTIONS };

fn head(threads: [u32; 3], wave: u32) -> String {
    format!(
        "
program {{ stage: Compute {{ threads: {threads:?} }}, wave: {wave} }}
r0 = {{ class: Write, shape: Bytes, element: None, channels: 0, bound: Root {{ slot: 0 }} }}
%0 = Input(GroupIndex) : u32
%1 = Input(ThreadInGroup(0)) : u32
%2 = Input(ThreadInGroup(1)) : u32
%3 = Input(ThreadInGroup(2)) : u32
%4 = Input(DispatchThread(0)) : u32
%5 = Input(DispatchThread(1)) : u32
%6 = Input(DispatchThread(2)) : u32
"
    )
}

/// Each thread stores, at four times its number, all it knows of itself and
/// `word`.
fn stores(word: &str) -> String {
    format!(
        "{{
{word}
%20 = ShiftLeft %1 4u : u32
%21 = ShiftLeft %2 8u : u32
%22 = ShiftLeft %3 12u : u32
%23 = ShiftLeft %4 16u : u32
%24 = ShiftLeft %5 20u : u32
%25 = ShiftLeft %6 24u : u32
%26 = Xor %20 %21 : u32
%27 = Xor %22 %23 : u32
%28 = Xor %24 %25 : u32
%29 = Xor %26 %27 : u32
%30 = Xor %28 %29 : u32
%31 = Xor %30 %19 : u32
%32 = ShiftLeft %0 2u : u32
do Access({{ on: {{ resource: r0 }}, at: Bytes(at %32 + 0), what: Store {{ mask: 1, data: %31 }} }}) : u32
}}"
    )
}

/// A bit of the ballot for each thread whose number has bits 0 and 2.
const BALLOT: &str = "%10 = And %0 5u : u32
%11 = Compare(IntEq) %10 5u : bool
%19 = Ballot(0) %11 : u32 uniform";

fn parsed(threads: [u32; 3], wave: u32, word: &str) -> Clean {
    let p = text::parse(&format!("{}{}", head(threads, wave), stores(word))).unwrap();
    check::check(&p).unwrap();
    p
}

fn stored(p: &Clean, waves: Option<usize>) -> Vec<u32> {
    let mut m = Memory { buffers: vec![vec![0; 512]], ..Memory::default() };
    match waves {
        None => drop(compute(p, [1; 3], &mut m).unwrap()),
        Some(wave) => run_by_waves(p, wave, &mut m).unwrap(),
    }
    m.buffers.remove(0)
}

/// The numbers D3D12 gives a thread that some line still reads.
fn names_a_thread(p: &Clean) -> usize {
    let mut read = std::collections::BTreeSet::new();
    for line in p.bodies.iter().flatten() {
        if let Stmt::Let(v) | Stmt::Do(v) = *line {
            p.each_arg(v, |a| {
                if of_thread(p.def(a).op).is_some() {
                    read.insert(a);
                }
            });
        }
    }
    read.len()
}

#[test]
fn a_thread_has_the_number_of_its_lane() {
    for threads in [[4, 4, 4], [8, 8, 1], [64, 1, 1], [4, 4, 2], [3, 5, 2], [1, 1, 7]] {
        let before = parsed(threads, 64, BALLOT);
        let mut after = before.clone();
        assert!(run(&mut after, &OPTIONS), "{threads:?}");
        check::check(&after).unwrap();
        // Nothing of D3D12's order of threads is left: the lanes say it all.
        assert_eq!(names_a_thread(&after), 0, "{}", text::print(&after));
        assert_eq!(stored(&before, None), stored(&after, None), "{threads:?} {}", text::print(&after));
        // A device that does not hold the size named: one name is left, under
        // the fold that finds the wave's first thread.
        let mut folded = before.clone();
        assert!(run(&mut folded, &Options { wave_held: false, ..OPTIONS }));
        check::check(&folded).unwrap();
        assert_eq!(names_a_thread(&folded), 1, "{}", text::print(&folded));
        assert_eq!(stored(&before, None), stored(&folded, None), "{threads:?} {}", text::print(&folded));
        assert!(stored(&after, None).iter().any(|&w| w != 0));
    }
}

#[test]
fn a_group_of_several_waves_tells_them_apart() {
    for (threads, wave) in [([8, 8, 2], 64), ([4, 4, 4], 32), ([70, 1, 1], 32)] {
        let before = parsed(threads, wave, BALLOT);
        let mut after = before.clone();
        assert!(run(&mut after, &OPTIONS));
        check::check(&after).unwrap();
        assert_eq!(names_a_thread(&after), 1, "{}", text::print(&after));
        let wave = usize::try_from(wave).unwrap();
        assert_eq!(stored(&before, Some(wave)), stored(&after, Some(wave)), "{threads:?} {}", text::print(&after));
    }
}

#[test]
fn a_program_that_asks_no_lane_by_number_keeps_its_threads() {
    // Counted, folded, or asked whether there is any: the same in any order.
    for word in [
        "%10 = And %0 5u : u32\n%11 = Compare(IntEq) %10 5u : bool\n%19 = CountLanes %11 : u32 uniform",
        "%19 = Reduce(IntAdd) %0 : u32 uniform",
        "%19 = IntAdd %0 7u : u32",
    ] {
        let before = parsed([4, 4, 4], 64, word);
        let mut after = before.clone();
        assert!(!run(&mut after, &OPTIONS));
        assert_eq!(before, after);
    }
}

#[test]
fn a_second_time_changes_nothing_of_what_is_stored() {
    let mut several = parsed([8, 8, 2], 64, BALLOT);
    assert!(run(&mut several, &OPTIONS));
    let again = several.clone();
    run(&mut several, &OPTIONS);
    assert_eq!(stored(&again, Some(64)), stored(&several, Some(64)));
}

#[test]
fn a_read_of_the_first_lane_that_no_order_changes_is_left() {
    // A value that is one for the wave.
    let word = "%10 = Compare(IntEq) %0 %0 : bool\n%7 = CountLanes %10 : u32 uniform\n%12 = FirstLane %7 : u32 uniform\n%19 = IntAdd %12 %0 : u32";
    let before = parsed([4, 4, 4], 64, word);
    let mut after = before.clone();
    assert!(!run(&mut after, &OPTIONS));
    assert_eq!(before, after);
}

#[test]
fn a_lane_asked_whether_it_has_the_first_lanes_value_starts_the_rule() {
    for word in [
        // The first lane's own value, kept: the thread with the lowest number.
        "%12 = FirstLane %0 : u32 uniform\n%19 = IntAdd %12 %0 : u32",
        // Counted: of the values 5, 7, 7, 7 one lane or three have the first's.
        "%12 = FirstLane %0 : u32 uniform\n%13 = Compare(IntEq) %0 %12 : bool\n%19 = CountLanes %13 : u32 uniform",
        // One of two values by it, outside any loop.
        "%12 = FirstLane %0 : u32 uniform\n%13 = Compare(IntEq) %0 %12 : bool\n%19 = Select %13 3u 9u : u32",
    ] {
        let before = parsed([4, 4, 4], 64, word);
        let mut after = before.clone();
        assert!(run(&mut after, &OPTIONS), "{word}");
        check::check(&after).unwrap();
        assert_eq!(stored(&before, None), stored(&after, None), "{word}");
    }
    // The same by an `if` with two arms.
    let arms = "%12 = FirstLane %0 : u32 uniform\n%13 = Compare(IntEq) %0 %12 : bool\nif %13 {\nj0 <- 3u\n} else {\nj0 <- 9u\n}\n%19 = Join(j0) : u32";
    let text = format!("{}{}", head([4, 4, 4], 64), stores(arms)).replace("\n%0 = Input", "\nj0 : u32\n%0 = Input");
    let before = text::parse(&text).unwrap();
    check::check(&before).unwrap();
    let mut after = before.clone();
    assert!(run(&mut after, &OPTIONS));
    check::check(&after).unwrap();
    assert_eq!(stored(&before, None), stored(&after, None));
}

#[test]
fn a_group_of_several_axes_and_waves_is_declared_along_one() {
    for (threads, wave) in [([8, 8, 2], 64), ([4, 4, 4], 32), ([16, 16, 1], 64), ([3, 5, 7], 64), ([1, 8, 16], 64), ([2, 1, 40], 32)] {
        let before = parsed(threads, wave, BALLOT);
        let mut after = before.clone();
        assert!(run(&mut after, &IN_LINE));
        check::check(&after).unwrap();
        let all = threads.iter().product::<u32>();
        assert_eq!(after.stage, Stage::Compute { threads: [all, 1, 1] });
        // No fold and no lane: the number D3D12 gives, taken apart.
        assert!(!after.values.iter().any(|d| matches!(d.op, Op::Reduce(_) | Op::LaneIndex)), "{}", text::print(&after));
        let wave = usize::try_from(wave).unwrap();
        assert_eq!(stored(&before, Some(wave)), stored(&after, Some(wave)), "{threads:?} {}", text::print(&after));
        // The groups of a dispatch are the same ones: the thread's place in
        // the dispatch comes of the group and the console's axes.
        let several = |p: &Clean| {
            let mut m = Memory { buffers: vec![vec![0; 16384]], ..Memory::default() };
            compute(p, [2, 3, 2], &mut m).unwrap();
            m.buffers.remove(0)
        };
        assert_eq!(several(&before), several(&after), "{threads:?}");
        // A second time finds nothing to do.
        let again = after.clone();
        assert!(!run(&mut after, &IN_LINE));
        assert_eq!(again, after);
    }
}

#[test]
fn a_group_of_one_axis_keeps_the_numbers_d3d12_gives() {
    for (threads, wave) in [([256, 1, 1], 64), ([70, 1, 1], 32), ([1024, 1, 1], 64)] {
        let before = parsed(threads, wave, BALLOT);
        let mut after = before.clone();
        assert!(!run(&mut after, &IN_LINE), "{threads:?}");
        assert_eq!(before, after);
    }
    // One wave of the size named: the lane alone, as without the fact.
    let mut one = parsed([4, 4, 4], 64, BALLOT);
    assert!(run(&mut one, &IN_LINE));
    assert_eq!(one.stage, Stage::Compute { threads: [4, 4, 4] });
    assert_eq!(names_a_thread(&one), 0);
}
