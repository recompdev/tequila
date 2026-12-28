//! The addresses of the console's three sound libraries.
//!
//! The program still names nineteen functions of theirs, and its loader wants an address for each. Every function of the engine's that called them
//! is ours now, so nobody should come here; who does is told that it failed.
macro_rules! unused {
    ($($dll:literal $name:ident $answer:expr;)+) => {
        /// Library, name and address of each.
        pub fn imports() -> Vec<(&'static str, &'static str, usize)> {
            vec![$({
                #[allow(non_snake_case)]
                extern "system" fn $name() -> usize {
                    once!(error, "sound: the game asked {} for {}, which nothing in it should do any more", $dll, stringify!($name));
                    $answer
                }
                ($dll, stringify!($name), $name as *const () as usize)
            },)+]
        }
    };
}

/// `E_NOTIMPL`; and nothing, for those that give a count, a yes or no, or an address.
const FAILED: usize = 0x8000_4001;
const NOTHING: usize = 0;

unused! {
    "AcpHal.dll" AcpHalAllocateShapeContexts FAILED;
    "AcpHal.dll" AcpHalCreate FAILED;
    "AcpHal.dll" AcpHalReleaseShapeContexts FAILED;
    "AcpHal.dll" ApuAlloc FAILED;
    "AcpHal.dll" ApuCreateHeap FAILED;
    "AcpHal.dll" ApuFree NOTHING;
    "AcpHal.dll" ApuIsVirtualAddressValid NOTHING;
    "AcpHal.dll" ApuMapApuAddress FAILED;
    "AcpHal.dll" ApuMapVirtualAddress FAILED;
    "chad.dll" XDspActivate FAILED;
    "chad.dll" XDspConnectWithMaximumStreamLimit FAILED;
    "chad.dll" XDspDeactivate FAILED;
    "chad.dll" XDspDisconnect FAILED;
    "chad.dll" XDspSubmitCommand FAILED;
    "xapu.dll" XApuConnect FAILED;
    "xapu.dll" XApuDequeueResult FAILED;
    "xapu.dll" XApuDisconnect FAILED;
    "xapu.dll" XApuEnqueueCommand FAILED;
    "xapu.dll" XApuGetResultCount NOTHING;
}

/// `XApuEnqueueCommand` IAT slot RVA in `game_scarlett_master.exe` (1.0.2.1).
const XAPU_ENQUEUE_COMMAND_IAT_RVA: usize = 0x05F5_E100;

/// Subset of the console `XAPU_COMMAND` layout read by `.asi` audio hooks
/// that intercept `XApuEnqueueCommand` (such as SubtitlesPlus).
#[repr(C, packed(4))]
pub struct XApuCommand {
    pub kind: u32,
    pub stream: i32,
    pub _pad: [u32; 8],
    pub bytes: u32,
    pub packet: *const u8,
}

const _: () = {
    assert!(std::mem::offset_of!(XApuCommand, bytes) == 0x28);
    assert!(std::mem::offset_of!(XApuCommand, packet) == 0x2C);
};

type XApuEnqueueFn = unsafe extern "system" fn(usize, *const XApuCommand, usize) -> usize;

/// If a plugin hooked the `XApuEnqueueCommand` IAT slot at `base + 0x05F5E100`,
/// notify it of an incoming compressed audio packet before native decoding.
///
/// # Safety
/// `base` must be 0 or the mapped image base of `game_scarlett_master.exe` (1.0.2.1),
/// and `packet` must be valid for `bytes` for the duration of the call.
pub unsafe fn notify_packet(base: usize, stream: i32, packet: *const u8, bytes: usize) {
    if base == 0 || packet.is_null() || bytes == 0 || bytes > u32::MAX as usize {
        return;
    }
    static STUB: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let stub = *STUB.get_or_init(|| {
        imports()
            .into_iter()
            .find(|(_, name, _)| *name == "XApuEnqueueCommand")
            .map_or(0, |(_, _, addr)| addr)
    });
    // SAFETY: IAT slot inside the mapped 1.0.2.1 image.
    let slot = (base + XAPU_ENQUEUE_COMMAND_IAT_RVA) as *const usize;
    // SAFETY: `slot` points to the 8-byte IAT entry inside the mapped image.
    let current = unsafe { slot.read_volatile() };
    if current == 0 || current == stub {
        return;
    }
    let cmd = XApuCommand {
        kind: 3,
        stream,
        _pad: [0; 8],
        bytes: bytes as u32,
        packet,
    };
    // SAFETY: `current` was installed into the IAT by an active plugin with the
    // `XApuEnqueueCommand(context, command, flags)` signature.
    let hook: XApuEnqueueFn = unsafe { std::mem::transmute(current) };
    // SAFETY: `cmd` stays alive on the stack until `hook` returns.
    unsafe { hook(0, &cmd, 0) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_name_has_a_function_of_its_own_that_fails() {
        let all = imports();
        assert_eq!(all.len(), 19);
        for (dll, name, address) in &all {
            assert_eq!(all.iter().filter(|other| other.1 == *name || other.2 == *address).count(), 1, "{dll} {name}");
            // SAFETY: a function of ours without parameters.
            let function: extern "system" fn() -> usize = unsafe { std::mem::transmute(*address) };
            assert!([FAILED, NOTHING].contains(&function()));
        }
    }
}
