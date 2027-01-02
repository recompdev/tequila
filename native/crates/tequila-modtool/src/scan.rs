//! Looks through a Tequila folder, and through single mod files.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use larp_modman::proxies;

use crate::json::{self, Value, obj, strings};
use crate::manifest;
use crate::pe::{self, Arch, Pe};

/// Larger files are listed and not read.
const MAX_FILE: u64 = 512 * 1024 * 1024;
const MAX_DEPTH: usize = 4;
const HIGH_ENTROPY: f64 = 7.2;
/// The launcher's record of its packages, only ever read.
const LAUNCHER_STATE: &str = "ModLibrary/state.json";
const MAX_STATE: u64 = 128 * 1024 * 1024;
const MAX_BUNDLE_MANIFEST: u64 = 4 * 1024 * 1024;
const MAX_BUNDLE_LINES: usize = 100_000;
const BUNDLE_SUFFIXES: [&str; 3] = ["-fichiers.txt", "-files.txt", "-manifest.txt"];

/// Tequila's own libraries and those it ships with.
const SYSTEM_FILES: [&str; 5] = [
    "tequila_native.dll",
    "tequila-modhost.dll",
    "tequila_modhost.dll",
    "sdl3.dll",
    "d3d12core.dll",
];

const VISE_PLUGINS: [&str; 5] = [
    "vise-luau.asi",
    "vise-menu.asi",
    "vise-mnk.asi",
    "vise-textures.asi",
    "vise-vfs.asi",
];

/// Runtime libraries that mods bring with them.
const HELPERS: [&str; 10] = [
    "python3.dll",
    "python312.dll",
    "libcrypto-3.dll",
    "libssl-3.dll",
    "libffi-8.dll",
    "sqlite3.dll",
    "vcruntime140.dll",
    "vcruntime140_1.dll",
    "uikit.dll",
    "wardrobestudioarchives.dll",
];

const EXPORTS: [&str; 5] = [
    "vise_plugin_init",
    "vise_core_set_game_image",
    "scriptRegister",
    "tq_mod_init_v1",
    "MfgUnlockCoreLoaded",
];

/// Drop-in names beyond `larp_modman::proxies`, which Tequila's own table does not load.
const OTHER_PROXIES: [&str; 8] = [
    "d3d11.dll",
    "dsound.dll",
    "dbghelp.dll",
    "winhttp.dll",
    "wininet.dll",
    "xinput1_3.dll",
    "xinput9_1_0.dll",
    "opengl32.dll",
];

/// Folders the launcher keeps optional packages in: what is in them is stored, not set up in the game.
const STORES: [&str; 3] = ["mfg", "dlss-int8", "OptiScaler"];

/// MFG Unlocker 0.6.1 to 1.2.1, of its releases at `github.com/dashdogy/MFG-Unlocker`. The older of them have no export to know them by.
const LEGACY_UNLOCKERS: [&str; 8] = [
    "321ccc2ff89447223ed75ba9c87fab18e837b8b152133605f2639d8d02ae5a30", // 0.6.1
    "8162446811a81a3836b44994fa7979ddbeb083601d802cf24da7e88e06c9f3af", // 0.7.0
    "120961bb77aa8d511b1592b2b571edcd01855390a1e97fce813f210a21f9a0b0", // 1.0.0
    "31b5322ba969020414bcdbbb3e5b2de695cbda9882b749cb975b0c8fdd9bd3f3", // 1.0.3
    "2336490ba4d81282abd2aa1b359ea86ddba01f00fd34fffb7c2ebe2427d26cd0", // 1.1
    "9ae8702ace7bedc13dc050b8fc6acbb09ee81fca8b04f35b1c68f6910c852808", // 1.2 core
    "a641f79b1ba70e62bd1830745c8063bf9a39b493f1c28a41d00357a0c9b020ba", // 1.2.1 core
    "fb03c9e287c3adc052f4202ab3218eeda05b1e572cc4bdf1a4d3e0ed32b48b1c", // 1.2, 1.2.1 loader
];

/// Larger scripts are not searched for `require` calls.
const MAX_SCRIPT: u64 = 2 * 1024 * 1024;

/// Modules that Lua and Luau runtimes provide without a file.
const BUILTIN_MODULES: [&str; 14] = [
    "bit",
    "bit32",
    "buffer",
    "coroutine",
    "debug",
    "ffi",
    "io",
    "jit",
    "math",
    "os",
    "package",
    "string",
    "table",
    "utf8",
];

/// Runtime libraries beside the root whose copy in `native/` must match. `ViceHook.dll` has [`VICEHOOK_PAIRS`].
const MIRRORED_RUNTIMES: [&str; 2] = ["vise_core.dll", "xinput1_4.dll"];

/// DLLs every supported Windows has (or that its usual runtimes install).
const SYSTEM: [&str; 62] = [
    "advapi32.dll",
    "bcrypt.dll",
    "bcryptprimitives.dll",
    "cabinet.dll",
    "cfgmgr32.dll",
    "combase.dll",
    "comctl32.dll",
    "comdlg32.dll",
    "crypt32.dll",
    "d2d1.dll",
    "d3d11.dll",
    "d3d12.dll",
    "d3d9.dll",
    "d3dcompiler_47.dll",
    "dbghelp.dll",
    "dinput8.dll",
    "dsound.dll",
    "dwmapi.dll",
    "dwrite.dll",
    "dxgi.dll",
    "gdi32.dll",
    "gdiplus.dll",
    "hid.dll",
    "imm32.dll",
    "iphlpapi.dll",
    "kernel32.dll",
    "kernelbase.dll",
    "mfplat.dll",
    "msimg32.dll",
    "msvcrt.dll",
    "ncrypt.dll",
    "ntdll.dll",
    "ole32.dll",
    "oleaut32.dll",
    "opengl32.dll",
    "powrprof.dll",
    "propsys.dll",
    "psapi.dll",
    "rpcrt4.dll",
    "secur32.dll",
    "setupapi.dll",
    "shell32.dll",
    "shlwapi.dll",
    "ucrtbase.dll",
    "user32.dll",
    "userenv.dll",
    "uxtheme.dll",
    "version.dll",
    "winhttp.dll",
    "wininet.dll",
    "winmm.dll",
    "ws2_32.dll",
    "wtsapi32.dll",
    "xaudio2_9.dll",
    "xinput1_4.dll",
    "xinput9_1_0.dll",
    "avrt.dll",
    "mmdevapi.dll",
    "normaliz.dll",
    "shcore.dll",
    "winspool.drv",
    "wintrust.dll",
];

/// What a file is for. Every file has exactly one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    Game,
    Loader,
    Graphics,
    Helper,
    System,
    Data,
    Other,
}

impl Category {
    pub fn as_str(self) -> &'static str {
        match self {
            Category::Game => "game",
            Category::Loader => "loader",
            Category::Graphics => "graphics",
            Category::Helper => "helper",
            Category::System => "system",
            Category::Data => "data",
            Category::Other => "other",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Category::Game => "Game Mods",
            Category::Loader => "Mod Loaders",
            Category::Graphics => "Graphics Add-ons",
            Category::Helper => "Helper Files",
            Category::System => "Tequila System",
            Category::Data => "Settings & Data",
            Category::Other => "Other",
        }
    }
}

/// A package as the launcher records it.
#[derive(Debug, Clone, Default)]
pub struct Package {
    pub id: String,
    pub title: String,
    pub version: String,
    pub enabled: bool,
    /// Found in the folder rather than installed by the launcher.
    pub manual: bool,
    /// Relative to the root, with forward slashes, as recorded.
    pub files: Vec<String>,
}

impl Package {
    fn members(&self) -> Vec<(String, Value)> {
        [
            ("id", json::str(&self.id)),
            ("title", json::str(&self.title)),
            ("version", json::str(&self.version)),
            ("enabled", Value::Bool(self.enabled)),
            ("manual", Value::Bool(self.manual)),
        ]
        .map(|(k, v)| (k.to_owned(), v))
        .into()
    }
}

#[derive(Debug, Clone)]
pub struct FileInfo {
    /// Relative to the root, with forward slashes.
    pub path: String,
    pub folder: String,
    pub enabled: bool,
    pub size: u64,
    pub sha256: String,
    pub fast_id: String,
    pub pe: Option<Pe>,
    pub role: &'static str,
    pub badge: &'static str,
    pub missing: Vec<String>,
    pub warnings: Vec<String>,
    pub hints: Vec<String>,
    pub is_optiscaler: bool,
    pub is_unlocker: bool,
    /// The DLSS INT8 package.
    pub is_int8_fg: bool,
    /// Nukem's `dlssg-to-fsr3`.
    pub is_nukem: bool,
    /// The `dlssg-to-xefg` plugin of OptiScaler.
    pub is_xefg_plugin: bool,
    /// An exact copy, below `native/`, of the file at the same path beside it.
    pub is_mirrored: bool,
    /// The launcher package that lists this file. Its `files` are left empty here.
    pub package: Option<Package>,
}

#[derive(Debug, Default)]
pub struct Report {
    pub files: Vec<FileInfo>,
    pub duplicates: Vec<(String, Vec<String>)>,
    pub collisions: Vec<(String, Vec<String>)>,
    pub notes: Vec<String>,
    pub launcher_packages: Vec<Package>,
}

pub fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

pub fn extension(path: &str) -> String {
    file_name(path)
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default()
}

pub fn sha256(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut block = |chunk: &[u8]| {
        let mut w = [0u32; 64];
        for (i, word) in chunk.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add((e & f) ^ (!e & g))
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let t2 = s0.wrapping_add((a & b) ^ (a & c) ^ (b & c));
            (h, g, f, e, d, c, b, a) = (g, f, e, d.wrapping_add(t1), c, b, a, t1.wrapping_add(t2));
        }
        for (s, v) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *s = s.wrapping_add(v);
        }
    };
    let mut chunks = data.chunks_exact(64);
    chunks.by_ref().for_each(&mut block);
    let mut tail = chunks.remainder().to_vec();
    tail.push(0x80);
    while tail.len() % 64 != 56 {
        tail.push(0);
    }
    tail.extend_from_slice(&(data.len() as u64 * 8).to_be_bytes());
    tail.chunks_exact(64).for_each(&mut block);
    state.iter().map(|v| format!("{v:08x}")).collect()
}

fn contains_ignore_case(data: &[u8], text: &str) -> bool {
    let wide: Vec<u8> = text.bytes().flat_map(|b| [b, 0]).collect();
    [text.as_bytes(), &wide].iter().any(|needle| {
        data.windows(needle.len())
            .any(|w| w[0].eq_ignore_ascii_case(&needle[0]) && w.eq_ignore_ascii_case(needle))
    })
}

fn exports_any(pe: &Pe, name: &str) -> bool {
    pe.exports.iter().any(|e| e == name)
}

/// Whether the bytes hold this name, ended by a nought.
fn holds_name(data: &[u8], name: &str) -> bool {
    let name = [name.as_bytes(), &[0]].concat();
    data.windows(name.len()).any(|w| w == name)
}

/// Whether a version resource (UTF-16, or the same in ASCII) gives `key` exactly this value.
fn version_says(data: &[u8], key: &str, value: &str) -> bool {
    [1usize, 2].into_iter().any(|unit| {
        let encode = |text: &str| -> Vec<u8> {
            text.bytes()
                .chain([0])
                .flat_map(|b| [b, 0].into_iter().take(unit))
                .collect()
        };
        let (key, value) = (encode(key), encode(value));
        data.windows(key.len()).enumerate().any(|(at, found)| {
            if found != key.as_slice() {
                return false;
            }
            // (Noughts align the value.)
            let mut rest = &data[at + key.len()..];
            while rest.len() >= unit && rest[..unit].iter().all(|&b| b == 0) {
                rest = &rest[unit..];
            }
            rest.get(..value.len())
                .is_some_and(|found| found.eq_ignore_ascii_case(&value))
        })
    })
}

/// The bytes of the resource section, none if there is no such section.
fn resource_bytes<'a>(pe: &Pe, data: &'a [u8]) -> &'a [u8] {
    pe.sections
        .iter()
        .find(|s| s.name == ".rsrc")
        .and_then(|s| {
            let start = s.raw as usize;
            data.get(start..start.checked_add(s.raw_size as usize)?)
        })
        .unwrap_or_default()
}

fn is_proxy_name(name: &str) -> bool {
    proxies::is_known_proxy(name) || OTHER_PROXIES.contains(&name)
}

/// Whether a file is data of some mod (presets, translations, caches) and says nothing about compatibility.
pub fn is_data_json(path: &str) -> bool {
    let lower = path.to_ascii_lowercase().replace('\\', "/");
    lower.ends_with(".json")
        && !lower.ends_with("tequila.mod.json")
        && lower.split('/').any(|part| {
            ["preset", "locale", "lang", "i18n", "translation", "cache"]
                .iter()
                .any(|word| part.contains(word))
        })
}

fn in_store(path: &str) -> bool {
    path.split_once('/')
        .is_some_and(|(folder, _)| STORES.iter().any(|s| s.eq_ignore_ascii_case(folder)))
}

/// The path without a leading `native/`, if it has one.
fn below_native(path: &str) -> Option<&str> {
    let (first, rest) = path.split_once('/')?;
    first.eq_ignore_ascii_case("native").then_some(rest)
}

pub fn role(path: &str, folder: &str, pe: Option<&Pe>, data: &[u8]) -> &'static str {
    // `native/mods/x.dll` is judged as `mods/x.dll` is.
    let folder = below_native(path)
        .and_then(|rest| rest.split_once('/'))
        .map_or(folder, |(top, _)| top);
    let name = file_name(path).to_ascii_lowercase();
    let extension = extension(path);
    if matches!(extension.as_str(), "lua" | "luau") {
        return "script";
    }
    let Some(pe) = pe else { return "unknown" };
    let client = || {
        pe.imports.iter().any(|i| {
            i.dll.eq_ignore_ascii_case("vicehook.dll")
                || i.functions.iter().any(|f| f == "scriptRegister")
        }) || (extension == "asi" && contains_ignore_case(data, "vicehook.dll"))
    };
    if exports_any(pe, "tq_mod_init_v1") {
        "abi-v1"
    } else if exports_any(pe, "vise_core_set_game_image") || name == "vise_core.dll" {
        "vise-host"
    } else if exports_any(pe, "vise_plugin_init") {
        "vise-plugin"
    } else if name == "vicehook.dll" || exports_any(pe, "scriptRegister") {
        "vicehook-host"
    } else if is_proxy_name(&name) {
        "proxy"
    } else if client() {
        "vicehook-client"
    } else if matches!(folder, "mods" | "plugins") || extension == "asi" {
        "native-mod"
    } else {
        "unknown"
    }
}

fn packed_reasons(pe: &Pe, size: u64) -> Vec<String> {
    let mut out = Vec::new();
    for s in &pe.sections {
        if s.flags & pe::EXECUTE != 0 && s.entropy > HIGH_ENTROPY {
            out.push(format!(
                "executable section {} has entropy {:.2}",
                s.name, s.entropy
            ));
        }
        if s.flags & pe::EXECUTE != 0 && s.flags & pe::WRITE != 0 {
            out.push(format!("section {} is writable and executable", s.name));
        }
        if s.name.starts_with("UPX") {
            out.push(format!("UPX section {}", s.name));
        }
    }
    let imported: usize = pe.imports.iter().map(|i| i.functions.len()).sum();
    if imported <= 4 && size > 256 * 1024 {
        out.push(format!(
            "only {imported} imported functions in {size} bytes"
        ));
    }
    out
}

fn system_dll(name: &str) -> bool {
    name.starts_with("api-ms-win-")
        || name.starts_with("ext-ms-")
        || SYSTEM.contains(&name)
        || std::env::var_os("SystemRoot")
            .is_some_and(|root| Path::new(&root).join("System32").join(name).is_file())
}

fn missing_dlls(pe: &Pe, folders: &[PathBuf]) -> Vec<String> {
    let mut missing = BTreeSet::new();
    for import in pe.imports.iter().filter(|i| !i.delayed) {
        let name = import.dll.to_ascii_lowercase();
        // A name with a path in it is not looked up: it comes from an untrusted file.
        let plain = !name.contains(['/', '\\', ':']);
        if !(plain && (system_dll(&name) || folders.iter().any(|f| f.join(&import.dll).is_file())))
        {
            missing.insert(import.dll.clone());
        }
    }
    missing.into_iter().collect()
}

pub fn inspect(
    path: &str,
    folder: &str,
    data: &[u8],
    folders: &[PathBuf],
    fast_id: fn(&[u8]) -> String,
) -> FileInfo {
    let mut warnings = Vec::new();
    let mut hints = Vec::new();
    let native = matches!(extension(path).as_str(), "dll" | "asi");
    let parsed = if native { pe::parse(data) } else { None };
    let pe = match parsed {
        Some(Ok(pe)) => Some(pe),
        Some(Err(why)) => {
            warnings.push(why);
            None
        }
        None => {
            if native {
                warnings.push("not a PE file".into());
                hints.push(
                    "Windows error 193: download the file again, it is not a program library"
                        .into(),
                );
            }
            None
        }
    };
    let role = role(path, folder, pe.as_ref(), data);
    let mut missing = Vec::new();
    let mut badge = "Unverified";
    if let Some(pe) = &pe {
        missing = missing_dlls(pe, folders);
        if !missing.is_empty() {
            warnings.push(format!("missing DLLs: {}", missing.join(", ")));
            hints.push(
                "Windows error 126: put the missing DLLs beside the mod or beside tequila.exe"
                    .into(),
            );
        }
        let reasons = packed_reasons(pe, data.len() as u64);
        let packed = !reasons.is_empty();
        warnings.extend(reasons.into_iter().map(|r| format!("possibly packed: {r}")));
        if pe.arch != Arch::X64 {
            warnings.push(format!(
                "built for {}, Tequila loads x64 only",
                pe.arch.name()
            ));
            hints.push("Windows error 193: get the 64-bit build of this mod".into());
        }
        badge = match (pe.arch, role) {
            (Arch::X86, _) => "Incompatible (x86)",
            (Arch::Other(_), _) => "Unverified",
            _ if !missing.is_empty() => "Unverified",
            (_, "abi-v1") => "ABI v1",
            (_, "vise-plugin") => "VISE Plugin",
            (_, "vicehook-client") => "ViceHook Client",
            (_, "proxy") => "Proxy",
            _ if packed => "Unverified",
            (_, "native-mod" | "vise-host" | "vicehook-host") => "Native Ready",
            _ => "Unverified",
        };
    }
    if extension(path) == "json" {
        let text = String::from_utf8_lossy(data);
        let name = file_name(path).to_ascii_lowercase();
        let ours = name.ends_with("tequila.mod.json");
        if ours {
            let checked = manifest::check_text(&text);
            warnings.extend(checked.errors.iter().map(|e| format!("manifest: {e}")));
            warnings.extend(checked.warnings.iter().map(|e| format!("manifest: {e}")));
        } else if let Err(why) = json::parse(&text) {
            warnings.push(why);
        }
    }
    let hash = sha256(data);
    let name = file_name(path).to_ascii_lowercase();
    let exports = |wanted: &str| pe.as_ref().is_some_and(|pe| exports_any(pe, wanted));
    // The names alone are looked for only in proxies: `tequila_native.dll` itself holds them, to find these libraries.
    let proxy_holds = |wanted: &str| native && is_proxy_name(&name) && holds_name(data, wanted);
    let is_unlocker = native
        && (exports("MfgUnlockCoreLoaded")
            || proxy_holds("MfgUnlockCoreLoaded")
            || LEGACY_UNLOCKERS.contains(&hash.as_str()));
    // Only the version resource counts: other parts of a file may name OptiScaler.
    let resources = pe.as_ref().map_or(&[][..], |pe| resource_bytes(pe, data));
    let is_optiscaler = native
        && (name.contains("optiscaler")
            || (!is_unlocker
                && (version_says(resources, "ProductName", "OptiScaler")
                    || version_says(resources, "OriginalFilename", "OptiScaler.dll"))));
    let is_int8_fg = native && (exports("DlssgProxy_Name") || proxy_holds("DlssgProxy_Name"));
    let is_nukem = native && name.starts_with("dlssg_to_fsr3");
    let is_xefg_plugin = native
        && (exports("OptiPluginInit")
            || name.contains("dlssg-to-xefg")
            || name.contains("dlssg_to_xefg"));
    let enabled = !path
        .split('/')
        .any(|p| larp_modman::is_disabled_dir(p) || p.eq_ignore_ascii_case("bisect-held"));
    if enabled && name == "achievements.dll" {
        warnings.push("linked to repeated crashes on one PC; disable to test".into());
    }
    FileInfo {
        is_optiscaler,
        is_unlocker,
        is_int8_fg,
        is_nukem,
        is_xefg_plugin,
        is_mirrored: false,
        package: None,
        path: path.to_owned(),
        folder: folder.to_owned(),
        enabled,
        size: data.len() as u64,
        sha256: hash,
        fast_id: fast_id(data),
        pe,
        role,
        badge,
        missing,
        warnings,
        hints,
    }
}

/// Files of interest below `dir`, as `(relative path, full path)`. Links inside a folder are not followed.
fn walk(
    dir: &Path,
    prefix: &str,
    depth: usize,
    out: &mut Vec<(String, PathBuf)>,
    notes: &mut Vec<String>,
) {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(why) => {
            if why.kind() != std::io::ErrorKind::NotFound {
                notes.push(format!("cannot list {prefix}: {why}"));
            }
            return;
        }
    };
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(why) => {
                notes.push(format!("cannot read an entry of {prefix}: {why}"));
                continue;
            }
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = format!("{prefix}{name}");
        let kind = match entry.file_type() {
            Ok(kind) => kind,
            Err(why) => {
                notes.push(format!("cannot read {path}: {why}"));
                continue;
            }
        };
        if kind.is_dir() {
            if depth > 0 && !name.eq_ignore_ascii_case("removed") {
                walk(&entry.path(), &format!("{path}/"), depth - 1, out, notes);
            }
        } else if kind.is_file()
            && matches!(
                extension(&name).as_str(),
                "dll" | "asi" | "lua" | "luau" | "json"
            )
        {
            out.push((path, entry.path()));
        }
    }
}

/// A recorded or scanned path in the form the two are matched by.
fn package_key(path: &str) -> String {
    let lower = path.replace('\\', "/").to_ascii_lowercase();
    below_native(&lower).unwrap_or(&lower).to_owned()
}

/// The launcher's packages. A missing, oversized or damaged record gives none.
fn launcher_packages(root: &Path) -> Vec<Package> {
    let path = root.join(LAUNCHER_STATE);
    if !path.is_file() {
        return Vec::new();
    }
    let mut text = String::new();
    let read = std::fs::File::open(path)
        .and_then(|file| file.take(MAX_STATE + 1).read_to_string(&mut text));
    if !read.is_ok_and(|n| n as u64 <= MAX_STATE) {
        return Vec::new();
    }
    let Ok(state) = json::parse(&text) else {
        return Vec::new();
    };
    let Some(Value::Obj(packages)) = state.get("packages") else {
        return Vec::new();
    };
    packages
        .iter()
        .filter(|(_, p)| matches!(p, Value::Obj(_)))
        .map(|(id, p)| {
            let text = |key| p.get(key).and_then(Value::as_str).unwrap_or("").to_owned();
            let flag = |key| matches!(p.get(key), Some(Value::Bool(true)));
            let files = match p.get("files") {
                Some(Value::Obj(files)) => {
                    files.iter().map(|(f, _)| f.replace('\\', "/")).collect()
                }
                _ => Vec::new(),
            };
            Package {
                id: id.clone(),
                title: text("title"),
                version: text("version"),
                enabled: flag("enabled"),
                manual: flag("manual"),
                files,
            }
        })
        .collect()
}

/// Gives each file its package. Where several list it, an enabled one wins.
fn attach_packages(report: &mut Report) {
    let mut owners: BTreeMap<String, &Package> = BTreeMap::new();
    for package in &report.launcher_packages {
        for file in &package.files {
            let owner = owners.entry(package_key(file)).or_insert(package);
            if package.enabled && !owner.enabled {
                *owner = package;
            }
        }
    }
    for f in &mut report.files {
        f.package = owners.get(&package_key(&f.path)).map(|&p| Package {
            files: Vec::new(),
            ..p.clone()
        });
    }
}

fn bundle_title(prefix: &str) -> String {
    prefix
        .split(['-', '_'])
        .filter(|s| !s.is_empty())
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect::<String>(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn bundle_key(path: &str) -> String {
    let norm = path.replace('\\', "/").to_lowercase();
    let norm = norm
        .trim_start_matches('/')
        .strip_prefix("native/")
        .unwrap_or(&norm);
    let mut parts: Vec<&str> = norm.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() >= 3 && matches!(parts[1], ".disabled" | "disabled") {
        parts.remove(1);
    }
    parts.join("/")
}

fn bundle_prefix_matches(file_path: &str, prefix_norm: &str) -> bool {
    if prefix_norm.len() < 4 {
        return false;
    }
    let name = file_name(file_path).to_lowercase().replace('-', "_");
    name.starts_with(prefix_norm)
        && name
            .as_bytes()
            .get(prefix_norm.len())
            .is_some_and(|b| matches!(b, b'_' | b'.'))
}

fn read_bundle_version(root: &Path, prefix: &str) -> String {
    for name in [
        format!("{prefix}-version.txt"),
        format!("{prefix}_version.txt"),
    ] {
        let path = root.join(name);
        if path.is_file()
            && let Ok(text) = std::fs::File::open(path).and_then(|f| {
                let mut s = String::new();
                f.take(128).read_to_string(&mut s).map(|_| s)
            })
        {
            return text.lines().next().unwrap_or_default().trim().to_owned();
        }
    }
    String::new()
}

/// Groups loose/manual files listed by any root `*-fichiers.txt`, `*-files.txt`, or
/// `*-manifest.txt` into one display package so large suites do not clutter the list.
fn attach_bundle_manifests(root: &Path, report: &mut Report) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    let mut names: Vec<(String, PathBuf)> = entries
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_owned();
            let lower = name.to_ascii_lowercase();
            let suffix = BUNDLE_SUFFIXES.iter().find(|s| lower.ends_with(*s))?;
            let prefix = &name[..name.len() - suffix.len()];
            if prefix.is_empty() || !e.file_type().ok()?.is_file() {
                return None;
            }
            Some((prefix.to_owned(), e.path()))
        })
        .collect();
    names.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    for (prefix, path) in names {
        let mut text = String::new();
        let read = std::fs::File::open(&path)
            .and_then(|file| file.take(MAX_BUNDLE_MANIFEST + 1).read_to_string(&mut text));
        if !read.is_ok_and(|n| n as u64 <= MAX_BUNDLE_MANIFEST) {
            continue;
        }
        let mut listed: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for line in text.lines().take(MAX_BUNDLE_LINES) {
            let trimmed = line.trim().trim_start_matches('\u{feff}');
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.contains("..") {
                continue;
            }
            let norm = trimmed.replace('\\', "/");
            if norm.starts_with('/') || norm.contains(':') {
                continue;
            }
            listed.insert(bundle_key(&norm));
        }
        if listed.is_empty() {
            continue;
        }
        let slug = prefix.to_ascii_lowercase();
        let prefix_norm = slug.replace('-', "_");
        let pack = Package {
            id: format!("bundle:{slug}"),
            title: bundle_title(&prefix),
            version: read_bundle_version(root, &prefix),
            enabled: true,
            manual: true,
            files: Vec::new(),
        };
        for f in &mut report.files {
            if f.package.as_ref().is_some_and(|p| !p.manual) {
                continue;
            }
            let key = bundle_key(&f.path);
            if listed.contains(&key) || bundle_prefix_matches(&f.path, &prefix_norm) {
                f.package = Some(pack.clone());
            }
        }
    }
}

/// `work` on every item, on a few threads, with the results in the items' order.
fn in_parallel<T: Sync, R: Send>(items: &[T], work: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = std::thread::available_parallelism()
        .map_or(2, |n| n.get().min(4))
        .min(items.len());
    let next = AtomicUsize::new(0);
    let mut done: Vec<(usize, R)> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let at = next.fetch_add(1, Ordering::Relaxed);
                        let Some(item) = items.get(at) else {
                            return done;
                        };
                        done.push((at, work(item)));
                    }
                })
            })
            .collect();
        workers
            .into_iter()
            .flat_map(|w| {
                w.join()
                    .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
            })
            .collect()
    });
    done.sort_unstable_by_key(|&(at, _)| at);
    done.into_iter().map(|(_, result)| result).collect()
}

/// [`scan_all`] without the data files of mods.
pub fn scan(
    root: &Path,
    game_dir: Option<&Path>,
    fast_id: fn(&[u8]) -> String,
) -> std::io::Result<Report> {
    scan_all(root, game_dir, false, fast_id)
}

/// `include_data` also lists the files [`is_data_json`] picks out.
pub fn scan_all(
    root: &Path,
    game_dir: Option<&Path>,
    include_data: bool,
    fast_id: fn(&[u8]) -> String,
) -> std::io::Result<Report> {
    if !root.is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("{} is not a folder", root.display()),
        ));
    }
    let mut report = Report::default();
    let mut found = Vec::new();
    walk(root, "", 0, &mut found, &mut report.notes);
    for folder in [
        "native",
        "mods",
        "plugins",
        "scripts",
        "disabled",
        ".disabled",
    ]
    .into_iter()
    .chain(STORES)
    {
        walk(
            &root.join(folder),
            &format!("{folder}/"),
            MAX_DEPTH,
            &mut found,
            &mut report.notes,
        );
    }
    let before = found.len();
    if !include_data {
        found.retain(|(path, _)| !is_data_json(path));
    }
    if found.len() < before {
        report.notes.push(format!(
            "{} data JSON files not listed (use --all)",
            before - found.len()
        ));
    }
    found.sort_by_cached_key(|(path, _)| (path.to_ascii_lowercase(), path.clone()));
    let read = in_parallel(&found, |(path, full)| {
        let folder = path.split_once('/').map_or("root", |(folder, _)| folder);
        match full.metadata() {
            Ok(meta) if meta.len() > MAX_FILE => {
                return Err(format!("{path}: larger than {MAX_FILE} bytes, not read"));
            }
            _ => {}
        }
        let data = std::fs::read(full).map_err(|why| format!("{path}: cannot read: {why}"))?;
        let mut folders: Vec<PathBuf> = full.parent().map(Path::to_owned).into_iter().collect();
        folders.extend([
            root.to_owned(),
            root.join("native"),
            root.join("mods"),
            root.join("plugins"),
        ]);
        folders.extend(game_dir.map(Path::to_owned));
        Ok(inspect(path, folder, &data, &folders, fast_id))
    });
    for result in read {
        match result {
            Ok(info) => report.files.push(info),
            Err(note) => report.notes.push(note),
        }
    }
    report.launcher_packages = launcher_packages(root);
    attach_packages(&mut report);
    attach_bundle_manifests(root, &mut report);
    analyse(&mut report);
    warn_missing_modules(root, &mut report.files);
    if root.join("native").is_dir() {
        warn_native_drift(&mut report.files);
    } else {
        // Without a `native` folder there is nowhere else a proxy could belong.
        for f in &mut report.files {
            f.warnings.retain(|w| !w.starts_with("misplaced:"));
        }
    }
    Ok(report)
}

/// Whether these are scripts in `lib` folders of different top folders (`mods`, `scripts`, ...), so each mod loads its own. A copy
/// below `native/` belongs to the same top folder as the one beside it.
fn separate_libraries(paths: &[String]) -> bool {
    let mut roots = Vec::new();
    paths.iter().all(|path| {
        let lower = path.to_ascii_lowercase();
        let relative = lower.strip_prefix("native/").unwrap_or(&lower);
        let mut folders: Vec<&str> = relative.split('/').collect();
        folders.pop();
        let root = folders.first().copied().unwrap_or("").to_owned();
        let library = matches!(extension(path).as_str(), "lua" | "luau")
            && folders.last() == Some(&"lib")
            && !roots.contains(&root);
        roots.push(root);
        library
    })
}

/// Gives the role `library` to `native-mod` DLLs that are known runtimes or that another file imports.
fn mark_libraries(files: &mut [FileInfo]) {
    let mut importers: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for f in files.iter() {
        for import in f.pe.iter().flat_map(|pe| &pe.imports) {
            importers
                .entry(import.dll.to_ascii_lowercase())
                .or_default()
                .insert(file_name(&f.path).to_ascii_lowercase());
        }
    }
    for f in files {
        let name = file_name(&f.path).to_ascii_lowercase();
        if f.role == "native-mod"
            && extension(&name) == "dll"
            && (HELPERS.contains(&name.as_str())
                || importers
                    .get(&name)
                    .is_some_and(|by| by.iter().any(|other| *other != name)))
        {
            f.role = "library";
        }
    }
}

/// The places of `ViceHook.dll`, as pairs whose copies must be identical.
const VICEHOOK_PAIRS: [[&str; 2]; 2] = [
    ["vicehook.dll", "native/vicehook.dll"],
    ["mods/vicehook.dll", "native/mods/vicehook.dll"],
];

/// Warns about enabled files that are known to break each other. `intimacy_off`
/// is whether `BBC_MOD_INTIMACY` is `0`. Returns whether a `ViceHook.dll` pair differs.
fn warn_conflicts(files: &mut [FileInfo], intimacy_off: bool) -> bool {
    let active = |f: &FileInfo| f.enabled && !in_store(&f.path);
    let named = |f: &FileInfo, name: &str| file_name(&f.path).eq_ignore_ascii_case(name);
    let both = ["HomeSweetHome.dll", "BBC_ViSF.asi"];
    if !intimacy_off
        && both
            .iter()
            .all(|name| files.iter().any(|f| active(f) && named(f, name)))
    {
        for f in files.iter_mut() {
            if active(f) && both.iter().any(|name| named(f, name)) {
                f.warnings.push("Both hook the same frame counter and can crash (0x80000003). Disable one or set BBC_MOD_INTIMACY=0.".into());
            }
        }
    }

    let mut copies: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (at, f) in files.iter().enumerate() {
        let lower = f.path.to_lowercase();
        let below = lower.strip_prefix("native/").unwrap_or(&lower);
        if active(f)
            && below.starts_with("mods/")
            && matches!(extension(&lower).as_str(), "dll" | "asi")
        {
            copies.entry(f.sha256.clone()).or_default().push(at);
        }
    }
    for group in copies.values() {
        let names: BTreeMap<String, String> = group
            .iter()
            .map(|&at| file_name(&files[at].path))
            .map(|name| (name.to_lowercase(), name.to_owned()))
            .collect();
        for &at in group {
            let own = file_name(&files[at].path).to_lowercase();
            for (_, other) in names.iter().filter(|(key, _)| **key != own) {
                files[at].warnings.push(format!(
                    "Duplicate copy of {other} (same SHA-256). Disable one to avoid stacked hooks."
                ));
            }
        }
    }

    let mut mismatched = false;
    for pair in VICEHOOK_PAIRS {
        let found = pair.map(|place| {
            files
                .iter()
                .position(|f| f.enabled && f.path.eq_ignore_ascii_case(place))
        });
        let [Some(a), Some(b)] = found else {
            continue;
        };
        if files[a].sha256 == files[b].sha256 {
            continue;
        }
        mismatched = true;
        let warning = format!(
            "ViceHook.dll mismatch: {} and {} differ (SHA-256). Keep both copies identical.",
            files[a].path, files[b].path
        );
        files[a].warnings.push(warning.clone());
        files[b].warnings.push(warning);
    }
    mismatched
}

/// The end of the Lua long bracket (`[[`, `[==[`, ...) that opens at `at`, if one does.
fn long_bracket_end(text: &[u8], at: usize) -> Option<usize> {
    let rest = text.get(at..)?.strip_prefix(b"[")?;
    let level = rest.iter().take_while(|&&b| b == b'=').count();
    if rest.get(level) != Some(&b'[') {
        return None;
    }
    let mut close = vec![b'='; level + 2];
    close[0] = b']';
    close[level + 1] = b']';
    let body = at + level + 2;
    let end = text[body..]
        .windows(close.len())
        .position(|w| w == close)
        .map_or(text.len(), |found| body + found + close.len());
    Some(end)
}

/// The end of the quoted string that opens at `at`. An unclosed one ends with its line.
fn quoted_end(text: &[u8], at: usize) -> usize {
    let mut i = at + 1;
    while i < text.len() {
        match text[i] {
            b'\\' => i += 2,
            b'\n' => return i,
            b if b == text[at] => return i + 1,
            _ => i += 1,
        }
    }
    text.len()
}

/// The name in `("name")` or `('name')` at the start of `text`.
fn literal_argument(text: &[u8]) -> Option<&str> {
    let text = text
        .trim_ascii_start()
        .strip_prefix(b"(")?
        .trim_ascii_start();
    let quote = *text.first().filter(|&&b| b == b'"' || b == b'\'')?;
    let end = quoted_end(text, 0);
    let name = text.get(1..end.checked_sub(1)?)?;
    if text[end - 1] != quote || !text[end..].trim_ascii_start().starts_with(b")") {
        return None;
    }
    std::str::from_utf8(name).ok()
}

/// The modules a script asks for by a literal name. Comments and strings are passed over, and so are relative paths and aliases.
fn required_modules(text: &[u8]) -> Vec<&str> {
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut out = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        if rest.starts_with(b"--") {
            i = long_bracket_end(text, i + 2)
                .unwrap_or_else(|| i + rest.iter().position(|&b| b == b'\n').unwrap_or(rest.len()));
        } else if matches!(text[i], b'"' | b'\'' | b'`') {
            i = quoted_end(text, i);
        } else if let Some(end) = long_bracket_end(text, i) {
            i = end;
        } else if word(text[i]) {
            let length = rest.iter().position(|&b| !word(b)).unwrap_or(rest.len());
            let before = &text[..i];
            // `x.require` is another function; `x .. require` is this one.
            let member =
                before.ends_with(b":") || (before.ends_with(b".") && !before.ends_with(b".."));
            if &rest[..length] == b"require"
                && !member
                && let Some(name) = literal_argument(&rest[length..])
                && !name.is_empty()
                && !name.starts_with(['.', '@'])
            {
                out.push(name);
            }
            i += length;
        } else {
            i += 1;
        }
    }
    out
}

/// Warns enabled scripts about modules that are neither in a script `lib` folder nor beside them.
fn warn_missing_modules(root: &Path, files: &mut [FileInfo]) {
    let present: BTreeSet<String> = files
        .iter()
        .filter(|f| f.enabled)
        .map(|f| f.path.to_ascii_lowercase())
        .collect();
    for f in files {
        let lower = f.path.to_ascii_lowercase();
        let below = below_native(&lower).unwrap_or(&lower);
        let Some((folder, _)) = lower.rsplit_once('/') else {
            continue;
        };
        if !f.enabled
            || f.size > MAX_SCRIPT
            || !below.starts_with("scripts/")
            || below.split('/').any(|part| part == "lib")
            || !matches!(extension(&lower).as_str(), "lua" | "luau")
        {
            continue;
        }
        let Ok(text) = std::fs::read(root.join(&f.path)) else {
            continue;
        };
        let mut seen = BTreeSet::new();
        for name in required_modules(&text) {
            let wanted = name.to_ascii_lowercase();
            if BUILTIN_MODULES.contains(&wanted.as_str()) || !seen.insert(wanted.clone()) {
                continue;
            }
            // A dot may part folders or belong to the file's name.
            let spelled = [wanted.replace('.', "/"), wanted];
            let found = ["scripts/lib", "native/scripts/lib", folder]
                .iter()
                .any(|place| {
                    [".luau", ".lua", "/init.luau", "/init.lua"]
                        .iter()
                        .any(|end| {
                            spelled
                                .iter()
                                .any(|name| present.contains(&format!("{place}/{name}{end}")))
                        })
                });
            if !found {
                f.warnings.push(format!(
                    "Missing script module '{name}' (required by this script)."
                ));
            }
        }
    }
}

/// Warns where the root and `native/` have drifted apart. Only for a root that has a `native` folder.
fn warn_native_drift(files: &mut [FileInfo]) {
    let mut exact: BTreeMap<String, String> = BTreeMap::new();
    // Plugins by their path without the folders that switch them off, to whether each place has an enabled copy.
    let mut plugins: BTreeMap<String, [Option<bool>; 2]> = BTreeMap::new();
    let place = |f: &FileInfo| {
        let lower = f.path.to_ascii_lowercase();
        let native = below_native(&lower).is_some();
        let parts: Vec<&str> = below_native(&lower)
            .unwrap_or(&lower)
            .split('/')
            .filter(|part| !larp_modman::is_disabled_dir(part))
            .collect();
        let key = parts.join("/");
        let backup = parts.iter().any(|part| matches!(*part, "bak" | "backup"));
        let plugin = !backup && key.starts_with("plugins/") && extension(&key) == "asi";
        (lower, native, plugin.then_some(key))
    };
    for f in files.iter() {
        let (lower, native, plugin) = place(f);
        if let Some(key) = plugin {
            *plugins.entry(key).or_default()[usize::from(native)].get_or_insert(false) |= f.enabled;
        }
        if f.enabled {
            exact.insert(lower, f.sha256.clone());
        }
    }
    for f in files.iter_mut().filter(|f| f.enabled) {
        let (lower, native, plugin) = place(f);
        if let Some(sides) = plugin.and_then(|key| plugins.get(&key).copied()) {
            // An enabled copy on both sides settles it, whatever else is kept switched off.
            match sides[usize::from(!native)] {
                Some(false) => f
                    .warnings
                    .push("Enabled state differs between plugins/ and native/plugins/.".into()),
                None if !native => f.warnings.push(
                    "Missing from native/plugins/ (native mode will not load this). Launch via Tequila to sync."
                        .into(),
                ),
                _ => {}
            }
        }
        let plugin_binary =
            lower.starts_with("plugins/") && matches!(extension(&lower).as_str(), "dll" | "asi");
        if (plugin_binary || MIRRORED_RUNTIMES.contains(&lower.as_str()))
            && exact
                .get(&format!("native/{lower}"))
                .is_some_and(|hash| *hash != f.sha256)
        {
            let copy = if plugin_binary {
                "plugins/"
            } else {
                file_name(&f.path)
            };
            f.warnings.push(format!(
                "Differs from native/{copy} copy (different version/SHA-256)."
            ));
        }
    }
}
/// Fills in what can only be told from the files together.
pub fn analyse(report: &mut Report) {
    mark_libraries(&mut report.files);
    let intimacy_off = std::env::var_os("BBC_MOD_INTIMACY").is_some_and(|value| value == "0");
    let vicehook_mismatch = warn_conflicts(&mut report.files, intimacy_off);
    let mut standalone_vicehook = false;
    let hashes: BTreeMap<String, String> = report
        .files
        .iter()
        .map(|f| (f.path.to_ascii_lowercase(), f.sha256.clone()))
        .collect();
    let mut mirrored = 0;
    for f in &mut report.files {
        let lower = f.path.to_ascii_lowercase();
        f.is_mirrored = lower
            .strip_prefix("native/")
            .is_some_and(|rel| hashes.get(rel) == Some(&f.sha256));
        mirrored += usize::from(f.is_mirrored);
        if f.enabled
            && matches!(lower.as_str(), "dxgi.dll" | "d3d12.dll")
            && !hashes.contains_key(&format!("native/{lower}"))
        {
            f.warnings
                .push(format!("misplaced: no copy of {} in native\\", f.path));
        }
    }
    let mut by_hash: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    let mut by_name: BTreeMap<String, Vec<(&str, String)>> = BTreeMap::new();
    for f in report.files.iter().filter(|f| !f.is_mirrored) {
        by_hash.entry(&f.sha256).or_default().push(f.path.clone());
        if extension(&f.path) != "json" && !in_store(&f.path) {
            by_name
                .entry(file_name(&f.path).to_ascii_lowercase())
                .or_default()
                .push((&f.sha256, f.path.clone()));
        }
    }
    let duplicates: Vec<_> = by_hash
        .into_iter()
        .filter(|(_, p)| p.len() > 1)
        .map(|(h, p)| (h.to_owned(), p))
        .collect();
    let (libraries, collisions): (Vec<_>, Vec<_>) = by_name
        .into_iter()
        .filter(|(_, files)| files.iter().any(|(hash, _)| *hash != files[0].0))
        // One build in the root and `native/`, another in `mods/`, is a valid layout.
        .filter(|(name, files)| {
            let valid = name == "vicehook.dll"
                && !vicehook_mismatch
                && files.iter().all(|(_, path)| {
                    VICEHOOK_PAIRS
                        .iter()
                        .flatten()
                        .any(|place| path.eq_ignore_ascii_case(place))
                });
            standalone_vicehook |= valid;
            !valid
        })
        .map(|(name, files)| {
            let paths: Vec<String> = files.into_iter().map(|(_, path)| path).collect();
            (name, paths)
        })
        .partition(|(_, paths)| separate_libraries(paths));
    let active: Vec<&FileInfo> = report.files.iter().filter(|f| f.enabled).collect();
    let has_role = |role: &str| active.iter().any(|f| f.role == role);
    let mut notes: Vec<String> = libraries
        .iter()
        .map(|(name, paths)| {
            format!(
                "Helper libraries named {name} in separate lib folders, which is harmless: {}",
                paths.join(", ")
            )
        })
        .collect();
    if standalone_vicehook {
        notes.push(
            "Informational: ViceHook.dll in mods\\ is a different build from the one in the root and native\\."
                .to_owned(),
        );
    }
    if has_role("vise-host") && has_role("vicehook-host") {
        notes.push(
            "VISE includes ViceHook as a compatibility library (leave both in place if you use VISE)."
                .to_owned(),
        );
    }
    if has_role("vise-plugin") && !has_role("vise-host") {
        notes.push("VISE plugins are present and vise_core.dll is not".to_owned());
    }
    if has_role("vicehook-client") && !has_role("vicehook-host") && !has_role("vise-host") {
        notes.push("ViceHook clients are present and ViceHook.dll is not".to_owned());
    }
    // A package the launcher only keeps is not set up, so it clashes with nothing.
    let installed = || active.iter().filter(|f| !in_store(&f.path));
    let scaler = installed().find(|f| f.is_optiscaler);
    if let Some(scaler) = scaler
        && installed().any(|f| (f.is_unlocker || f.is_int8_fg) && f.path != scaler.path)
    {
        notes.push(format!("OptiScaler ({}) and MFG Unlocker or DLSS INT8 are both present: they are known to clash, switch one off", scaler.path));
    }
    if mirrored > 0 {
        notes.push(format!("Mirrored into native/: {mirrored} files"));
    }
    report.duplicates = duplicates;
    report.collisions = collisions;
    report.notes.extend(notes);
}

impl FileInfo {
    /// The first rule that fits decides.
    pub fn category(&self) -> Category {
        let name = file_name(&self.path).to_ascii_lowercase();
        let name = name.as_str();
        let extension = extension(&self.path);
        let in_lib = || {
            let mut folders = self.path.split('/').rev().skip(1);
            folders.any(|f| f.eq_ignore_ascii_case("lib"))
        };
        if extension == "json" {
            Category::Data
        } else if SYSTEM_FILES.contains(&name) {
            Category::System
        } else if self.is_unlocker
            || self.is_optiscaler
            || self.is_int8_fg
            || self.is_nukem
            || self.is_xefg_plugin
            || in_store(&self.path)
        {
            Category::Graphics
        } else if matches!(self.role, "vise-host" | "vicehook-host" | "proxy")
            || VISE_PLUGINS.contains(&name)
        {
            Category::Loader
        } else if HELPERS.contains(&name)
            || self.role == "library"
            || (matches!(extension.as_str(), "lua" | "luau") && in_lib())
        {
            Category::Helper
        } else if matches!(
            self.role,
            "abi-v1" | "vise-plugin" | "vicehook-client" | "native-mod" | "script"
        ) {
            Category::Game
        } else {
            Category::Other
        }
    }

    /// `full` adds every imported function and the sections.
    pub fn to_json(&self, full: bool) -> Value {
        let imports = self.pe.iter().flat_map(|pe| &pe.imports).map(|i| {
            let mut members = vec![
                ("dll".to_owned(), json::str(&i.dll)),
                ("delayed".to_owned(), Value::Bool(i.delayed)),
            ];
            if full {
                members.push(("functions".to_owned(), strings(&i.functions)));
            }
            Value::Obj(members)
        });
        let exports: Vec<&String> = self
            .pe
            .iter()
            .flat_map(|pe| &pe.exports)
            .filter(|e| full || EXPORTS.contains(&e.as_str()))
            .collect();
        let mut value = obj([
            ("path", json::str(&self.path)),
            ("folder", json::str(&self.folder)),
            ("enabled", Value::Bool(self.enabled)),
            ("size", Value::Int(self.size as i64)),
            ("sha256", json::str(&self.sha256)),
            ("blake3", json::str(&self.fast_id)),
            (
                "arch",
                json::str(self.pe.as_ref().map_or("non-PE", |pe| pe.arch.name())),
            ),
            ("role", json::str(self.role)),
            ("category", json::str(self.category().as_str())),
            ("category_label", json::str(self.category().label())),
            (
                "package",
                self.package
                    .as_ref()
                    .map_or(Value::Null, |p| Value::Obj(p.members())),
            ),
            ("badge", json::str(self.badge)),
            ("imports", Value::Arr(imports.collect())),
            ("exports", strings(exports)),
            ("missing", strings(&self.missing)),
            ("warnings", strings(&self.warnings)),
            ("hints", strings(&self.hints)),
            ("is_optiscaler", Value::Bool(self.is_optiscaler)),
            ("is_unlocker", Value::Bool(self.is_unlocker)),
            ("is_int8_fg", Value::Bool(self.is_int8_fg)),
            ("is_nukem", Value::Bool(self.is_nukem)),
            ("is_xefg_plugin", Value::Bool(self.is_xefg_plugin)),
            ("is_mirrored", Value::Bool(self.is_mirrored)),
        ]);
        if let (true, Value::Obj(members)) = (full, &mut value) {
            let sections = self.pe.iter().flat_map(|pe| &pe.sections).map(|s| {
                obj([
                    ("name", json::str(&s.name)),
                    ("virtual_size", Value::Int(s.virtual_size.into())),
                    ("raw_size", Value::Int(s.raw_size.into())),
                    ("writable", Value::Bool(s.flags & pe::WRITE != 0)),
                    ("executable", Value::Bool(s.flags & pe::EXECUTE != 0)),
                    (
                        "entropy",
                        Value::Float((s.entropy * 1000.0).round() / 1000.0),
                    ),
                ])
            });
            members.push(("sections".to_owned(), Value::Arr(sections.collect())));
        }
        value
    }
}

impl Report {
    pub fn to_json(&self) -> Value {
        let group = |key: &str, groups: &[(String, Vec<String>)]| {
            Value::Arr(
                groups
                    .iter()
                    .map(|(k, paths)| obj([(key, json::str(k)), ("paths", strings(paths))]))
                    .collect(),
            )
        };
        obj([
            (
                "files",
                Value::Arr(self.files.iter().map(|f| f.to_json(false)).collect()),
            ),
            ("duplicates", group("sha256", &self.duplicates)),
            ("name_collisions", group("name", &self.collisions)),
            ("notes", strings(&self.notes)),
            (
                "launcher_packages",
                Value::Arr(
                    self.launcher_packages
                        .iter()
                        .map(|p| {
                            let mut members = p.members();
                            members.push(("files".to_owned(), strings(&p.files)));
                            Value::Obj(members)
                        })
                        .collect(),
                ),
            ),
        ])
    }

    pub fn table(&self) -> String {
        let width = self
            .files
            .iter()
            .map(|f| f.path.chars().count())
            .max()
            .unwrap_or(4)
            .clamp(4, 60);
        let mut out = format!(
            "{:<width$}  {:<7}  {:<15}  {:<18}  {:>10}\n",
            "FILE", "ARCH", "ROLE", "BADGE", "SIZE"
        );
        let warnings: BTreeMap<String, &[String]> = self
            .files
            .iter()
            .map(|f| (f.path.to_ascii_lowercase(), f.warnings.as_slice()))
            .collect();
        let mut quiet = 0;
        for f in &self.files {
            // A mirrored copy that warns as its original does adds nothing; the note counts them.
            let lower = f.path.to_ascii_lowercase();
            let original = below_native(&lower).and_then(|rel| warnings.get(rel));
            if f.is_mirrored && original.is_some_and(|w| *w == f.warnings.as_slice()) {
                continue;
            }
            if extension(&f.path) == "json" && f.role == "unknown" && f.warnings.is_empty() {
                quiet += 1;
                continue;
            }
            let arch = f.pe.as_ref().map_or("-", |pe| pe.arch.name());
            let off = if f.enabled { "" } else { " (off)" };
            let _ = writeln!(
                out,
                "{:<width$}  {arch:<7}  {:<15}  {:<18}  {:>10}{off}",
                f.path, f.role, f.badge, f.size
            );
            for warning in &f.warnings {
                let _ = writeln!(out, "    ! {warning}");
            }
        }
        for (hash, paths) in &self.duplicates {
            let _ = writeln!(
                out,
                "Same content ({}): {}",
                &hash[..12.min(hash.len())],
                paths.join(", ")
            );
        }
        for (name, paths) in &self.collisions {
            let _ = writeln!(
                out,
                "Same name, different content ({name}): {}",
                paths.join(", ")
            );
        }
        for note in &self.notes {
            let _ = writeln!(out, "Note: {note}");
        }
        if quiet > 0 {
            let _ = writeln!(out, "Note: {quiet} JSON files without warnings not listed");
        }
        let _ = writeln!(out, "{} files", self.files.len());
        out
    }
}

/// Replaces `path`, in either slash style and any ASCII case, where `ends` accepts what follows it.
fn replace_path(out: &mut String, path: &str, with: &str, ends: fn(&str) -> bool) {
    let path = path.trim_end_matches(['\\', '/']);
    // Anything this short is a drive or a root, not a folder.
    if path.len() <= 3 {
        return;
    }
    for form in [path.replace('/', "\\"), path.replace('\\', "/")] {
        let needle = form.to_ascii_lowercase();
        // (ASCII lower casing keeps every byte offset.)
        let mut from = 0;
        while let Some(at) = out.to_ascii_lowercase()[from..]
            .find(&needle)
            .map(|at| from + at)
        {
            let end = at + needle.len();
            if ends(&out[end..]) {
                out.replace_range(at..end, with);
                from = at + with.len();
            } else {
                from = end;
            }
        }
    }
}

/// [`anonymize_text`] for the current user, after writing `root` as `%GAME%`.
pub fn anonymize_with_root(text: &str, root: &Path) -> String {
    let root = std::path::absolute(root).unwrap_or_else(|_| root.to_owned());
    let mut out = text.to_owned();
    replace_path(&mut out, &root.to_string_lossy(), "%GAME%", |rest| {
        let mut next = rest.chars();
        match next.next() {
            // A full stop ends a sentence unless a name goes on after it.
            Some('.') => !next.next().is_some_and(char::is_alphanumeric),
            Some(c) => !(c.is_alphanumeric() || c == '_' || c == '-'),
            None => true,
        }
    });
    anonymize_text(&out, std::env::var("USERPROFILE").ok().as_deref())
}

/// Replaces the user's profile folder, and any other `<drive>:\Users\<name>`, with `%USERPROFILE%`.
pub fn anonymize_text(text: &str, profile: Option<&str>) -> String {
    let mut out = text.to_owned();
    if let Some(profile) = profile {
        // `bob` must not match the start of `bob.smith`.
        replace_path(&mut out, profile, "%USERPROFILE%", |rest| {
            rest.is_empty() || rest.starts_with(['\\', '/', '"', '\r', '\n'])
        });
    }
    let mut from = 0;
    loop {
        let lower = out.to_ascii_lowercase();
        let Some((at, len)) = [":\\users\\", ":/users/"]
            .iter()
            .filter_map(|n| lower[from..].find(n).map(|at| (from + at, n.len())))
            .min()
        else {
            return out;
        };
        let name = at + len;
        let end = out[name..]
            .find(['\\', '/', '"', '\r', '\n'])
            .map_or(out.len(), |n| name + n);
        let start = if at > 0 && out.as_bytes()[at - 1].is_ascii_alphabetic() {
            at - 1
        } else {
            at
        };
        out.replace_range(start..end, "%USERPROFILE%");
        from = start + "%USERPROFILE%".len();
    }
}

pub fn anonymize(value: &mut Value, profile: Option<&str>) {
    match value {
        Value::Str(s) => *s = anonymize_text(s, profile),
        Value::Arr(items) => items.iter_mut().for_each(|v| anonymize(v, profile)),
        Value::Obj(members) => members.iter_mut().for_each(|(k, v)| {
            *k = anonymize_text(k, profile);
            anonymize(v, profile);
        }),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pe::sample::{Spec, build};

    fn id(_: &[u8]) -> String {
        String::new()
    }

    fn info(path: &str, data: &[u8]) -> FileInfo {
        let folder = path.split_once('/').map_or("root", |(f, _)| f);
        inspect(path, folder, data, &[], id)
    }

    #[test]
    fn sha256_known_answers() {
        assert_eq!(
            sha256(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
    }

    #[test]
    fn roles_and_badges() {
        let export = |names: &'static [&'static str]| {
            build(&Spec {
                exports: names,
                ..Default::default()
            })
        };
        let plain = build(&Spec::default());
        let cases: [(&str, Vec<u8>, &str, &str); 7] = [
            (
                "mods/a.dll",
                export(&["tq_mod_init_v1"]),
                "abi-v1",
                "ABI v1",
            ),
            (
                "plugins/a.asi",
                export(&["vise_plugin_init"]),
                "vise-plugin",
                "VISE Plugin",
            ),
            (
                "native/vise_core.dll",
                export(&["vise_core_set_game_image"]),
                "vise-host",
                "Native Ready",
            ),
            (
                "mods/ViceHook.dll",
                export(&["scriptRegister"]),
                "vicehook-host",
                "Native Ready",
            ),
            (
                "mods/a.asi",
                build(&Spec {
                    imports: &[("ViceHook.dll", &["scriptRegister"])],
                    ..Default::default()
                }),
                "vicehook-client",
                "Unverified",
            ),
            ("dxgi.dll", plain.clone(), "proxy", "Proxy"),
            ("mods/a.dll", plain, "native-mod", "Native Ready"),
        ];
        for (path, data, role, badge) in cases {
            let got = info(path, &data);
            assert_eq!((got.role, got.badge), (role, badge), "{path}");
        }
        assert_eq!(
            info(
                "mods/a.dll",
                &build(&Spec {
                    machine: 0x14c,
                    ..Default::default()
                })
            )
            .badge,
            "Incompatible (x86)"
        );
        assert_eq!(info("scripts/a.luau", b"print(1)").role, "script");
        assert_eq!(info("mods/a.dll", b"junk").badge, "Unverified");
    }

    #[test]
    fn packed_and_missing_are_reported() {
        let noise: Vec<u8> = (0..4096u32)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
            .collect();
        let data = build(&Spec {
            code: noise,
            code_flags: 0xe000_0020,
            imports: &[("nowhere_xyz.dll", &["f"])],
            ..Default::default()
        });
        let got = info("mods/a.dll", &data);
        assert_eq!(got.missing, ["nowhere_xyz.dll"]);
        assert!(
            got.warnings.iter().any(|w| w.contains("entropy")),
            "{:?}",
            got.warnings
        );
        assert!(
            got.warnings
                .iter()
                .any(|w| w.contains("writable and executable"))
        );
    }

    #[test]
    fn duplicates_and_name_collisions_are_told_apart() {
        let mut report = Report {
            files: vec![
                info("mods/a.lua", b"one"),
                info("plugins/b.lua", b"one"),
                info("plugins/a.lua", b"two"),
            ],
            ..Default::default()
        };
        analyse(&mut report);
        assert_eq!(report.duplicates.len(), 1);
        assert_eq!(report.duplicates[0].1, ["mods/a.lua", "plugins/b.lua"]);
        assert_eq!(
            report.collisions,
            [(
                "a.lua".to_owned(),
                vec!["mods/a.lua".to_owned(), "plugins/a.lua".to_owned()]
            )]
        );
    }

    #[test]
    fn helper_libraries_of_different_roots_do_not_collide() {
        let mut report = Report {
            files: vec![
                info("mods/BBCVIHook/lib/util.luau", b"one"),
                info("scripts/lib/util.luau", b"two"),
            ],
            ..Default::default()
        };
        analyse(&mut report);
        assert!(report.collisions.is_empty(), "{:?}", report.collisions);
        assert!(report.notes.iter().any(|n| n.contains("util.luau")));
        // The same top folder, and the same folder mirrored below `native/`, still clash.
        for other in [
            "mods/Other/lib/util.luau",
            "native/mods/BBCVIHook/lib/util.luau",
        ] {
            let mut report = Report {
                files: vec![
                    info("mods/BBCVIHook/lib/util.luau", b"one"),
                    info(other, b"two"),
                ],
                ..Default::default()
            };
            analyse(&mut report);
            assert_eq!(report.collisions.len(), 1, "{other}");
        }
    }

    fn marked(marker: &[u8]) -> Vec<u8> {
        let mut code = vec![0; 0x200];
        code[..marker.len()].copy_from_slice(marker);
        build(&Spec {
            code,
            ..Default::default()
        })
    }

    fn wide(text: &str) -> Vec<u8> {
        text.bytes().flat_map(|b| [b, 0]).collect()
    }

    /// Renames the first section of a sample.
    fn rename_code(mut data: Vec<u8>, name: &[u8; 8]) -> Vec<u8> {
        let header = 0x58 + 240;
        data[header..header + 8].copy_from_slice(name);
        data
    }

    /// [`marked`], with the marked section named as the resource section.
    fn resource(marker: &[u8]) -> Vec<u8> {
        rename_code(marked(marker), b".rsrc\0\0\0")
    }

    #[test]
    fn only_optiscalers_own_marks_name_it() {
        let plain = build(&Spec::default());
        assert!(!info("dxgi.dll", &plain).is_optiscaler);
        assert!(info("OptiScaler/OptiScaler.dll", &plain).is_optiscaler);
        // The same words outside the resource section say nothing.
        let mark = wide("ProductName\0OptiScaler\0");
        assert!(!info("dxgi.dll", &marked(&mark)).is_optiscaler);
        let rdata = rename_code(marked(&mark), b".rdata\0\0");
        assert!(!info("dxgi.dll", &rdata).is_optiscaler);
        let mut code = mark.clone();
        code.resize(0x200, 0);
        let unlocker = build(&Spec {
            exports: &["MfgUnlockCoreLoaded"],
            code,
            ..Default::default()
        });
        let got = info(
            "mods/MFGUnlocker.dll",
            &rename_code(unlocker, b".rsrc\0\0\0"),
        );
        assert!(got.is_unlocker && !got.is_optiscaler);
        let utf16 = resource(&wide("ProductName\0\0OptiScaler\0"));
        assert!(info("dxgi.dll", &utf16).is_optiscaler);
        let ascii = resource(b"OriginalFilename\0OptiScaler.dll\0");
        assert!(info("winmm.dll", &ascii).is_optiscaler);
        let other = resource(&wide("ProductName\0OptiScaler Helper\0"));
        assert!(!info("dxgi.dll", &other).is_optiscaler);
    }

    #[test]
    fn frame_generation_packages_are_known() {
        let export = |names: &'static [&'static str]| {
            build(&Spec {
                exports: names,
                ..Default::default()
            })
        };
        assert!(info("mfg/u.dll", &export(&["MfgUnlockCoreLoaded"])).is_unlocker);
        assert!(info("version.dll", &export(&["DlssgProxy_Name"])).is_int8_fg);
        assert!(info("plugins/x.dll", &export(&["OptiPluginInit"])).is_xefg_plugin);
        assert!(info("dlssg_to_fsr3_amd_is_better.dll", &export(&[])).is_nukem);
        // Tequila's own library holds these names to look for them.
        let holds = marked(b"MfgUnlockCoreLoaded\0DlssgProxy_Name\0");
        let ours = info("native/tequila_native.dll", &holds);
        assert!(!ours.is_unlocker && !ours.is_int8_fg);
        assert!(info("winmm.dll", &holds).is_int8_fg);
    }

    #[test]
    fn mirrors_misplaced_proxies_and_achievements() {
        let plain = build(&Spec::default());
        let mut report = Report {
            files: vec![
                info("mods/a.lua", b"one"),
                info("native/mods/a.lua", b"one"),
                info("d3d12.dll", &plain),
                info("plugins/Achievements.dll", &marked(b"a")),
            ],
            ..Default::default()
        };
        analyse(&mut report);
        assert!(report.files[1].is_mirrored && !report.files[0].is_mirrored);
        assert!(report.duplicates.is_empty());
        assert!(
            report
                .notes
                .contains(&"Mirrored into native/: 1 files".to_owned())
        );
        let warns =
            |at: usize, text: &str| report.files[at].warnings.iter().any(|w| w.contains(text));
        assert!(warns(2, "misplaced"));
        assert!(warns(3, "disable to test"));
        assert!(!report.table().contains("native/mods/a.lua"));
    }

    #[test]
    fn both_disabled_folder_names_are_listed_as_off() {
        let root = std::env::temp_dir().join(format!("tq-modtool-scan-off-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = [
            ".disabled/c.dll",
            "mods/.disabled/a.dll",
            "plugins/disabled/b.asi",
        ];
        for path in paths {
            let full = root.join(path);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, path).unwrap();
        }
        let report = scan(&root, None, id).unwrap();
        let _ = std::fs::remove_dir_all(&root);
        let got: Vec<(&str, bool)> = report
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.enabled))
            .collect();
        assert_eq!(got, paths.map(|path| (path, false)));
    }

    fn warned(files: &[FileInfo], at: usize, text: &str) -> bool {
        files[at].warnings.iter().any(|w| w.contains(text))
    }

    #[test]
    fn frame_counter_clash_is_warned() {
        let files = || {
            vec![
                info("mods/HomeSweetHome.dll", b"a"),
                info("plugins/BBC_ViSF.asi", b"b"),
            ]
        };
        let mut both = files();
        warn_conflicts(&mut both, false);
        assert!(warned(&both, 0, "0x80000003") && warned(&both, 1, "0x80000003"));
        let mut opted_out = files();
        warn_conflicts(&mut opted_out, true);
        assert!(!warned(&opted_out, 0, "0x80000003"));
        let mut off = vec![
            info("mods/HomeSweetHome.dll", b"a"),
            info("plugins/.disabled/BBC_ViSF.asi", b"b"),
        ];
        warn_conflicts(&mut off, false);
        assert!(!warned(&off, 0, "0x80000003"));
    }

    #[test]
    fn renamed_duplicate_mods_are_warned() {
        let mut files = vec![
            info("mods/vicerpf_mods.dll", b"same"),
            info("mods/xinputuap.dll", b"same"),
            info("native/mods/xinputuap.dll", b"same"),
            info("mods/.disabled/third.dll", b"same"),
        ];
        warn_conflicts(&mut files, false);
        assert!(warned(&files, 0, "Duplicate copy of xinputuap.dll"));
        assert!(warned(&files, 1, "Duplicate copy of vicerpf_mods.dll"));
        assert_eq!(
            files[0]
                .warnings
                .iter()
                .filter(|w| w.contains("Duplicate"))
                .count(),
            1
        );
        assert!(!warned(&files, 3, "Duplicate"));
    }

    #[test]
    fn vicehook_copies_are_compared_within_each_pair() {
        let layout = |native: &[u8]| {
            let mut report = Report {
                files: vec![
                    info("ViceHook.dll", b"bridge"),
                    info("native/ViceHook.dll", native),
                    info("mods/ViceHook.dll", b"standalone"),
                    info("native/mods/ViceHook.dll", b"standalone"),
                ],
                ..Default::default()
            };
            analyse(&mut report);
            report
        };
        let valid = layout(b"bridge");
        assert!(valid.collisions.is_empty(), "{:?}", valid.collisions);
        assert!((0..4).all(|at| !warned(&valid.files, at, "mismatch")));
        assert!(valid.notes.iter().any(|n| n.starts_with("Informational")));
        let broken = layout(b"other");
        assert_eq!(broken.collisions.len(), 1);
        assert!(warned(&broken.files, 0, "mismatch") && warned(&broken.files, 1, "mismatch"));
        assert!(!warned(&broken.files, 2, "mismatch"));
    }

    /// Scans a throwaway root holding these files.
    fn scanned(tag: &str, files: &[(&str, &str)]) -> Report {
        let root =
            std::env::temp_dir().join(format!("tq-modtool-scan-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (path, data) in files {
            let full = root.join(path);
            std::fs::create_dir_all(full.parent().unwrap()).unwrap();
            std::fs::write(full, data).unwrap();
        }
        let report = scan(&root, None, id).unwrap();
        let _ = std::fs::remove_dir_all(&root);
        report
    }

    fn warnings_of<'a>(report: &'a Report, path: &str) -> &'a [String] {
        &report
            .files
            .iter()
            .find(|f| f.path == path)
            .unwrap()
            .warnings
    }

    #[test]
    fn missing_script_modules_are_warned() {
        let main = concat!(
            "local a = require(\"missing_mod\")\n",
            "local b = require('missing_mod')\n",
            "-- require(\"commented\")\n",
            "--[[\nrequire(\"in_block\")\n]]\n",
            "local s = 'require(\"in_string\")'\n",
            "local c, d = require(\"OK\"), require(\"pack\")\n",
            "local e, f = require(\"beside\"), require(\"./relative\")\n",
            "local g = require(prefix .. \"dynamic\")\n",
            "local h, i = require(\"dir.inner\"), require(\"dot.ted\")\n",
        );
        let report = scanned(
            "require",
            &[
                ("scripts/main.luau", main),
                ("scripts/beside.lua", ""),
                ("scripts/lib/dir/inner.lua", ""),
                ("scripts/lib/dot.ted.lua", ""),
                ("dxgi.dll", ""),
                ("scripts/lib/ok.luau", "require(\"inside_lib\")"),
                ("native/scripts/lib/pack/init.lua", ""),
            ],
        );
        assert_eq!(
            warnings_of(&report, "scripts/main.luau"),
            ["Missing script module 'missing_mod' (required by this script)."]
        );
        assert!(warnings_of(&report, "scripts/lib/ok.luau").is_empty());
        // The root has a `native` folder here, so the proxy belongs there too.
        assert!(
            warnings_of(&report, "dxgi.dll")
                .iter()
                .any(|w| w.starts_with("misplaced:"))
        );
        let alone = scanned("no-native", &[("dxgi.dll", "")]);
        assert!(
            !warnings_of(&alone, "dxgi.dll")
                .iter()
                .any(|w| w.starts_with("misplaced:"))
        );
    }

    #[test]
    fn drift_between_root_and_native_is_warned() {
        let report = scanned(
            "drift",
            &[
                ("plugins/foo.asi", "a"),
                ("plugins/off.asi", "b"),
                ("native/plugins/.disabled/off.asi", "b"),
                ("plugins/disabled/back.asi", "c"),
                ("native/plugins/back.asi", "c"),
                ("plugins/old.asi", "d"),
                ("native/plugins/old.asi", "e"),
                ("plugins/same.asi", "f"),
                ("native/plugins/same.asi", "f"),
                ("vise_core.dll", "g"),
                ("native/vise_core.dll", "h"),
            ],
        );
        let warned =
            |path: &str, text: &str| warnings_of(&report, path).iter().any(|w| w.contains(text));
        assert!(warned("plugins/foo.asi", "Missing from native/plugins/"));
        assert!(warned("plugins/off.asi", "Enabled state differs"));
        assert!(!warned("plugins/off.asi", "Missing from"));
        assert!(warned("native/plugins/back.asi", "Enabled state differs"));
        assert!(warned(
            "plugins/old.asi",
            "Differs from native/plugins/ copy"
        ));
        assert!(warned(
            "vise_core.dll",
            "Differs from native/vise_core.dll copy"
        ));
        for text in ["Missing from", "Enabled state", "Differs from"] {
            assert!(!warned("plugins/same.asi", text));
        }
    }
    #[test]
    fn data_json_is_told_from_manifests() {
        assert!(is_data_json("mods/menu/locales/de.json"));
        assert!(is_data_json("plugins/presets/night.json"));
        assert!(is_data_json("native/shader_cache.json"));
        assert!(!is_data_json("mods/presets/tequila.mod.json"));
        assert!(!is_data_json("mods/settings.json"));
    }

    #[test]
    fn clash_note() {
        let unlock = build(&Spec {
            exports: &["MfgUnlockCoreLoaded"],
            ..Default::default()
        });
        let mut report = Report {
            files: vec![
                info("dxgi.dll", &resource(&wide("ProductName\0OptiScaler\0"))),
                info("mods/u.asi", &unlock),
            ],
            ..Default::default()
        };
        analyse(&mut report);
        assert!(
            report.notes.iter().any(|n| n.contains("MFG Unlocker")),
            "{:?}",
            report.notes
        );
    }

    #[test]
    fn every_file_has_its_category() {
        let plain = build(&Spec::default());
        let unlocker = build(&Spec {
            exports: &["MfgUnlockCoreLoaded"],
            ..Default::default()
        });
        let importer = build(&Spec {
            imports: &[("shared.dll", &["f"])],
            ..Default::default()
        });
        let mut report = Report {
            files: vec![
                info("mods/a.json", b"{}"),
                info("native/tequila_native.dll", &plain),
                info("version.dll", &unlocker),
                info("mfg/x.dll", &plain),
                info("dxgi.dll", &plain),
                info("plugins/vise-menu.asi", &plain),
                info("mods/python312.dll", &plain),
                info("mods/a/lib/util.luau", b"1"),
                info("mods/shared.dll", &plain),
                info("mods/user.dll", &importer),
                info("scripts/a.lua", b"2"),
                info("other.dll", &plain),
            ],
            ..Default::default()
        };
        analyse(&mut report);
        let got: Vec<&str> = report.files.iter().map(|f| f.category().as_str()).collect();
        assert_eq!(
            got,
            [
                "data", "system", "graphics", "graphics", "loader", "loader", "helper", "helper",
                "helper", "game", "game", "other"
            ]
        );
        assert_eq!(report.files[6].role, "library");
        assert_eq!(report.files[8].role, "library");
        let json = report.files[0].to_json(false);
        assert_eq!(
            json.get("category_label").and_then(Value::as_str),
            Some("Settings & Data")
        );
        assert_eq!(json.get("package"), Some(&Value::Null));
    }

    #[test]
    fn a_copy_below_native_has_the_same_role() {
        let plain = build(&Spec::default());
        for path in ["mods/x.dll", "native/mods/x.dll"] {
            let folder = path.split_once('/').map_or("root", |(f, _)| f);
            assert_eq!(
                inspect(path, folder, &plain, &[], id).role,
                "native-mod",
                "{path}"
            );
        }
    }

    #[test]
    fn bundle_manifests_group_loose_and_disabled_files_without_overriding_library_mods() {
        let dir = std::env::temp_dir().join(format!("tq-bundle-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("bundle-vice-fichiers.txt"),
            "plugins\\bhm-alarm-guard.asi\nscripts\\bhm.luau\nscripts\\vice_auto.luau\n",
        )
        .unwrap();
        std::fs::write(dir.join("bundle-vice-version.txt"), "3.0.1 en\n").unwrap();
        let file = |path: &str, manual: Option<bool>| {
            let mut f = info(path, b"1");
            f.package = manual.map(|m| Package {
                id: if m { "manual-x" } else { "lib-x" }.into(),
                title: "X".into(),
                version: String::new(),
                enabled: true,
                manual: m,
                files: Vec::new(),
            });
            f
        };
        let mut report = Report {
            files: vec![
                file("plugins/bhm-alarm-guard.asi", Some(true)),
                file("scripts/disabled/bhm.luau", None),
                file("native/scripts/vice_auto.luau", Some(true)),
                file("mods/bundle_vice_tequila.dll", None),
                file("scripts/bhm.luau", Some(false)),
            ],
            ..Default::default()
        };
        attach_bundle_manifests(&dir, &mut report);
        let _ = std::fs::remove_dir_all(&dir);
        for i in 0..4 {
            let pkg = report.files[i].package.as_ref().expect("grouped");
            assert_eq!(pkg.id, "bundle:bundle-vice");
            assert_eq!(pkg.title, "Bundle Vice");
            assert_eq!(pkg.version, "3.0.1 en");
        }
        assert_eq!(
            report.files[4].package.as_ref().map(|p| p.id.as_str()),
            Some("lib-x")
        );
    }

    #[test]
    fn launcher_packages_are_matched_by_path() {
        let mut report = Report {
            files: vec![info("native/mods/A.lua", b"1")],
            launcher_packages: vec![
                Package {
                    id: "off".into(),
                    files: vec!["mods/a.lua".into()],
                    ..Default::default()
                },
                Package {
                    id: "on".into(),
                    enabled: true,
                    files: vec!["native/mods/a.lua".into()],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        attach_packages(&mut report);
        assert_eq!(
            report.files[0].package.as_ref().map(|p| p.id.as_str()),
            Some("on")
        );
    }

    #[test]
    fn parallel_work_keeps_the_order() {
        let items: Vec<usize> = (0..100).collect();
        assert_eq!(in_parallel(&items, |&n| n), items);
        assert!(in_parallel(&[] as &[usize], |&n| n).is_empty());
    }

    #[test]
    fn root_and_longer_user_names() {
        let root = Path::new("C:\\Games\\Tequila");
        assert_eq!(
            anonymize_with_root("c:/games/tequila/mods and C:\\Games\\Tequila.", root),
            "%GAME%/mods and %GAME%."
        );
        assert_eq!(
            anonymize_with_root("C:\\Games\\Tequila2", root),
            "C:\\Games\\Tequila2"
        );
        assert_eq!(
            anonymize_text("C:\\Users\\bob.smith\\x", Some("C:\\Users\\bob")),
            "%USERPROFILE%\\x"
        );
        assert_eq!(
            anonymize_text("E:\\home\\bob.smith", Some("E:\\home\\bob")),
            "E:\\home\\bob.smith"
        );
    }

    #[test]
    fn profile_paths_are_hidden() {
        let profile = Some("C:\\Users\\Jane Doe");
        for (from, to) in [
            ("C:\\Users\\Jane Doe\\mods", "%USERPROFILE%\\mods"),
            ("c:/users/jane doe/mods", "%USERPROFILE%/mods"),
            (
                "at D:\\Users\\bob\\x and C:\\Users\\eve",
                "at %USERPROFILE%\\x and %USERPROFILE%",
            ),
            ("é C:\\Users\\Jane Doe", "é %USERPROFILE%"),
            ("C:\\Games\\mods", "C:\\Games\\mods"),
        ] {
            assert_eq!(anonymize_text(from, profile), to);
        }
        let mut value = obj([("root", json::str("E:\\home\\me\\t"))]);
        anonymize(&mut value, Some("E:\\home\\me"));
        assert_eq!(
            value.get("root").and_then(Value::as_str),
            Some("%USERPROFILE%\\t")
        );
    }
}
