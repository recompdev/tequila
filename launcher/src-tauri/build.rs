use std::{env, fs, path::PathBuf};

fn emit_shipped_shaders() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let shaders_dir = manifest_dir.join("../../shaders/replace");
    println!("cargo:rerun-if-changed={}", shaders_dir.display());

    let mut names: Vec<String> = Vec::new();
    if let Ok(entries) = fs::read_dir(&shaders_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                continue;
            };
            let shipped = match ext.to_ascii_lowercase().as_str() {
                "hlsl" => path.with_extension("dxil"),
                "views" | "interface" | "cbvs" | "srvs" | "tsrvs" | "tuavs" => path,
                _ => continue,
            };
            if let Some(name) = shipped.file_name().and_then(|n| n.to_str()) {
                names.push(name.to_ascii_lowercase());
            }
        }
    }
    names.sort();
    names.dedup();

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let mut code = String::from("pub(crate) const SHIPPED_SHADERS: &[&str] = &[\n");
    for name in &names {
        code.push_str(&format!("    {name:?},\n"));
    }
    code.push_str("];\n");
    // Raw shadow programs (apps/larp/build.rs raw_set), packaged under raw/.
    let raw_dir = shaders_dir.join("raw");
    println!("cargo:rerun-if-changed={}", raw_dir.display());
    let mut raw: Vec<String> = fs::read_dir(&raw_dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str().map(str::to_ascii_lowercase))
        .filter(|n| n.ends_with(".compute.hlsl"))
        .map(|n| n.replace(".hlsl", ".dxil"))
        .collect();
    raw.sort();
    code.push_str("pub(crate) const RAW_SHADERS: &[&str] = &[\n");
    for name in &raw {
        code.push_str(&format!("    {name:?},\n"));
    }
    code.push_str("];\n");
    fs::write(out_dir.join("shipped_shaders.rs"), code).unwrap();
}

// Ported from VODKA 1b58668 (GPL-3.0-or-later).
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
    println!("cargo:rerun-if-env-changed=VODKA_BUILD_ID");
    println!("cargo:rerun-if-env-changed=TEQUILA_DISCORD_APP_ID");
    println!("cargo:rerun-if-env-changed=TEQUILA_DISCORD_CONFIG_URL");
    let id = env::var("TEQUILA_BUILD_ID")
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| env::var("VODKA_BUILD_ID").ok().filter(|v| !v.is_empty()));
    let fallback = concat!(env!("CARGO_PKG_VERSION"), "-dev");
    println!("cargo:rustc-env=TEQUILA_BUILD_ID={}", id.as_deref().unwrap_or(fallback));
    emit_shipped_shaders();
    limit_imports_to_system32();
    tauri_build::build();
}
