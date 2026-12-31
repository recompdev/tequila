//! What the title lays out, draws and shows for 16:9 keeps its place and its shape on a wider picture, once
//! `larp-ultrawide` has given that an interface as wide as itself: `larp-wide`, which the native version has as well.
//! Here is what it needs of this version.

use larp_wide::{Loader, Picture};

const LOADER: Loader = Loader {
    // SAFETY (all three): as the callers have it, which is what these ask for.
    call_site: |site, old, ours| unsafe { larp_loader::call_site(site, old, ours) }.map_err(|e| e.to_string()),
    call_stub: |at, old, code| unsafe { larp_loader::call_stub(at, old, code) }.map_err(|e| e.to_string()),
    detour: |at, entry, ours, original| {
        unsafe { larp_loader::detour(at, entry, &[], ours, original) }.map_err(|e| e.to_string())
    },
};

/// For a picture of the size `output` with an interface laid out for `interface`. What does not fit the title is left as
/// the title has it.
///
/// # Safety
/// The title of [`larp_wide::PROGRAM`] is mapped at `base`, nothing of it runs yet, and `larp-ultrawide` has patched it
/// for these sizes.
pub unsafe fn install(base: usize, output: (u32, u32), interface: (u32, u32)) {
    let edges = larp_hle::settings::hud_at_the_edges();
    // SAFETY: by contract.
    for (part, done) in unsafe { larp_wide::install(base, &LOADER, &Picture { output, interface, edges }) } {
        match done {
            Ok(()) => tracing::info!("ultrawide: {part}"),
            Err(why) => tracing::warn!("ultrawide: not so that {part}: {why}"),
        }
    }
}
