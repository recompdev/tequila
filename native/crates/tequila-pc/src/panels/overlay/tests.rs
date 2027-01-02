use super::*;

/// Figures as a game has them.
fn facts() -> Facts {
    let mut numbers = Figures::of_frames(&(0..3000).map(|i| if i % 97 == 0 { 31.0 } else { 16.4 + (i % 7) as f32 * 0.1 }).collect::<Vec<_>>());
    (numbers.card, numbers.processor, numbers.waiting) = (Some(97.0), Some([41.0, 55.0]), 12);
    let mut held = [0.0; KINDS];
    for (on, us) in [(On::Card, 5200.0), (On::Screen, 900.0), (On::Lists, 700.0), (On::Buffers, 610.0), (On::Pages, 90.0), (On::Heaps, 20.0)] {
        held[on as usize] = us;
    }
    let gb = |n: f64| (n * f64::from(1 << 30)) as u64;
    Facts {
        numbers,
        size: [2560, 1440],
        model: "Xbox Series X",
        build: "v2026.12.23.01",
        made: Made { upscaler: Some(("DLSS", [1704, 960])), hdr: true, reflex: 1, rays: true },
        each: Some(Each { draws: 5312.0, late: 0.0, held }),
        pipelines: 8421,
        card: [Some([gb(8.6), gb(11.0)]), Some([gb(0.7), gb(15.6)])],
        kept: Kept { files: gb(4.1), free: gb(0.3), drawn: gb(1.7), buffers: gb(1.9), rays: gb(0.2) },
        memory: Some(Memory { game: gb(9.4), committed: gb(14.2), free: gb(12.6), all: gb(31.2), left: gb(30.1) }),
        warm: Some(("64 °C".into(), temps::Heat::Normal)),
        specs: ["CPU RYZEN 7 7800X3D 8-CORE", "CPU 4.85 GHZ  16 THREADS", "RAM 31 GB  6000 MT/S  2 STICKS", "GPU GEFORCE RTX 5070  12 GB"].map(str::to_owned).to_vec(),
        graphs: std::array::from_fn(|g| (0..HISTORY).map(|i| 0.55 + 0.2 * ((i + g * 30) as f32 / 17.0).sin()).collect()),
        cost: 12.0,
    }
}

fn values(rows: &[Row]) -> Vec<(&str, &str)> {
    rows.iter().filter_map(|r| if let Row::Metric { label, value, .. } = r { Some((*label, value.as_str())) } else { None }).collect()
}

#[test]
fn f3_shows_all_or_nothing() {
    assert_eq!([0, 1, 2].map(shown_or_not), [2, 0, 0]);
}

#[test]
fn f9_goes_from_nothing_to_the_strip_to_all_and_back() {
    assert_eq!([0, 1, 2].map(next_size), [1, 2, 0]);
}

#[test]
fn only_what_is_known_has_a_line() {
    let look = Look::default();
    let all = facts().stats(&look);
    let said = values(&all.rows);
    for want in [
        ("SCENE", "1704X960"),
        ("OUTPUT", "2560X1440  HDR"),
        ("UPSCALER", "DLSS"),
        ("REFLEX", "ON"),
        ("CONSOLE", "SERIES X"),
        ("DRAWS", "5312"),
        ("WAITS FOR GPU", "5.2 MS"),
        ("VRAM", "8.6/11.0 GB"),
        ("SHADERS", "12 QUEUED"),
    ] {
        assert!(said.contains(&want), "{want:?}: {said:?}");
    }
    assert!(!said.iter().any(|(name, _)| ["FRAME GEN", "THIS PANEL"].contains(name)), "{said:?}");
    let below = values(&all.below);
    assert_eq!(below[..2], [("HELD UP, ALL THREADS", "7.5 MS"), ("WAITS FOR GPU", "5.2 MS")]);
    assert!(below.contains(&("FILES' TEXTURES", "4.10 GB")) && below.contains(&("NAMED BY NO POOL", "0.60 GB")), "{below:?}");
    // Before there is a frame or a card there is little to say, and nothing is divided by nought.
    let none = Facts::default().stats(&look);
    assert_eq!(values(&none.rows)[..3], [("FPS", "-"), ("FRAME", "-"), ("LONGEST", "-")]);
    assert!(none.below.is_empty() && !values(&none.rows).iter().any(|v| ["VRAM", "DRAWS", "CPU PC"].contains(&v.0)));
    assert!(none.rows.windows(2).all(|two| two != [Row::Divider, Row::Divider]));
}

#[test]
fn memory_rows_use_only_successful_segments_from_this_sample() {
    let mut f = facts();
    for (i, label, missing) in [(0, "VRAM", "SHARED"), (1, "SHARED", "VRAM")] {
        f.card = [None, None];
        f.card[i] = Some([0, 0]);
        let all = f.stats(&Look::default());
        let rows = values(&all.rows);
        assert!(rows.contains(&(label, "0.0/0.0 GB")));
        assert!(!rows.iter().any(|(name, _)| *name == missing));
    }
}

#[test]
fn what_is_counted_is_said_for_each_frame() {
    let before = Counted { frames: 100, draws: 1000, ..Default::default() };
    let mut now = Counted { frames: 110, draws: 51_000, late: 20, ..Default::default() };
    now.held[On::Mapping as usize] = 30_000_000;
    now.held[On::Heaps as usize] = 10_000_000;
    let each = Each::between(&before, &now).unwrap();
    assert_eq!((each.draws, each.late), (5000.0, 2.0));
    assert_eq!((each.held[On::Mapping as usize], each.held[On::Heaps as usize]), (2000.0, 1000.0), "microseconds, and none of them twice");
    assert_eq!(Each::between(&now, &now), None);
}

#[test]
fn what_says_the_same_is_not_painted_again() {
    let mut overlay = Overlay::default();
    let mut paint = |says: &Says, picture, scale, right| overlay.painted(says.clone(), Look::default(), picture, scale, [right, false]).unwrap();
    let all = Says::All(facts().stats(&Look::default()));
    let first = paint(&all, [2560, 1440], 1.0, false);
    assert!(Arc::ptr_eq(&first, &paint(&all, [2560, 1440], 1.0, false)));
    assert_eq!(first.at, [22, 22]);
    let right = paint(&all, [2560, 1440], 1.0, true);
    assert_eq!(right.at, [2560 - 22 - right.size[0], 22]);
    // However small the picture and however large the player wants it, it lies in it.
    for picture in [[1280, 720], [3840, 2160], [640, 360]] {
        let pane = paint(&all, picture, 2.5, true);
        assert!((0..2).all(|i| pane.at[i] + pane.size[i] <= picture[i]), "{picture:?}: {:?} at {:?}", pane.size, pane.at);
    }
    let little = Says::Little(Said::of(&Few { frame: Some(16.7), ..Few::default() }, &Look::default()));
    let first = paint(&little, [2560, 1440], 1.0, false);
    assert!(first.size[1] < 48 && first.at == [0, 0], "thin, and flush: {:?} at {:?}", first.size, first.at);
    assert!(Arc::ptr_eq(&first, &paint(&little, [2560, 1440], 1.0, false)));
    let right = paint(&little, [2560, 1440], 1.0, true);
    assert_eq!(right.at, [2560 - right.size[0], 0]);
}

/// The panel at the refresh `i`: some figures are others, the graphs go on, what held frames up changes places, and parts of it come and go.
fn refresh(i: usize) -> Stats {
    let mut f = facts();
    f.numbers.frame = Some(14.0 + (i * 7 % 40) as f32 * 0.1);
    f.graphs.iter_mut().for_each(|g| g.rotate_left(i));
    f.numbers.waiting = [0, 12, 12, 7][i % 4];
    if let Some(each) = &mut f.each {
        each.draws += i as f32;
        each.held[On::Screen as usize] += (i % 3) as f32 * 400.0;
    }
    if i % 5 == 3 {
        (f.card, f.memory) = ([None, None], None);
    }
    let mut stats = f.stats(&Look::default());
    if i % 6 == 4 {
        stats.graphs = None;
        stats.rows.push(small("THIS PANEL", format!("{i} US A FRAME"), theme::MUTED));
    }
    if i % 7 == 5 {
        stats.below.clear();
    }
    stats
}

#[test]
fn out_of_the_last_panel_it_is_the_same_to_the_texel() {
    for (pct, ground) in [(75, 1.0), (95, 1.0), (117, 1.0), (117, 0.4), (156, 1.0), (200, 0.75), (234, 1.0), (275, 0.0), (400, 1.0)] {
        let mut painter = Painter::default();
        for i in 0..14 {
            let of = refresh(i);
            let whole = stats::paint(&of, pct, ground).unwrap();
            let (size, texels) = painter.paint(&of, pct, ground).unwrap_or_else(|| panic!("{pct} %: letters lie in two rows"));
            assert!((size, &texels) == (whole.0, &whole.1), "{pct} %, {ground}, refresh {i}");
            painter.laid(&Arc::new(Pane { at: [0, 0], size, texels }));
        }
    }
    // Another scale and another ground in between, a panel that was never laid, and one with nothing on it.
    let mut painter = Painter::default();
    for (i, (pct, ground, lies)) in [(117, 1.0, true), (156, 1.0, true), (156, 0.5, false), (156, 0.5, true), (117, 0.5, true)].into_iter().enumerate() {
        for of in [refresh(i), Stats::default()] {
            let (size, texels) = painter.paint(&of, pct, ground).unwrap();
            assert!((size, texels.clone()) == stats::paint(&of, pct, ground).unwrap(), "{pct} %, {ground}");
            if lies {
                painter.laid(&Arc::new(Pane { at: [0, 0], size, texels }));
            }
        }
    }
}

/// What a refresh of the whole panel costs, all of it drawn and out of the last one: `cargo test --release ... what_a_refresh_costs -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement, not a check"]
fn what_a_refresh_costs() {
    for picture in [1080, 1440, 2160] {
        let (pct, mut painter, mut took) = (draw::scale_for(picture), Painter::default(), [Vec::new(), Vec::new()]);
        // (In turns, so that whatever else the PC does is in both.)
        for of in (0..200).map(refresh) {
            let began = Instant::now();
            std::hint::black_box(stats::paint(&of, pct, 1.0).unwrap());
            took[0].push(began.elapsed());
            let began = Instant::now();
            let (size, texels) = painter.paint(&of, pct, 1.0).unwrap();
            painter.laid(&Arc::new(Pane { at: [0, 0], size, texels }));
            took[1].push(began.elapsed());
        }
        let [all, rows] = took.map(|mut t| {
            t.sort();
            t[t.len() / 2]
        });
        println!("{picture} lines: {all:.1?} drawn as a whole, {rows:.1?} out of the last one");
    }
}

/// This PC and nothing drawn: every question has an answer or none, and the panel is there.
#[test]
fn it_is_there_before_the_first_frame() {
    let (mut overlay, now) = (Overlay::default(), Instant::now());
    let numbers = Figures::of_frames(&[]);
    for (i, all) in [true, true, false].into_iter().enumerate() {
        assert!(overlay.pane(&numbers, all, [1920, 1080], now + EVERY * i as u32).is_some());
    }
    assert_eq!(overlay.graphs[0].len(), 2);
}

/// Both sizes over a picture, as files to look at: in the folder `pictures` of the folder that was built in.
#[test]
fn pictures_of_both_sizes() {
    let folder = std::env::current_exe().unwrap().ancestors().nth(3).unwrap().join("pictures");
    std::fs::create_dir_all(&folder).unwrap();
    let mut overlay = Overlay::default();
    let n = facts().numbers;
    let few = Few {
        frame: n.frame,
        slow: n.slow.map(|s| s[0]),
        shown: Some(118),
        card: n.card,
        processor: n.processor.map(|p| p[1]),
        celsius: Some(64),
        card_memory: facts().card[0],
        memory: facts().memory.map(|m| m.game),
    };
    let little = Says::Little(Said::of(&few, &Look::default()));
    for (name, says) in [("small", little), ("full", Says::All(facts().stats(&Look::default())))] {
        for picture in [[1920, 1080], [2560, 1440], [3840, 2160]] {
            let pane = overlay.painted(says.clone(), Look::default(), picture, 1.0, [false; 2]).unwrap();
            // (Of the picture only the corner.)
            let size = [0, 1].map(|i| (pane.at[i] * 2 + pane.size[i]).min(picture[i]));
            let mut texels: Vec<u8> = (0..size[0] * size[1]).flat_map(|i| [70 + (i % size[0] * 120 / size[0]) as u8, 110, 90 + (i / size[0] * 100 / size[1]) as u8]).collect();
            for (i, &t) in pane.texels.iter().enumerate() {
                let at = (pane.at[1] + i as u32 / pane.size[0]) * size[0] + pane.at[0] + i as u32 % pane.size[0];
                let under = &mut texels[3 * at as usize..][..3];
                for (c, shift) in under.iter_mut().zip([16, 8, 0]) {
                    *c = (u32::from(*c) * (255 - (t >> 24)) / 255 + (t >> shift & 255)).min(255) as u8;
                }
            }
            std::fs::write(folder.join(format!("{name}-{}.png", picture[1])), render::pictures::png(size, &texels)).unwrap();
        }
    }
}
