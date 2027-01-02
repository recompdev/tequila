use std::env;

/// The key of a closed test's password (src/test_lock.rs). A wrong one stops the build: it would make a test nobody can open.
fn test_lock() {
    println!("cargo:rerun-if-env-changed=TEQUILA_TEST_LOCK");
    let key = env::var("TEQUILA_TEST_LOCK").unwrap_or_default();
    let whole = key.len() == 64 && key.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    assert!(key.is_empty() || whole, "TEQUILA_TEST_LOCK is no key: use build-release.ps1 -TestPasswordFile");
    println!("cargo:rustc-env=TEQUILA_TEST_LOCK_MARK=tequila-test-lock:{key}");
}

// Ported from VK 1b58668 (GPL-3.0-or-later).
/// Loads every static import from System32 (`LOAD_LIBRARY_SEARCH_SYSTEM32`),
/// never from the launcher's folder, where game mods may have left their own
/// `winmm.dll` or `dxgi.dll`. Windows applies it before `main`, which limits
/// later loads itself (see src/platform/windows/dll_search.rs).
fn limit_imports_to_system32() {
    let target = |key: &str| env::var(key).unwrap_or_default();
    if target("CARGO_CFG_TARGET_OS") == "windows" && target("CARGO_CFG_TARGET_ENV") == "msvc" {
        println!("cargo:rustc-link-arg-bin=tequila-launcher=/DEPENDENTLOADFLAG:0x800");
    }
}

fn main() {
    println!("cargo:rerun-if-changed=icons/icon.ico");
    // Release identity checked by build scripts (see apps/larp/build.rs).
    println!("cargo:rerun-if-env-changed=TEQUILA_BUILD_ID");
    println!("cargo:rerun-if-env-changed=TEQUILA_DISCORD_APP_ID");
    println!("cargo:rerun-if-env-changed=TEQUILA_DISCORD_CONFIG_URL");
    let id = env::var("TEQUILA_BUILD_ID")
        .ok()
        .filter(|v| !v.is_empty());
    let fallback = concat!(env!("CARGO_PKG_VERSION"), "-dev");
    println!("cargo:rustc-env=TEQUILA_BUILD_ID={}", id.as_deref().unwrap_or(fallback));
    test_lock();
    limit_imports_to_system32();
    tauri_build::build();
}
