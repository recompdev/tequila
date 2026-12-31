# Recommended Configuration for Tequila v0.4.0

Tequila v0.4.0 ships with balanced, verified defaults across **8–16 GB+ VRAM GPUs** (NVIDIA, AMD Radeon, Intel Arc) and **6-core to 16-core+ CPUs**. Most users do not need any manual environment variables.

---

## 1. Built-In Engine Defaults (Automatic in Tequila `v0.4.0`)

You do **not** need to set these manually — Tequila enables them automatically (all remain overridable via environment variables):

- **Draw distance (`draw_scale`) at `100%`:** matches the title's intended draw distance out of the box (still configurable in the launcher if you have CPU and VRAM headroom).
- **Pipeline retention (`LARP_KEEP_GRAPHICS_PIPELINES=drawn`):** keeps compiled graphics pipelines in RAM once drawn while releasing unused ones, pausing automatically under 4 GiB free RAM (`LARP_KEEP_MIN_FREE_MB`). Set `=0` on 16 GB RAM PCs if RAM runs short.
- **Automatic CPU worker scaling (`LARP_SUBRENDER_WORKERS=auto`):** uses **8 recording workers** on CPUs with **24+ logical threads** (automatically synchronizing title async compute off safely), or **16+** when Async Compute is off (`async_compute_enabled = off` in `settings.ini` or `LARP_ASYNC_COMPUTE=0` from the launcher), and **5 workers** otherwise. Set `LARP_SUBRENDER_WORKERS=5` to keep 5 workers explicitly.
- **Tequila 0.2 smoothness defaults:** hybrid P/E-core thread policy (`HybridAuto`), spin-then-yield lock handling, tuned thin command-list workers, `LARP_SUBMIT_AHEAD=0` (opt-in), and `LARP_REFLEX_FRAME_LIMIT=0` so Reflex does not fight the frame cap.
- **8–12 GB VRAM & multi-GPU safety:** refusal parking (`LARP_REFUSAL_PARK=1`), `< 10 GiB` alias-pool sharing, bounded single-retry OOM commit give-back, `< 15 GiB` texheap-hole guard, `< 9.5 GiB` Ray Reconstruction deferral under Frame Generation, and vendor-scoped NVIDIA/AMD/Intel paths.
- **Visual & stability guards:** live pre-DLSS `mip_bias` rewriting, DLSS SR/RR transparency masking, FSR FG pre-UI hudless output, automatic DLSS-G pause while F10 is open, visual clamps against broken `[untested]` shadow/VRS/foliage toggles, and crash/WDDM paging-stall watchdogs.
- **Submission & memory fast paths:** `LARP_HEAP_DIRECT`, `LARP_OBJECT_DEDUP`, `LARP_QUAD_VARIANT_WAIT`, `LARP_TEXTURE_AT_CACHE`, `LARP_MIP_HEAP_INDEX`, `LARP_DSTORAGE_PREFETCH`, `LARP_RT_BATCH_COPIES`, and lock-free 64 KiB shadow radix table (`LARP_SHADOW_RADIX`).

*(Experimental barrier/heap flags — `VODKA_SCOPED_BARRIERS`, `LARP_TWIN_FAST`, `LARP_TWIN_OPT`, `LARP_HEAP_RECOVER`, `LARP_FINITE_BLOOM`, `LARP_RT_PARALLEL` — are **off by default** and opt-in only.)*

---

## 2. Optional Environment Variables (`LARP_*`)

| Variable | Recommended / Note | Purpose |
|---|---|---|
| `LARP_KEEP_GRAPHICS_PIPELINES` | `0` on **16 GB RAM** PCs | Disables RAM pipeline retention when system RAM is tight (default `drawn`) |
| `LARP_SUBRENDER_WORKERS` | `5` or `auto` | Override automatic 8/5 recording worker selection |
| `LARP_SHADER_REPLACE` | `0` | Kill switch to disable all replacement shaders for troubleshooting |
| `LARP_ALIAS_TILED` | `1` *(native AMD opt-in)* | Opts native AMD GPUs into the tiled alias pool |
| `LARP_PIPELINE_BANNER` | `startup` | Shows pipeline compilation progress at startup only |
| `LARP_HITCH_MS` | `80` | Logs a detailed breakdown when a frame exceeds 80 ms (`0` to disable) |

---

## 3. Recommended Launcher Options (`tequila-launcher.exe`)

- **Console Profile:** **Series X** (or **Series S** on 6–8 GB VRAM GPUs)
- **PS5 Pro Preset:** safe on all tiers — automatically picks **medium** texture streaming below 14 GiB VRAM and keeps broken `[untested]` shadow/VRS/foliage options off
- **PS5 Pro RT Preset:** the same with the shadows of the sun and of lamps ray traced: a better picture for fewer FPS
- **VRAM Mip Cache:** **`Auto`** on 8–12 GB GPUs, up to **`2048` MB** on 16 GB+ GPUs
- **Subrender Workers:** **`Auto`**
- **Ray Tracing:** **`Hardware`**
- **Async Compute (host D3D12 queue):** **`On`**

---

## 4. Recommended `settings.ini` Highlights

- **Ray-traced sun shadows:** `rt_directional_shadows = high` with `directional_shadow_quality = low`, as in the PS5 Pro RT preset. `low` costs less: the shadow maps do all the work then, so use `directional_shadow_quality = high` with it.
- **Ray-traced lamp shadows:** `rt_local_shadows = high` with `local_shadow_quality = low`, as in the PS5 Pro RT preset. With `rt_local_shadows = low` the shadow maps do all the work: leave `local_shadow_quality` at `high`.
- **Keep `directional_screen_space_shadow_quality = 0`, `vrs_enabled = off`, `tree_tessellation_enabled = off`:** enforced safely by default in v0.4.0 to prevent shadow clipping, coarse 2×2 edges, and tree flicker.
- **Leave `directional_shadow_quality` at `high`:** raising `local_shadow_quality` to `ultra` consumes ~1.8 GB extra static VRAM.
- **Texture streaming:** `medium` on 8–12 GB GPUs, `high` or `ultra` on 16 GB+ GPUs.

---

## 5. Windows Power Plan

Set Windows Power Plan to **High Performance** (`powercfg /setactive 8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c`) for tighter frame-time consistency on desktop CPUs.
