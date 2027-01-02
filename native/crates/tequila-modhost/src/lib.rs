//! The external mod host: the C ABI of `include/tequila_modhost.h` over one process-wide state.
//! No lock is held while code outside this crate runs.

pub mod abi;
pub mod compat;
pub mod events;
pub mod hooks;
pub mod scan;
pub mod vfs;

use abi::{
    ABI_MAJOR, ABI_MINOR, EngineLog, EngineServicesV1, EventCallback, HooksV1, HostV1, Image,
    ModInit, RawStatus, ResolveBase, Status, VfsV1,
};
use events::{Event, EventBus};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString, c_char, c_void};
use std::mem::{offset_of, size_of};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock, PoisonError};

/// The longest path Windows accepts, NUL included.
const PATH_CAPACITY: usize = 32768;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Phase {
    #[default]
    Down,
    Running,
    /// `TQ_SHUTDOWN` is being delivered: nothing new is accepted.
    Stopping,
}

/// What the engine gave at start. Its context pointer is kept as an address.
#[derive(Default, Clone, Copy)]
struct Services {
    image: Image,
    ctx: usize,
    log: Option<EngineLog>,
    resolve_base: Option<ResolveBase>,
}

#[derive(Default)]
struct Host {
    phase: Phase,
    services: Services,
    events: EventBus,
    hooks: hooks::Registry,
    vfs: vfs::Vfs,
    snapshot: scan::Snapshot,
    symbols: HashMap<String, u64>,
    mods: HashSet<String>,
    /// Dispatches that are running their callbacks.
    in_flight: u32,
    /// Counts shutdowns, so that nothing is undone in a later run of the host.
    generation: u64,
}

/// What a mod's initializer has done so far, to undo it if it fails.
enum Undo {
    Subscription(u64),
    Claim(u64),
    Overlay(u64),
}

thread_local! {
    static JOURNAL: RefCell<Option<Vec<Undo>>> = const { RefCell::new(None) };
    /// This thread's share of [`Host::in_flight`].
    static DISPATCHING: Cell<u32> = const { Cell::new(0) };
}

/// Signalled when a dispatch ends.
static DRAINED: Condvar = Condvar::new();

/// One running dispatch. Dropped only while the host is not locked.
struct InFlight;

impl InFlight {
    fn enter(host: &mut Host) -> Self {
        host.in_flight += 1;
        DISPATCHING.set(DISPATCHING.get() + 1);
        Self
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        DISPATCHING.set(DISPATCHING.get() - 1);
        host().in_flight -= 1;
        DRAINED.notify_all();
    }
}

/// Sets the journal aside while events are delivered: what their receivers register is not the
/// initializer's to undo.
struct Suspended(Option<Vec<Undo>>);

impl Suspended {
    fn new() -> Self {
        Self(JOURNAL.take())
    }
}

impl Drop for Suspended {
    fn drop(&mut self) {
        JOURNAL.set(self.0.take());
    }
}

fn journal(entry: Undo) {
    JOURNAL.with_borrow_mut(|journal| {
        if let Some(journal) = journal {
            journal.push(entry);
        }
    });
}

fn host() -> MutexGuard<'static, Host> {
    static HOST: OnceLock<Mutex<Host>> = OnceLock::new();
    HOST.get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// The state, while the host accepts work.
fn running() -> Result<MutexGuard<'static, Host>, Status> {
    let host = host();
    if host.phase == Phase::Running {
        Ok(host)
    } else {
        Err(Status::Unsupported)
    }
}

/// No panic may leave through the C boundary.
fn guard(body: impl FnOnce() -> Result<(), Status>) -> RawStatus {
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(Ok(())) => Status::Ok.raw(),
        Ok(Err(status)) => status.raw(),
        Err(_) => Status::Unsupported.raw(),
    }
}

/// # Safety
/// `text` is null or a NUL-terminated string that outlives the result.
unsafe fn utf8<'a>(text: *const c_char) -> Result<&'a str, Status> {
    if text.is_null() {
        return Err(Status::InvalidArg);
    }
    // SAFETY: not null, and terminated by the caller's promise.
    unsafe { CStr::from_ptr(text) }
        .to_str()
        .map_err(|_| Status::InvalidArg)
}

/// # Safety
/// `out` is null or valid for one write of `T`.
unsafe fn put<T>(out: *mut T, value: T) -> Result<(), Status> {
    if out.is_null() {
        return Err(Status::InvalidArg);
    }
    // SAFETY: not null, and writable by the caller's promise.
    unsafe { out.write(value) };
    Ok(())
}

/// # Safety
/// `out_len` is null or valid; `out_buf` is null or holds `*out_len` bytes.
unsafe fn put_text(text: &str, out_buf: *mut c_char, out_len: *mut usize) -> Result<(), Status> {
    if out_len.is_null() {
        return Err(Status::InvalidArg);
    }
    let needed = text.len() + 1;
    // SAFETY: not null, and valid by the caller's promise.
    let capacity = unsafe { out_len.replace(needed) };
    if out_buf.is_null() || capacity < needed {
        return Err(Status::InvalidArg);
    }
    // SAFETY: the buffer holds `capacity >= needed` bytes and does not overlap our own string.
    unsafe {
        std::ptr::copy_nonoverlapping(text.as_ptr(), out_buf.cast::<u8>(), text.len());
        out_buf.add(text.len()).write(0);
    }
    Ok(())
}

fn log(level: i32, text: &str) {
    let services = host().services;
    if let (Some(sink), Ok(text)) = (services.log, CString::new(text)) {
        // SAFETY: the engine's own function and context; the string lives through the call.
        unsafe { sink(services.ctx as *mut c_void, level, text.as_ptr()) };
        return;
    }
    match level {
        abi::LOG_ERROR => tracing::error!("{text}"),
        abi::LOG_WARN => tracing::warn!("{text}"),
        abi::LOG_INFO => tracing::info!("{text}"),
        _ => tracing::debug!("{text}"),
    }
}

// The host table.

static HOST_TABLE: HostV1 = HostV1 {
    size: size_of::<HostV1>() as u32,
    abi_major: ABI_MAJOR,
    abi_minor: ABI_MINOR,
    query: host_query,
    image: host_image,
    symbol: host_symbol,
    scan: host_scan,
    subscribe: host_subscribe,
    unsubscribe: host_unsubscribe,
    log: host_log,
};

static HOOKS_TABLE: HooksV1 = HooksV1 {
    size: size_of::<HooksV1>() as u32,
    version: 1,
    claim_range: hooks_claim_range,
    release_owner: hooks_release_owner,
    is_claimed: hooks_is_claimed,
    classify_prologue: hooks_classify_prologue,
};

static VFS_TABLE: VfsV1 = VfsV1 {
    size: size_of::<VfsV1>() as u32,
    version: 1,
    normalize: vfs_normalize,
    register_overlay: vfs_register_overlay,
    resolve: vfs_resolve,
};

unsafe extern "C" fn host_query(
    capability: *const c_char,
    min_version: u32,
    out_iface: *mut *const c_void,
) -> RawStatus {
    guard(|| {
        // SAFETY: the C contract of `query`.
        let capability = unsafe { utf8(capability) }?;
        // SAFETY: as above.
        unsafe { put(out_iface, std::ptr::null()) }?;
        let table = match capability {
            "hooks.v1" => std::ptr::from_ref(&HOOKS_TABLE).cast::<c_void>(),
            "vfs.v1" => std::ptr::from_ref(&VFS_TABLE).cast::<c_void>(),
            _ => return Err(Status::NotFound),
        };
        if min_version > 1 {
            return Err(Status::Version);
        }
        // SAFETY: checked above.
        unsafe { put(out_iface, table) }
    })
}

unsafe extern "C" fn host_image(out: *mut Image) -> RawStatus {
    guard(|| {
        if out.is_null() {
            return Err(Status::InvalidArg);
        }
        // SAFETY: the caller's structure begins with its size.
        let size = unsafe { out.cast::<u32>().read_unaligned() };
        if (size as usize) < size_of::<Image>() {
            return Err(Status::Version);
        }
        let image = running()?.services.image;
        // SAFETY: the caller's structure is at least as large as ours.
        unsafe { out.write_unaligned(image) };
        Ok(())
    })
}

unsafe extern "C" fn host_symbol(name: *const c_char, out_address: *mut u64) -> RawStatus {
    guard(|| {
        // SAFETY: the C contract of `symbol`.
        let name = unsafe { utf8(name) }?;
        let address = *running()?.symbols.get(name).ok_or(Status::NotFound)?;
        // SAFETY: as above.
        unsafe { put(out_address, address) }
    })
}

unsafe extern "C" fn host_scan(
    section: *const c_char,
    pattern: *const c_char,
    out_rva: *mut u32,
) -> RawStatus {
    guard(|| {
        // SAFETY: the C contract of `scan`.
        let (section, pattern) = unsafe { (utf8(section)?, utf8(pattern)?) };
        let pattern = scan::Pattern::parse(pattern)?;
        let section = running()?.snapshot.section(section)?;
        let rva = section.scan(&pattern)?;
        // SAFETY: as above.
        unsafe { put(out_rva, rva) }
    })
}

unsafe extern "C" fn host_subscribe(
    event: u32,
    priority: i32,
    callback: Option<EventCallback>,
    user: *mut c_void,
    out_token: *mut u64,
) -> RawStatus {
    guard(|| {
        let event = Event::from_raw(event)?;
        let callback = callback.ok_or(Status::InvalidArg)?;
        if out_token.is_null() {
            return Err(Status::InvalidArg);
        }
        let token = running()?.events.subscribe(event, priority, callback, user);
        journal(Undo::Subscription(token));
        // SAFETY: the C contract of `subscribe`.
        unsafe { put(out_token, token) }
    })
}

unsafe extern "C" fn host_unsubscribe(token: u64) -> RawStatus {
    guard(|| {
        let mut host = host();
        if host.phase == Phase::Down {
            return Err(Status::Unsupported);
        }
        host.events.unsubscribe(token)
    })
}

unsafe extern "C" fn host_log(level: i32, text: *const c_char) {
    guard(|| {
        // SAFETY: the C contract of `log`.
        log(level, unsafe { utf8(text) }?);
        Ok(())
    });
}

// hooks.v1

unsafe extern "C" fn hooks_claim_range(
    owner: *const c_char,
    rva: u32,
    len: u32,
    chainable: i32,
) -> RawStatus {
    guard(|| {
        // SAFETY: the C contract of `claim_range`.
        let owner = unsafe { utf8(owner) }?;
        let id = running()?.hooks.claim(owner, rva, len, chainable != 0)?;
        journal(Undo::Claim(id));
        Ok(())
    })
}

unsafe extern "C" fn hooks_release_owner(owner: *const c_char) -> RawStatus {
    guard(|| {
        // SAFETY: the C contract of `release_owner`.
        let owner = unsafe { utf8(owner) }?;
        running()?.hooks.release_owner(owner)
    })
}

unsafe extern "C" fn hooks_is_claimed(rva: u32, len: u32) -> i32 {
    // Also while stopping: a shutdown callback must not take claimed code for free.
    let host = host();
    i32::from(host.phase != Phase::Down && host.hooks.is_claimed(rva, len))
}

unsafe extern "C" fn hooks_classify_prologue(code: *const u8, len: usize) -> u32 {
    if code.is_null() {
        return hooks::Prologue::Plain as u32;
    }
    // SAFETY: the caller gives `len` readable bytes; no instruction looked for is longer than 16.
    let code = unsafe { std::slice::from_raw_parts(code, len.min(16)) };
    hooks::classify_prologue(code) as u32
}

// vfs.v1

unsafe extern "C" fn vfs_normalize(
    path: *const c_char,
    out_buf: *mut c_char,
    out_len: *mut usize,
) -> RawStatus {
    guard(|| {
        // SAFETY: the C contract of `normalize`.
        let key = vfs::normalize(unsafe { utf8(path) }?)?;
        // SAFETY: as above.
        unsafe { put_text(&key, out_buf, out_len) }
    })
}

unsafe extern "C" fn vfs_register_overlay(
    owner: *const c_char,
    virtual_path: *const c_char,
    host_path: *const c_char,
    priority: i32,
) -> RawStatus {
    guard(|| {
        // SAFETY: the C contract of `register_overlay`.
        let (owner, virtual_path, host_path) =
            unsafe { (utf8(owner)?, utf8(virtual_path)?, utf8(host_path)?) };
        let id = running()?
            .vfs
            .register(owner, virtual_path, host_path, priority)?;
        journal(Undo::Overlay(id));
        Ok(())
    })
}

/// Asks the engine for the base file. No lock is held: it may call back into the host.
fn base_file(services: Services, key: &str) -> Result<Option<vfs::Resolved>, Status> {
    let Some(resolve) = services.resolve_base else {
        return Ok(None);
    };
    let key = CString::new(key).map_err(|_| Status::InvalidArg)?;
    let mut buffer = vec![0u8; PATH_CAPACITY];
    let mut len = buffer.len();
    let mut is_stock = 1;
    // SAFETY: the engine's own function and context, with a buffer of `len` bytes.
    let status = unsafe {
        resolve(
            services.ctx as *mut c_void,
            key.as_ptr(),
            &mut is_stock,
            buffer.as_mut_ptr().cast(),
            &mut len,
        )
    };
    if status == Status::NotFound.raw() {
        return Ok(None);
    }
    if status != Status::Ok.raw() {
        return Err(status_from(status));
    }
    let host_path = CStr::from_bytes_until_nul(&buffer)
        .ok()
        .and_then(|path| path.to_str().ok())
        .ok_or(Status::Unsupported)?
        .to_owned();
    Ok(Some(vfs::Resolved {
        host_path,
        is_stock: is_stock != 0,
    }))
}

/// A status another side of the boundary gave for a failure.
fn status_from(raw: RawStatus) -> Status {
    match raw {
        1 => Status::InvalidArg,
        3 => Status::NotFound,
        4 => Status::Ambiguous,
        5 => Status::Overlap,
        6 => Status::Version,
        7 => Status::AlreadyInit,
        _ => Status::Unsupported,
    }
}

unsafe extern "C" fn vfs_resolve(
    virtual_path: *const c_char,
    out_is_stock: *mut i32,
    out_buf: *mut c_char,
    out_len: *mut usize,
) -> RawStatus {
    guard(|| {
        // SAFETY: the C contract of `resolve`.
        let key = vfs::normalize(unsafe { utf8(virtual_path) }?)?;
        // SAFETY: as above. Not to be patched until the answer is known.
        unsafe { put(out_is_stock, 0) }?;
        let (overlay, services) = {
            let host = running()?;
            (host.vfs.overlay(&key), host.services)
        };
        let found = match overlay {
            Some(found) => Some(found),
            None => base_file(services, &key)?,
        };
        let Some(found) = found else {
            // SAFETY: as above. Nothing replaces it.
            unsafe { put(out_is_stock, 1) }?;
            return Err(Status::NotFound);
        };
        // SAFETY: as above.
        unsafe {
            put(out_is_stock, i32::from(found.is_stock))?;
            put_text(&found.host_path, out_buf, out_len)
        }
    })
}

// The exports for the engine.

#[unsafe(no_mangle)]
pub extern "C" fn tq_modhost_abi_version() -> u32 {
    (u32::from(ABI_MAJOR) << 16) | u32::from(ABI_MINOR)
}

/// Copies as much of the engine's structure as both sides know.
///
/// # Safety
/// `services` is null or begins a structure as large as its `size` says.
unsafe fn read_services(services: *const EngineServicesV1) -> Result<Services, Status> {
    if services.is_null() {
        return Err(Status::InvalidArg);
    }
    // SAFETY: the structure begins with its size.
    let size = unsafe { services.cast::<u32>().read_unaligned() } as usize;
    // Everything through `image` is required.
    if size < offset_of!(EngineServicesV1, ctx) {
        return Err(Status::Version);
    }
    let mut copy = EngineServicesV1 {
        size: 0,
        abi_major: 0,
        abi_minor: 0,
        image: Image::default(),
        ctx: std::ptr::null_mut(),
        log: None,
        resolve_base: None,
    };
    // Only whole members: a size that ends inside a pointer leaves that member absent.
    let known = size.min(size_of::<EngineServicesV1>()) / 8 * 8;
    // SAFETY: both hold `known` bytes, and every member accepts the engine's bytes or stays zero.
    unsafe {
        std::ptr::copy_nonoverlapping(
            services.cast::<u8>(),
            std::ptr::from_mut(&mut copy).cast::<u8>(),
            known,
        )
    };
    if copy.abi_major != ABI_MAJOR || (copy.image.size as usize) < size_of::<Image>() {
        return Err(Status::Version);
    }
    let mut image = copy.image;
    image.size = size_of::<Image>() as u32;
    Ok(Services {
        image,
        ctx: copy.ctx as usize,
        log: copy.log,
        resolve_base: copy.resolve_base,
    })
}

/// # Safety
/// `services` follows the header; its functions stay callable until shutdown.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tq_modhost_init_v1(services: *const EngineServicesV1) -> RawStatus {
    guard(|| {
        // SAFETY: this function's own contract.
        let services = unsafe { read_services(services) }?;
        let mut host = host();
        if host.phase != Phase::Down {
            return Err(Status::AlreadyInit);
        }
        host.services = services;
        host.phase = Phase::Running;
        Ok(())
    })
}

/// # Safety
/// Every subscribed mod is still loaded.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tq_modhost_shutdown_v1() -> RawStatus {
    guard(|| {
        let delivery = {
            let mut host = running()?;
            host.phase = Phase::Stopping;
            // Dispatches on other threads end first. This thread's own, if a callback shuts
            // the host down, cannot end before this returns.
            let own = DISPATCHING.get();
            let host = DRAINED
                .wait_while(host, |host| host.in_flight > own)
                .unwrap_or_else(PoisonError::into_inner);
            host.events.delivery(Event::Shutdown)
        };
        {
            let _journal = Suspended::new();
            // SAFETY: this function's own contract; shutdown carries no payload.
            unsafe { delivery.run(std::ptr::null(), 0) };
        }
        let mut host = host();
        let mut events = std::mem::take(&mut host.events);
        events.clear();
        let mut vfs = std::mem::take(&mut host.vfs);
        vfs.clear();
        // Keeping the bus and the overlays keeps their ids from being handed out twice.
        *host = Host {
            events,
            vfs,
            in_flight: host.in_flight,
            generation: host.generation + 1,
            ..Host::default()
        };
        Ok(())
    })
}

/// # Safety
/// `name` is a C string and `init` the `tq_mod_init_v1` of a loaded mod.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tq_modhost_register_mod_v1(
    name: *const c_char,
    init: Option<ModInit>,
) -> RawStatus {
    guard(|| {
        // SAFETY: this function's own contract.
        let name = unsafe { utf8(name) }?;
        let init = init.ok_or(Status::InvalidArg)?;
        if name.is_empty() {
            return Err(Status::InvalidArg);
        }
        // An initializer cannot register another mod.
        if JOURNAL.with_borrow(Option::is_some) {
            return Err(Status::Unsupported);
        }
        let generation = {
            let mut host = running()?;
            if !host.mods.insert(name.to_owned()) {
                return Err(Status::AlreadyInit);
            }
            host.generation
        };
        JOURNAL.set(Some(Vec::new()));
        // SAFETY: the mod's initializer, given a table that lives as long as this DLL.
        let result = catch_unwind(|| unsafe { init(&HOST_TABLE) });
        let done = JOURNAL.take().unwrap_or_default();
        let status = match result {
            Ok(raw) if raw == Status::Ok.raw() => return Ok(()),
            Ok(raw) => raw,
            Err(_) => Status::Unsupported.raw(),
        };
        let mut host = host();
        // After a shutdown there is nothing left to undo, and claim ids start over.
        if host.generation == generation {
            host.mods.remove(name);
            for undo in done {
                match undo {
                    Undo::Subscription(token) => _ = host.events.unsubscribe(token),
                    Undo::Claim(id) => host.hooks.remove(id),
                    Undo::Overlay(id) => host.vfs.remove(id),
                }
            }
        }
        drop(host);
        log(
            abi::LOG_WARN,
            &format!("mod host: {name} failed to start (status {status})"),
        );
        Err(status_from(status))
    })
}

/// # Safety
/// `payload` is what the subscribers of `event` expect, and they are still loaded.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tq_modhost_dispatch_v1(
    event: u32,
    payload: *const c_void,
    payload_size: usize,
) -> RawStatus {
    guard(|| {
        let event = Event::from_raw(event)?;
        // Only `tq_modhost_shutdown_v1` raises it, once.
        if event == Event::Shutdown {
            return Err(Status::InvalidArg);
        }
        let (delivery, _in_flight) = {
            let mut host = running()?;
            (host.events.delivery(event), InFlight::enter(&mut host))
        };
        let _journal = Suspended::new();
        // SAFETY: this function's own contract.
        unsafe { delivery.run(payload, payload_size) };
        Ok(())
    })
}

/// # Safety
/// `section` is a C string and `data` holds `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tq_modhost_set_snapshot_v1(
    section: *const c_char,
    rva: u32,
    data: *const u8,
    len: usize,
) -> RawStatus {
    guard(|| {
        // SAFETY: this function's own contract.
        let section = unsafe { utf8(section) }?;
        if data.is_null() || len > u32::MAX as usize {
            return Err(Status::InvalidArg);
        }
        // SAFETY: as above.
        let data = unsafe { std::slice::from_raw_parts(data, len) };
        running()?.snapshot.insert(section, rva, data)
    })
}

/// # Safety
/// `name` is a C string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn tq_modhost_register_symbol_v1(
    name: *const c_char,
    address: u64,
) -> RawStatus {
    guard(|| {
        // SAFETY: this function's own contract.
        let name = unsafe { utf8(name) }?;
        if name.is_empty() || address == 0 {
            return Err(Status::InvalidArg);
        }
        let mut host = running()?;
        if *host.symbols.entry(name.to_owned()).or_insert(address) != address {
            return Err(Status::AlreadyInit);
        }
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn tq_modhost_claim_engine_range_v1(
    rva: u32,
    len: u32,
    chainable: i32,
) -> RawStatus {
    guard(|| {
        running()?
            .hooks
            .claim_engine(rva, len, chainable != 0)
            .map(|_| ())
    })
}

/// Does nothing: the loader lock is held here.
#[cfg(windows)]
#[unsafe(no_mangle)]
#[allow(non_snake_case)]
pub extern "system" fn DllMain(_module: *mut c_void, _reason: u32, _reserved: *mut c_void) -> i32 {
    1
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
    use std::time::Duration;

    /// The host is one per process, so these tests take turns.
    fn serial() -> MutexGuard<'static, ()> {
        static SERIAL: Mutex<()> = Mutex::new(());
        let turn = SERIAL.lock().unwrap_or_else(PoisonError::into_inner);
        // SAFETY: nothing subscribed by an earlier test is unloadable.
        unsafe { tq_modhost_shutdown_v1() };
        turn
    }

    unsafe extern "C" fn base(
        _: *mut c_void,
        key: *const c_char,
        is_stock: *mut i32,
        out: *mut c_char,
        len: *mut usize,
    ) -> RawStatus {
        guard(|| {
            // SAFETY: the host passes a key and valid outputs.
            unsafe {
                if utf8(key)? == "broken" {
                    return Err(Status::Ambiguous);
                }
                if utf8(key)? != "common/data.rpf" {
                    return Err(Status::NotFound);
                }
                put(is_stock, 0)?;
                put_text("replaced/data.rpf", out, len)
            }
        })
    }

    fn services() -> EngineServicesV1 {
        EngineServicesV1 {
            size: size_of::<EngineServicesV1>() as u32,
            abi_major: ABI_MAJOR,
            abi_minor: ABI_MINOR,
            image: Image {
                size: size_of::<Image>() as u32,
                flags: abi::IMAGE_NATIVE,
                base: 0x1_4000_0000,
                build: 7,
                ..Image::default()
            },
            ctx: std::ptr::null_mut(),
            log: None,
            resolve_base: Some(base),
        }
    }

    fn init(services: &EngineServicesV1) -> RawStatus {
        // SAFETY: a whole structure with functions that live in this test.
        unsafe { tq_modhost_init_v1(services) }
    }

    fn register(name: &CStr, mod_init: ModInit) -> RawStatus {
        // SAFETY: a C string and an initializer that lives in this test.
        unsafe { tq_modhost_register_mod_v1(name.as_ptr(), Some(mod_init)) }
    }

    fn dispatch(event: u32) -> RawStatus {
        // SAFETY: the test callbacks ignore the payload.
        unsafe { tq_modhost_dispatch_v1(event, std::ptr::null(), 0) }
    }

    static TICKS: AtomicU32 = AtomicU32::new(0);
    static STOPS: AtomicU32 = AtomicU32::new(0);

    unsafe extern "C-unwind" fn count(event: u32, _: *const c_void, _: usize, _: *mut c_void) {
        if event == Event::Shutdown as u32 {
            &STOPS
        } else {
            &TICKS
        }
        .fetch_add(1, Ordering::SeqCst);
    }

    /// Subscribes, claims and overlays.
    unsafe fn take_things(host: *const HostV1) {
        // SAFETY: the host passes its table.
        let host = unsafe { &*host };
        let mut token = 0;
        let mut table = std::ptr::null();
        // SAFETY: calls as the header describes them.
        unsafe {
            for event in [Event::Tick, Event::Shutdown] {
                assert_eq!(
                    (host.subscribe)(
                        event as u32,
                        0,
                        Some(count),
                        std::ptr::null_mut(),
                        &mut token
                    ),
                    0
                );
            }
            assert_eq!((host.query)(c"hooks.v1".as_ptr(), 1, &mut table), 0);
            assert_eq!(
                ((*table.cast::<HooksV1>()).claim_range)(c"mod".as_ptr(), 0x500, 5, 0),
                0
            );
            assert_eq!((host.query)(c"vfs.v1".as_ptr(), 1, &mut table), 0);
            assert_eq!(
                ((*table.cast::<VfsV1>()).register_overlay)(
                    c"mod".as_ptr(),
                    c"g:/a.meta".as_ptr(),
                    c"a".as_ptr(),
                    0
                ),
                0
            );
        }
    }

    unsafe extern "C-unwind" fn good(host: *const HostV1) -> RawStatus {
        // SAFETY: the host's own table.
        unsafe { take_things(host) };
        0
    }

    unsafe extern "C-unwind" fn failing(host: *const HostV1) -> RawStatus {
        // SAFETY: the host's own table.
        unsafe { take_things(host) };
        Status::NotFound.raw()
    }

    unsafe extern "C-unwind" fn panicking(host: *const HostV1) -> RawStatus {
        // SAFETY: the host's own table.
        unsafe { take_things(host) };
        panic!("test panic");
    }

    #[test]
    fn init_checks_versions_and_sizes() {
        let _turn = serial();
        assert_eq!(tq_modhost_abi_version(), 0x0001_0000);
        // SAFETY: null is refused.
        assert_eq!(
            unsafe { tq_modhost_init_v1(std::ptr::null()) },
            Status::InvalidArg.raw()
        );
        assert_eq!(dispatch(1), Status::Unsupported.raw());
        let mut bad = services();
        bad.size = 16;
        assert_eq!(init(&bad), Status::Version.raw());
        bad = services();
        bad.abi_major = 2;
        assert_eq!(init(&bad), Status::Version.raw());
        bad = services();
        bad.image.size = 8;
        assert_eq!(init(&bad), Status::Version.raw());
        // Without the optional members, and then with more than we know.
        let mut small = services();
        small.size = offset_of!(EngineServicesV1, ctx) as u32;
        assert_eq!(init(&small), 0);
        assert!(host().services.resolve_base.is_none());
        assert_eq!(init(&services()), Status::AlreadyInit.raw());
        // SAFETY: nothing is subscribed.
        assert_eq!(unsafe { tq_modhost_shutdown_v1() }, 0);
        // SAFETY: as above.
        assert_eq!(
            unsafe { tq_modhost_shutdown_v1() },
            Status::Unsupported.raw()
        );
        #[repr(C)]
        struct Newer(EngineServicesV1, [u64; 2]);
        let mut newer = Newer(services(), [u64::MAX; 2]);
        newer.0.size = size_of::<Newer>() as u32;
        // SAFETY: the pointer covers the whole larger structure.
        assert_eq!(
            unsafe { tq_modhost_init_v1(std::ptr::from_ref(&newer).cast()) },
            0
        );
    }

    #[test]
    fn a_failed_mod_leaves_nothing_behind() {
        let _turn = serial();
        assert_eq!(init(&services()), 0);
        TICKS.store(0, Ordering::SeqCst);
        STOPS.store(0, Ordering::SeqCst);
        assert_eq!(register(c"bad", failing), Status::NotFound.raw());
        assert_eq!(register(c"bad", panicking), Status::Unsupported.raw());
        assert_eq!(dispatch(Event::Tick as u32), 0);
        assert_eq!(TICKS.load(Ordering::SeqCst), 0);
        assert!(!host().hooks.is_claimed(0x500, 5));
        assert!(host().vfs.overlay("a.meta").is_none());
        // The same things are free for the next one.
        assert_eq!(register(c"bad", good), 0);
        assert_eq!(register(c"bad", good), Status::AlreadyInit.raw());
        assert_eq!(dispatch(Event::Tick as u32), 0);
        assert_eq!(dispatch(Event::Shutdown as u32), Status::InvalidArg.raw());
        // SAFETY: the callbacks live in this test.
        assert_eq!(unsafe { tq_modhost_shutdown_v1() }, 0);
        assert_eq!(
            (TICKS.load(Ordering::SeqCst), STOPS.load(Ordering::SeqCst)),
            (1, 1)
        );
    }

    #[test]
    fn host_table_services() {
        let _turn = serial();
        assert_eq!(init(&services()), 0);
        let code = [0x90u8, 0x48, 0x8B, 0x05];
        // SAFETY: C strings and a whole buffer.
        unsafe {
            assert_eq!(
                tq_modhost_set_snapshot_v1(c".text".as_ptr(), 0x1000, code.as_ptr(), code.len()),
                0
            );
            assert_eq!(tq_modhost_register_symbol_v1(c"frame".as_ptr(), 0x42), 0);
            assert_eq!(
                tq_modhost_register_symbol_v1(c"frame".as_ptr(), 0x43),
                Status::AlreadyInit.raw()
            );
        }
        assert_eq!(tq_modhost_claim_engine_range_v1(0x1000, 4, 0), 0);
        let (mut address, mut rva) = (0, 0);
        let mut image = Image {
            size: size_of::<Image>() as u32,
            ..Image::default()
        };
        let mut table = std::ptr::null();
        // SAFETY: calls as the header describes them.
        unsafe {
            assert_eq!((HOST_TABLE.image)(&mut image), 0);
            assert_eq!((image.base, image.build), (0x1_4000_0000, 7));
            assert_eq!((HOST_TABLE.symbol)(c"frame".as_ptr(), &mut address), 0);
            assert_eq!(address, 0x42);
            assert_eq!(
                (HOST_TABLE.scan)(c".text".as_ptr(), c"48 8B ??".as_ptr(), &mut rva),
                0
            );
            assert_eq!(rva, 0x1001);
            assert_eq!(
                (HOST_TABLE.query)(c"none.v1".as_ptr(), 1, &mut table),
                Status::NotFound.raw()
            );
            assert_eq!(
                (HOST_TABLE.query)(c"vfs.v1".as_ptr(), 2, &mut table),
                Status::Version.raw()
            );
            assert!(table.is_null());
            assert_eq!(
                (HOOKS_TABLE.claim_range)(c"mod".as_ptr(), 0x1002, 1, 1),
                Status::Overlap.raw()
            );
            assert_eq!((HOOKS_TABLE.is_claimed)(0x1003, 1), 1);
        }
    }

    #[test]
    fn resolve_through_the_table() {
        let _turn = serial();
        assert_eq!(init(&services()), 0);
        let mut buffer = [0 as c_char; 64];
        let mut resolve = |path: &CStr, capacity: usize| {
            let (mut stock, mut len) = (-1, capacity);
            // SAFETY: the buffer holds at least `capacity` bytes.
            let status = unsafe {
                (VFS_TABLE.resolve)(path.as_ptr(), &mut stock, buffer.as_mut_ptr(), &mut len)
            };
            // SAFETY: the buffer is terminated: zeroed at first, then only written with a NUL.
            let text = unsafe { utf8(buffer.as_ptr()) }.unwrap().to_owned();
            (status, stock, len, text)
        };
        let short = resolve(c"g:/Common/Data.rpf", 4);
        assert_eq!((short.0, short.2), (Status::InvalidArg.raw(), 18));
        assert_eq!(
            resolve(c"g:/common/data.rpf", 64),
            (0, 0, 18, "replaced/data.rpf".into())
        );
        let missing = resolve(c"g:/other", 64);
        assert_eq!((missing.0, missing.1), (Status::NotFound.raw(), 1));
        let broken = resolve(c"g:/broken", 64);
        assert_eq!((broken.0, broken.1), (Status::Ambiguous.raw(), 0));
    }

    static ENTERED: AtomicBool = AtomicBool::new(false);
    static LEFT: AtomicBool = AtomicBool::new(false);
    static LEFT_AT_STOP: AtomicBool = AtomicBool::new(false);
    static CLAIMED_AT_STOP: AtomicU32 = AtomicU32::new(0);

    unsafe extern "C-unwind" fn slow(event: u32, _: *const c_void, _: usize, _: *mut c_void) {
        if event == Event::Shutdown as u32 {
            LEFT_AT_STOP.store(LEFT.load(Ordering::SeqCst), Ordering::SeqCst);
            // SAFETY: plain numbers.
            let claimed = unsafe { (HOOKS_TABLE.is_claimed)(0x700, 1) };
            CLAIMED_AT_STOP.store(claimed as u32, Ordering::SeqCst);
        } else {
            ENTERED.store(true, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(100));
            LEFT.store(true, Ordering::SeqCst);
        }
    }

    unsafe extern "C-unwind" fn stop(_: u32, _: *const c_void, _: usize, _: *mut c_void) {
        // SAFETY: the callbacks live in this test.
        assert_eq!(unsafe { tq_modhost_shutdown_v1() }, 0);
    }

    fn subscribe(event: Event, callback: EventCallback) {
        let mut token = 0;
        // SAFETY: a callback of this test and a valid output.
        let status = unsafe {
            (HOST_TABLE.subscribe)(
                event as u32,
                0,
                Some(callback),
                std::ptr::null_mut(),
                &mut token,
            )
        };
        assert_eq!(status, 0);
    }

    #[test]
    fn shutdown_waits_for_dispatches_and_still_sees_claims() {
        let _turn = serial();
        assert_eq!(init(&services()), 0);
        subscribe(Event::Tick, slow);
        subscribe(Event::Shutdown, slow);
        assert_eq!(tq_modhost_claim_engine_range_v1(0x700, 1, 0), 0);
        let other = std::thread::spawn(|| dispatch(Event::Tick as u32));
        while !ENTERED.load(Ordering::SeqCst) {
            std::thread::yield_now();
        }
        // SAFETY: the callbacks live in this test.
        assert_eq!(unsafe { tq_modhost_shutdown_v1() }, 0);
        assert!(LEFT_AT_STOP.load(Ordering::SeqCst));
        assert_eq!(CLAIMED_AT_STOP.load(Ordering::SeqCst), 1);
        assert_eq!(other.join().unwrap(), 0);
        // A callback may shut the host down: its own dispatch is not waited for.
        assert_eq!(init(&services()), 0);
        subscribe(Event::Tick, stop);
        assert_eq!(dispatch(Event::Tick as u32), 0);
        assert_eq!(host().in_flight, 0);
        assert!(host().phase == Phase::Down);
    }

    unsafe extern "C-unwind" fn claims(_: u32, _: *const c_void, _: usize, _: *mut c_void) {
        // SAFETY: a C string.
        let status = unsafe { (HOOKS_TABLE.claim_range)(c"other".as_ptr(), 0x900, 1, 0) };
        assert_eq!(status, 0);
    }

    unsafe extern "C-unwind" fn dispatching(_: *const HostV1) -> RawStatus {
        assert_eq!(dispatch(Event::Tick as u32), 0);
        Status::NotFound.raw()
    }

    unsafe extern "C-unwind" fn restarting(_: *const HostV1) -> RawStatus {
        // SAFETY: nothing is subscribed.
        assert_eq!(unsafe { tq_modhost_shutdown_v1() }, 0);
        assert_eq!(init(&services()), 0);
        host().hooks.claim("new", 0x900, 1, false).unwrap();
        Status::NotFound.raw()
    }

    #[test]
    fn a_failed_mod_undoes_only_its_own_registrations() {
        let _turn = serial();
        assert_eq!(init(&services()), 0);
        subscribe(Event::Tick, claims);
        assert_eq!(register(c"bad", dispatching), Status::NotFound.raw());
        assert!(host().hooks.is_claimed(0x900, 1));
        // SAFETY: the callback lives in this test.
        assert_eq!(unsafe { tq_modhost_shutdown_v1() }, 0);
        assert_eq!(init(&services()), 0);
        assert_eq!(register(c"bad", restarting), Status::NotFound.raw());
        assert!(host().hooks.is_claimed(0x900, 1));
    }
}
