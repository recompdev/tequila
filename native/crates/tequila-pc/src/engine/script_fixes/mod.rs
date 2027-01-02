//! Mistakes in the game's own scripts (missions, minigames, encounters), put right in the script's code each time the game loads one.
//!
//! The game reads, decrypts, unpacks and links a script (`.ysc`) itself. One call in it links them all (title+0x2994ACF), before anything can run
//! the script: ours stands in that call's place, lets the game do its part, and then writes the few bytes of the fixes for this script. A fix is
//! data (`script-fix-rows.toml`): as many new bytes as old ones, so the script runs at its own speed, and nothing of ours runs until the next one is
//! loaded. No file is changed.
//!
//! Nothing is written that was not compared: the call and the two functions around it, and for each row the length of the script's code, the BLAKE3
//! of the whole function that changes and the bytes that go. What does not fit stays as the game has it, and the log says so once.
//!
//! `LARP_PC_SCRIPT_FIXES=0` leaves everything out, and then nothing is hooked. `LARP_PC_SCRIPT_FIXES_ALL=1` adds the fixes that are off at first, and
//! each has a switch of its own, which goes before that one ([`rows::FIXES`]).
//!
//! From EngineHook (github.com/SavageCore/EngineHook, d20f72b, `crates/enginehook-adapter/src/script_fixes` with its two tables, GPL-3.0-or-later).
mod rows;
mod table;
#[cfg(test)]
mod tests;

use std::sync::OnceLock;
use std::sync::atomic::Ordering::Relaxed;

use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEMORY_BASIC_INFORMATION, PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY, PAGE_GUARD, PAGE_READWRITE, PAGE_WRITECOPY, VirtualQuery,
};

use crate::engine::title_code::{self, Site};
use rows::Row;

const SWITCH: &str = "LARP_PC_SCRIPT_FIXES";

const SITES: &str = include_str!("script-fixes.toml");
const ROWS: &str = include_str!("script-fix-rows.toml");

/// What makes a program of a script that has been read, whole. The call of the constructor is at +2Fh.
#[rustfmt::skip]
const MAKE: Site = Site {
    at: 0x299_4AA0,
    bytes: &[
        0x56, 0x57, // push rsi, rdi
        0x48, 0x83, 0xEC, 0x48, // sub rsp, 48h
        0x49, 0x8B, 0x10, // mov rdx, [r8]
        0x4C, 0x89, 0xC6, // mov rsi, r8
        0x45, 0x8B, 0x48, 0x08, // mov r9d, [r8+8]
        0x4D, 0x8B, 0x40, 0x10, // mov r8, [r8+10h]
        0x48, 0x8D, 0x4C, 0x24, 0x28, // lea rcx, [rsp+28h]
        0x48, 0x8B, 0x7A, 0x08, // mov rdi, [rdx+8]: the program
        0xE8, 0x5E, 0x2B, 0x76, 0x02, // call
        0x48, 0x85, 0xFF, // test rdi, rdi
        0x74, 0x0D, // je past the call
        0x48, 0x8D, 0x54, 0x24, 0x28, // lea rdx, [rsp+28h]: the context
        0x48, 0x89, 0xF9, // mov rcx, rdi
        0xE8, 0xEC, 0x46, 0x47, 0x01, // call the constructor
        0x48, 0x8B, 0x0E, // mov rcx, [rsi]
        0xE8, 0xE4, 0x2A, 0x76, 0x02, // call
        0x48, 0x8B, 0x06, // mov rax, [rsi]
        0x48, 0xC7, 0x00, 0x00, 0x00, 0x00, 0x00, // mov qword ptr [rax], 0
        0x48, 0x8B, 0x4C, 0x24, 0x38, // mov rcx, [rsp+38h]
        0xE8, 0x80, 0x2A, 0x76, 0x02, // call
        0x90, // nop
        0x48, 0x83, 0xC4, 0x48, // add rsp, 48h
        0x5F, 0x5E, 0xC3, // pop rdi, rsi; ret
    ],
};
/// The start of the program's constructor, `program *(program *, context *)`.
#[rustfmt::skip]
const CONSTRUCTOR: Site = Site {
    at: 0x3E0_91C0,
    bytes: &[
        0x41, 0x56, 0x56, 0x57, 0x53, // push r14, rsi, rdi, rbx
        0x48, 0x83, 0xEC, 0x28, // sub rsp, 28h
        0x48, 0x89, 0xD7, // mov rdi, rdx
        0x48, 0x89, 0xCE, // mov rsi, rcx
        0xE8, 0x2C, 0x50, 0x29, 0xFE, // call the base's
    ],
};

/// The program's fields: the hash of its name (u32), its code (a pointer) and how long that is (u32).
const NAME: usize = 0x10;
const CODE: usize = 0xE8;
const CODE_LEN: usize = 0xF8;

type Construct = extern "system" fn(*mut u8, usize) -> *mut u8;

struct Installed {
    construct: Construct,
    rows: Vec<Row>,
}

static INSTALLED: OnceLock<Installed> = OnceLock::new();

/// In place of the one call of the constructor.
extern "system" fn construct(program: *mut u8, context: usize) -> *mut u8 {
    // (Set before the call leads here.)
    let Some(installed) = INSTALLED.get() else { return program };
    // SAFETY: the game's own arguments.
    unsafe { link(installed, program, context) }
}

/// Lets the game link the program, and then puts it right.
///
/// # Safety
/// The arguments are what the constructor takes.
unsafe fn link(installed: &Installed, program: *mut u8, context: usize) -> *mut u8 {
    let made = (installed.construct)(program, context);
    // SAFETY: a program its constructor has just finished, which the game hands out only after this.
    unsafe { correct(program, &installed.rows) };
    made
}

/// Writes the rows of this script.
///
/// # Safety
/// `program` is a program object nothing else uses yet.
unsafe fn correct(program: *mut u8, all: &[Row]) {
    // SAFETY: fields of the object, by the contract.
    let (script, code, len) = unsafe {
        (program.add(NAME).cast::<u32>().read(), program.add(CODE).cast::<*mut u8>().read(), program.add(CODE_LEN).cast::<u32>().read() as usize)
    };
    let rows = rows::of(all, script);
    if rows.is_empty() {
        return;
    }
    // Another length is another script, whose code is not even looked at.
    if rows.iter().any(|row| row.code != len) || !writable(code as usize, len) {
        rows.iter().for_each(|row| tell(row, false));
        return;
    }
    // SAFETY: the code is one run of bytes, which the interpreter goes through by adding to its address. All of it can be written (looked up above),
    // and nobody else has it yet.
    rows::apply(rows, unsafe { std::slice::from_raw_parts_mut(code, len) }, tell);
}

/// One line for each row, the first time its script is loaded.
fn tell(row: &Row, done: bool) {
    if row.told.swap(true, Relaxed) {
        return;
    }
    let (name, script) = (row.fix.name, row.script);
    if done {
        tracing::info!("script fixes: {name}: script {script:#010x} put right");
    } else {
        tracing::warn!("script fixes: {name}: script {script:#010x} is not the one this was written for and stays as it is");
    }
}

/// Whether all of these bytes are memory that can be written.
fn writable(start: usize, len: usize) -> bool {
    let Some(end) = start.checked_add(len).filter(|_| start != 0 && len != 0) else {
        return false;
    };
    let mut at = start;
    while at < end {
        let mut info = MEMORY_BASIC_INFORMATION::default();
        // SAFETY: only asks about an address, and writes to `info`.
        if unsafe { VirtualQuery(at as *const _, &mut info, size_of_val(&info)) } == 0 {
            return false;
        }
        let writes = matches!(info.Protect & 0xFF, PAGE_READWRITE | PAGE_WRITECOPY | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY);
        let next = info.BaseAddress as usize + info.RegionSize;
        if info.State != MEM_COMMIT || !writes || info.Protect & PAGE_GUARD != 0 || next <= at {
            return false;
        }
        at = next;
    }
    true
}

/// The call that is ours, from `script-fixes.toml`.
#[derive(Debug, PartialEq)]
struct Call {
    at: usize,
    bytes: [u8; 5],
    target: usize,
}

/// The one call of the table, which must be of this build, and name what its own bytes lead to.
fn site(text: &str) -> Result<Call, String> {
    let (mut image, mut call, mut fields) = (None, None, None);
    for (heading, keys) in table::parse(text)? {
        let place = match heading {
            "" => continue,
            "[image]" => &mut image,
            "[[site]]" => &mut call,
            "[site.fields]" => &mut fields,
            _ => return Err(format!("{heading} is not known here")),
        };
        if place.replace(keys).is_some() {
            return Err(format!("{heading} is there twice"));
        }
    }
    let (Some(mut image), Some(mut call), Some(mut fields)) = (image, call, fields) else {
        return Err("the site's table is not whole".into());
    };
    if image.text("blake3")? != super::image::BUILD {
        return Err("the site is of another build".into());
    }
    let (at, bytes, target) = (call.number::<usize>("rva")?, call.bytes("bytes")?, fields.number::<usize>("target_rva")?);
    if blake3::hash(&bytes).to_hex().as_str() != call.text("blake3")? {
        return Err("the site's bytes are not those of its sum".into());
    }
    let bytes: [u8; 5] = bytes.try_into().map_err(|_| "the site is no call")?;
    let [0xE8, far @ ..] = bytes else {
        return Err("the site is no call".into());
    };
    if at.checked_add(5).and_then(|next| next.checked_add_signed(i32::from_le_bytes(far) as isize)) != Some(target) {
        return Err("the site calls something else".into());
    }
    Ok(Call { at, bytes, target })
}

/// Compares the code around the call and the constructor, and then puts ours in the call. Without a row nothing is done.
///
/// # Safety
/// `base` is a mapped image that reaches past both, and no title code runs yet.
unsafe fn place(base: usize, rows: Vec<Row>) -> Result<(), String> {
    if rows.is_empty() {
        return Ok(());
    }
    let call = site(SITES)?;
    // (So the two comparisons cover the table's call as well.)
    let inside = call.at.checked_sub(MAKE.at).and_then(|from| MAKE.bytes.get(from..from + 5));
    if inside != Some(&call.bytes[..]) || call.target != CONSTRUCTOR.at {
        return Err("the site's table names another call".into());
    }
    // SAFETY: by the contract.
    unsafe { title_code::compare(base, &[&MAKE, &CONSTRUCTOR]) }?;
    // SAFETY: the constructor, compared above, which takes the program and the context and returns the program.
    let construct_program = unsafe { std::mem::transmute::<usize, Construct>(base + call.target) };
    INSTALLED.set(Installed { construct: construct_program, rows }).map_err(|_| "they are in already")?;
    // SAFETY: a whole call, compared above, in code nothing runs yet, and ours takes and returns the same.
    unsafe { larp_loader::call_site(base + call.at, &call.bytes, construct as *const () as usize) }.map_err(|e| e.to_string())
}

/// What a switch is set to, if it is.
fn said(name: &str) -> Option<bool> {
    std::env::var_os(name).map(|_| larp_core::switch::on(name))
}

/// The rows of the fixes that are on.
fn chosen(said: impl Fn(&str) -> Option<bool>) -> Result<Vec<Row>, String> {
    let mut rows = rows::parse(ROWS)?;
    let on: Vec<&str> = rows::FIXES.iter().filter(|fix| fix.wanted(&said)).map(|fix| fix.name).collect();
    rows.retain(|row| on.contains(&row.fix.name));
    tracing::info!("script fixes: {} changes of {}", rows.len(), if on.is_empty() { "none".into() } else { on.join(", ") });
    Ok(rows)
}

/// Call before the game runs.
pub(super) fn install(base: usize) {
    title_code::guard(
        SWITCH,
        "the fixes of the game's scripts",
        "its scripts run as they were shipped",
        // SAFETY: the mapped program of the build, before any thread of the game runs.
        || unsafe { place(base, chosen(said)?) },
    );
}
