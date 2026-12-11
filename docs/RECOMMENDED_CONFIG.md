# Recommended Configuration for Tequila (`v0.1.0`)

These settings were A/B benchmarked on **RTX 4080 SUPER 16 GB + Intel Core i5-14600KF (6P+8E) + 32 GB RAM (3440×1440 HDR10 VRR)** to maximize **1% lows** and frametime stability while keeping full texture quality, Ray Tracing, Ray Reconstruction, and HDR intact.

---

## 1. Recommended User Environment Variables (`LARP_*`)

All standard `LARP_*` variables remain 100% compatible.

| Variable | Recommended Value | Purpose |
|---|---|---|
| `LARP_KEEP_GRAPHICS_PIPELINES` | `base` | Preloads base + sync-critical graphics PSOs in RAM (~15 GB WS on 32 GB RAM) for 0 in-game pipeline stalls |
| `LARP_KEEP_MIN_FREE_MB` | `2560` | Safety floor of free physical RAM before stopping PSO retention |
| `LARP_PIPELINE_BANNER` | `startup` | Shows the "Compiling pipelines" bar at startup only; hides it during gameplay |
| `LARP_IN_WORLD_PIPELINE_WORKERS` | `4` | Caps in-world background compile workers (runs on E-cores automatically) |
| `LARP_KEPT_MIPS_MB` | `2048` | Raises GPU VRAM mip cache from 512 MiB → 2048 MiB (ideal for 16 GB+ GPUs) |
| `LARP_RR_FRESH_FRAMES` | `30` | Grace frames for Ray Reconstruction G-buffer freshness |
| `LARP_RR_FALLBACK_DISPATCHES` | `4` | Consecutive 3D dispatches without G-buffer before falling back to DLSS SR (prevents 1-frame fade hitches) |
| `LARP_ARENA_KEEP` | `512` | Reduces staging arena churn |
| `LARP_DRIVER_CACHE_TRIM` | `0` | Prevents driver cache eviction stalls |
| `LARP_RESIDENCY_ALIAS_POOL` | `1` | Eliminates GPU VRAM residency collapse |
| `LARP_HITCH_MS` | `80` | Logs exact microsecond breakdown only if a frame takes ≥ 80 ms (`0` to disable) |
| `LARP_PROMPTS` | `xbox` | Optional: force Xbox button prompts |

*(Note: `LARP_BG_ECORES=1`, `LARP_RR_KEEP_SR=1`, and `LARP_THIN_PRIORITY=above` are enabled **automatically** by Tequila on eligible hardware.)*

---

## 2. Recommended `settings.ini` (CPU-Bound 1% Low Profile)

- **Native 2× DLSS Frame Generation (RTX 40 Series):** Disable third-party MFG Unlocker hooks when using `2x` (`useMfgUnlocker = false`).
- **`async_compute_enabled = off`:** On fast GPUs that are CPU-bound, disabling title async compute eliminates cross-queue D3D12 synchronization overhead and cuts worst-case frame-to-frame jitter significantly.
- **`frame_rate = 40` / `desired_fps = 40`:** Pairs smoothly with 2× FG (~80 FPS inside VRR) and avoids 60-cap CPU pacing stalls.

```ini
[picture]
upscaler = dlss
upscaler_mode = quality
upscaler_sharpening = 0.4
frame_generation = 2x
frame_generator = dlss
frame_rate = 40
reflex = boost
ray_reconstruction = on
texture_detail = full
hdr = on

[untested]
desired_fps = 40
async_compute_enabled = off
texture_streaming_quality = ultra
max_tex_upgrades_per_frame = 5
ped_max_texture_quality = ultra
ped_prop_max_texture_quality = ultra
vehicle_max_texture_quality = ultra
weapon_max_texture_quality = ultra
decal_quality = ultra
pom_quality = ultra
tex_lod_scale_hd = 1
directional_shadow_quality = high
local_shadow_quality = high
rt_dynamic_shadows = on
shadow_long_shadows = off
shadow_particle_shadows = off
world_height_shadow_quality = 2
```

## 3. Windows Power Plan
Set Windows Power Plan to **High Performance** (`powercfg /setactive 8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c`) for tighter `p95` and `prep` consistency on desktop CPUs.
