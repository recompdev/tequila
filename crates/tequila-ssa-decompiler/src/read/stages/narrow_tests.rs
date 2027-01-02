use super::*;

/// What each line of a wave of 64 lanes asks.
fn of(code: &[u32]) -> Vec<Asks> {
    let bytes: Vec<u8> = code.iter().chain([&0xBF81_0000]).flat_map(|w| w.to_le_bytes()).collect();
    let all = asks(&bytes, true).unwrap();
    all.into_iter().map(|a| a.1).collect()
}

const KEEP: u32 = 0xBE82_047E; // s_mov_b64 s[2:3], exec
const WIDE: u32 = 0xBEFE_0A7E; // s_wqm_b64 exec, exec
const FIRST: u32 = 0x7E08_0500; // v_readfirstlane_b32 s4, v0
const DROP: u32 = 0x87FE_027E; // s_and_b64 exec, exec, s[2:3]
const COUNT: u32 = 0xBE84_106A; // s_bcnt1_i32_b64 s4, vcc

#[test]
fn only_live_lanes_answer_behind_the_last_read_of_the_quad() {
    use Asks::*;
    assert_eq!(of(&[KEEP, WIDE, FIRST, COUNT, DROP, FIRST, COUNT, WIDE, FIRST]), [Narrow, Narrow, All, Live, All, Narrow, Narrow, Narrow, All]);
}

#[test]
fn a_mask_kept_there_brings_no_helper_back() {
    use Asks::*;
    // s_and_saveexec_b64 s[6:7], vcc; s_mov_b64 exec, s[6:7]
    let (then, again) = (0xBE86_246A, 0xBEFE_0406);
    assert_eq!(of(&[KEEP, WIDE, DROP, then, again, FIRST])[5], Narrow);
    assert_eq!(of(&[KEEP, WIDE, then, DROP, again, FIRST])[5], All);
    // s_or_saveexec_b64 s[6:7], -1: a sum over the lanes that ran.
    let sum = 0xBE86_25C1;
    assert_eq!(of(&[KEEP, WIDE, DROP, sum, FIRST, again, FIRST])[4..], [Narrow; 3]);
    assert_eq!(of(&[KEEP, WIDE, sum, FIRST, again, FIRST])[3..], [All; 3]);
}
