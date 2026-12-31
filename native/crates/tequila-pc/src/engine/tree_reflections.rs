//! Trees keep their meshes farther into the ray-traced reflections (`LARP_RT_TREE_DISTANCE`).
//!
//! The scene the rays are traced in has its own distance at which a tree is replaced by its flat stand-in: the distance of the tree's kind, times
//! the tree's own scale and never less than once (`0x0326_49b9`: `vmovss xmm2, [1.0]`, then `vmaxss` with the scale and `vmulss` with the kind's
//! distance). Nearer than that the scene has the tree's mesh, beyond it the stand-in, which is two crossed cards of coarse squares. A ray stops at
//! such a square whether the tree's picture has leaves there or not, and where it has none the reflection gets the colour of a ray that hit nothing.
//! In a sharp reflection (a window, a parked car's glass) that is a tree made of blocks, from a few tens of metres on.
//!
//! Here the least factor is 2, 3 or 4 instead of 1, one of the title's own constants, so a tree's mesh stays in the ray-traced scene two to four
//! times as far and its stand-in begins where the mesh ends. Nothing else of the scene changes: not what the picture itself draws, and not which
//! objects other than trees the rays find. `LARP_RT_TREE_DISTANCE=0` (or `1`, `off`) keeps the title's distance.
use super::image;

/// The load of the least factor, `vmovss xmm2, dword ptr [rip + 0x02d6_2517]` (the title's 1.0 at `0x05fc_6ed8`), and what follows it: the
/// scale's copy, the larger of both, the product with the kind's distance and the load of the scene's own limit.
const LOAD: usize = 0x0326_49b9;
const STOCK: [u8; 8] = [0xc5, 0xfa, 0x10, 0x15, 0x17, 0x25, 0xd6, 0x02];
const AFTER: [u8; 16] = [0xc5, 0xf8, 0x28, 0xc3, 0xc5, 0xea, 0x5f, 0xd3, 0xc5, 0xf2, 0x59, 0xca, 0xc5, 0xfa, 0x10, 0x96];

/// How many times the title's distance, at least.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Times {
    Two,
    Three,
    Four,
}

impl Times {
    const fn factor(self) -> f32 {
        match self {
            Times::Two => 2.0,
            Times::Three => 3.0,
            Times::Four => 4.0,
        }
    }

    /// One of the title's own constants with that value.
    const fn constant(self) -> usize {
        match self {
            Times::Two => 0x0620_34c4,
            Times::Three => 0x0614_f808,
            Times::Four => 0x05fc_6f88,
        }
    }

    /// The load of that constant in the place of [`STOCK`].
    fn load(self) -> [u8; 8] {
        let mut load = STOCK;
        load[4..].copy_from_slice(&((self.constant() - (LOAD + 8)) as u32).to_le_bytes());
        load
    }
}

fn choice(raw: Option<&str>) -> Option<Times> {
    let Some(raw) = raw else {
        return Some(Times::Four);
    };
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "on" | "true" | "yes" | "4" => Some(Times::Four),
        "3" => Some(Times::Three),
        "2" => Some(Times::Two),
        "0" | "1" | "off" | "false" | "no" | "stock" => None,
        _ => {
            tracing::warn!("ray tracing: ignoring unknown LARP_RT_TREE_DISTANCE={raw:?}; using 4");
            Some(Times::Four)
        }
    }
}

/// # Safety
/// The program of the build `hash` is mapped at `base` and nothing of it runs yet.
pub(super) unsafe fn install(hash: &str, base: usize) -> bool {
    let Some(times) = choice(std::env::var("LARP_RT_TREE_DISTANCE").ok().as_deref()) else {
        tracing::info!("ray tracing: trees keep the title's distance to their flat stand-ins (LARP_RT_TREE_DISTANCE)");
        return false;
    };
    if hash != image::BUILD {
        return false;
    }
    let (load, constant) = (times.load(), times.factor().to_le_bytes());
    if !image::matches(base, LOAD, &STOCK) || !image::matches(base, LOAD + 8, &AFTER) || !image::matches(base, times.constant(), &constant) {
        tracing::warn!("ray tracing: trees keep the title's distance to their flat stand-ins, other code at title+{LOAD:#x}");
        return false;
    }
    // SAFETY: by contract; the bytes are the ones just compared.
    match unsafe { larp_loader::patch(base + LOAD, &STOCK, &load) } {
        Ok(()) => {
            tracing::info!(
                "ray tracing: trees keep their meshes {} times as far in reflections (LARP_RT_TREE_DISTANCE=0: the title's distance)",
                times.factor()
            );
            true
        }
        Err(why) => {
            tracing::warn!("ray tracing: trees keep the title's distance to their flat stand-ins: {why}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_choice_is_four_unless_told() {
        assert_eq!(choice(None), Some(Times::Four));
        assert_eq!(choice(Some("")), Some(Times::Four));
        assert_eq!(choice(Some(" 4 ")), Some(Times::Four));
        assert_eq!(choice(Some("3")), Some(Times::Three));
        assert_eq!(choice(Some("2")), Some(Times::Two));
        for off in ["0", "1", "off", "OFF", "false", "no", "stock"] {
            assert_eq!(choice(Some(off)), None, "{off}");
        }
        assert_eq!(choice(Some("far")), Some(Times::Four));
    }

    /// Each load is the stock one with another constant, and reads that constant from where the instruction ends.
    #[test]
    fn each_load_reads_its_constant() {
        let stock = u32::from_le_bytes(STOCK[4..].try_into().unwrap()) as usize;
        assert_eq!(LOAD + 8 + stock, 0x05fc_6ed8);
        for times in [Times::Two, Times::Three, Times::Four] {
            let load = times.load();
            assert_eq!(load[..4], STOCK[..4]);
            assert_eq!(LOAD + 8 + u32::from_le_bytes(load[4..].try_into().unwrap()) as usize, times.constant());
        }
    }

    /// In the game's program: the place is as expected, each constant has its value, and the change is made once.
    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn the_programs_load_is_replaced() {
        let base = super::super::program_tests::lay_out().base;
        assert!(image::matches(base, LOAD, &STOCK) && image::matches(base, LOAD + 8, &AFTER));
        for times in [Times::Two, Times::Three, Times::Four] {
            assert!(image::matches(base, times.constant(), &times.factor().to_le_bytes()), "{times:?}");
        }
        // SAFETY: nothing of the image runs.
        assert!(!unsafe { install("another build", base) });
        assert!(image::matches(base, LOAD, &STOCK));
        // SAFETY: the same.
        assert!(unsafe { install(image::BUILD, base) });
        assert!(image::matches(base, LOAD, &Times::Four.load()));
        // SAFETY: the same.
        assert!(!unsafe { install(image::BUILD, base) });
    }
}
