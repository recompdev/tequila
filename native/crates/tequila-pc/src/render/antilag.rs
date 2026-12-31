//! Radeon Anti-Lag 2 for Native. One context shared by the input, rendering and
//! presentation threads. Never hold a renderer/global mutex during AMD's delay.
use std::ffi::c_void;
use std::sync::{Arc, Mutex, Weak};
use std::sync::atomic::{AtomicBool, Ordering};
use windows::Win32::Graphics::Direct3D12::ID3D12Device;
use windows::core::Interface;

unsafe extern "C" {
    fn tequila_al_create(device: *mut c_void, out: *mut *mut c_void) -> i32;
    fn tequila_al_input(ptr: *mut c_void, enabled: i32) -> i32;
    fn tequila_al_rendered(ptr: *mut c_void) -> i32;
    fn tequila_al_present(ptr: *mut c_void, generated: i32) -> i32;
    fn tequila_al_destroy(ptr: *mut c_void);
}

// The settings file is read before a Radeon device exists. Keep the preference
// across device recreation, while active/failed belong to each driver.
static REQUESTED: AtomicBool = AtomicBool::new(false);
static CURRENT: Mutex<Weak<Driver>> = Mutex::new(Weak::new());

pub(super) struct Driver {
    ptr: *mut c_void,
    _device: ID3D12Device,
    active: AtomicBool,
    failed: AtomicBool,
}
// SAFETY: AMD specifies these calls on different threads. Only the single game
// tick updates the SDK state. Frame markers use the immutable driver interface.
// The last Arc releases it before dropping the device.
unsafe impl Send for Driver {}
// SAFETY: as above. No mutable SDK state is accessed directly from Rust.
unsafe impl Sync for Driver {}

impl Drop for Driver {
    fn drop(&mut self) {
        // SAFETY: no in-flight calls can outlive their Arc.
        unsafe { tequila_al_destroy(self.ptr) };
    }
}

fn create(device: &ID3D12Device) -> Result<Arc<Driver>, i32> {
    let mut ptr = std::ptr::null_mut();
    // SAFETY: a live D3D12 device and a writable output. Success transfers ownership.
    let hr = unsafe { tequila_al_create(device.as_raw(), &mut ptr) };
    if hr != 0 || ptr.is_null() { return Err(hr); }
    Ok(Arc::new(Driver {
        ptr, _device: device.clone(), active: AtomicBool::new(false), failed: AtomicBool::new(false),
    }))
}

pub(super) fn attach(device: &ID3D12Device) -> Option<Arc<Driver>> {
    // Keep an idle context available for F10 even when the launcher starts off.
    if super::card::radeon().is_none() {
        return None;
    }
    let mut slot = CURRENT.lock().ok()?;
    if let Some(driver) = slot.upgrade() {
        return (driver._device == *device).then_some(driver);
    }
    match create(device) {
        Ok(driver) => {
            *slot = Arc::downgrade(&driver);
            Some(driver)
        }
        Err(hr) => {
            tracing::warn!("AMD Anti-Lag 2 unavailable ({hr:#x}), keeping normal pacing");
            None
        }
    }
}

fn current() -> Option<Arc<Driver>> {
    CURRENT.lock().ok()?.upgrade().filter(|d| !d.failed.load(Ordering::Acquire))
}

/// Only expose the control after the Radeon driver accepted the device.
pub(crate) fn requested() -> Option<bool> {
    current().map(|_| REQUESTED.load(Ordering::Acquire))
}

pub(crate) fn request(enabled: bool) {
    REQUESTED.store(enabled, Ordering::Release);
}

impl Driver {
    fn accepted(&self, hr: i32, stage: &str) -> bool {
        if hr < 0 && !self.failed.swap(true, Ordering::AcqRel) {
            tracing::warn!("AMD Anti-Lag 2 stopped at {stage} ({hr:#x})");
        }
        hr >= 0
    }

    fn input(&self) {
        // The menu publishes intent only. Update and its mutable SDK state
        // stay on the input thread, including the final Update(false).
        let enabled = REQUESTED.load(Ordering::Acquire);
        if !enabled && !self.active.load(Ordering::Acquire) { return; }
        // SAFETY: called once on the game thread immediately before the input tick.
        let hr = unsafe { tequila_al_input(self.ptr, enabled.into()) };
        if !self.accepted(hr, "input") { return; }
        if !enabled {
            self.active.store(false, Ordering::Release);
            tracing::info!("AMD Anti-Lag 2 inactive (Native)");
            return;
        }
        if !self.active.swap(true, Ordering::AcqRel) {
            tracing::info!("AMD Anti-Lag 2 active (Native, SDK limiter off)");
        }
    }

    fn rendered(&self) {
        if self.active.load(Ordering::Acquire) {
            // SAFETY: on the rendering thread after submitting the frame.
            self.accepted(unsafe { tequila_al_rendered(self.ptr) }, "render");
        }
    }

    fn present(&self, generated: bool) {
        if self.active.load(Ordering::Acquire) {
            // SAFETY: the presenting thread owns the swap chain turn.
            self.accepted(unsafe { tequila_al_present(self.ptr, generated.into()) }, "present");
        }
    }
}

pub(super) fn input() { if let Some(d) = current() { d.input(); } }

pub(super) fn rendered() { if let Some(d) = current() { d.rendered(); } }

#[cfg(test)]
fn active() -> bool {
    current().is_some_and(|driver| driver.active.load(Ordering::Acquire))
}

pub(super) fn present(generated: bool) { if let Some(d) = current() { d.present(generated); } }

#[cfg(test)]
pub(crate) fn menu_test_driver() -> impl Drop {
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_12_0;
    use windows::Win32::Graphics::Direct3D12::D3D12CreateDevice;
    let mut device: Option<ID3D12Device> = None;
    // SAFETY: default adapter and writable device slot.
    unsafe { D3D12CreateDevice(None, D3D_FEATURE_LEVEL_12_0, &mut device) }.unwrap();
    let driver = create(&device.unwrap()).unwrap();
    *CURRENT.lock().unwrap() = Arc::downgrade(&driver);
    driver
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a supported Radeon and driver"]
    fn driver_accepts_native_markers() {
        let _one = crate::settings::alone();
        let context = menu_test_driver();
        let driver = current().unwrap();
        rendered();
        present(false);
        for on in [false, true, true, false, true] {
            request(on);
            input();
            assert_eq!(active(), on);
            rendered();
            for _ in 0..5 { present(true); }
            present(false);
        }
        assert!(driver.active.load(Ordering::Acquire));
        assert!(!driver.failed.load(Ordering::Acquire));
        drop(driver);
        drop(context);
        assert!(current().is_none());
        assert!(!active());
    }
}
