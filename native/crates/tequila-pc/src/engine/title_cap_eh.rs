// SPDX-License-Identifier: GPL-3.0-or-later
// Adapted from EngineHook dfd0ad8 (crates/enginehook-adapter/src/title_capacity/{plan,stubs,install}.rs).
//! The 40,000 records of 48 bytes for draws' resources that [`super::record_room`] means to give, in the native renderer's layout too.
//!
//! `record_room` makes the pool longer once its region is laid out, but only in a region of the length it was seen in, 47 MiB. Here that region is
//! 46 MiB longer before it is laid out, for the materials' constants (`render/pool.rs`). So every start of the native version kept the title's 20,000
//! ("record pool: keeping the title's capacity records=20000"), and past those a draw gets the "none" record: it goes without its textures.
//!
//! So the number is changed where the layout reads it, before anything is worked out from it. The pool is the last thing in the region, and the layout
//! stops the game if the region is too short; the region gets a MiB more, which is more than the records need, so there is as much room behind the pool
//! as the title left. What reads the pool's length afterwards (its list of free records and two views) reads the one word the layout writes.
//!
//! `LARP_RECORD_POOL` says how many, as before. `LARP_TITLE_CAP_EH=0` leaves this out, and [`super::map_instances_eh`] with it.
//!
//! Not taken over from EngineHook: its longer list of visible things (that list's bounds are looked after at their old addresses), twice the places of
//! single views (the numbers behind them are built into the programs), and the contexts of batches (`jobpool.rs`).

use super::title_code::{self, Site};
use super::{image, record32};

const SWITCH: &str = "LARP_TITLE_CAP_EH";

/// How many records the title's settings ask for, and how long one is.
const TITLE: u32 = 20_000;
const RECORD: u32 = 48;
/// What the region gets longer by.
const MORE: u64 = 1 << 20;

/// In the layout (+0xcc8170): `mov eax, [rax + 18h]; shl eax, 4; lea ebx, [rax + rax*2]`, the records' number times 48.
const COUNT: Site = Site { at: 0x0CC_83EC, bytes: &[0x8B, 0x40, 0x18, 0xC1, 0xE0, 0x04, 0x8D, 0x1C, 0x40] };
/// Where the title makes the block of the frames' data (+0x5c5ff00): `and r15, ~0ffffh`, with the region's length in the low half of xmm6.
const REGION: Site = Site { at: 0x5C5_FFA3, bytes: &[0x49, 0x81, 0xE7, 0x00, 0x00, 0xFF, 0xFF] };

/// Whether what came from EngineHook is wanted.
pub(super) fn wanted() -> bool {
    super::enabled(SWITCH)
}

/// In place of [`COUNT`]: the same, with `records` where the settings say [`TITLE`]. Another number is the title's own affair, and stays.
fn count_stub(records: u32) -> Vec<u8> {
    let mut code = vec![0x8B, 0x40, 0x18, 0x3D]; // mov eax, [rax + 18h]; cmp eax, TITLE
    code.extend_from_slice(&TITLE.to_le_bytes());
    code.extend_from_slice(&[0x75, 0x05, 0xB8]); // jne over the next; mov eax, records
    code.extend_from_slice(&records.to_le_bytes());
    code.extend_from_slice(&COUNT.bytes[3..]);
    code.push(0xC3);
    code
}

/// In place of [`REGION`]: the same, then `more` is added to the region's length. The title writes rax before it reads it again, and is done with xmm1.
fn region_stub(more: u64) -> Vec<u8> {
    let mut code = REGION.bytes.to_vec();
    code.extend_from_slice(&[0x48, 0xB8]); // mov rax, more
    code.extend_from_slice(&more.to_le_bytes());
    code.extend_from_slice(&[0xC4, 0xE1, 0xF9, 0x6E, 0xC8]); // vmovq xmm1, rax
    code.extend_from_slice(&[0xC5, 0xC9, 0xD4, 0xF1]); // vpaddq xmm6, xmm6, xmm1
    code.extend_from_slice(&[0xC5, 0xF1, 0xEF, 0xC9]); // vpxor xmm1, xmm1, xmm1
    code.push(0xC3);
    code
}

/// # Safety
/// The program of this build is mapped at `base` and nothing of it runs yet.
unsafe fn place(base: usize, records: u32) -> Result<(), String> {
    // The region first: should the second not go in, it is a MiB longer than it need be, and that is all.
    // SAFETY: by contract; the bytes are compared, and are whole instructions no branch enters.
    unsafe {
        title_code::compare(base, &[&COUNT, &REGION])?;
        for (site, stub) in [(&REGION, region_stub(MORE)), (&COUNT, count_stub(records))] {
            larp_loader::call_stub(base + site.at, site.bytes, &stub).map_err(|e| format!("+{:#x}: {e}", site.at))?;
        }
    }
    Ok(())
}

/// Call before the title runs.
pub(super) fn install(hash: &str, base: usize) {
    if !wanted() {
        tracing::info!("record pool: laid out as the title has it ({SWITCH})");
        return;
    }
    if hash != image::BUILD || base == 0 {
        return;
    }
    let Some(records) = record32::wanted(std::env::var("LARP_RECORD_POOL").ok().as_deref()).filter(|&records| records > TITLE) else {
        return;
    };
    // SAFETY: this build's program, before it runs.
    match unsafe { place(base, records) } {
        Ok(()) => tracing::info!("record pool: laid out with {records} records where the title has {TITLE}"),
        Err(why) => tracing::warn!("record pool: laid out as the title has it: {why}"),
    }
}

#[cfg(test)]
mod tests {
    use super::super::title_code::image::Image;
    use super::*;

    const MOST: u32 = 40_000;

    /// Code of the test's own, to call.
    fn runs(code: &[u8]) -> Image {
        let image = Image::new(&[]);
        image.write(0, code);
        image
    }

    #[test]
    fn as_many_as_are_wanted_where_the_title_has_twenty_thousand() {
        // push rbx; mov rax, rcx; call over the end; mov eax, ebx; pop rbx; ret
        let mut code = vec![0x53, 0x48, 0x89, 0xC8, 0xE8, 4, 0, 0, 0, 0x89, 0xD8, 0x5B, 0xC3];
        code.extend(count_stub(MOST));
        let image = runs(&code);
        // SAFETY: the code just written, with this signature.
        let bytes: extern "system" fn(*const [u32; 7]) -> u32 = unsafe { std::mem::transmute(image.base) };
        for (has, gets) in [(TITLE, MOST), (0, 0), (TITLE - 1, TITLE - 1), (TITLE + 1, TITLE + 1), (30_000, 30_000)] {
            let settings = [7, 7, 7, 7, 7, 7, has];
            assert_eq!(bytes(&settings), gets * RECORD, "{has}");
        }
    }

    #[test]
    fn only_the_region_gets_longer() {
        // sub rsp, 28h; movdqu [rsp], xmm6; movdqu xmm6, [rcx]; mov [rsp + 18h], r15; mov r15, [rcx + 10h]; call over the end; movdqu [rcx], xmm6;
        // mov [rcx + 10h], r15; mov r15, [rsp + 18h]; movdqu xmm6, [rsp]; add rsp, 28h; ret
        let mut code = vec![0x48, 0x83, 0xEC, 0x28, 0xF3, 0x0F, 0x7F, 0x34, 0x24, 0xF3, 0x0F, 0x6F, 0x31, 0x4C, 0x89, 0x7C, 0x24, 0x18, 0x4C, 0x8B, 0x79, 0x10];
        let after = [
            0xF3, 0x0F, 0x7F, 0x31, 0x4C, 0x89, 0x79, 0x10, 0x4C, 0x8B, 0x7C, 0x24, 0x18, 0xF3, 0x0F, 0x6F, 0x34, 0x24, 0x48, 0x83, 0xC4, 0x28, 0xC3,
        ];
        code.push(0xE8);
        code.extend_from_slice(&(after.len() as u32).to_le_bytes());
        code.extend_from_slice(&after);
        code.extend(region_stub(MORE));
        let image = runs(&code);
        // SAFETY: the code just written, with this signature.
        let run: extern "system" fn(*mut [u64; 3]) = unsafe { std::mem::transmute(image.base) };
        // The region, the one behind it, and a page's length before it is rounded down.
        let mut lengths = [93 << 20, 122 << 20, 0x2_FFFF];
        run(&mut lengths);
        assert_eq!(lengths, [94 << 20, 122 << 20, 0x2_0000]);
    }

    #[test]
    fn the_records_fit_what_the_title_does_with_them() {
        let (title, most) = (u64::from(TITLE * RECORD), u64::from(MOST * RECORD));
        // The layout rounds the pool's end up to 128 bytes, and the block is made of pieces of 64 KiB.
        assert!(MORE >= most - title + 127 && MORE.is_multiple_of(1 << 16));
        // The list of free records is made for less than six MiB (+0xcc133d), and a record's number has 17 bits, all set: none.
        const { assert!(MOST * RECORD <= 0x5F_FFFF && MOST < 0x1_FFFF) };
        // The most `LARP_RECORD_POOL` can say is what the title's list of records given back in a frame has places for.
        let room = larp_game::hooks::hooks(image::BUILD).and_then(|hooks| hooks.record_room).unwrap();
        assert_eq!((record32::wanted(None), record32::wanted(Some("99999"))), (Some(MOST), Some(MOST)));
        assert_eq!((room.most, room.record), (MOST as usize, RECORD as usize));
        // Why this is here: the region is longer than the one `record_room` knows.
        assert!(!room.seen.contains(&(93 << 20)) && room.seen.contains(&(47 << 20)));
    }

    #[test]
    fn both_places_are_called_or_neither() {
        let sites = [&COUNT, &REGION];
        let image = Image::new(&sites);
        image.refuses_other_code(&sites, |base| {
            // SAFETY: the test's image, which nothing runs.
            unsafe { place(base, MOST) }
        });
        // SAFETY: as above.
        unsafe { place(image.base, MOST) }.unwrap();
        for site in sites {
            let now = image.read(site.at, site.bytes.len());
            assert_eq!(now[0], 0xE8);
            assert!(now[5..].iter().all(|&byte| byte == 0x90), "+{:#x}", site.at);
            let by = i32::from_le_bytes(now[1..5].try_into().unwrap());
            let stub = (image.base + site.at + 5).wrapping_add_signed(by as isize);
            let ours = if site.at == COUNT.at { count_stub(MOST) } else { region_stub(MORE) };
            // SAFETY: the page the loader made for it, for good.
            assert_eq!(unsafe { std::slice::from_raw_parts(stub as *const u8, ours.len()) }, ours);
        }
    }

    /// The title's own code of both functions, on a copy of the program: what it lays out by.
    #[test]
    #[ignore = "needs the retail image (TEQUILA_TEST_PROGRAM)"]
    fn the_retail_code_lays_out_forty_thousand() {
        use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
        static ASKED: [AtomicU64; 5] = [const { AtomicU64::new(0) }; 5];
        extern "system" fn slot_bytes(_: usize, _: u32) -> u32 {
            32
        }
        extern "system" fn block(own: u64, more: u64, first: u64, second: u64, third: u64) -> bool {
            ASKED.iter().zip([own, more, first, second, third]).for_each(|(to, asked)| to.store(asked, Relaxed));
            true
        }
        let table = [slot_bytes as *const () as usize; 16];
        let device = [table.as_ptr() as usize];
        let laid_out = |ours: bool| {
            let base = super::super::program_tests::lay_out().base;
            // SAFETY: the test's own copy: the settings, the device and the function that asks for memory are stood in for, and the layout's function
            // is left right after it has written the pool's length (+0xcc83fb).
            unsafe {
                let put = |rva: usize, value: u64| ((base + rva) as *mut u64).write_unaligned(value);
                put(0x875_9D00, device.as_ptr() as u64);
                put(0xA94_3918, 93 << 20);
                put(0xA94_3920, 122 << 20);
                larp_loader::replace(base + 0x1E8_6440, &[0x55, 0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x53], block as *const () as usize)
                    .unwrap();
                ((base + 0xCC_83FB) as *mut u8).write(0xC3);
                if ours {
                    place(base, MOST).unwrap();
                }
                let make: extern "system" fn() -> bool = std::mem::transmute(base + 0x5C5_FF00);
                assert!(make());
                // push rbx; mov rax, rcx; call rdx; pop rbx; ret
                let start = runs(&[0x53, 0x48, 0x89, 0xC8, 0xFF, 0xD2, 0x5B, 0xC3]);
                let start: (extern "system" fn(*const [u32; 7], usize), Image) = (std::mem::transmute::<usize, _>(start.base), start);
                start.0(&[0, 0, 0, 0, 0, 0, TITLE], base + COUNT.at);
                let word = |rva: usize| ((base + rva) as *const u64).read_unaligned();
                (ASKED.each_ref().map(|asked| asked.load(Relaxed))[3..].to_vec(), [word(0x75D_F170), word(0x75D_F178)], word(0x77A_E300) as u32)
            }
        };
        assert_eq!(laid_out(false), (vec![93 << 20, 122 << 20], [93 << 20, 122 << 20], TITLE * RECORD));
        assert_eq!(laid_out(true), (vec![94 << 20, 122 << 20], [94 << 20, 122 << 20], MOST * RECORD));
    }
}
