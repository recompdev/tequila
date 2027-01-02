//! `tequila-native pc-program <the game's exe> <the PC program> [<the version's name>]`: makes the game's program into one Windows starts
//! (`tequila_pc::system::program`, docs/PC_SYSTEM.md). The new file belongs beside `tequila_native.dll`, in which it begins, and stays on this computer: it is the player's own game.
//!
//! `tequila-native prebuild-fast-stream [--store <part of a path>] [--max-stores <n>]`: fills the Fast-Stream Cache from the game's texture files without
//! the game (`tequila_pc::render::gdeflate_prebuild`). It is here and not in the library so that nothing of the game is loaded for it, and beside the
//! library so that it looks for mods and for DirectStorage where the game does.
use std::path::Path;
use std::process::ExitCode;

use tequila_pc::render::gdeflate_prebuild;
use tequila_pc::system::program;
use tequila_pc::title;

fn main() -> ExitCode {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    if arguments.first().is_some_and(|what| what == "prebuild-fast-stream") {
        return match asked(&arguments[1..]) {
            Some((only, most)) => ExitCode::from(gdeflate_prebuild::command(only, most)),
            None => {
                eprintln!("tequila-native prebuild-fast-stream [--store <part of a .ttpf file's path>] [--max-stores <n>]");
                ExitCode::from(2)
            }
        };
    }
    let (what, exe, out, name) = match &arguments[..] {
        [what, exe, out] => (what, exe, out, String::new()),
        [what, exe, out, name] => (what, exe, out, name.to_string_lossy().into_owned()),
        _ => {
            eprintln!("tequila-native pc-program <the game's {}> <the PC program> [<the version's name>]", title::PROGRAM);
            return ExitCode::from(2);
        }
    };
    if what != "pc-program" {
        eprintln!("`{}`? There are only pc-program and prebuild-fast-stream.", what.display());
        return ExitCode::from(2);
    }
    match make(exe.as_ref(), out.as_ref(), &name) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

/// Which texture files are asked for, and how many at most.
fn asked(arguments: &[std::ffi::OsString]) -> Option<(Option<String>, Option<usize>)> {
    let (mut only, mut most) = (None, None);
    for pair in arguments.chunks(2) {
        let [name, value] = pair else { return None };
        let value = value.to_str()?;
        match name.to_str()? {
            "--store" => only = Some(value.to_owned()),
            "--max-stores" => most = Some(value.parse().ok()?),
            _ => return None,
        }
    }
    Some((only, most))
}

/// Writes the program, unless it is there already.
fn make(exe: &Path, out: &Path, name: &str) -> Result<(), String> {
    let of = |path: &Path, e: std::io::Error| format!("{}: {e}", path.display());
    let bytes = std::fs::read(exe).map_err(|e| of(exe, e))?;
    let hash = blake3::hash(&bytes);
    if hash.to_hex().as_str() != title::BUILD {
        return Err(format!("{} is not the build of the game this is for (its BLAKE3 is {hash}, not {})", exe.display(), title::BUILD));
    }
    let fmp = std::env::var_os("TEQUILA_FMP_PAIR").is_some();
    let made = program::make_with_mod_tls(&bytes, *hash.as_bytes(), name, &program::windows_has, fmp)?;
    println!("asks Windows for {} functions, us for {}", made.from_windows, made.from_us);
    if std::fs::read(out).is_ok_and(|there| there == made.bytes) {
        println!("{} is up to date", out.display());
        return Ok(());
    }
    // (Whole or not at all.)
    let new = out.with_extension("new");
    std::fs::write(&new, &made.bytes).map_err(|e| of(&new, e))?;
    std::fs::rename(&new, out).map_err(|e| of(out, e))?;
    println!("wrote {} ({} bytes)", out.display(), made.bytes.len());
    Ok(())
}
