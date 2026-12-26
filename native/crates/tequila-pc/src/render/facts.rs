//! What the panels say of the renderer ([`crate::panels`]), in the words `tequila-overlay` has for it.
use tequila_overlay::Now;

use super::{card, dlss, frames, generate, hdr, hooks, limit, neural, reflex, rr, upscaler, warp};

/// How things stand, for a picture of this size in a window with so many dots an inch, so high inside.
pub(crate) fn now(output: [u32; 2], window: Option<(u32, u32)>) -> Now {
    let who = upscaler::who();
    let number = match who {
        upscaler::Who::Dlss => tequila_overlay::DLSS,
        upscaler::Who::Fsr => tequila_overlay::FSR,
        upscaler::Who::Xess => tequila_overlay::XESS,
        upscaler::Who::Own => 0,
    };
    let drawn = upscaler::draws_for(output);
    let (memory, kept) = (card::groups(), super::figures::kept());
    let (count, by) = (generate::wanted().unwrap_or(0), generate::asked().1);
    let size = (output[0] > 0).then_some((output[0], output[1]));
    Now {
        drawn_for: drawn.map(|(_, [w, h])| [w, h, output[0], output[1]]),
        output: size,
        upscaler: number,
        model: (who == upscaler::Who::Dlss).then(dlss::model_letter).flatten(),
        upscaler_version: match who {
            upscaler::Who::Fsr => super::fsr::version(),
            upscaler::Who::Xess => super::xess::version(),
            _ => None,
        },
        ray_reconstruction: who == upscaler::Who::Dlss && rr::on(),
        neural_asked: neural::asked(),
        neural: neural::works(),
        generated_each: count,
        generator: Some(by.name()),
        hdr: hdr::on(),
        reflex: reflex::now() != 0,
        series_s: std::env::var("LARP_CONSOLE").is_ok_and(|which| which.trim().eq_ignore_ascii_case("series-s")),
        warp: warp::stands(),
        memory,
        pools: [kept.files, kept.drawn, kept.buffers, kept.rays],
        free: kept.free,
        memory_target: memory.and_then(|[[budget, _], _]| limit::target(budget, limit::of(budget), limit::beside())),
        card_memory: super::card_memory(),
        card: {
            let mut name = super::card_name().unwrap_or_default();
            if super::cvv::using_shared_fallback() && !name.contains("ReBAR OFF") {
                name.push_str(" (ReBAR OFF / L0)");
            }
            name
        },
        pipelines: hooks::pipelines(),
        starting: false,
        world_for: frames::world_for(),
        window,
    }
}
