//! What Windows says of every program on the PC at one moment: how much each has worked, and of our own how each thread stands. One question, which takes
//! a few milliseconds of whoever asks and stops nobody.
//!
//! Of other programs the file has only what kind they are: what somebody has on their PC is nobody's business.

/// For the file: how a thread stands, by [`standing`].
pub(super) const STANDINGS: [&str; 9] = [
    "runs",
    "ready, but there is no processor for it",
    "waits for a thread or an event",
    "sleeps for a time",
    "waits for a page of memory",
    "waits for a lock inside Windows",
    "waits inside Windows (the disk, a driver)",
    "waits for work",
    "stopped",
];
pub(super) const RUNS: u64 = 0;
pub(super) const READY: u64 = 1;
pub(super) const PAGE: u64 = 4;
pub(super) const INSIDE: u64 = 6;

/// A thread's state and what it waits for, in Windows' numbers (`KTHREAD_STATE`, `KWAIT_REASON`).
pub(super) fn standing(state: u32, reason: u32) -> u64 {
    match (state, reason) {
        (2, _) => RUNS,
        (1 | 3 | 7, _) => READY,
        (_, 1 | 2 | 8 | 9 | 18 | 19 | 39) => PAGE,
        (_, 4 | 11) => 3,
        (_, 5 | 12) => 8,
        (_, 15) => 7,
        (_, 27..=29 | 34..=36) => 5,
        (_, 6 | 13 | 16 | 17 | 21 | 37) => 2,
        (_, 30..=33 | 38) => READY,
        _ => 6,
    }
}

/// For the file: the kinds of other programs, and which belong to them (small letters, without `.exe`; with a star only the beginning).
pub(super) const PROGRAMS: [&str; 12] = [
    "others",
    "Windows' kernel",
    "Windows packing memory together",
    "Windows' services",
    "the desktop",
    "protection against viruses",
    "search and updates",
    "the card's driver",
    "sound",
    "browsers",
    "talk, recording, game stores",
    "the game itself",
];
/// The number of our own.
pub(super) const OWN: usize = 11;
const KNOWN: [&[&str]; OWN] = [
    &[],
    &["system"],
    &["memory compression", "memcompression"],
    &["registry", "smss", "csrss", "wininit", "services", "lsass", "lsaiso", "svchost", "winlogon", "fontdrvhost", "wudfhost", "conhost", "secure system"],
    &["dwm", "explorer", "searchhost", "startmenuexperiencehost", "shellexperiencehost", "sihost", "ctfmon", "runtimebroker", "applicationframehost", "textinputhost", "taskmgr", "widgets*"],
    &["msmpeng", "nissrv", "mpdefendercoreservice", "securityhealth*", "mpcmdrun", "avast*", "avg*", "mbam*", "bdservicehost", "ekrn", "avp"],
    &["searchindexer", "searchprotocolhost", "searchfilterhost", "tiworker", "trustedinstaller", "mousocoreworker", "usoclient", "compattelrunner", "wmiprvse", "onedrive*"],
    &["nvdisplay.container", "nvcontainer", "nvidia*", "nvsphelper64", "radeonsoftware", "amdrsserv", "atieclxx", "atiesrxx", "igfx*", "presentmon*", "rtss*", "msiafterburner"],
    &["audiodg"],
    &["chrome", "msedge", "msedgewebview2", "firefox", "brave", "opera", "vivaldi"],
    &["discord", "obs64", "teams", "ms-teams", "steam", "steamwebhelper", "epicgameslauncher", "galaxyclient", "spotify"],
];

fn program(name: &str) -> usize {
    let name = name.to_ascii_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    let is = |known: &&str| known.strip_suffix('*').map_or(name == *known, |begins| name.starts_with(begins));
    KNOWN.iter().position(|all| all.iter().any(is)).unwrap_or(0)
}

/// A thread of ours.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Stands {
    pub(super) id: u32,
    pub(super) state: u32,
    pub(super) reason: u32,
    /// How often it was given a processor: as long as that is the same it has not moved.
    pub(super) switches: u32,
}

#[derive(Debug, Default)]
pub(super) struct Now {
    pub(super) threads: Vec<Stands>,
    pub(super) hard_faults: u32,
    pub(super) faults: u32,
    pub(super) in_memory: u64,
    /// Each other program: its number, its kind, and the cycles it has worked.
    pub(super) others: Vec<(u64, usize, u64)>,
    /// Each program, ours too: its number, its kind, and the bytes it has read and written.
    pub(super) files: Vec<(u64, usize, [u64; 2])>,
}

/// Room for the answer, kept from one question to the next.
#[derive(Default)]
pub(super) struct Asks(Vec<u64>);

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtQuerySystemInformation(what: u32, to: *mut std::ffi::c_void, bytes: u32, needed: *mut u32) -> i32;
}

impl Asks {
    pub(super) fn now(&mut self) -> Option<Now> {
        /// `SystemProcessInformation`, and the answer that the room is too small.
        const PROGRAMS_AND_THREADS: u32 = 5;
        const TOO_SMALL: i32 = 0xC000_0004u32 as i32;
        for _ in 0..4 {
            let mut needed = 0;
            // SAFETY: a question about the system, with as much room as it is told.
            let said = unsafe { NtQuerySystemInformation(PROGRAMS_AND_THREADS, self.0.as_mut_ptr().cast(), (self.0.len() * 8) as u32, &mut needed) };
            match said {
                0 => {
                    let words = &self.0;
                    // SAFETY: the same memory as bytes.
                    let bytes = unsafe { std::slice::from_raw_parts(words.as_ptr().cast::<u8>(), words.len() * 8) };
                    return read(bytes, u64::from(std::process::id()));
                }
                // (There may be more by the next time.)
                TOO_SMALL => self.0.resize((needed as usize + (128 << 10)) / 8, 0),
                _ => return None,
            }
        }
        None
    }
}

/// Reads the answer: a `SYSTEM_PROCESS_INFORMATION` for each program, with a `SYSTEM_THREAD_INFORMATION` for each of its threads behind it.
fn read(bytes: &[u8], own: u64) -> Option<Now> {
    const THREADS: usize = 0x100;
    const THREAD: usize = 0x50;
    let small = |at: usize| Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    let large = |at: usize| Some(u64::from_le_bytes(bytes.get(at..at + 8)?.try_into().ok()?));
    let (mut now, mut at) = (Now::default(), 0usize);
    loop {
        let (next, threads, id) = (small(at)?, small(at + 4)?, large(at + 0x50)?);
        let files = [large(at + 0xE8)?, large(at + 0xF0)?];
        if id == own {
            now.files.push((id, OWN, files));
            (now.hard_faults, now.faults, now.in_memory) = (small(at + 0x10)?, small(at + 0x80)?, large(at + 0x90)?);
            for i in 0..threads as usize {
                let t = at + THREADS + i * THREAD;
                now.threads.push(Stands { id: large(t + 0x30)? as u32, switches: small(t + 0x40)?, state: small(t + 0x44)?, reason: small(t + 0x48)? });
            }
        } else if id != 0 {
            // (Its name lies in the answer too. Number nought is the time nobody works.)
            let length = usize::from(small(at + 0x38)? as u16);
            let name = (large(at + 0x40)? as usize).checked_sub(bytes.as_ptr() as usize).and_then(|from| bytes.get(from..from + length)).unwrap_or_default();
            let name: Vec<u16> = name.as_chunks::<2>().0.iter().map(|&two| u16::from_le_bytes(two)).collect();
            let kind = program(&String::from_utf16_lossy(&name));
            now.others.push((id, kind, large(at + 0x18)?));
            now.files.push((id, kind, files));
        }
        if next == 0 {
            return Some(now);
        }
        at += next as usize;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_own_threads_are_among_them_and_say_how_they_stand() {
        let (go_on, waits) = std::sync::mpsc::channel::<()>();
        let (here, there) = std::sync::mpsc::channel();
        let one = std::thread::spawn(move || {
            // SAFETY: a plain query.
            here.send(unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() }).unwrap();
            waits.recv().is_err()
        });
        let id = there.recv().unwrap();
        let mut asks = Asks::default();
        let mut stands = || asks.now().unwrap().threads.into_iter().find(|t| t.id == id).map(|t| standing(t.state, t.reason));
        // (It may still be on its way into the wait.)
        assert!((0..500).any(|_| { std::thread::sleep(std::time::Duration::from_millis(2)); stands() == Some(2) }));
        // SAFETY: a plain query.
        let me = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
        let now = Asks::default().now().unwrap();
        assert_eq!(now.threads.iter().find(|t| t.id == me).map(|t| standing(t.state, t.reason)), Some(RUNS));
        assert!(now.in_memory > 1 << 20 && now.faults >= now.hard_faults && now.others.len() > 5);
        assert!(now.others.iter().any(|&(_, kind, worked)| kind == 1 && worked > 0), "Windows' kernel is one of them");
        assert!(now.files.iter().filter(|f| f.1 == OWN).count() == 1 && now.files.iter().any(|f| f.1 == 1 && f.2[1] > 0));
        drop(go_on);
        assert!(one.join().unwrap());
    }

    #[test]
    fn other_programs_are_only_known_by_their_kind() {
        let kind = |name| PROGRAMS[program(name)];
        assert_eq!(["MsMpEng.exe", "System", "chrome.exe", "NVIDIA Overlay.exe", "My Diary.exe", ""].map(kind), ["protection against viruses", "Windows' kernel", "browsers", "the card's driver", "others", "others"]);
    }

    #[test]
    fn a_thread_that_waits_says_what_for() {
        let said = |state, reason| STANDINGS[standing(state, reason) as usize];
        assert_eq!(said(2, 30), "runs");
        assert_eq!(said(1, 32), "ready, but there is no processor for it");
        assert_eq!(said(5, 37), "waits for a thread or an event");
        assert_eq!(said(5, 9), "waits for a page of memory");
        assert_eq!(said(5, 28), "waits for a lock inside Windows");
        assert_eq!(said(5, 0), "waits inside Windows (the disk, a driver)");
    }

    #[test]
    fn an_answer_that_was_cut_short_is_none() {
        assert!(read(&[0; 0x40], 1).is_none());
        let mut one = vec![0u8; 0x100];
        one[0] = 0xF0;
        assert!(read(&one, 1).is_none());
    }
}
