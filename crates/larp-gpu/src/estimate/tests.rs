//! Tests.
use super::*;

mod light_tests;
mod testgpu;

/// The programs in this directory were compiled from its source.
#[test]
fn the_programs_are_of_the_source() {
    let source = include_str!("estimate.hlsl").replace("\r\n", "\n");
    let (a, b) = source.bytes().fold((1u32, 0u32), |(a, b), byte| {
        let a = (a + u32::from(byte)) % 65521;
        (a, (b + a) % 65521)
    });
    assert_eq!(format!("{} {a} {b}", source.len()), include_str!("source.adler32").trim(), "estimate.hlsl has changed: run estimate/compile.ps1");
}

#[test]
fn programs_have_their_places() {
    // Darner's entries, eight dwords each.
    assert_eq!(written(Role::Resolves, true), (1, 176));
    assert_eq!((written(Role::ResolvesFurther, true), written(Role::ResolvesFurther, false)), ((1, 184), (1, 176)));
    assert_eq!((written(Role::Keeps, true), written(Role::Air, true)), ((1, 16), (1, 32)));
    assert_eq!((written(Role::Transparent, true), written(Role::Misses, true)), ((1, 24), (1, 104)));
    assert_eq!((DEPTH_OF_RESOLVES, DEPTH_OF_MISSES, RAYS), ((0, 464), (0, 1000), (1, 88)));
    assert_eq!((CAMERA, CAMERA_OF_MISSES, CAMERA_OF_PROBES), ([(1, 216), (1, 224)], [(1, 120)], [(1, 128)]));
    assert_eq!((LISTS_OF_PROBES, READ_OF_PROBES), (((1, 136), 76), [(1, 64), (1, 48), (1, 80), (1, 88), (0, 56), (1, 96)]));
    let hashes: std::collections::HashSet<u64> = PROGRAMS.iter().map(|p| p.0).collect();
    assert_eq!(hashes.len(), PROGRAMS.len());
}

/// One test for all of them: they are the process's.
#[test]
fn the_player_s_choices_count_at_once() {
    let first = Wanted::now();
    assert_eq!((first.share, first.reflections, first.own_colour, first.glass_sky), (1.0, 1.0, 1.0, 1.0));
    assert!(first.probes && first.indoors && !first.outdoors && first.fill && first.glass && first.remembers && first.dark_rooms);
    assert_eq!((first.keep_new, first.lamp_most, first.smoke, first.fog), (0.5, 3.0, 5.0, 5.0));
    assert_eq!(first.how(), 1 | 4 | 16);
    for role in PROGRAMS.map(|p| p.1) {
        assert!(first.follows(role), "{role:?}");
    }
    set(Choice::Light, 0.0);
    set(Choice::Probes, 0.0);
    set(Choice::Outdoors, 1.0);
    set(Choice::Steady, 0.8);
    set(Choice::Lamps, 0.0);
    set(Choice::Smoke, 99.0);
    set(Choice::Fog, f64::NAN);
    set(Choice::GlassSky, 0.0);
    assert_eq!(Wanted::now().how() >> 8, 255);
    set(Choice::GlassSky, 0.8);
    assert_eq!(Wanted::now().how() >> 8, 51);
    set(Choice::GlassSky, 7.0);
    assert_eq!(Wanted::now().how() >> 8, 0);
    let now = Wanted::now();
    assert!(now.share == 0.0 && !now.probes && now.outdoors && now.lamp_most == 1.0 && now.smoke == 16.0 && now.fog == 5.0);
    assert!((now.keep_new - 0.2).abs() < 1e-6);
    // The rest goes on without the light estimate, and gathers what it goes by.
    assert!(now.follows(Role::Resolves) && now.follows(Role::Keeps) && now.follows(Role::Misses) && !now.follows(Role::Probes) && !now.follows(Role::Measures));
    assert!(!parts(Role::Resolves, &now, [8, 8], 1, false, false).iter().any(|p| p.0 == Part::Raise));
    set(Choice::Indoors, 0.0);
    set(Choice::Outdoors, 0.0);
    assert!(!Wanted::now().follows(Role::Misses) && !Wanted::now().remembering());
    set(Choice::Reflections, 0.0);
    set(Choice::Smoke, 0.0);
    set(Choice::Fog, 0.0);
    assert!(nothing_runs());
    // With everything chosen, the switch over all of it leaves nothing; what is chosen is there again after it.
    for what in [Choice::Light, Choice::Probes, Choice::Reflections, Choice::Indoors, Choice::Outdoors, Choice::Smoke, Choice::Fog] {
        set(what, 1.0);
    }
    let chosen = Wanted::now();
    set(Choice::All, 0.0);
    assert!(!on() && nothing_runs() && !Wanted::now().remembering() && !Wanted::now().reflects());
    set(Choice::All, 1.0);
    assert_eq!(Wanted::now(), chosen);
    set(Choice::Outdoors, 0.0);
    for (what, value) in [
        (Choice::Light, 1.0), (Choice::Probes, 1.0), (Choice::Steady, 0.5), (Choice::Lamps, 3.0), (Choice::Reflections, 1.0), (Choice::Indoors, 1.0),
        (Choice::Smoke, 5.0), (Choice::Fog, 5.0),
    ] {
        set(what, value);
    }
    assert_eq!(Wanted::now(), first);
}

/// The light made by the title itself, once its probes' rays are answered, gets nothing painted over it.
#[test]
fn passes_follow_in_darner_s_order() {
    let wanted = Wanted::now();
    let of = |role, answered, gathered| parts(role, &wanted, [960, 540], 1, answered, gathered).into_iter().map(|p| p.0).collect::<Vec<_>>();
    use Part::*;
    assert_eq!(of(Role::Resolves, false, false), [Place, Gather, GatherMore, Raise]);
    assert_eq!(of(Role::Resolves, true, false), [Place, Gather, GatherMore]);
    assert_eq!(of(Role::Misses, true, false), [Place, Gather, GatherMore, Reflect]);
    assert_eq!(of(Role::Misses, true, true), [Reflect]);
    assert_eq!(parts(Role::Air, &wanted, [160, 90], 65, true, true), [(Air, [20, 12, 33])]);
}

#[test]
fn a_camera_is_told_from_other_constants() {
    let mut words = [0f32; CAMERA_BYTES / 4];
    for i in [0, 5, 10, 15, 32, 37, 42, 47] {
        words[i] = 1.0;
    }
    (words[16], words[21], words[27], words[30]) = (1.25, 2.0, -1.0, 0.1);
    words[48..51].copy_from_slice(&[-10.0, 20.0, -1.5]);
    let bytes = |words: &[f32; CAMERA_BYTES / 4]| -> [u8; CAMERA_BYTES] { std::array::from_fn(|i| words[i / 4].to_le_bytes()[i % 4]) };
    let camera = Camera::of(&bytes(&words)).expect("a camera");
    assert_eq!((camera.eye, camera.reach), ([10.0, -20.0, 1.5], [0.1, 0.8, 0.5]));
    let given = Given { camera: Some(camera), rays: true, ..Given::new([1.0, 0.25], [960, 540], Wanted::now()) };
    let words_of = given.words();
    assert_eq!((words_of[0], words_of[1], words_of[2], words_of[3], words_of[6]), (1f32.to_bits(), 0.25f32.to_bits(), 960, 540, 3));
    assert_eq!([words_of[11], words_of[15], words_of[19], words_of[20]].map(f32::from_bits), [0.1, 0.8, 0.5, 10.0]);
    for (at, v) in [(27, 1.0), (0, 0.9), (30, 0.0), (49, f32::NAN)] {
        let mut other = words;
        other[at] = v;
        assert_eq!(Camera::of(&bytes(&other)), None, "word {at}");
    }
}

fn picture(format: DXGI_FORMAT, w: u64, h: u32, flags: D3D12_RESOURCE_FLAGS) -> D3D12_RESOURCE_DESC {
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: w,
        Height: h,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: flags,
        ..Default::default()
    }
}

/// The pictures of a session on the LARP and on VODKA (960x544, reflections half of it).
#[test]
fn the_title_s_pictures_fit() {
    let light = picture(DXGI_FORMAT_R32_UINT, 960, 544, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
    let half = picture(DXGI_FORMAT_R11G11B10_FLOAT, 480, 272, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
    let depth = picture(DXGI_FORMAT_R32G8X24_TYPELESS, 960, 544, D3D12_RESOURCE_FLAG_ALLOW_DEPTH_STENCIL);
    assert!(image_fits(Role::Resolves, &light) && !image_fits(Role::Keeps, &light));
    assert!(image_fits(Role::Keeps, &half) && image_fits(Role::Misses, &half) && !image_fits(Role::ResolvesFurther, &half));
    assert!(depth_fits(&depth, &light, false) && !depth_fits(&depth, &half, false) && depth_fits(&depth, &half, true));
    assert_eq!(rays_fit(&picture(DXGI_FORMAT_R32_FLOAT, 480, 272, D3D12_RESOURCE_FLAG_NONE), &half), Some(DXGI_FORMAT_R32_FLOAT));
    assert_eq!(rays_fit(&light, &half), None);
    // A view of the stencil plane is no depth.
    let plane = |format, plane| Some([format, 4, 0, 0, 0, 1, plane, 0, 0, 0]);
    assert!(stencil_view(plane(39, 1).as_ref()) && !stencil_view(plane(39, 0).as_ref()) && !stencil_view(None));
}
