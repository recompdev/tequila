// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! The lists of the bounced light's rays have room for the number of every probe.
//!
//! The probes that gather the bounced light have 128 rays each. Two programs sort
//! the rays into lists, by where they go and by what they hit, and a list names a
//! ray with one word: its probe in the low 16 bits, its number among the 128 above
//! them. The finest setting has a probe for 8 by 8 pixels, so 3840 by 2160 has
//! 129,600 of them. From the probe 65,536 on, which is the row 1092, bit 16 of the
//! probe falls on the ray's number: whoever takes the word traces and lights a ray
//! of the probe 65,536 before it, and the lower half of the picture has no bounced
//! light. All other numbers of the title, and all its buffers, have room.
//!
//! Now the probe has 20 bits and the ray the 12 above them, which is how the title
//! itself writes the same kind of word for the cells of its fog. Up to the probe
//! 65,535 every reader has the same two numbers as before. The programs that light
//! what was hit take pixels of the reflections in the same place, `x` and `y` of
//! 16 bits, and know by a constant of the pass which of the two they have: a word
//! of pixels stays as it is.
//!
//! Who writes a word and who reads it have to change together, so all of them have
//! a row here.

use tequila_ssa_decompiler::clean::{Body, Clean, Compare, Input, Join, Op, Scalar, Stmt, Ty, Value, What};
use tequila_ssa_decompiler::edit;

/// The bits of a probe's number in a word of the title, and now.
const OLD: u32 = 16;
const NEW: u32 = 20;
/// The rays of a probe, as bits.
const RAYS: u32 = 7;

/// The kinds of the pass that have pixels, not probes: three from this one on.
const PIXELS: u32 = 4;

const fn mask(bits: u32) -> u32 {
    (1 << bits) - 1
}

fn lines(p: &Clean) -> impl Iterator<Item = Value> {
    p.bodies.iter().flatten().filter_map(|s| if let Stmt::Let(v) = *s { Some(v) } else { None })
}

fn is(p: &Clean, v: Value, x: u32) -> bool {
    p.constant(v) == Some(x)
}

/// The operands of `v`, where it is `op` of two.
fn two(p: &Clean, v: Value, op: Op) -> Option<[Value; 2]> {
    let d = p.def(v);
    (d.op == op).then_some([d.args[0], d.args[1]])
}

/// What `v` is `op` of besides the constant `x`, on either side.
fn with(p: &Clean, v: Value, op: Op, x: u32) -> Option<Value> {
    let [a, b] = two(p, v, op)?;
    if is(p, a, x) { Some(b) } else { is(p, b, x).then_some(a) }
}

/// What `v` shifts by the constant `by`.
fn shifted(p: &Clean, v: Value, op: Op, by: u32) -> Option<Value> {
    two(p, v, op).filter(|&[_, n]| is(p, n, by)).map(|[of, _]| of)
}

/// The only one of `all`.
fn only<T>(mut all: impl Iterator<Item = T>) -> Option<T> {
    all.next().filter(|_| all.next().is_none())
}

/// The shift that puts the ray above its probe in the word that is stored.
fn written(p: &Clean) -> Option<Value> {
    only(lines(p).filter_map(|v| {
        let [a, b] = two(p, v, Op::Or)?;
        [(a, b), (b, a)].into_iter().find_map(|(above, probe)| {
            let ray = shifted(p, above, Op::ShiftLeft, OLD)?;
            let thread = with(p, ray, Op::And, mask(RAYS))?;
            (shifted(p, probe, Op::ShiftRight, RAYS)? == thread).then_some(above)
        })
    }))
}

/// The two numbers cut out of a word, and the place they make for a ray.
struct Read {
    probe: Value,
    ray: Value,
    place: Value,
}

/// Whether one line gives `v` to the join `j`.
fn given(p: &Clean, j: Join, v: Value) -> bool {
    p.bodies.iter().flatten().any(|s| matches!(*s, Stmt::Set(to, of) if to == j && of == v))
}

fn read(p: &Clean) -> Option<Read> {
    let (probe, word) = only(lines(p).filter_map(|probe| {
        let word = with(p, probe, Op::And, mask(OLD))?;
        let loaded = matches!(p.def(word).op, Op::Access(a) if matches!(p.access(a).what, What::Load { .. }));
        let taken = |v: Value| {
            let Op::Join(j) = p.def(v).op else { return false };
            given(p, j, probe)
        };
        let named = || lines(p).any(|v| shifted(p, v, Op::ShiftLeft, RAYS).is_some_and(taken));
        (loaded && named()).then_some((probe, word))
    }))?;
    let ray = only(lines(p).filter(|&v| shifted(p, v, Op::ShiftRight, OLD) == Some(word)))?;
    let join = |v: Value, of: Value| matches!(p.def(v).op, Op::Join(j) if given(p, j, of));
    let place = lines(p).find(|&v| {
        let Some([a, b]) = two(p, v, Op::IntAdd) else { return false };
        [(a, b), (b, a)].into_iter().any(|(first, n)| shifted(p, first, Op::ShiftLeft, RAYS).is_some_and(|v| join(v, probe)) && join(n, ray))
    })?;
    Some(Read { probe, ray, place })
}

/// The constant that says what a word names, where `place` is made only if it is
/// none of the three kinds of pixels.
fn kind(p: &Clean, place: Value) -> Option<Value> {
    let less = Op::Compare(Compare::UnsignedLt);
    // The kind, where `v` is the number of a kind among those of pixels.
    let of = |v: Value| {
        let kind = with(p, v, Op::IntAdd, PIXELS.wrapping_neg())?;
        matches!(p.def(kind).op, Op::Input(Input::RootConstant { .. })).then_some(kind)
    };
    let here = |b: Body| p.body(b).iter().any(|s| matches!(*s, Stmt::Let(v) if v == place));
    p.bodies.iter().flatten().find_map(|s| {
        let Stmt::If { when, then, other } = *s else { return None };
        // More than the last of the three, or the other way round.
        let (when, probes) = if p.def(when).op == Op::BoolNot { (p.def(when).args[0], other) } else { (when, then) };
        let [last, number] = two(p, when, less)?;
        (is(p, last, 2) && here(probes)).then(|| of(number))?
    })
}

/// A program that writes such a list, or one that reads it and nothing else.
pub(super) fn list(p: &mut Clean) -> bool {
    match (written(p), read(p)) {
        (Some(above), None) => edit::each_line(p, |e, line| {
            let found = matches!(*line, Stmt::Let(v) if v == above);
            if found {
                e.p.values[above.0 as usize].args[1] = e.constant(Scalar::U32, NEW);
            }
            found
        }),
        (None, Some(found)) if kind(p, found.place).is_none() => cut(p, &found, None),
        _ => false,
    }
}

/// A program that lights what a ray hit, of a probe or of a pixel.
pub(super) fn hit(p: &mut Clean) -> bool {
    let Some(found) = read(p) else { return false };
    let Some(kind) = kind(p, found.place) else { return false };
    cut(p, &found, Some(kind))
}

/// Cuts the word where the new form does; one of pixels, by its `kind`, where it
/// was cut before. The question is one for the whole wave.
fn cut(p: &mut Clean, found: &Read, kind: Option<Value>) -> bool {
    let mut numbers = None;
    edit::each_line(p, |e, line| {
        let Stmt::Let(v) = *line else { return false };
        if v != found.probe && v != found.ray {
            return false;
        }
        let [low, bits] = *numbers.get_or_insert_with(|| {
            let new = [mask(NEW), NEW].map(|n| e.constant(Scalar::U32, n));
            let Some(kind) = kind else { return new };
            let [first, three] = [PIXELS.wrapping_neg(), 3].map(|n| e.constant(Scalar::U32, n));
            let number = e.make(Op::IntAdd, Ty::U32, &[kind, first], v);
            let pixels = e.make(Op::Compare(Compare::UnsignedLt), Ty::BOOL, &[number, three], v);
            let old = [mask(OLD), OLD].map(|n| e.constant(Scalar::U32, n));
            [0, 1].map(|n| e.make(Op::Select, Ty::U32, &[pixels, old[n], new[n]], v))
        });
        let args = e.p.def(v).args;
        let word = if v == found.ray { args[0] } else if is(e.p, args[0], mask(OLD)) { args[1] } else { args[0] };
        let new = if v == found.ray { e.def(Op::ShiftRight, Ty::U32, &[word, bits], v) } else { e.def(Op::And, Ty::U32, &[low, word], v) };
        e.p.values[v.0 as usize] = new;
        true
    })
}

const fn digests<const N: usize>(of: [u128; N]) -> [[u8; 16]; N] {
    let mut out = [[0; 16]; N];
    let mut n = 0;
    while n < N {
        out[n] = of[n].to_be_bytes();
        n += 1;
    }
    out
}

/// The two that write the lists, the four that trace the first, and the one that
/// lights what hit nothing.
pub(super) const LISTS: [[u8; 16]; 7] = digests([
    0x8f8078d6204b45d52d4b93a998d5621b,
    0xee754d94632112fd2a47fb2be97dda79,
    0x1dfa276634207ac4ece44b6e75e6fa59,
    0x3dcbb353b81ebddaa8dfadfe69642b7a,
    0x58b5b109afd3952c09e22150f4f8328d,
    0xcedd4718c72e757ef9c18237d4fc6dad,
    0xe82c01af37fd1fa770ee8b2ca4fefb32,
]);

/// The programs of the materials that light what a ray of a probe hit.
pub(super) const HITS: [[u8; 16]; 341] = digests([
    0x01baf560d46b982438cce4342ad0536f,
    0x024661bd743dfb359bd644ef12005d29,
    0x02cea14fc6defbfc3c05abf49881b65b,
    0x03374e0a2c5132f559de6d26d65b2934,
    0x03ba47887d04b8509f1a189971b18802,
    0x059e91d5e0d89bf7e2676d766313fa2c,
    0x05e46b042ef5afa8d223e85953e00be3,
    0x06db0892738e262c9ba11cb141ed87f2,
    0x0710d0dd7096449f2ac3c87463ca3364,
    0x074e78c08417fb1fc3057e553764978d,
    0x078f42f9ae2547150dcb90991a9fdd73,
    0x0811696b9c1db2e5e185521728491a3f,
    0x09ad63f0fad45d4bff975252506061f8,
    0x0a71b4d2994899951e70a39d978be4d3,
    0x0a886129d5c7c933faa7371ed5e13d2e,
    0x0ab15024e7c727a7ebbe25b6b7514b5c,
    0x0b3fb5aae52477ed1ded9b85374903b3,
    0x0b53432888947bc185f72d9acc526c55,
    0x0b67a00b1f0f1a3bde0eac05dec4d509,
    0x0be5217297ebb20fd8e89994afc2ae0e,
    0x0d245e984162caee2f78d7a8180fd1a0,
    0x0d39f743e1a005836e9e93ee83e80ebe,
    0x0d4a65d1fd95fe4dea8c665920622fbd,
    0x0e9dbc01224329f60444552f27c7485b,
    0x0f34da6f0b9610865bd9536f71b8c5e2,
    0x0fe809a7b78366d707a579e8a78111fa,
    0x102042fa41c393b70e342d70e7142dc8,
    0x105b39439b3536690bb2e38c12bcd18a,
    0x10c5ead876c05ca726c6887bf779822b,
    0x11305465d188ba36b51745ff364b8139,
    0x11c108c8da1d61169d71b6d1b4172412,
    0x11d0cbb88ca652b7df06fc5d631dce53,
    0x130e44b26c119c3f8d9136d55777c411,
    0x14d872d19cf99ad82a30c343fbd82318,
    0x151bfc1f1e32a1847f25e5cc18c7b0b8,
    0x16255e306d6651f028e9aa08fe508365,
    0x16c05c1bc5e6294d96ba15701a35e3fa,
    0x19dd38b986908af08a93f08fafcd4b63,
    0x1a40ac3c45370ed39bebaf30b51cb42f,
    0x1a828230aa154a06c6620aac0b6d0e17,
    0x1e905be880fdc52a8e0ad15ea73dbf90,
    0x1ecb272ee5fa2d2336aca42007d05268,
    0x1f79637ee2e1dd0ab26d8515abc1a88b,
    0x1fc93dccaaf4572e381fb25ea240d545,
    0x208e38a55d3ad5c8bab3c5d64836e03a,
    0x2099b8ce57edb52423e13b24c6dcb1df,
    0x21e1ba88f73dca024f6fbd495f5dd1fd,
    0x21fdfb3113d8597a0617d7a534bd8d2f,
    0x2342d69c15c03b767ec945de46f786d6,
    0x2397aef40dde2ae2d6c71c19b5b82d6e,
    0x2402c5adb14635a0afc881086075e669,
    0x242318253c2b30b027a8f9425381e359,
    0x247f07129caac4f241abbfe5be6251a6,
    0x256f3c9adbb2efa812007204dfe0dc72,
    0x27c4c5297a8e487d9d16b0fea112b8e1,
    0x27f6bde2d81c1151bff167be5e3853d4,
    0x284787353755f9a0247e7439cd32ad7c,
    0x28baf26bc0d659ef34eae25e4624fbf5,
    0x294ed72bd7a21b82b4e4f86649ccd32b,
    0x2a7262673d68231031bba7cc3d8fddb0,
    0x2bce7c02950ae2ef7abcdd8a01f34ef8,
    0x2be04f49f3bf06767435b3982978aa4d,
    0x2dde356c952f149642686e64ad631c5a,
    0x2f258cfbc2d84047f22a5a4edc2ce28a,
    0x2f2a1ce1a63cf09770805ee2bdac24d7,
    0x2fec944f44e0b27482c85ba504d65181,
    0x300ea34e9910865be7b82f4c21f04f58,
    0x31f1c6c7579606ab314956751c37f34d,
    0x32ad6c9eaeac31ad86c61ea328645601,
    0x32bcad45da7e1d447fc288a7b62784af,
    0x3456ff6618006bca2832c80c9d2a2d28,
    0x359173b7b0f98b8459f5d424daeef95f,
    0x366d6942e69db10263ca2a26bb79d999,
    0x36c1064c7154a29759feda43cad9fa34,
    0x386d2e4990c955ed013f05f091924e7b,
    0x38e0afbca0557453eee053696a8ae629,
    0x39dbf3ae6ef6dd0981a43e6aaf33483e,
    0x3a127a8a70a9b89420c7d6317c48f2af,
    0x3c3523647e01d79c32b17db24c6d4ba4,
    0x3db102f7d01af0c00ac36f53dc06dff7,
    0x3e5b83fe30c9b85ef074e931c3582b2b,
    0x3ec3bee6f4de34eae0815077c78db7ff,
    0x3ecca1c5e0f06bef33b13b52e635ab73,
    0x41088d2556414369cd55cfcd6b7cd96b,
    0x4125c413ddb4eec1cc9c8585ecb372ef,
    0x415ad27669e8d1601ff3e62eae19f52a,
    0x4198d1a4f36cf7560d5e0cc18be422ee,
    0x42294818034c17cf12e5e569695fb32a,
    0x4377300e8280a8aa2c639e56f2186a10,
    0x441a17983940a1042f9e5491f293f2f5,
    0x44834313d75bcb838244376a540a4be4,
    0x46233b2bbc6de9d9f61e7acb47601bf5,
    0x466461e5a75f8dfe89ade90285f87a5b,
    0x486ab65ff197c876b7723fe5452dc763,
    0x48b55fc6260de94b0de0d9f6ff96cb45,
    0x490826f8b9ce6f73089840d9ecd46807,
    0x49f0a210bae01a9065f579341dcf4602,
    0x4a04ac2b9298370d19808f2f723bf8dd,
    0x4a754f838de3dd36f6f1cd599ced8196,
    0x4a844e15d2d99db78f3cbcf6ef02e507,
    0x4b95aeb543d67cb7bc677289e6f510de,
    0x4d6ef5ce14b877c588f04705ff3765e5,
    0x4e49fbf8b90889c0f11e504776c328cb,
    0x4eee5231b34c4671f96288a8e732b3a6,
    0x4f094e039661f6e6f07cddc11c53e9dc,
    0x4f90dac68003665dc1fdd54dbebabad9,
    0x4fe7b98892642af699a6574392f91350,
    0x4ffa5fb395cff21fa9a38a28d9f33261,
    0x517a7ef5938b958ad4194615eca0ef2d,
    0x5202428665fc365fe9f2b076f29909e4,
    0x521173a3052f39ef6e9192881c5be714,
    0x5221712af64526b9e02706d5ff500c9f,
    0x52cf06488480b54bf5c2d99925960e8c,
    0x52cf35b1a60eb85976eed27b11ebc5ce,
    0x52ef2762ce5d3d824c27f4c83654514f,
    0x5507e7695bc119e9687bb92c9aa4bacb,
    0x56070f23b1a0e3fb01b7f8bf5ed44bea,
    0x56b5a1f8a5ac6d495697c9071775d6cd,
    0x572c5c72afb22fad98a522debe22a882,
    0x5b5ccb2b893ef96e64c361837b205a8d,
    0x5b70e2aeec25e47784a65450ee4fa827,
    0x5b94cf3eaf5896b773c4142538cf00d0,
    0x5bb63409ab1770290ef69ae53eb5b5fc,
    0x5bc10228cf6634be7512887e31e2d118,
    0x5d51379cc55fbffd39cd29b504e53707,
    0x6045ff789c8fd44e8815a67d077f4563,
    0x60ca4207a361287fd0cec714e404b286,
    0x619d17b31e2477780416387bc4e23b44,
    0x633e6bafdb9c7c6281afe81acff47599,
    0x63a964983351e86d6528e850186d5fb3,
    0x642e377055bae149fc378a2cc1060678,
    0x677b0ff9b0cfd7b3797944aef6ab047b,
    0x69644d8d2aac613450b0318560ee8445,
    0x69efef332a61b83b669667d2790963ab,
    0x6a65b765ea869f117fb039ec9fb26da0,
    0x6a84d650b03f9032651ee7ad31532617,
    0x6b09e86847aefe526a4f7e0f5d43d496,
    0x6b72006ead47aa7d95a923a98fa588b6,
    0x6bb9cae3c62230addc3230f10fb7fbe3,
    0x6f7aa4a20e921e8e00f4ec9a289a43ce,
    0x70141f8d60f79e77e807888b9d0ad978,
    0x71047b2d1daaaa60e7caa8823e7e3508,
    0x71ccdb70bade887dfc18d9a5aab6786d,
    0x73012ce5e659aa745e1f78957392146f,
    0x744c78e2963a67839c7e803c258f17da,
    0x758acca474cc2c67a62340be46dd878d,
    0x77c0f784ef47c870c6771addd1f90a16,
    0x786581f1c5fd8e54c7bc1a1a424ac4e2,
    0x7adb5b91d27d88e754b6b3ff2ce37ffa,
    0x7b0054c21cfc693b2aeabfd498693b2d,
    0x7c92cdc8c1c3859f480f4767515577fb,
    0x7cb020ae893783da52bd083952cb35a0,
    0x7e089ab82addb1047fae102a4ea3909f,
    0x7e7b3b404f745dbb76489fcbc88aebbd,
    0x7e87d31c92b2b0367cb9b43e6caca0ee,
    0x7f11275bd54047eb06c2380bf57996e4,
    0x802b9779941a2297456eb2632397960d,
    0x809de88ee1ebc2ef3d109603257f2cf9,
    0x8286b7e14d0e9aed373fef78709a78a1,
    0x82b13f6ade3e3c921c0ec0da04a7d9c2,
    0x836041029375db6705ebb03d6a83946b,
    0x83af604b6e773f8612253db972a1b9f5,
    0x852d5339d52198b38453cfe89cb954f9,
    0x869fcb7e5d180b66d2c9a164b97d89ad,
    0x86cc38a2f5062687c49ff181f9dfd471,
    0x87168c4a8b341764726f7f161fbe60cf,
    0x875f7bdb955fbcddcd5fcff95fd069e1,
    0x899ba1cb68c6854aae25f7e93f23c2b9,
    0x8aa45f960dfb79e12ee913bcd6c9f8e4,
    0x910a013d4340bbf7f7ff27c69c63f8ef,
    0x9123fa0d00a873895b493093f6f21512,
    0x91d26dce4d4a138df23d8860720024c9,
    0x91e4c45d1d1ef155a56ab32189e93a38,
    0x922c99238eceb036d1798b6978c6e7be,
    0x92d223b5eb66e05e5f459d769f362728,
    0x933181b6866fd918a4ff9aac07cfd19e,
    0x93aacd5ee64c4dd6c9447ddcd6727ca2,
    0x941f30fc0504b31f5608d2da15f2cbbf,
    0x943c5ff942ec8993104338aa2092e8b9,
    0x94aae38ab3844e92a7c503ad9264e8a2,
    0x956a06cc94b96cbf415a30ca0eec4ecd,
    0x95f50647c852931b161841ba03b195b3,
    0x96587db33090ffc144f25346394e0e1a,
    0x96eda12bc33ba749a174ad303995ab86,
    0x97bbb1f2c811701cf595b64231a30c33,
    0x99132f5f86abedfb84eb15415e2b4c52,
    0x99724683e3bd6bcc26463557a35114c0,
    0x998d5958dbd5f73c2b4605adadd19a14,
    0x9a4afc79f2694be7fad3e0ec33cce5a3,
    0x9a5a98e901d64ed04bbd09fd2652a439,
    0x9c9fcf7c3d2d86049342bd6a18397ed3,
    0x9ca80ce17c8941e55ed62dee77334d48,
    0x9db9d346cf02675aadd9a70051eeb081,
    0x9e371476d7f2b8fcf83d9d5c4a2376f6,
    0x9e55a9d397f2439e3757a3b8cd036b2a,
    0x9e9ae7f778cc55f3a978bea59c06631d,
    0x9f9776631e4e82f04bb481e0985af68a,
    0xa0bafa6c8abf0301a192cc0b88b1ce2e,
    0xa0dc97803458a2745791979b0ec82487,
    0xa17e3e0f939fe11ccf4320ab233634c1,
    0xa18959003e8f1967c59afe06f90842ab,
    0xa1cb7c83c3fa8d29aa21ba3f12c4e4ed,
    0xa1f36a3c2c0039479a85c6437fbf538a,
    0xa260f31ebe72420a3abd3978059b9a14,
    0xa43761e917822fa2337e55f6a94d2eca,
    0xa51b2bf6707da72dabbef0b935cceab1,
    0xa625e4eb26b8449eca1c2b363b0d3b4e,
    0xa6dd692784c13826858ccf44017d2248,
    0xa893bf146690c5abe9fab76d95c924f5,
    0xa9246157eb59efee4e29749a2ff7f18e,
    0xaa5d9c3edf35208c48238fbfeb1dae05,
    0xab9170026bf34e2f9dc8f602a63d5477,
    0xaba0a595b2117a325c29c5c09dc1c078,
    0xabf084ebe7a2fb2db480452bfe8f2c01,
    0xacd2936ae535d92a373df9074a5d9d41,
    0xacda7b8d9011a2ffdb218d5652b53ff8,
    0xad17f3221c9ecb37240e72c85cea682b,
    0xad4b89eaa5d2abed89309bc1da329aa1,
    0xb00103495ccef8b55aaa702c8f74bf6e,
    0xb0c47bc2d714dfe33a03ba882f6c77f8,
    0xb1f7785ac05228f4f3bccc87c9ba4176,
    0xb2412c3d08c8f05a741fd66766989215,
    0xb3a2a6cc0e11acf5796b27be82378ca6,
    0xb40f538d8e713862196bd0fe7e2dca27,
    0xb47faedcc2f8af5f0adfd4dfec73697e,
    0xb5b781ce0eff7b30dbf85fad2d0800bb,
    0xb5cb5ccb943b2952091a978b73a813d1,
    0xb6c0a4b9d8386a178ef562756b780757,
    0xb6faa0398d024838ec48a3221e204618,
    0xb72cb389ff8d58828a5d93f552c7d4f1,
    0xb78172b5b0b161b59481c58844c78bdd,
    0xb825edaa2b3d663a6bcd743a100ae3a6,
    0xb84850278023a298c0a1adffdf149107,
    0xb89b36f096ad747841c97fdcd128e0bb,
    0xb8a812f7628b5a26749a54a2acddfcf5,
    0xb8bdd7e07284abec0cb6459e1d96ac2e,
    0xb95dc21d318f39d0835419e9444a5431,
    0xba1d07c3e1676fb7c5b60d62309fa597,
    0xbcd8e0332fb691428a0baa5328566aaa,
    0xbce97400484810a4d94112dc876e1d33,
    0xbd1a59c0336061286d9cb2d5e229dd3b,
    0xbf83f2e1ebdc654accee3940905bb97b,
    0xbf98f200f30ed945ae7de119bfd85c7d,
    0xc1867506f4ebdde4c646111cdc072859,
    0xc194feeefb0d4421d685d74031c1b182,
    0xc1c4792b79e0df6e7edc23bf53968ad7,
    0xc2250842a15d7ddd9a1d62b0884c94bd,
    0xc27930a20cf2ccde6ec2191bdba7f006,
    0xc2b90bdcc5de05f5e523d61eaff8f84f,
    0xc35a609748b3a76b2eb70a21b446d533,
    0xc35a9261689bfc09e856d09e21b19ec3,
    0xc3f2a6feaa97f3b3901af29e1d4b9c7b,
    0xc43627c52f3ee2e6f4881d9447f01781,
    0xc463d69c9d42d5472066df3f4a7add86,
    0xc46c016d59343478c6a58d63b95e1fd6,
    0xc4c9dcc72988705b6962a4b380aada8f,
    0xc5acf4e2a7b71f992902cf73d41ada03,
    0xc607c3da40e1fd5943ce1de989b630e8,
    0xc62bcb00e18602679af724638f5e4767,
    0xc6df3f91790edc2d3adc021261027b0a,
    0xc8bcf289067509e619d00f63f2a99b37,
    0xcab73e9aebc2a97bdf8a583d51686c71,
    0xcabf2563aeba4a297d59e279e619e3c4,
    0xcb8390cf72c26195362a364f2115d27b,
    0xcbd512b1c171f0b9318e8a6a66c92ee8,
    0xcd80d59a542082ad97f728759c0c2b58,
    0xceed0974871243666b663cc5687e0555,
    0xcf5ec5d1d5b3a15218e905e6963f0ad5,
    0xd021d45b2e4283a67ed5eff9973b10e5,
    0xd109fc5d19fd27e557749ec5f6353ec4,
    0xd133bb2a1aaae79025887a629a342c6c,
    0xd311a840699c42c9228d6380a9ce10bf,
    0xd389df16a695fa88f3b3be7245c314bc,
    0xd3f2b5dd1cb485e36169f14855ecf092,
    0xd404191dee40cb649fbe88e40f7c16d8,
    0xd4d9d97e17c25f721be0c289add8ffae,
    0xd51c6d48cb5d6f7e39cac13019d6eb1f,
    0xd5208018eb7850a73eee1c45ea9b1def,
    0xd54f148da925d62c0330749ff7d7c8c6,
    0xd75f6ed860efaef068b266a4c08df5a9,
    0xd7d593e33b342d5228c4c12ebe923cb7,
    0xda13355997004ec917d7c49987b47b34,
    0xdaba80f120be389ab8b44cffd913069f,
    0xdb1933bea997f1dc7b95c3bc82e0ecf4,
    0xdb5404eb651b9de4b65b53941ea829ea,
    0xdb6ea993423e128d1a23d05cc9ded93d,
    0xde07b70dcb08467c988ff61192561f52,
    0xde10ee06c3948f67c060283914f814c3,
    0xe009cb387013d930988d550c5463b479,
    0xe024b10bb55cbd791f529bfa3d3f1500,
    0xe0babad508495b3454ffcd2256fe0001,
    0xe13594d3d30389a4d93485bb6dc4fcb6,
    0xe135c704d65a670a4ede3c453754ac3e,
    0xe172a6f9e38543665d4ebfc66d8fdb5d,
    0xe18c1745922b7b40afc7b9ac48958c65,
    0xe23233f82c0be653ba3a63ea2367209b,
    0xe2e44715b9a6c89c71faf0b6be9ae374,
    0xe2f1cbfa61538f1bd0989df05fac1cf8,
    0xe314deae2616cb0d7cc39a85ef6913e9,
    0xe3c03b7aa689fa9bcda5b44d29165398,
    0xe449a0d5def77cc7c912413cf63fd40f,
    0xe4f8a12df02c65544e5fe4b1b6a5f3b2,
    0xe67acf6e1fec4889410931a47aacaf6e,
    0xe69d9c29387b77991167a272415cfeca,
    0xe71124bcfd2aa5dca2e8fddcb8d6f56f,
    0xe72d859cf9029804e077feae33f59ded,
    0xe8cfbb3ccd62a6fcafebe2381abc1e32,
    0xead17a2c84e8f83652817fd09d0efeba,
    0xeb7b2fa279aea3076b74ec8f2fb06285,
    0xec2e1355d3a9cacddc6a4b30a25fb479,
    0xec9b679fda7520651580ad5707465693,
    0xed8684906aee1dae748c5dcb017479a0,
    0xedf612af2ea9c736f35ec67de3e8d2e6,
    0xef4a31e89c0d046d6cd504df3fdca995,
    0xef531565af005681bba27a90bfd8a06c,
    0xf1e5e21a5e6cd9d7a90a9a9517a7811b,
    0xf2042cec44881a634e9056d9c46a2b72,
    0xf24d84f94efa1e65b842ba4ba2df8ada,
    0xf36ffe949057625e96fd125903d01c27,
    0xf4dc9420f3c9afb7e383110b2fc2042e,
    0xf5fdb8b3b292d7b8f9da6859f689525a,
    0xf7398bdacff76d5fbc6ff5b265ed4b1b,
    0xf750dc1e464fc18415647578496c6c68,
    0xf7b032125c759e106b181db9dc0b1242,
    0xf7d2247d1e203fe7d6ee68d688ed5f46,
    0xfa299dd203830a885ad4c0bd5586de68,
    0xfa39763ce67ee6ee6fc5dc31e6013270,
    0xfa3fea967d86f7fe09fa84e29e356ded,
    0xfa4aca549e953ee7c6e1f0322c5abdcc,
    0xfa576b9c17f03575338c3e3750d4b70c,
    0xfa6c451baf2b15f42bd1bd5102e978b6,
    0xfac62644b340a137b99d4677b40f5b8f,
    0xfb5cbe4ba76c6d6ca32a6514201cf7b1,
    0xfc303dd5302874afd99b5367b43bfa9e,
    0xfcbc97392b7c88f0ae3122c5054e99bf,
    0xfcf632d0f92b355034e332307498276f,
    0xfd470d2ca428b03eb052128c3feea24d,
    0xfd73030549c01f4dba0c2b72803c63ab,
    0xfdc28b4ca1ec3419db509ee739c21f96,
    0xffacdf84b20728651c8b6f117ab69a56,
    0xffee2b8b29e1572aafc493648e0ee197,
]);
