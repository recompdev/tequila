//! Our implementation of the Xbox system API surface.
//!
//! A title imports from three kinds of DLLs, and each gets its own policy:
//!
//! | kind | examples | handled by |
//! |------|----------|------------|
//! | Windows API sets the console shares with PC | `api-ms-win-core-synch-*`, `ws2_32.dll` | host pass-through, overridden here where console behaviour differs (paths, memory) |
//! | console-only system APIs | `xgameruntime.dll`, `xmem.dll`, `d3d12_xs.dll` | implemented here, in [`modules`] |
//! | anything else | | an unimplemented-import stub from the loader |
//!
//! Resolution order for every import: an implementation in [`modules`],
//! then the host if [`HostPolicy`] allows that DLL, then `Missing`.

// Adapted from larp-more-better v0.6.3 (GPL-3.0-or-later): guards freed composite child
// entities against null-vtable dereferences (`LARP_CHILD_GUARD=0` disables).
pub mod crashguard;
// From larp-more-better v0.9.1 (GPL-3.0-or-later): "Exit Game" in the title's own pause menu.
pub mod exit_game;
pub mod firstperson;
mod host;
pub mod joinwake;
pub mod mapmark;
pub mod modules;
pub mod mouselook;
pub mod native_actions;
pub mod color_filter;
pub mod population;
mod registry;
pub mod rainrange;
// Adapted from larp-more-better v0.6.3 (GPL-3.0-or-later): stops the title's 16-bit record-set
// cap truncation from writing below its buffer (`LARP_RECSET_GUARD=1|report|0`).
pub mod recguard;
// Adapted from larp-more-better v0.8.1 (Beer, GPL-3.0-or-later): `LARP_RR_RAW_TITLE=beer` boot
// arm for raw reflections under DLSS RR (off by default; every refusal leaves the stock path).
pub mod rrtitle;
pub mod repairguard;
// Adapted from larp-more-better v0.6.3 (GPL-3.0-or-later): always-on Q3 ray-tracing guards (NaN
// roughness/remap vectors, SR_UPSCALE/GI tier sync, SR_DESTROY double free) and opt-in RT tuning.
pub mod rtultra;
pub mod runtime;
mod scripthook;
pub mod settings;
// Ported from larpcity/larp v1.3.0 (#3179): rescues the title's spatial audio setup when the
// default endpoint refuses it, which otherwise leaves the game silent.
pub mod spatial_fallback;
pub mod vehicle;
pub mod viewwatch;
// From larp-more-better v0.8.1 (GPL-3.0-or-later): the ripples and foam of small waters in order.
pub mod water_order;

pub use host::HostPolicy;
pub use registry::{HleExport, HleModule, registry};
pub use larp_gpu::bvh;
pub use larp_gpu::cardmem;
pub use larp_gpu::cardzones;
pub use larp_gpu::dlss;
pub use larp_gpu::dlssfg;
pub use larp_gpu::rr;
pub use larp_gpu::ffx;
pub use larp_gpu::fsr;
pub use larp_gpu::xess;
pub use larp_gpu::xefg;
pub use larp_gpu::sharpen;
pub use larp_gpu::console;
pub use larp_gpu::copyback;
pub use larp_gpu::descriptor::translate_as_host;
pub use larp_gpu::reflex;
pub use larp_gpu::nvprofile;
pub use modules::xmem::{alias_pool_pages, map_alias_target};
pub use larp_gpu::title_wc_heap;
pub use larp_gpu::wcdemand;
pub use larp_gpu::descriptor::view_slot_freed;
pub use larp_gpu::descriptor::view_slot_freeing;
pub use larp_gpu::heapfeed;
pub use larp_gpu::hairtiled;
pub use larp_gpu::mips;
pub use larp_gpu::slotfree;
#[cfg(feature = "diagnostics")]
pub use larp_gpu::tableslots;
pub use larp_gpu::rootsize;
pub use larp_gpu::pager;
pub use larp_gpu::pieces;
pub use larp_gpu::streamed;
pub use larp_gpu::tablefill;
pub use larp_gpu::texevents;
pub use larp_gpu::fence::wait_on_address;
pub use larp_gpu::list::thin_drain;
pub use larp_gpu::wcheap;

use larp_loader::{ImportResolver, Provenance, Resolution};
use larp_pe::ImportSymbol;

// Adapted from readmet3xt-lab/Beer-by-Foxhound 9b40356 (GPL-3.0-or-later).
// A return hook without a saved address cannot safely resume the caller.
#[cold]
pub(crate) fn abort_lost_return(site: &str) -> ! {
    use std::io::Write;
    let current = std::thread::current();
    let thread = current.name().unwrap_or("unnamed");
    tracing::error!(site, thread, "camera hook lost its return address");
    larp_loader::log_crash(&format!("camera hook {site} lost its return address on thread {thread:?}"));
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
    std::process::abort()
}

/// Resolves a title's imports against our runtime and the host.
#[derive(Debug, Default)]
pub struct HleResolver {
    pub host: HostPolicy,
}

impl HleResolver {
    pub fn new(host: HostPolicy) -> Self {
        HleResolver { host }
    }

    /// Where an import would come from, without binding anything.
    pub fn classify(&self, dll: &str, symbol: &ImportSymbol) -> Option<Provenance> {
        match self.resolve(dll, symbol) {
            Resolution::Found { provenance, .. } => Some(provenance),
            Resolution::Missing => None,
        }
    }
}

impl ImportResolver for HleResolver {
    fn resolve(&self, dll: &str, symbol: &ImportSymbol) -> Resolution {
        // Ordinal imports look up `#n`.
        if let Some(address) = registry::lookup(dll, &symbol.to_string()) {
            return Resolution::Found {
                address,
                provenance: Provenance::Hle,
            };
        }
        // `registry::lookup` above built the registry, which configured
        // `LARP_CS_SPIN_FLOOR`. The floor only swaps the address of an import
        // the host policy already allows, so a denied DLL stays denied and the
        // import keeps host provenance.
        match self.host.resolve(dll, symbol) {
            Some(address) => Resolution::Found {
                address: modules::waits::spin_floor::enter_override(dll, symbol).unwrap_or(address),
                provenance: Provenance::Host,
            },
            None => Resolution::Missing,
        }
    }
}
