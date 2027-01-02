//! The structures of `include/tequila_modhost.h`, byte for byte.

use std::ffi::{c_char, c_void};

pub const ABI_MAJOR: u16 = 1;
pub const ABI_MINOR: u16 = 0;

pub const IMAGE_NATIVE: u32 = 0x1;
pub const IMAGE_CLASSIC: u32 = 0x2;

pub const LOG_ERROR: i32 = 0;
pub const LOG_WARN: i32 = 1;
pub const LOG_INFO: i32 = 2;
pub const LOG_DEBUG: i32 = 3;

/// `tq_status` as it crosses the boundary.
pub type RawStatus = i32;

#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Ok = 0,
    InvalidArg = 1,
    Unsupported = 2,
    NotFound = 3,
    Ambiguous = 4,
    Overlap = 5,
    Version = 6,
    AlreadyInit = 7,
}

impl Status {
    pub const fn raw(self) -> RawStatus {
        self as RawStatus
    }
}

/// `C-unwind` so that a panic in a callback built into this binary reaches `catch_unwind`.
pub type EventCallback = unsafe extern "C-unwind" fn(
    event: u32,
    payload: *const c_void,
    payload_size: usize,
    user: *mut c_void,
);
pub type ModInit = unsafe extern "C-unwind" fn(host: *const HostV1) -> RawStatus;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Image {
    pub size: u32,
    pub flags: u32,
    pub base: u64,
    pub mapped_size: u64,
    pub title_size: u64,
    pub entry_rva: u32,
    pub build: u32,
    pub image_hash: [u8; 32],
}

#[repr(C)]
pub struct HostV1 {
    pub size: u32,
    pub abi_major: u16,
    pub abi_minor: u16,
    pub query: unsafe extern "C" fn(
        capability: *const c_char,
        min_version: u32,
        out_iface: *mut *const c_void,
    ) -> RawStatus,
    pub image: unsafe extern "C" fn(out: *mut Image) -> RawStatus,
    pub symbol: unsafe extern "C" fn(name: *const c_char, out_address: *mut u64) -> RawStatus,
    pub scan: unsafe extern "C" fn(
        section: *const c_char,
        pattern: *const c_char,
        out_rva: *mut u32,
    ) -> RawStatus,
    pub subscribe: unsafe extern "C" fn(
        event: u32,
        priority: i32,
        callback: Option<EventCallback>,
        user: *mut c_void,
        out_token: *mut u64,
    ) -> RawStatus,
    pub unsubscribe: unsafe extern "C" fn(token: u64) -> RawStatus,
    pub log: unsafe extern "C" fn(level: i32, utf8: *const c_char),
}

#[repr(C)]
pub struct HooksV1 {
    pub size: u32,
    pub version: u32,
    pub claim_range:
        unsafe extern "C" fn(owner: *const c_char, rva: u32, len: u32, chainable: i32) -> RawStatus,
    pub release_owner: unsafe extern "C" fn(owner: *const c_char) -> RawStatus,
    pub is_claimed: unsafe extern "C" fn(rva: u32, len: u32) -> i32,
    pub classify_prologue: unsafe extern "C" fn(code: *const u8, len: usize) -> u32,
}

#[repr(C)]
pub struct VfsV1 {
    pub size: u32,
    pub version: u32,
    pub normalize: unsafe extern "C" fn(
        path: *const c_char,
        out_buf: *mut c_char,
        out_len: *mut usize,
    ) -> RawStatus,
    pub register_overlay: unsafe extern "C" fn(
        owner: *const c_char,
        virtual_path: *const c_char,
        host_path: *const c_char,
        priority: i32,
    ) -> RawStatus,
    pub resolve: unsafe extern "C" fn(
        virtual_path: *const c_char,
        out_is_stock: *mut i32,
        out_buf: *mut c_char,
        out_len: *mut usize,
    ) -> RawStatus,
}

pub type EngineLog = unsafe extern "C" fn(ctx: *mut c_void, level: i32, utf8: *const c_char);
pub type ResolveBase = unsafe extern "C" fn(
    ctx: *mut c_void,
    key: *const c_char,
    out_is_stock: *mut i32,
    out_buf: *mut c_char,
    out_len: *mut usize,
) -> RawStatus;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct EngineServicesV1 {
    pub size: u32,
    pub abi_major: u16,
    pub abi_minor: u16,
    pub image: Image,
    pub ctx: *mut c_void,
    pub log: Option<EngineLog>,
    pub resolve_base: Option<ResolveBase>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::{align_of, offset_of, size_of};

    #[test]
    fn layouts_match_the_header() {
        assert_eq!((size_of::<Image>(), align_of::<Image>()), (72, 8));
        assert_eq!((size_of::<HostV1>(), align_of::<HostV1>()), (64, 8));
        assert_eq!((size_of::<HooksV1>(), align_of::<HooksV1>()), (40, 8));
        assert_eq!((size_of::<VfsV1>(), align_of::<VfsV1>()), (32, 8));
        assert_eq!(
            (
                size_of::<EngineServicesV1>(),
                align_of::<EngineServicesV1>()
            ),
            (104, 8)
        );
        assert_eq!(size_of::<Status>(), 4);
        assert_eq!(size_of::<Option<EventCallback>>(), 8);
    }

    #[test]
    fn offsets_match_the_header() {
        assert_eq!(
            [
                offset_of!(Image, base),
                offset_of!(Image, entry_rva),
                offset_of!(Image, image_hash)
            ],
            [8, 32, 40]
        );
        assert_eq!(
            [
                offset_of!(HostV1, abi_major),
                offset_of!(HostV1, query),
                offset_of!(HostV1, log)
            ],
            [4, 8, 56]
        );
        assert_eq!(
            [
                offset_of!(HooksV1, claim_range),
                offset_of!(HooksV1, classify_prologue)
            ],
            [8, 32]
        );
        assert_eq!(
            [offset_of!(VfsV1, normalize), offset_of!(VfsV1, resolve)],
            [8, 24]
        );
        assert_eq!(
            [
                offset_of!(EngineServicesV1, image),
                offset_of!(EngineServicesV1, ctx),
                offset_of!(EngineServicesV1, resolve_base)
            ],
            [8, 80, 96]
        );
    }

    #[test]
    fn status_values_match_the_header() {
        let all = [
            Status::Ok,
            Status::InvalidArg,
            Status::Unsupported,
            Status::NotFound,
            Status::Ambiguous,
            Status::Overlap,
            Status::Version,
            Status::AlreadyInit,
        ];
        for (value, status) in all.into_iter().enumerate() {
            assert_eq!(status.raw(), value as i32);
        }
    }
}
