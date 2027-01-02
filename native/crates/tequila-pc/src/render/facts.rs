//! What the panels say of the renderer ([`crate::panels`]), in the words `tequila-overlay` has for it.
use tequila_overlay::Now;

use super::{card, cvv, dlss, frames, generate, hdr, hooks, limit, neural, pt, raw, reflex, upscaler, vipt, warp};

/// How things stand, for a picture of this size in a window with so many dots an inch, so high inside.
pub(crate) fn now(output: [u32; 2], window: Option<(u32, u32)>) -> Now {
    let who = upscaler::who();
    let number = match who {
        upscaler::Who::Dlss => tequila_overlay::DLSS,
        upscaler::Who::Fsr => tequila_overlay::FSR,
        upscaler::Who::Xess => tequila_overlay::XESS,
        upscaler::Who::Anr => tequila_overlay::ANR,
        upscaler::Who::Own => 0,
    };
    let drawn = upscaler::draws_for(output);
    let (memory, kept) = (card::groups(), super::figures::kept());
    let (count, by) = (generate::wanted().unwrap_or(0), generate::asked().1);
    let rays = match who {
        upscaler::Who::Dlss => dlss::last_was_rays(),
        upscaler::Who::Anr => super::anr::last_was_rays(),
        _ => false,
    };
    let size = (output[0] > 0).then_some((output[0], output[1]));
    Now {
        drawn_for: drawn.map(|(_, [w, h])| [w, h, output[0], output[1]]),
        output: size,
        upscaler: number,
        model: (who == upscaler::Who::Dlss).then(dlss::model_letter).flatten(),
        upscaler_version: match who {
            upscaler::Who::Fsr => super::fsr::version(),
            upscaler::Who::Xess => super::xess::version(),
            upscaler::Who::Anr => super::anr::version(),
            _ => None,
        },
        ray_reconstruction: rays,
        // (VIPT, or the older one with LARP_LEGACY_PT=1. Max Ray Tracing by itself: both can be at work in one picture.)
        path_tracing: vipt::runs() || pt::is_active() && pt::owns_indirect(),
        max_ray_tracing: rays && raw::runs(),
        neural_asked: neural::asked(),
        neural: neural::works(),
        generated_each: count,
        generator: Some(by.name()),
        hdr: hdr::on(),
        reflex: reflex::now() != 0,
        anti_lag2: super::antilag::active(),
        series_s: std::env::var("LARP_CONSOLE").is_ok_and(|which| which.trim().eq_ignore_ascii_case("series-s")),
        warp: warp::stands(),
        memory,
        pools: [kept.files, kept.drawn, kept.buffers, kept.rays],
        free: kept.free,
        memory_target: memory.and_then(|[[budget, _], _]| limit::target(budget, limit::of(budget), limit::beside())),
        card_memory: super::card_memory(),
        card: {
            let mut name = super::card_name().unwrap_or_default();
            if cvv::using_shared_fallback() && !name.is_empty() {
                name.push_str(" (ReBAR OFF / L0)");
            }
            name
        },
        // (Those of the start that are not even in the queue yet are of its bar, too.)
        pipelines: {
            let [made, making, waiting] = hooks::pipelines();
            [made, making, waiting + super::preload::coming()]
        },
        starting: false,
        world_for: frames::world_for(),
        window,
    }
}
