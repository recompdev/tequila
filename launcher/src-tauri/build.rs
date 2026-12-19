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
    fs::write(out_dir.join("shipped_shaders.rs"), code).unwrap();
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
    tauri_build::build();
}
