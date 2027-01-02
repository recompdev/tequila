//! What the engine lays out, draws and shows for 16:9 keeps its place and its shape on a wider picture, once [`super::wide`] has given that an
//! interface as wide as itself: `larp-wide`, which the classic version has as well. Here is what it needs of this version.
use larp_wide::{Loader, Picture};

mod map_sidebar;

const LOADER: Loader = Loader {
    // SAFETY (all three): as the callers have it, which is what these ask for.
    call_site: |site, old, ours| unsafe { larp_loader::call_site(site, old, ours) }.map_err(|e| e.to_string()),
    call_stub: |at, old, code| unsafe { larp_loader::call_stub(at, old, code) }.map_err(|e| e.to_string()),
    detour: |at, entry, ours, original| unsafe { larp_loader::detour(at, entry, &[], ours, original) }.map_err(|e| e.to_string()),
};

/// For a picture of the size `output` with an interface laid out for `interface`. `edges`: what is in the HUD and the menus stands at the picture's
/// edges and not in its 16:9 middle. What does not fit the program is left as the engine has it.
///
/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet; [`super::wide::install`] was called and gave `interface`.
pub unsafe fn install(base: usize, output: (u32, u32), interface: (u32, u32), edges: bool) {
    // SAFETY: by contract.
    for (part, done) in unsafe { put(base, output, interface, edges) } {
        match done {
            Ok(()) => tracing::info!("the engine: {part}"),
            Err(why) => tracing::warn!("the engine: not so that {part}: {why}"),
        }
    }
}

/// # Safety
/// As [`install`].
pub(super) unsafe fn put(base: usize, output: (u32, u32), interface: (u32, u32), edges: bool) -> larp_wide::Done {
    // SAFETY: by contract.
    unsafe {
        let mut done = larp_wide::install(base, &LOADER, &Picture { output, interface, edges });
        if map_sidebar::supported(output, interface) && crate::render::map_resolution::requested() {
            let result = larp_wide::install_solid_rectangle(base, &LOADER, map_sidebar::FILL, map_sidebar::PANEL, map_sidebar::background);
            done.push(("map sidebar: 4:3 map menu background", result));
        }
        if larp_wide::centred() {
            super::hud_width::in_the_middle(base, output.0, output.1);
        } else {
            super::hud_width::install(base, output.0, output.1);
        }
        done
    }
}
