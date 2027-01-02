//! The small changes: one function, one jump, one number each.
use std::sync::atomic::{AtomicU32, Ordering::*};

use larp_game::hooks::{Hooks, Load};
use larp_game::settings::{Light, ScreenEffect, Target};

/// So many levels coarser than the engine asks for are the textures of the files.
static COARSER: AtomicU32 = AtomicU32::new(0);

/// The finest `levels` levels of every texture stay in the files, near and far.
pub fn leave_out_levels(levels: u32) {
    COARSER.store(levels.min(3), Relaxed);
}

/// In place of the engine's choice of how fine a texture is wanted: 3 (the finest) to 0, one less with every threshold that its distance (squared)
/// reaches. Each is one level.
extern "system" fn level(distance: f32, thresholds: *const f32, count: u32, scale: f32) -> u32 {
    let distance = distance * scale;
    let thresholds = if count == 0 {
        &[]
    } else {
        // SAFETY: the engine's own `count` numbers.
        unsafe { std::slice::from_raw_parts(thresholds, count as usize) }
    };
    // (What cannot be compared counts as reached, as in the engine's.)
    let passed = thresholds.iter().position(|&t| t > distance).unwrap_or(thresholds.len());
    let band = 3u32.saturating_sub(passed as u32);
    let drop = COARSER.load(Relaxed).max(crate::render::pressure::band_drop(band));
    band.saturating_sub(drop)
}

/// How far each of three kinds of reflected light reaches, for each quality of it: four numbers a kind, of which the engine divides by the difference
/// of the first two. For the finest quality, which neither console has, all of them are 1. It gets the middle one's.
/// (Found by aqu1nex, Nerr and sov87: VODKA, larp-rt-ultra; GPL-3.0.)
mod reflections {
    pub(super) const TABLE: usize = 0x06B4_D760;
    const QUALITY: usize = 0x100;
    pub(super) const KINDS: [usize; 3] = [0x80, 0x90, 0xA0];
    pub(super) const MIDDLE: usize = TABLE + QUALITY;
    pub(super) const FINEST: usize = TABLE + 3 * QUALITY;
    pub(super) const HAS: [f32; 4] = [1.0; 4];
    pub(super) const GETS: [f32; 4] = [0.75, 1.0, 0.75, 0.75];
}

fn bytes(numbers: [f32; 4]) -> [u8; 16] {
    let mut bytes = [0; 16];
    bytes.chunks_exact_mut(4).zip(numbers).for_each(|(to, n)| to.copy_from_slice(&n.to_le_bytes()));
    bytes
}

/// # Safety
/// See [`super::install`].
unsafe fn reflections(base: usize) -> Result<(), String> {
    use reflections::*;
    for kind in KINDS {
        // SAFETY: the engine's own table, which nobody reads yet.
        let there = |at: usize| unsafe { ((base + at + kind) as *const [u8; 16]).read_unaligned() };
        // (A program made by an older version of ours has it already.)
        if there(MIDDLE) == bytes(GETS) && there(FINEST) == bytes(GETS) {
            continue;
        }
        if there(MIDDLE) != bytes(GETS) {
            return Err(format!("the engine: how far reflected light reaches at +{:#x} is another", MIDDLE + kind));
        }
        // SAFETY: by contract.
        unsafe { super::change(base, FINEST + kind, &bytes(HAS), &bytes(GETS), "how far reflected light reaches") }?;
    }
    Ok(())
}

/// The probes that light is gathered with have two grids: rays go out from one, and the filters behind them work on another that may be finer. How
/// far apart the second one's are is the quality's own number, but no more than a limit; and the engine writes the outcome over the limit (+0x6b4dc88).
/// The limit is 32, which is what every quality has but the finest, with 8. So once the finest had been chosen the second grid stayed at 8 for good,
/// sixteen times as many probes as rays go out for: shade was dark and dotted, and frames took half as long again. The limit is a number in the code now.
/// (No console lets anybody choose while the game runs.)
mod probes {
    pub(super) const LIMIT_READ: usize = 0x01EE_803F;
    // mov r15d, [rip + ..]
    pub(super) const HAS: [u8; 7] = [0x44, 0x8B, 0x3D, 0x42, 0x5C, 0xC6, 0x04];
    // mov r15d, 32; nop
    pub(super) const GETS: [u8; 7] = [0x41, 0xBF, 32, 0, 0, 0, 0x90];
}

/// Whether the sun's shadows end where the profile has them end: with rays they do, and without them not, as long as the player wants it so
/// (`sun_shadow_layers`, `LARP_SUN_SHADOWS_FAR`).
fn ends_near(rays: bool, wanted: Option<f64>) -> bool {
    rays || wanted == Some(0.0)
}

/// The sun's shadows are drawn in four layers around the camera, which end some 3, 11, 40 and 160 metres from it. The hour and the weather ask for all
/// four, but the consoles' profiles (both) allow three. Buildings were not drawn into the last one then, and whatever was more than 40 metres away
/// stood in the sun: the shadow of a tall building ended in a line across the road. Without rays, which have distant shadows of their own, there are
/// all four now. Where a mod has changed the place, its change stays. (Darner, `engine/small.rs` at 738fa445, GPL-3.0-or-later.)
///
/// # Safety
/// See [`super::install`].
unsafe fn sun_layers(base: usize, profiles: &Load, near: bool) {
    if near {
        return;
    }
    const WHAT: &str = "how far the sun's shadows reach";
    // SAFETY: by contract; the bytes are compared.
    match unsafe { super::change(base, profiles.rva, profiles.old, profiles.new, WHAT) } {
        Ok(()) => tracing::info!("the engine: the sun's shadows have all their layers, for ray tracing is off (sun_shadow_layers)"),
        Err(why) => tracing::warn!("{why}; it stays as it is"),
    }
}

/// # Safety
/// See [`super::install`].
pub(super) unsafe fn install(base: usize, hooks: &'static Hooks) -> Result<(), String> {
    let band = super::known(hooks.stream_band, "the textures' levels")?;
    let turn = super::known(hooks.turn_limit, "the camera's turn")?;
    let layers = super::known(hooks.sun_shadow_layers.as_ref(), "how far the sun's shadows reach")?;
    // SAFETY: by contract.
    unsafe {
        larp_loader::replace(base + band.rva, band.entry, level as *const () as usize)
            .map_err(|e| format!("the engine: the textures' levels at +{:#x}: {e}", band.rva))?;
        // It holds the camera's turn between two frames down to a few degrees, so what it says of where things moved is far too little in a fast
        // turn. (Found by SASKOMANDO: SAS CNF LARP LAUNCHER 1.4.2, GPL-3.0.)
        if larp_core::switch::on("LARP_TURN_LIMIT") {
            tracing::info!("the engine: its limit for the camera's turn between two frames is left (LARP_TURN_LIMIT)");
        } else {
            super::change(base, turn.rva, turn.old, turn.new, "the camera's turn")?;
        }
        sun_layers(base, layers, ends_near(crate::render::finds_with_rays(), crate::settings::wanted(Target::Light(Light::SunLayers))));
        reflections(base)?;
        super::change(base, probes::LIMIT_READ, &probes::HAS, &probes::GETS, "how far apart the light's probes are")?;
    }
    if !crate::settings::screen_effect_kept(ScreenEffect::AimVignette) {
        let edges = super::known(hooks.aim_vignette.as_ref(), "the dark edges")?;
        // SAFETY: by contract, before any thread can run the two branches.
        unsafe { without_aim_vignette(base, edges) }?;
    }
    Ok(())
}

/// TrustNo1 and ZiZc3 (Darner), paired guards and rollback from LMB v0.9.0
/// hooks::aim_vignette (GPL-3.0-or-later). Preserve both branch displacements.
unsafe fn without_aim_vignette(base: usize, edges: &larp_game::hooks::AimVignette) -> Result<(), String> {
    for (rva, code) in edges.guards {
        if !super::image::matches(base, rva, code) {
            tracing::warn!("aim and speed vignette: unexpected guard at title+{rva:#x}, keeping both effects");
            return Ok(());
        }
    }
    let sites = edges.guards.map(|(rva, code)| (rva + code.len() - 2, &code[code.len() - 2..]));
    // SAFETY: both full guards matched the retail table. Only jne becomes jmp.
    unsafe {
        super::patch_pair::apply(base, "aim and speed vignette off", sites, |_, at, old| {
            larp_loader::patch(at, old, &[0xEB, old[1]]).map_err(|e| e.to_string())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aim_and_speed_guards_are_checked_together_before_changing_only_the_jumps() {
        let original = super::super::places().unwrap().aim_vignette.as_ref().unwrap();
        let mut edges = *original;
        let offset = edges.guards[0].0;
        let mut code = [0u8; 256];
        for (rva, bytes) in &mut edges.guards {
            *rva -= offset;
            code[*rva..*rva + bytes.len()].copy_from_slice(bytes);
        }
        let base = code.as_mut_ptr() as usize;
        for (rva, _) in edges.guards {
            code[rva] ^= 0x80;
            let before = code;
            unsafe { without_aim_vignette(base, &edges) }.unwrap();
            assert_eq!(code, before);
            code[rva] ^= 0x80;
        }
        let mut expected = code;
        for jump in edges.jumps() {
            assert_eq!(expected[jump], 0x75);
            expected[jump] = 0xeb;
        }
        unsafe { without_aim_vignette(base, &edges) }.unwrap();
        assert_eq!(code, expected);
    }

    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn retail_vignette_follows_the_saved_setting_and_environment_override() {
        let folder = std::env::temp_dir().join(format!("tequila-test-vignette-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("settings.ini");
        std::fs::write(&file, "vignette = off\naim_vignette = default\n").unwrap();
        crate::settings::load(file.clone());
        let hooks = super::super::places().unwrap();
        let base = super::super::program_tests::lay_out().base;
        let kept = crate::settings::screen_effect_kept(ScreenEffect::AimVignette);
        if std::env::var_os("LARP_VIGNETTE").is_none() {
            match std::env::var("LARP_AIM_VIGNETTE").as_deref() {
                Ok("1") => assert!(kept),
                Ok("0") | Err(_) => assert!(!kept),
                _ => {}
            }
        }
        // SAFETY: isolated verified image, no title threads.
        unsafe { install(base, hooks) }.unwrap();
        let edges = hooks.aim_vignette.as_ref().unwrap();
        for (jump, (_, guard)) in edges.jumps().into_iter().zip(edges.guards) {
            let opcode = if kept { 0x75 } else { 0xeb };
            assert!(super::super::image::matches(base, jump, &[opcode, *guard.last().unwrap()]));
        }
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(folder).unwrap();
    }

    #[test]
    fn textures_are_as_fine_as_the_engine_asks_less_what_the_player_leaves_out() {
        let t = [100.0, 400.0, 1600.0];
        let levels = |scale| [0.0, 99.0, 100.0, 400.0, 1e9, f32::NAN].map(|d| level(d, t.as_ptr(), 3, scale));
        assert_eq!(levels(1.0), [3, 3, 2, 1, 0, 0]);
        assert_eq!(levels(4.0), [3, 2, 1, 0, 0, 0]);
        assert_eq!(level(5.0, std::ptr::null(), 0, 1.0), 3);
        leave_out_levels(1);
        assert_eq!(levels(1.0), [2, 2, 1, 0, 0, 0]);
        leave_out_levels(0);
    }

    #[test]
    fn the_suns_shadows_have_all_their_layers_without_rays_as_long_as_they_are_wanted() {
        // (A stand-in for the program, with the jump a little way in.)
        let known = super::super::places().unwrap().sun_shadow_layers.as_ref().unwrap();
        let jump = Load { rva: 0x20, ..*known };
        let mut image = vec![0x90u8; 0x100];
        image[0x20..0x22].copy_from_slice(jump.old);
        let (before, base) = (image.clone(), image.as_mut_ptr() as usize);
        // SAFETY: this test's own memory.
        unsafe { sun_layers(base, &jump, true) };
        assert!(image == before, "with rays the profile's number stays");
        assert!(ends_near(true, None) && ends_near(true, Some(1.0)), "with rays in any case");
        assert!(!ends_near(false, None) && !ends_near(false, Some(1.0)) && ends_near(false, Some(0.0)));
        // SAFETY: as above.
        unsafe { sun_layers(base, &jump, false) };
        assert_eq!(image[0x20..0x22], *jump.new);
        image[0x20..0x22].copy_from_slice(jump.old);
        assert!(image == before, "nothing else changes");
        // What a mod has put there stays, and the game starts.
        image[0x21] = 0x10;
        let theirs = image.clone();
        // SAFETY: as above.
        unsafe { sun_layers(base, &jump, false) };
        assert!(image == theirs);
    }

    #[test]
    fn the_finest_reflections_reach_as_far_as_the_middle_ones() {
        // (A stand-in for the program, whose table lies far in.)
        let mut image = vec![0u8; reflections::TABLE + 0x400];
        let base = image.as_mut_ptr() as usize;
        let row = |quality: usize, kind: usize| reflections::TABLE + quality * 0x100 + kind;
        for kind in reflections::KINDS {
            image[row(1, kind)..][..16].copy_from_slice(&bytes(reflections::GETS));
            image[row(3, kind)..][..16].copy_from_slice(&bytes(reflections::HAS));
        }
        let before = image.clone();
        // SAFETY: this test's own memory. (Twice: the second time there is nothing left to do.)
        unsafe { reflections(base).and_then(|()| reflections(base)) }.unwrap();
        for kind in reflections::KINDS {
            assert_eq!(image[row(3, kind)..][..16], bytes(reflections::GETS));
            image[row(3, kind)..][..16].copy_from_slice(&bytes(reflections::HAS));
        }
        assert!(image == before, "nothing else changes");
        // Another table is not touched.
        image[row(3, 0x90)] ^= 1;
        // SAFETY: as above.
        assert!(unsafe { reflections(base) }.is_err());
    }
}
