//! Only Native play uses this. The launcher has already installed its proxy. Leave adapter
//! selection, shader translation and both kinds of pipeline preparation on the actual GPU.
use anyhow::{Context, Result, ensure};
use std::path::Path;
use std::process::Command;

const FLAG: &str = "TEQUILA_NATIVE_OPTI_NGX";

pub(super) fn configure(run: &mut Command, dir: &Path, settings: Option<&str>) -> Result<()> {
    run.env_remove(FLAG).env_remove("TEQUILA_NATIVE_AMD_NR");
    let Some(settings) = settings else { return Ok(()) };
    let marker = dir.join("OptiScaler/.tequila-optiscaler-xefg.txt");
    let text = std::fs::read_to_string(&marker).with_context(|| format!("reading {}", marker.display()))?;
    let mut lines = text.lines().map(str::trim);
    ensure!(
        lines.next() == Some("# TEQUILA-OPTISCALER-XEFG v1")
            && lines.clone().any(|s| s == "dxgi.dll")
            && lines.any(|s| s == "OptiScaler.ini")
            && dir.join("dxgi.dll").is_file(),
        "OptiScaler XeFG is not managed here. Repair it in the launcher."
    );
    let ini = dir.join("OptiScaler.ini");
    let before = std::fs::read(&ini).with_context(|| format!("reading {}", ini.display()))?;
    let choice = std::env::var("LARP_UPSCALER").ok();
    let providers = Providers::selected(dir, settings, choice.as_deref());
    let after = native_input(&before, providers)?;
    println!("native         OptiScaler backends: SR={}, RR={}", providers.sr.unwrap_or("launcher"), if providers.otter { "OtterRR" } else { "launcher" });
    if after != before {
        super::put(&ini, &after).with_context(|| format!("setting the native DLSS-G input in {}", ini.display()))?;
    }
    // Keep the engine's backend selection. Auto tries Streamline for DLSS-G
    // and uses the direct NGX presenter if that route is unavailable.
    run.env(FLAG, "1");
    println!("native         OptiScaler NGX: SR / RR / native DLSS-G -> dlssg-to-xefg (nvngxfg); DXGI spoofing off");
    Ok(())
}

// NR selection is independent of SR, RR and the game's DLSS-G input.
// Leave the ASI loaded even when its internal neural pass is switched off.
pub(super) fn select_nr(run: &mut Command, dir: &Path, vendor: Option<u32>) {
    let plugin = vendor == Some(0x1002) && dir.join("OptiScaler/plugins/dlssnr-amd.asi").is_file();
    run.env_remove("TEQUILA_NATIVE_AMD_NR");
    if plugin {
        run.env("TEQUILA_NATIVE_AMD_NR", "1");
        // Opt in for this game process only. The renderer checks the live layer
        // placement and the actual Streamline FG request before each wait.
        // A debug override (including 0) still has precedence.
        const SYNC: &str = "TEQUILA_NR_PRESENT_SYNC";
        let managed = run.get_envs().any(|(key, value)| key == FLAG && value == Some("1".as_ref()));
        if managed && std::env::var_os(SYNC).is_none() && !run.get_envs().any(|(key, _)| key == SYNC) {
            run.env(SYNC, "1");
            println!("native         NR sync: automatic for Present layers with Streamline frame generation");
        }
    }
    println!("native         NR backend: {} (adapter vendor {vendor:x?})", if plugin { "DLSSNR-AMD" } else { "game" });
}

// Observe only the current launch. No polling, changes to the ASI or its
// configuration, retries, or decisions about which backend the plugin uses.
pub(super) struct NrLog {
    path: std::path::PathBuf,
    previous: Vec<u8>,
}

fn log_tail(path: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    const MAX: u64 = 512 * 1024;
    if !path.symlink_metadata()?.is_file() { return Ok(Vec::new()); }
    let mut file = std::fs::File::open(path)?;
    let end = file.metadata()?.len();
    file.seek(SeekFrom::Start(end.saturating_sub(MAX)))?;
    let mut bytes = Vec::new();
    file.take(MAX).read_to_end(&mut bytes)?;
    Ok(bytes)
}

impl NrLog {
    pub(super) fn failed(&self) -> bool {
        let Ok(log) = log_tail(&self.path) else { return false };
        let fresh = log.strip_prefix(self.previous.as_slice()).unwrap_or(&log);
        let text = String::from_utf8_lossy(fresh);
        let Some((_, session)) = text.rsplit_once("[nr] dlssnr-amd.asi ") else { return false };
        if !session.lines().next().is_some_and(|s| s.contains(" loaded by "))
            || !session.contains("[d3d12] D3D12 passthrough on")
            || session.contains("Direct compute-state hooks active")
            || session.contains("[d3d12] network ACTIVE") {
            return false;
        }
        session.lines().any(|s| s.contains("direct state hook failed on ") && s.contains("(MH_ERROR_MEMORY_ALLOC)"))
    }
}

// The ASI and OptiScaler normally truncate their logs on the next start.
// Keep one bounded tail of each. Logging must never prevent play.
pub(super) fn keep_previous_logs(run: &Command, dir: &Path, logs: &Path) -> Option<NrLog> {
    if !run.get_envs().any(|(key, value)| key == "TEQUILA_NATIVE_AMD_NR" && value == Some("1".as_ref())) {
        return None;
    }
    let mut nr = None;
    for (from, to) in [("dlssnr-amd.log", "tequila-native-nr-previous.log"), ("OptiScaler.log", "tequila-native-opti-previous.log")] {
        let path = dir.join(from);
        let previous = match log_tail(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => {
                eprintln!("native         could not read previous {from}: {e}");
                continue;
            }
        };
        if !previous.is_empty()
            && let Err(why) = std::fs::create_dir_all(logs).and_then(|_| super::put(&logs.join(to), &previous)) {
            eprintln!("native         could not preserve previous {from}: {why}");
        }
        if from == "dlssnr-amd.log" {
            nr = Some(NrLog { path, previous });
        }
    }
    nr
}

#[derive(Clone, Copy, Default)]
struct Providers {
    sr: Option<&'static str>,
    otter: bool,
}

impl Providers {
    // The engine switches between SuperSampling and RayReconstruction per frame.
    // Keep both providers ready, including when the player toggles RR in the game.
    fn selected(dir: &Path, settings: &str, env_choice: Option<&str>) -> Self {
        let plugins = dir.join("OptiScaler/plugins");
        let otter = plugins.join("OtterRR.asi").is_file();
        let file_choice = settings.trim_start_matches('\u{feff}').lines().rev().find_map(|line| {
            let (key, value) = line.split([';', '#']).next()?.split_once('=')?;
            matches!(key.trim().to_ascii_lowercase().as_str(), "upscaler" | "dittosr").then(|| value.trim())
        });
        let choice = env_choice.map(str::trim).filter(|s| !s.is_empty()).or(file_choice).unwrap_or("default");
        let model = "nvngx_dlss.dll";
        let installed = || dir.join("opensr-amd").join(model).is_file() || dir.join(model).is_file()
            || dir.parent().is_some_and(|p| p.join("dlss").join(model).is_file())
            || std::env::var_os("LARP_DLSS_PATH").is_some_and(|path| Path::new(&path).join(model).is_file());
        // OptiScaler also intercepts FidelityFX inputs. Select its FFX output
        // independently of OpenSR, or the launcher's XeSS fallback replaces FSR.
        let sr = match choice.to_ascii_lowercase().as_str() {
            "fsr" => Some("ffx"),
            n if n.parse::<f64>().is_ok_and(|n| (n - 2.0).abs() < 1e-4) => Some("ffx"),
            "xess" | "3" => Some("xess"),
            "dlss" | "1" | "default" | "auto" | "" if plugins.join("opensr-amd.asi").is_file() && installed() => Some("OpenSR"),
            _ => None,
        };
        Self { sr, otter }
    }
}

/// Reapply named providers and native FG after the launcher's per-Play merge.
/// Keep all other bytes including paths in the player's Windows code page and menu settings.
fn native_input(bytes: &[u8], providers: Providers) -> Result<Vec<u8>> {
    let text: String = bytes.iter().copied().map(char::from).collect();
    let mut result = String::with_capacity(text.len());
    let mut section = String::new();
    let mut found = [false; 4];
    for line in text.split_inclusive('\n') {
        let plain = line.trim_start_matches("\u{ef}\u{bb}\u{bf}").trim();
        if let Some(name) = plain.strip_prefix('[').and_then(|s| s.split_once(']')) {
            section = name.0.trim().to_ascii_lowercase();
        }
        let mut replace = None;
        if let Some((key, value)) = plain.split_once('=') {
            match (section.as_str(), key.trim().to_ascii_lowercase().as_str()) {
                ("upscalers", "dx12upscaler") => replace = providers.sr,
                ("upscalers", "rrupscaler") if providers.otter => replace = Some("OtterRR"),
                ("framegen", "fginput") => {
                    replace = Some("nvngxfg");
                    found[0] = true;
                }
                ("framegen", "fgoutput") => {
                    replace = Some("auto");
                    found[1] = true;
                }
                ("framegen", "fgnvngxreplacement") => found[2] = value.trim().eq_ignore_ascii_case("dlssg-to-xefg"),
                ("spoofing", "dxgi") => found[3] = value.trim().eq_ignore_ascii_case("false"),
                _ => {}
            }
        }
        if let Some(value) = replace {
            let start = line.find('=').unwrap() + 1;
            let end = line.trim_end_matches(['\r', '\n']).len();
            result.push_str(&line[..start]);
            result.push_str(value);
            result.push_str(&line[end..]);
        } else {
            result.push_str(line);
        }
    }
    ensure!(found.into_iter().all(|b| b), "Expected the launcher's OptiScaler XeFG settings with Dxgi=false");
    Ok(result.chars().map(|c| c as u8).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fsr_uses_ffx_even_when_opensr_is_absent() {
        let dir = Path::new("no-plugins-in-this-fixture");
        for value in ["fsr", "FSR", "2", "2.0"] {
            let settings = format!("\u{feff}[picture]\r\nupscaler = {value} ; saved\r\n");
            assert_eq!(Providers::selected(dir, &settings, None).sr, Some("ffx"), "{value}");
            assert_eq!(Providers::selected(dir, "upscaler=dlss", Some(value)).sr, Some("ffx"));
        }
        assert_eq!(Providers::selected(dir, "upscaler=fsr", Some("dlss")).sr, None);
        assert_eq!(Providers::selected(dir, "upscaler=fsr\nupscaler=off", None).sr, None);
    }

    #[test]
    fn keeps_other_keybinds_sections_and_bytes() {
        let ini = b"\xef\xbb\xbf[frameGEN]\r\nFGInput = upscaler\r\nFgOutput=dlssg\r\nFGNvngxReplacement=dlssg-to-xefg\r\n[Spoofing]\r\nDxgi=false\r\n[Other]\r\nFGInput=custom\xff\r\n[Menu]\r\nShortcutKey=0x24";
        let actual = native_input(ini, Providers::default()).unwrap();
        assert_eq!(actual, b"\xef\xbb\xbf[frameGEN]\r\nFGInput =nvngxfg\r\nFgOutput=auto\r\nFGNvngxReplacement=dlssg-to-xefg\r\n[Spoofing]\r\nDxgi=false\r\n[Other]\r\nFGInput=custom\xff\r\n[Menu]\r\nShortcutKey=0x24");
        assert_eq!(native_input(&actual, Providers::default()).unwrap(), actual);
        assert!(native_input(b"[FrameGen]\nFGInput=upscaler", Providers::default()).is_err());
        assert!(native_input(b"[FrameGen]\nFGInput=upscaler\nFGOutput=dlssg\nFGNvngxReplacement=dlssg-to-xefg\n[Spoofing]\nDxgi=true", Providers::default()).is_err());
    }
}
