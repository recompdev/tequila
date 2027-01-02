//! Reads what the tool needs of a PE file: architecture, sections, imports and exports.
//! Every offset comes from an untrusted file, so every read is bounds checked and every list is capped.

const MAX_SECTIONS: usize = 96;
const MAX_DLLS: usize = 1024;
const MAX_NAMES: usize = 65_536;
/// Longest import or export name read; decorated C++ names run long.
const MAX_NAME_LEN: usize = 4096;

pub const EXECUTE: u32 = 0x2000_0000;
pub const WRITE: u32 = 0x8000_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arch {
    X64,
    X86,
    Other(u16),
}

impl Arch {
    pub fn name(self) -> &'static str {
        match self {
            Arch::X64 => "x64",
            Arch::X86 => "x86",
            Arch::Other(_) => "other",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Import {
    pub dll: String,
    /// Imports by ordinal are written `#<ordinal>`.
    pub functions: Vec<String>,
    /// Loaded on first use, so a missing file does not stop the load.
    pub delayed: bool,
}

#[derive(Debug, Clone)]
pub struct Section {
    pub name: String,
    pub virtual_size: u32,
    /// File offset of the section's bytes.
    pub raw: u32,
    pub raw_size: u32,
    pub flags: u32,
    pub entropy: f64,
}

#[derive(Debug, Clone)]
pub struct Pe {
    pub arch: Arch,
    pub imports: Vec<Import>,
    pub exports: Vec<String>,
    pub sections: Vec<Section>,
}

/// Shannon entropy in bits per byte, 0 to 8.
pub fn entropy(data: &[u8]) -> f64 {
    if data.is_empty() {
        return 0.0;
    }
    let mut counts = [0u64; 256];
    for &b in data {
        counts[b as usize] += 1;
    }
    let total = data.len() as f64;
    counts
        .iter()
        .filter(|&&n| n > 0)
        .map(|&n| n as f64 / total)
        .map(|p| -p * p.log2())
        .sum::<f64>()
        // Turns the `-0.0` of a single repeated byte into `0.0`.
        + 0.0
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    data.get(at..at.checked_add(2)?)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    data.get(at..at.checked_add(4)?)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn u64_at(data: &[u8], at: usize) -> Option<u64> {
    Some(u64::from(u32_at(data, at)?) | u64::from(u32_at(data, at.checked_add(4)?)?) << 32)
}

struct Image<'a> {
    data: &'a [u8],
    /// `(rva, size, file offset)` of each section's bytes.
    maps: Vec<(u32, u32, u32)>,
}

impl Image<'_> {
    fn offset(&self, rva: u32) -> Option<usize> {
        self.maps
            .iter()
            .find(|&&(start, size, _)| rva >= start && rva - start < size)
            .and_then(|&(start, _, raw)| (raw as usize).checked_add((rva - start) as usize))
    }

    fn name(&self, rva: u32) -> Option<String> {
        let rest = self.data.get(self.offset(rva)?..)?;
        let end = rest.iter().take(MAX_NAME_LEN).position(|&b| b == 0)?;
        Some(String::from_utf8_lossy(&rest[..end]).into_owned())
    }
}

/// `None` when the file is not a PE at all, `Err` when it claims to be one and is cut short or broken.
pub fn parse(data: &[u8]) -> Option<Result<Pe, String>> {
    if !data.starts_with(b"MZ") {
        return None;
    }
    let header = u32_at(data, 0x3c)? as usize;
    if data.get(header..header.checked_add(4)?) != Some(b"PE\0\0".as_slice()) {
        return None;
    }
    Some(body(data, header).ok_or_else(|| "truncated or malformed PE headers".to_owned()))
}

fn body(data: &[u8], header: usize) -> Option<Pe> {
    let arch = match u16_at(data, header.checked_add(4)?)? {
        0x8664 => Arch::X64,
        0x14c => Arch::X86,
        other => Arch::Other(other),
    };
    let count = usize::from(u16_at(data, header.checked_add(6)?)?).min(MAX_SECTIONS);
    let optional = header.checked_add(24)?;
    let optional_size = usize::from(u16_at(data, header.checked_add(20)?)?);
    let wide = match u16_at(data, optional)? {
        0x20b => true,
        0x10b => false,
        _ => return None,
    };
    let (base, directories) = if wide {
        (
            u64_at(data, optional.checked_add(24)?)?,
            optional.checked_add(112)?,
        )
    } else {
        (
            u64::from(u32_at(data, optional.checked_add(28)?)?),
            optional.checked_add(96)?,
        )
    };
    let directory_count = u32_at(data, directories - 4)?.min(16) as usize;
    let directory = |index: usize| {
        (index < directory_count)
            .then(|| u32_at(data, directories + index * 8))
            .flatten()
            .filter(|&rva| rva != 0)
    };

    let mut sections = Vec::new();
    let mut maps = Vec::new();
    // Sections may overlap: all of them together are measured over no more than the file's size.
    let mut unmeasured = data.len();
    for i in 0..count {
        let at = optional.checked_add(optional_size)?.checked_add(i * 40)?;
        let name = data.get(at..at.checked_add(8)?)?;
        let name = String::from_utf8_lossy(name)
            .trim_end_matches('\0')
            .to_owned();
        let field = |offset: usize| u32_at(data, at.checked_add(offset)?);
        let virtual_size = field(8)?;
        let rva = field(12)?;
        let raw_size = field(16)?;
        let raw = field(20)?;
        let flags = field(36)?;
        let bytes: &[u8] = if raw_size == 0 {
            &[]
        } else {
            let start = raw as usize;
            data.get(start..start.checked_add(raw_size as usize)?)?
        };
        maps.push((rva, bytes.len() as u32, raw));
        let measured = bytes.len().min(unmeasured);
        unmeasured -= measured;
        sections.push(Section {
            name,
            virtual_size,
            raw,
            raw_size,
            flags,
            entropy: entropy(&bytes[..measured]),
        });
    }
    let image = Image { data, maps };
    let mut imports = Vec::new();
    let mut budget = MAX_NAMES;
    if let Some(rva) = directory(1) {
        let table = image.offset(rva)?;
        for i in 0..MAX_DLLS {
            let at = table.checked_add(i * 20)?;
            let (lookup, name, addresses) = (
                u32_at(data, at)?,
                u32_at(data, at.checked_add(12)?)?,
                u32_at(data, at.checked_add(16)?)?,
            );
            if name == 0 {
                break;
            }
            let dll = image.name(name)?;
            let thunks = if lookup != 0 { lookup } else { addresses };
            imports.push(Import {
                dll,
                functions: functions(&image, thunks, wide, &mut budget)?,
                delayed: false,
            });
        }
    }
    if let Some(rva) = directory(13) {
        let table = image.offset(rva)?;
        for i in 0..MAX_DLLS {
            let at = table.checked_add(i * 32)?;
            let (attributes, name, names) = (
                u32_at(data, at)?,
                u32_at(data, at.checked_add(4)?)?,
                u32_at(data, at.checked_add(16)?)?,
            );
            if name == 0 {
                break;
            }
            // Old linkers wrote addresses here instead of RVAs.
            let rva = |v: u32| {
                if attributes & 1 != 0 {
                    v
                } else {
                    u64::from(v).wrapping_sub(base) as u32
                }
            };
            let dll = image.name(rva(name))?;
            imports.push(Import {
                dll,
                functions: functions(
                    &image,
                    if names == 0 { 0 } else { rva(names) },
                    wide,
                    &mut budget,
                )?,
                delayed: true,
            });
        }
    }
    let mut exports = Vec::new();
    if let Some(rva) = directory(0) {
        let table = image.offset(rva)?;
        let count = (u32_at(data, table.checked_add(24)?)? as usize).min(MAX_NAMES);
        if count > 0 {
            let names = image.offset(u32_at(data, table.checked_add(32)?)?)?;
            for i in 0..count {
                let rva = u32_at(data, names.checked_add(i * 4)?)?;
                exports.push(image.name(rva)?);
            }
        }
    }
    exports.sort();
    Some(Pe {
        arch,
        imports,
        exports,
        sections,
    })
}

/// The names a thunk table lists; a `thunks` of 0 means there is none. `None` when it is broken.
fn functions(image: &Image, thunks: u32, wide: bool, budget: &mut usize) -> Option<Vec<String>> {
    let mut out = Vec::new();
    if thunks == 0 {
        return Some(out);
    }
    let table = image.offset(thunks)?;
    let step = if wide { 8 } else { 4 };
    while *budget > 0 {
        let at = table.checked_add(out.len() * step)?;
        let thunk = if wide {
            u64_at(image.data, at)?
        } else {
            u64::from(u32_at(image.data, at)?)
        };
        if thunk == 0 {
            break;
        }
        let by_ordinal = thunk >> (step * 8 - 1) != 0;
        let name = if by_ordinal {
            format!("#{}", thunk & 0xffff)
        } else {
            image.name((thunk as u32).checked_add(2)?)?
        };
        out.push(name);
        *budget -= 1;
    }
    Some(out)
}

/// Small valid PE files for the tests.
#[cfg(test)]
pub mod sample {
    pub struct Spec<'a> {
        pub machine: u16,
        pub imports: &'a [(&'a str, &'a [&'a str])],
        pub exports: &'a [&'a str],
        pub code: Vec<u8>,
        pub code_flags: u32,
    }

    impl Default for Spec<'_> {
        fn default() -> Self {
            Spec {
                machine: 0x8664,
                imports: &[],
                exports: &[],
                code: vec![0xcc; 0x200],
                code_flags: 0x6000_0020,
            }
        }
    }

    fn put16(data: &mut [u8], at: usize, v: u16) {
        data[at..at + 2].copy_from_slice(&v.to_le_bytes());
    }

    fn put32(data: &mut [u8], at: usize, v: u32) {
        data[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    fn append(table: &mut Vec<u8>, bytes: &[u8]) -> u32 {
        let at = 0x10000 + table.len() as u32;
        table.extend_from_slice(bytes);
        table.resize(table.len().next_multiple_of(8), 0);
        at
    }

    pub fn build(spec: &Spec) -> Vec<u8> {
        const TABLES: u32 = 0x10000;
        let code_size = spec.code.len().next_multiple_of(0x200);
        let mut tables = Vec::new();

        let descriptors = append(&mut tables, &vec![0; (spec.imports.len() + 1) * 20]);
        for (i, (dll, functions)) in spec.imports.iter().enumerate() {
            let name = append(&mut tables, format!("{dll}\0").as_bytes());
            let mut thunks = Vec::new();
            for function in *functions {
                let hint = append(&mut tables, format!("\0\0{function}\0").as_bytes());
                thunks.extend_from_slice(&u64::from(hint).to_le_bytes());
            }
            thunks.extend_from_slice(&[0; 8]);
            let thunks = append(&mut tables, &thunks);
            let at = (descriptors - TABLES) as usize + i * 20;
            put32(&mut tables, at, thunks);
            put32(&mut tables, at + 12, name);
            put32(&mut tables, at + 16, thunks);
        }
        let export = append(&mut tables, &[0; 40]);
        let names: Vec<u8> = spec
            .exports
            .iter()
            .flat_map(|e| append(&mut tables, format!("{e}\0").as_bytes()).to_le_bytes())
            .collect();
        let names = append(&mut tables, &names);
        put32(
            &mut tables,
            (export - TABLES) as usize + 24,
            spec.exports.len() as u32,
        );
        put32(&mut tables, (export - TABLES) as usize + 32, names);
        let tables_size = tables.len().next_multiple_of(0x200);

        let mut data = vec![0; 0x400 + code_size + tables_size];
        data[..2].copy_from_slice(b"MZ");
        put32(&mut data, 0x3c, 0x40);
        data[0x40..0x44].copy_from_slice(b"PE\0\0");
        put16(&mut data, 0x44, spec.machine);
        put16(&mut data, 0x46, 2);
        put16(&mut data, 0x54, 240);
        let optional = 0x58;
        put16(&mut data, optional, 0x20b);
        put32(&mut data, optional + 108, 16);
        if !spec.exports.is_empty() {
            put32(&mut data, optional + 112, export);
        }
        if !spec.imports.is_empty() {
            put32(&mut data, optional + 120, descriptors);
        }
        let sections = [
            (b".text\0\0\0", 0x1000, code_size, 0x400, spec.code_flags),
            (
                b".rdata\0\0",
                TABLES,
                tables_size,
                0x400 + code_size,
                0x4000_0040,
            ),
        ];
        for (i, (name, rva, size, raw, flags)) in sections.into_iter().enumerate() {
            let at = optional + 240 + i * 40;
            data[at..at + 8].copy_from_slice(name);
            put32(&mut data, at + 8, size as u32);
            put32(&mut data, at + 12, rva);
            put32(&mut data, at + 16, size as u32);
            put32(&mut data, at + 20, raw as u32);
            put32(&mut data, at + 36, flags);
        }
        data[0x400..0x400 + spec.code.len()].copy_from_slice(&spec.code);
        data[0x400 + code_size..0x400 + code_size + tables.len()].copy_from_slice(&tables);
        data
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entropy_of_flat_and_uniform_data() {
        assert_eq!(entropy(&[]), 0.0);
        assert_eq!(entropy(&[5; 100]), 0.0);
        let uniform: Vec<u8> = (0..=255).collect();
        assert!((entropy(&uniform) - 8.0).abs() < 1e-9);
    }

    #[test]
    fn a_single_byte_value_has_positive_zero_entropy() {
        assert!(entropy(&[5; 100]).is_sign_positive());
    }

    /// Offset of the first section header in a sample.
    const HEADERS: usize = 0x58 + 240;

    fn put(data: &mut [u8], at: usize, v: u32) {
        data[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    #[test]
    fn truncated_sections_and_bad_tables_are_refused() {
        let data = sample::build(&sample::Spec {
            imports: &[("a.dll", &["f"])],
            exports: &["e"],
            ..Default::default()
        });
        assert!(parse(&data).unwrap().is_ok());
        assert!(parse(&data[..data.len() - 1]).unwrap().is_err());
        // The export and import directories.
        for at in [0x58 + 112, 0x58 + 120] {
            let mut broken = data.clone();
            put(&mut broken, at, 0x00ff_0000);
            assert!(parse(&broken).unwrap().is_err(), "{at:#x}");
        }
    }

    #[test]
    fn overlapping_sections_are_measured_once() {
        let mut data = sample::build(&sample::Spec {
            code: (0..=255).cycle().take(0x200).collect(),
            ..Default::default()
        });
        let len = data.len() as u32;
        data[0x46] = 8;
        for i in 0..8 {
            let at = HEADERS + i * 40;
            put(&mut data, at + 16, len);
            put(&mut data, at + 20, 0);
        }
        let pe = parse(&data).unwrap().unwrap();
        assert_eq!(pe.sections.len(), 8);
        assert!(pe.sections[0].entropy > 0.0);
        assert!(pe.sections[1..].iter().all(|s| s.entropy == 0.0));
    }

    #[test]
    fn reads_a_minimal_file() {
        let data = sample::build(&sample::Spec {
            imports: &[
                ("KERNEL32.dll", &["Sleep", "ExitProcess"]),
                ("other.dll", &["go"]),
            ],
            exports: &["vise_plugin_init", "a"],
            ..Default::default()
        });
        let pe = parse(&data).unwrap().unwrap();
        assert_eq!(pe.arch, Arch::X64);
        assert_eq!(pe.imports.len(), 2);
        assert_eq!(pe.imports[0].functions, ["Sleep", "ExitProcess"]);
        assert_eq!(pe.exports, ["a", "vise_plugin_init"]);
        assert_eq!(pe.sections[0].name, ".text");
    }

    #[test]
    fn other_and_broken_files() {
        assert!(parse(b"print('hello')").is_none());
        assert!(parse(b"MZ").is_none());
        let data = sample::build(&sample::Spec::default());
        assert!(parse(&data[..0x60]).unwrap().is_err());
        // No cut or flipped byte may panic.
        for end in 0..data.len() {
            let _ = parse(&data[..end]);
        }
        for at in 0..0x200 {
            let mut broken = data.clone();
            broken[at] ^= 0xff;
            let _ = parse(&broken);
        }
    }
}
