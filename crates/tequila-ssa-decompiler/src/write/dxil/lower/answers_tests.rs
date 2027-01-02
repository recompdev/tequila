use super::*;
use crate::clean::{check, each_line as walk, text};
use crate::run::{Memory, run as compute};
use crate::write::dxil::tests::OPTIONS;

/// `x` is the thread's number up to `most`. Then `nine` questions, one in the
/// arm of the other, for `x` = 0, 1, 2 and so on; `answer` says what each fills
/// in, and the innermost arm holds `deepest`.
fn program(most: u32, nine: u32, answer: impl Fn(u32) -> String, deepest: &str) -> Clean {
    let mut all = String::new();
    for k in 0..nine {
        // Both ways of asking.
        let (n, a) = (10 + k, answer(k));
        if k % 2 == 0 {
            all += &format!("j0 <- {a}\n%{n} = Compare(IntNe) %1 {k}u : bool\nif %{n} {{\n");
        } else {
            all += &format!("%{n} = Compare(IntEq) %1 {k}u : bool\nif %{n} {{ j0 <- {a} }} else {{\n");
        }
    }
    all += deepest;
    all += &" }".repeat(nine as usize);
    let program = format!(
        "program {{ stage: Compute {{ threads: [64, 1, 1] }}, wave: 64 }}
r0 = {{ class: Write, shape: Bytes, element: None, channels: 0, bound: Root {{ slot: 0 }} }}
j0 : u32
%0 = Input(GroupIndex) : u32
{{ %1 = And %0 {most}u : u32
{all}
%2 = Join(j0) : u32
%3 = ShiftLeft %0 2u : u32
do Access({{ on: {{ resource: r0 }}, at: Bytes(at %3), what: Store {{ mask: 1, data: %2 }} }}) : u32 }}"
    );
    text::parse(&program).unwrap()
}

/// Whether the questions went; the memory is the same either way.
fn gone(before: &Clean) -> bool {
    let mut after = before.clone();
    let changed = run(&mut after, &OPTIONS);
    check::check(&after).unwrap();
    let [a, b] = [before, &after].map(|p| {
        let mut memory = Memory { buffers: vec![vec![0; 64]], ..Memory::default() };
        compute(p, [1; 3], &mut memory).unwrap();
        memory
    });
    assert_eq!(a, b, "{}", text::print(&after));
    let mut asks = false;
    walk(&after, after.main, &mut |s| asks |= matches!(s, Stmt::If { .. }));
    assert_eq!(changed, !asks);
    changed
}

/// `x == 0 ? 1 : x == 1 ? 4 : ..`: words of bits give the same for each number,
/// also for those nobody asks about.
#[test]
fn answers_that_are_constants_are_bits() {
    const KINDS: [u32; 10] = [0, 1, 4, 2, 64, 16, 128, 8, 65, 6];
    for most in [15, 31] {
        assert!(gone(&program(most, 10, |k| format!("{}u", KINDS[k as usize]), "j0 <- 32u")));
    }
    // One bit is there for each number, one for none.
    assert!(gone(&program(15, 10, |k| format!("{}u", KINDS[k as usize] | 256), "j0 <- 256u")));
    // The last question is a pick.
    let pick = "%50 = Compare(IntEq) %1 12u : bool\n%51 = Select %50 3u 5u : u32\nj0 <- %51";
    assert!(gone(&program(15, 10, |k| format!("{}u", KINDS[k as usize]), pick)));
    // The first one is asked for some numbers alone, the others hold what was
    // there: a pick by the number too.
    let front = "%60 = Compare(IntEq) %1 3u : bool\n%61 = Select %60 9u 2u : u32\nj0 <- %61\n";
    let some = |k: u32| if k == 5 { "7u\n%70 = Compare(IntEq) %1 5u : bool".into() } else { format!("{}u", KINDS[k as usize]) };
    let p = text::print(&program(15, 10, some, "")).replacen("j0 <- 0u", front.trim_end(), 1);
    assert!(gone(&text::parse(&p).unwrap()));
    // The same for all of them.
    assert!(gone(&program(15, 10, |_| "7u".into(), "j0 <- 7u")));
}

#[test]
fn other_questions_stay() {
    let bit = |k: u32| format!("{}u", 1 << (k & 3));
    let last = "j0 <- 0u";
    assert!(gone(&program(31, 8, bit, last)));
    // A number a word has no bit for, few questions, and more bits than those.
    assert!(!gone(&program(63, 8, bit, last)));
    assert!(!gone(&program(31, 4, bit, last)));
    assert!(!gone(&program(31, 8, |k| format!("{}u", 0x0101_0101_u32 << k), "j0 <- 4294967295u")));
    // What hangs on more than the number.
    assert!(!gone(&program(31, 8, |k| if k == 5 { "%0".into() } else { bit(k) }, last)));
}
