# Tequila (`tequila.exe` & `tequila-launcher.exe`)

**Tequila** is a high-performance Windows D3D12 compatibility layer and custom desktop launcher (community fork of [skuza-oss/vodka](https://github.com/skuza-oss/vodka) `v0.5.4` and `larp`), compiled with **Fat LTO (`x86-64-v3` / AVX2)** and tuned for **stability, smooth pacing, and stutter reduction on mid-to-high-end NVIDIA RTX systems**.

> **Honest Hardware Expectations**  
> Tequila is **not** a low-spec or "potato PC" optimization pack. Several of its core anti-stutter features (such as keeping graphics PSOs resident in RAM via `LARP_KEEP_GRAPHICS_PIPELINES=base`, keeping DLSS SR resident alongside Ray Reconstruction via `LARP_RR_KEEP_SR=1`, and enlarged VRAM mip caching) deliberately trade **higher RAM (32 GB recommended) and VRAM (12–16 GB+ recommended)** for smoother frametimes and fewer cutscene/combat hitches.  
> Direct A/B benchmarks were conducted on an **RTX 4080 SUPER 16 GB + Intel Core i5-14600KF + 32 GB RAM** system; other hardware tiers below are honest technical recommendations based on the layer's measured memory footprint and built-in hardware checks.

> **License & Upstream Attribution (GPL-3.0)**  
> Tequila is licensed under the **GNU General Public License v3.0** ([LICENSE](LICENSE)), derived from [skuza-oss/vodka](https://github.com/skuza-oss/vodka) and the upstream `larp` project. Full source code is provided in this repository in compliance with GPL-3.0.  
> **No game files, copyrighted assets, or proprietary NVIDIA/DLSS/Streamline DLLs are distributed in this repository or its releases.**

---

## System Requirements (Honest Recommendations)

| Component | Minimum (Playable) | Recommended (Full Tequila Experience) | Reference / Ultra (1440p UW / 4K, RT + RR + FG) |
|---|---|---|---|
| **GPU (NVIDIA)** | **RTX 2060 / 3060 (8–10 GB VRAM)** *(Series S profile; 6 GB requires texture detail `-2`)* | **RTX 4070 / 4070 SUPER (12 GB VRAM)** *(auto-enables `LARP_RR_KEEP_SR=1` + native DLSS FG 2×)* | **RTX 4080 / 4080 SUPER / 4090 / 5070 Ti+ (16 GB+ VRAM)** *(enables `LARP_KEPT_MIPS_MB=2048` + Ultra textures)* |
| **CPU** | **6C/12T with AVX2 (`x86-64-v3`)** *(Intel 10th Gen / AMD Ryzen 3600+)* | **Intel 12th–14th Gen Hybrid** *(i5-13600K / 14600K)* or **AMD Ryzen 7 5800X3D / 7700X / 7800X3D** | **i5-14600K / i7-14700K** or **AMD Ryzen 7 7800X3D / 9800X3D / 7950X3D** |
| **RAM** | **16 GB** *(use `LARP_KEEP_GRAPHICS_PIPELINES=0` + System-Managed pagefile)* | **32 GB** *(required for `LARP_KEEP_GRAPHICS_PIPELINES=base` RAM PSO retention)* | **32 GB+** |
| **Storage** | SATA / NVMe SSD | **NVMe SSD** *(DirectStorage streaming + large shader/PSO cache)* | **PCIe 4.0 NVMe SSD** |
| **OS & Driver** | Windows 10/11 64-bit, **NVIDIA >= 572.16** | **Windows 11 64-bit**, **NVIDIA >= 572.16**, HAGS enabled | **Windows 11 64-bit**, **NVIDIA >= 572.16**, HAGS + VRR/G-Sync |

- **AMD CPUs (Ryzen):** Fully supported (`x86-64-v3` AVX2). Dual-CCD Ryzen CPUs (e.g. `7950X3D` / `9950X3D`) automatically offload DirectStorage decompression & in-world pipeline compiles to the secondary CCD while keeping the game on the V-Cache CCD.
- **AMD GPUs (Radeon):** Not officially supported (like upstream VODKA, the shader compiler & DLSS/RR/FG stack target NVIDIA RTX; AMD GPU users should look at LarpCity).

---

## Key Improvements in Tequila `v0.1.0`

### 1. Hybrid CPU & P-Core / E-Core Scheduling (e.g. Intel 12th/13th/14th Gen `6P+8E`)
- **`effective_frame_threads()`**: Uses the actual bound fast-core logical thread count (`12T` on `6P+8E`) instead of total `available_parallelism()` (`20T`), properly activating all `<=12T` protections:
  - Avoids MMCSS `"Games"` real-time priority inversion on 6 P-cores (uses `THREAD_PRIORITY_ABOVE_NORMAL` instead; override via `LARP_MMCSS_RELAY=1`).
  - Caps non-audio title thread priorities at `ABOVE_NORMAL (+1)` while preserving `TIME_CRITICAL` audio (`LARP_TITLE_PRIORITY_MAX`).
  - Uses `sendprep` `parts=2, min_weight=512` to prevent excessive `ExecuteCommandLists` splitting in heavy scenes.
  - Scales `larp-wide-*` shadow refresh workers to `effective_frame_threads() / 4` (`3` on 6 P-cores instead of `5`).
- **Automatic E-Core Offload (`LARP_BG_ECORES=1`, default ON when ≥ 4 E-cores are present)**:
  - Offloads `dstorage` decompression workers (capped to E-core count) and in-world `pipeline::make` workers onto E-cores so background I/O and shader compiles never preempt P-core game/render threads.

### 2. Command-List Translator & Submission Pipeline Stability
- **`larp-list-*` Translator Boost (`LARP_THIN_PRIORITY=above`, `LARP_THIN_CORES=all`)**:
  - Elevates deferred D3D12 command-list translator threads to `THREAD_PRIORITY_ABOVE_NORMAL` and disables Windows 11 EcoQoS execution-speed throttling (`THREAD_POWER_THROTTLING_EXECUTION_SPEED = 0`).
- **Bounded `heapfeed::writers_done()` Spin-Yield**:
  - Transitions from `yield_now()` to `sleep(1 ms)` after 512 iterations to break Windows priority-inversion stalls that caused 90–1,100 ms `preparing` freezes.

### 3. Cutscene, Transition & Pipeline Anti-Stutter
- **Zero-Freeze Ray Reconstruction ↔ DLSS SR Handling**:
  - `LARP_RR_KEEP_SR=1` (auto-ON on ≥ 12 GB VRAM GPUs): keeps the DLSS SR NGX feature resident alongside Ray Reconstruction instead of destroying/recreating it on every fallback.
  - `LARP_RR_FRESH_FRAMES=30` + `LARP_RR_FALLBACK_DISPATCHES=4`: counts consecutive *3D upscaler dispatches* missing a G-buffer rather than letting 2–5 s black-screen cutscene fades (`no_inputs`) trigger a 1-frame `RR → DLSS SR → RR` switch hitch (230–350 ms + GPU flush).
- **RAM Pipeline Preloading & Banner Control**:
  - `LARP_KEEP_GRAPHICS_PIPELINES=base` (with `LARP_KEEP_MIN_FREE_MB=2560` RAM safety guard) keeps base graphics PSOs and sync-critical `graphics_no_depth` PSOs resident in RAM for 0 in-game pipeline stalls.
  - `LARP_PIPELINE_BANNER=startup` shows the progress bar only during initial startup hold and hides it during gameplay.
  - `LARP_IN_WORLD_PIPELINE_WORKERS=<n>` caps in-world background compile workers separately from startup hold.
- **Built-in Microsecond Hitch Profiler (`LARP_HITCH_MS=65` default, `0` disables)**:
  - Emits a single `WARN` line only when a frame exceeds the threshold, breaking down `present_ms`, `dlssfg_ms`, `prep_ms`, `pre_prep_ms`, `gpu_wait_ms`, `thin_wait_ms`, `reflex_ms`, `frame_wait_ms`, `heapfeed_ms`, `pso_wait_ms`, and `other_ms`.

### 4. Visual & Frame-Generation Fixes (Cherry-Picked from upstream `v0.5.5`)
- **Red/Orange Smoke & Explosions Fix (#222)**: Fixes dead-select operand mutation in `narrow_guarded_selects()` (`opt.rs`).
- **DLSS Ray Reconstruction Moiré Fix (PR #242)**: Preserves signed `NoV` and clamps `saturate(abs(NoV))` in `rr/convert.rs`.
- **Clean 2-Frame DLSS-G Re-Arm (#227)**: Splits `dlssg_rearm()` into a clean two-frame `Off → On` transition in `streamline.rs`.

---

## Measured Results (RTX 4080 SUPER 16 GB + i5-14600KF, 3440×1440 HDR10, DLSS Quality + RR + Native 2× FG)

Deterministic 65-second 360° 3D world pan (~6,500 draws/frame):

| Metric | Upstream-based Baseline | **Tequila (`Fat LTO`)** | Delta |
|---|---:|---:|---|
| Median frametime (base / 2× FG) | `26.5 ms` (`37.8 / 76 FPS`) | **`24.4 ms` (`41.0 / 82 FPS`)** | **-2.1 ms (+8.5%)** |
| 95th percentile (`p95`) | `31.1 ms` | **`26.3 ms`** | **-4.8 ms (-15.4%)** |
| 99th percentile (`1% low` base / 2× FG) | `34.7 ms` (`28.8 / 58 FPS`) | **`27.2 ms` (`36.7 / 73.4 FPS`)** | **+27.4% 1% low** |
| Worst 5s block `p99` | `39.0 ms` (`25.6 FPS`) | **`28.9 ms` (`34.6 FPS`)** | **+35.2%** |
| Frame-to-frame jitter (`Δ_med / Δ_p95`) | `2.51 / 9.01 ms` | **`1.17 / 3.64 ms`** | **-53% / -60%** |
| CPU submission `prep` (avg / max) | `8.0 / 9.5 ms` | **`5.7 / 6.2 ms`** | **-29% / -35%** |

---

## Quick Usage

1. Download `tequila-win64.zip` from **Releases** and extract it into a folder (`tequila-launcher.exe`, `tequila.exe`, `shader-replace/`, and docs).
2. Run **`tequila-launcher.exe`**, select your game folder, and install the official runtimes (`D3D12`, `DLSS`, `Streamline`, `SDL3`) from the **Runtimes** tab (or reuse your existing runtime folders).
3. See [docs/RECOMMENDED_CONFIG.md](docs/RECOMMENDED_CONFIG.md) for recommended `settings.ini` and environment variables (`LARP_*`).
4. **First launch note:** Because the red smoke compiler fix (`opt.rs`) updates ~5% of shader permutations (~5,520 PSOs), run `tequila.exe prepare-shaders "<game_dir>" --pipelines --jobs 8` once or allow ~5 min on first launch; >92% of your existing pipeline blob cache is preserved.

---

## Building from Source (Windows x64)

Requirements: Rust toolchain (`x86_64-pc-windows-msvc`), LLVM/Clang (`clang-cl`, `lld-link`), Windows SDK / `xwin`, and `dxc.exe`.

```powershell
$env:TEQUILA_BUILD_ID = "0.1.0-custom"
$env:RUSTFLAGS = "-C target-cpu=x86-64-v3 -C lto=fat -C codegen-units=1"
cargo build --release --locked --bin tequila
```

The compiled executable will be at `target\release\tequila.exe`.
