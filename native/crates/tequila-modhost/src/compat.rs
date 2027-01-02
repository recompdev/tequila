//! What can be told about an existing mod file and a failed load, without running anything.

use crate::abi::Status;
use object::read::pe::{ImageNtHeaders, ImageOptionalHeader, PeFile, PeFile32, PeFile64};
use object::{LittleEndian as LE, Object, pe};

/// A plain sentence for the `GetLastError` of a failed `LoadLibrary`.
pub fn error_meaning(win32_code: u32) -> &'static str {
    match win32_code {
        5 => {
            "Access was denied: check the file's permissions and whether another program holds it."
        }
        32 => "Another program is using the file: close it and try again.",
        87 => "Windows rejected a parameter: the file or a dependency may not suit this system.",
        126 => "The file or a DLL it needs was not found.",
        127 => "A needed function is missing: a dependency is the wrong version.",
        193 => {
            "Not a valid program for this system: it is damaged or built for another processor (x64 is required)."
        }
        225 => "Antivirus software blocked the file as a virus or unwanted program.",
        577 => "Windows could not verify the file's digital signature and blocked it.",
        998 => "Invalid memory access: the file crashed while it was starting.",
        1114 => "The file's start-up routine failed.",
        1260 => "A group policy of Windows blocked the file: ask your administrator.",
        1455 => {
            "Windows is out of virtual memory: close other programs or enlarge the paging file."
        }
        4551 => "An Application Control policy of Windows blocked the file.",
        14001 => {
            "The side-by-side configuration is wrong: a required Visual C++ runtime is missing."
        }
        _ => "Unrecognized Windows error.",
    }
}

/// Executable bytes above this many bits of entropy each are taken as packed or encrypted.
const PACKED_ENTROPY: f64 = 7.2;
const ENTROPY_MIN_BYTES: usize = 1024;
const PACKER_SECTIONS: [&[u8]; 6] = [
    b"UPX0",
    b"UPX1",
    b".vmp0",
    b".vmp1",
    b".themida",
    b".MPRESS1",
];

/// An export that shows a DLL stands in for a system DLL of that name.
const PROXIES: [(&[u8], &str); 9] = [
    (b"XInputGetState", "xinput"),
    (b"DirectInput8Create", "dinput8.dll"),
    (b"DirectSoundCreate8", "dsound.dll"),
    (b"GetFileVersionInfoW", "version.dll"),
    (b"timeBeginPeriod", "winmm.dll"),
    (b"D3D11CreateDevice", "d3d11.dll"),
    (b"D3D12CreateDevice", "d3d12.dll"),
    (b"CreateDXGIFactory", "dxgi.dll"),
    (b"WinHttpOpen", "winhttp.dll"),
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PeClass {
    pub is_x64: bool,
    pub is_dll: bool,
    pub is_packed: bool,
    /// Exports `vise_plugin_init`.
    pub is_vise_plugin: bool,
    /// Imports from `ViceHook.dll`, or names it and its script registration to look them up.
    pub is_vicehook_client: bool,
    /// Exports, imports or names `vise_core_set_game_image`.
    pub uses_set_game_image: bool,
    /// The system DLLs whose exports it offers.
    pub proxies: Vec<&'static str>,
}

fn entropy(data: &[u8]) -> f64 {
    let mut counts = [0usize; 256];
    for &byte in data {
        counts[usize::from(byte)] += 1;
    }
    let total = data.len() as f64;
    counts
        .iter()
        .filter(|&&c| c != 0)
        .map(|&c| c as f64 / total)
        .map(|p| -p * p.log2())
        .sum()
}

/// Whether `bytes` holds `name` as a whole NUL-terminated ASCII or UTF-16LE string, any case.
fn names(bytes: &[u8], name: &[u8]) -> bool {
    let wide: Vec<u8> = name.iter().chain(&[0]).flat_map(|&c| [c, 0]).collect();
    bytes
        .windows(name.len() + 1)
        .any(|w| w[name.len()] == 0 && w[..name.len()].eq_ignore_ascii_case(name))
        || bytes
            .windows(wide.len())
            .any(|w| w.eq_ignore_ascii_case(&wide))
}

/// `InvalidArg` for what is not a readable PE file.
pub fn classify_pe_bytes(bytes: &[u8]) -> Result<PeClass, Status> {
    if let Ok(file) = PeFile64::parse(bytes) {
        Ok(classify(&file, bytes))
    } else {
        PeFile32::parse(bytes)
            .map(|file| classify(&file, bytes))
            .map_err(|_| Status::InvalidArg)
    }
}

fn classify<'data, Pe: ImageNtHeaders>(file: &PeFile<'data, Pe>, bytes: &'data [u8]) -> PeClass {
    let header = file.nt_headers().file_header();
    let mut class = PeClass {
        is_x64: header.machine.get(LE) == pe::IMAGE_FILE_MACHINE_AMD64
            && file.nt_headers().optional_header().magic() == pe::IMAGE_NT_OPTIONAL_HDR64_MAGIC,
        is_dll: header.characteristics.get(LE).contains(pe::IMAGE_FILE_DLL),
        ..PeClass::default()
    };

    class.is_packed = file.section_table().iter().any(|section| {
        if PACKER_SECTIONS.contains(&section.raw_name()) {
            return true;
        }
        section
            .characteristics
            .get(LE)
            .contains(pe::IMAGE_SCN_MEM_EXECUTE)
            && section
                .pe_data(bytes)
                .is_ok_and(|data| data.len() >= ENTROPY_MIN_BYTES && entropy(data) > PACKED_ENTROPY)
    });

    // A damaged table only means that nothing is learnt from it.
    if let Ok(exports) = file.exports() {
        for export in exports.map_while(Result::ok) {
            let Some(name) = export.name().into_name() else {
                continue;
            };
            class.is_vise_plugin |= name == b"vise_plugin_init";
            class.uses_set_game_image |= name == b"vise_core_set_game_image";
            if let Some(&(_, dll)) = PROXIES.iter().find(|(symbol, _)| *symbol == name)
                && !class.proxies.contains(&dll)
            {
                class.proxies.push(dll);
            }
        }
    }
    if let Ok(imports) = file.imports() {
        for import in imports.map_while(Result::ok) {
            class.is_vicehook_client |= import.library().eq_ignore_ascii_case(b"ViceHook.dll");
            class.uses_set_game_image |=
                import.name().into_name() == Some(b"vise_core_set_game_image".as_slice());
        }
    }
    // Lookups at run time leave only the strings.
    class.is_vicehook_client |=
        !class.is_vise_plugin && names(bytes, b"ViceHook.dll") && names(bytes, b"scriptRegister");
    class.uses_set_game_image |= names(bytes, b"vise_core_set_game_image");
    class
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT_RVA: u32 = 0x1000;
    const RDATA_RVA: u32 = 0x10000;
    const EXEC: u32 = 0x6000_0020;
    const READ: u32 = 0x4000_0040;

    fn put16(out: &mut [u8], at: usize, value: u16) {
        out[at..at + 2].copy_from_slice(&value.to_le_bytes());
    }
    fn put32(out: &mut [u8], at: usize, value: u32) {
        out[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn here(rdata: &[u8]) -> u32 {
        RDATA_RVA + rdata.len() as u32
    }

    fn text_at(rdata: &mut Vec<u8>, text: &str) -> u32 {
        let rva = here(rdata);
        rdata.extend_from_slice(text.as_bytes());
        rdata.push(0);
        rva
    }

    /// A small PE32+ with a code section and, in a second one, the export and import tables.
    fn build(
        machine: u16,
        flags: u16,
        code: &[u8],
        exports: &[&str],
        imports: &[(&str, &str)],
    ) -> Vec<u8> {
        let mut rdata = vec![0u8; 8];
        let mut export_dir = (0, 0);
        if !exports.is_empty() {
            let start = rdata.len();
            rdata.resize(start + 40, 0);
            let functions = here(&rdata);
            for _ in exports {
                rdata.extend_from_slice(&TEXT_RVA.to_le_bytes());
            }
            let name_rvas: Vec<u32> = exports
                .iter()
                .map(|name| text_at(&mut rdata, name))
                .collect();
            let dll_name = text_at(&mut rdata, "test.dll");
            let names = here(&rdata);
            for rva in name_rvas {
                rdata.extend_from_slice(&rva.to_le_bytes());
            }
            let ordinals = here(&rdata);
            for index in 0..exports.len() as u16 {
                rdata.extend_from_slice(&index.to_le_bytes());
            }
            let count = exports.len() as u32;
            for (field, value) in [
                (12, dll_name),
                (16, 1),
                (20, count),
                (24, count),
                (28, functions),
                (32, names),
                (36, ordinals),
            ] {
                put32(&mut rdata, start + field, value);
            }
            export_dir = (RDATA_RVA + start as u32, (rdata.len() - start) as u32);
        }
        let mut import_dir = (0, 0);
        if !imports.is_empty() {
            let mut entries = Vec::new();
            for &(library, symbol) in imports {
                let name = text_at(&mut rdata, library);
                let hint = here(&rdata);
                rdata.extend_from_slice(&[0, 0]);
                text_at(&mut rdata, symbol);
                let thunks = here(&rdata);
                rdata.extend_from_slice(&u64::from(hint).to_le_bytes());
                rdata.extend_from_slice(&[0; 8]);
                entries.push((name, thunks));
            }
            let start = rdata.len();
            rdata.resize(start + 20 * (entries.len() + 1), 0);
            for (i, (name, thunks)) in entries.into_iter().enumerate() {
                for (field, value) in [(0, thunks), (12, name), (16, thunks)] {
                    put32(&mut rdata, start + 20 * i + field, value);
                }
            }
            import_dir = (RDATA_RVA + start as u32, (rdata.len() - start) as u32);
        }

        let text_raw = code.len().max(1).next_multiple_of(0x200);
        let rdata_raw = rdata.len().next_multiple_of(0x200);
        let mut out = vec![0u8; 0x400 + text_raw + rdata_raw];
        put16(&mut out, 0, 0x5A4D);
        put32(&mut out, 0x3C, 0x40);
        put32(&mut out, 0x40, 0x4550);
        put16(&mut out, 0x44, machine);
        put16(&mut out, 0x46, 2);
        put16(&mut out, 0x54, 240);
        put16(&mut out, 0x56, flags);
        let optional = 0x58;
        put16(&mut out, optional, 0x20B);
        put32(&mut out, optional + 32, 0x1000);
        put32(&mut out, optional + 36, 0x200);
        put32(&mut out, optional + 56, 0x20000);
        put32(&mut out, optional + 60, 0x400);
        put32(&mut out, optional + 108, 16);
        for (index, (rva, size)) in [export_dir, import_dir].into_iter().enumerate() {
            put32(&mut out, optional + 112 + 8 * index, rva);
            put32(&mut out, optional + 116 + 8 * index, size);
        }
        let sections = [
            (".text", TEXT_RVA, 0x400, text_raw, EXEC),
            (".rdata", RDATA_RVA, 0x400 + text_raw, rdata_raw, READ),
        ];
        for (i, (name, rva, at, size, characteristics)) in sections.into_iter().enumerate() {
            let header = optional + 240 + 40 * i;
            out[header..header + name.len()].copy_from_slice(name.as_bytes());
            put32(&mut out, header + 8, size as u32);
            put32(&mut out, header + 12, rva);
            put32(&mut out, header + 16, size as u32);
            put32(&mut out, header + 20, at as u32);
            put32(&mut out, header + 36, characteristics);
        }
        out[0x400..0x400 + code.len()].copy_from_slice(code);
        out[0x400 + text_raw..0x400 + text_raw + rdata.len()].copy_from_slice(&rdata);
        out
    }

    fn noise(len: usize) -> Vec<u8> {
        let mut state = 0x2545_F491_4F6C_DD1Du64;
        (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                (state >> 32) as u8
            })
            .collect()
    }

    #[test]
    fn known_error_codes() {
        let unknown = error_meaning(0xFFFF);
        for code in [
            5, 32, 87, 126, 127, 193, 225, 577, 998, 1114, 1260, 1455, 4551, 14001,
        ] {
            assert_ne!(error_meaning(code), unknown, "{code}");
        }
    }

    #[test]
    fn architecture_and_kind() {
        let dll = classify_pe_bytes(&build(0x8664, 0x2022, &[0xC3], &[], &[])).unwrap();
        assert_eq!(
            dll,
            PeClass {
                is_x64: true,
                is_dll: true,
                ..PeClass::default()
            }
        );
        let other = classify_pe_bytes(&build(0xAA64, 0x0022, &[0xC3], &[], &[])).unwrap();
        assert!(!other.is_x64 && !other.is_dll);
        assert_eq!(classify_pe_bytes(b"MZ"), Err(Status::InvalidArg));
        assert_eq!(classify_pe_bytes(&[0; 4096]), Err(Status::InvalidArg));
    }

    #[test]
    fn packed_code() {
        assert!(
            classify_pe_bytes(&build(0x8664, 0x2022, &noise(0x2000), &[], &[]))
                .unwrap()
                .is_packed
        );
        assert!(
            !classify_pe_bytes(&build(0x8664, 0x2022, &[0x90; 0x2000], &[], &[]))
                .unwrap()
                .is_packed
        );
    }

    #[test]
    fn exports_and_imports() {
        let plugin =
            classify_pe_bytes(&build(0x8664, 0x2022, &[0xC3], &["vise_plugin_init"], &[])).unwrap();
        assert!(plugin.is_vise_plugin && !plugin.is_vicehook_client && plugin.proxies.is_empty());

        let client = build(
            0x8664,
            0x2022,
            &[0xC3],
            &[],
            &[("VICEHOOK.dll", "scriptWait")],
        );
        assert!(classify_pe_bytes(&client).unwrap().is_vicehook_client);

        let core = build(0x8664, 0x2022, &[0xC3], &["vise_core_set_game_image"], &[]);
        assert!(classify_pe_bytes(&core).unwrap().uses_set_game_image);

        let proxy = build(
            0x8664,
            0x2022,
            &[0xC3],
            &["XInputGetState", "DirectInput8Create"],
            &[],
        );
        assert_eq!(
            classify_pe_bytes(&proxy).unwrap().proxies,
            ["xinput", "dinput8.dll"]
        );
    }

    #[test]
    fn run_time_lookups_are_seen_in_the_strings() {
        let looks_up = build(
            0x8664,
            0x2022,
            b"ViceHook.dll\0scriptRegister\0vise_core_set_game_image\0",
            &[],
            &[],
        );
        let class = classify_pe_bytes(&looks_up).unwrap();
        assert!(class.is_vicehook_client && class.uses_set_game_image);
    }

    #[test]
    fn wide_strings_are_seen_too() {
        // As `LoadLibraryW` takes the name; `GetProcAddress` stays narrow.
        let mut code: Vec<u8> = "vicehook.DLL\0"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        code.extend_from_slice(b"scriptRegister\0");
        let class = classify_pe_bytes(&build(0x8664, 0x2022, &code, &[], &[])).unwrap();
        assert!(class.is_vicehook_client);
        assert!(!names(b"V\0i\0", b"Vi"));
    }
}
