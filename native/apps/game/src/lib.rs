//! The library the game's PC program begins in (`tequila_pc::system::program`, docs/PC_SYSTEM.md): Windows starts the program, whose first
//! instruction jumps to [`tequila_start`].

/// Memory for our own code: every thread takes it from a store of its own, so the threads that record, read files and make pipelines do not wait for
/// each other. (The engine has its own ways; what it asks the C library for is Windows'.)
#[global_allocator]
static MEMORY: mimalloc::MiMalloc = mimalloc::MiMalloc;

unsafe extern "C" {
    // (Of the library the crate brings along, which has no name for it. The numbers are those of its version 3: look at them with every new one.)
    fn mi_option_set_default(option: i32, value: std::ffi::c_long);
    fn mi_manage_os_memory(at: *mut std::ffi::c_void, bytes: usize, there: bool, stays: bool, nought: bool, node: i32) -> bool;
}

/// Windows calls this while it starts the program, before any thread the imported libraries made can run: VISE's, which `xinput1_4.dll` starts,
/// reads the title's `SizeOfImage` from the headers once.
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_module: *mut std::ffi::c_void, reason: u32, _reserved: *mut std::ffi::c_void) -> i32 {
    /// `DLL_PROCESS_ATTACH`.
    const PROCESS_ATTACH: u32 = 1;
    if reason == PROCESS_ATTACH {
        tequila_pc::mods::title_size_at_load();
    }
    1
}

/// The program's beginning: ours is set up on this thread, then it goes on at the game's own beginning, with the stack as Windows gave it.
///
/// # Safety
/// Only the program's first instruction may go here.
#[unsafe(no_mangle)]
#[unsafe(naked)]
pub unsafe extern "system" fn tequila_start() {
    core::arch::naked_asm!("sub rsp, 40", "call {begin}", "add rsp, 40", "jmp rax", begin = sym begin)
}

extern "system" fn begin() -> usize {
    /// After how many milliseconds memory given back goes back to Windows, and that a page of it only counts once it is used.
    const GOES_BACK_AFTER: i32 = 15;
    const ONLY_WHEN_USED: i32 = 40;
    // SAFETY: two options that this version has, set before anything else is asked of it.
    unsafe {
        mi_option_set_default(GOES_BACK_AFTER, larp_core::large_pages::mimalloc_purge_delay_ms());
        mi_option_set_default(ONLY_WHEN_USED, 1);
    }
    // SAFETY: that library's function, before anything else is asked of it.
    let large = unsafe { larp_core::large_pages::init(mi_manage_os_memory) };
    tequila_pc::start::begin(large)
}

/// For a mod that keeps something of its own beside the story's saves: `listener` hears which one the game loaded (1) and which one it wrote (2), with the
/// slot, its version and two numbers of the hash of the story's data (`tequila_pc::system::story_events`). `mode` 1 registers it, 0 takes it back, which it
/// has to do before it is unloaded. Answers 1 when that is done.
#[unsafe(no_mangle)]
pub extern "system" fn tequila_story_subscribe_v1(listener: Option<tequila_pc::system::story_events::Listener>, mode: u32) -> u32 {
    tequila_pc::system::story_events::subscribe(listener, mode)
}

/// GameDevice calls on the script tick while the handset's live mesh is held.
/// Stage 0 validates a geometry buffer. Stage 1 publishes its edited or
/// restored prefix. Keep the object and its CPU bytes live and stable until return.
/// Both stages return 1 on success, 0 if the caller should use its fallback.
#[unsafe(no_mangle)]
pub extern "system" fn tequila_handset_geometry_v1(object: usize, cpu: usize, length: usize, upload: u32) -> i32 {
    i32::from(tequila_pc::render::handset_geometry(object, cpu, length, upload))
}

/// Called after VISE has filled a new GameDevice frame and before it is
/// published. The key is a live API resource or a known placed view address.
/// Keep its allocation live through the call. 1 ready, 0 unknown (try the other
/// key), -1 not ready (keep the previous frame).
#[unsafe(no_mangle)]
pub extern "system" fn tequila_handset_texture_v1(key: usize) -> i32 {
    tequila_pc::render::handset_texture(key)
}

/// Called by mods such as Modmee's face editor after modifying CPU-side vertex/mesh
/// buffers (`larp_refresh` ABI: returns 1 on success, 0 on invalid/unbacked range).
#[unsafe(no_mangle)]
pub extern "system" fn tequila_refresh_geometry_v1(address: u64, length: usize) -> i32 {
    i32::from(tequila_pc::render::refresh_geometry(address, length))
}
