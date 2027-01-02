//! The NVIDIA driver's shader heap and isolated DXCache settings for this
//! program, written by the program itself.
//!
//! NVIDIA's Windows driver keeps settings per application in profiles (its
//! driver settings database, by the program's file name) and applies a
//! process's profile to it. Setting [`SHADER_HEAP_SETTING`] (`0x001A_BC0F`) is
//! not in NVAPI's header: it is the shader heap size in **bytes** (a DWORD,
//! 512 MiB by default; NOT a bitmask). Setting it to [`REQUIRED_HEAP_BYTES`]
//! (2048 MiB, `0x8000_0000`) prevents `0x887A0005` Device Lost crashes without
//! NVIDIA Profile Inspector. Ported from larp-more-better v0.8.0
//! `apps/larp/src/nvprofile.rs` (GPL-3.0-or-later), this also isolates the
//! profile's driver disk cache folder ([`SHADER_DISK_CACHE_PATH_SETTING`],
//! `0x0019_9FFF`) under `%LOCALAPPDATA%\larp\dxcache` and caps its size
//! ([`SHADER_DISK_CACHE_MAX_SIZE_SETTING`], `0x00AC_8497`) at
//! [`DEFAULT_DXCACHE_MB`] (16384 MiB / 16 GiB):
//!
//! - The profile is the one the driver has for this program's path
//!   (`NvAPI_DRS_FindApplicationByName`): one a user made by hand is kept
//!   and used. With none, the program's file name is put into a profile of
//!   our own ([`PROFILE`]), made if it is not there, so a renamed program
//!   gets its own entry in the same profile.
//! - The shader heap DWORD is set to [`REQUIRED_HEAP_BYTES`] directly (never
//!   bitwise-ORed, which previously corrupted 2048 MiB into 3072 MiB).
//! - DXCache isolation and its 16 GiB cap are skipped when `LARP_CACHE_DIR` is
//!   set (preset/benchmark caches leave the driver's disk cache untouched),
//!   when `LOCALAPPDATA` is unset/empty, or when the target folder fails
//!   validation (local fixed/RAM drive, outside the repository, <= 230 UTF-16
//!   code units).
//! - The database is saved only when the profile or a setting changed: every
//!   start after the first reads and writes nothing more.
//! - The change is the user's driver configuration: it stays when the
//!   program is gone, and is undone by deleting the profile (Profile
//!   Inspector, or the driver's own settings program).
//!
//! - Writing the database needs administrator rights: NVAPI refuses
//!   `NvAPI_DRS_SetSetting` to a user without them with
//!   `NVAPI_INVALID_USER_PRIVILEGE` (-137, `nvapi_lite_common.h`), and the
//!   game is not started as administrator. So the steps are also the
//!   command `larp nvprofile` ([`command`]), whose exit code says whether
//!   it needs those rights; the Windows package's `configure.cmd` runs it
//!   as the user and, where it says so, again as administrator (one prompt
//!   of Windows'), before the game is ever started. At each start the game
//!   takes the same steps ([`apply`]): with the settings there they read and
//!   write nothing.
//!
//! Not known: whether a write takes effect in the process that made it
//! (the driver may have read the profile already), so the line of a write
//! says that the next start has it for certain. Nothing is done under Wine,
//! whose driver has no such database, nor where the driver is not NVIDIA's.

use std::ffi::{OsString, c_void};
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::OnceLock;

/// NVAPI's driver settings functions, by their numbers for
/// `nvapi_QueryInterface` (`nvapi_interface.h`).
const CREATE_SESSION: u32 = 0x0694_D52E;
const DESTROY_SESSION: u32 = 0xDAD9_CFF8;
const LOAD_SETTINGS: u32 = 0x375D_BD6B;
const SAVE_SETTINGS: u32 = 0xFCBC_7E14;
const CREATE_PROFILE: u32 = 0xCC17_6068;
const FIND_PROFILE_BY_NAME: u32 = 0x7E4A_9A0B;
const CREATE_APPLICATION: u32 = 0x4347_A9DE;
const FIND_APPLICATION_BY_NAME: u32 = 0xEEE5_66B2;
const SET_SETTING: u32 = 0x577D_D202;
const GET_SETTING: u32 = 0x73BF_8338;

/// The driver setting: the size of the shader heap, in bytes (a DWORD).
const SHADER_HEAP_SETTING: u32 = 0x001A_BC0F;
/// The shader heap size required for stable runtime operation, MiB and bytes.
const REQUIRED_HEAP_MB: u32 = 2048;
const REQUIRED_HEAP_BYTES: u32 = REQUIRED_HEAP_MB << 20; // 0x8000_0000
/// The driver setting: the folder of the driver's own shader disk cache (a WSTRING).
const SHADER_DISK_CACHE_PATH_SETTING: u32 = 0x0019_9FFF;
/// The driver setting: the most the driver's shader disk cache keeps, MiB (a DWORD).
const SHADER_DISK_CACHE_MAX_SIZE_SETTING: u32 = 0x00AC_8497;
/// Default isolated DXCache cap, MiB (16 GiB).
const DEFAULT_DXCACHE_MB: u32 = 16384;
/// Maximum UTF-16 length of the DXCache folder path so `.nvph` filenames fit
/// the driver's buffer.
const MAX_DXCACHE_DIR_UTF16: usize = 230;
const DRIVE_FIXED: u32 = 3;
const DRIVE_RAMDISK: u32 = 6;
const NVDRS_DWORD_TYPE: u32 = 0;
const NVDRS_WSTRING_TYPE: u32 = 3;

/// The profile a program with none is put into.
const PROFILE: &str = "larp";

/// `NvAPI_Status` values with a meaning here.
const SETTING_NOT_FOUND: i32 = -160;
const PROFILE_NOT_FOUND: i32 = -163;
const EXECUTABLE_NOT_FOUND: i32 = -166;
const INVALID_USER_PRIVILEGE: i32 = -137;

/// `NvAPI_UnicodeString`.
const UNICODE_LEN: usize = 2048;
type Text = [u16; UNICODE_LEN];

/// `NVDRS_PROFILE_V1`.
#[repr(C)]
struct Profile {
    version: u32,
    name: Text,
    gpu_support: u32,
    is_predefined: u32,
    applications: u32,
    settings: u32,
}

/// `NVDRS_APPLICATION_V1`.
#[repr(C)]
struct Application {
    version: u32,
    is_predefined: u32,
    name: Text,
    friendly_name: Text,
    launcher: Text,
}

/// `NVDRS_SETTING_V1` (packed to 4, which these fields are without it).
#[repr(C)]
struct Setting {
    version: u32,
    name: Text,
    id: u32,
    /// `NVDRS_SETTING_TYPE`: 0 is a DWORD, 3 is a WSTRING.
    kind: u32,
    location: u32,
    is_current_predefined: u32,
    is_predefined_valid: u32,
    predefined: [u8; 4100],
    current: [u8; 4100],
}

const _: () = assert!(
    size_of::<Profile>() == 4116 && size_of::<Application>() == 12296 && size_of::<Setting>() == 12320
);

type Handle = *mut c_void;

/// The functions, each with its signature from NVAPI's header.
struct Api {
    create_session: unsafe extern "C" fn(*mut Handle) -> i32,
    destroy_session: unsafe extern "C" fn(Handle) -> i32,
    load_settings: unsafe extern "C" fn(Handle) -> i32,
    save_settings: unsafe extern "C" fn(Handle) -> i32,
    create_profile: unsafe extern "C" fn(Handle, *mut Profile, *mut Handle) -> i32,
    find_profile_by_name: unsafe extern "C" fn(Handle, *mut u16, *mut Handle) -> i32,
    create_application: unsafe extern "C" fn(Handle, Handle, *mut Application) -> i32,
    find_application_by_name: unsafe extern "C" fn(Handle, *mut u16, *mut Handle, *mut Application) -> i32,
    set_setting: unsafe extern "C" fn(Handle, Handle, *mut Setting) -> i32,
    get_setting: unsafe extern "C" fn(Handle, Handle, u32, *mut Setting) -> i32,
}

/// A session of the settings database, ended when dropped.
struct Session<'a> {
    api: &'a Api,
    handle: Handle,
}

impl Drop for Session<'_> {
    fn drop(&mut self) {
        // SAFETY: the session this made.
        unsafe { (self.api.destroy_session)(self.handle) };
    }
}

/// What [`write`] found or did.
pub struct Done {
    /// The program was in no profile and was put into [`PROFILE`].
    pub added: bool,
    /// The shader heap setting's value in the profile before, and now.
    pub before: u32,
    pub now: u32,
    /// Isolated DXCache folder configured (`0x0019_9FFF`), when not skipped.
    pub dxcache_path: Option<String>,
    /// Whether `0x0019_9FFF` was written in this call.
    pub dxcache_path_written: bool,
    /// DXCache max size (`0x00AC_8497`) before and now, in MiB, when isolated.
    pub dxcache_max_before: Option<u32>,
    pub dxcache_max_now: Option<u32>,
    /// Whether any application entry or setting changed and was saved.
    pub changed: bool,
}

/// Why [`write`] did not finish: the step, and NVAPI's status where a call
/// refused (0 otherwise).
struct Refused {
    why: String,
    status: i32,
}

impl From<String> for Refused {
    fn from(why: String) -> Self {
        Self { why, status: 0 }
    }
}

impl From<&str> for Refused {
    fn from(why: &str) -> Self {
        why.to_owned().into()
    }
}

/// `text` as NVAPI takes a string; `None` if it does not fit.
fn text(text: &str) -> Option<Box<Text>> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut out: Box<Text> = Box::new([0; 2048]);
    // One unit at least stays the terminator.
    out.get_mut(..units.len()).filter(|_| units.len() < 2048)?.copy_from_slice(&units);
    Some(out)
}

/// A structure of NVAPI's, zeroed.
fn zeroed<T>() -> Box<T> {
    // SAFETY: called for the structures above, plain integers throughout.
    Box::new(unsafe { std::mem::zeroed() })
}

/// The functions; `Err` where NVAPI or its driver is not there.
fn load() -> Result<Api, String> {
    let query = crate::reflex::interface()?;
    let find = |id: u32, name: &str| {
        // SAFETY: NVAPI's one export, which takes a function's number and
        // returns the function or null.
        let f = unsafe { query(id) };
        if f.is_null() { Err(format!("NVAPI has no {name}")) } else { Ok(f) }
    };
    // SAFETY: each is NVAPI's function of that number, with its signature
    // from NVAPI's header.
    let api = unsafe {
        Api {
            create_session: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut Handle) -> i32>(find(
                CREATE_SESSION,
                "NvAPI_DRS_CreateSession",
            )?),
            destroy_session: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Handle) -> i32>(find(
                DESTROY_SESSION,
                "NvAPI_DRS_DestroySession",
            )?),
            load_settings: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Handle) -> i32>(find(
                LOAD_SETTINGS,
                "NvAPI_DRS_LoadSettings",
            )?),
            save_settings: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Handle) -> i32>(find(
                SAVE_SETTINGS,
                "NvAPI_DRS_SaveSettings",
            )?),
            create_profile: std::mem::transmute::<
                *mut c_void,
                unsafe extern "C" fn(Handle, *mut Profile, *mut Handle) -> i32,
            >(find(CREATE_PROFILE, "NvAPI_DRS_CreateProfile")?),
            find_profile_by_name: std::mem::transmute::<
                *mut c_void,
                unsafe extern "C" fn(Handle, *mut u16, *mut Handle) -> i32,
            >(find(FIND_PROFILE_BY_NAME, "NvAPI_DRS_FindProfileByName")?),
            create_application: std::mem::transmute::<
                *mut c_void,
                unsafe extern "C" fn(Handle, Handle, *mut Application) -> i32,
            >(find(CREATE_APPLICATION, "NvAPI_DRS_CreateApplication")?),
            find_application_by_name: std::mem::transmute::<
                *mut c_void,
                unsafe extern "C" fn(Handle, *mut u16, *mut Handle, *mut Application) -> i32,
            >(find(FIND_APPLICATION_BY_NAME, "NvAPI_DRS_FindApplicationByName")?),
            set_setting: std::mem::transmute::<*mut c_void, unsafe extern "C" fn(Handle, Handle, *mut Setting) -> i32>(
                find(SET_SETTING, "NvAPI_DRS_SetSetting")?,
            ),
            get_setting: std::mem::transmute::<
                *mut c_void,
                unsafe extern "C" fn(Handle, Handle, u32, *mut Setting) -> i32,
            >(find(GET_SETTING, "NvAPI_DRS_GetSetting")?),
        }
    };
    Ok(api)
}

/// `Ok` for status 0, else the call and its status.
fn ok(status: i32, call: &str) -> Result<(), Refused> {
    if status == 0 { Ok(()) } else { Err(Refused { why: format!("{call}: status {status}"), status }) }
}

fn read_dword(src: &[u8; 4100]) -> u32 {
    u32::from_le_bytes([src[0], src[1], src[2], src[3]])
}

fn write_dword(dst: &mut [u8; 4100], value: u32) {
    dst.fill(0);
    dst[..4].copy_from_slice(&value.to_le_bytes());
}

fn encode_wstring(s: &str, dst: &mut [u8; 4100]) -> Result<(), String> {
    if s.contains('\0') {
        return Err("string setting contains an interior NUL".to_owned());
    }
    let units: Vec<u16> = s.encode_utf16().collect();
    if units.len() >= UNICODE_LEN {
        return Err(format!("string setting exceeds {UNICODE_LEN}-unit NUL-terminated buffer"));
    }
    dst.fill(0);
    for (idx, unit) in units.into_iter().enumerate() {
        dst[idx * 2..idx * 2 + 2].copy_from_slice(&unit.to_le_bytes());
    }
    Ok(())
}

fn decode_wstring(src: &[u8; 4100]) -> String {
    let units: Vec<u16> = src[..UNICODE_LEN * 2]
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .take_while(|&u| u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

/// Returns the shader heap value to write when `before` is not already
/// [`REQUIRED_HEAP_BYTES`] (2048 MiB, `0x8000_0000`).
///
/// Setting `0x001A_BC0F` is a byte count (DWORD), not a bitmask; replacing it
/// directly avoids the old `before | 0x4000_0000` bug that turned 2048 MiB
/// into 3072 MiB (`0xC000_0000`) and 512 MiB into 1536 MiB (`0x6000_0000`).
fn next_shader_heap(before: u32) -> Option<u32> {
    (before != REQUIRED_HEAP_BYTES).then_some(REQUIRED_HEAP_BYTES)
}

fn dxcache_path_matches(current: Option<&str>, target: &str) -> bool {
    current.is_some_and(|cur| cur.to_lowercase() == target.to_lowercase())
}

fn next_dxcache_max(before: Option<u32>) -> Option<u32> {
    (before != Some(DEFAULT_DXCACHE_MB)).then_some(DEFAULT_DXCACHE_MB)
}

/// Isolated per-app DXCache directory under `%LOCALAPPDATA%\larp\dxcache`.
/// Without an explicit path, skip when `LARP_CACHE_DIR` is set (so preset/benchmark runs leave
/// the driver's disk cache alone) or when `LOCALAPPDATA` is unset/empty.
fn dxcache_dir(dxcache_override: Option<PathBuf>, var: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    // An elevated helper can be running under a different account. Its environment
    // cannot tell us where the launching user keeps the cache.
    if dxcache_override.is_some() {
        return dxcache_override;
    }
    if var("LARP_CACHE_DIR").is_some() {
        return None;
    }
    let local = PathBuf::from(var("LOCALAPPDATA").filter(|v| !v.is_empty())?);
    Some(local.join("larp").join("dxcache"))
}

/// The folder of the driver's disk cache this program's profile named when this process read it
/// ([`write`]): where the driver keeps it, for `crate::drivercache`. Read whether or not
/// `LARP_CACHE_DIR` is set: the launcher sets it for the game alone, after `larp nvprofile` wrote
/// the folder. `None`: the driver's own folder.
static PROFILE_DXCACHE: OnceLock<Option<PathBuf>> = OnceLock::new();

pub(crate) fn profile_dxcache() -> Option<&'static Path> {
    PROFILE_DXCACHE.get()?.as_deref()
}

/// The folder a profile names, where it is one.
fn named_folder(path: Option<String>) -> Option<PathBuf> {
    path.map(PathBuf::from).filter(|path| path.is_absolute())
}

fn normalize_dxcache_dir(raw: &str) -> Result<(String, char), String> {
    if raw.is_empty() {
        return Err("DXCache directory path cannot be empty".to_owned());
    }
    if raw.contains('\0') {
        return Err("DXCache directory path cannot contain NUL".to_owned());
    }
    if raw.starts_with('%') {
        return Err(
            "NVIDIA's NvMemMapStoragex.dll requires a literal local drive path, not an unexpanded %ENVVAR%".to_owned(),
        );
    }
    let s = raw.replace('/', "\\");
    if s.starts_with(r"\\?\") && s.split('\\').any(|part| part.ends_with(['.', ' '])) {
        return Err("stripping the verbatim path prefix would change the directory path".to_owned());
    }
    if s.split('\\').any(|part| part == "." || part == "..") {
        return Err("NVIDIA DXCache directory path cannot contain '.' or '..' components".to_owned());
    }
    let path = Path::new(&s);
    let mut components = path.components();
    let drive = match (components.next(), components.next()) {
        (Some(Component::Prefix(p)), Some(Component::RootDir)) => match p.kind() {
            Prefix::Disk(b) | Prefix::VerbatimDisk(b) => char::from(b).to_ascii_uppercase(),
            Prefix::UNC(_, _) | Prefix::VerbatimUNC(_, _) => {
                return Err("NVIDIA DXCache directory must be on a local fixed drive, not a UNC share".to_owned());
            }
            _ => {
                return Err(
                    "NVIDIA DXCache directory must be a local DOS drive path (e.g. C:\\path\\to\\dir)".to_owned(),
                );
            }
        },
        _ => {
            return Err(
                "NVIDIA DXCache directory must be an absolute local drive path (e.g. C:\\path\\to\\dir)".to_owned(),
            );
        }
    };
    let mut segments = Vec::new();
    for comp in components {
        match comp {
            Component::Normal(seg) => {
                segments.push(seg.to_str().ok_or("DXCache directory path is not valid Unicode")?);
            }
            _ => return Err("unexpected path component in DXCache directory".to_owned()),
        }
    }
    if segments.is_empty() {
        return Err(format!(
            "refusing to place NVIDIA DXCache directly at drive root {drive}:\\; use a dedicated subdirectory"
        ));
    }
    let normalized = format!("{drive}:\\{}", segments.join("\\"));
    let utf16_len = normalized.encode_utf16().count();
    if utf16_len > MAX_DXCACHE_DIR_UTF16 {
        return Err(format!(
            "NVIDIA DXCache directory path is {utf16_len} UTF-16 units (max {MAX_DXCACHE_DIR_UTF16} so .nvph paths fit the driver's buffer)"
        ));
    }
    Ok((normalized, drive))
}

/// Ensures `path` is outside any larp source tree (`larp-gpu` does not depend
/// on `larp-core`, so this mirrors `larp_core::policy::ensure_outside_repo`
/// for the already-normalized absolute DXCache path).
fn ensure_outside_repo(path: &Path) -> Result<(), String> {
    const ROOT_MARKER: &str = ".larp-root";
    let mut existing = path;
    let mut rest = Vec::new();
    let resolved = loop {
        match std::fs::canonicalize(existing) {
            Ok(mut out) => {
                for component in rest.into_iter().rev() {
                    out.push(component);
                }
                break out;
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let Some(parent) = existing.parent() else {
                    return Err(format!("cannot resolve DXCache directory {}", path.display()));
                };
                if let Some(name) = existing.file_name() {
                    rest.push(name);
                }
                existing = parent;
            }
            Err(err) => return Err(format!("cannot resolve DXCache directory {}: {err}", path.display())),
        }
    };
    for ancestor in resolved.ancestors() {
        if ancestor.join(ROOT_MARKER).is_file() {
            return Err(format!("refusing to place NVIDIA DXCache inside the repository ({})", ancestor.display()));
        }
    }
    Ok(())
}

fn check_fixed_drive(drive: char) -> Result<(), String> {
    unsafe extern "system" {
        fn GetDriveTypeW(lp_root_path_name: *const u16) -> u32;
    }
    let root = [drive as u16, u16::from(b':'), u16::from(b'\\'), 0];
    // SAFETY: NUL-terminated 4-unit root path (e.g. `C:\`).
    let kind = unsafe { GetDriveTypeW(root.as_ptr()) };
    if kind != DRIVE_FIXED && kind != DRIVE_RAMDISK {
        return Err(format!(
            "drive {drive}:\\ is not a fixed local or RAM disk (GetDriveTypeW={kind}); \
             NVIDIA DXCache refuses removable/network drives"
        ));
    }
    Ok(())
}

/// An `explicit` directory comes from the caller's profile while this process may
/// be elevated: use it only if it exists, and never create anything there. Links
/// are resolved (AppData may be redirected) and the checks apply to the target.
fn prepare_dxcache_dir(path: &Path, explicit: bool) -> Result<String, String> {
    if explicit {
        if !path.is_absolute() {
            return Err(format!("DXCache directory {} is not absolute", path.display()));
        }
        return resolve_dxcache_dir(path);
    }
    let abs = std::path::absolute(path).map_err(|e| format!("resolving DXCache directory {}: {e}", path.display()))?;
    let abs = abs.to_str().ok_or("resolved DXCache directory path is not valid Unicode")?;
    let (normalized, drive) = normalize_dxcache_dir(abs)?;
    ensure_outside_repo(Path::new(&normalized))?;
    check_fixed_drive(drive)?;
    std::fs::create_dir_all(&normalized)
        .map_err(|e| format!("creating NVIDIA DXCache directory {normalized}: {e}"))?;
    // Match the elevated profile write even when the default folder is a junction.
    resolve_dxcache_dir(Path::new(&normalized))
}

fn resolve_dxcache_dir(path: &Path) -> Result<String, String> {
    let real = std::fs::canonicalize(path)
        .map_err(|e| format!("DXCache directory {} must already exist: {e}", path.display()))?;
    if !real.is_dir() {
        return Err(format!("DXCache directory {} is not a folder", path.display()));
    }
    let real = real.to_str().ok_or("resolved DXCache directory path is not valid Unicode")?;
    let (normalized, drive) = normalize_dxcache_dir(real)?;
    ensure_outside_repo(Path::new(&normalized))?;
    check_fixed_drive(drive)?;
    Ok(normalized)
}

fn get_dword(api: &Api, session: Handle, profile: Handle, id: u32) -> Result<Option<u32>, Refused> {
    let mut setting = zeroed::<Setting>();
    setting.version = crate::reflex::version::<Setting>();
    // SAFETY: the session, the profile and an out structure.
    let status = unsafe { (api.get_setting)(session, profile, id, &mut *setting) };
    match status {
        0 if setting.kind == NVDRS_DWORD_TYPE => Ok(Some(read_dword(&setting.current))),
        0 => Err(format!("setting {id:#010x} is of type {}, not a DWORD", setting.kind).into()),
        SETTING_NOT_FOUND => Ok(None),
        _ => Err(Refused { why: format!("NvAPI_DRS_GetSetting({id:#010x}): status {status}"), status }),
    }
}

fn get_wstring(api: &Api, session: Handle, profile: Handle, id: u32) -> Result<Option<String>, Refused> {
    let mut setting = zeroed::<Setting>();
    setting.version = crate::reflex::version::<Setting>();
    // SAFETY: the session, the profile and an out structure.
    let status = unsafe { (api.get_setting)(session, profile, id, &mut *setting) };
    match status {
        0 if setting.kind == NVDRS_WSTRING_TYPE => Ok(Some(decode_wstring(&setting.current))),
        0 => Err(format!("setting {id:#010x} is of type {}, not a WSTRING", setting.kind).into()),
        SETTING_NOT_FOUND => Ok(None),
        _ => Err(Refused { why: format!("NvAPI_DRS_GetSetting({id:#010x}): status {status}"), status }),
    }
}

fn set_dword(api: &Api, session: Handle, profile: Handle, id: u32, value: u32) -> Result<(), Refused> {
    let mut setting = zeroed::<Setting>();
    setting.version = crate::reflex::version::<Setting>();
    setting.id = id;
    setting.kind = NVDRS_DWORD_TYPE;
    write_dword(&mut setting.current, value);
    // SAFETY: the session, the profile and the setting.
    ok(unsafe { (api.set_setting)(session, profile, &mut *setting) }, "NvAPI_DRS_SetSetting")
}

fn set_wstring(api: &Api, session: Handle, profile: Handle, id: u32, value: &str) -> Result<(), Refused> {
    let mut setting = zeroed::<Setting>();
    setting.version = crate::reflex::version::<Setting>();
    setting.id = id;
    setting.kind = NVDRS_WSTRING_TYPE;
    encode_wstring(value, &mut setting.current)?;
    // SAFETY: the session, the profile and the setting.
    ok(unsafe { (api.set_setting)(session, profile, &mut *setting) }, "NvAPI_DRS_SetSetting")
}

/// Ensures the shader heap (2048 MiB) and isolated 16 GiB DXCache settings are
/// in this program's profile (the module's comment), through `api`.
fn write(api: &Api, dxcache_override: Option<PathBuf>) -> Result<Done, Refused> {
    let path = std::env::current_exe().map_err(|e| format!("the program's path: {e}"))?;
    let file = path.file_name().and_then(|n| n.to_str()).ok_or("the program's file name is not text")?;
    let mut full = path.to_str().and_then(text).ok_or("the program's path does not fit an NVAPI string")?;
    let name = text(file).ok_or("the program's file name does not fit an NVAPI string")?;

    let mut handle: Handle = std::ptr::null_mut();
    // SAFETY: an out pointer for the session's handle.
    ok(unsafe { (api.create_session)(&mut handle) }, "NvAPI_DRS_CreateSession")?;
    let session = Session { api, handle };
    // SAFETY: the session.
    ok(unsafe { (api.load_settings)(session.handle) }, "NvAPI_DRS_LoadSettings")?;

    // The profile the driver has for this program, else ours with the
    // program put into it.
    let mut profile: Handle = std::ptr::null_mut();
    let mut application = zeroed::<Application>();
    application.version = crate::reflex::version::<Application>();
    // SAFETY: the session, a terminated string of NVAPI's length, and out
    // pointers for the profile and the application's record.
    let found =
        unsafe { (api.find_application_by_name)(session.handle, full.as_mut_ptr(), &mut profile, &mut *application) };
    let added = found == EXECUTABLE_NOT_FOUND;
    if added {
        let mut ours = text(PROFILE).expect("a short name");
        // SAFETY: the session, a terminated string and an out pointer.
        let status = unsafe { (api.find_profile_by_name)(session.handle, ours.as_mut_ptr(), &mut profile) };
        if status == PROFILE_NOT_FOUND {
            let mut made = zeroed::<Profile>();
            made.version = crate::reflex::version::<Profile>();
            made.name = *ours;
            // SAFETY: the session, the profile's description and an out pointer.
            ok(unsafe { (api.create_profile)(session.handle, &mut *made, &mut profile) }, "NvAPI_DRS_CreateProfile")?;
        } else {
            ok(status, "NvAPI_DRS_FindProfileByName")?;
        }
        let mut application = zeroed::<Application>();
        application.version = crate::reflex::version::<Application>();
        application.name = *name;
        // SAFETY: the session, the profile and the application's record.
        ok(
            unsafe { (api.create_application)(session.handle, profile, &mut *application) },
            "NvAPI_DRS_CreateApplication",
        )?;
    } else {
        ok(found, "NvAPI_DRS_FindApplicationByName")?;
    }

    // (Before anything is written: a write counts from the next start on.)
    let folder = if added { None } else { get_wstring(api, session.handle, profile, SHADER_DISK_CACHE_PATH_SETTING).ok().flatten() };
    let _ = PROFILE_DXCACHE.set(named_folder(folder));

    let mut changed = added;
    let before = get_dword(api, session.handle, profile, SHADER_HEAP_SETTING)?.unwrap_or(0);
    let now = next_shader_heap(before).unwrap_or(before);
    if now != before {
        set_dword(api, session.handle, profile, SHADER_HEAP_SETTING, now)?;
        changed = true;
    }

    let explicit = dxcache_override.is_some();
    let dxcache = match dxcache_dir(dxcache_override, |name| std::env::var_os(name)) {
        Some(dir) => match prepare_dxcache_dir(&dir, explicit) {
            Ok(normalized) => Some(normalized),
            Err(why) if explicit => return Err(why.into()),
            Err(why) => {
                tracing::warn!(%why, "NVIDIA DXCache: left as it is");
                None
            }
        },
        None => None,
    };

    let mut dxcache_path = None;
    let mut dxcache_path_written = false;
    let mut dxcache_max_before = None;
    let mut dxcache_max_now = None;
    if let Some(dir) = dxcache {
        let before_path = get_wstring(api, session.handle, profile, SHADER_DISK_CACHE_PATH_SETTING)?;
        if !dxcache_path_matches(before_path.as_deref(), &dir) {
            set_wstring(api, session.handle, profile, SHADER_DISK_CACHE_PATH_SETTING, &dir)?;
            dxcache_path_written = true;
            changed = true;
        }
        let max_before = get_dword(api, session.handle, profile, SHADER_DISK_CACHE_MAX_SIZE_SETTING)?;
        let max_now = next_dxcache_max(max_before).or(max_before);
        if max_now != max_before {
            set_dword(api, session.handle, profile, SHADER_DISK_CACHE_MAX_SIZE_SETTING, DEFAULT_DXCACHE_MB)?;
            changed = true;
        }
        dxcache_path = Some(dir);
        dxcache_max_before = max_before;
        dxcache_max_now = max_now;
    }

    if changed {
        // SAFETY: the session.
        ok(unsafe { (api.save_settings)(session.handle) }, "NvAPI_DRS_SaveSettings")?;
    }
    Ok(Done { added, before, now, dxcache_path, dxcache_path_written, dxcache_max_before, dxcache_max_now, changed })
}

/// What [`ensure`] found or did.
pub enum Outcome {
    /// No NVAPI driver settings here (Wine, another card's driver): why.
    NotHere(String),
    /// The bit was in the profile already: the setting's value.
    Set(u32),
    /// The bit was written.
    Written(Done),
    /// A step failed: why, and whether it was refused for want of
    /// administrator rights.
    Refused { why: String, needs_administrator: bool },
}

/// Has the bit in this program's profile (the module's comment), saying
/// what was found or done.
pub fn ensure() -> Outcome {
    ensure_with_dxcache(None)
}

fn ensure_with_dxcache(dxcache_override: Option<PathBuf>) -> Outcome {
    // GPU unit tests can create a real host. Keep the test executable out
    // of the driver's settings database (hodenbaer #1496, 15fe5a33).
    if cfg!(test) {
        return Outcome::NotHere("driver profile changes disabled in GPU tests".to_owned());
    }
    if crate::host::on_wine() {
        return Outcome::NotHere("under Wine, whose driver has no settings database".to_owned());
    }
    let api = match load() {
        Ok(api) => api,
        Err(why) => return Outcome::NotHere(why),
    };
    match write(&api, dxcache_override) {
        Ok(done) if !done.changed => Outcome::Set(done.now),
        Ok(done) => Outcome::Written(done),
        Err(Refused { why, status }) => Outcome::Refused { why, needs_administrator: status == INVALID_USER_PRIVILEGE },
    }
}

/// Before the host device is made: the shader heap and isolated DXCache
/// settings are in this program's driver profile from here on (the module's
/// comment). What was found or done is said in one line; a failure leaves the
/// steps to the user.
pub(crate) fn apply() {
    let setting = format_args!("{SHADER_HEAP_SETTING:#010x}");
    match ensure() {
        Outcome::NotHere(why) => tracing::debug!(why, "NVIDIA driver profile: nothing set, no NVAPI driver settings here"),
        Outcome::Set(now) => {
            tracing::info!(%setting, value = format_args!("{now:#010x}"), "NVIDIA driver profile: the shader heap and DXCache settings are set");
        }
        Outcome::Written(Done {
            added,
            before,
            now,
            dxcache_path,
            dxcache_path_written,
            dxcache_max_before,
            dxcache_max_now,
            changed: _,
        }) => tracing::info!(
            %setting,
            before = format_args!("{before:#010x}"),
            now = format_args!("{now:#010x}"),
            dxcache_path = dxcache_path.as_deref(),
            dxcache_path_written,
            dxcache_max_before,
            dxcache_max_now,
            program_added_to_profile = added.then_some(PROFILE),
            "NVIDIA driver profile: settings were written for this program; the driver may have read \
             the profile before this, the next start has them for certain"
        ),
        Outcome::Refused { why, needs_administrator: true } => tracing::warn!(
            %setting,
            value = format_args!("{REQUIRED_HEAP_BYTES:#010x}"),
            dxcache_max_mb = DEFAULT_DXCACHE_MB,
            why,
            "NVIDIA driver profile: the shader heap / DXCache settings are not set, and writing them needs \
             administrator rights: run `larp nvprofile` as administrator once (the package's configure.cmd does, \
             with one prompt), or set them by hand in this program's profile (NVIDIA Profile Inspector)"
        ),
        Outcome::Refused { why, needs_administrator: false } => tracing::warn!(
            %setting,
            value = format_args!("{REQUIRED_HEAP_BYTES:#010x}"),
            dxcache_max_mb = DEFAULT_DXCACHE_MB,
            why,
            "NVIDIA driver profile: the shader heap / DXCache settings could not be written; set them by hand \
             in this program's profile (NVIDIA Profile Inspector)"
        ),
    }
}

/// `larp nvprofile`: [`ensure`], said in one line on standard output. The
/// exit code: 0 the settings are set (now or before), 1 a step failed, 2 the
/// write needs administrator rights, 3 nothing to do here (no NVIDIA
/// driver settings).
pub fn command() -> i32 {
    command_with_dxcache(None)
}

/// Apply the profile for the calling user's DXCache even when UAC changes accounts.
pub fn command_with_dxcache(dxcache_override: Option<PathBuf>) -> i32 {
    let path = std::env::current_exe().map_or_else(|_| "this program".to_owned(), |p| p.display().to_string());
    match ensure_with_dxcache(dxcache_override) {
        Outcome::NotHere(why) => {
            println!("NVIDIA driver profile: nothing to set here ({why})");
            3
        }
        Outcome::Set(now) => {
            println!(
                "NVIDIA driver profile: shader heap ({SHADER_HEAP_SETTING:#010x} = {now:#010x}) \
                 and DXCache settings are set for {path}"
            );
            0
        }
        Outcome::Written(Done {
            added,
            before,
            now,
            dxcache_path,
            dxcache_path_written,
            dxcache_max_before,
            dxcache_max_now,
            changed: _,
        }) => {
            let profile = if added { format!(" in profile \"{PROFILE}\", the program added to it") } else { String::new() };
            let dxcache_note = match dxcache_path {
                Some(dir) => {
                    let max_text = match (dxcache_max_before, dxcache_max_now) {
                        (Some(b), Some(n)) if b != n => format!("{b} -> {n} MiB"),
                        (None, Some(n)) => format!("unset -> {n} MiB"),
                        (_, Some(n)) => format!("{n} MiB"),
                        _ => "unchanged".to_owned(),
                    };
                    let state = if dxcache_path_written { "written" } else { "set" };
                    format!("; DXCache {state}: {dir} (max {max_text})")
                }
                None => String::new(),
            };
            println!(
                "NVIDIA driver profile: settings written for {path}{profile} ({SHADER_HEAP_SETTING:#010x}: \
                 {before:#010x} -> {now:#010x}{dxcache_note})"
            );
            0
        }
        Outcome::Refused { why, needs_administrator } => {
            if needs_administrator {
                println!(
                    "NVIDIA driver profile: writing the shader heap / DXCache settings needs administrator rights ({why})"
                );
                2
            } else {
                println!("NVIDIA driver profile: the shader heap / DXCache settings could not be written ({why})");
                1
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env<'a>(set: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
        move |name| set.iter().find(|(k, _)| *k == name).map(|(_, v)| OsString::from(v))
    }

    #[test]
    fn gpu_tests_leave_the_driver_profile_alone() {
        assert!(matches!(ensure(), Outcome::NotHere(why) if why == "driver profile changes disabled in GPU tests"));
    }

    #[test]
    fn shader_heap_sets_exact_2048_mib_without_bitwise_or_corruption() {
        assert_eq!(REQUIRED_HEAP_BYTES, 0x8000_0000);
        assert_eq!(next_shader_heap(0), Some(0x8000_0000));
        // Driver default 512 MiB: must not become 1536 MiB (0x6000_0000).
        assert_eq!(next_shader_heap(0x2000_0000), Some(0x8000_0000));
        // 1024 MiB: upgraded cleanly to 2048 MiB.
        assert_eq!(next_shader_heap(0x4000_0000), Some(0x8000_0000));
        // Previously corrupted 3072 MiB (0x8000_0000 | 0x4000_0000) and 1536 MiB: repaired to 2048 MiB.
        assert_eq!(next_shader_heap(0xC000_0000), Some(0x8000_0000));
        assert_eq!(next_shader_heap(0x6000_0000), Some(0x8000_0000));
        // Already 2048 MiB: no write needed.
        assert_eq!(next_shader_heap(0x8000_0000), None);
    }

    #[test]
    fn explicit_dxcache_uses_the_callers_path_across_elevation() {
        let caller = PathBuf::from(r"C:\Users\User A\AppData\Local\larp\dxcache");
        let elevated = [("LOCALAPPDATA", r"C:\Users\AdminB\AppData\Local"), ("LARP_CACHE_DIR", "other")];
        assert_eq!(dxcache_dir(Some(caller.clone()), env(&elevated)), Some(caller.clone()));
        assert_eq!(dxcache_dir(Some(caller.clone()), env(&[])), Some(caller));
        assert_eq!(dxcache_dir(None, env(&elevated)), None);
    }

    #[test]
    fn dxcache_dir_uses_isolated_localappdata_and_respects_larp_cache_dir() {
        let local = [("LOCALAPPDATA", r"C:\fixture\AppData\Local")];
        assert_eq!(
            dxcache_dir(None, env(&local)),
            Some(PathBuf::from(r"C:\fixture\AppData\Local").join("larp").join("dxcache"))
        );
        let preset = [("LOCALAPPDATA", r"C:\fixture\AppData\Local"), ("LARP_CACHE_DIR", r"D:\bench\cache")];
        assert_eq!(dxcache_dir(None, env(&preset)), None);
        assert_eq!(dxcache_dir(None, env(&[("LARP_CACHE_DIR", "")])), None);
        assert_eq!(dxcache_dir(None, env(&[])), None);
        assert_eq!(dxcache_dir(None, env(&[("LOCALAPPDATA", "")])), None);
    }

    #[test]
    fn only_a_folder_named_in_full_is_the_profile_s() {
        assert_eq!(named_folder(Some(r"C:\fixture\larp\dxcache".into())), Some(PathBuf::from(r"C:\fixture\larp\dxcache")));
        for other in [None, Some(String::new()), Some("dxcache".into())] {
            assert_eq!(named_folder(other), None);
        }
    }

    #[test]
    fn dxcache_max_caps_at_16_gib_and_skips_when_matching() {
        assert_eq!(DEFAULT_DXCACHE_MB, 16384);
        assert_eq!(next_dxcache_max(None), Some(16384));
        assert_eq!(next_dxcache_max(Some(4096)), Some(16384));
        assert_eq!(next_dxcache_max(Some(u32::MAX)), Some(16384));
        assert_eq!(next_dxcache_max(Some(16384)), None);
    }

    #[test]
    fn dxcache_path_comparison_is_case_insensitive() {
        assert!(dxcache_path_matches(Some(r"c:\Users\a\AppData\Local\LARP\dxcache"), r"C:\Users\a\AppData\Local\larp\dxcache"));
        assert!(!dxcache_path_matches(Some(r"C:\Users\a\AppData\Local\NVIDIA\DXCache"), r"C:\Users\a\AppData\Local\larp\dxcache"));
        assert!(!dxcache_path_matches(None, r"C:\Users\a\AppData\Local\larp\dxcache"));
    }

    #[test]
    fn dxcache_folders_are_local_drive_paths_the_driver_can_take() {
        assert_eq!(normalize_dxcache_dir("c:/fixture/larp/dxcache").unwrap(), (r"C:\fixture\larp\dxcache".to_owned(), 'C'));
        assert_eq!(normalize_dxcache_dir(r"\\?\D:\larp\dxcache").unwrap(), (r"D:\larp\dxcache".to_owned(), 'D'));
        assert_eq!(normalize_dxcache_dir(r"E:\x\").unwrap().0, r"E:\x");
        for bad in [
            "",
            r"\\server\share\dxcache",
            r"\\?\UNC\server\share\dxcache",
            r"\\?\C:\trailing space \dxcache",
            r"C:\",
            r"relative\dxcache",
            r"C:dxcache",
            r"%LOCALAPPDATA%\dxcache",
            r"C:\a\..\b",
            r"C:\a\.\b",
            "C:\\a\0b",
        ] {
            assert!(normalize_dxcache_dir(bad).is_err(), "{bad:?}");
        }
        let at_limit = format!(r"C:\{}", "a".repeat(MAX_DXCACHE_DIR_UTF16 - 3));
        assert_eq!(normalize_dxcache_dir(&at_limit).unwrap().0.encode_utf16().count(), MAX_DXCACHE_DIR_UTF16);
        assert!(normalize_dxcache_dir(&format!("{at_limit}a")).is_err());
    }

    #[test]
    fn dword_and_wstring_round_trip_in_nvdrs_value_buffers() {
        let mut buf = [0xAAu8; 4100];
        write_dword(&mut buf, REQUIRED_HEAP_BYTES);
        assert_eq!(read_dword(&buf), 0x8000_0000);
        assert!(buf[4..].iter().all(|&b| b == 0));

        buf.fill(0xAA);
        encode_wstring(r"C:\é\larp\dxcache", &mut buf).unwrap();
        assert_eq!(decode_wstring(&buf), r"C:\é\larp\dxcache");
        let units: Vec<u16> = r"C:\é\larp\dxcache".encode_utf16().collect();
        assert!(buf[units.len() * 2..].iter().all(|&b| b == 0));

        assert!(encode_wstring("a\0b", &mut buf).is_err());
        assert!(encode_wstring(&"a".repeat(UNICODE_LEN), &mut buf).is_err());
        assert!(encode_wstring(&"a".repeat(UNICODE_LEN - 1), &mut buf).is_ok());
    }

    #[test]
    fn ensure_outside_repo_rejects_worktree_path() {
        let inside = Path::new(env!("CARGO_MANIFEST_DIR")).join("dxcache");
        assert!(ensure_outside_repo(&inside).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn explicit_dxcache_dir_is_resolved_but_never_created() {
        let root = std::env::temp_dir().join(format!("larp-dxcache-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let missing = root.join("missing");
        assert!(prepare_dxcache_dir(&missing, true).is_err());
        assert!(!root.exists());
        assert!(prepare_dxcache_dir(Path::new("relative"), true).is_err());

        let real = root.join("real");
        std::fs::create_dir_all(&real).unwrap();
        let file = root.join("file");
        std::fs::write(&file, b"x").unwrap();
        assert!(prepare_dxcache_dir(&file, true).is_err());
        let expected = prepare_dxcache_dir(&real, true).unwrap();
        assert!(!expected.starts_with(r"\\"));

        // A redirected folder keeps working: the driver gets the real target.
        let link = root.join("link");
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"]).arg(&link).arg(&real).output().unwrap();
        assert!(made.status.success(), "{made:?}");
        assert_eq!(prepare_dxcache_dir(&link, true).unwrap(), expected);
        assert_eq!(prepare_dxcache_dir(&link, false).unwrap(), expected);
        std::fs::remove_dir(&link).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
    }
}
