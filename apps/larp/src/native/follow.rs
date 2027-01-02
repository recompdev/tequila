//! What ties this process to the game's Windows program while that runs.
//!
//! The launcher knows this process alone: it shows the game as running until this one ends, shows its exit code, and ends it when the player presses Stop.
//! So it stays until the game is gone, also one that began anew as another process, and the game ends when this process does, in its own good order: it
//! holds a handle of this process and waits for it (`native/`'s `system::ending`).

use std::os::windows::ffi::OsStringExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

use anyhow::{Context, Result};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS};
use windows_sys::Win32::System::Threading::{
    GetExitCodeProcess, INFINITE, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW,
    WaitForSingleObject,
};

/// For the game's program: a handle of this process, which it inherits, as does one that it begins anew.
const TIED: &str = "TEQUILA_STARTER";

pub(super) struct Handle(HANDLE);

impl Handle {
    fn of(handle: HANDLE) -> std::io::Result<Handle> {
        if handle.is_null() || handle == INVALID_HANDLE_VALUE { Err(std::io::Error::last_os_error()) } else { Ok(Handle(handle)) }
    }

    fn is_set(&self) -> bool {
        // SAFETY: a handle of ours that can be waited for; the call does not wait.
        unsafe { WaitForSingleObject(self.0, 0) == WAIT_OBJECT_0 }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: ours, once.
        unsafe { CloseHandle(self.0) };
    }
}

pub(super) struct Tether {
    this: Handle,
}

impl Tether {
    pub(super) fn new() -> Result<Tether> {
        // SAFETY: a handle of this process that says no more than whether it still runs.
        let this = Handle::of(unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 1, std::process::id()) }).context("a handle of this process")?;
        Ok(Tether { this })
    }

    pub(super) fn tie(&self, run: &mut Command) {
        run.env(TIED, (self.this.0 as usize).to_string());
    }

    /// Waits for the end of the game, and of those it began anew as; the last one's exit code.
    pub(super) fn follow(&self, mut game: Child, program: &Path) -> Result<i32> {
        let mut code = game.wait()?.code().unwrap_or(1);
        // (One that begins anew is started before the one before it ends, and that ends in good order. A crash is the end.)
        while code == 0 {
            let Some((id, next)) = running(program) else { break };
            println!("native         the game began anew (process {id})");
            // SAFETY: a handle of ours that can be waited for and asked.
            code = unsafe {
                WaitForSingleObject(next.0, INFINITE);
                let mut code = 0;
                if GetExitCodeProcess(next.0, &mut code) == 0 { 0 } else { code as i32 }
            };
        }
        Ok(code)
    }
}

/// From here on no process that is started gets this one's output: one that goes on behind the game would keep the launcher waiting for its end.
pub(super) fn keep_our_output() {
    use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE};
    for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        // SAFETY: a mark on a handle of this process, or on none, which the call says.
        unsafe { SetHandleInformation(GetStdHandle(which), HANDLE_FLAG_INHERIT, 0) };
    }
}

/// A running process of this program.
fn running(program: &Path) -> Option<(u32, Handle)> {
    let program = std::fs::canonicalize(program).ok()?;
    let name = program.file_name()?.to_string_lossy().to_lowercase();
    // SAFETY: a list of the processes there are, read into a structure of the size it says.
    let ids = unsafe {
        let all = Handle::of(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)).ok()?;
        let mut one = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..std::mem::zeroed() };
        let mut ids = Vec::new();
        let mut more = Process32FirstW(all.0, &mut one);
        while more != 0 {
            let len = one.szExeFile.iter().position(|&c| c == 0).unwrap_or(one.szExeFile.len());
            if String::from_utf16_lossy(&one.szExeFile[..len]).to_lowercase() == name {
                ids.push(one.th32ProcessID);
            }
            more = Process32NextW(all.0, &mut one);
        }
        ids
    };
    ids.into_iter().find_map(|id| {
        // SAFETY: a plain request; and a question with room for the answer.
        let (process, path) = unsafe {
            let process = Handle::of(OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, id)).ok()?;
            let (mut path, mut len) = (vec![0u16; 1 << 15], 1 << 15);
            if QueryFullProcessImageNameW(process.0, 0, path.as_mut_ptr(), &mut len) == 0 {
                return None;
            }
            path.truncate(len as usize);
            (process, PathBuf::from(std::ffi::OsString::from_wide(&path)))
        };
        let is = !process.is_set() && std::fs::canonicalize(path).is_ok_and(|path| path == program);
        is.then_some((id, process))
    })
}

/// Has a process and all it starts end when this one does, whichever way that happens: the launcher ends this one alone.
pub(super) struct Bound(Handle);

impl Bound {
    pub(super) fn new(child: &Child) -> std::io::Result<Bound> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::JobObjects::*;
        // SAFETY: a job of our own that no other process has a handle of, told one thing by the structure for it, and the child's own handle.
        unsafe {
            let job = Handle::of(CreateJobObjectW(std::ptr::null(), std::ptr::null()))?;
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let told = SetInformationJobObject(job.0, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32);
            if told == 0 || AssignProcessToJobObject(job.0, child.as_raw_handle()) == 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(Bound(job))
        }
    }

    /// Ends all of them now.
    pub(super) fn end(&self) {
        // SAFETY: our own job.
        unsafe { windows_sys::Win32::System::JobObjects::TerminateJobObject(self.0.0, 1) };
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::Scratch;
    use super::*;
    use std::process::Stdio;
    use std::time::Duration;

    fn soon(what: impl Fn() -> bool) -> bool {
        let began = std::time::Instant::now();
        while began.elapsed() < Duration::from_secs(20) {
            if what() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    fn copy_of_ping(at: &Scratch) -> PathBuf {
        let program = at.0.join("waits.exe");
        std::fs::copy(PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/ping.exe"), &program).unwrap();
        program
    }

    fn waits(program: &Path, seconds: u32) -> Child {
        Command::new(program).args(["-n", &(seconds + 1).to_string(), "127.0.0.1"]).stdout(Stdio::null()).spawn().unwrap()
    }

    #[test]
    fn one_that_begins_anew_is_waited_for() {
        let at = Scratch::new("anew");
        let program = copy_of_ping(&at);
        assert!(running(&program).is_none());
        let (first, mut second) = (waits(&program, 1), waits(&program, 3));
        let began = std::time::Instant::now();
        assert_eq!(Tether::new().unwrap().follow(first, &program).unwrap(), 0);
        assert!(began.elapsed() > Duration::from_secs(2));
        assert!(second.try_wait().unwrap().is_some());
        // A crash is the end, whoever else runs; and its code comes through.
        let mut other = waits(&program, 30);
        let fails = Command::new("cmd").args(["/c", "exit", "7"]).spawn().unwrap();
        assert_eq!(Tether::new().unwrap().follow(fails, &program).unwrap(), 7);
        other.kill().unwrap();
        other.wait().unwrap();
    }

    /// The other process of the test below: it waits for the one that started it, as the game does.
    #[test]
    fn stands_in_for_the_game() {
        if std::env::var_os("TEQUILA_TEST_ASKS").is_none() {
            return;
        }
        let starter = std::env::var(TIED).unwrap().parse::<usize>().unwrap();
        // SAFETY: the handle this process inherited.
        assert_eq!(unsafe { WaitForSingleObject(starter as HANDLE, 0) }, windows_sys::Win32::Foundation::WAIT_TIMEOUT);
    }

    #[test]
    fn the_game_can_wait_for_the_one_that_started_it() {
        let tether = Tether::new().unwrap();
        let mut other = Command::new(std::env::current_exe().unwrap());
        other.args(["--exact", "native::follow::tests::stands_in_for_the_game"]).env("TEQUILA_TEST_ASKS", "1").stdout(Stdio::null());
        tether.tie(&mut other);
        assert!(other.status().unwrap().success());
    }

    #[test]
    fn what_is_bound_ends_with_us_and_all_it_started() {
        let at = Scratch::new("bound");
        let program = copy_of_ping(&at);
        let mut outer = Command::new("cmd");
        // (A moment first, so that it is bound before it starts the other one.)
        outer.args(["/c", "ping -n 2 127.0.0.1 >nul &"]).arg(&program).args(["-n", "60", "127.0.0.1"]).stdout(Stdio::null());
        let mut outer = outer.spawn().unwrap();
        let bound = Bound::new(&outer).unwrap();
        assert!(soon(|| running(&program).is_some()));
        drop(bound);
        assert!(soon(|| running(&program).is_none()));
        outer.wait().unwrap();
    }
}
