//! Optional Native hair variants. Adapted from TrustNo1/Darner 9b25fa7
//! (GPL-3.0-or-later), based on MochaMishu's LarpSandwich Native.
//! Bake the half-width into a second form so the normal shader, Classic
//! converter and renderer's root bindings stay unchanged.
use super::{Container, HwStage, Made, NativeProgram, bindings, emit};
use larp_shader::{io, native::StageIo, resource, spill, structure};

const STRANDS: u64 = 0x1df9_1ec8_1a67_8fd0;
const BLUR: u64 = 0x3c0e_9845_3749_9224;

/// How large hair is drawn, in drawn pixels to a metre: down to the first it is not blurred, from the second on as wide as it gets.
const FROM: f32 = 420.0;
const WHOLE: f32 = 240.0;
const WIDTH: f32 = 0.5;

const LIT: u32 = 255;
const CLAMP: u32 = 1 << 15;
const HALF: u32 = 240;
const F1: u32 = 242;
const F_2: u32 = 245;
const fn v(n: u32) -> u32 {
    256 + n
}
const fn vop1(op: u32, to: u32, a: u32) -> u32 {
    0x7E00_0000 | to << 17 | op << 9 | a
}
/// `b` is a vector register's number.
const fn vop2(op: u32, to: u32, a: u32, b: u32) -> u32 {
    op << 25 | to << 17 | b << 9 | a
}
const fn vop3(op: u32, to: u32) -> u32 {
    0xD400_0000 | op << 16 | to
}
const fn of(a: u32, b: u32, c: u32) -> u32 {
    a | b << 9 | c << 18
}
const MOV: u32 = 0x01;

const BYTE_1: u32 = 0x12;
const RCP: u32 = 0x2A;
const CNDMASK: u32 = 1;
const SUB: u32 = 4;
const MUL: u32 = 8;
const MAX: u32 = 0x10;
const FMA: u32 = 0x14B;
/// The two-operand ones in the long form.
const LONG: u32 = 0x100;
const WAIT_FOR_CONSTANTS: u32 = 0xBF8C_C07F;

/// Words `put` in place of the program's own `has` at `at`.
struct Edit {
    at: usize,
    has: &'static [u32],
    put: Vec<u32>,
}

struct Rule {
    bytes: usize,
    edits: Vec<Edit>,
    /// Branches (`s_cbranch_execz`) past all of them, with their words.
    branches: &'static [(usize, u32)],
    vgprs: u16,
}

/// v7: the width the strand covers; v8: the least there is; v11: the width it is drawn with. s42: where the byte is that tells how much more hair grows
/// behind it, v2 the size of a picture's half at a metre, both for v2 of the end (`more`). v24 to v27 and s44 are free.
fn strands() -> Rule {
    Rule {
        bytes: 1856,
        edits: vec![
            Edit {
                at: 0x568,
                has: &[0x2016_1107, 0x7E10_5508],
                put: vec![
                    0xF420_0B08,
                    0x5400_0000,
                    WAIT_FOR_CONSTANTS, // s_buffer_load_dword s44, s[16:19], s42 (as the program does later)
                    vop1(MOV, 24, LIT),
                    0.5f32.to_bits(), // the part
                    vop1(BYTE_1, 25, 44),
                    vop2(MUL, 26, LIT, 2),
                    0x4034_B4B5,
                    vop3(FMA, 25),
                    of(v(26), v(25), F1),    // more
                    vop2(MUL, 26, v(24), 8), // least * part
                    vop2(MAX, 11, v(7), 8),  // the title's width
                    vop1(RCP, 8, v(8)),
                    vop3(LONG + MUL, 27) | CLAMP,
                    of(v(7), v(8), 0),
                    vop3(LONG + MUL, 27) | CLAMP,
                    of(v(25), v(27), 0),
                    vop2(MUL, 27, v(11), 27), // what it covers
                    vop2(MAX, 11, v(27), 26), // and the width for it
                    vop1(RCP, 26, v(11)),
                    vop3(LONG + MUL, 24) | CLAMP,
                    of(v(27), v(26), 0), // the share of that
                ],
            },
            // How much of the strand is there, on its way out.
            Edit {
                at: 0x664,
                has: &[0xD507_8003, 0x0002_0702],
                put: vec![vop1(MOV, 3, v(24))],
            },
        ],
        branches: &[],
        vgprs: 28,
    }
}

/// v5: first the drawn picture's height, then the blur's spread, squared, then how much of the blurred picture a pixel takes. v8: how many metres the
/// camera sees from its middle up, at the hair. v31 to v33 are free.
fn blur() -> Rule {
    Rule {
        bytes: 2496,
        edits: vec![
            Edit {
                at: 0x378,
                has: &[],
                put: vec![vop1(MOV, 31, v(5))],
            },
            Edit {
                at: 0x3d0,
                has: &[],
                put: vec![vop1(MOV, 32, v(8))],
            },
            Edit {
                at: 0x3f4,
                has: &[],
                put: vec![
                    vop1(MOV, 33, LIT),
                    0.5f32.to_bits(), // the part
                    vop2(MAX, 32, LIT, 32),
                    0.001f32.to_bits(),
                    vop1(RCP, 32, v(32)),
                    vop2(MUL, 31, HALF, 31),
                    vop2(MUL, 31, v(31), 32), // pixels to a metre
                    vop2(SUB, 31, LIT, 31),
                    FROM.to_bits(),
                    vop3(LONG + MUL, 31) | CLAMP,
                    of(LIT, v(31), 0),
                    (1.0 / (FROM - WHOLE)).to_bits(), // the way from the one size to the other
                    vop3(FMA, 32),
                    of(v(31), F_2, LIT),
                    3f32.to_bits(),
                    vop2(MUL, 32, v(31), 32),
                    vop2(MUL, 32, v(31), 32),
                    vop2(MUL, 32, LIT, 32),
                    WIDTH.to_bits(),
                    vop2(MUL, 32, v(32), 32),
                    0x7C08_0000 | 33 << 9 | F1, // v_cmp_gt_f32 vcc, 1.0, v33: asked for narrow strands
                    vop2(CNDMASK, 5, v(5), 32),
                    vop2(CNDMASK, 31, F1, 31),
                ],
            },
            // Nothing of the blurred picture where it is not blurred: the program goes past the blur then.
            Edit {
                at: 0x414,
                has: &[],
                put: vec![0x7C02_0000 | 31 << 9 | 128, vop2(CNDMASK, 5, 128, 5)],
            },
        ],
        branches: &[(0x0e0, 0xBF88_020E), (0x364, 0xBF88_016D)],
        vgprs: 34,
    }
}

/// What the program has at the places where something is only put in.
const FOUND: [(usize, u32); 4] = [
    (0x378, 0x0E0A_0AFF),
    (0x3d0, 0x2010_10FF),
    (0x3f4, 0x200A_0AFF),
    (0x414, 0x7C26_0AFF),
];

fn word(code: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(code.get(at..at + 4)?.try_into().ok()?))
}

fn put_in(native: &mut NativeProgram, rule: &Rule, found: &[(usize, u32)]) -> Option<()> {
    let code = &mut native.code;
    let known = code.len() == rule.bytes
        && found
            .iter()
            .chain(rule.branches)
            .all(|&(at, is)| word(code, at) == Some(is))
        && rule.edits.iter().all(|e| {
            e.has
                .iter()
                .enumerate()
                .all(|(i, &is)| word(code, e.at + 4 * i) == Some(is))
        });
    if !known {
        return None;
    }
    let more: isize = rule
        .edits
        .iter()
        .map(|e| e.put.len() as isize - e.has.len() as isize)
        .sum();
    for &(at, is) in rule.branches {
        code[at..at + 4].copy_from_slice(&is.wrapping_add_signed(more as i32).to_le_bytes());
    }
    // (From the last to the first: a place before is where it was.)
    for e in rule.edits.iter().rev() {
        code.splice(
            e.at..e.at + 4 * e.has.len(),
            e.put.iter().flat_map(|w| w.to_le_bytes()),
        );
    }
    native.vgprs = native.vgprs.max(rule.vgprs);
    // The exports stand behind all of it.
    if let StageIo::Ps { patches, .. } = &mut native.io {
        patches
            .iter_mut()
            .for_each(|p| p.offset = p.offset.wrapping_add_signed(more as i32));
    }
    Some(())
}

pub(super) const HASHES: [u64; 2] = [STRANDS, BLUR];

pub(super) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| !std::env::var("LARP_PC_RENDER_HAIR").is_ok_and(|v| says_off(&v)))
}

/// On unless it is said to be off, in the words the renderer takes (`dlss_inputs::unless_off`): both have to agree.
fn says_off(value: &str) -> bool {
    ["0", "off", "false", "no"].iter().any(|off| value.trim().eq_ignore_ascii_case(off))
}

#[cfg(test)]
#[test]
fn fine_hair_is_on_unless_it_is_said_to_be_off() {
    assert!(["0", " OFF ", "false", "No"].iter().all(|v| says_off(v)));
    assert!(!["", "1", "on"].iter().any(|v| says_off(v)));
}

pub(super) fn variant(
    hash: u64,
    container: &[u8],
    mut native: NativeProgram,
    usual: &Made,
) -> Result<Made, String> {
    if super::hash(container) != hash {
        return Err("unexpected container".into());
    }
    match (hash, native.stage) {
        (STRANDS, HwStage::Vs) => put_in(&mut native, &strands(), &[]),
        (BLUR, HwStage::Ps) => put_in(&mut native, &blur(), &FOUND),
        _ => None,
    }
    .ok_or("unrecognized hair program")?;
    let translate = || -> Result<_, larp_shader::ShaderError> {
        let c = Container::parse(container)?;
        let p = spill::build(&native)?;
        let st = structure::structure(&p)?;
        let res = resource::track(&p, &native.layout, native.stage, Some(&st))?;
        let io = io::raise(&p, &native)?;
        emit::emit(&c, &native, &p, &st, &io, &res)
    };
    let host = translate().map_err(|e| e.to_string())?;
    let bindings = bindings::written(&host, &native)?;
    if bindings != usual.bindings || host.unbounded_promoted_cbv().is_some() {
        return Err("hair variant changed the binding layout".into());
    }
    Ok(Made {
        hash,
        stage: usual.stage,
        bindings,
        code: super::with_whole_ballots(host.dxil, usual.stage, native.wave64),
        ours: false,
        form: 85,
        note: None,
    })
}

#[cfg(test)]
mod tests {
    use super::super::Stage;
    use super::*;
    #[test]
    #[ignore = "reads the player's local shader archive"]
    fn both_programs() {
        let game = std::path::PathBuf::from(std::env::var_os("TEQUILA_HAIR_TEST_GAME").unwrap());
        let mut found = 0;
        let mut pair = std::sync::Mutex::new(Vec::new());
        larp_archive::each(&larp_archive::files(&game).unwrap(), 4, |s| {
            if HASHES.contains(&s.hash) {
                pair.lock().unwrap().push((s.hash, s.container.to_vec()));
            }
        })
        .unwrap();
        for (hash, data) in pair.get_mut().unwrap().iter() {
            for card in [
                super::super::Card {
                    nvidia: true,
                    lanes: 32,
                    half: true,
                    ..Default::default()
                },
                super::super::Card {
                    nvidia: true,
                    lanes: 32,
                    half: true,
                    blackwell: true,
                    ..Default::default()
                },
            ] {
                super::super::set_card(card);
                let tight = super::super::Tight::of(std::iter::once(data.as_slice()), card);
                let all = super::super::program(*hash, data, &tight);
                let normal = all
                    .iter()
                    .flatten()
                    .find(|m| m.form == 0 && m.stage != Stage::Quad)
                    .unwrap();
                let changed = all
                    .iter()
                    .flatten()
                    .find(|m| m.form == 85)
                    .expect("hair variant");
                println!(
                    "{hash:016x}: {} -> {} bytes",
                    normal.code.len(),
                    changed.code.len()
                );
                assert_ne!(normal.code, changed.code);
                assert_eq!(normal.bindings, changed.bindings);
            }
            found += 1;
        }
        assert_eq!(found, 2);
    }
}
