//! The programs of VIPT (`shaders/vipt`, `src/render/vipt`), made from their sources by Microsoft's compiler while the crate is built: nothing that
//! is made from them lies in the repository.
//!
//! `dxc.exe` is looked for as Tequila's other build script does (`larp-pack`): what `DXC` names, else the newest of the Windows SDK, which whoever
//! builds with MSVC has, else the first on the `PATH`. One that does not sign what it makes is passed over. Without any the crate is built all the
//! same, with a warning: F1 then says that this build has no path tracing.
//!
//! Every program is made once per picture size before DLSS makes it larger (`SIZES` in `src/render/vipt/world.rs`).
//! What was made stays in `OUT_DIR` for as long as the sources, the options and the compiler are the same: the crate's build script runs for other
//! reasons too, and this is its longest part.
use std::collections::hash_map::DefaultHasher;
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

#[path = "../../../crates/larp-pack/dxc_path.rs"]
#[allow(dead_code, reason = "larp-pack's own build uses all of it")]
mod dxc_path;

const FOLDER: &str = "shaders/vipt";
/// The options of every program. (Warnings do not stop it: another compiler may have new ones.)
const OPTIONS: [&str; 6] = ["-T", "cs_6_6", "-O3", "-Ges", "-HV", "2021"];
/// The sizes: a word for people, and what is defined for it.
const SIZES: [(&str, Option<&str>); 4] = [
    ("standard", None),
    ("wide", Some("-DWIDE")),
    ("large", Some("-DLARGE")),
    ("uhd", Some("-DUHD")),
];
/// For the longest of them, two hundred kilobytes and more, which follow a ray from place to place: each kind of ray is walked along in one place of
/// the program, not wherever one is asked for ("How the rays go", `trace.hlsl`). The card fetches so much less of them that such a
/// way takes a third less time.
/// (Measured, on an RTX 4080. The short ones are as fast or a little faster as they are.)
const ONE_WALK: &str = "-DONE_WALK";
/// The rays as VIPT 0.4.2 has them, to compare: `LARP_VIPT_RAYS=0` when the crate is built. They find the same.
const RAYS_BEFORE: &str = "-DRAYS_BEFORE";
fn rays() -> Option<&'static str> {
    std::env::var("LARP_VIPT_RAYS").is_ok_and(|v| v == "0").then_some(RAYS_BEFORE)
}
/// File, entry, name, what is defined.
const PROGRAMS: &[(&str, &str, &str, &[&str])] = &[
    // Ours alone: the light cache, the paths, what is kept of them, the haze, the sun.
    ("trace", "forget", "forget", &[]),
    ("trace", "settings", "settings", &[]),
    ("trace", "ready", "ready", &[]),
    ("trace", "grid", "grid", &[]),
    ("trace", "sunTrace", "sunTrace", &[]),
    ("trace", "sunCompose", "sunCompose", &[]),
    ("path", "farKeep", "farKeep", &[]),
    ("path", "farAge", "farAge", &[]),
    ("path", "farAdd", "farAdd", &[]),
    ("path", "cellsFind", "cellsFind", &[]),
    ("path", "skin", "skin", &[]),
    ("path", "fog", "fog", &[ONE_WALK]),
    ("stages", "tally", "tally", &[]),
    ("stages", "tallyMore", "tallyMore", &[]),
    ("stages", "tallyNone", "tallyNone", &[]),
    ("stages", "cellsAim", "cellsAim", &[]),
    ("stages", "cellsSettle", "cellsSettle", &[]),
    ("stages", "hints", "hints", &[]),
    ("stages", "aim", "aim", &[]),
    ("stages", "shoot", "shoot", &["-DSHOOT"]),
    ("stages", "shoot", "shootPic", &["-DSHOOT", "-DNO_CELL", ONE_WALK]),
    ("stages", "shade", "shade", &["-DLIGHT_ONES"]),
    ("stages", "shadeHeavy", "shadeHeavy", &["-DHEAVY", ONE_WALK]),
    ("stages", "leafSun", "leafSun", &[]),
    ("stages", "goOn", "goOn", &["-DGOING", ONE_WALK]),
    ("stages", "settle", "settle", &[]),
    ("stages", "choose", "choose", &[]),
    ("stages", "look", "look", &[]),
    ("stages", "mix", "mix", &[]),
    ("stages", "evenFind", "evenFind", &[]),
    ("stages", "even", "even", &[]),
    ("glass", "glassFind", "glassFind", &[]),
    ("glass", "glassTally", "glassTally", &[]),
    ("glass", "glassTrace", "glassTrace", &[ONE_WALK]),
    ("glass", "glassMix", "glassMix", &[]),
    ("glass", "waterFind", "waterFind", &["-DWATER"]),
    ("glass", "waterTally", "waterTally", &["-DWATER"]),
    ("glass", "waterTrace", "waterTrace", &["-DWATER", ONE_WALK]),
    ("glass", "waterMix", "waterMix", &["-DWATER"]),
    ("drawn", "lampsDrawn", "lampsDrawn", &[]),
    ("guides", "main", "guides", &[]),
    ("guides_fused", "main", "guidesFused", &[]),
    // On what the engine's own programs are given: before them, what they know is taken over.
    ("scene", "records", "records", &[]),
    ("sun", "sunRecords", "sunRecords", &[]),
    ("sun", "sunInputs", "sunInputs", &[]),
    ("night", "nightInputs", "nightInputs", &[]),
    ("materials", "materials", "materials", &[]),
    ("materials", "series", "series", &[]),
    ("lamps", "lampsBegin", "lampsBegin", &[]),
    ("lamps", "lampsMask", "lampsMask", &[]),
    ("lamps", "lampsCopy", "lampsCopy", &[]),
    ("lamps", "sky", "sky", &[]),
    ("lamps", "skyFine", "skyFine", &[]),
    ("lamps", "clouds", "clouds", &[]),
    ("gather", "begin", "begin", &[]),
    ("gather", "gbufferFull", "gbufferFullA", &[]),
    ("gather", "gbufferFull", "gbufferFullB", &["-DGATHER_B"]),
    ("gather", "paint", "paintA", &["-DPAINT"]),
    ("gather", "paint", "paintB", &["-DPAINT", "-DGATHER_B"]),
    ("matter", "matter", "matter", &[]),
    ("pane", "glassInputs", "glassInputs", &[]),
    ("pane", "waterBegin", "waterBegin", &["-DWATER"]),
    ("pane", "waterInputs", "waterInputs", &["-DWATER"]),
    // Behind them, ours goes where the engine's final shading reads it.
    ("instead", "lampsSame", "lampsSame", &["-DSAME"]),
    ("instead", "putLight", "putLight", &["-DLIGHT"]),
    ("instead", "putWaves", "putWaves", &["-DWAVES"]),
    ("instead", "putGleam", "putGleam", &["-DGLEAM", "-DTABLES"]),
    ("instead", "putGleam", "putGleamRaw", &["-DGLEAM", "-DGIVEN"]),
    ("instead", "putGleam", "putGleamB", &["-DGLEAM", "-DBLUR"]),
    ("instead", "wideCone", "wideCone", &["-DCONE"]),
    ("instead", "noProbes", "noProbes", &["-DPROBES"]),
    ("instead", "noTiles", "noTiles", &["-DTILES"]),
    ("instead", "lampsNone", "lampsNone", &["-DLAMPS", "-DTABLES"]),
    ("instead", "lampsKnown", "lampsKnown", &["-DLAMPS", "-DTABLES"]),
    ("instead", "lampsTaken", "lampsTaken", &["-DLAMPS", "-DTABLES"]),
    ("instead", "fogLight", "fogLight", &["-DFOG"]),
    ("instead", "farLamps", "farLamps", &["-DFAR"]),
    ("pane", "glassPut", "glassPut", &["-DPUT"]),
    ("pane", "waterPut", "waterPut", &["-DPUT", "-DWATER"]),
    ("pane", "waterPut", "waterPutRaw", &["-DPUT", "-DWATER", "-DRAW"]),
];

/// The compiler to use. None: there is none that Direct3D takes programs of.
fn compiler(out: &Path) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let endings = cfg!(windows).then(|| std::env::var("PATHEXT").unwrap_or_default());
    let on_path = |name: &OsStr| dxc_path::on_path(name, &path, endings.as_deref(), Path::is_file);
    if let Some(named) = std::env::var_os("DXC").filter(|v| !v.is_empty()) {
        let file = if dxc_path::is_bare(&named) { on_path(&named) } else { Some(named.clone().into()).filter(|p: &PathBuf| p.is_file()) };
        // (No reason to stop: this library could be built with such a `DXC` before it had these programs.)
        let of_use = file.ok_or_else(|| format!("{} is not there", named.display())).and_then(|file| signs(&file, out).map(|()| file));
        return of_use.inspect_err(|why| println!("cargo:warning=VIPT's programs are not made with the compiler DXC names: {why}")).ok();
    }
    // (The newest of the kits: their folders are named by version, all as long.)
    let of_the_kits = || {
        let kits = PathBuf::from(std::env::var_os("ProgramFiles(x86)")?).join(r"Windows Kits\10\bin");
        std::fs::read_dir(kits).ok()?.flatten().map(|kit| kit.path().join(r"x64\dxc.exe")).filter(|p| p.is_file()).max()
    };
    of_the_kits().into_iter().chain(on_path("dxc".as_ref())).find(|dxc| {
        signs(dxc, out).inspect_err(|why| println!("cargo:warning=VIPT's programs are not made with this compiler: {why}")).is_ok()
    })
}

/// Whether Direct3D would take what this compiler makes. Behind the four letters stands a digest that only one with its `dxil` library beside it writes.
fn signs(dxc: &Path, out: &Path) -> Result<(), String> {
    let (from, to) = (out.join("signs.hlsl"), out.join("signs.dxil"));
    std::fs::write(&from, "[numthreads(1, 1, 1)] void main() {}\n").map_err(|e| format!("{}: {e}", from.display()))?;
    _ = std::fs::remove_file(&to);
    let said = Command::new(dxc).args(OPTIONS).args(["-E", "main", "-Fo"]).arg(&to).arg(&from).output().map_err(|e| format!("{}: {e}", dxc.display()))?;
    let made = std::fs::read(&to).unwrap_or_default();
    if !said.status.success() || made.len() < 32 || &made[..4] != b"DXBC" {
        return Err(format!("{} does not make a program of shader model 6.6", dxc.display()));
    }
    if made[4..20] == [0; 16] {
        return Err(format!("{} has no dxil library beside it to sign with", dxc.display()));
    }
    Ok(())
}

/// The sources, by their names.
fn sources() -> Vec<(String, Vec<u8>)> {
    let folder = std::fs::read_dir(FOLDER).unwrap_or_else(|e| panic!("{FOLDER}: {e}"));
    let files = folder.map(|f| f.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "hlsl" || e == "hlsli"));
    let mut all: Vec<_> = files.map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read(&p).unwrap())).collect();
    all.sort();
    all
}

/// What everything that is made depends on, in one number.
fn stamp(dxc: &Path, sources: &[(String, Vec<u8>)]) -> String {
    let mut sum = DefaultHasher::new();
    (sources, PROGRAMS, OPTIONS, SIZES, rays(), dxc).hash(&mut sum);
    let of = std::fs::metadata(dxc).unwrap();
    (of.len(), of.modified().ok()).hash(&mut sum);
    format!("{:016x}", sum.finish())
}

fn compile(dxc: &Path, out: &Path, (file, entry, name, defined): (&str, &str, &str, &[&str]), (size, define): (&str, Option<&str>)) -> Result<(), String> {
    let to = out.join(size).join(format!("{name}.dxil"));
    let mut call = Command::new(dxc);
    call.args(OPTIONS).args(["-E", entry]).args(defined).args(define).args(rays()).arg("-Fo").arg(&to).arg(Path::new(FOLDER).join(format!("{file}.hlsl")));
    let said = call.output().map_err(|e| format!("{}: {e}", dxc.display()))?;
    if !said.status.success() {
        return Err(format!("{file}.hlsl, {name} ({size}):\n{}", String::from_utf8_lossy(&said.stderr)));
    }
    let made = std::fs::read(&to).map_err(|e| format!("{}: {e}", to.display()))?;
    if made.len() < 32 || &made[..4] != b"DXBC" || made[4..20] == [0; 16] {
        return Err(format!("{name} ({size}) came out of {} unsigned", dxc.display()));
    }
    Ok(())
}

pub fn write() {
    println!("cargo:rerun-if-changed=build_vipt.rs");
    println!("cargo:rerun-if-changed={FOLDER}");
    println!("cargo:rerun-if-env-changed=DXC");
    println!("cargo:rerun-if-env-changed=LARP_VIPT_RAYS");
    let out = PathBuf::from(std::env::var_os("OUT_DIR").unwrap());
    let manifest = out.join("vipt_programs.rs");
    let sources = sources();
    sources.iter().for_each(|(name, _)| println!("cargo:rerun-if-changed={FOLDER}/{name}"));
    let mut table = String::from("pub(super) const PROGRAMS: &[(&str, [&[u8]; super::world::SIZES.len()])] = &[\n");
    if let Some(dxc) = compiler(&out) {
        let folder = out.join("vipt");
        let done = folder.join("stamp.txt");
        let stamp = stamp(&dxc, &sources);
        if std::fs::read_to_string(&done).ok().as_deref() != Some(&stamp) {
            _ = std::fs::remove_file(&done);
            SIZES.iter().for_each(|(size, _)| std::fs::create_dir_all(folder.join(size)).unwrap());
            // (The longest first would be better still; it is a minute either way.)
            let left = Mutex::new(SIZES.iter().flat_map(|size| PROGRAMS.iter().map(move |p| (*p, *size))).collect::<Vec<_>>());
            let wrong = Mutex::new(Vec::new());
            let threads = std::env::var("NUM_JOBS").ok().and_then(|n| n.parse().ok()).unwrap_or(4usize).max(1);
            std::thread::scope(|scope| {
                for _ in 0..threads {
                    scope.spawn(|| {
                        while wrong.lock().unwrap().is_empty() {
                            let Some((program, size)) = left.lock().unwrap().pop() else { return };
                            if let Err(why) = compile(&dxc, &folder, program, size) {
                                wrong.lock().unwrap().push(why);
                            }
                        }
                    });
                }
            });
            if let Some(why) = wrong.into_inner().unwrap().first() {
                panic!("VIPT's programs: {why}");
            }
            std::fs::write(&done, stamp).unwrap();
        }
        for (_, _, name, _) in PROGRAMS {
            let files = SIZES.map(|(size, _)| format!("include_bytes!({:?})", folder.join(size).join(format!("{name}.dxil"))));
            writeln!(table, "({name:?}, [{}]),", files.join(", ")).unwrap();
        }
    } else {
        println!("cargo:warning=no dxc was found that signs (DXC, the Windows SDK, the PATH): this build has no VIPT, and F10 says so");
        // (A file that never is: the next build looks for a compiler again.)
        println!("cargo:rerun-if-changed={}", out.join("no-compiler-yet").display());
    }
    table.push_str("];\n");
    std::fs::write(manifest, table).unwrap();
}
