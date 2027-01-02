//! What is known of a card that stopped answering: why, and with `LARP_D3D12_DRED=1` the address it could not read, what lies there, and what
//! it was at. (`LARP_D3D12_DRED=faults`: the address alone, which costs next to nothing;
//! `hw`: the commands too, but nobody notes whose they are.)
//!
//! The runtime then keeps the kinds of the commands of each list and how many of them the card has finished, but not whose they are. So each
//! piece of our work has a marker in front of it, and what the markers stand for is kept here: the n-th marker in what the runtime kept of a
//! list is the n-th name of ours.
use std::collections::BTreeMap;
use std::fmt::Write;
use std::sync::atomic::{AtomicBool, Ordering::AcqRel};
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::DXGI_ERROR_DEVICE_REMOVED;
use windows::core::Interface;

use super::recorder::Open;

/// So many names are told of a list that stopped, from the last one before the commands the card was at.
const NAMES: usize = 40;

/// The names of the markers of each list, by the list's address, from when it was recorded last.
static LISTS: Mutex<BTreeMap<usize, Vec<String>>> = Mutex::new(BTreeMap::new());

fn lists() -> MutexGuard<'static, BTreeMap<usize, Vec<String>>> {
    LISTS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether the runtime keeps the commands. (`super::card` switches it on, before there is a device.)
pub(crate) fn crumbs() -> bool {
    kept()[1]
}

/// Whether we note whose they are.
pub(crate) fn on() -> bool {
    kept()[2]
}

/// Whether it keeps what it can say of an address the card could not read.
pub(crate) fn watched() -> bool {
    kept()[0]
}

/// (The address, the commands, whose they are.)
fn kept() -> [bool; 3] {
    static KEPT: OnceLock<[bool; 3]> = OnceLock::new();
    *KEPT.get_or_init(|| {
        let Some(what) = std::env::var_os("LARP_D3D12_DRED") else { return [false; 3] };
        let kept = asked(&what.to_string_lossy());
        match kept {
            Some([.., true]) => tracing::warn!(?what, "PC renderer: the full crash record is on (LARP_D3D12_DRED): it costs many frames a second"),
            Some(_) => tracing::info!(?what, "PC renderer: crash record (LARP_D3D12_DRED)"),
            None => tracing::warn!(?what, "PC renderer: LARP_D3D12_DRED is 1, hw, faults or 0: the crash record stays off"),
        }
        kept.unwrap_or_default()
    })
}

/// What a value of `LARP_D3D12_DRED` asks for, `None` for one that is not known. The full record looks at every instance of a ray list, so it is
/// there only for who asks for it by name.
fn asked(what: &str) -> Option<[bool; 3]> {
    match what.trim().to_ascii_lowercase().as_str() {
        "1" | "on" | "true" => Some([true; 3]),
        "hw" => Some([true, true, false]),
        "faults" => Some([true, false, false]),
        "" | "0" | "off" | "false" => Some([false; 3]),
        _ => None,
    }
}

/// What follows in the list is this.
pub(super) fn mark(open: &mut Open, name: String) {
    // (A text nobody reads, as the runtime wants one: two letters of 16 bits, the second its end.)
    const TEXT: [u16; 2] = [b'.' as u16, 0];
    // SAFETY: a list that is being recorded; the text is copied.
    unsafe { open.list.SetMarker(0, Some(TEXT.as_ptr().cast()), 4) };
    open.crumbs.push(name);
}

/// The list is about to run.
pub(super) fn sent(open: &mut Open) {
    if on() {
        lists().insert(open.list.as_raw() as usize, std::mem::take(&mut open.crumbs));
    }
}

/// Who can say what lies at one of the card's addresses.
type Where = Box<dyn Fn(u64) -> Option<String> + Send + Sync>;
static WHERE: OnceLock<Where> = OnceLock::new();

/// `says` is asked what lies at the address a card could not read.
pub(crate) fn ask(says: Where) {
    let _ = WHERE.set(says);
}

/// The device is gone (`what` met it): what is known of that is written down once, by whoever is first, and the game ends. Whoever comes later waits
/// for that: the driver is not asked twice.
pub(crate) fn ended(device: &ID3D12Device, what: &str) -> ! {
    static FIRST: AtomicBool = AtomicBool::new(false);
    if FIRST.swap(true, AcqRel) {
        loop {
            std::thread::park();
        }
    }
    super::neural::lost();
    // SAFETY: a plain query.
    let code = unsafe { device.GetDeviceRemovedReason() }.err().map_or(DXGI_ERROR_DEVICE_REMOVED.0, |why| why.code().0) as u32;
    // (Last, as the launcher looks for it: what it shows of the end goes by this number, whatever language Windows' text is in.)
    crate::system::lost(&format!("{what}{}; dxgi_removal_reason={code:#010x}", told(device)), code)
}

/// All that is known of a device that is gone, for the end of a message.
pub(crate) fn told(device: &ID3D12Device) -> String {
    let mut text = String::new();
    // SAFETY: a plain query.
    if let Err(why) = unsafe { device.GetDeviceRemovedReason() } {
        let _ = write!(text, "; the card's device is gone: {why} ({:#010x})", why.code().0);
    }
    text += super::trail::stopped();
    text += &super::gdeflate_loader::stopped();
    if watched() {
        text += &fault(device);
    }
    if crumbs() {
        text += &lists_of(device);
    }
    text
}

/// The address the card could not read, what is there now, and what was there and went lately.
fn fault(device: &ID3D12Device) -> String {
    let Ok(kept) = device.cast::<ID3D12DeviceRemovedExtendedData>() else { return "; the runtime keeps nothing".into() };
    // SAFETY: what the runtime kept is there as long as the device; the nodes are walked as they are linked, their names end with a nought.
    unsafe {
        let found = match kept.GetPageFaultAllocationOutput() {
            Ok(found) if found.PageFaultVA != 0 => found,
            Ok(_) => return "; no address it could not read".into(),
            Err(e) => return format!("; nothing of an address it could not read ({e})"),
        };
        let mut text = format!("; it could not read {:#x}", found.PageFaultVA);
        if let Some(what) = WHERE.get().and_then(|says| says(found.PageFaultVA)) {
            let _ = write!(text, ": {what}");
        }
        for (what, mut node) in [("there now", found.pHeadExistingAllocationNode), ("gone lately", found.pHeadRecentFreedAllocationNode)] {
            let mut all = Vec::new();
            while let Some(n) = node.as_ref()
                && all.len() < 12
            {
                let name = if n.ObjectNameW.is_null() { "without a name".into() } else { n.ObjectNameW.to_string().unwrap_or_default() };
                all.push(format!("{name} (kind {})", n.AllocationType.0));
                node = n.pNext;
            }
            let _ = write!(text, "; {what}: {}", if all.is_empty() { "nothing".into() } else { all.join(", ") });
        }
        text
    }
}

/// What the runtime kept of our lists the card did not finish.
fn lists_of(device: &ID3D12Device) -> String {
    let mut text = String::new();
    let Ok(kept) = device.cast::<ID3D12DeviceRemovedExtendedData>() else { return text };
    // SAFETY: what the runtime kept is there as long as the device; the nodes are walked as they are linked, each record has its count.
    unsafe {
        let Ok(crumbs) = kept.GetAutoBreadcrumbsOutput() else { return text };
        let lists = lists();
        let mut waiting = 0;
        let mut node = crumbs.pHeadAutoBreadcrumbNode;
        while let Some(n) = node.as_ref() {
            node = n.pNext;
            let done = n.pLastBreadcrumbValue.as_ref().map_or(0, |&d| d as usize);
            let names = n.pCommandList.as_ref().and_then(|l| lists.get(&(l.as_raw() as usize)));
            // (With names a list without any is none of ours.)
            if names.is_none() && on() {
                continue;
            }
            let names = names.map_or(&[][..], |names| names);
            if done == 0 || done >= n.BreadcrumbCount as usize || n.pCommandHistory.is_null() {
                waiting += u32::from(done == 0 && n.BreadcrumbCount != 0);
                continue;
            }
            let history = std::slice::from_raw_parts(n.pCommandHistory, n.BreadcrumbCount as usize);
            let _ = write!(text, "; a list stopped at command {done} of {}: {}", history.len(), at(history, names, done));
        }
        if waiting != 0 {
            let _ = write!(text, "; {waiting} lists with no command done");
        }
    }
    text
}

// Darner 667a533 (GPL-3.0-or-later). A fault on AMD can point into the
// descriptor address range even for a descriptor index beyond the last slot.
pub(super) fn beside(va: u64, heaps: &[(u64, u64, u32, &str)]) -> Option<String> {
    let mut all = Vec::new();
    for &(from, step, count, what) in heaps {
        if from >> 32 == 0 || from >> 32 != va >> 32 || step == 0 {
            continue;
        }
        all.push(match va.checked_sub(from) {
            None => format!("{:#x} bytes before the heap of {what}", from - va),
            Some(at) if at / step < count.into() => format!("in the heap of {what}, place {}", at / step),
            Some(at) => format!("behind the end of the heap of {what}, as place {} of {count}", at / step),
        });
    }
    (!all.is_empty()).then(|| all.join("; "))
}

#[test]
fn faults_are_relative_to_the_heap_in_the_same_address_range() {
    let base = 0x1234_0000_1000;
    let heaps = [(base, 32, 64, "views"), (base, 0, 1, "absent")];
    assert_eq!(beside(base - 16, &heaps).unwrap(), "0x10 bytes before the heap of views");
    assert_eq!(beside(base + 45, &heaps).unwrap(), "in the heap of views, place 1");
    assert!(beside(base + 2048, &heaps).unwrap().contains("place 64 of 64"));
    assert!(beside(0, &heaps).is_none() && beside(base + (1 << 32), &heaps).is_none());
}

/// The work between the barriers around command `done`, which may all have been under way: nothing there waits for another.
fn at(history: &[D3D12_AUTO_BREADCRUMB_OP], names: &[String], done: usize) -> String {
    let barrier = |op: &D3D12_AUTO_BREADCRUMB_OP| *op == D3D12_AUTO_BREADCRUMB_OP_RESOURCEBARRIER || *op == D3D12_AUTO_BREADCRUMB_OP_BARRIER;
    let marker = |op: &&D3D12_AUTO_BREADCRUMB_OP| **op == D3D12_AUTO_BREADCRUMB_OP_SETMARKER;
    let from = history[..done].iter().rposition(barrier).map_or(0, |b| b + 1);
    let to = history[done..].iter().position(barrier).map_or(history.len(), |b| (done + b).max(done + 1));
    // The marker in front of the first of them stands for it, wherever it is.
    let first = history[..from].iter().filter(marker).count().saturating_sub(1);
    let here = history[..=done].iter().filter(marker).count().saturating_sub(1);
    let last = history[..to].iter().filter(marker).count();
    let mut text = format!("commands {from} to {to} between barriers, it was at op {} of \"{}\"; there:", history[done].0, names.get(here).map_or("?", |n| n));
    for (i, name) in names.iter().enumerate().take(last).skip(first.max(here.saturating_sub(NAMES / 2))).take(NAMES) {
        let _ = write!(text, " [{i}{} {name}]", if i == here { " HERE" } else { "" });
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_full_record_is_there_only_for_who_asks_for_it() {
        for full in ["1", "on", "TRUE", " 1\r"] {
            assert_eq!(asked(full), Some([true; 3]), "{full:?}");
        }
        for faults in ["faults", "FAULTS", "faults ", "faults\r"] {
            assert_eq!(asked(faults), Some([true, false, false]), "{faults:?}");
        }
        assert_eq!(asked("hw"), Some([true, true, false]));
        for off in ["", " ", "0", "off", "false"] {
            assert_eq!(asked(off), Some([false; 3]), "{off:?}");
        }
        assert_eq!(asked("fault"), None);
    }

    #[test]
    fn the_name_of_the_command_the_card_was_at_is_found() {
        const M: D3D12_AUTO_BREADCRUMB_OP = D3D12_AUTO_BREADCRUMB_OP_SETMARKER;
        const D: D3D12_AUTO_BREADCRUMB_OP = D3D12_AUTO_BREADCRUMB_OP_DISPATCH;
        const B: D3D12_AUTO_BREADCRUMB_OP = D3D12_AUTO_BREADCRUMB_OP_BARRIER;
        let names: Vec<String> = ["a", "b", "c", "d"].map(String::from).to_vec();
        let history = [M, D, B, M, D, M, D, D, B, M, D];
        // At the second dispatch of "c", which "b" may still run beside; the markers' own places count as what they stand for.
        for done in [6, 7] {
            let says = at(&history, &names, done);
            assert!(says.contains("commands 3 to 8") && says.contains("of \"c\"") && says.contains("[1 b] [2 HERE c]") && !says.contains(" d]"), "{says}");
        }
        assert!(at(&history, &names, 10).contains("[3 HERE d]"));
        // A barrier between a marker and its command: the name is still told.
        assert!(at(&[M, B, D, D], &names, 2).contains("[0 HERE a]"));
    }
}
