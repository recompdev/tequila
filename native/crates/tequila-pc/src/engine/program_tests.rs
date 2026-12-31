//! With `TEQUILA_TEST_PROGRAM=<its exe>` and `--include-ignored`, lay out the game's program as Windows would and apply the engine changes
//! in startup order. Each must find the bytes it expects and leave the others in place. None of the game's code runs.
use windows_sys::Win32::System::Memory::{MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc};

/// A program laid out in memory, for good (what is put into it stays reachable).
pub(crate) struct Laid {
    pub(super) info: larp_pe::ImageInfo,
    pub base: usize,
}

pub(crate) fn lay_out() -> Laid {
    let file = std::fs::read(std::env::var_os("TEQUILA_TEST_PROGRAM").expect("TEQUILA_TEST_PROGRAM")).unwrap();
    assert_eq!(blake3::hash(&file).to_hex().as_str(), crate::title::BUILD, "another build of the game");
    laid_out(&file)
}

pub(super) fn laid_out(file: &[u8]) -> Laid {
    let info = larp_pe::ImageInfo::parse(file).unwrap();
    let bytes = info.size_of_image as usize;
    // SAFETY: memory of the test's own, as large as the program says.
    let base = unsafe { VirtualAlloc(std::ptr::null(), bytes, MEM_RESERVE | MEM_COMMIT, PAGE_EXECUTE_READWRITE) } as usize;
    assert_ne!(base, 0);
    // SAFETY: the headers lie in front of the first section.
    unsafe { std::ptr::copy_nonoverlapping(file.as_ptr(), base as *mut u8, 0x400.min(file.len())) };
    for section in &info.sections {
        let n = section.file_size.min(section.virtual_size) as usize;
        let from = &file[section.file_offset as usize..][..n];
        // SAFETY: the section lies in the program.
        unsafe { std::ptr::copy_nonoverlapping(from.as_ptr(), (base + section.rva as usize) as *mut u8, n) };
    }
    relocate(file, &info, base);
    Laid { info, base }
}

/// The program's own addresses, for where it lies now.
fn relocate(file: &[u8], info: &larp_pe::ImageInfo, base: usize) {
    const PREFERRED: u64 = 0x1_4000_0000;
    let table = info.sections.iter().find(|s| s.name.starts_with(".reloc")).expect("it can be moved");
    let blocks = &file[table.file_offset as usize..][..table.file_size.min(table.virtual_size) as usize];
    let u32_at = |at: usize| u32::from_le_bytes(blocks[at..at + 4].try_into().unwrap());
    let mut at = 0;
    while at + 8 <= blocks.len() && u32_at(at + 4) >= 8 {
        let (page, bytes) = (u32_at(at) as usize, u32_at(at + 4) as usize);
        for entry in blocks[at + 8..at + bytes].chunks_exact(2).map(|e| u16::from_le_bytes([e[0], e[1]])) {
            if entry >> 12 == 10 {
                let place = (base + page + usize::from(entry & 0xFFF)) as *mut u64;
                // SAFETY: the table names places in the program.
                unsafe { place.write_unaligned(place.read_unaligned() - PREFERRED + base as u64) };
            }
        }
        at += bytes;
    }
}

/// What the changes say of themselves (`TEQUILA_TEST_LOG=1`, `--nocapture`).
struct Print;

impl tracing::Subscriber for Print {
    fn enabled(&self, of: &tracing::Metadata<'_>) -> bool {
        *of.level() <= tracing::Level::INFO
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        struct Line(String);
        impl tracing::field::Visit for Line {
            fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
                use std::fmt::Write;
                let _ = if field.name() == "message" { write!(self.0, " {value:?}") } else { write!(self.0, " {field}={value:?}") };
            }
        }
        let mut line = Line(event.metadata().level().to_string());
        event.record(&mut line);
        println!("{}", line.0);
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

/// Places whose changes only warn if they do not fit: each must be another than the program's own.
const CHANGED: &[(usize, &str)] = &[
    (0x00B1_8F8C, "texture streaming scale"),
    (0x04FC_AB68, "texture streaming at speed"),
    (0xDA_B0EE, "a child that is gone"),
    (0xDA_B157, "a child that is gone, the second place"),
    (0x04A9_D780, "repairs"),
    (0x00C3_2580, "an empty pool of elements"),
    (0x05AD_A160, "contexts of a frame's batches"),
    (0x0247_8E22, "the block with the pools of records"),
    (0x050C_EF10, "how large the small pools are"),
    (0x050E_477F, "a motion task's lock, the driver"),
    (0x0021_7E36, "a motion task's lock, timed"),
    (0x050E_4B88, "a motion task's lock, untimed"),
    (0x0021_7F59, "a sleep on a motion task's lock"),
    (0x0542_26BF, "a sleep on a motion task's lock, the last"),
    (0x0262_6830, "a vehicle buffer pool, giving"),
    (0x0262_6930, "a vehicle buffer pool, taking"),
    (0x00AD_5100, "a vehicle buffer pool, again"),
    (0x00C3_263B, "the trap of an empty pool"),
    (0x050E_B9D3, "the search for an instance"),
    (0x003B_10A5, "hair in the sun"),
    (0x0509_8940, "a join of the main thread's"),
    (0x005D_F640, "a wait of the main thread's"),
    (0x04DA_4240, "waking workers"),
    (0x0221_C3B9, "a worker's sleep"),
    (0x0221_C25C, "a worker's question"),
    (0x0005_6AB7, "the first of the 44 counters"),
    (0x0555_E8B4, "the last of the 44 counters"),
    (0x04D9_F2F8, "a division by four"),
    (0x04DA_9EC0, "the look through a sparse table"),
    (0x4B40, "the engine's lock"),
    (0x0031_F12B, "the view through the eyes, looked at"),
    (0x04D9_DA60, "the queue of jobs"),
    (0x00DC_576F, "where a tree becomes flat"),
    (0x0005_1C8C, "which of a tree's meshes"),
    (0x0646_D1E0, "a tree's distances"),
    (0x01EE_A9E0, "the reflections' reset"),
    (0x0358_D170, "the reflections' end"),
    (0x000A_8AE7, "how small an object the reflections keep"),
    (0x000A_8B7C, "how small an object the reflections keep, through an opening"),
    (0x016E_FAB6, "RT scene fill for path traced plant shadows"),
    (0x01DF_5040, "the start of the levels of detail"),
    (0x0235_6CC2, "whether the pause menu has Exit Game"),
];

/// Check the full instruction ranges even when the retail image is unavailable.
#[test]
fn weather_sites_fit_the_image_without_overlapping() {
    let w = super::places().unwrap().weather.unwrap();
    let mut sites = super::weather::expected_sites(&w);
    sites.sort_unstable_by_key(|&(_, rva, _)| rva);
    let mut end = 0;
    for (name, rva, bytes) in sites {
        assert!(rva >= end, "{name} at +{rva:#x} overlaps the preceding weather change ending at +{end:#x}");
        end = rva + bytes.len();
        assert!(end <= super::image::BYTES, "{name} ends outside the program at +{end:#x}");
    }
}

#[test]
#[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
fn every_change_of_the_engine_fits_the_program_and_the_others() {
    // (Only if it is asked for: without a log the changes must go in as well.)
    if std::env::var_os("TEQUILA_TEST_LOG").is_some() {
        let _ = tracing::subscriber::set_global_default(Print);
    }
    let laid = lay_out();
    // SAFETY: the program of this build, of which nothing ever runs.
    unsafe {
        larp_loader::taken_for_own_program();
        super::threads::recording_threads(laid.base);
        // Match startup order. The audio queue must coexist with the decoder hooks.
        tequila_sound::install(laid.base, tequila_sound::Host::default()).unwrap();
        super::install(laid.base).unwrap();
        super::install_weather(laid.base).unwrap();
        super::install_exit_game(laid.base);
        super::finish(laid.base, &laid.info);
        // Compared with a second one, which nothing has touched.
        let own = lay_out();
        let at = |base: usize, rva: usize| std::slice::from_raw_parts((base + rva) as *const u8, 10);
        let same: Vec<_> = CHANGED.iter().filter(|(rva, _)| at(laid.base, *rva) == at(own.base, *rva)).collect();
        assert!(same.is_empty(), "not changed: {same:x?}");
        for (option, sites) in [
            ("LARP_AUDIO_RING_8", &[0x5CC_ABB0, 0x3A_80B0, 0x3E_1500, 0x4DC_BC10, 0x43A_6B40, 0x43A_F57B][..]),
            ("LARP_PHONE_EXPOSURE", &[0x3C2_3680, 0x3C3_5F40]),
            ("LARP_STREET_LAMPS", &[0x3D7_5FA4, 0xB0_C9BD]),
            ("LARP_BUFFER_DEADLINE", &[0x142_0E90, 0x259_67D0]),
            ("LARP_PC_HAND_OVER", &[0x2A_451D]),
            ("LARP_WATER_STEP", &[0x262_66F3, 0xAA_2A63, 0xAA_2A9A]),
        ] {
            let enabled = if option == "LARP_AUDIO_RING_8" { super::audio_cmd_ring::is_wanted() } else { super::enabled(option) };
            for &rva in sites {
                assert_eq!(at(laid.base, rva) != at(own.base, rva), enabled, "{option} at title+{rva:#x}");
            }
        }
        let w = super::places().unwrap().weather.unwrap();
        for (name, rva, _) in super::weather::expected_sites(&w) {
            assert_ne!(at(laid.base, rva), at(own.base, rva), "the weather at +{rva:#x} ({name})");
        }
        let patch = w.overtime_persist_patch;
        assert_eq!(&at(laid.base, patch.rva)[..patch.new.len()], patch.new);
        assert!(super::weather::installed(), "the weather hooks were not published");
        // Full-detail reflections, and raw ones over them.
        for _ in 0..2 {
            super::ultra::trace_whole_grid(own.base);
            for rva in [0x06B4_D780, 0x06B4_D880, 0x06B4_D980] {
                assert_eq!(at(own.base, rva), [0; 10], "the grid at +{rva:#x}");
            }
        }
        // Last, as nothing calls it yet; and once more over what is there.
        for _ in 0..2 {
            super::raw_reflections::arm(own.base).unwrap();
            for (rva, new) in super::raw_reflections::places_changed() {
                assert_eq!(&at(own.base, rva)[..new.len().min(10)], &new[..new.len().min(10)]);
            }
        }
    }
}
