//! Distro-agnostic Linux GPU detection across NVIDIA, AMD, and Intel.
//! Combines DRM sysfs (`/sys/class/drm`), `nvidia-smi`, and `vulkaninfo --summary`.

use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
};

pub(crate) const VENDOR_NVIDIA: u32 = 0x10de;
pub(crate) const VENDOR_AMD: u32 = 0x1002;
pub(crate) const VENDOR_INTEL: u32 = 0x8086;

#[derive(Clone, Debug)]
pub(crate) struct LinuxGpu {
    pub vendor_id: u32,
    pub name: String,
    pub vram_bytes: u64,
    pub driver_raw: Option<String>,
    pub nvidia_driver: Option<(u32, u32)>,
    pub rebar: Option<bool>,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct LinuxGpuSummary {
    pub primary: Option<LinuxGpu>,
    pub adapters: usize,
}

fn read_hex_u32(path: &Path) -> Option<u32> {
    let text = fs::read_to_string(path).ok()?;
    let trimmed = text.trim().trim_start_matches("0x").trim_start_matches("0X");
    u32::from_str_radix(trimmed, 16).ok()
}

fn read_u64(path: &Path) -> Option<u64> {
    fs::read_to_string(path).ok()?.trim().parse::<u64>().ok()
}

fn run_quiet(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Parses `"620.85.02"` or `"572.16"` into `(major, minor)`.
pub(crate) fn parse_nvidia_driver(raw: &str) -> Option<(u32, u32)> {
    let mut parts = raw.trim().split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next()?.parse::<u32>().ok()?;
    Some((major, minor))
}

#[derive(Debug, PartialEq, Eq)]
struct NvidiaSmiRow {
    name: String,
    vram_mib: u64,
    driver_raw: String,
}

fn parse_nvidia_smi_csv(text: &str) -> Vec<NvidiaSmiRow> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.split(',').map(str::trim);
            let name = parts.next()?.to_owned();
            let vram_mib = parts.next()?.parse::<u64>().ok()?;
            let driver_raw = parts.next()?.to_owned();
            (!name.is_empty()).then_some(NvidiaSmiRow { name, vram_mib, driver_raw })
        })
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
struct VulkanDevice {
    vendor_id: u32,
    name: String,
    driver_info: Option<String>,
    is_software: bool,
}

fn parse_vulkaninfo_summary(text: &str) -> Vec<VulkanDevice> {
    let mut devices = Vec::new();
    let mut current: Option<VulkanDevice> = None;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("GPU") && trimmed.ends_with(':') {
            if let Some(dev) = current.take()
                && !dev.name.is_empty()
            {
                devices.push(dev);
            }
            current = Some(VulkanDevice {
                vendor_id: 0,
                name: String::new(),
                driver_info: None,
                is_software: false,
            });
            continue;
        }
        let Some(dev) = current.as_mut() else { continue };
        let Some((key, val)) = trimmed.split_once('=') else { continue };
        let key = key.trim();
        let val = val.trim();
        match key {
            "vendorID" => {
                if let Some(hex) = val.strip_prefix("0x").or_else(|| val.strip_prefix("0X"))
                    && let Ok(id) = u32::from_str_radix(hex, 16)
                {
                    dev.vendor_id = id;
                }
            }
            "deviceType" => {
                dev.is_software = val.contains("CPU") || val.contains("VIRTUAL");
            }
            "deviceName" => {
                dev.name = val.to_owned();
            }
            "driverInfo" if !val.is_empty() => {
                dev.driver_info = Some(val.to_owned());
            }
            _ => {}
        }
    }
    if let Some(dev) = current
        && !dev.name.is_empty()
    {
        devices.push(dev);
    }
    devices
}

fn vendor_fallback_name(vendor_id: u32) -> &'static str {
    match vendor_id {
        VENDOR_NVIDIA => "NVIDIA GPU",
        VENDOR_AMD => "AMD Radeon GPU",
        VENDOR_INTEL => "Intel GPU",
        _ => "GPU",
    }
}

/// Enumerates hardware GPUs on Linux and returns the preferred high-performance adapter.
pub(crate) fn detect_gpus() -> LinuxGpuSummary {
    let nvidia_rows = run_quiet(
        "nvidia-smi",
        &["--query-gpu=name,memory.total,driver_version", "--format=csv,noheader,nounits"],
    )
    .map(|out| parse_nvidia_smi_csv(&out))
    .unwrap_or_default();

    let mut vulkan_devices: Option<Vec<VulkanDevice>> = None;

    let mut gpus: Vec<LinuxGpu> = Vec::new();
    let mut nvidia_idx = 0usize;

    if let Ok(entries) = fs::read_dir("/sys/class/drm") {
        let mut cards: Vec<_> = entries
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_str()
                    .and_then(|n| n.strip_prefix("card"))
                    .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
            })
            .collect();
        cards.sort_by_key(|e| e.file_name());

        for card in cards {
            let dev = card.path().join("device");
            let Some(vendor_id) = read_hex_u32(&dev.join("vendor")) else {
                continue;
            };
            if !matches!(vendor_id, VENDOR_NVIDIA | VENDOR_AMD | VENDOR_INTEL) {
                continue;
            }
            if vendor_id == VENDOR_NVIDIA
                && let Some(row) = nvidia_rows.get(nvidia_idx)
            {
                nvidia_idx += 1;
                let nvidia_driver = parse_nvidia_driver(&row.driver_raw);
                gpus.push(LinuxGpu {
                    vendor_id,
                    name: row.name.clone(),
                    vram_bytes: row.vram_mib.saturating_mul(1 << 20),
                    driver_raw: Some(row.driver_raw.clone()),
                    nvidia_driver,
                    rebar: None,
                });
                continue;
            }

            let vram_bytes = read_u64(&dev.join("mem_info_vram_total")).unwrap_or(0);
            let vis_vram = read_u64(&dev.join("mem_info_vis_vram_total"));
            let rebar = match (vis_vram, vram_bytes) {
                (Some(vis), total) if total > 0 => Some(vis > (256 << 20) && vis + (1 << 30) >= total),
                _ => None,
            };

            let vk_list = vulkan_devices.get_or_insert_with(|| {
                run_quiet("vulkaninfo", &["--summary"])
                    .map(|out| parse_vulkaninfo_summary(&out))
                    .unwrap_or_default()
            });
            let vk = vk_list
                .iter()
                .find(|d| !d.is_software && d.vendor_id == vendor_id);
            let name = vk
                .map(|d| d.name.clone())
                .unwrap_or_else(|| vendor_fallback_name(vendor_id).to_owned());
            let driver_raw = vk.and_then(|d| d.driver_info.clone());

            gpus.push(LinuxGpu {
                vendor_id,
                name,
                vram_bytes,
                driver_raw,
                nvidia_driver: None,
                rebar,
            });
        }
    }

    // Fallback if `/sys/class/drm` did not expose the NVIDIA card (e.g., container/headless).
    if gpus.is_empty() {
        for row in nvidia_rows {
            let nvidia_driver = parse_nvidia_driver(&row.driver_raw);
            gpus.push(LinuxGpu {
                vendor_id: VENDOR_NVIDIA,
                name: row.name,
                vram_bytes: row.vram_mib.saturating_mul(1 << 20),
                driver_raw: Some(row.driver_raw),
                nvidia_driver,
                rebar: None,
            });
        }
    }

    let adapters = gpus.len();
    // Prefer discrete / highest-VRAM hardware GPU (matching DXGI high-performance order).
    let primary = gpus.into_iter().max_by_key(|g| {
        let vendor_rank = match g.vendor_id {
            VENDOR_NVIDIA => 3u8,
            VENDOR_AMD => 2,
            VENDOR_INTEL => 1,
            _ => 0,
        };
        (g.vram_bytes, vendor_rank)
    });

    LinuxGpuSummary { primary, adapters }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nvidia_smi_csv_and_driver() {
        let out = "NVIDIA GeForce RTX 5080, 16303, 620.85.02\n";
        let rows = parse_nvidia_smi_csv(out);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].name, "NVIDIA GeForce RTX 5080");
        assert_eq!(rows[0].vram_mib, 16303);
        assert_eq!(parse_nvidia_driver(&rows[0].driver_raw), Some((620, 85)));
    }

    #[test]
    fn parses_vulkaninfo_summary_and_ignores_software() {
        let sample = "\
Devices:
========
GPU0:
        apiVersion         = 1.4.305
        vendorID           = 0x1002
        deviceID           = 0x744c
        deviceType         = PHYSICAL_DEVICE_TYPE_DISCRETE_GPU
        deviceName         = AMD Radeon RX 7900 XTX (RADV NAVI31)
        driverInfo         = Mesa 25.0.1
GPU1:
        vendorID           = 0x10005
        deviceType         = PHYSICAL_DEVICE_TYPE_CPU
        deviceName         = llvmpipe (LLVM 19.1.7, 256 bits)
";
        let devs = parse_vulkaninfo_summary(sample);
        assert_eq!(devs.len(), 2);
        assert_eq!(devs[0].vendor_id, VENDOR_AMD);
        assert!(!devs[0].is_software);
        assert_eq!(devs[0].driver_info.as_deref(), Some("Mesa 25.0.1"));
        assert!(devs[1].is_software);
    }
}
