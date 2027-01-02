//! The DXIL validator of the Windows SDK installed here, for tests. The
//! library itself never needs it.

use std::ffi::{c_char, c_void};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

type Status = i32;
type Guid = [u8; 16];

unsafe extern "system" {
    fn LoadLibraryW(name: *const u16) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
}

const VALIDATOR_CLASS: Guid = guid(0x8ca3_e215, 0xf728, 0x4cf3, [0x8c, 0xdd, 0x88, 0xaf, 0x91, 0x75, 0x87, 0xa1]);
const VALIDATOR: Guid = guid(0xa6e8_2bd2, 0x1fd7, 0x4826, [0x98, 0x11, 0x28, 0x57, 0xe7, 0x97, 0xf4, 0x9a]);
const UNKNOWN: Guid = guid(0, 0, 0, [0xc0, 0, 0, 0, 0, 0, 0, 0x46]);
const BLOB: Guid = guid(0x8ba5_fb08, 0x5195, 0x40e2, [0xac, 0x58, 0x0d, 0x98, 0x9c, 0x3a, 0x01, 0x02]);

const fn guid(a: u32, b: u16, c: u16, d: [u8; 8]) -> Guid {
    let (a, b, c) = (a.to_le_bytes(), b.to_le_bytes(), c.to_le_bytes());
    [a[0], a[1], a[2], a[3], b[0], b[1], c[0], c[1], d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]]
}

/// An interface pointer: the first word of the object is its table of methods.
type Object = *mut *const usize;

/// Method `slot` of `object`.
///
/// # Safety
/// `F` is the type of that method.
unsafe fn method<F: Copy>(object: Object, slot: usize) -> F {
    unsafe { std::mem::transmute_copy(&*(*object).add(slot)) }
}

unsafe fn release(object: Object) {
    if !object.is_null() {
        unsafe { method::<unsafe extern "system" fn(Object) -> u32>(object, 2)(object) };
    }
}

/// Our container as the blob the validator asks for. It lives on the stack of
/// [`validate_with`], so nobody counts who holds it.
#[repr(C)]
struct Container {
    methods: *const BlobMethods,
    data: *mut u8,
    len: usize,
}

#[repr(C)]
struct BlobMethods {
    query: unsafe extern "system" fn(*mut Container, *const Guid, *mut *mut c_void) -> Status,
    add: unsafe extern "system" fn(*mut Container) -> u32,
    release: unsafe extern "system" fn(*mut Container) -> u32,
    data: unsafe extern "system" fn(*mut Container) -> *mut u8,
    len: unsafe extern "system" fn(*mut Container) -> usize,
}

static METHODS: BlobMethods = BlobMethods { query, add: held, release: held, data, len };

unsafe extern "system" fn query(this: *mut Container, id: *const Guid, out: *mut *mut c_void) -> Status {
    let known = unsafe { *id == UNKNOWN || *id == BLOB };
    unsafe { *out = if known { this.cast() } else { null_mut() } };
    if known { 0 } else { 0x8000_4002_u32 as i32 }
}

unsafe extern "system" fn held(_: *mut Container) -> u32 {
    1
}

unsafe extern "system" fn data(this: *mut Container) -> *mut u8 {
    unsafe { (*this).data }
}

unsafe extern "system" fn len(this: *mut Container) -> usize {
    unsafe { (*this).len }
}

/// The newest `dxil.dll` of the installed SDKs.
fn library() -> PathBuf {
    let kits = r"C:\Program Files (x86)\Windows Kits\10\bin";
    let versions = std::fs::read_dir(kits).unwrap_or_else(|e| panic!("no Windows SDK in {kits}: {e}"));
    let found = versions.filter_map(|v| Some(v.ok()?.path().join(r"x64\dxil.dll"))).filter(|p| p.exists());
    found.max().expect("a Windows SDK with dxil.dll")
}

/// Whether the runtime would take the container, or what it says against it.
#[allow(dead_code, reason = "the tool names its own library")]
pub fn validate(container: &[u8]) -> Result<(), String> {
    validate_with(&library(), container)
}

/// The same with the validator in `library`, a `dxil.dll`.
pub fn validate_with(library: &Path, container: &[u8]) -> Result<(), String> {
    type Create = unsafe extern "system" fn(*const Guid, *const Guid, *mut Object) -> Status;
    type Validate = unsafe extern "system" fn(Object, *mut Container, u32, *mut Object) -> Status;
    type GetStatus = unsafe extern "system" fn(Object, *mut Status) -> Status;
    type GetErrors = unsafe extern "system" fn(Object, *mut Object) -> Status;
    /// The validator signs the container where it lies.
    const IN_PLACE: u32 = 1;

    let mut copy = container.to_vec();
    let mut blob = Container { methods: &METHODS, data: copy.as_mut_ptr(), len: copy.len() };
    let name: Vec<u16> = library.to_string_lossy().encode_utf16().chain([0]).collect();
    // The interfaces are those of `dxcapi.h`: a result has its status at slot
    // 3 and its errors at 5, a blob its bytes at 3 and their number at 4.
    unsafe {
        let module = LoadLibraryW(name.as_ptr());
        assert!(!module.is_null(), "dxil.dll does not load");
        let create = GetProcAddress(module, c"DxcCreateInstance".as_ptr());
        assert!(!create.is_null(), "dxil.dll without DxcCreateInstance");
        let create: Create = std::mem::transmute(create);
        let mut validator: Object = null_mut();
        assert!(create(&VALIDATOR_CLASS, &VALIDATOR, &mut validator) >= 0, "no validator");
        let mut result: Object = null_mut();
        let called = method::<Validate>(validator, 3)(validator, &mut blob, IN_PLACE, &mut result);
        assert!(called >= 0 && !result.is_null(), "the validator failed: {called:#x}");
        let mut status = 0;
        method::<GetStatus>(result, 3)(result, &mut status);
        let mut answer = Ok(());
        if status < 0 {
            let mut errors: Object = null_mut();
            method::<GetErrors>(result, 5)(result, &mut errors);
            let mut text = format!("{status:#x}");
            if !errors.is_null() {
                let at = method::<unsafe extern "system" fn(Object) -> *const u8>(errors, 3)(errors);
                let len = method::<unsafe extern "system" fn(Object) -> usize>(errors, 4)(errors);
                text += ": ";
                text += &String::from_utf8_lossy(std::slice::from_raw_parts(at, len));
                release(errors);
            }
            answer = Err(text);
        }
        release(result);
        release(validator);
        answer
    }
}
