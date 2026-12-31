use super::*;

#[test]
fn it_is_abba_then_baab_and_then_the_other_way_round() {
    let order: String = (0..16).map(|block| if place(12, 4, block * 12).on { 'B' } else { 'A' }).collect();
    assert_eq!(order, "ABBABAABBAABABBA");
}

#[test]
fn a_line_and_a_curve_fall_out_of_eight_blocks_wherever_they_are() {
    for first in (0..4096).step_by(8) {
        let side = |on: bool| (first..first + 8).filter(move |&block| is_on(block) == on);
        assert_eq!((side(false).count(), side(true).count()), (4, 4));
        assert_eq!(side(false).sum::<u64>(), side(true).sum::<u64>());
        assert_eq!(side(false).map(|b| b * b).sum::<u64>(), side(true).map(|b| b * b).sum::<u64>());
    }
}

#[test]
fn what_comes_back_every_so_many_blocks_is_never_all_on_one_side() {
    // (With ABBABAAB again and again all of what comes every eighth block is.)
    for every in 2..=64 {
        let sides: Vec<_> = (0..1 << 14).step_by(every).map(is_on).collect();
        let on = sides.iter().filter(|&&on| on).count() as f64 / sides.len() as f64;
        assert!((on - 0.5).abs() < 0.3, "{on} at every {every}");
    }
}

#[test]
fn the_first_frames_of_a_block_do_not_count() {
    let of = |frame| place(10, 3, frame);
    assert_eq!(of(0), Place { block: 0, on: false, counted: false });
    assert!(!of(2).counted && of(3).counted && of(9).counted);
    assert_eq!(of(10), Place { block: 1, on: true, counted: false });
}

#[test]
fn a_trial_is_read_as_it_is_written() {
    let read = |said| Trial::read(said).map(|t| (t.called(), t.same, t.block, t.skip));
    assert_eq!(read("LARP_A"), Ok(("LARP_A".into(), false, BLOCK, SKIP)));
    assert_eq!(read(" LARP_A + LARP_B , same, block = 40,skip=10,"), Ok(("LARP_A+LARP_B".into(), true, 40, 10)));
    for wrong in ["", "+", ",same", "A,40", "A,block=x", "A,skip=0", "A,skip=12", "A,block=4", "A,block=10001", "A,quartets=2"] {
        assert!(read(wrong).is_err(), "{wrong:?}");
    }
}

#[test]
fn the_middle_does_without_the_ends_and_says_how_sure_it_is() {
    let near = |of: &[f64], (mean, about): (f64, f64)| {
        let (m, a) = middle(of).unwrap();
        assert!((m - mean).abs() < 1e-9 && (a - about).abs() < 1e-9, "{m} {a}");
    };
    // (Student's factor for one degree of freedom, times the error of the mean.)
    near(&[3.0, 1.0], (2.0, 12.71));
    // One of five at either end: the mean of 0.2, 0.3 and 0.4, by the spread of 0.2, 0.2, 0.3, 0.4 and 0.4.
    near(&[0.4, 9.0, 0.1, 0.3, 0.2], (0.3, 4.30 * (0.01f64 / 5.0).sqrt() * 5.0 / 3.0));
    assert_eq!(middle(&[1.0]), None);
    let (mean, about) = middle(&vec![0.5; 400]).unwrap();
    assert!((mean - 0.5).abs() < 1e-12 && about < 1e-9);
}

#[test]
fn a_place_is_what_it_is_by_itself_where_nobody_tries_it() {
    let trial = Live::new(Trial::read("LARP_OTHER").unwrap());
    trial.turns(true);
    for live in [None, Some(&trial)] {
        for own in [false, true] {
            let site = Site::new("LARP_THIS");
            assert_eq!(site.by(live, || own), own);
            // (It is asked once, and the short way has it from then on.)
            assert_eq!(site.on(|| unreachable!()), own);
        }
    }
    assert!(!trial.trial.names[0].1.load(Relaxed));
}

/// A game whose frames take turns of 17 and 23 ms, get heavier, hang now and then, cut to another place, and are done `gain` sooner with the switch on (by
/// what the place in the code is told while the frame is made). What the log says.
fn played(said: &str, gain: f64, frames: u32) -> Vec<String> {
    let (live, site) = (Live::new(Trial::read(said).unwrap()), Site::new("LARP_THIS"));
    let (mut now, mut noise, mut lines) = (Instant::now(), 0x2545_f491_4f6c_dd1du64, Vec::new());
    let mut lists_before = false;
    for frame in 0..frames {
        let on = site.by(Some(&live), || true);
        noise ^= noise << 13;
        noise ^= noise >> 7;
        noise ^= noise << 17;
        let usual = if frame % 2 == 0 { 17.0 } else { 23.0 };
        let mut took = usual + f64::from(frame) * 1e-4 + (noise % 2000) as f64 / 1000.0 - 1.0;
        // The card is a frame behind: what was recorded before the turn counts for one frame more.
        if std::mem::replace(&mut lists_before, on) {
            took -= gain;
        }
        if frame % 701 == 700 {
            took += 90.0;
        }
        if frame > frames / 3 {
            took += 6.0;
        }
        now += Duration::from_secs_f64(took / 1000.0);
        lines.extend(live.frame(now, frame > 50));
    }
    lines
}

/// What the last line says was saved, and give or take how much.
fn result(lines: &[String]) -> (f64, f64) {
    let line = lines.last().unwrap();
    let (saved, rest) = line.split_once(": ").unwrap().1.split_once(" ms").unwrap();
    let about = rest.split_once("give or take ").unwrap().1.split(';').next().unwrap();
    (saved.parse().unwrap(), about.parse().unwrap())
}

#[test]
fn a_tenth_of_a_millisecond_is_found_in_a_game_that_drifts_hangs_and_cuts() {
    let lines = played("LARP_THIS", 0.1, 20_000);
    assert!(lines[0].starts_with("LARP_THIS takes turns from here on"), "{}", lines[0]);
    // (One line for every four times eight blocks of twelve frames.)
    assert_eq!(lines.len(), 1 + (20_000 - 52) / (12 * 8 * 4));
    let (saved, about) = result(&lines);
    assert!((saved - 0.1).abs() <= about && saved > about && about < 0.05, "{}", lines.last().unwrap());
    assert!(lines.last().unwrap().contains(" long frames left out with it off and "));
}

#[test]
fn nothing_is_found_where_nothing_is_turned_or_nothing_gained() {
    for (said, gain) in [("LARP_THIS,same", 5.0), ("LARP_THIS", 0.0)] {
        let lines = played(said, gain, 20_000);
        let (saved, about) = result(&lines);
        assert!(saved.abs() <= about, "{}", lines.last().unwrap());
        assert_eq!(lines.last().unwrap().contains("nothing turned"), said.ends_with("same"));
    }
}

#[test]
fn a_name_no_place_asks_for_turns_nothing_and_is_told_of_once() {
    let lines = played("LARP_THIS+LARP_READ_ONCE", 1.0, 3 * PATIENCE);
    assert_eq!(lines.len(), 1);
    assert!(lines[0].contains("asks for LARP_READ_ONCE in play") && lines[0].ends_with("nothing is turned"), "{}", lines[0]);
}

/// The three places there are, turned in play: each does what the plan says, and the texels stay the same to the bit whichever way they were cleaned.
#[test]
fn the_places_take_turns_and_the_picture_is_the_same() {
    use super::super::testgpu::{Gpu, committed};
    use super::super::{dlss_inputs, hooks, passes::Batch, textures::Textures};
    use windows::Win32::Graphics::{Direct3D12::*, Dxgi::Common::*};

    const SIZE: [u32; 2] = [32, 16];
    const PITCH: u32 = 256;
    const BYTES: u64 = (PITCH * SIZE[1]) as u64;
    // A process of its own, since others read the environment.
    if std::env::var_os("AB_PLACES_TURN").is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "render::ab::tests::the_places_take_turns_and_the_picture_is_the_same"])
            .env("AB_PLACES_TURN", "1")
            .env_remove("LARP_PC_RENDER_SIDES")
            .env(ASKS, "LARP_PC_HOOKS_OPT2+LARP_PC_SCREEN_OPT2+LARP_DLSS_CLEAN_PAIR,block=2,skip=1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let Some(gpu) = Gpu::get() else { return };
    let all = Textures::new(&gpu.device).unwrap();
    let made = |id, format: u32| all.of(id, &[3, 0, 0, 0, SIZE[0], 0, SIZE[1], 1 | 1 << 16, format, 1, 0, 0, 5, 0]).unwrap();
    let kinds = [(made(0x100, 10), DXGI_FORMAT_R16G16B16A16_FLOAT), (made(0x200, 34), DXGI_FORMAT_R16G16_FLOAT)];
    let buffer = |bytes| committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes, D3D12_RESOURCE_FLAG_NONE);
    // Any bits at all: numbers that are none, endless ones and those next to nought are among them.
    let mut noise = 0x9e37_79b9u32;
    for (tex, format) in &kinds {
        let bits: Vec<u8> = (0..BYTES)
            .map(|_| {
                noise = noise.wrapping_mul(0x0019_660d).wrapping_add(0x3c6e_f35f);
                (noise >> 24) as u8
            })
            .collect();
        let from = buffer(BYTES);
        gpu.write_buffer(&from, 0, &bits);
        gpu.copy_rows(&tex.resource, &from, *format, SIZE, PITCH, true);
    }
    let mut queries: Option<ID3D12QueryHeap> = None;
    // SAFETY: a plain creation.
    unsafe { gpu.device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_PIPELINE_STATISTICS, Count: 1, NodeMask: 0 }, &mut queries) }.unwrap();
    let (queries, counted) = (queries.unwrap(), buffer(size_of::<D3D12_QUERY_DATA_PIPELINE_STATISTICS>() as u64));
    // How many groups the card ran, and the texels.
    let clean = || {
        let mut copies = [None, None];
        gpu.run(|list| {
            // SAFETY: an open list; what it uses outlives its run.
            unsafe {
                list.BeginQuery(&queries, D3D12_QUERY_TYPE_PIPELINE_STATISTICS, 0);
                copies = dlss_inputs::clean(&gpu.device, &Batch::new(list), [(&kinds[0].0, SIZE), (&kinds[1].0, SIZE)]);
                list.EndQuery(&queries, D3D12_QUERY_TYPE_PIPELINE_STATISTICS, 0);
                list.ResolveQueryData(&queries, D3D12_QUERY_TYPE_PIPELINE_STATISTICS, 0, 1, &counted, 0);
            }
        });
        let threads = gpu.read_buffer(&counted, std::mem::offset_of!(D3D12_QUERY_DATA_PIPELINE_STATISTICS, CSInvocations) as u64, 8);
        let texels = copies.into_iter().zip(&kinds).map(|(copy, (_, format))| {
            let to = buffer(BYTES);
            gpu.copy_rows(&copy.expect("a clean copy"), &to, *format, SIZE, PITCH, false);
            // (Behind the texels of a row there is whatever was there.)
            let row = if *format == DXGI_FORMAT_R16G16_FLOAT { 4 } else { 8 } * SIZE[0] as usize;
            gpu.read_buffer(&to, 0, BYTES).chunks(PITCH as usize).flat_map(|r| r[..row].to_vec()).collect::<Vec<u8>>()
        });
        (u64::from_le_bytes(threads.try_into().unwrap()) / 64, texels.collect::<Vec<_>>())
    };
    let live = live().expect("a trial");
    let mut now = Instant::now();
    assert_eq!(live.frame(now, true), None, "nobody has asked yet");
    (hooks::opt2(), dlss_inputs::screen_opt2());
    let first = clean().1;
    assert!(live.frame(now, true).is_some_and(|says| says.contains("takes turns from here on")));
    let mut seen = [0; 2];
    for frame in 0..64 {
        let on = is_on(frame / 2);
        seen[usize::from(on)] += 1;
        assert_eq!([hooks::opt2(), dlss_inputs::screen_opt2()], [on; 2], "frame {frame}");
        let (groups, texels) = clean();
        assert_eq!(groups, if on { 8 } else { 16 }, "frame {frame}");
        assert!(texels == first, "frame {frame}: other texels");
        now += Duration::from_millis(20);
        live.frame(now, true);
    }
    assert_eq!(seen, [32; 2]);
    let said = gpu.complaints();
    assert!(said.is_empty(), "{said:?}");
}
