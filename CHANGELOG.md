# Changelog — Tequila

## v0.1.0 (2026-12-11) — Initial Community Optimization Release (based on VODKA v0.5.4)

### Performance & Frametime Regularity
- **Hybrid CPU `<=12T` awareness (`effective_frame_threads()`):** Fixes MMCSS priority inversion, title priority cap (`+1`), `sendprep` splitting (`parts=2, min_weight=512`), and `shadow` worker scaling (`3` on 6P-core pools) on Intel hybrid CPUs (`6P+8E` etc.).
- **Automatic E-Core Offload (`LARP_BG_ECORES=1`):** Moves `dstorage` decompression workers (capped to E-core count) and in-world pipeline compile workers onto E-cores (`12–19` on i5-14600K/KF).
- **Translator Priority & Anti-EcoQoS (`list/thin.rs`):** Boosts `larp-list-*` threads to `THREAD_PRIORITY_ABOVE_NORMAL` and clears Windows 11 EcoQoS throttling.
- **Bounded `heapfeed::writers_done()` Spin-Yield:** Prevents multi-hundred-millisecond `preparing` priority-inversion freezes under Windows scheduling.
- **Zero-Freeze Cutscene Ray Reconstruction (`rr.rs`, `dlss.rs`):**
  - `LARP_RR_KEEP_SR=1` (auto-ON on ≥ 12 GB VRAM) keeps DLSS SR feature resident alongside RR.
  - `LARP_RR_FRESH_FRAMES=30` + `LARP_RR_FALLBACK_DISPATCHES=4` eliminates false 1-frame `RR → DLSS SR → RR` denoiser switches after 2–5+ second black-screen fades.
- **Pipeline Retention & Banner Controls (`pipeline/make.rs`):**
  - `LARP_KEEP_GRAPHICS_PIPELINES=base|all|0` + `LARP_KEEP_MIN_FREE_MB=2560`.
  - `LARP_PIPELINE_BANNER=startup|off|all`.
  - `LARP_IN_WORLD_PIPELINE_WORKERS=<n>`.
- **Zero-Overhead Hitch Profiler (`LARP_HITCH_MS`):** Logs microsecond breakdown for frames exceeding threshold (`65 ms` default) plus DLSS-G ON→OFF pause reasons.

### Cherry-Picked Fixes from Upstream `v0.5.5`
- Fixed red/orange volumetric smoke & explosions at night/indoors (`opt.rs`, #222).
- Fixed bright screen-door moiré in DLSS Ray Reconstruction (`rr/convert.rs`, PR #242).
- Fixed two-frame `Off → On` DLSS-G re-arm (`streamline.rs`, #227).
