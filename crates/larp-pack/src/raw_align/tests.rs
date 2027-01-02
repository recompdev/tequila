use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicUsize;

use larp_shader::emit::validator::Validator;

use super::*;

const NVIDIA: Card = Card { nvidia: true, amd: false, lanes: 32, half: true, blackwell: false, rdna2: false, rx_9000: false, wine: false, no_rays: false };

/// The newest `name` of the Windows SDK, which the build of this crate needs as well.
fn kit(name: &str) -> PathBuf {
    let kits = std::fs::read_dir(r"C:\Program Files (x86)\Windows Kits\10\bin").expect("the Windows SDK");
    kits.flatten().map(|v| v.path().join("x64").join(name)).filter(|p| p.is_file()).max().expect("dxc in the Windows SDK")
}

fn validator() -> Validator {
    Validator::load(Some(&Validator::default_path().unwrap_or_else(|| kit("dxil.dll")))).expect("dxil.dll")
}

/// `validator`'s word on `code`. It makes the digest itself, and comes to the same one.
fn valid(validator: &mut Validator, code: &[u8]) -> Result<(), String> {
    let mut signed = code.to_vec();
    validator.validate(&mut signed)?;
    if signed == code { Ok(()) } else { Err("the validator signs it otherwise".to_owned()) }
}

fn compiled(name: &str, profile: &str, source: &str) -> Vec<u8> {
    let at = std::env::temp_dir().join(format!("larp-pack-align-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&at).unwrap();
    let (from, to) = (at.join("a.hlsl"), at.join("a.dxil"));
    std::fs::write(&from, source).unwrap();
    let run = Command::new(std::env::var_os("DXC").map_or_else(|| kit("dxc.exe"), PathBuf::from))
        .args(["-nologo", "-T", profile, "-E", "main", "-HV", "2021", "-O3", "-Qstrip_reflect"])
        .arg(&from).arg("-Fo").arg(&to)
        .output()
        .expect("dxc");
    assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
    let code = std::fs::read(&to).unwrap();
    std::fs::remove_dir_all(&at).unwrap();
    code
}

/// What each raw load of several words promises, in their order.
fn promised(code: &[u8]) -> Vec<u64> {
    let p = Read::of(code).unwrap().program().unwrap();
    let says = |i: &Inst| match p.dxil(i)? {
        (dx::RAW_LOAD, _, &[_, _, _, (_, words), (_, says)]) => (p.int(words)? > 1).then(|| p.int(says))?,
        _ => None,
    };
    p.insts.iter().filter_map(says).collect()
}

const HEAD: &str = "RWByteAddressBuffer to : register(u4, space1);
ByteAddressBuffer root : register(t1, space1);
ByteAddressBuffer table : register(t3, space2);
cbuffer User : register(b0) { uint4 ud[4]; };
";

/// The promises for the one load `expression` of a compute program with `uint n` and the view `heap`, before and after.
fn load(name: &str, lines: &str) -> (Vec<u64>, Vec<u64>) {
    let code = compiled(name, "cs_6_6", &format!("{HEAD}
[numthreads(8, 8, 1)] void main(uint n : SV_GroupIndex, uint3 id : SV_DispatchThreadID) {{
    ByteAddressBuffer heap = ResourceDescriptorHeap[ud[0].x];
    uint4 v = 0;
    {lines}
    to.Store4(16 * n, v);
}}"));
    let (counts, better) = promise(&code).expect("read and written as it was");
    assert_eq!(counts.raised() > 0, better.is_some());
    let better = better.unwrap_or_else(|| code.clone());
    valid(&mut validator(), &better).unwrap();
    // There is nothing left to do a second time.
    assert!(promise(&better).unwrap().1.is_none());
    (promised(&code), promised(&better))
}

#[test]
fn a_load_promises_what_its_offset_shows() {
    for (i, (offset, on)) in [
        ("16 * n", 16), ("64 * n + 32", 16), ("16 * n + 8", 8), ("8 * n", 8), ("8 * n + 16", 8), ("4 * n + 16", 4), ("16 * n + 4", 4), ("4 * (3 * n)", 4),
        ("min(32 * n, 2147483584u)", 16), ("(n & ~15) | 16", 16), ("(id.x ^ n) << 4", 16), ("n * 48 - 16", 16), ("96", 16), ("72", 8), ("68", 4),
        ("(root.Load(4 * n) >> 3) << 4", 16), ("root.Load(4 * n) & 0xFFFFF0", 16), ("root.Load(4 * n) & 0xFFFFF8", 8), ("root.Load(4 * n) & ~3", 4),
        ("n > 3 ? 32 * n : 48", 16), ("n > 3 ? 32 * n : 40", 8),
        // What a view's start was rounded down by.
        ("16 * n + root.Load(4 * ud[0].x)", 4), ("16 * n + ((ud[1].y >> 6) & 3) * 4", 4),
    ].into_iter().enumerate() {
        let (before, after) = load(&format!("offset-{i}"), &format!("v = heap.Load4({offset});"));
        assert_eq!((before, after), (vec![4], vec![on]), "{offset}");
    }
}

#[test]
fn two_words_ask_for_8_and_one_for_nothing() {
    assert_eq!(load("words-2", "v.xy = heap.Load2(16 * n);").1, [8]);
    assert_eq!(load("words-3", "v.xyz = heap.Load3(16 * n);").1, [16]);
    assert_eq!(load("words-1", "v.x = heap.Load(16 * n);").1, [0_u64; 0]);
}

/// A root view starts on any word. One bound through a table is a view of the heap.
#[test]
fn only_views_of_the_heap_start_on_16() {
    assert_eq!(load("view-root", "v = root.Load4(16 * n);").1, [4]);
    assert_eq!(load("view-table", "v = table.Load4(16 * n);").1, [16]);
    assert_eq!(load("view-both", "v = root.Load4(16 * n) + heap.Load4(16 * n);").1, [4, 16]);
    assert_eq!(load("view-unordered", "RWByteAddressBuffer h = ResourceDescriptorHeap[ud[0].y]; v = h.Load4(16 * n);").1, [16]);
    // Elements of a structured view have a size the promise would depend on.
    let code = "struct S { uint4 a; }; StructuredBuffer<S> h = ResourceDescriptorHeap[ud[0].y]; v = h[n].a;";
    assert_eq!(load("view-structured", code).1, [4]);
}

/// Places that go round a loop: what holds for the start and for each step holds for all.
#[test]
fn a_loop_keeps_what_every_round_keeps() {
    let walk = |start: &str, step: &str| format!("uint at = {start}; for (uint i = 0; i < ud[1].x; i++) {{ v ^= heap.Load4(at); at += {step}; }}");
    assert_eq!(load("loop-16", &walk("32 * n", "48")).1, [16]);
    assert_eq!(load("loop-8", &walk("32 * n", "24")).1, [8]);
    assert_eq!(load("loop-4", &walk("32 * n", "20")).1, [4]);
    assert_eq!(load("loop-start", &walk("4 * n", "16")).1, [4]);
    // The next place is read from memory.
    assert_eq!(load("loop-list", "uint at = 16 * n; while (at < 4096) { v = heap.Load4(at); at = v.x; }").1, [4]);
}

/// Every kind of record the numbers of values stand in: switches, memory of a lane and of the group, atomics, calls, phis that look ahead.
#[test]
fn all_numbers_move_together() {
    let source = format!("{HEAD}
groupshared uint mem[64]; groupshared uint count;
[numthreads(64, 1, 1)] void main(uint n : SV_GroupIndex) {{
    ByteAddressBuffer heap = ResourceDescriptorHeap[ud[0].x];
    uint held[8]; uint4 v = heap.Load4(16 * n);
    for (uint i = 0; i < 8; i++) held[i] = v[i & 3] * i;
    uint was; InterlockedAdd(count, v.x, was); InterlockedCompareExchange(mem[v.y & 63], 1, n, was);
    GroupMemoryBarrierWithGroupSync();
    switch (v.z & 7) {{ case 0: v.x += held[v.w & 7]; break; case 3: v = heap.Load4(64 * n + 8); break; case 6: v.y = mem[n]; break; default: v.z = was; }}
    float a = asfloat(v.x), b = 1;
    [loop] while (a > b && v.w > 3) {{ float t = a; a = b * 0.75; b = t + sin(a); v.w >>= 1; }}
    uint old; to.InterlockedAdd(4 * n, asuint(a - b), old);
    to.Store4(4096 + 16 * n, v + old);
}}");
    let code = compiled("records", "cs_6_6", &source);
    let (counts, better) = promise(&code).unwrap();
    assert_eq!((counts.all, counts.to_8, counts.to_16), (2, 1, 1));
    valid(&mut validator(), &better.unwrap()).unwrap();
}

/// What is said of a result is true of it, for every operation and whatever is known.
#[test]
fn what_is_known_of_a_result_holds() {
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut of = |n: u64| -> (Bits, u64) {
        let value = match n % 3 { 0 => next() & 0xff, 1 => next() & mask(32), _ => (next() & 0xffff) << (next() % 17) };
        let known = [mask(32), next() & mask(32), mask((next() % 8) as u32), next() & next() & 0xff][(next() % 4) as usize];
        (Bits { known, value: value & known }, value & mask(32))
    };
    let holds = |said: Bits, v: u64| said.known & (v ^ said.value) == 0 && said.known & !mask(32) == 0;
    for n in 0..200_000 {
        let ((a, x), (b, y)) = (of(n), of(n / 3));
        let by = (n % 32) as u32;
        let all = [
            ("add", a.sum(b, u64::wrapping_add), x.wrapping_add(y)),
            ("sub", a.sum(b, u64::wrapping_sub), x.wrapping_sub(y)),
            ("mul", a.times(b), x.wrapping_mul(y)),
            ("and", a.and(b), x & y),
            ("or", a.or(b), x | y),
            ("xor", a.xor(b), x ^ y),
            ("shl", a.left(by), x << by),
            ("lshr", a.right(by), x >> by),
            ("one", Bits::either(a, b), x),
            ("other", Bits::either(a, b), y),
            ("shifted by any", Bits::zeros(a.low_zeros()), x << by),
        ];
        for (name, said, v) in all {
            assert!(holds(said, v & mask(32)), "{name} {a:x?} {x:x} {b:x?} {y:x} {by}: {said:x?} {v:x}");
        }
    }
    // And it is enough: 16 n + 12 and 4 more.
    let n = Bits { known: 0, value: 0 }.left(4).sum(Bits { known: mask(32), value: 12 }, u64::wrapping_add);
    assert_eq!((n.low_zeros(), n.sum(Bits { known: mask(32), value: 4 }, u64::wrapping_add).low_zeros()), (2, 4));
}

/// All finished programs of a folder.
fn folder(at: &Path) -> Vec<(String, Vec<u8>)> {
    let mut all: Vec<_> = std::fs::read_dir(at).unwrap_or_else(|e| panic!("{}: {e}", at.display())).flatten().map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "dxil"))
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read(p).unwrap())).collect();
    all.sort();
    all
}

/// The programs of ours that the build of this crate compiled, and those of the renderer.
fn ours() -> [(&'static str, Vec<(String, Vec<u8>)>); 2] {
    let native = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("../../native/crates/tequila-pc/shaders/native_overrides");
    [("of the pack", folder(Path::new(env!("OUT_DIR")))), ("of the renderer", folder(&native))]
}

/// Every program the HLSL compiler made is read and written as the same bytes, and only one with a load to raise comes out as another.
#[test]
fn programs_of_the_compiler_go_round_unchanged() {
    for (which, all) in ours() {
        assert!(all.len() > 150, "{which}: {}", all.len());
        for (name, code) in &all {
            let read = Read::of(code).unwrap_or_else(|| panic!("{which}: {name} is not read"));
            assert!(read.written(&read.top).unwrap() == *code, "{name}");
            let bitcode = halves(Container::parse(code).unwrap().part(FourCC::DXIL).unwrap().data).unwrap().1;
            assert!(bitcode::written(&bitcode::read(bitcode).unwrap()).unwrap() == bitcode, "{name}");
            // These have abbreviations and a digest of their own, or this would show nothing.
            let hash = Container::parse(code).unwrap().part(FourCC::HASH).unwrap().data.to_vec();
            assert_eq!(hash, [&OF_BITCODE[..], &md5::of(bitcode)].concat(), "{name}");
            let (counts, better) = promise(code).unwrap_or_else(|| panic!("{which}: {name} is not understood"));
            assert_eq!(better.is_some(), counts.raised() > 0, "{name}");
        }
    }
}

#[test]
fn programs_of_the_compiler_are_valid_afterwards() {
    let mut validator = validator();
    for (which, all) in ours() {
        let (mut total, mut stages) = (Total::default(), BTreeMap::<String, Total>::new());
        for (name, code) in &all {
            let (counts, better) = promise(code).unwrap();
            total.add(Some(counts), better.is_some());
            // (`compute`, and its other versions: `compute.raw`, `compute.no-rays`.)
            let stage = name.split_once('.').unwrap().1.trim_end_matches(".dxil").to_owned();
            stages.entry(stage).or_default().add(Some(counts), better.is_some());
            let Some(better) = better else { continue };
            valid(&mut validator, &better).unwrap_or_else(|e| panic!("{which}: {name}: {e}"));
            if let Some(to) = std::env::var_os("TEQUILA_ALIGN_KEEP") {
                let to = PathBuf::from(to).join(which.replace(' ', "-"));
                std::fs::create_dir_all(&to).unwrap();
                std::fs::write(to.join(name), &better).unwrap();
                std::fs::write(to.join(format!("{name}.before")), code).unwrap();
            }
            println!("{which} {name} {counts:?}");
        }
        println!("{which}: {total}");
        stages.iter().for_each(|(stage, t)| println!("{which}, {stage}: {t}"));
        assert!(total.changed > 0 && total.unread == 0);
    }
}

#[test]
fn what_is_broken_stays_as_it_is() {
    let code = compiled("broken", "cs_6_6", &format!("{HEAD}[numthreads(8, 8, 1)] void main(uint n : SV_GroupIndex) {{
        ByteAddressBuffer heap = ResourceDescriptorHeap[ud[0].x]; to.Store4(16 * n, heap.Load4(16 * n)); }}"));
    assert!(promise(&code).unwrap().1.is_some());
    assert!(promise(&[]).is_none() && promise(b"DXBC").is_none());
    // Any byte, and any end: nothing panics, and where a byte of the program is another one its digest no longer fits.
    for at in 0..code.len() {
        assert!(promise(&code[..at]).is_none());
        let mut other = code.clone();
        other[at] ^= 1 << (at % 8);
        if let Some((_, Some(better))) = promise(&other) {
            assert!(Read::of(&better).is_some());
        }
    }
}

#[test]
fn it_is_on_for_nvidia_unless_turned_off() {
    assert!([None, Some(""), Some("1"), Some("on")].into_iter().all(asked));
    assert!(!["0", "off", " OFF ", "none", "false", "no"].into_iter().any(|v| asked(Some(v))));
    assert_eq!(wanted(NVIDIA), asked(std::env::var(SWITCH).ok().as_deref()));
    for other in [Card { nvidia: false, amd: true, lanes: 64, ..NVIDIA }, Card { nvidia: false, ..NVIDIA }] {
        assert!(!wanted(other) && fingerprint(other).is_none() && suffix(other).is_empty());
    }
    assert_eq!(fingerprint(NVIDIA).is_some(), wanted(NVIDIA));
}

/// A pack from before the pass is used on: only ours are made again, without the one the renderer knows by its digest.
#[test]
fn a_pack_from_before_has_only_ours_made_again() {
    let mut lines = "all 1".to_owned();
    recipe(&mut lines, NVIDIA);
    let changed = crate::Before { pack: Path::new(""), recipe: "all 1" }.changed(&lines).unwrap();
    let ours: std::collections::HashSet<u64> = crate::ours::digests(false).into_keys().filter(|h| !KNOWN_BY_DIGEST.contains(h)).collect();
    assert!(crate::ours::digests(false).contains_key(&KNOWN_BY_DIGEST[0]) && ours.len() > 100);
    assert_eq!(changed, if wanted(NVIDIA) { ours } else { Default::default() });
    let mut none = String::new();
    recipe(&mut none, Card { nvidia: false, amd: true, lanes: 64, ..NVIDIA });
    assert!(none.is_empty());
}

/// `TEQUILA_TEST_PACK`: a ready pack; every program of it, or every `TEQUILA_TEST_EVERY`th. Each one that is changed is asked about.
#[test]
#[ignore = "wants a render.pack in TEQUILA_TEST_PACK"]
fn the_programs_of_a_pack_are_valid_afterwards() {
    let path = std::env::var_os("TEQUILA_TEST_PACK").expect("TEQUILA_TEST_PACK");
    let every = std::env::var("TEQUILA_TEST_EVERY").map_or(1, |n| n.parse().unwrap());
    let pack = std::fs::read(path).unwrap();
    let word = |at: usize| u32::from_le_bytes(*pack[at..].first_chunk().unwrap()) as usize;
    let rows: Vec<usize> = (0..word(8)).step_by(every).map(|n| 16 + 56 * n).collect();
    let (next, all, wrong) = (AtomicUsize::new(0), Mutex::new(BTreeMap::<(u8, bool), Total>::new()), Mutex::new(Vec::new()));
    std::thread::scope(|s| {
        for _ in 0..6 {
            s.spawn(|| {
                let mut validator = validator();
                while let Some(&row) = rows.get(next.fetch_add(1, Relaxed)) {
                    let at = u64::from_le_bytes(*pack[row + 16..].first_chunk().unwrap()) as usize + word(row + 48);
                    let code = &pack[at..at + word(row + 12)];
                    let hash = u64::from_le_bytes(*pack[row..].first_chunk().unwrap());
                    let compilers = Container::parse(code).is_ok_and(|c| c.part(FourCC::HASH).is_some_and(|p| p.data.iter().any(|&b| b != 0)));
                    let made = promise(code);
                    if let Some((_, Some(better))) = &made
                        && let Err(e) = valid(&mut validator, better)
                    {
                        // (What was refused before is not this pass's fault, and is told apart.)
                        let before = valid(&mut validator, code).err();
                        wrong.lock().unwrap().push(format!("{hash:016x} stage {} form {}: {e}; before: {before:?}", pack[row + 8], pack[row + 9]));
                    }
                    let changed = made.as_ref().is_some_and(|m| m.1.is_some());
                    all.lock().unwrap().entry((pack[row + 8], compilers)).or_default().add(made.map(|m| m.0), changed);
                }
            });
        }
    });
    for ((stage, compilers), total) in all.into_inner().unwrap() {
        let stage = ["pixel, with the quad mask", "vertex", "pixel", "compute", "mesh"][usize::from(stage)];
        println!("{stage}, {}: {total}", if compilers { "ours" } else { "translated" });
    }
    let wrong = wrong.into_inner().unwrap();
    wrong.iter().take(20).for_each(|w| println!("wrong: {}", w.chars().take(600).collect::<String>()));
    assert!(wrong.is_empty(), "{} wrong", wrong.len());
}

/// `TEQUILA_ALIGN_FOLDER`: programs (`*.dxil`) to look at; what comes out of each goes beside it (`*.aligned`).
#[test]
#[ignore = "wants a folder of programs in TEQUILA_ALIGN_FOLDER"]
fn a_folder_of_programs() {
    let at = PathBuf::from(std::env::var_os("TEQUILA_ALIGN_FOLDER").expect("TEQUILA_ALIGN_FOLDER"));
    let mut validator = validator();
    for (name, code) in folder(&at) {
        let (counts, better) = promise(&code).unwrap_or_else(|| panic!("{name} is not understood"));
        let better = better.unwrap_or(code);
        valid(&mut validator, &better).unwrap();
        std::fs::write(at.join(format!("{}.aligned", name.trim_end_matches(".dxil"))), better).unwrap();
        println!("{name}: {counts:?}");
    }
}
