//! The engine's own functions that asked the console's controller library, answered here.
//!
//! The engine keeps a book of the pads (who holds which, which are free), four pad objects that read the pads of one player each, and a
//! keyboard. The book stays the engine's. It is given one entry, the pad that all pads, keys and mouse of this PC are together: it has a name and
//! no device behind it, which the engine's own code copes with everywhere. An external GameInput hook can supply that frame's readings.
//!
//! What they answer was read as the frame began ([`crate::frame`]): the keyboard is the first thing the engine asks for in a frame.

use std::cell::Cell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, Once, PoisonError};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};

use crate::gameinput_shim::{self, GAMEPAD_KIND, GameInputGamepadState, GameInputKeyState, KEYBOARD_KIND, S_OK};
use crate::keys::Keys;
use crate::pad;
use crate::{feedback, frame, rumble, vibration};

/// The resolved IAT address. Zero unless the mod loader bound it before loading libraries.
static GAME_INPUT_SLOT: AtomicUsize = AtomicUsize::new(0);

/// Give mods a real GameInputCreate to chain before the rest of the imports are filled.
///
/// # Safety
/// `slot` is the aligned, readable GameInput.dll ordinal 1 import of the verified
/// title, mapped for the life of the process. No title or mod code runs yet.
pub unsafe fn bind_gameinput(slot: *mut usize) -> std::io::Result<()> {
    use windows_sys::Win32::System::Memory::{PAGE_READWRITE, VirtualProtect};
    let mut old = 0;
    // SAFETY: the loader verified the slot and no other thread is using it yet.
    unsafe {
        if VirtualProtect(slot.cast(), size_of::<usize>(), PAGE_READWRITE, &mut old) == 0 {
            return Err(std::io::Error::last_os_error());
        }
        slot.write(gameinput_shim::game_input_create as *const () as usize);
        if VirtualProtect(slot.cast(), size_of::<usize>(), old, &mut old) == 0 {
            tracing::warn!(error = %std::io::Error::last_os_error(), "input: could not restore GameInput slot protection");
        }
    }
    GAME_INPUT_SLOT.store(slot as usize, std::sync::atomic::Ordering::Release);
    Ok(())
}

pub(crate) fn game_input_slot_fn() -> Option<usize> {
    let addr = GAME_INPUT_SLOT.load(std::sync::atomic::Ordering::Acquire);
    if addr == 0 {
        return None;
    }
    // SAFETY: bind_gameinput records only a process-lifetime, pointer-aligned
    // IAT entry. Read it afresh since mods may install their hook later.
    Some(unsafe { (*(addr as *const AtomicUsize)).load(Relaxed) })
}

/// The frame thread owns the factory's reference. Cache a failed creation too,
/// so a broken hook doesn't cause a retry and a warning on every frame.
fn external_gameinput(factory: usize) -> Option<usize> {
    thread_local! {
        static CACHED: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
    }
    let (previous, obj) = CACHED.get();
    if previous == factory {
        return (obj != 0).then_some(obj);
    }
    type Create = unsafe extern "system" fn(*mut usize) -> i32;
    let mut input = 0;
    // SAFETY: only the replacement of the verified GameInputCreate slot is called.
    let hr = unsafe { std::mem::transmute::<usize, Create>(factory)(&mut input) };
    if hr != S_OK || input == 0 {
        tracing::warn!(hr, "input: external GameInputCreate failed, using host readings");
        input = 0;
    } else {
        tracing::info!("input: bridging external GameInputCreate hook at {factory:#x}");
    }
    CACHED.set((factory, input));
    if obj != 0 {
        // SAFETY: the previous factory gave us one reference.
        unsafe { release(obj) };
    }
    (input != 0).then_some(input)
}

/// # Safety
/// A live COM interface with the indicated method in its vtable.
unsafe fn method(object: usize, offset: usize) -> Option<usize> {
    // SAFETY: each GameInput interface starts with its table of function pointers.
    let table = unsafe { *(object as *const *const usize) };
    if table.is_null() {
        return None;
    }
    let function = unsafe { *table.add(offset / size_of::<usize>()) };
    (function != 0).then_some(function)
}

unsafe fn release(object: usize) {
    type Release = unsafe extern "system" fn(usize) -> u32;
    // SAFETY: IUnknown::Release, on an interface we own a reference to.
    if let Some(address) = unsafe { method(object, 0x10) } {
        unsafe { std::mem::transmute::<usize, Release>(address)(object) };
    }
}

struct ExternalReading(usize);

impl Drop for ExternalReading {
    fn drop(&mut self) {
        // SAFETY: GetCurrentReading gave us one reference.
        unsafe { release(self.0) };
    }
}

impl ExternalReading {
    unsafe fn current(input: usize, kind: u32) -> Option<Self> {
        type GetCurrent = unsafe extern "system" fn(usize, u32, usize, *mut usize) -> i32;
        // SAFETY: IGameInput::GetCurrentReading with no device filter.
        unsafe {
            let get: GetCurrent = std::mem::transmute(method(input, 0x20)?);
            let mut reading = 0;
            if get(input, kind, 0, &mut reading) == S_OK && reading != 0 {
                return Some(Self(reading));
            }
        }
        None
    }

    fn keys(&self) -> Option<Keys> {
        type Count = unsafe extern "system" fn(usize) -> u32;
        type GetKeys = unsafe extern "system" fn(usize, u32, *mut GameInputKeyState) -> u32;
        // SAFETY: IGameInputReading::GetKeyCount and GetKeyState. Bound both
        // the request and the reported length by the number of virtual keys.
        unsafe {
            let count: Count = std::mem::transmute(method(self.0, 0x70)?);
            let get: GetKeys = std::mem::transmute(method(self.0, 0x78)?);
            let n = count(self.0).min(256);
            if n == 0 {
                return Some(Keys::default());
            }
            let mut buf = [GameInputKeyState::default(); 256];
            let got = get(self.0, n, buf.as_mut_ptr()).min(n);
            Some(buf[..got as usize].iter().map(|key| key.virtual_key).collect())
        }
    }

    fn pad(&self) -> Option<pad::PadState> {
        type GetPad = unsafe extern "system" fn(usize, *mut GameInputGamepadState) -> bool;
        // SAFETY: IGameInputReading::GetGamepadState with space for the complete state.
        unsafe {
            let get: GetPad = std::mem::transmute(method(self.0, 0xb0)?);
            let mut state = GameInputGamepadState::default();
            get(self.0, &mut state).then(|| gameinput_shim::gameinput_to_pad(&state))
        }
    }
}

/// Poll only the gamepad from an external GameInput hook (e.g. an input mod without a physical pad).
fn external_pad_buttons() -> Option<u32> {
    let factory = game_input_slot_fn().filter(|&f| gameinput_shim::is_external_hook_fn(f))?;
    let input = external_gameinput(factory)?;
    // SAFETY: the factory returned a live IGameInput interface.
    unsafe { ExternalReading::current(input, GAMEPAD_KIND) }
        .and_then(|reading| reading.pad())
        .map(|pad| pad.buttons)
}

/// Poll once on the frame thread, before the pause menu takes its share.
/// A mod may supply only one device. The other keeps its host reading.
/// A mod that wraps the shim's methods in place leaves the slot ours: then the shim's factory is called, and the reads go through the mod.
pub(crate) fn external_readings() -> Option<(Option<Keys>, Option<pad::PadState>)> {
    let factory = game_input_slot_fn().filter(|&f| f != 0 && (gameinput_shim::is_external_hook_fn(f) || gameinput_shim::shim_wrapped()))?;
    let input = external_gameinput(factory)?;
    // SAFETY: the factory returned a live IGameInput interface.
    unsafe {
        let keys = ExternalReading::current(input, KEYBOARD_KIND).and_then(|reading| reading.keys());
        let pad = ExternalReading::current(input, GAMEPAD_KIND).and_then(|reading| reading.pad());
        Some((keys, pad))
    }
}

/// Where the program is mapped.
static BASE: AtomicUsize = AtomicUsize::new(0);

fn at(rva: usize) -> usize {
    BASE.load(Relaxed) + rva
}

/// One of the engine's functions, as it is called.
macro_rules! engine {
    ($($(#[$doc:meta])* $name:ident($($arg:ty),*) $(-> $out:ty)? = $rva:literal;)*) => {
        $($(#[$doc])* const $name: Call<unsafe extern "system" fn($($arg),*) $(-> $out)?> = Call { rva: $rva, kind: std::marker::PhantomData };)*
    };
}

struct Call<F> {
    rva: usize,
    kind: std::marker::PhantomData<F>,
}

impl<F: Copy> Call<F> {
    fn get(&self) -> F {
        const { assert!(size_of::<F>() == size_of::<usize>()) }
        let address = at(self.rva);
        // SAFETY: only the table below makes these, each with the signature its function has in the program whose bytes `install` compared.
        unsafe { std::mem::transmute_copy(&address) }
    }
}

type Object = *mut u8;

engine! {
    // The book.
    BOOK_PREPARE(Object) = 0x592_5920;
    BOOK_REMEMBERED_ROOM(Object, u32) = 0x592_59E0;
    /// The service that says when the user changes, and how one begins and ends listening to it.
    USERS() -> usize = 0x592_5880;
    USERS_BEGIN(usize, Object, usize, Object) = 0x55D_CD58;
    USERS_END(usize, u8) = 0x55D_E904;
    /// A pad came (1) or left (0).
    BOOK_PAD_CHANGED(Object, *mut Entry, u32) = 0x221_1DA0;
    BOOK_SLOT(Object, u32) -> *const Slot = 0x29_9030;
    ENTRY_IS_ONE(*const Entry) -> bool = 0x6A_EC10;
    ENTRY_MAKE(*mut Entry, usize) = 0x221_1D10;
    ENTRY_COPY(*mut Entry, *const Entry) = 0x221_1310;
    ENTRY_NONE(*mut Entry) = 0x6A_EF40;
    LIST_ADD(*mut u8, *const Entry) = 0x221_16B0;
    // A pad object.
    PAD_SET_THERE(Object, u32) = 0x1BC_F170;
    PAD_SET_BUTTON(Object, u32, u32) = 0x439_EEB0;
    /// A trigger: how far it is pulled, and the parts at its rest and at its end that do not count.
    PAD_SET_TRIGGER(Object, u32, f32, f32, f32) = 0x439_EEF0;
    PAD_SET_LEFT_STICK(Object, f32, f32) = 0x1F_EC90;
    PAD_SET_RIGHT_STICK(Object, f32, f32) = 0x20C_D2B0;
    /// A setting, or what overrides it unless that is below zero.
    PAD_SETTING(f32, f32) -> f32 = 0x1F_ED20;
    PAD_SET_SHAKING(Object, u32) = 0x53_8E30;
    /// The level of a motor to zero; 1: that is a change the pad must hear of.
    PAD_REST_LOW(Object, u8) = 0x439_EE30;
    PAD_REST_HIGH(Object, u8) = 0x439_EE50;
}

/// What the user service calls when the user changes.
const ON_USER: usize = 0x221_1C80;
/// The book.
const BOOK: usize = 0x9AB_3020;
/// Somebody the engine tells when a pad object finds or loses its pad: the function, and what it wants with it.
const TELL: usize = 0x9AB_1CD8;
const TELL_WHOM: usize = 0x9AB_1CD0;
/// The two key tables, of 256 bytes each, and which of them holds.
const KEY_TABLES: usize = 0x9AB_17E8;
const KEY_TABLE: usize = 0x9AB_1AE8;
/// The settings' manager is the second word of what this points to.
const SETTINGS: usize = 0xAAD_3CE0;
/// "Vibration & Haptics Strength" in the manager, 0 to 10.
const STRENGTH: usize = 0xA78;

/// An entry of the book: a pad's name, the device behind it (none here), and a lock the engine takes to read them.
#[repr(C, align(8))]
struct Entry {
    name: [u8; 32],
    device: usize,
    lock: [u8; 0x20],
}
const _: () = assert!(size_of::<Entry>() == 0x48);

/// A slot of the book: a player and the pads in his hands.
#[repr(C)]
struct Slot {
    _user: [u8; 0x24],
    pads: u32,
    entries: *const Entry,
}
const _: () = assert!(std::mem::offset_of!(Slot, entries) == 0x28);

/// The name of our pad. Any would do that is not empty.
const NAME: [u8; 32] = {
    let mut name = [0; 32];
    (name[0], name[1], name[2], name[3], name[31]) = (b'l', b'a', b'r', b'p', 1);
    name
};

// Where a pad object keeps what is read here.
mod field {
    pub(super) const TOLD_THERE: usize = 0x28;
    pub(super) const SLOT: usize = 0x2C;
    pub(super) const BUTTONS: usize = 0x30;
    pub(super) const BUTTONS_BEFORE: usize = 0x34;
    /// For each trigger the part at its rest that does not count and what overrides that, and the same for its end.
    pub(super) const TRIGGER_PARTS: [[usize; 4]; 2] = [[0x270, 0x480, 0x398, 0x488], [0x304, 0x484, 0x42C, 0x48C]];
    pub(super) const THERE: usize = 0x45C;
    pub(super) const SHAKE_CHANGED: usize = 0x460;
    pub(super) const CAN_SHAKE: usize = 0x46C;
    pub(super) const HIGH_MOTOR: usize = 0x490;
    pub(super) const LOW_MOTOR: usize = 0x494;
    pub(super) const STICKS: usize = 0x498;
    pub(super) const PRESSED: usize = 0x4A8;
    /// In its table of functions: puts everything to rest.
    pub(super) const REST: usize = 0x70;
}

/// The engine's numbers for the buttons, in the order it is told of them.
const BUTTONS: [(u32, u32); 14] = [
    (2, pad::LEFT_SHOULDER),
    (3, pad::RIGHT_SHOULDER),
    (4, pad::Y),
    (5, pad::B),
    (6, pad::A),
    (7, pad::X),
    (8, pad::VIEW),
    (9, pad::LEFT_STICK),
    (0xA, pad::RIGHT_STICK),
    (0xB, pad::MENU),
    (0xC, pad::UP),
    (0xD, pad::RIGHT),
    (0xE, pad::DOWN),
    (0xF, pad::LEFT),
];

/// The book begins: it prepares itself, listens to the user service, and is given our pad.
unsafe extern "system" fn begin_book(book: Object) {
    // SAFETY: what the engine's function did with its own object, up to the library.
    unsafe {
        BOOK_PREPARE.get()(book);
        book.add(0x662).write(0);
        let remembered = book.add(0x5B8);
        if remembered.cast::<u32>().read() <= 3 {
            BOOK_REMEMBERED_ROOM.get()(remembered, 4);
        }
        USERS_BEGIN.get()(USERS.get()(), book, at(ON_USER), book.add(0x550));
        let mut entry = std::mem::MaybeUninit::<Entry>::uninit();
        ENTRY_MAKE.get()(entry.as_mut_ptr(), 0);
        (*entry.as_mut_ptr()).name = NAME;
        BOOK_PAD_CHANGED.get()(book, entry.as_mut_ptr(), 1);
    }
}

/// The book ends: it no longer listens to the user service. What it holds goes with it.
unsafe extern "system" fn end_book(book: Object) {
    // SAFETY: the engine's own object; the token is the one its beginning was given.
    unsafe { USERS_END.get()(book.add(0x550).cast::<usize>().read(), 1) }
}

/// Which of `count` entries are gamepads: every one there is.
unsafe extern "system" fn keep_gamepads(count: u32, entries: *const Entry, out: *mut u8) {
    for i in 0..count as usize {
        // SAFETY: the engine's list of so many entries, and its list for the answer.
        unsafe {
            let entry = entries.add(i);
            if ENTRY_IS_ONE.get()(entry) {
                LIST_ADD.get()(out, entry);
            }
        }
    }
}

/// One-shot flag set when Fast Startup confirms the account screen without a physical button press,
/// so the next [`pressed_free_pad`] poll binds our virtual pad to Player 0 and avoids the
/// "CONTROLLER DISCONNECTED" screen once the first load finishes.
static AUTO_CLAIM_PAD: AtomicBool = AtomicBool::new(false);

pub(crate) fn claim_virtual_pad() {
    AUTO_CLAIM_PAD.store(true, std::sync::atomic::Ordering::Release);
}

/// The first of the free pads that was pressed or let go, for the engine to give to a player; an empty entry without one.
unsafe extern "system" fn pressed_free_pad(book: Object, out: *mut Entry, count: u32, entries: *const Entry) -> *mut Entry {
    let read = frame::shown();
    // An input mod plays through a pad of its own, and there may be no other one: a press on that counts too. (Without it the player never got a
    // pad, and what such a mod does through its triggers, shooting on foot for one, did nothing.)
    // Its buttons as they were last and are now; like ours, what was before is the last that was another.
    static MODS: Mutex<(u32, u32)> = Mutex::new((0, 0));
    let now = external_pad_buttons();
    let mods = {
        let mut mods = MODS.lock().unwrap_or_else(PoisonError::into_inner);
        match now {
            None => *mods = (0, 0),
            Some(now) if now != mods.1 => *mods = (mods.1, now),
            Some(_) => {}
        }
        *mods
    };
    let both = [(read.before, read.pad.buttons), mods];
    let auto_claim = AUTO_CLAIM_PAD.load(std::sync::atomic::Ordering::Acquire);
    // SAFETY: the engine's book, its list of so many entries, and its room for one.
    unsafe {
        let any = book.add(0x661).read() != 0;
        // (Else one that was let go; the triangle, or Y, may be down still.)
        let pressed = auto_claim
            || both.iter().any(|&(before, now)| if any { now != 0 } else { before != now && now & !pad::Y == 0 });
        let found = (0..count as usize).map(|i| entries.add(i)).find(|&entry| pressed && ENTRY_IS_ONE.get()(entry));
        match found {
            Some(entry) => {
                if auto_claim {
                    AUTO_CLAIM_PAD.store(false, std::sync::atomic::Ordering::Release);
                }
                ENTRY_COPY.get()(out, entry);
            }
            None => ENTRY_NONE.get()(out),
        }
    }
    out
}

/// Whether the player of pad object `pad` holds a pad.
///
/// # Safety
/// `pad` is one of the engine's four.
unsafe fn has_pad(pad: Object) -> bool {
    // SAFETY: the engine's own object and book. A slot is one of the book's, which stay where they are.
    unsafe {
        let slot = BOOK_SLOT.get()(at(BOOK) as Object, pad.add(field::SLOT).cast::<u32>().read());
        !slot.is_null() && (0..(*slot).pads as usize).any(|i| ENTRY_IS_ONE.get()((*slot).entries.add(i)))
    }
}

/// The five calls in the engine's own pad update that TrueKeys turns to itself, one for each function; the other thirteen buttons' are the same.
mod pad_calls {
    pub(super) const BUTTON: usize = 0x7A_4339;
    pub(super) const TRIGGERS: [usize; 2] = [0x7A_4494, 0x7A_44DD];
    pub(super) const LEFT_STICK: usize = 0x7A_4671;
    pub(super) const RIGHT_STICK: usize = 0x7A_4689;

    pub(super) const SLOT_BUTTON: usize = 0;
    pub(super) const SLOT_TRIGGERS: [usize; 2] = [1, 2];
    pub(super) const SLOT_LEFT_STICK: usize = 3;
    pub(super) const SLOT_RIGHT_STICK: usize = 4;
}

/// Snapshot of TrueKeys's redirected targets for [`pad_calls`], published with `Release`
/// once TrueKeys has finished patching them (at startup or after its first `LOOKUP_CALL`)
/// so [`through`] never reads live code bytes concurrently with TrueKeys's patcher.
static PAD_CALL_TARGETS: [AtomicUsize; 5] = [const { AtomicUsize::new(0) }; 5];

/// Where the call (`E8`) `code` at `address` goes; `None` if it is none.
fn called(address: usize, code: [u8; 5]) -> Option<usize> {
    let [0xE8, distance @ ..] = code else { return None };
    Some(address.wrapping_add(5).wrapping_add_signed(i32::from_le_bytes(distance) as isize))
}

/// Reads the five [`pad_calls`] sites once (on startup or immediately after TrueKeys's
/// `LOOKUP_CALL` returns) and publishes any redirected targets for [`through`].
/// Returns `true` if at least one site has been redirected away from the game's own function.
pub fn refresh_truekeys_pad_calls() -> bool {
    if !crate::truekeys() || BASE.load(Relaxed) == 0 {
        return false;
    }
    let sites = [
        (pad_calls::BUTTON, PAD_SET_BUTTON.rva),
        (pad_calls::TRIGGERS[0], PAD_SET_TRIGGER.rva),
        (pad_calls::TRIGGERS[1], PAD_SET_TRIGGER.rva),
        (pad_calls::LEFT_STICK, PAD_SET_LEFT_STICK.rva),
        (pad_calls::RIGHT_STICK, PAD_SET_RIGHT_STICK.rva),
    ];
    let mut any_turned = false;
    for (slot, (site, own_rva)) in sites.into_iter().enumerate() {
        // SAFETY: five bytes of the mapped program's code, read outside concurrent patching.
        let code = unsafe { (at(site) as *const [u8; 5]).read_unaligned() };
        let redirected = called(at(site), code).filter(|&target| target != at(own_rva)).unwrap_or(0);
        if redirected != 0 {
            any_turned = true;
        }
        PAD_CALL_TARGETS[slot].store(redirected, std::sync::atomic::Ordering::Release);
    }
    if any_turned {
        static ITS: std::sync::Once = std::sync::Once::new();
        ITS.call_once(|| tracing::info!("pads: TrueKeys gets the pad before the game"));
    }
    any_turned
}

/// `function`, or with TrueKeys whatever cached target was resolved for `slot` in [`PAD_CALL_TARGETS`].
/// Our [`update_pad`] stands in for the function those calls are in, so TrueKeys would never see a pad:
/// neither drop what a host makes of the keys, nor press its own buttons, nor notice a controller.
///
/// # Safety
/// The engine is installed, and `slot` corresponds to `function` in [`pad_calls`].
unsafe fn through<F: Copy>(function: Call<F>, slot: usize) -> F {
    const { assert!(size_of::<F>() == size_of::<usize>()) }
    if crate::truekeys() {
        let target = PAD_CALL_TARGETS[slot].load(std::sync::atomic::Ordering::Acquire);
        if target != 0 {
            // SAFETY: a call of that function, or of what a mod put in its place, with the same signature.
            return unsafe { std::mem::transmute_copy(&target) };
        }
    }
    function.get()
}

/// A pad object reads its pad, once a frame, and has it shake.
unsafe extern "system" fn update_pad(pad: Object) {
    // SAFETY: one of the engine's four pad objects, on the engine's thread for them; the fields and calls are those of its own function.
    unsafe {
        let word = |offset: usize| pad.add(offset).cast::<u32>();
        let level = |offset: usize| pad.add(offset).cast::<f32>().read();
        word(field::BUTTONS_BEFORE).write(word(field::BUTTONS).read());
        word(field::BUTTONS).write(0);

        let there = has_pad(pad);
        PAD_SET_THERE.get()(pad, there.into());
        let tell = *(at(TELL) as *const usize);
        if tell != 0 && pad.add(field::TOLD_THERE).read() != u8::from(there) {
            let whom = *(at(TELL_WHOM) as *const usize);
            if whom != 0 {
                std::mem::transmute::<usize, unsafe extern "system" fn(usize, u32)>(tell)(whom, there.into());
            } else {
                std::mem::transmute::<usize, unsafe extern "system" fn(u32)>(tell)(there.into());
            }
            pad.add(field::TOLD_THERE).write(there.into());
        }

        if there {
            let read = frame::shown().pad;
            let set_button = through(PAD_SET_BUTTON, pad_calls::SLOT_BUTTON);
            for (number, button) in BUTTONS {
                set_button(pad, number, read.buttons & button);
            }
            for (number, pull) in [read.left_trigger, read.right_trigger].into_iter().enumerate() {
                let [rest, rest_over, end, end_over] = field::TRIGGER_PARTS[number].map(level);
                let (rest, end) = (PAD_SETTING.get()(rest, rest_over), PAD_SETTING.get()(end, end_over));
                through(PAD_SET_TRIGGER, pad_calls::SLOT_TRIGGERS[number])(pad, number as u32, pull, rest, end);
            }
            let sticks = [read.left_x, -read.left_y, read.right_x, -read.right_y];
            pad.add(field::STICKS).cast::<[f32; 4]>().write_unaligned(sticks);
        }

        // The engine sets the motors' levels anew in every frame that wants them, and says when the pad must hear of it.
        if pad.add(field::CAN_SHAKE).read() == 1 {
            let shaking = [field::HIGH_MOTOR, field::LOW_MOTOR].into_iter().any(|motor| level(motor).abs() >= 1e-6);
            PAD_SET_SHAKING.get()(pad, shaking.into());
            if pad.add(field::SHAKE_CHANGED).read() == 1 {
                pad.add(field::SHAKE_CHANGED).write(0);
                if there {
                    // (Its two trigger levels are zero in the engine's own code.)
                    let [low, high, ..] = vibration::game_levels([level(field::LOW_MOTOR), level(field::HIGH_MOTOR), 0.0, 0.0]);
                    rumble::set(low, high);
                }
            }
            PAD_REST_LOW.get()(pad, 0);
            PAD_REST_HIGH.get()(pad, 0);
        }

        if pad.add(field::THERE).read() == 1 {
            word(field::BUTTONS).write(word(field::PRESSED).read());
            through(PAD_SET_LEFT_STICK, pad_calls::SLOT_LEFT_STICK)(pad, level(field::STICKS), level(field::STICKS + 4));
            through(PAD_SET_RIGHT_STICK, pad_calls::SLOT_RIGHT_STICK)(pad, level(field::STICKS + 8), level(field::STICKS + 12));
        } else {
            let functions = pad.cast::<usize>().read();
            let rest = *((functions + field::REST) as *const usize);
            std::mem::transmute::<usize, unsafe extern "system" fn(Object)>(rest)(pad);
        }
    }
}

/// A pad object has its pad stop shaking.
unsafe extern "system" fn stop_shaking(pad: Object) {
    // SAFETY: one of the engine's four pad objects.
    if unsafe { has_pad(pad) } {
        rumble::set(0.0, 0.0);
    }
}

/// Which kind of pad: the newest of the console's own, the one with every effect. The engine picks its pictures of a pad by it, and what
/// is on the screen instead is chosen in [`crate::prompts`].
extern "system" fn kind_of_pad(_pad: Object) -> u32 {
    5
}

/// The keyboard's beginning and its library. Its tables are empty already.
extern "system" fn begin_keyboards() {}

/// How many keyboards there are.
extern "system" fn keyboards() -> u32 {
    1
}

/// The first thing of a frame: everything is read, and the keys are put where the engine looks for them.
unsafe extern "system" fn read_keyboards() {
    let keys = catch_unwind(AssertUnwindSafe(|| {
        // SAFETY: the engine's memory, which its own thread may read here.
        if let Some(strength) = unsafe { strength() } {
            feedback::set_strength(strength);
        }
        frame::next()
    }))
    .unwrap_or_else(|_| {
        static ONCE: Once = Once::new();
        ONCE.call_once(|| tracing::error!("input: a frame could not be read; in such a frame nothing is pressed"));
        frame::nothing()
    });
    // SAFETY: on the engine's thread for the keyboard.
    unsafe { put_keys(keys) }
}

/// Shows the engine the keys that are down.
///
/// # Safety
/// On the one thread that does so.
unsafe fn put_keys(keys: Keys) {
    // SAFETY: the engine's two tables and its number of the one that holds. Only this function writes them, and the engine's readers take the
    // number first; so the other table is filled, then the number says so.
    unsafe {
        let holds = AtomicU32::from_ptr(at(KEY_TABLE) as *mut u32);
        let next = (holds.load(Relaxed) ^ 1) & 1;
        let table = (at(KEY_TABLES) as *mut [u8; 256]).add(next as usize);
        let mut down = [0; 256];
        for key in keys.iter() {
            down[usize::from(key_number(key))] = 0x80;
        }
        table.write(down);
        holds.store(next, std::sync::atomic::Ordering::Release);
    }
}

/// The engine's number for a virtual key. It has its own for the pad of digits, of which only the middle one differs when the digits are off.
fn key_number(vk: u8) -> u8 {
    if vk == 0x0C { 0x65 } else { vk }
}

/// The strength the player set for the pad's effects, once there are settings.
///
/// # Safety
/// On the thread that may read the engine's settings.
unsafe fn strength() -> Option<u32> {
    // SAFETY: the holder and the manager are made once and stay; before that the words are null.
    unsafe {
        let holder = (*(at(SETTINGS) as *const *const usize)).as_ref()? as *const usize;
        let manager = (*holder.add(1) as *const u8).as_ref()? as *const u8;
        Some(manager.add(STRENGTH).cast::<u32>().read())
    }
}

/// A function of the engine's that one of ours replaces.
pub(crate) struct Replaced {
    pub(crate) rva: usize,
    /// The whole instructions it begins with.
    pub(crate) entry: &'static [u8],
    ours: usize,
}

pub(crate) fn replaced() -> [Replaced; 10] {
    let function = |rva, entry, ours| Replaced { rva, entry, ours };
    [
        function(0x592_57E0, b"\x56\x48\x83\xEC\x40\x48\x89\xCE\xE8\x33\x01\x00\x00", begin_book as *const () as usize),
        function(0x221_1010, b"\x56\x48\x83\xEC\x20\x48\x89\xCE\xE8\x83\x48\x71\x03", end_book as *const () as usize),
        function(0x29_90A0, b"\x41\x57\x41\x56\x56\x57\x53\x48\x83\xEC\x30", keep_gamepads as *const () as usize),
        function(0x6A_ECE0, b"\x41\x57\x41\x56\x41\x55\x41\x54\x56\x57\x55\x53\x48\x83\xEC\x78", pressed_free_pad as *const () as usize),
        function(0x7A_4150, b"\x41\x57\x41\x56\x41\x55\x41\x54\x56\x57\x55\x53\x48\x81\xEC\xF8\x00\x00\x00", update_pad as *const () as usize),
        function(0x53_98D0, b"\x41\x57\x41\x56\x41\x54\x56\x57\x53\x48\x81\xEC\x98\x00\x00\x00", stop_shaking as *const () as usize),
        function(0x29_8EE0, b"\x41\x57\x41\x56\x56\x57\x55\x53\x48\x81\xEC\x88\x00\x00\x00", kind_of_pad as *const () as usize),
        function(0x43A_0F00, b"\x56\x57\x48\x83\xEC\x48\x48\x8D\x0D\x5B\x0C\x71\x05", begin_keyboards as *const () as usize),
        function(0x43A_1C30, b"\x41\x57\x41\x56\x41\x55\x41\x54\x56\x57\x55\x53\x48\x81\xEC\x48\x0C\x00\x00", read_keyboards as *const () as usize),
        function(0x43A_16F0, b"\x56\x48\x83\xEC\x20\x48\x8D\x0D\x6C\x04\x71\x05", keyboards as *const () as usize),
    ]
}

/// The input's beginning calls for the library and does nothing with the answer: that call goes.
pub(crate) const UNUSED_CALL: (usize, [u8; 5], [u8; 5]) = (0x43A_0EC4, [0xE8, 0xD7, 0x49, 0x58, 0x01], [0x0F, 0x1F, 0x44, 0x00, 0x00]);

/// Puts ours in the place of the engine's: all of them, or none.
///
/// # Safety
/// `base` is where the program is mapped, and nothing of it runs yet.
pub(crate) unsafe fn install(base: usize) -> Result<(), String> {
    let functions = replaced();
    let (unused, call, nothing) = UNUSED_CALL;
    let known = functions.iter().map(|f| (f.rva, f.entry)).chain([(unused, &call[..])]);
    for (rva, bytes) in known {
        // SAFETY: inside the mapped program.
        if unsafe { std::slice::from_raw_parts((base + rva) as *const u8, bytes.len()) } != bytes {
            return Err(format!("the program has other code at +{rva:x} than the input is made for"));
        }
    }
    BASE.store(base, Relaxed);
    refresh_truekeys_pad_calls();
    for Replaced { rva, entry, ours } in functions {
        // SAFETY: a function's beginning, by the bytes just compared; ours has its signature, read in its disassembly.
        unsafe { larp_loader::replace(base + rva, entry, ours) }.map_err(|why| format!("+{rva:x}: {why}"))?;
    }
    // SAFETY: the call, by its bytes, becomes an instruction as long that does nothing.
    unsafe { larp_loader::patch(base + unused, &call, &nothing) }.map_err(|why| format!("+{unused:x}: {why}"))
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
