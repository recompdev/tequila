use super::*;
use crate::corrections::{STEADY_HALOS, SWITCH, containers_of};
use crate::{Before, Card, Tight};
use std::collections::HashSet;
use std::path::Path;

fn code(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

fn words(code: &[u8]) -> Vec<u32> {
    code.as_chunks::<4>().0.iter().map(|w| u32::from_le_bytes(*w)).collect()
}

const NOP: u32 = 0xBF80_0000;
/// `v_mov_b32 v0, v1`
const MOV: u32 = vop1(0x01, 0, v(1));
const END: u32 = 0xBF81_0000;
const fn branch(by: i16) -> u32 {
    0xBF82_0000 | by as u16 as u32
}

#[test]
fn branches_and_addresses_go_where_they_went() {
    let program = code(&[
        branch(3),             // 0: to 4, over the edit
        NOP,                   // 1
        vop1(0x01, 0, v(1)),   // 2: replaced by three
        branch(-3),            // 3: to 1, back over it
        NOP,                   // 4
        0xBE84_1F00,           // 5: s_getpc_b64 s[4:5]
        sop2(0, 4, 4, LIT),    // 6: + 20, to 11
        20,                    // 7
        NOP,                   // 8: one put in front
        branch(-9),            // 9: to 1
        END,                   // 10
        0x1234_5678,           // 11: a table
    ]);
    let edits = [
        Edit { at: 8, has: &[MOV], put: vec![NOP, vop1(0x01, 0, v(2)), NOP] },
        Edit { at: 32, has: &[NOP], put: vec![0xBF80_0001, NOP] },
    ];
    let (out, moved) = edited(&program, &edits).unwrap();
    let out = words(&out);
    assert_eq!(out.len(), 15);
    assert_eq!(out[0], branch(5));
    assert_eq!(out[2..5], [NOP, vop1(0x01, 0, v(2)), NOP]);
    assert_eq!(out[5], branch(-5));
    assert_eq!(out[7..10], [0xBE84_1F00, sop2(0, 4, 4, LIT), 24]);
    assert_eq!(out[10..14], [0xBF80_0001, NOP, branch(-12), END]);
    assert_eq!([0, 8, 12, 32, 36, 44].map(&moved), [0, 8, 20, 40, 48, 56]);
    // Where the address leads is the table still: counted from behind the first instruction of the two.
    assert_eq!((8 * 4 + 24) / 4, 14);
    assert_eq!(out[14], 0x1234_5678);
}

#[test]
fn a_program_with_other_words_is_left_alone() {
    let program = code(&[NOP, vop1(0x01, 0, v(1)), END]);
    let edit = |at, has| [Edit { at, has, put: vec![NOP] }];
    assert!(edited(&program, &edit(0, &[NOP])).is_some());
    assert!(edited(&program, &edit(4, &[NOP])).is_none());
    assert!(edited(&program, &edit(12, &[NOP])).is_none(), "behind its end");
    // Out of order, and an address that is made in another way.
    let two = [Edit { at: 8, has: &[END], put: vec![END] }, Edit { at: 0, has: &[NOP], put: vec![NOP] }];
    assert!(edited(&program, &two).is_none());
    let program = code(&[NOP, 0xBE84_1F00, NOP, END]);
    assert!(edited(&program, &edit(0, &[NOP])).is_none());
}

#[test]
fn what_is_stored_unpacks() {
    for size in [0usize, 1, 0xFFFF, 0x1_0000, 200_001] {
        let data: Vec<u8> = (0..size).map(|n| (n * 31 >> 3) as u8).collect();
        if size == 0 {
            continue;
        }
        let stream = stored(&data);
        let mut blob = vec![0; 8];
        blob.extend((stream.len() as u64).to_le_bytes());
        blob.extend((size as u64).to_le_bytes());
        blob.extend(&stream);
        assert!(unpacked(&blob).is_some_and(|out| out == data), "{size}");
        // A wrong sum, and a wrong size.
        *blob.last_mut().unwrap() ^= 1;
        assert!(unpacked(&blob).is_none());
        blob[16] ^= 1;
        assert!(unpacked(&blob).is_none());
    }
}

/// Each is a program of its row, nobody else makes it, and the translator has no rule that looks for it by its hash, which the repair changes.
#[test]
fn every_repair_is_of_a_row_and_of_nobody_else() {
    let mut seen = HashSet::new();
    for repair in &REPAIRS {
        let hash = hash_of(repair);
        assert!(seen.insert(hash));
        assert!(containers_of(repair.row).any(|c| *c == repair.container), "{hash:016x}");
        assert!(!larp_shader::emit::ruled().contains(&hash), "{hash:016x}");
        assert!(!crate::eh_tuning_rows::has_builtin(hash), "{hash:016x}");
        assert!(crate::ours::digests(false).iter().chain(crate::ours::digests(true).iter()).all(|(own, _)| *own != hash), "{hash:016x}");
        let edits = (repair.edits)();
        assert!(!edits.is_empty() && edits.windows(2).all(|two| two[0].at + 4 * two[0].has.len() <= two[1].at));
    }
    // A row that is right only with other programs has no part of it here.
    let whole = |row: &str| crate::corrections::CORRECTIONS.iter().any(|r| r.name == row && r.together.is_some());
    assert!(REPAIRS.iter().all(|r| !whole(r.row)));
}

#[test]
fn a_switch_makes_only_its_own_programs_again() {
    let of = |said: &[(&str, &str)]| {
        let asked = Asked::of(|name| said.iter().find(|(n, _)| *n == name).map(|(_, v)| (*v).to_owned()));
        let mut recipe = String::from("all same");
        append(&mut recipe, asked);
        recipe
    };
    let (usual, off, halos) = (of(&[]), of(&[(SWITCH, "0")]), of(&[(STEADY_HALOS, "1")]));
    let [skin, water] = ["-skin-tiles", "-water-texel"].map(|row| of(&[(SWITCH, row)]));
    assert_eq!(off, "all same");
    assert_eq!((usual.lines().count(), halos.lines().count()), (11, 12));
    let changed = |then: &str, now: &str| Before { pack: Path::new("unused"), recipe: then }.changed(now).unwrap();
    let all = |row: &str| REPAIRS.iter().filter(|r| r.row == row).map(hash_of).collect::<HashSet<_>>();
    assert_eq!(changed(&usual, &usual), HashSet::new());
    assert_eq!(changed(&usual, &halos), all("steady-halos"));
    assert_eq!(changed(&usual, &skin), all("skin-tiles"));
    assert_eq!((changed(&usual, &water), all("water-texel").len()), (all("water-texel"), 3));
    assert_eq!(changed(&off, &usual).len(), 10);
}

/// What one lane of a console's card has after `code`: only what the repair of the water's maps is made of. The picture in s16 to s23 has `texels` a side.
struct Lane {
    s: [u32; 108],
    v: [u32; 32],
    scc: bool,
    texels: [u32; 2],
}

impl Lane {
    fn of(&self, operand: u32) -> u32 {
        match operand {
            0..=107 => self.s[operand as usize],
            128..=192 => operand - 128,
            EXEC => 1,
            256.. => self.v[operand as usize - 256],
            _ => panic!("the operand {operand}"),
        }
    }

    fn run(&mut self, code: &[u32]) {
        let float = f32::from_bits;
        let mut code = code.iter().copied();
        while let Some(w) = code.next() {
            let (a, b) = (w & 0x1FF, v(w >> 9 & 0xFF));
            let (to, low, high) = ((w >> 17 & 0xFF) as usize, w & 0xFF, w >> 8 & 0xFF);
            if w == WAIT_IMAGES {
            } else if w >> 16 == 0xBF06 {
                self.scc = self.of(low) == self.of(high);
            } else if w >> 26 == 0x3C {
                // A picture's size, of its first level.
                let place = code.next().unwrap();
                assert_eq!((w, place & 0x1F_00FF, self.v[0]), (0xF038_0308, 0x0004_0000, 0));
                let to = (place >> 8 & 0xFF) as usize;
                self.v[to..to + 2].copy_from_slice(&self.texels);
            } else if w & 0xFFFF_00FF == vop3(CMP_NE_U32, VCC) {
                let pair = code.next().unwrap();
                self.s[VCC as usize] = u32::from(self.of(pair & 0x1FF) != self.of(pair >> 9 & 0x1FF));
            } else if w >> 30 == 2 {
                let to = (w >> 16 & 0x7F) as usize;
                assert_eq!(w >> 23 & 0x7F, S_CSELECT_B32);
                self.s[to] = self.of(if self.scc { low } else { high });
            } else if w >> 25 == 0x3F {
                // `vop1`, `vopc` and, below, `vop2`.
                let x = self.of(a);
                match w >> 9 & 0xFF {
                    super::MOV => self.v[to] = x,
                    READFIRSTLANE => self.s[to] = x,
                    CVT_F32_U32 => self.v[to] = (x as f32).to_bits(),
                    RCP => self.v[to] = (1.0 / float(x)).to_bits(),
                    op => panic!("{op:#x}"),
                }
            } else if w >> 25 == 0x3E {
                assert_eq!(w >> 17 & 0xFF, CMP_NE_U32);
                self.s[VCC as usize] = u32::from(self.of(a) != self.of(b));
            } else {
                self.v[to] = match w >> 25 {
                    CNDMASK => self.of(if self.s[VCC as usize] != 0 { b } else { a }),
                    MUL => (float(self.of(a)) * float(self.of(b))).to_bits(),
                    op => panic!("{op:#x}"),
                };
            }
        }
    }
}

/// The side of the near water in metres, and the texels of its maps.
const WATER: (f32, u32) = (64.0, 512);

/// The console's own words of the repair, in front of what the program works out with them, at every level of `water_simulation`.
#[test]
fn the_waters_side_is_a_texels_in_the_consoles_registers() {
    let level = |n: u32| (64 << (n + 1), 64.0 / (64 << (n + 1)) as f32);
    let water: Vec<Vec<_>> = REPAIRS.iter().filter(|r| r.row == "water-texel").map(|r| (r.edits)().into_iter().map(|e| e.put).collect()).collect();
    let [speed @ .., height] = &water[..] else { panic!("three programs") };
    assert_eq!(speed.len(), 2);
    for three in speed {
        assert_eq!(three.len(), 3);
        // The cells come from the words in front of the side, into registers of their own.
        let (own, title) = three[0].split_at(2);
        assert_eq!((own[0] >> 6 & 0x7F, own[1]), (6, 0xFA00_0010));
        assert_eq!((own[0] & 0x3F, title[1]), (title[0] & 0x3F, 0xFA00_0018));
        let over = |cells: u32, side: f32, told: [u32; 2]| {
            let mut lane = Lane { s: [0; 108], v: [0; 32], scc: false, texels: [0; 2] };
            (lane.s[2], lane.s[3], lane.s[6], lane.s[7], lane.s[10], lane.s[11]) = (side.to_bits(), side.to_bits(), cells, cells, told[0], told[1]);
            let before = lane.s;
            lane.run(&three[1]);
            lane.run(&three[2]);
            // What is read behind it is there: what the title was told, and the side of a cell.
            assert_eq!([2, 3, 10, 11].map(|n| lane.s[n]), [2, 3, 10, 11].map(|n| before[n]));
            [lane.v[10], lane.v[9]].map(f32::from_bits)
        };
        for n in 0..4 {
            let (cells, side) = level(n);
            let told = if cells == WATER.1 { [0, 0] } else { [cells.max(WATER.1) / cells.min(WATER.1), WATER.1] };
            assert_eq!(over(cells, side, told), [WATER.1 as f32 / WATER.0; 2], "level {n}");
        }
        for (cells, side) in [(256, 1.0f32), (512, 0.3), (100, 0.07)] {
            assert_eq!(over(cells, side, [0, 0]), [1.0 / side; 2]);
        }
    }

    let [put] = &height[..] else { panic!("one place in one program") };
    let square = |cells: u32, side: f32, texels: u32| {
        let mut lane = Lane { s: [0; 108], v: [0; 32], scc: false, texels: [texels; 2] };
        (lane.s[32], lane.s[33], lane.s[34], lane.s[35]) = (cells, cells, side.to_bits(), side.to_bits());
        lane.v[9] = 0xC61C_4000; // (The title's number for no height, which it set before.)
        lane.run(put);
        assert_eq!((lane.v[9], lane.v[0], lane.s[32], lane.s[34]), (0xC61C_4000, (1.0 / f32::from_bits(lane.s[34])).to_bits(), lane.s[33], lane.s[35]));
        (lane.s[32], f32::from_bits(lane.s[34]))
    };
    for n in 0..4 {
        let (cells, side) = level(n);
        assert_eq!(square(cells, side, WATER.1), (WATER.1, WATER.0 / WATER.1 as f32), "level {n}");
        // Without a map all is the title's.
        assert_eq!(square(cells, side, 0), (cells, side));
    }
    for (cells, side) in [(256, 1.0f32), (512, 0.3), (100, 0.07)] {
        assert_eq!(square(cells, side, cells), (cells, side));
    }
}

#[test]
fn another_container_is_not_repaired() {
    for repair in &REPAIRS {
        assert_eq!(repaired_as(Asked::ALL, hash_of(repair), b"DXBC and no more"), None);
        assert_eq!(repaired_as(Asked::NONE, hash_of(repair), b""), None);
    }
}

/// With the game's files: each repair fits its program, the translation of every form takes it on each make of card and binds what it bound,
/// Windows' validator takes the DXIL, and the row of the clean program finds nothing left to do.
#[test]
#[ignore = "needs the game's folder (TEQUILA_TEST_GAME) and the Windows SDK's DXIL validator"]
fn every_repair_translates_and_validates() {
    use larp_shader::emit::validator::Validator;
    use tequila_ssa_decompiler::{clean::check::check, improve::improve, read};
    let game = std::path::PathBuf::from(std::env::var_os("TEQUILA_TEST_GAME").expect("TEQUILA_TEST_GAME"));
    let found = std::sync::Mutex::new(Vec::new());
    larp_archive::each(&larp_archive::files(&game).unwrap(), 2, |s| {
        if REPAIRS.iter().any(|r| hash_of(r) == s.hash) {
            found.lock().unwrap().push((s.hash, s.container.to_vec()));
        }
    })
    .unwrap();
    let found = found.into_inner().unwrap();
    assert_eq!(found.len(), REPAIRS.len());
    let mut validator = Validator::load(Validator::default_path().as_deref()).unwrap();
    for (hash, container) in &found {
        let repair = REPAIRS.iter().find(|r| hash_of(r) == *hash).unwrap();
        let new = repaired_as(Asked::ALL, *hash, container).unwrap_or_else(|| panic!("{hash:016x}: {} does not fit", repair.row));
        let (before, after) = (crate::native(container).unwrap(), crate::native(&new).unwrap());
        assert_eq!((before.stage, &before.layout, &before.used), (after.stage, &after.layout, &after.used));
        assert_ne!(before.code, after.code);
        assert_eq!(after.vgprs, if repair.vgprs == 0 { before.vgprs } else { repair.vgprs as u16 });

        let clean = |container: &[u8]| {
            let mut p = read::program(container).unwrap_or_else(|e| panic!("{hash:016x}: {e}"));
            improve(&mut p).unwrap();
            check(&p).unwrap();
            p
        };
        let (mut title, mut mine) = (clean(container), clean(&new));
        if let Some(to) = std::env::var_os("TEQUILA_TEST_KEEP") {
            let mut row = title.clone();
            crate::corrections::tune(container, &mut row, Asked::ALL).unwrap();
            for (end, p) in [("title", &title), ("row", &row), ("mine", &mine)] {
                std::fs::write(Path::new(&to).join(format!("{hash:016x}.{end}")), tequila_ssa_decompiler::clean::text::print(p)).unwrap();
            }
        }
        // (The digest of the game's program is still in it.)
        assert_eq!(crate::corrections::tune(container, &mut title, Asked::ALL), Ok(vec![repair.row]));
        let again = crate::corrections::tune(&new, &mut mine, Asked::ALL);
        assert!(again.is_err() || again == Ok(vec![]), "{hash:016x}: {again:?}");

        for card in ["nvidia-32+half", "amd-64+half", "amd-32+half+wine", "other-32+half"] {
            let card: Card = card.parse().unwrap();
            crate::set_card(card);
            let tight = Tight::of(std::iter::empty(), card);
            let [old, new] = [&container[..], &new].map(|c| crate::program_as_it_is(*hash, c, &tight));
            assert_eq!(old.len(), new.len());
            for (old, new) in old.into_iter().zip(new) {
                let (old, mut new) = (old.unwrap(), new.unwrap_or_else(|e| panic!("{hash:016x} on {card}: {e:?}")));
                assert_eq!((old.stage, old.form), (new.stage, new.form));
                assert_eq!(old.bindings, new.bindings, "{hash:016x} {:?} on {card}", new.stage);
                assert_ne!(old.code, new.code, "{hash:016x} {:?} on {card}", new.stage);
                validator.validate(&mut new.code).unwrap_or_else(|e| panic!("{hash:016x} {:?} on {card}: {e}", new.stage));
            }
        }
        eprintln!("{hash:016x}: {}", repair.row);
    }
}
