use super::*;

fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// A pace after some frames of `every` milliseconds, and when the last of them was.
fn steady(every: u64) -> (Pace, Instant) {
    let start = Instant::now();
    let mut pace = Pace::default();
    (0..=20).for_each(|i| _ = pace.frame(start + ms(i * every)));
    (pace, start + ms(20 * every))
}

#[test]
fn the_launchers_xess_multiplier_overrides_only_the_initial_request() {
    assert_eq!(["", " 2 ", "3X", "4x", "0", "5"].map(|v| xess_start(v, 3)), [None, Some(1), Some(2), Some(3), Some(0), Some(0)]);
    assert_eq!(xess_start("off", 1), None);
    assert_eq!(xess_start("2", 2), Some(1));
}

#[test]
fn xess_owns_only_enabled_frames_and_can_change_count_on_the_same_chain() {
    use Generator::*;
    let requests = [(1, Dlss), (1, Xess), (3, Xess), (0, Xess), (2, Xess), (1, Fsr), (5, Anr)];
    assert_eq!(requests.map(|r| intel_chain(r, || true)), [false, true, true, false, true, false, false]);
    assert!(!intel_chain((2, Xess), || false));
    assert!(!intel_chain((0, Xess), || panic!("an idle generator should not load the library")));
}

#[test]
fn the_menu_says_who_makes_fewer_than_were_chosen() {
    assert_eq!(fewer_by(5, 1, Generator::Xess).as_deref(), Some("XeSS: 2x"));
    // As many as were chosen, none (a cutscene), or it is off.
    assert_eq!([(5, 5, Generator::Anr), (5, 0, Generator::Xess), (0, 0, Generator::Dlss)].map(|(count, made, who)| fewer_by(count, made, who)), [None, None, None]);
}

#[test]
fn each_one_s_scale_ends_where_it_does() {
    // (No library of a player's in a test.)
    assert_eq!([Generator::Dlss, Generator::Anr, Generator::Fsr, Generator::Xess].map(super::cap), [5, 5, 3, 3]);
    // At 4x and below, and for the others, there is nothing less to try before one is given up. (6x would change what the other tests are told.)
    assert!(!super::rather_4x(Generator::Dlss, 3, "") && !super::rather_4x(Generator::Anr, 5, ""));
}

#[test]
fn a_frame_s_pictures_come_at_even_steps_and_its_own_last() {
    for each in 1..=5 {
        let (mut pace, now) = steady(24);
        pace.plan(now, each, 7);
        assert!(!pace.begins(6, now + ms(1)), "the first is not made yet");
        assert!(pace.begins(7, now + ms(2)));
        let step = ms(24) / (each + 1);
        for k in 1..=each {
            let at = now + ms(2) + step * k;
            assert_eq!(pace.next(), Some(at));
            assert_eq!(pace.due(at - Duration::from_micros(1)), None);
            assert_eq!(pace.due(at), Some(if k == each { One::Real } else { One::Generated(k as usize) }));
        }
        assert!(pace.next().is_none() && !pace.over());
    }
}

#[test]
fn a_card_that_is_late_does_not_put_the_engine_s_own_behind_the_next_frame() {
    for each in 1..=5 {
        let (mut pace, now) = steady(30);
        pace.plan(now, each, 7);
        assert!(pace.begins(0, now + ms(29)));
        let last = pace.waiting.back().unwrap();
        assert!(last.1 == One::Real && last.0 < now + ms(30), "{each}");
    }
}

/// (That takes a second set of pictures: `State::overlaps` in `screen_generated.rs`.)
#[test]
fn a_card_that_is_late_keeps_the_steps_even_if_the_engine_s_own_may_wait() {
    for each in 1..=3 {
        let (mut pace, now) = steady(30);
        pace.patient = true;
        pace.plan(now, each, 7);
        assert!(!pace.begins(6, now + ms(22)), "more than a step is no reason to begin without it");
        assert!(pace.begins(7, now + ms(23)));
        let step = ms(30) / (each + 1);
        (1..=each).for_each(|k| assert_eq!(pace.due(now + ms(23) + step * k).is_some_and(|one| one == One::Real), k == each));
        // A card that never says so holds nothing up for longer than a frame.
        pace.plan(now, each, 8);
        assert!(pace.begins(7, now + ms(31)));
    }
}

#[test]
fn a_count_that_is_not_the_one_asked_for_is_told() {
    // From players' logs: an RTX 3060 at 3x, an RTX 5060 at 3x, an RTX 4060 whose unlocker was set to 6x.
    let (fewer, more) = (3 << 4 | 2, 2 << 4 | 6);
    assert_eq!([otherwise(2, 232, 464), otherwise(1, 254, 1524)], [Some(fewer), Some(more)]);
    assert_eq!([otherwise(2, 353, 1059), otherwise(2, 290, 867), otherwise(1, 328, 656)], [Some(0); 3]);
    assert_eq!([otherwise(3, 21, 42), otherwise(2, 0, 0)], [None; 2], "too few to say anything of");
    assert!(holds(true, fewer).contains("Follow game") && !holds(true, more).contains("Follow game"));
    assert!(holds(false, fewer).is_empty());
}

/// When each picture of a frame is on the screen, in milliseconds from the engine's present, where the card has the first one `made` so long after it.
/// What is handed over earlier waits behind that one.
fn on_the_screen(each: u32, every: u64, made: u64) -> Vec<f64> {
    let (mut pace, now) = steady(every);
    pace.plan(now, each, 7);
    let (mut at, mut seen) = (now, vec![ms(made)]);
    while pace.next().is_some() && at < now + ms(every) {
        // (As the thread that shows them asks.)
        at += Duration::from_micros(500);
        let done = if at >= now + ms(made) { 7 } else { 6 };
        if pace.begins(done, at)
            && let Some(one) = pace.due(at)
        {
            seen.push((at - now).max(ms(made)));
            assert_eq!(one == One::Real, seen.len() == each as usize + 1);
        }
    }
    seen.into_iter().map(|at| at.as_secs_f64() * 1000.0).collect()
}

#[test]
fn a_card_that_needs_half_a_frame_does_not_show_all_of_3x_or_4x_at_once() {
    for (each, made) in [(2, 12), (2, 16), (2, 20), (2, 24), (3, 8), (3, 12), (3, 16), (3, 20), (3, 23)] {
        let seen = on_the_screen(each, 28, made);
        println!("{}x, the first after {made} of 28 ms: {seen:.1?}", each + 1);
        assert_eq!(seen.len(), each as usize + 1, "none is left out: {seen:?}");
        assert!(seen.windows(2).all(|w| w[1] - w[0] >= 1.0), "{each} {made}: {seen:?}");
        assert!(*seen.last().unwrap() < 28.0, "the engine's own is ahead of its next frame: {seen:?}");
    }
    // At 2x the engine's own comes when it always did, also where the card is not done by then.
    for made in [16, 20, 24] {
        assert!((on_the_screen(1, 28, made)[1] - 27.0).abs() <= 0.5);
    }
    for each in 1..=3 {
        assert_eq!(on_the_screen(each, 28, 40).len(), each as usize + 1);
    }
}

#[test]
fn late_pictures_are_left_out_but_never_the_engine_s_own() {
    let (mut pace, now) = steady(24);
    pace.plan(now, 3, 1);
    assert!(pace.begins(1, now));
    assert_eq!(pace.due(now + ms(13)), Some(One::Generated(2)));
    assert_eq!(pace.due(now + ms(13)), None);
    assert!(pace.over(), "the next frame comes before it was shown");
    pace.plan(now, 3, 1);
    assert!(pace.begins(1, now));
    assert_eq!(pace.due(now + ms(90)), Some(One::Real));
    assert_eq!((pace.due(now + ms(90)), pace.over()), (None, false));
}

#[test]
fn one_hitch_hardly_changes_the_steps() {
    let (mut pace, now) = steady(20);
    pace.frame(now + ms(5000));
    assert!(pace.every <= ms(90));
    (1..=8).for_each(|i| _ = pace.frame(now + ms(5000 + 20 * i)));
    assert!(pace.every < ms(21) && pace.every >= ms(20));
}

/// The pictures of many frames that each take another time, shown with a wait before the first and without: how much the time between them varies, how
/// long the engine's own waits, both in milliseconds.
fn played(each: u32, waits: bool, vary: f64) -> (f64, f64) {
    const FRAMES: usize = 4000;
    let (mut pace, start) = (Pace::default(), Instant::now());
    let (mut at, mut seed, mut shown, mut waited) = (start, 5u32, Vec::new(), 0.0);
    let mut last_came = start;
    for _ in 0..FRAMES {
        let mut random = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            f64::from(seed >> 8) / f64::from(1 << 24)
        };
        let took = 0.02 + ((0..6).map(|_| random()).sum::<f64>() - 3.0) * 1.414 * vary / 1000.0;
        at += Duration::from_secs_f64(took);
        // What still waits comes until then, and the engine's own at the latest now.
        while let Some(next) = pace.next().filter(|&next| next <= at) {
            if let Some(one) = pace.due(next) {
                shown.push(next);
                if one == One::Real {
                    pace.ends(next);
                    waited += (next - last_came).as_secs_f64();
                }
            }
        }
        if pace.over() {
            shown.push(at);
            pace.ends(at);
            waited += (at - last_came).as_secs_f64();
        }
        pace.frame(at);
        last_came = at;
        let wait = if waits { pace.waits(at, each) } else { Duration::ZERO };
        pace.later(at + wait, each);
    }
    let between: Vec<f64> = shown.windows(2).skip(50).map(|w| (w[1] - w[0]).as_secs_f64() * 1000.0).collect();
    let mean = between.iter().sum::<f64>() / between.len() as f64;
    ((between.iter().map(|b| (b - mean).powi(2)).sum::<f64>() / between.len() as f64).sqrt(), waited / FRAMES as f64 * 1000.0)
}

#[test]
fn a_short_wait_makes_the_steps_more_even() {
    for (each, vary) in [(1, 0.2), (1, 1.5), (1, 3.0), (3, 1.5), (3, 3.0)] {
        let (without, with) = (played(each, false, vary), played(each, true, vary));
        println!("{}x, frames of 20 ms that vary by {vary}: {without:.2?} without a wait, {with:.2?} with it", each + 1);
        assert!(with.0 < without.0 * 0.8 || with.0 < 0.2, "{each} {vary}");
        assert!(with.1 < without.1 + 2.5, "{each} {vary}");
    }
}

#[test]
fn the_first_picture_waits_for_half_a_step_at_the_most() {
    let (mut pace, now) = steady(20);
    assert_eq!(pace.waits(now, 1), Duration::ZERO, "nothing was shown yet");
    let after = |pace: &mut Pace, last: Instant| {
        pace.ends(last);
        pace.waits(now, 1)
    };
    assert_eq!(after(&mut pace, now - ms(10)), Duration::ZERO);
    assert_eq!(after(&mut pace, now - ms(8)), ms(2) * 9 / 10);
    assert_eq!(after(&mut pace, now), ms(5) * 9 / 10);
    // What the card needs after the present counts as waiting.
    pace.late = ms(2);
    assert_eq!(after(&mut pace, now - ms(8)), Duration::ZERO);
    // All wait, and the others follow the first when the card has made it.
    pace.later(now + ms(3), 1);
    assert!(pace.begins(0, now) && pace.due(now + ms(2)).is_none());
    assert_eq!(pace.due(now + ms(3)), Some(One::Generated(0)));
    pace.sent(now + ms(3), 9);
    assert!(!pace.begins(8, now + ms(4)) && pace.begins(9, now + ms(5)));
    assert_eq!(pace.next(), Some(now + ms(15)));
}

#[test]
fn nothing_is_made_across_a_stall() {
    let after = |usual: u64, took: u64, hitches| {
        let mut of = Usual::default();
        (0..20).for_each(|_| assert!(!of.stalled(ms(usual), hitches)));
        [of.stalled(ms(took), hitches), of.stalled(ms(took.min(99)), hitches)]
    };
    assert_eq!((after(16, 101, false), after(16, 99, false)), ([true, false], [false, false]));
    // Three times the usual, if that is asked for: once, also where it stays so.
    assert_eq!((after(16, 49, true), after(16, 47, true), after(16, 49, false)), ([true, false], [false, false], [false, false]));
    // One that catches up does not make the next a hitch.
    let mut of = Usual::default();
    assert_eq!([16, 2, 16, 40].map(|took| of.stalled(ms(took), true)), [false; 4]);
    let mut pace = Pace::default();
    let now = Instant::now();
    assert_eq!([0, 16, 32, 200, 216].map(|at| pace.frame(now + ms(at))), [(0, false), (16, false), (16, false), (168, true), (16, false)].map(|(took, stalls)| (ms(took), stalls)));
}

#[test]
fn what_is_asked_for_is_what_the_card_offers_at_the_most() {
    assert_eq!((allowed(3, || Ok(1)), allowed(2, || Ok(3))), (Ok(1), Ok(2)));
    let none = Err("an old card".to_owned());
    assert_eq!((allowed(0, || none.clone()), allowed(1, || none.clone())), (Ok(0), none));
}

const SAID: Said =
    Said { render: [64, 32], vectors_size: [64, 32], vectors_scale: [1.0; 2], jitter: [0.0; 2], reset: false, planes: [900.0, 0.2], fov: 1.0, inverted: true, vectors_jittered: false };

#[test]
fn ring_fills_four_slots_before_reusing_and_retires_on_shape_change() {
    let mut ring: Ring<4, (u32, u32)> = Ring::new();
    let shape_a = 10u32;
    let shape_b = 20u32;
    // Cold fill allocates 4 distinct slots without retiring earlier matching entries.
    for id in 0..4u32 {
        let (idx, existing, retired) = ring.take_slot(&shape_a, |item| &item.0);
        assert_eq!((idx, existing, retired.is_empty()), (id as usize, None, true));
        ring.slots[idx] = Some((shape_a, id));
    }
    // Next rotation reuses slot 0, then 1, with no retirements.
    for expected in [0u32, 1] {
        let (idx, existing, retired) = ring.take_slot(&shape_a, |item| &item.0);
        assert_eq!((idx, existing, retired.is_empty()), (expected as usize, Some((shape_a, expected)), true));
        ring.slots[idx] = Some((shape_a, expected));
    }
    // Shape change retires all 4 populated slots at once.
    let (idx, existing, retired) = ring.take_slot(&shape_b, |item| &item.0);
    assert_eq!((idx, existing, retired.len()), (2, None, 4));
    ring.slots[idx] = Some((shape_b, 99));
    // Drain returns remaining entries and resets the cursor.
    let drained = ring.drain();
    assert_eq!(drained, vec![(shape_b, 99)]);
    assert_eq!(ring.next, 0);
}

#[test]
fn changing_mip_count_replaces_the_copy_even_when_the_extent_matches() {
    let Some(gpu) = crate::render::testgpu::Gpu::get() else { return };
    let input = |mips| {
        let mut desc = plain([64, 32], DXGI_FORMAT_R16G16_FLOAT, D3D12_RESOURCE_FLAG_NONE);
        desc.MipLevels = mips;
        texture(&gpu.device, &desc).unwrap()
    };
    let (one, two) = (input(1), input(2));
    let mut first = None;
    gpu.run(|list| first = Some(copy_resources(list, &one, &one, true).unwrap()));
    let mut next = None;
    gpu.run(|list| next = Some(copy_resources(list, &one, &two, true).unwrap()));
    assert_ne!(first.unwrap().of, next.unwrap().of);
    let said = gpu.complaints();
    assert!(said.is_empty(), "{said:?}");
}

#[test]
fn inputs_reach_the_present_after_their_list_and_keep_a_reset() {
    let Some(gpu) = crate::render::testgpu::Gpu::get() else { return };
    let one = || texture(&gpu.device, &plain([64, 32], DXGI_FORMAT_R16G16_FLOAT, D3D12_RESOURCE_FLAG_NONE)).unwrap();
    let copies = Arc::new(Copies::for_tests(one(), one()));
    let inputs = |x: f32, reset| Inputs { copies: copies.clone(), moves: true, said: Said { reset, jitter: [x, 0.0], ..SAID }, view: None, consumed: Default::default() };
    let mut way = Way { pending: Vec::new(), ran: None, dropped: false };
    let x = |i: &Option<Inputs>| i.as_ref().map(|i| (i.said.jitter[0], i.said.reset));
    way.recorded(10, inputs(1.0, true));
    way.recorded(11, inputs(2.0, false));
    way.ran(9);
    assert_eq!(x(&way.ran), None, "another list");
    way.ran(10);
    assert_eq!(x(&way.ran), Some((1.0, true)));
    way.ran(11);
    let (shown, dropped) = way.take();
    assert_eq!((x(&shown), dropped), (Some((2.0, true)), true), "nobody showed the first");
    way.ran(11);
    assert_eq!(x(&way.ran), None);
    for n in 12..=14 {
        way.recorded(n, inputs(n as f32, false));
        way.ran(n);
        if n != 13 {
            let (shown, dropped) = way.take();
            assert_eq!((x(&shown), dropped), (Some((n as f32, false)), n == 14));
        }
    }
    assert!(!way.take().1);
    (0..50).for_each(|n| way.recorded(n, inputs(0.0, false)));
    assert_eq!(way.pending.len(), 8);
}

fn camera_at(at: [f32; 3], yaw: f32) -> Camera {
    let (s, c) = yaw.sin_cos();
    Camera { matrix: [[c, 0.0, -s, 0.0], [0.0, 1.0, 0.0, 0.0], [s, 0.0, c, 0.0], [at[0], at[1], at[2], 1.0]], near: 0.2, far: 900.0, degrees: 60.0, aspect: 1.5 }
}

/// For whoever turns a picture.
pub(in super::super) const SAID_SMALL: Said = Said { render: [640, 360], vectors_size: [640, 360], ..SAID };

/// For whoever tries the window with it.
pub(in super::super) const SAID_LARGE: Said = Said { render: [1280, 720], vectors_size: [1280, 720], ..SAID };

pub(in super::super) fn view_at(x: f32) -> View {
    View::of(&camera_at([x, 0.0, 0.0], 0.0), [900.0, 0.2], 60f32.to_radians(), true).unwrap()
}

#[test]
fn a_point_is_where_the_other_camera_sees_it() {
    let fov = 60f32.to_radians();
    let view = |at, yaw| View::of(&camera_at(at, yaw), [900.0, 0.2], fov, true).unwrap();
    let (a, b) = (view([10.0, 2.0, 5.0], 0.1), view([10.5, 2.0, 4.0], 0.15));
    let through = |p: [f64; 4], m: &M4| -> [f64; 4] { std::array::from_fn(|j| (0..4).map(|i| p[i] * m[i][j]).sum()) };
    let flat = |p: [f64; 4]| [p[0] / p[3], p[1] / p[3], p[2] / p[3]];
    let sees = |v: &View, p| flat(through(through(p, &v.from_world), &v.to_clip));
    let point = [12.0, 3.0, -20.0, 1.0];
    let (from, want) = (sees(&a, point), sees(&b, point));
    assert!(from[2] > 0.0 && from[2] < 1.0);
    let got = flat(through([from[0], from[1], from[2], 1.0], &a.to(&b)));
    assert!(got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-5), "{got:?} {want:?}");
    // Not the upscaler's camera, or none at all.
    assert!(View::of(&camera_at([0.0; 3], 0.0), [900.0, 0.1], fov, true).is_none());
    assert!(View::of(&camera_at([0.0; 3], 0.0), [900.0, 0.2], fov * 1.1, true).is_none());
    assert!(View::of(&camera_at([f32::NAN; 3], 0.0), [900.0, 0.2], fov, true).is_none());
}

/// The game asks DLSS for 3x and something else makes the pictures: the menu says what was counted, else what it was set to, and never one for the other.
#[test]
fn the_menu_says_who_makes_them_in_the_place_of_dlss() {
    let said = |optiscaler: bool, xemfg, counted, set| super::in_place_of_dlss(3, optiscaler.then_some("Intel XeSS"), xemfg, counted, set).unwrap_or_default();
    assert_eq!(super::in_place_of_dlss(3, None, false, Some(3), Some(5)), None);
    assert_eq!(super::in_place_of_dlss(2, Some("AMD FSR"), false, Some(2), Some(2)).unwrap(), "Frame generation: 2x shown by OptiScaler with AMD FSR");
    assert_eq!(super::in_place_of_dlss(6, Some("NVIDIA DLSS"), false, None, None).unwrap(), "Frame generation: 6x asked for; OptiScaler makes them with NVIDIA DLSS");
    for xemfg in [false, true] {
        // What was counted goes before what was set.
        for set in [None, Some(5)] {
            assert_eq!(said(true, xemfg, Some(3), set), "Frame generation: 3x shown by OptiScaler with Intel XeSS");
            assert_eq!(said(true, xemfg, Some(6), set), "Frame generation: 3x is asked for, OptiScaler shows 6x");
        }
        assert_eq!(said(true, xemfg, None, Some(5)), "Frame generation: 3x asked for; OptiScaler is set to 5x, not counted yet");
        assert_eq!(said(true, xemfg, None, None), "Frame generation: 3x asked for; OptiScaler makes them with Intel XeSS");
    }
    assert_eq!(said(false, true, Some(3), Some(5)), "Frame generation: 3x asked for; MFG Unlocker makes them with Intel XeSS");
    let lines = [said(true, false, Some(3), None), said(true, false, Some(6), None), said(true, false, None, Some(5)), said(true, false, None, None), said(false, true, None, None)];
    assert!(lines.iter().all(|line| line.len() <= 74), "one row of the menu");
    // Counted for another number than the one asked for now, or not at all: nothing is known.
    assert_eq!([super::counted(3, 3 << 4 | 5), super::counted(3, 3 << 4 | 3), super::counted(4, 3 << 4 | 5), super::counted(3, 0)], [Some(5), Some(3), None, None]);
}
