//! Synchronous texture request adapter for plugins using the console storage ABI.
//! Native still owns all file handles, scheduling, caching and decompression.
//! A client may supply a memory replacement while forwarding a request. Anything
//! else goes through the original Native reader, including unmodified requests.
//!
//! A title watcher ([`crate::mods::title_watch`]) wraps the factory import only once the title runs, and edits the tables of what it gets in place. It is
//! connected at the first compressed read of `data.rpf` after that, gets tables of its own, and hears of no other file's reads.
use super::{
    imports, program,
    reads::{Packing, Read, Source},
};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::{cell::Cell, sync::OnceLock};
use windows_sys::Win32::System::{
    Diagnostics::Debug::ReadProcessMemory, Threading::GetCurrentProcess,
};

pub(super) const ENTRIES: usize = 6;
const ZLIB: u64 = 1;
const MEMORY: u64 = 1 << 22;
const UNSUPPORTED: i32 = 0x80004001u32 as i32;
const FACTORY_ID: u128 = 0xae43a22e86f7a3a04884d45f62959d11;
type Get = unsafe extern "system" fn(*const u128, *mut usize) -> i32;
type Make = unsafe extern "system" fn(usize, *const u8, *const u8, *mut usize) -> i32;
type Enqueue = unsafe extern "system" fn(usize, *const Request);

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Request {
    options: u64,
    destination: usize,
    page_offset: u64,
    destination_size: u32,
    source: usize,
    offset: u64,
    source_size: u32,
    intermediate: u32,
    tag: u64,
    name: usize,
}
const _: () = assert!(size_of::<Request>() == 72 && std::mem::offset_of!(Request, source) == 32);

#[repr(C)]
struct QueueDesc {
    source: u64,
    capacity: u16,
    priority: i8,
    name: usize,
    flags: u64,
}

// The maker reserves the public dispatch tables and methods in the program.
// Keep this layout stable for already generated Native programs.
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Layout {
    factory: [usize; 16],
    file: [usize; 8],
    queue: [usize; 16],
    factory_object: [usize; 3],
}
#[derive(Clone, Copy)]
struct Tables {
    factory: usize,
    files: usize,
    queues: usize,
}
impl Layout {
    fn tables(&self) -> Tables {
        Tables {
            factory: self.factory_object.as_ptr() as usize,
            files: self.file.as_ptr() as usize,
            queues: self.queue.as_ptr() as usize,
        }
    }

    fn bootstrap(&self) -> Tables {
        // Early providers may retain and edit every table in place, including
        // during shutdown. Give them one private, process-lifetime instance.
        let mut copy = Box::new(*self);
        copy.factory_object[0] = copy.factory.as_ptr() as usize;
        Box::leak(copy).tables()
    }
}
struct Provider {
    slot: usize,
    get: usize,
    submit: usize,
    early: Tables,
    public: Tables,
    /// A title watcher's own.
    watcher: Tables,
    ready: AtomicBool,
    /// What the import held before the title ran; 0: no title watcher.
    baseline: AtomicUsize,
}
impl Provider {
    fn current(&self) -> Tables {
        if self.ready.load(Ordering::Acquire) {
            self.public
        } else {
            self.early
        }
    }

    fn tables(&self, owner: usize) -> Tables {
        if owner == self.early.factory {
            self.early
        } else if owner == self.watcher.factory {
            self.watcher
        } else {
            self.public
        }
    }

    // SAFETY: the title's aligned import lives for the process lifetime.
    unsafe fn entry(&self) -> usize {
        unsafe { AtomicUsize::from_ptr(self.slot as *mut usize) }.load(Ordering::Acquire)
    }
}
struct Client {
    factory: usize,
    open: Make,
    queue: usize,
    enqueue: Enqueue,
}
static HOST: OnceLock<Provider> = OnceLock::new();
static CLIENT: OnceLock<Client> = OnceLock::new();
static WATCHER: OnceLock<Option<Client>> = OnceLock::new();
thread_local! {
    /// Set while the title watcher is being connected on this thread.
    static WATCHING: Cell<bool> = const { Cell::new(false) };
}

extern "system" fn unsupported() -> i32 {
    UNSUPPORTED
}
extern "system" fn retained(_: usize) -> u32 {
    1
}
unsafe extern "system" fn factory(iid: *const u128, out: *mut usize) -> i32 {
    let Some(host) = HOST.get() else {
        return UNSUPPORTED;
    };
    // SAFETY: factory callers supply a GUID and an output slot.
    if iid.is_null() || out.is_null() || unsafe { iid.read_unaligned() } != FACTORY_ID {
        return UNSUPPORTED;
    }
    let tables = if WATCHING.get() { host.watcher } else { host.current() };
    unsafe { out.write(tables.factory) };
    0
}

// Object views live as long as their Native file or queue. They do not open
// another OS handle. Only Native's bound requests can reach the reader.
unsafe fn object(table: usize, out: *mut usize) -> i32 {
    if out.is_null() {
        return UNSUPPORTED;
    }
    let view = Box::new([table, 0, 0]);
    // SAFETY: a valid output slot supplied by the factory caller.
    unsafe { out.write(Box::into_raw(view) as usize) };
    0
}
unsafe extern "system" fn open(
    owner: usize,
    path: *const u8,
    _: *const u8,
    out: *mut usize,
) -> i32 {
    let Some(host) = HOST.get() else {
        return UNSUPPORTED;
    };
    if path.is_null() {
        return UNSUPPORTED;
    }
    unsafe { object(host.tables(owner).files, out) }
}
unsafe extern "system" fn create(
    owner: usize,
    desc: *const u8,
    _: *const u8,
    out: *mut usize,
) -> i32 {
    let Some(host) = HOST.get() else {
        return UNSUPPORTED;
    };
    if desc.is_null() || unsafe { desc.cast::<u64>().read_unaligned() } != 0 {
        return UNSUPPORTED;
    }
    unsafe { object(host.tables(owner).queues, out) }
}

thread_local! {
    // None outside a synchronous dispatch. Do not retain client pointers.
    static RESULT: Cell<Option<Request>> = const { Cell::new(None) };
}
unsafe extern "system" fn enqueue(_: usize, req: *const Request) {
    if req.is_null() {
        return;
    }
    RESULT.with(|cell| {
        if cell.get().is_some() {
            // SAFETY: EnqueueRequest takes a live request by reference.
            cell.set(Some(unsafe { req.read_unaligned() }));
        }
    });
}

/// # Safety
/// The generator's data and code sections are mapped at base, before game start.
pub(super) unsafe fn provide(base: usize, own: &program::Own, places: &mut [(u32, usize)]) {
    let Some((rva, _)) = imports::of_library(&own.info, "XCRDAPI.dll")
        .find(|(_, s)| s.to_string() == "DStorageGetFactory")
    else {
        return;
    };
    let Some((_, address)) = places.iter_mut().find(|(slot, _)| *slot == rva) else {
        return;
    };
    let Some(entries) = own.story else { return };
    let handlers = [
        factory as *const (),
        open as *const (),
        create as *const (),
        enqueue as *const (),
        unsupported as *const (),
        retained as *const (),
    ];
    // SAFETY: only new programs reserve this extra layout.
    let Some((layout, [get, file, queue, submit, missing, keep])) =
        (unsafe { entries.storage(base, handlers.map(|f| f as usize)) })
    else {
        tracing::warn!("mods: this Native program predates the storage adapter");
        return;
    };
    let table = |mut t: [usize; 16]| {
        t[1] = keep;
        t[2] = keep;
        t
    };
    let mut f = table([missing; 16]);
    f[4] = file;
    f[10] = queue;
    let mut q = table([missing; 16]);
    q[3] = submit;
    let mut files = [missing; 8];
    files[1] = keep;
    files[2] = keep;
    // SAFETY: reserved space is aligned and only written at initialization.
    unsafe {
        layout.write(Layout {
            factory: f,
            file: files,
            queue: q,
            factory_object: [layout as usize, 0, 0],
        })
    };
    let t = unsafe { &*layout };
    if HOST
        .set(Provider {
            slot: base + rva as usize,
            get,
            submit,
            early: t.bootstrap(),
            public: t.tables(),
            watcher: t.bootstrap(),
            ready: AtomicBool::new(false),
            baseline: AtomicUsize::new(0),
        })
        .is_ok()
    {
        *address = get;
        tracing::info!("mods: Native texture storage service ready");
    }
}

const REGISTRATION_WAIT: std::time::Duration = std::time::Duration::from_millis(500);

/// Complete one-shot provider initialization before later plugins inspect
/// the factory. Only the provider itself can restore its import. Native's
/// existing reader continues to serve the static texture packs.
///
/// # Safety
/// Imports are bound and their providers stay loaded through exit.
pub(crate) unsafe fn prepare() {
    let Some(host) = HOST.get() else { return };
    if host.ready.load(Ordering::Acquire) {
        return;
    }
    // VISE registers on a worker after binding. Bound the wait, and only
    // allow it when that worker's module is actually in this process. The
    // loop ends as soon as it registers, so a generous bound costs nothing
    // then, and covers a busy machine.
    if unsafe { host.entry() } == host.get && crate::mods::module_loaded("vise-textures.asi") {
        let start = std::time::Instant::now();
        while unsafe { host.entry() } == host.get && start.elapsed() < REGISTRATION_WAIT {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        if unsafe { host.entry() } == host.get {
            tracing::warn!(
                "mods: no texture provider registered in time, plugin textures stay off"
            );
        }
    }
    unsafe { finish_bootstrap(host) };
}

unsafe fn finish_bootstrap(host: &Provider) {
    let entry = unsafe { host.entry() };
    if entry != 0 && entry != host.get {
        // SAFETY: call the bound provider using the normal factory ABI.
        let get: Get = unsafe { std::mem::transmute(entry) };
        let mut first = 0;
        let hr = unsafe { get(&FACTORY_ID, &mut first) };
        let restored = unsafe { host.entry() } == host.get;
        if hr < 0 || first == 0 || !restored {
            tracing::warn!(
                hr,
                restored,
                "mods: texture provider did not complete one-shot startup"
            );
        } else {
            tracing::info!("mods: texture provider startup complete, Native factory restored");
        }
    }
    host.ready.store(true, Ordering::Release);
}

// SAFETY: object is a live storage interface with the requested slot.
unsafe fn method(object: usize, slot: usize) -> usize {
    let table = unsafe { (object as *const usize).read() } as *const usize;
    if table.is_null() {
        return 0;
    }
    unsafe { table.add(slot).read() }
}

/// The request handler behind the factory that `entry` hands out, and that factory.
///
/// # Safety
/// `entry` has the factory ABI, and both sides retain the interfaces through exit.
unsafe fn client(host: &Provider, entry: usize) -> Option<(usize, Client)> {
    let get: Get = unsafe { std::mem::transmute(entry) };
    let (mut f, mut q) = (0, 0);
    if unsafe { get(&FACTORY_ID, &mut f) } < 0 || f == 0 {
        tracing::warn!("mods: texture client did not return a factory view");
        return None;
    }
    let (o, c) = unsafe { (method(f, 4), method(f, 10)) };
    if o == 0 || c == 0 {
        return None;
    }
    let create: Make = unsafe { std::mem::transmute(c) };
    let desc = QueueDesc {
        source: 0,
        capacity: 128,
        priority: 0,
        name: 0,
        flags: 1,
    };
    if unsafe { create(f, (&raw const desc).cast(), std::ptr::null(), &mut q) } < 0 || q == 0 {
        return None;
    }
    let e = unsafe { method(q, 3) };
    if e == 0 || e == host.submit {
        tracing::warn!("mods: texture client did not register a request handler");
        return None;
    }
    let client = Client {
        factory: f,
        open: unsafe { std::mem::transmute::<usize, Make>(o) },
        queue: q,
        enqueue: unsafe { std::mem::transmute::<usize, Enqueue>(e) },
    };
    Some((f, client))
}

/// # Safety
/// Initialization is complete. Both sides retain the interfaces through exit.
pub(crate) unsafe fn connect() {
    let Some(host) = HOST.get() else { return };
    unsafe { connect_client(host, &CLIENT) };
}

unsafe fn connect_client(host: &Provider, slot: &OnceLock<Client>) -> bool {
    let entry = unsafe { host.entry() };
    if entry == 0 || entry == host.get {
        return false;
    }
    let Some((view, client)) = (unsafe { client(host, entry) }) else {
        return false;
    };
    if view == host.public.factory || view == host.early.factory {
        tracing::info!("mods: factory wrapper edits tables in place; leaving it for the data.rpf watcher");
        return false;
    }
    if slot.set(client).is_ok() {
        tracing::info!("mods: Native texture request client connected");
    }
    true
}

/// From here on a change of the factory import (or an in-place wrapper already installed
/// before this call without a persistent `.ttpf` client) is a title watcher's.
///
/// # Safety
/// Imports are bound, and the title has not run.
pub(crate) unsafe fn watch() {
    let Some(host) = HOST.get() else {
        tracing::warn!("mods: title watcher gets no file reads, this Native program has no storage adapter");
        return;
    };
    unsafe { arm_watcher(host, CLIENT.get().is_some()) };
}

unsafe fn arm_watcher(host: &Provider, client_connected: bool) {
    let entry = unsafe { host.entry() };
    // Preserve an already-connected `.ttpf` client as the baseline so it is not
    // treated as a `data.rpf` watcher, while still catching a later wrapper on top of it.
    // Otherwise compare against Native's own `host.get` so an in-place `data.rpf` proxy
    // that wrapped between `provide()` and `watch()` is still connected.
    let baseline = if client_connected && entry != 0 {
        entry
    } else {
        host.get
    };
    host.baseline.store(baseline, Ordering::Release);
}

/// Connects once the title watcher has wrapped the import. It may hand out the factory it was given, having edited its tables in place.
fn connect_watcher<'a>(host: &Provider, slot: &'a OnceLock<Option<Client>>) -> Option<&'a Client> {
    let baseline = host.baseline.load(Ordering::Acquire);
    if baseline == 0 {
        return None;
    }
    if let Some(client) = slot.get() {
        return client.as_ref();
    }
    // SAFETY: the title's import, which holds a function of the factory ABI.
    let entry = unsafe { host.entry() };
    if entry == 0 || entry == baseline {
        return None;
    }
    slot.get_or_init(|| {
        WATCHING.set(true);
        // SAFETY: the watcher replaced the import with its wrapper, and stays loaded.
        let client = unsafe { client(host, entry) };
        WATCHING.set(false);
        if client.is_some() {
            tracing::info!("mods: title watcher connected to Native's data.rpf reads");
        }
        client.map(|(_, client)| client)
    })
    .as_ref()
}

/// Whether a title watcher may replace bytes of the file named so.
fn watched_file(name: &str) -> bool {
    name.rsplit(['\\', '/', ':']).next() == Some("data.rpf")
}

/// Whether a plugin replaces textures in the requests Native reads itself.
pub(crate) fn client_connected() -> bool {
    CLIENT.get().is_some()
}

fn dispatch(client: &Client, request: Request, out: &mut [u8]) -> bool {
    let Some(edit) = RESULT.with(|cell| {
        if cell.get().is_some() {
            return None;
        }
        cell.set(Some(request));
        // SAFETY: retained queue; the request and its destination stay live through this call.
        unsafe { (client.enqueue)(client.queue, &request) };
        cell.take()
    }) else {
        return false;
    };
    if edit.options != MEMORY
        || edit.source == 0
        || edit.destination != request.destination
        || edit.destination_size != request.destination_size
        || edit.source_size as usize != out.len()
        || edit.offset != 0
        || edit.page_offset != 0
        || edit.intermediate != 0
    {
        return false;
    }
    let mut n = 0;
    // SAFETY: copy within this process only. An unreadable client buffer
    // falls through to the normal disk path instead of dereferencing it.
    unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            edit.source as _,
            out.as_mut_ptr().cast(),
            out.len(),
            &mut n,
        ) != 0
            && n == out.len()
    }
}

pub(super) fn supply(read: &Read, out: &mut [u8]) -> bool {
    let Source::File(file, offset) = read.from else {
        return false;
    };
    if read.packing != Packing::Stream {
        return false;
    }
    let watched = watched_file(&file.name);
    let client = if watched {
        HOST.get().and_then(|host| connect_watcher(host, &WATCHER))
    } else {
        CLIENT.get().filter(|_| file.name.ends_with(".ttpf"))
    };
    let Some(client) = client else {
        return false;
    };
    let Some(source) = *file.storage_view.get_or_init(|| {
        // A watcher knows the file by the name Windows has for it.
        let name: Vec<u16> = if watched {
            file.host_path().to_vec()
        } else {
            file.name.encode_utf16().chain(Some(0)).collect()
        };
        let mut object = 0;
        // SAFETY: a terminated title path and a valid output. No OS file is opened here.
        let hr = unsafe {
            (client.open)(
                client.factory,
                name.as_ptr().cast(),
                std::ptr::null(),
                &mut object,
            )
        };
        (hr >= 0 && object != 0).then_some(object)
    }) else {
        return false;
    };
    let req = Request {
        options: ZLIB,
        destination: out.as_mut_ptr() as usize,
        destination_size: read.bytes,
        source,
        offset,
        source_size: read.stored,
        ..Default::default()
    };
    let supplied = dispatch(client, req, out);
    static REPLACED: AtomicUsize = AtomicUsize::new(0);
    static LOGGED: AtomicBool = AtomicBool::new(false);
    if supplied && watched {
        if REPLACED.fetch_add(1, Ordering::Relaxed) < 32 {
            tracing::info!(offset = format_args!("{offset:#x}"), bytes = read.bytes, "mods: title watcher replaced data.rpf bytes");
        }
    } else if supplied && !LOGGED.swap(true, Ordering::Relaxed) {
        tracing::info!(pool=%file.name, bytes=read.bytes, "mods: first Native client texture delivered");
    }
    supplied
}

#[cfg(test)]
mod tests {
    use super::*;
    thread_local! {
        static FIXTURE: Cell<*const Provider> = const { Cell::new(std::ptr::null()) };
    }

    // Model an early client that edits methods in place and releases its
    // import. The next client needs the original methods on all three views.
    unsafe extern "system" fn first(iid: *const u128, out: *mut usize) -> i32 {
        let ptr = FIXTURE.with(Cell::get);
        if ptr.is_null() || unsafe { *iid } != FACTORY_ID {
            return UNSUPPORTED;
        }
        unsafe {
            let host = &*ptr;
            let owner = host.current().factory;
            out.write(owner);
            let methods = *(owner as *const *mut usize);
            methods.add(4).write(44);
            methods.add(10).write(1010);
            let t = host.tables(owner);
            (t.queues as *mut usize).add(3).write(33);
            (t.files as *mut usize).add(2).write(22);
            AtomicUsize::from_ptr(host.slot as *mut usize).store(host.get, Ordering::Release);
        }
        0
    }
    #[test]
    fn one_shot_provider_preserves_public_interfaces() {
        let mut layout = Box::new(Layout {
            factory: std::array::from_fn(|i| i),
            file: [2; 8],
            queue: [3; 16],
            factory_object: [0; 3],
        });
        layout.factory_object[0] = layout.factory.as_ptr() as usize;
        for wrapped in [true, false] {
            let get = factory as *const () as usize;
            let slot = AtomicUsize::new(if wrapped {
                first as *const () as usize
            } else {
                get
            });
            let host = Provider {
                slot: slot.as_ptr() as usize,
                get,
                submit: 3,
                early: layout.bootstrap(),
                public: layout.tables(),
                watcher: layout.bootstrap(),
                ready: AtomicBool::new(false),
                baseline: AtomicUsize::new(0),
            };
            FIXTURE.with(|v| v.set(&host));
            unsafe { finish_bootstrap(&host) };
            FIXTURE.with(|v| v.set(std::ptr::null()));
            assert_eq!(slot.load(Ordering::Acquire), get);
            let public = host.current();
            assert_eq!(public.factory, layout.tables().factory);
            assert_ne!(public.factory, host.early.factory);
            let early = host.tables(host.early.factory);
            unsafe {
                assert_eq!(method(public.factory, 4), 4);
                assert_eq!(method(public.factory, 10), 10);
                assert_eq!(*(public.queues as *const usize).add(3), 3);
                assert_eq!(*(public.files as *const usize).add(2), 2);
                assert_eq!(method(early.factory, 4), if wrapped { 44 } else { 4 });
                assert_eq!(method(early.factory, 10), if wrapped { 1010 } else { 10 });
                assert_eq!(
                    *(early.queues as *const usize).add(3),
                    if wrapped { 33 } else { 3 }
                );
                assert_eq!(
                    *(early.files as *const usize).add(2),
                    if wrapped { 22 } else { 2 }
                );
            }
        }
    }

    unsafe extern "system" fn replace(q: usize, r: *const Request) {
        let mut copy = unsafe { *r };
        copy.options = MEMORY;
        copy.source = b"view".as_ptr() as usize;
        copy.source_size = if q == 1 { 3 } else { 4 };
        if q == 2 {
            copy.destination = 0;
        }
        unsafe { enqueue(q, &copy) };
    }
    #[test]
    fn memory_only_exact_destination_and_size() {
        let mut out = [0u8; 4];
        let req = Request {
            options: ZLIB,
            destination: out.as_mut_ptr() as usize,
            destination_size: 4,
            ..Default::default()
        };
        let mut c = Client {
            factory: 0,
            open,
            queue: 0,
            enqueue,
        };
        assert!(!dispatch(&c, req, &mut out));
        c.enqueue = replace;
        for i in [1, 2] {
            c.queue = i;
            assert!(!dispatch(&c, req, &mut out));
            assert_eq!(out, [0; 4]);
        }
        c.queue = 0;
        assert!(dispatch(&c, req, &mut out));
        assert_eq!(&out, b"view");
        assert!(RESULT.with(|s| s.get().is_none()));
    }

    // A title watcher as such mods are: its wrapper edits the tables of whatever the factory hands out, in place, and hands out the same.
    static WRAPPED: AtomicUsize = AtomicUsize::new(0);
    unsafe extern "system" fn made(owner: usize, _: *const u8, _: *const u8, out: *mut usize) -> i32 {
        let host = unsafe { &*FIXTURE.with(Cell::get) };
        unsafe { object(host.tables(owner).queues, out) }
    }
    unsafe extern "system" fn wrapper(_: *const u128, out: *mut usize) -> i32 {
        let ptr = FIXTURE.with(Cell::get);
        unsafe {
            let host = &*ptr;
            let factory = if WATCHING.get() { host.watcher.factory } else { host.current().factory };
            out.write(factory);
            let methods = *(factory as *const *mut usize);
            methods.add(4).write(open as *const () as usize);
            methods.add(10).write(made as *const () as usize);
            (host.tables(factory).queues as *mut usize).add(3).write(replace as *const () as usize);
        }
        WRAPPED.fetch_add(1, Ordering::SeqCst);
        0
    }

    #[test]
    fn a_title_watcher_connects_only_once_it_wraps_and_edits_tables_of_its_own() {
        let mut layout = Box::new(Layout {
            factory: std::array::from_fn(|i| i),
            file: [2; 8],
            queue: [3; 16],
            factory_object: [0; 3],
        });
        layout.factory_object[0] = layout.factory.as_ptr() as usize;
        let get = factory as *const () as usize;
        let import = AtomicUsize::new(get);
        let host = Provider {
            slot: import.as_ptr() as usize,
            get,
            submit: 3,
            early: layout.bootstrap(),
            public: layout.tables(),
            watcher: layout.bootstrap(),
            ready: AtomicBool::new(true),
            baseline: AtomicUsize::new(0),
        };
        FIXTURE.with(|v| v.set(&host));
        let wrapped_before = WRAPPED.load(Ordering::SeqCst);
        let slot = OnceLock::new();
        // No title watcher: a changed import is nobody's.
        import.store(wrapper as *const () as usize, Ordering::Release);
        assert!(connect_watcher(&host, &slot).is_none());
        // A watcher that has not wrapped yet is asked again later.
        import.store(get, Ordering::Release);
        unsafe { arm_watcher(&host, false) };
        assert!(connect_watcher(&host, &slot).is_none());
        assert!(slot.get().is_none());
        import.store(wrapper as *const () as usize, Ordering::Release);
        let client = connect_watcher(&host, &slot).unwrap();
        assert_eq!(client.factory, host.watcher.factory);
        assert!(!WATCHING.get());
        assert!(connect_watcher(&host, &slot).is_some());
        assert_eq!(WRAPPED.load(Ordering::SeqCst) - wrapped_before, 1);
        unsafe {
            for tables in [host.public, host.early] {
                assert_eq!(method(tables.factory, 4), 4);
                assert_eq!(method(tables.factory, 10), 10);
                assert_eq!(*(tables.queues as *const usize).add(3), 3);
            }
        }
        FIXTURE.with(|v| v.set(std::ptr::null()));
    }

    #[test]
    fn early_wrapping_data_rpf_proxy_connects_without_clobbering_ttpf_clients() {
        let mut layout = Box::new(Layout {
            factory: std::array::from_fn(|i| i),
            file: [2; 8],
            queue: [3; 16],
            factory_object: [0; 3],
        });
        layout.factory_object[0] = layout.factory.as_ptr() as usize;
        let get = factory as *const () as usize;
        let import = AtomicUsize::new(wrapper as *const () as usize);
        let host = Provider {
            slot: import.as_ptr() as usize,
            get,
            submit: 3,
            early: layout.bootstrap(),
            public: layout.tables(),
            watcher: layout.bootstrap(),
            ready: AtomicBool::new(true),
            baseline: AtomicUsize::new(0),
        };
        FIXTURE.with(|v| v.set(&host));
        let client_slot = OnceLock::new();
        let watcher_slot = OnceLock::new();
        // Proxy already wrapped the IAT slot before connect()/watch(), editing tables in place.
        assert!(!unsafe { connect_client(&host, &client_slot) });
        assert!(client_slot.get().is_none());
        unsafe { arm_watcher(&host, client_slot.get().is_some()) };
        assert_eq!(host.baseline.load(Ordering::Acquire), get);
        let watcher = connect_watcher(&host, &watcher_slot).unwrap();
        assert_eq!(watcher.factory, host.watcher.factory);
        assert!(!WATCHING.get());

        // A persistent `.ttpf` client that supplies its own factory object stays as the baseline.
        let mut custom = Box::new(Layout {
            factory: std::array::from_fn(|i| i),
            file: [2; 8],
            queue: [3; 16],
            factory_object: [0; 3],
        });
        static CUSTOM_QUEUE_TABLE: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "system" fn custom_make(_: usize, _: *const u8, _: *const u8, out: *mut usize) -> i32 {
            unsafe { object(CUSTOM_QUEUE_TABLE.load(Ordering::Acquire), out) }
        }
        custom.factory[4] = open as *const () as usize;
        custom.factory[10] = custom_make as *const () as usize;
        custom.queue[3] = replace as *const () as usize;
        custom.factory_object[0] = custom.factory.as_ptr() as usize;
        CUSTOM_QUEUE_TABLE.store(custom.queue.as_ptr() as usize, Ordering::Release);
        static CUSTOM_FACTORY: AtomicUsize = AtomicUsize::new(0);
        CUSTOM_FACTORY.store(custom.factory_object.as_ptr() as usize, Ordering::Release);
        unsafe extern "system" fn custom_get(_: *const u128, out: *mut usize) -> i32 {
            unsafe { out.write(CUSTOM_FACTORY.load(Ordering::Acquire)) };
            0
        }
        import.store(custom_get as *const () as usize, Ordering::Release);
        let ttpf_slot = OnceLock::new();
        let watcher_slot_2 = OnceLock::new();
        assert!(unsafe { connect_client(&host, &ttpf_slot) });
        assert!(ttpf_slot.get().is_some());
        unsafe { arm_watcher(&host, ttpf_slot.get().is_some()) };
        assert_eq!(host.baseline.load(Ordering::Acquire), custom_get as *const () as usize);
        assert!(connect_watcher(&host, &watcher_slot_2).is_none());
        // A later `data.rpf` wrapper installed on top of the `.ttpf` client still connects.
        import.store(wrapper as *const () as usize, Ordering::Release);
        assert_eq!(connect_watcher(&host, &watcher_slot_2).unwrap().factory, host.watcher.factory);
        FIXTURE.with(|v| v.set(std::ptr::null()));
    }

    #[test]
    fn a_title_watcher_hears_only_of_data_rpf() {
        for name in ["data.rpf", "game:\\data.rpf", "platform:/data.rpf", "xg:data.rpf"] {
            assert!(watched_file(name), "{name}");
        }
        for name in ["mydata.rpf", "data.rpf.bak", "game:\\data.rpf\\x.ttpf", "ttdb_ui.ttpf"] {
            assert!(!watched_file(name), "{name}");
        }
    }
}
