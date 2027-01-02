//! Runs a title's original x86-64 code natively, inside our process.
//!
//! Xbox Series X|S executables are x86-64 PE32+ images built for a Zen 2
//! CPU, so the machine code needs no translation. What differs is the
//! platform underneath, so the loader's job is to:
//!
//! 1. [`prepare()`] a lightly patched copy of the image (pure): mark
//!    it as a DLL, remove its entry point and import directory, and detach
//!    its TLS callbacks, so the Windows loader maps it, relocates it,
//!    allocates its static TLS and registers its unwind tables, but runs
//!    none of its code and resolves none of its imports;
//! 2. load that copy as a real module (debuggers, profilers, crash dumps
//!    and stack walks all see it);
//! 3. map the DLLs the title ships beside it the same way
//!    (`load_title_dlls`);
//! 4. bind every import ourselves through an [`ImportResolver`], our
//!    runtime (`larp-hle`), the host or the title's DLLs, and route
//!    anything unresolved to a generated stub that reports exactly what
//!    was called;
//! 5. initialise the title's DLLs, then run TLS callbacks and the entry
//!    point on a thread with the stack size the image asks for; from then
//!    on, pass every thread start and end on to the attached images.

pub mod callhook;
mod console_insn;
mod crash;
mod parachute_guard;
mod frame_batch_take;
mod script_guard;
mod script_null;
mod detour;
pub mod ps5_rumble;
pub mod vehicle_notch;
pub mod hook_guard;
mod hooks;
pub mod prepare;
mod after;
mod relocate;
mod replay;
pub mod resolve;
mod stacks;
mod threads;
mod thunks;
mod title_faults;
mod tls;
#[cfg(feature = "diagnostics")]
mod tls_watch;
mod windows;

pub use crash::{
    before_a_crash_ends_it, step_over_checks, locate, log_crash, log_crashes_to, note_title_output, report_crashes, report_unhandled,
    report_unhandled_crashes, tell_about_memory,
};
pub use parachute_guard::{enable_parachute_guard, enable_script_list_guard};
pub use script_null::{answer_gone_objects, script_null_notice};
pub use script_guard::enable_script_guard;
pub use frame_batch_take::{enable_frame_batch_take, frame_batch_waits};
pub use after::call_after;
pub use detour::{DetourError, call_site, call_stub, detour, jmp_site, near_data, patch, replace};
pub use prepare::{PrepareError, PreparedImage, prepare};
pub use relocate::{MoveError, Moved, function_ends, move_data};
pub use replay::{MAX_ADDED, detour_found, replay_bytes, replay_dirty, replay_for, replay_install, replayed};
pub use hooks::watchdog_heartbeat;
pub use resolve::{ImportResolver, Provenance, Resolution};
pub use stacks::{Thread, dump_stacks, dump_stacks_on_schedule};
pub use threads::disable_thread_calls;
pub use thunks::UnimplementedPolicy;
pub use title_faults::{TITLE_FAULTS, enable_title_faults, title_fault_code, title_faults_passed};
pub use tls::{native_tls_slot_getter, taken_for_own_program, title_tls_index};
#[cfg(feature = "diagnostics")]
pub use tls_watch::{TlsWatchCounts, tls_watch_counts};
pub use windows::{
    BindReport, LoadedImage, MissingImport, SlotError, WithTitleDlls, load, load_title_dll,
    load_title_dlls, own_module, own_program,
};

/// `DLL_PROCESS_ATTACH`, for TLS callbacks.
pub const DLL_PROCESS_ATTACH: u32 = 1;
/// `DLL_PROCESS_DETACH`.
pub const DLL_PROCESS_DETACH: u32 = 0;
