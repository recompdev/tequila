fn main() {
    println!("cargo:rerun-if-env-changed=TEQUILA_BUILD_ID");
    if let Ok(id) = std::env::var("TEQUILA_BUILD_ID") {
        println!("cargo:rustc-env=TEQUILA_BUILD_ID={id}");
    }
    let target = std::env::var("TARGET").unwrap_or_default();
    if target.contains("windows-msvc") {
        let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
        let manifest = std::path::Path::new(&dir).join("tequila-modtool.manifest");
        println!("cargo:rerun-if-changed={}", manifest.display());
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!(
            "cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}",
            manifest.display()
        );
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
}
