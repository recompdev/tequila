//! Issue #2806: the shadow-mask atlas of the constant-cost local shadows holds
//! the visibility itself, a byte the tiled lighting reads as byte / 255: every
//! program of it stores and reads it without the console's square root and
//! `class << 6 | value`. The translated writers' rules store `round(255 v)`;
//! the replacements go through `shadow_atlas.hlsli`, and those of the native
//! version (`shaders/native-replace`) through `lamp_history.hlsli`. And the
//! lights of a tile past the sixteenth, which the title leaves out.
//!
//! Here, not in `src/`: `emit/by_hash.rs` is among `larp_shader::sources`, and
//! a test added to it would change the key of every kept translation. The rules
//! are read from the text of `emit/by_hash/code.rs`, whose table is the
//! crate's own.

use std::path::Path;

/// The words of every rule of `code.rs` whose `fnv` is `fnv`, in table order.
fn rule_words(fnv: &str) -> Vec<u32> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/emit/by_hash/code.rs");
    let text = std::fs::read_to_string(path).unwrap();
    let mut words = Vec::new();
    for rule in text.split("Code {").skip(1) {
        if !rule.contains(&format!("fnv: {fnv},")) {
            continue;
        }
        let list = rule.split("words: &[").nth(1).unwrap();
        // Up to the list's `]`, past the comments (which name registers as `s[36:37]`).
        for line in list.lines().map(|l| l.split("//").next().unwrap().trim()) {
            let (line, end) = match line.split_once(']') {
                Some((line, _)) => (line, true),
                None => (line, false),
            };
            for word in line.split(',').map(str::trim).filter(|w| !w.is_empty()) {
                let hex = word.trim_start_matches("0x").replace('_', "");
                words.push(u32::from_str_radix(&hex, 16).unwrap());
            }
            if end {
                break;
            }
        }
    }
    assert!(!words.is_empty(), "no rule with fnv {fnv}");
    words
}

/// `words` in SP3 syntax.
fn text(words: &[u32]) -> Vec<String> {
    let mut bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    bytes.extend(0xBF81_0000u32.to_le_bytes()); // s_endpgm, so the decoder ends there
    let insts = larp_shader::gfx10::decode(&bytes).unwrap();
    insts[..insts.len() - 1]
        .iter()
        .map(|i| i.text(false))
        .collect()
}

#[test]
fn translated_writers_store_the_visibility() {
    // e6ac855a4cddb16d (ScreenSpaceOnlyCheckerboard): the lane's own value,
    // then the other pixel's.
    assert_eq!(
        text(&rule_words("0x342a_9848_c7dc_1377")),
        [
            "s_nop 0x0000",
            "v_fma_f32 v9, lit(0x437f0000), v9, 0.5",
            "v_mov_b32 v6, v7",
            "v_fma_f32 v6, lit(0x437f0000), v6, 0.5",
            "s_nop 0x0000",
        ]
    );
    // eb9a057a81d18c42 (ScreenSpaceOnlyFullRes)
    assert_eq!(
        text(&rule_words("0x40c3_10aa_bce1_82f4")),
        ["s_nop 0x0000", "v_fma_f32 v5, lit(0x437f0000), v5, 0.5"]
    );
}

/// The classifier's rules, run for one lane: which weight a light gets, and
/// with how many rays it is traced.
#[test]
fn lights_past_the_sixteenth_of_a_tile_are_traced_with_the_fewest_rays() {
    use std::collections::HashMap;

    fn value(regs: &HashMap<String, u32>, operand: &str) -> u32 {
        match operand {
            "0.5" => 0.5f32.to_bits(),
            _ if operand.starts_with("lit(0x") => u32::from_str_radix(&operand[6..operand.len() - 1], 16).unwrap(),
            _ => operand.parse::<i32>().map_or_else(|_| regs[operand], |v| v as u32),
        }
    }
    fn run(regs: &mut HashMap<String, u32>, code: &[String]) {
        for line in code {
            let (name, rest) = line.split_once(' ').unwrap();
            let rest: Vec<&str> = rest.split(',').map(str::trim).collect();
            let of = |i: usize| value(regs, rest[i]);
            let float = |i: usize| f32::from_bits(of(i));
            let result = match name {
                "s_nop" => continue,
                // (One lane, so its own bit of a mask is all there is, and exec is on.)
                "s_mov_b64" if rest[0] == "exec" => continue,
                "s_mov_b64" | "v_mov_b32" => of(1),
                "v_lshrrev_b32" => of(2) >> (of(1) & 31),
                "v_lshlrev_b32" => of(2) << (of(1) & 31),
                "v_add_nc_u32" => of(1).wrapping_add(of(2)),
                "v_cmp_eq_u32" => (of(1) == of(2)) as u32,
                "v_cmp_le_i32" => (of(1) as i32 <= of(2) as i32) as u32,
                "v_cmp_gt_f32" => (float(1) > float(2)) as u32,
                "v_cmp_ge_f32" => (float(1) >= float(2)) as u32,
                "v_cndmask_b32" => of(if of(3) != 0 { 2 } else { 1 }),
                "s_andn2_b64" => of(1) & !of(2),
                _ => panic!("{line}"),
            };
            // A mask is named by its first register in some places and as a pair in others.
            let first = rest[0].trim_start_matches("s[").split(':').next().unwrap();
            if rest[0].starts_with("s[") {
                regs.insert(format!("s{first}"), result);
            } else if name.starts_with("v_cmp") {
                let n: u32 = first[1..].parse().unwrap();
                regs.insert(format!("s[{n}:{}]", n + 1), result);
            }
            regs.insert(rest[0].into(), result);
        }
    }

    let code = text(&rule_words("0xb65c_23c4_01d0_60aa"));
    let counted = code.iter().position(|l| l.starts_with("v_lshrrev_b32 v42, 1, v38")).unwrap();
    let rays = code.iter().position(|l| l.starts_with("v_cmp_gt_f32 s2, lit(0x3e800d1b)")).unwrap();
    assert_eq!(code[..counted], ["s_mov_b64 s[2:3], -1"]);
    // Sixteen weights that tell where they came from.
    let half = |light: u32| 0x3000 + 0x11 * light;
    for light in 0..40u32 {
        for scale in [0.75f32, 2.0] {
            let mut regs: HashMap<String, u32> = (0..8).map(|r| (format!("v{}", 23 + r), half(2 * r) | half(2 * r + 1) << 16)).collect();
            regs.extend([("v38".into(), light), ("v44".into(), 7.5f32.to_bits())]);
            run(&mut regs, &code[counted..rays]);
            assert_eq!(regs["v38"], light + 1);
            if light < 16 {
                assert_eq!((regs["v42"] & 0xffff, regs["v44"]), (half(light), 7.5f32.to_bits()), "light {light}");
                continue;
            }
            assert_eq!(regs["v42"], 0x7bff, "light {light}: over any least light, and not marked");
            let share = 65504.0 * scale * f32::from_bits(regs["v44"]);
            assert!(share > 0.0 && share < 0.1, "{share}: a light that matters");
            regs.extend([("v44".into(), share.to_bits()), ("s78".into(), 1.0f32.to_bits())]);
            regs.extend(["v2", "v3", "v40"].map(|r| (r.into(), 0)));
            run(&mut regs, &code[rays..]);
            assert_eq!((regs["v46"], regs["s2"]), (8, 0), "one ray in eight pixels, whatever the least share");
        }
    }
    // Within the count the least share still leaves a light out, and the rays go by the share.
    for (share, least, want) in [(0.7f32, 0.0f32, (2, 0)), (0.3, 0.0, (4, 0)), (0.2, 0.0, (8, 0)), (0.2, 0.2, (8, 1))] {
        let mut regs: HashMap<String, u32> = [("v44", share.to_bits()), ("s78", least.to_bits()), ("s[8:9]", 0), ("v42", 0), ("v2", 0), ("v3", 0), ("v40", 0)]
            .map(|(r, v)| (r.to_string(), v))
            .into();
        run(&mut regs, &code[rays..]);
        assert_eq!((regs["v46"], regs["s2"]), want, "{share} of the light, {least} the least");
    }
}

const ATLAS: [&str; 7] = [
    "96ccb14ef981fd85",
    "0e64f14fae060d04",
    "002e93a6cc2aa355",
    "07c93bfb77fecebb",
    "dbdbf36298727135",
    "b1eb5db361c10621",
    "c07823591d4c66c0",
];

/// The code of a replacement, without its comments.
fn code_of(dir: &Path, hash: &str) -> String {
    let text = std::fs::read_to_string(dir.join(format!("{hash}.compute.hlsl"))).unwrap();
    text.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n")
}

#[test]
fn replacements_keep_the_visibility_in_the_atlas() {
    let shaders = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders");
    if !shaders.join("replace").is_dir() {
        // vodka-rdna keeps no replacement shader sources (they come from VODKA's release).
        return;
    }
    for hash in ATLAS {
        let code = code_of(&shaders.join("replace"), hash);
        assert!(code.contains("#include \"shadow_atlas.hlsli\""), "{hash}");
        assert!(code.contains("shadow_atlas_pack("), "{hash} stores nothing");
        let native = code_of(&shaders.join("native-replace"), hash);
        // (The four that trace are one source.)
        let shared = ["lamp_history.hlsli", "07c93bfb77fecebb.compute.hlsl"];
        assert!(shared.iter().any(|name| native.contains(&format!("#include \"{name}\""))), "{hash}");
        for (code, of) in [(code, "classic"), (native, "native")] {
            assert!(!code.contains(">> 6u) & 3u"), "{of} {hash} reads the class at bit 6");
            assert!(!code.contains("sqrt(63") && !code.contains("mad(63.0f, sqrt("), "{of} {hash} stores a root");
        }
    }
}

/// `shadow_atlas_pack` and what reads it: dark is dark and lit is lit whatever
/// the history, and every other pair of value and class has a byte of its own.
#[test]
fn atlas_bytes_are_dark_when_dark_and_keep_their_class() {
    // As in shadow_atlas.hlsli.
    let pack = |value: u32, class: u32| if value == 0 { 0 } else { value << 2 | if value < 32 { (class + 1) & 3 } else { class } };
    let code = |texel: u32| if texel < 128 { (texel + 3) & 3 } else { texel & 3 };
    let mut seen = std::collections::HashSet::new();
    for value in 0..64 {
        for class in 0..4 {
            let texel = pack(value, class);
            assert_eq!(texel >> 2, value);
            if value == 0 {
                assert_eq!((texel, code(texel)), (0, 3));
            } else {
                assert!(seen.insert(texel));
                assert_eq!(code(texel), class);
            }
        }
    }
    assert_eq!(pack(63, 3), 255);
    // What the two screen-space writers store reads back as the same value.
    for v in 0..=1000 {
        let v = v as f32 / 1000.0;
        assert!((((255.0 * v + 0.5) as u32 >> 2) as f32 - 63.0 * v).abs() <= 1.0);
    }
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace/shadow_atlas.hlsli");
    if let Ok(text) = std::fs::read_to_string(path) {
        assert!(text.contains("((value << 2u) | ((value < 32u) ? ((cls + 1u) & 3u) : cls))"));
        assert!(text.contains("return ((texel < 128u) ? (texel + 3u) : texel) & 3u;"));
    }
}

/// Quarter and Eighth fill a tile from fewer rays (559d9f0184e15fe3).
#[test]
fn the_filled_atlas_byte_goes_where_the_filter_reads_it() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace");
    if dir.is_dir() {
        assert!(code_of(&dir, "559d9f0184e15fe3").contains("_5952 ^ 1u"));
    }
}

/// Full has one table entry for 64 pixels. Two individually constant
/// halves (top dark, bottom lit) must request a varying atlas tile.
#[test]
fn full_shadow_tile_combines_both_waves_before_allocating() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace");
    if !dir.is_dir() {
        return; // vodka-rdna uses the release pack.
    }
    let src = std::fs::read_to_string(dir.join("07c93bfb77fecebb.compute.hlsl")).unwrap();
    assert!(src.contains("[WaveSize(32)]") && src.contains("[numthreads(64, 1, 1)]"));
    assert!(src.contains("shadow_tile_any(_150 >> 5u, _13667 == 4294967295u)"));
    assert!(src.contains("return (shadowVotes[0] | shadowVotes[1]) != 0u;"));
    assert_eq!(src.matches("heap_rwtex2d_float(_13697)").count(), 1);
    assert!(src.contains("uint tileFlags = (_315 & 16u) | (_13684 ? 2u : 0u);"));
    assert!(src.contains("tileFlags |= 1u;"));
    assert!(src.contains("heap_rwtex2d_float(_13697)[uint2(_274, _275)] = asfloat(tileFlags);"));
    let (_, after_write) = src.split_once("shadowHalves[halfIndex] = part;").unwrap();
    let (sync, reduction) = after_write
        .split_once("ShadowTileStats a = shadowHalves[0], b = shadowHalves[1]")
        .unwrap();
    assert!(sync.contains("GroupMemoryBarrierWithGroupSync();"));
    for field in ["visibilityRange", "classRange"] {
        assert!(reduction.contains(&format!("min(a.{field}.x, b.{field}.x)")));
        assert!(reduction.contains(&format!("max(a.{field}.y, b.{field}.y)")));
        assert!(reduction.contains(&format!("tile.{field}.x == tile.{field}.y")));
    }
    assert!(reduction.contains("tile.moments = a.moments + b.moments;"));
    assert!(reduction.contains("tile.nearest = min(a.nearest, b.nearest);"));
    let (_, decision) = reduction
        .split_once("shadow_tile_stats(_150 >> 5u, _14790, _14767, _14769, distanceRatio)")
        .unwrap();
    let (stats, _) = decision.split_once("if (_14804 ? (_14818 || _14946) : _14946)").unwrap();
    assert!(stats.contains("float _14820 = tile.moments.x;"));
    assert!(stats.contains("float _14821 = tile.moments.y;"));
    assert!(!stats.contains("WaveActiveSum("));
}

/// DXC can sink a second ballot into each arm of the allocating branch, losing
/// the leader's bit from the other lanes' prefix counts (larpcity/larp #3958).
#[test]
fn local_shadow_allocations_reuse_the_ballot_that_reserved_the_slots() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace");
    if !dir.is_dir() {
        return; // vodka-rdna uses the release pack.
    }
    // (predicate, ballot before the atomic, mask used for the prefix) for
    // the atlas allocation and then for the 12-byte denoiser records.
    for (hash, sites) in [
        ("002e93a6cc2aa355", [(17684, 17685, 17706), (17749, 17750, 17769)]),
        ("0e64f14fae060d04", [(19378, 19379, 19400), (19446, 19447, 19466)]),
        ("96ccb14ef981fd85", [(22448, 22449, 22470), (22516, 22517, 22536)]),
        ("dbdbf36298727135", [(33430, 33431, 33460), (33514, 33515, 33546)]),
    ] {
        let text = std::fs::read_to_string(dir.join(format!("{hash}.compute.hlsl"))).unwrap();
        for (predicate, mask, prefix) in sites {
            let ballot = format!("WaveActiveBallot(_{predicate})");
            assert_eq!(text.matches(&ballot).count(), 1, "{hash}: {ballot}");
            let take = format!("uint4 _{mask} = {ballot};");
            let reuse = format!("uint4 _{prefix} = _{mask};");
            let branch = text
                .split_once(&take)
                .and_then(|(_, tail)| tail.split_once(&reuse))
                .unwrap_or_else(|| panic!("{hash}: expected {take} before {reuse}"))
                .0;
            assert!(branch.contains(".InterlockedAdd("), "{hash}: {ballot}");
        }
    }
}

#[test]
fn shadow_candidates_keep_shifted_vector_loads_and_validate_rays_before_tracing() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace");
    if !dir.is_dir() {
        return;
    }
    let text = std::fs::read_to_string(dir.join("trace_shadow_rays.hlsli")).unwrap();
    for (load, count) in [
        ("records.Load2(shadow_rays_shift_off(records_shift,", 1),
        ("records.Load4(shadow_rays_shift_off(records_shift,", 1),
        ("palette.Load3(shadow_rays_shift_off(palette_shift,", 2),
        ("buf_11832.Load2(shift_11832)", 1),
        ("buf_11832.Load2(shadow_rays_shift_off(shift_11832,", 1),
        ("buf_11938.Load2(shadow_rays_shift_off(shift_11938,", 6),
    ] {
        assert_eq!(text.matches(load).count(), count, "{load}");
    }
    for slot in ["_11832", "_11938"] {
        assert!(text.contains(&format!("ResourceDescriptorHeap[NonUniformResourceIndex({slot})]")));
    }
    let (before, _) = text.split_once("q.TraceRayInline(").unwrap();
    let (_, guard) = before.split_once("float t0 = max(tmin, 0.0f);").unwrap();
    assert!(guard.contains("!(t0 < tmax) || isnan(tmin) || any(isnan(origin)) || any(isnan(direction))"));
    assert!(guard.contains("return h;"));
    assert!(guard.contains("RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES"));
    assert!(guard.contains("RayDesc ray = { origin, t0, direction, tmax };"));
}

#[test]
fn local_shadow_tiles_read_the_entry_from_their_own_writer() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace");
    if !dir.is_dir() {
        return;
    }
    let helper = std::fs::read_to_string(dir.join("trace_shadow_rays.hlsli")).unwrap();
    assert!(helper.contains("WaveActiveBallot(true).x & (1u << leader)"));
    assert!(helper.contains("WaveReadLaneAt(entry, live ? leader : WaveGetLaneIndex())"));
    assert!(helper.contains("return live ? value : 0u;"));

    // Reconstruct the existing writer predicates from the lane swizzles.
    // Quarter interleaves its two tiles in rows 0,2 and 1,3. Eighth has
    // four independent rows. Each must read its own slot even if an earlier
    // row got a constant visibility instead of an allocation.
    for (hash, tiles, source, value, old) in [
        ("002e93a6cc2aa355", 1, "0u", "_17861", "_79[512u]"),
        ("dbdbf36298727135", 1, "0u", "_33649", "_77[512u]"),
        ("0e64f14fae060d04", 2, "_261 << 3u", "_19544", "_91[_19578]"),
        ("96ccb14ef981fd85", 4, "_237 << 3u", "_22614", "_92[_22651]"),
    ] {
        let text = std::fs::read_to_string(dir.join(format!("{hash}.compute.hlsl"))).unwrap();
        assert!(text.contains("[WaveSize(32)]") && text.contains("[numthreads(32, 1, 1)]"));
        let (_, tail) = text.split_once(&format!("tile_entry = {value};")).unwrap();
        let call = format!("uint atlas_entry = shadow_rays_tile_entry(tile_entry, {source});");
        let (_, stores) = tail.split_once(&call).unwrap();
        assert!(stores.contains("255u < atlas_entry") && stores.contains("4294967040u + atlas_entry"));
        assert!(!text.contains(old), "{hash}");

        let mut writers = vec![vec![]; tiles];
        for lane in 0..32 {
            let x = lane % 8;
            let y = lane / 8;
            let col = (((y << 2) & 4) | (x & 1)) + ((x >> 1) & 2);
            let row = (x >> 1) & 1;
            let (tile, writes) = match tiles {
                1 => (0, ((lane / 4) << 2) + (lane % 4) == 0),
                2 => (col >> 2, ((col & 3) | (((y & 2) | row) << 2)) == 0),
                _ => ((col >> 2) + (y & 2), ((col & 3) | (row << 2)) == 0),
            };
            if writes {
                writers[tile].push(lane);
            }
        }
        for (tile, lanes) in writers.iter().enumerate() {
            assert_eq!(lanes, &[tile << 3], "{hash} tile {tile}");
        }
    }
}
