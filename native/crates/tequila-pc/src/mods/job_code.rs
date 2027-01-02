//! Whether a mod has to do with the engine's code for its jobs and its lock, which [`super::JOB_HOOKS`] change too. Only then those are left out.
//!
//! Ours go in after the mods have loaded, and most mods never look at that code. One that does shows it in one of two ways:
//! - it has changed the code while it loaded: [`Before`] compares the program with what it was;
//! - it will look for it later, from a thread of its own: then its file holds an address of that code, or the bytes it knows it by ([`touches`]).
//!
//! VISE loads its plugins later, but where they lie is known, so they and its own files are looked through too ([`Before::vise`]).
//!
//! Where neither can be told (a file that cannot be read or that unpacks itself, a host that loads further plugins, a client of ViceHook's that loads only
//! once ours are in) the answer is yes, as it was for every mod before. It is a heuristic: a mod that makes up an address as it runs is not seen.
//! `LARP_MODS_KEEP_JOB_HOOKS=0` is for that one.

use std::path::{Path, PathBuf};

/// Where the game's program wants to be mapped; mods made from a disassembly have such addresses.
const IMAGE_BASE: u64 = 0x1_4000_0000;

/// A piece of the engine's code that ours change or call.
struct Place {
    rva: usize,
    len: usize,
    /// Its first bytes are like no other function's: whoever has them means this one.
    known_by: bool,
}

const fn place(rva: usize, len: usize, known_by: bool) -> Place {
    Place { rva, len, known_by }
}

/// Those of `engine/{futex,jobs,joinwake,spins}.rs`.
const PLACES: [Place; 16] = [
    // The engine's lock. (It begins like many functions.)
    place(0x4B40, 12, false),
    // The wait for an event, and the wait for a descriptor.
    place(0x17_84D0, 12, false),
    place(0x5D_F600, 81, true),
    // A worker asks for a job, and sleeps.
    place(0x221_C25C, 5, false),
    place(0x221_C3B9, 9, false),
    // The pools end: the watch over stranded jobs lets go of them there.
    place(0x221_C3F0, 14, false),
    // The pools and their queues.
    place(0x4D9_D9F0, 33, true),
    place(0x4D9_DA50, 11, false),
    place(0x4D9_DA60, 15, true),
    place(0x4DA_4200, 60, true),
    place(0x4DA_4240, 150, true),
    place(0x582_CAB0, 21, true),
    // The wait for a graph of jobs.
    place(0x509_8940, 5, false),
    place(0x509_8990, 9, false),
    // (Calls in the above, by which a mod may name them.)
    place(0x5D_F640, 5, false),
    place(0x4DA_42B1, 5, false),
];

/// So many of a place's first bytes tell it from every other.
const KNOWN: usize = 16;
/// The same written out as text; a pattern there often has gaps further on.
const KNOWN_AS_TEXT: usize = 12;
/// An address below this, without the base, is a number like any other.
const TELLING_RVA: usize = 0x100_0000;
/// Larger than any mod's own code: not read.
const TOO_LARGE: u64 = 256 << 20;

/// The program's [`PLACES`] as they were before any mod.
pub(super) struct Before {
    base: usize,
    code: Vec<Vec<u8>>,
}

impl Before {
    /// `None`: there is no such program at `base`.
    pub(super) fn read(base: usize) -> Option<Self> {
        let end = PLACES.iter().map(|place| place.rva + place.len).max()?;
        if base == 0 || super::mapped_image_size(base).is_none_or(|size| size < end as u64) {
            return None;
        }
        Some(Self { base, code: read(base) })
    }

    /// The first place that is not as it was.
    pub(super) fn changed(&self) -> Option<usize> {
        first_changed(&self.code, &read(self.base))
    }

    /// Why ours have to go for VISE, whose files lie in `dirs`, and for what it loads; empty: they need not.
    pub(super) fn vise(&self, dirs: &[PathBuf]) -> Vec<String> {
        if !dirs.iter().any(|dir| dir.join("vise_core.dll").is_file()) {
            return vec!["VISE loads plugins of its own, and its files were not found".into()];
        }
        let mut why = Vec::new();
        let mut files = Vec::new();
        for dir in dirs {
            if !plugins_are_beside(&dir.join("vise.ini")) {
                why.push("VISE loads plugins from another folder".into());
            }
            files.extend(libraries(dir, 0, &mut why).into_iter().filter(|path| vises_own(path)));
            files.extend(libraries(&dir.join("plugins"), PLUGIN_FOLDERS, &mut why));
        }
        why.extend(files.iter().filter_map(|path| self.look(path)));
        why
    }

    /// Why ours have to go for the mod at `path`; `None`: it has nothing to do with them.
    pub(super) fn clash(&self, path: &Path) -> Option<String> {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        if super::ASI_HOSTS.iter().any(|host| name.eq_ignore_ascii_case(host)) {
            return Some(format!("{name} loads plugins of its own"));
        }
        if super::vicehook::legacy_scanner(path) {
            return Some(format!("{name} loads what is in the mods folder itself"));
        }
        if name.eq_ignore_ascii_case("sixm_host.dll") && path.with_file_name("sixm-mods").exists() {
            return Some(format!("{name} loads what is in sixm-mods"));
        }
        self.look(path)
    }

    /// As [`Self::clash`], by what is in the file alone.
    fn look(&self, path: &Path) -> Option<String> {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let file = match std::fs::metadata(path) {
            Ok(data) if data.len() > TOO_LARGE => return Some(format!("{name} is too large to look through")),
            Ok(_) => std::fs::read(path),
            Err(why) => Err(why),
        };
        match file {
            Ok(file) => touches(&file, &self.code).map(|why| format!("{name} {why}")),
            Err(why) => Some(format!("{name} could not be read ({why})")),
        }
    }
}

/// The DLL that Windows loads for the game and that starts VISE.
pub(super) const VISE_PROXY: &str = "xinput1_4.dll";
/// A plugin may bring libraries along, in folders of its own: so deep they are looked for.
const PLUGIN_FOLDERS: usize = 8;

/// Whether every [`VISE_PROXY`] in `dirs` is VISE's, and there is one.
pub(super) fn vise_starts_from(dirs: &[PathBuf]) -> bool {
    let mut proxies = dirs.iter().map(|dir| dir.join(VISE_PROXY)).filter(|path| path.is_file()).peekable();
    proxies.peek().is_some()
        && proxies.all(|path| {
            std::fs::metadata(&path).is_ok_and(|data| data.len() <= TOO_LARGE)
                && std::fs::read(&path).is_ok_and(|file| memchr::memmem::find(&file, b"vise_core_bootstrap\0").is_some())
        })
}

/// Whether `path` is a library that comes with VISE and lies beside its core.
fn vises_own(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
    ["vise_core.dll", "vicehook.dll", VISE_PROXY].contains(&name.as_str()) || (name.starts_with("vise_") && name.ends_with("_hook.dll"))
}

/// Whether VISE with these settings loads its plugins from `plugins` beside it, as it does without any.
fn plugins_are_beside(settings: &Path) -> bool {
    let text = match std::fs::read(settings) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(why) => return why.kind() == std::io::ErrorKind::NotFound,
    };
    text.lines()
        .filter_map(|line| line.split_once('='))
        .filter(|(key, _)| key.trim().eq_ignore_ascii_case("plugins_dir"))
        .all(|(_, dir)| dir.trim().trim_matches(['"', '\'']).trim_end_matches(['/', '\\']).eq_ignore_ascii_case("plugins"))
}

/// The DLLs and ASIs in `dir` and so many `folders` deep in it, but for disabled ones. What cannot be listed is added to `why`.
fn libraries(dir: &Path, folders: usize, why: &mut Vec<String>) -> Vec<PathBuf> {
    let entries = match std::fs::read_dir(dir).and_then(Iterator::collect::<Result<Vec<_>, _>>) {
        Ok(entries) => entries,
        Err(error) => {
            if error.kind() != std::io::ErrorKind::NotFound {
                why.push(format!("{} could not be listed ({error})", dir.display()));
            }
            return Vec::new();
        }
    };
    let mut found = Vec::new();
    for path in entries.into_iter().map(|entry| entry.path()) {
        if path.is_dir() {
            if path.file_name().is_some_and(|name| larp_modman::is_disabled_dir(&name.to_string_lossy())) {
                continue;
            }
            if folders > 1 {
                found.extend(libraries(&path, folders - 1, why));
            } else if folders == 1 {
                why.push(format!("{} is too deep to look through", path.display()));
            }
        } else if super::has_ext(&path, "dll") || super::has_ext(&path, "asi") {
            found.push(path);
        }
    }
    found
}

fn read(base: usize) -> Vec<Vec<u8>> {
    // SAFETY: inside the mapped program's code, as `Before::read` has checked.
    PLACES.iter().map(|place| unsafe { std::slice::from_raw_parts((base + place.rva) as *const u8, place.len) }.to_vec()).collect()
}

fn first_changed(before: &[Vec<u8>], now: &[Vec<u8>]) -> Option<usize> {
    PLACES.iter().zip(before.iter().zip(now)).find(|(_, (before, now))| before != now).map(|(place, _)| place.rva)
}

/// What in the DLL `file` has to do with the [`PLACES`], whose bytes are `code`.
fn touches(file: &[u8], code: &[Vec<u8>]) -> Option<String> {
    match unpacks_itself(file) {
        None => return Some("is no DLL that can be looked through".into()),
        Some(true) => return Some("unpacks itself, so nobody can tell what it changes".into()),
        Some(false) => {}
    }
    let mut wanted: Vec<(Vec<u8>, usize)> = Vec::new();
    for (place, code) in PLACES.iter().zip(code) {
        wanted.push(((IMAGE_BASE + place.rva as u64).to_le_bytes().to_vec(), place.rva));
        if place.rva >= TELLING_RVA {
            wanted.push(((place.rva as u32).to_le_bytes().to_vec(), place.rva));
        }
        if place.known_by {
            wanted.push((code[..KNOWN.min(code.len())].to_vec(), place.rva));
            let text = |upper: bool| {
                let bytes: Vec<String> = code[..KNOWN_AS_TEXT].iter().map(|b| if upper { format!("{b:02X}") } else { format!("{b:02x}") }).collect();
                bytes.join(" ").into_bytes()
            };
            wanted.extend([(text(true), place.rva), (text(false), place.rva)]);
        }
    }
    find_any(file, &wanted).map(|rva| format!("knows the engine's code for its jobs (+{rva:#x})"))
}

/// The number that goes with the first of `wanted` (two bytes or more each) found in `data`, in one pass.
fn find_any(data: &[u8], wanted: &[(Vec<u8>, usize)]) -> Option<usize> {
    let mut begins = vec![false; 1 << 16];
    for (bytes, _) in wanted {
        begins[usize::from(u16::from_le_bytes([bytes[0], bytes[1]]))] = true;
    }
    data.windows(2)
        .enumerate()
        .filter(|(_, two)| begins[usize::from(u16::from_le_bytes([two[0], two[1]]))])
        .find_map(|(at, _)| wanted.iter().find(|(bytes, _)| data[at..].starts_with(bytes)).map(|&(_, rva)| rva))
}

/// Whether the code of the DLL `file` is made only as it runs: a section to be run that is empty in the file, or that may be written.
/// `None`: it is no DLL.
fn unpacks_itself(file: &[u8]) -> Option<bool> {
    const RUN: u32 = 0x2000_0000;
    const WRITE: u32 = 0x8000_0000;
    let word = |at: usize| Some(u32::from_le_bytes(file.get(at..at.checked_add(4)?)?.try_into().ok()?));
    let half = |at: usize| Some(usize::from(u16::from_le_bytes(file.get(at..at.checked_add(2)?)?.try_into().ok()?)));
    let header = word(0x3C)? as usize;
    if !file.starts_with(b"MZ") || file.get(header..header.checked_add(4)?)? != b"PE\0\0" {
        return None;
    }
    let first = header + 24 + half(header + 20)?;
    for section in 0..half(header + 6)? {
        let at = first + section * 40;
        let (size, in_file, flags) = (word(at + 8)?, word(at + 16)?, word(at + 36)?);
        if flags & RUN != 0 && (flags & WRITE != 0 || (size != 0 && in_file == 0)) {
            return Some(true);
        }
    }
    Some(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A DLL with one section of these flags, `text` in it.
    fn dll(flags: u32, in_file: u32, text: &[u8]) -> Vec<u8> {
        let mut file = vec![0; 0x200];
        file[..2].copy_from_slice(b"MZ");
        file[0x3C] = 0x80;
        file[0x80..0x84].copy_from_slice(b"PE\0\0");
        file[0x86] = 1;
        file[0x94] = 0xF0;
        let section = 0x80 + 24 + 0xF0;
        file[section + 8..section + 12].copy_from_slice(&0x1000u32.to_le_bytes());
        file[section + 16..section + 20].copy_from_slice(&in_file.to_le_bytes());
        file[section + 36..section + 40].copy_from_slice(&flags.to_le_bytes());
        file.extend(text);
        file
    }

    const CODE: u32 = 0x6000_0020;

    /// Bytes for each place, no two alike.
    fn code() -> Vec<Vec<u8>> {
        PLACES.iter().enumerate().map(|(n, place)| (0..place.len).map(|i| (0x41 + n * 7 + i * 13) as u8).collect()).collect()
    }

    fn in_a_mod(text: &[u8]) -> Option<String> {
        touches(&dll(CODE, 0x200, text), &code())
    }

    #[test]
    fn a_mod_that_knows_nothing_of_the_jobs_is_harmless() {
        assert_eq!(in_a_mod(b"a phone, its pictures and GetModuleHandleW"), None);
        // An address of something else, and small numbers that only look like one of ours.
        assert_eq!(in_a_mod(&(IMAGE_BASE + 0x1A3_0100).to_le_bytes()), None);
        assert_eq!(in_a_mod(&0x4B40u32.to_le_bytes()), None);
        // The lock begins as many functions do.
        assert_eq!(in_a_mod(&code()[0]), None);
    }

    #[test]
    fn a_mod_that_names_the_jobs_code_is_told() {
        let code = code();
        for (place, code) in PLACES.iter().zip(&code) {
            let said = format!("{:#x}", place.rva);
            let by_address = in_a_mod(&(IMAGE_BASE + place.rva as u64).to_le_bytes()).unwrap();
            assert!(by_address.contains(&said), "{by_address}");
            if place.rva >= TELLING_RVA {
                assert!(in_a_mod(&(place.rva as u32).to_le_bytes()).is_some(), "{said}");
            }
            if place.known_by {
                assert!(in_a_mod(&code[..KNOWN.min(code.len())]).is_some(), "{said}");
                let text: Vec<String> = code.iter().take(KNOWN_AS_TEXT).map(|b| format!("{b:02X}")).collect();
                let text = format!("{} ? ? E8", text.join(" "));
                assert!(in_a_mod(text.as_bytes()).is_some() && in_a_mod(text.to_lowercase().as_bytes()).is_some(), "{said}");
            }
        }
    }

    #[test]
    fn what_cannot_be_looked_through_counts_as_a_clash() {
        assert!(touches(b"", &code()).is_some());
        assert!(touches(b"MZ, but no program", &code()).is_some());
        assert!(touches(&dll(CODE, 0, b""), &code()).unwrap().contains("unpacks"));
        assert!(touches(&dll(CODE | 0x8000_0000, 0x200, b""), &code()).unwrap().contains("unpacks"));
        // Data may be empty in the file and written.
        assert_eq!(touches(&dll(0xC000_0080, 0, b""), &code()), None);
    }

    #[test]
    fn the_files_of_mods_are_read() {
        let folder = std::env::temp_dir().join(format!("tequila-job-code-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let before = Before { base: 0, code: code() };
        let clash = |name: &str, bytes: &[u8]| {
            let path = folder.join(name);
            std::fs::write(&path, bytes).unwrap();
            before.clash(&path)
        };
        let phone = clash("phonemod-v5.2.1.dll", &dll(CODE, 0x200, b"phone"));
        let jobs = clash("jobs.asi", &dll(CODE, 0x200, &0x4DA_4240u32.to_le_bytes()));
        let host = clash("ViceHook.dll", &dll(CODE, 0x200, b"plugins"));
        let gone = before.clash(&folder.join("gone.dll"));
        std::fs::remove_dir_all(&folder).unwrap();
        assert_eq!(phone, None);
        assert!(jobs.unwrap().starts_with("jobs.asi knows"));
        assert!(host.unwrap().contains("plugins"));
        assert!(gone.unwrap().contains("could not be read"));
    }

    #[test]
    fn what_loads_others_is_a_clash_and_an_input_mod_is_none() {
        let folder = std::env::temp_dir().join(format!("tequila-job-hosts-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let before = Before { base: 0, code: code() };
        let clash = |name: &str, text: &[u8]| {
            let path = folder.join(name);
            std::fs::write(&path, dll(CODE, 0x200, text)).unwrap();
            before.clash(&path)
        };
        let wide: Vec<u8> = "LARP_MODS_DISABLE".encode_utf16().flat_map(u16::to_le_bytes).collect();
        let scanner = [&wide[..], b"\0FindFirstFileW\0LoadLibraryW\0"].concat();
        let (scans, renamed) = (clash("xinput1_4.dll", &scanner), clash("other.dll", &scanner));
        let (pad, controls) = (clash("XInput1_4.dll", b"XInputGetState"), clash("PC Controls.asi", b"GetRawInputData\0LoadLibraryW\0"));
        let alone = clash("sixm_host.dll", b"host");
        std::fs::create_dir(folder.join("sixm-mods")).unwrap();
        let with_mods = clash("sixm_host.dll", b"host");
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(scans.unwrap().contains("mods folder"));
        assert_eq!([renamed, pad, controls, alone], [None, None, None, None]);
        assert!(with_mods.unwrap().contains("sixm-mods"));
    }

    /// What is said of a VISE with these files; its core is there too.
    fn vise_with(test: &str, files: &[(&str, &[u8])]) -> Vec<String> {
        let folder = std::env::temp_dir().join(format!("tequila-job-vise-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let core = dll(CODE, 0x200, b"core");
        for (name, bytes) in [("vise_core.dll", &core[..])].iter().chain(files) {
            let path = folder.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
        let why = Before { base: 0, code: code() }.vise(std::slice::from_ref(&folder));
        std::fs::remove_dir_all(&folder).unwrap();
        why
    }

    fn harmless() -> Vec<u8> {
        dll(CODE, 0x200, b"menu")
    }

    fn jobs() -> Vec<u8> {
        dll(CODE, 0x200, &0x4DA_4240u32.to_le_bytes())
    }

    #[test]
    fn vise_with_harmless_plugins_is_no_clash() {
        let plain = harmless();
        let why = vise_with("plain", &[("ViceHook.dll", &plain), ("xinput1_4.dll", &plain), ("plugins/vise-menu.asi", &plain), ("vise.ini", b"[vise]\nplugins_dir = plugins\n")]);
        assert_eq!(why, Vec::<String>::new());
    }

    #[test]
    fn a_plugin_of_vise_that_knows_the_jobs_is_a_clash() {
        let why = vise_with("plugin", &[("plugins/Jobs.ASI", &jobs())]);
        assert!(why.len() == 1 && why[0].starts_with("Jobs.ASI knows"), "{why:?}");
    }

    #[test]
    fn a_library_a_plugin_of_vise_brings_along_is_looked_through() {
        let why = vise_with("deep", &[("plugins/modmee.asi", &harmless()), ("plugins/modmee_core/core.dll", &jobs())]);
        assert!(why.len() == 1 && why[0].starts_with("core.dll knows"), "{why:?}");
    }

    #[test]
    fn vises_own_libraries_are_looked_through() {
        for name in ["ViceHook.dll", "vise_kelvaroq_hook.dll"] {
            let why = vise_with("own", &[(name, &jobs())]);
            assert!(why.len() == 1 && why[0].starts_with(&format!("{name} knows")), "{why:?}");
        }
    }

    #[test]
    fn a_disabled_plugin_of_vise_is_no_clash() {
        assert_eq!(vise_with("disabled", &[("plugins/.disabled/jobs.asi", &jobs())]), Vec::<String>::new());
    }

    #[test]
    fn vise_with_plugins_elsewhere_is_a_clash() {
        let why = vise_with("elsewhere", &[("vise.ini", b"[vise]\r\nPlugins_Dir = 'D:/other'\r\n")]);
        assert!(why.len() == 1 && why[0].contains("another folder"), "{why:?}");
    }

    #[test]
    fn vise_whose_files_are_not_found_is_a_clash() {
        let why = Before { base: 0, code: code() }.vise(&[]);
        assert!(why.len() == 1 && why[0].contains("not found"), "{why:?}");
    }

    #[test]
    fn a_changed_place_is_found() {
        let (before, mut now) = (code(), code());
        assert_eq!(first_changed(&before, &now), None);
        let at = PLACES.iter().position(|place| place.rva == 0x4DA_4240).unwrap();
        now[at][3] ^= 1;
        assert_eq!(first_changed(&before, &now), Some(0x4DA_4240));
        // Too small for the game's program, as this one is, or none at all.
        assert!(Before::read(0).is_none());
    }

    /// Whoever adds a hook there names it below, and so has it watched.
    #[test]
    fn every_hook_in_the_jobs_code_is_one_of_the_places() {
        let sources = [
            include_str!("../engine/futex.rs"),
            include_str!("../engine/joinwake.rs"),
            include_str!("../engine/jobs.rs"),
            include_str!("../engine/spins.rs"),
        ];
        let mut hooked: Vec<&str> = Vec::new();
        for source in sources {
            for call in ["larp_loader::detour(", "larp_loader::replace(", "larp_loader::call_site(", "larp_loader::call_stub(", "callhook::hook_entry("] {
                for (at, _) in source.match_indices(call) {
                    let place = source[at + call.len()..].trim_start().strip_prefix("base + ").unwrap();
                    hooked.push(&place[..place.find(',').unwrap()]);
                }
            }
        }
        hooked.sort_unstable();
        let known = ["DESC_WAIT_CALL", "SHUTDOWN", "SYSDEP_WAIT", "SYSDEP_WAKE", "WAIT_END", "WAIT_RESET", "call.at", "fixes.critical_lock.rva", "fixes.mpmc_pop.rva"];
        assert_eq!(hooked, known);
    }

    /// Every place ours change is watched.
    #[test]
    fn the_places_are_those_of_the_engine() {
        let sources =
            [include_str!("../engine/futex.rs"), include_str!("../engine/joinwake.rs"), include_str!("../engine/jobs.rs")].concat().replace('_', "").to_lowercase();
        let watched = |rva: usize| PLACES.iter().any(|place| (place.rva..place.rva + place.len).contains(&rva));
        for name in ["sysdepwake", "sysdepwait", "waitreset", "waitend", "createpool", "poolpop", "queueempty", "queuepop", "signalpending", "wakeworkers",
            "descwaitfn", "descwaitcall", "waitthunk", "asks", "sleeps", "wakes", "shutdown"]
        {
            let constant = [format!("const {name}: usize = 0x"), format!("const {name}: call = call {{ at: 0x")];
            let digits = constant.iter().find_map(|c| sources.split_once(c.as_str())).unwrap_or_else(|| panic!("{name} is gone")).1;
            let digits = &digits[..digits.find(|c: char| !c.is_ascii_hexdigit()).unwrap()];
            assert!(watched(usize::from_str_radix(digits, 16).unwrap()), "{name} +{digits}");
        }
        let fixes = larp_game::hooks::hooks(crate::title::BUILD).unwrap().spin_fixes.unwrap();
        for function in [fixes.critical_lock, fixes.mpmc_pop] {
            assert!(watched(function.rva), "+{:x}", function.rva);
        }
    }
}
