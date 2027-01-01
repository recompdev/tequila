//! Polls keyboard state through the host executable's `USER32.dll` Import Address Table when
//! present, so `ViceHook.dll` (`blockGameInput` / `blockGameKey`) and `vise-menu.asi`
//! (`HostKeyIatGuard`) intercept polled game keys in Native mode identically to Classic mode.

use std::sync::OnceLock;

use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;

type AsyncKeyStateFn = unsafe extern "system" fn(i32) -> i16;

/// Queries `GetAsyncKeyState(vk)` via the main executable's `USER32.dll!GetAsyncKeyState` IAT slot
/// (re-reading the slot pointer on every call so runtime IAT hooks attach and detach live),
/// falling back to a direct `GetAsyncKeyState` call if the host executable has no such slot.
#[inline]
pub(crate) fn async_key_state(vk: i32) -> i16 {
    static SLOT: OnceLock<Option<usize>> = OnceLock::new();
    let slot = *SLOT.get_or_init(|| {
        // SAFETY: querying the main process module handle with null name.
        let base = unsafe { GetModuleHandleW(std::ptr::null()) } as usize;
        // SAFETY: when non-zero, `base` is a live PE image mapped by Windows for the process lifetime.
        unsafe { find_iat_slot(base, "user32.dll", b"GetAsyncKeyState") }
    });
    if let Some(slot_addr) = slot {
        // SAFETY: `slot_addr` is an aligned 8-byte IAT entry inside the host image initialized by
        // the Windows loader (and optionally atomically overwritten by an IAT hook).
        let target = unsafe { (slot_addr as *const usize).read_volatile() };
        if target != 0 {
            // SAFETY: `target` is either `USER32!GetAsyncKeyState` or a compatible hook detour.
            let func: AsyncKeyStateFn = unsafe { std::mem::transmute(target) };
            return unsafe { func(vk) };
        }
    }
    // SAFETY: standard Win32 key state query.
    unsafe { GetAsyncKeyState(vk) }
}

/// Finds the virtual address of `target_fn`'s 8-byte IAT slot under `target_dll` in the PE64
/// image mapped at `base`. Computes image bounds from both `OptionalHeader.SizeOfImage` and the
/// section table so it remains valid even after `mods::title_size` shrinks `SizeOfImage` below
/// `.pcdata`.
///
/// # Safety
/// If `base != 0`, `base` must point to a valid mapped PE image whose headers and import tables
/// remain readable for the duration of this call.
pub(crate) unsafe fn find_iat_slot(base: usize, target_dll: &str, target_fn: &[u8]) -> Option<usize> {
    if base == 0 {
        return None;
    }
    let read_u8 = |off: usize, limit: usize| -> Option<u8> {
        (off < limit).then(|| unsafe { *((base + off) as *const u8) })
    };
    let read_u16 = |off: usize, limit: usize| -> Option<u16> {
        (off.checked_add(2)? <= limit)
            .then(|| unsafe { ((base + off) as *const u16).read_unaligned() })
    };
    let read_u32 = |off: usize, limit: usize| -> Option<u32> {
        (off.checked_add(4)? <= limit)
            .then(|| unsafe { ((base + off) as *const u32).read_unaligned() })
    };
    let read_u64 = |off: usize, limit: usize| -> Option<u64> {
        (off.checked_add(8)? <= limit)
            .then(|| unsafe { ((base + off) as *const u64).read_unaligned() })
    };

    const HEADER_PAGE: usize = 0x1000;
    if read_u16(0, HEADER_PAGE)? != 0x5A4D {
        return None;
    }
    let lfanew = read_u32(0x3C, HEADER_PAGE)? as usize;
    if lfanew > 0x800 || read_u32(lfanew, HEADER_PAGE)? != 0x0000_4550 {
        return None;
    }
    let num_sections = usize::from(read_u16(lfanew + 6, HEADER_PAGE)?);
    let opt_hdr_size = usize::from(read_u16(lfanew + 20, HEADER_PAGE)?);
    let opt = lfanew + 24;
    if read_u16(opt, HEADER_PAGE)? != 0x020B {
        return None;
    }
    let opt_size = read_u32(opt + 56, HEADER_PAGE)?;
    let num_dirs = read_u32(opt + 108, HEADER_PAGE)?;
    if num_dirs < 2 {
        return None;
    }
    let import_rva = read_u32(opt + 120, HEADER_PAGE)? as usize;
    if import_rva == 0 {
        return None;
    }

    let sec_base = opt.checked_add(opt_hdr_size)?;
    let mut max_end = opt_size;
    for i in 0..num_sections.min(96) {
        let sec = sec_base.checked_add(i * 40)?;
        let Some(vsize) = read_u32(sec + 8, HEADER_PAGE) else { break };
        let Some(rva) = read_u32(sec + 12, HEADER_PAGE) else { break };
        let Some(fsize) = read_u32(sec + 16, HEADER_PAGE) else { break };
        max_end = max_end.max(rva.saturating_add(vsize.max(fsize)));
    }
    let limit = max_end as usize;

    let read_cstr = |rva: usize, max_len: usize| -> Option<&[u8]> {
        let mut len = 0usize;
        while len < max_len {
            match read_u8(rva.checked_add(len)?, limit)? {
                0 => {
                    return Some(unsafe {
                        std::slice::from_raw_parts((base + rva) as *const u8, len)
                    });
                }
                _ => len += 1,
            }
        }
        None
    };

    for row in 0..512usize {
        let desc = import_rva.checked_add(row * 20)?;
        let orig_thunk = read_u32(desc, limit)? as usize;
        let name_rva = read_u32(desc + 12, limit)? as usize;
        let first_thunk = read_u32(desc + 16, limit)? as usize;
        if name_rva == 0 && first_thunk == 0 {
            break;
        }
        if orig_thunk == 0 || name_rva == 0 || first_thunk == 0 {
            continue;
        }
        let Some(dll_bytes) = read_cstr(name_rva, 128) else { continue };
        let Ok(dll_str) = std::str::from_utf8(dll_bytes) else { continue };
        if !dll_str.eq_ignore_ascii_case(target_dll) {
            continue;
        }
        for idx in 0..4096usize {
            let entry = read_u64(orig_thunk.checked_add(idx * 8)?, limit)?;
            if entry == 0 {
                break;
            }
            if entry & (1 << 63) != 0 {
                continue;
            }
            let name_at = ((entry & 0x7FFF_FFFF) as usize).checked_add(2)?;
            if read_cstr(name_at, 128) == Some(target_fn) {
                let slot_rva = first_thunk.checked_add(idx * 8)?;
                if slot_rva.checked_add(8)? <= limit && (base + slot_rva).is_multiple_of(8) {
                    return Some(base + slot_rva);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe extern "system" fn fake_blocked(_vk: i32) -> i16 {
        0
    }

    unsafe extern "system" fn fake_pressed(vk: i32) -> i16 {
        if vk == 0x46 { -0x8000_i16 } else { 0 }
    }

    #[test]
    fn finds_iat_slot_even_when_size_of_image_shrunk_below_import_section() {
        let mut img = vec![0u8; 0x3000];
        // DOS header
        img[0..2].copy_from_slice(&0x5A4Du16.to_le_bytes());
        img[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        // PE signature + COFF header (2 sections, OptionalHeader size 0xF0)
        img[0x80..0x84].copy_from_slice(&0x0000_4550u32.to_le_bytes());
        img[0x86..0x88].copy_from_slice(&2u16.to_le_bytes());
        img[0x94..0x96].copy_from_slice(&0xF0u16.to_le_bytes());
        let opt = 0x80 + 24;
        img[opt..opt + 2].copy_from_slice(&0x020Bu16.to_le_bytes());
        // Deliberately shrink OptionalHeader.SizeOfImage to 0x2000 while `.pcdata` is at 0x2000..0x3000!
        img[opt + 56..opt + 60].copy_from_slice(&0x2000u32.to_le_bytes());
        img[opt + 108..opt + 112].copy_from_slice(&16u32.to_le_bytes());
        // Import directory at RVA 0x2100
        img[opt + 120..opt + 124].copy_from_slice(&0x2100u32.to_le_bytes());
        img[opt + 124..opt + 128].copy_from_slice(&40u32.to_le_bytes());

        // Section 0 (.text): 0x1000..0x2000; Section 1 (.pcdata): 0x2000..0x3000
        let sec0 = opt + 0xF0;
        img[sec0 + 8..sec0 + 12].copy_from_slice(&0x1000u32.to_le_bytes());
        img[sec0 + 12..sec0 + 16].copy_from_slice(&0x1000u32.to_le_bytes());
        let sec1 = sec0 + 40;
        img[sec1 + 8..sec1 + 12].copy_from_slice(&0x1000u32.to_le_bytes());
        img[sec1 + 12..sec1 + 16].copy_from_slice(&0x2000u32.to_le_bytes());

        // Descriptor 0: USER32.dll -> ILT at 0x2200, name at 0x2300, IAT at 0x2400
        img[0x2100..0x2104].copy_from_slice(&0x2200u32.to_le_bytes());
        img[0x210C..0x2110].copy_from_slice(&0x2300u32.to_le_bytes());
        img[0x2110..0x2114].copy_from_slice(&0x2400u32.to_le_bytes());
        img[0x2300..0x230B].copy_from_slice(b"USER32.dll\0");

        // Entry 0: GetKeyState at 0x2320; Entry 1: GetAsyncKeyState at 0x2340
        img[0x2322..0x232E].copy_from_slice(b"GetKeyState\0");
        img[0x2342..0x2353].copy_from_slice(b"GetAsyncKeyState\0");
        img[0x2200..0x2208].copy_from_slice(&0x2320u64.to_le_bytes());
        img[0x2208..0x2210].copy_from_slice(&0x2340u64.to_le_bytes());

        let base = img.as_mut_ptr() as usize;
        assert!(base.is_multiple_of(8));
        let slot = unsafe { find_iat_slot(base, "user32.dll", b"GetAsyncKeyState") }
            .expect("should locate GetAsyncKeyState IAT slot");
        assert_eq!(slot, base + 0x2408);

        // Simulate runtime IAT hook patching & unpatching.
        unsafe {
            (slot as *mut usize).write_volatile(fake_pressed as *const () as usize);
            let f1: AsyncKeyStateFn = std::mem::transmute((slot as *const usize).read_volatile());
            assert!(f1(0x46) < 0);

            (slot as *mut usize).write_volatile(fake_blocked as *const () as usize);
            let f2: AsyncKeyStateFn = std::mem::transmute((slot as *const usize).read_volatile());
            assert_eq!(f2(0x46), 0);
        }
    }
}
