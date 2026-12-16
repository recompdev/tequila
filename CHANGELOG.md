# Changelog — Tequila

## v0.3.0 (2026-12-16) — smoother frame times, lower memory, DLSS FG cap fix

Full list of changes: `RELEASE_NOTES_FULL.md` (shipped next to this file in the release notes folder).

### Fixed
- **DLSS Frame Generation capped at 60 fps:** the Reflex frame limit (taken from the flip clock) applied to the *output* rate, so FG ×4 showed 60 fps from 15 rendered fps and ×3 from 20. The limit now stands down while DLSS FG is active, a limit given under FG is re-applied when FG turns off, and Reflex marker-based pacing is not used under FG (`crates/larp-gpu/src/reflex.rs`, `crates/larp-gpu/src/streamline.rs`).
- Foliage derivatives, split-lighting mirrors, water init, shadow atlas, Wave32 and several shader fixes; blue artifacts from pool heaps; RTV/DSV drop guard; dispatch size clamp (65535).

### Changed defaults
- **`LARP_KEEP_GRAPHICS_PIPELINES=drawn`** replaces `all` from v0.3.0-pre: pipelines are kept for the whole run once drawn; the others are released after compiling. `all` and `base` still work and keep extras only while RAM (`LARP_KEEP_MIN_FREE_MB`) and VRAM have room.
- Tiled pool heaps no longer keep a minimum reserve (`9948c3a`).
- Submission fast paths on: `SUBMIT_AHEAD`, `HEAP_DIRECT`, `OBJECT_DIRECT`, `TWIN_SCOPED`, `IA_DEDUP`.
- Idle trims: Card heaps after 12 s, two spare Upload heaps, compaction at 65 % with a 256 MiB cap (512 MiB kept above 10 GiB).
- CPU detile is the default; `SUBRENDER_WORKERS=auto`; quad variant waits are bounded (4 ms).

### Performance and memory (five work waves, W1–W5)
- Submission, streaming, memory, pacing and DirectStorage work; see the full notes for each change.
- `prepare-shaders` about 92–114 s instead of about 612 s, with a shader cache keyed on vendor, device and driver.
- DualSense: 16–32 ms less input lag, 250 Hz polling.
- Launcher: DLSS 5 NR, Reflex 2 Frame Warp, mip bias modes, prepare mode, `LARP_DATA_DIR`, About section with credits; the version shows 0.3.0.

### Measured
One machine: RTX 4080 16 GB, i9-12900K, native 4K, hardware RT, 150 % draw distance, no upscaler, no frame generation. Before = engine sync point `2c8612f`, after = `9948c3a`.
- Drive route: stutters 220 → 109; frame-time jitter 17.21 → 14.66 ms; **worst frame 55 → 98.9 ms (worse)**.
- Gunfight route: median 34.4 → 37.1 fps; 1 % lows 23.5 → 26.5; p95 jitter 13.97 → 5.64 ms; stutters 185 → 103; **0.1 % lows 19.5 → 17.6 (worse)**.
- Steady route: median 37.95 → 38.8 fps; VRAM 12,434 → 11,949 MiB; **1 % lows 33.4 → 30.3, 0.1 % lows 24.1 → 20.0, stutters 11 → 23 (worse)**.
- 0 crashes over 4 runs.

### Not measured
8–10 GB cards, ultrawide with DLSS/FG, DLSS 5 NR, Frame Warp, a physical DualSense and the interior flicker fixes were covered by unit tests only. The FG cap fix was checked in game on one machine.

## v0.3.0-pre (pre-0.3.0, 2026-12-15) — 150% draw distance, pipelines kept in RAM, recovered 0.2 fixes

**Pre-release.** Some issues are expected on this build; the next patches are already in progress. Details: `docs/TEQUILA_v0.3.0_REPORT.md`.
Many fixes first shipped in Tequila 0.2 have since been adopted by VODKA upstream; this version brings them back in through the upstream engine work, alongside Tequila's own changes.
No A/B comparison against Tequila 0.2.0 has been run on this exact build yet.

### New Tequila defaults
All of these were opt-in switches before; they are now on unless you turn them off.
- **Draw distance 150%** (`draw_scale`): the launcher and the engine default to 150%; `100%` is the title's own distance.
- **Compiled pipelines kept in RAM** (`LARP_KEEP_GRAPHICS_PIPELINES=all`), behind a free-RAM guard: retention pauses below **4 GiB** free (`LARP_KEEP_MIN_FREE_MB`, minimum 2048). `LARP_KEEP_GRAPHICS_PIPELINES=0` turns it off (recommended on 16 GB).
- **Quad shader variants waited for** instead of drawing the fallback (`LARP_QUAD_VARIANT_WAIT=0` restores the fallback).
- **Texture address cache** (`LARP_TEXTURE_AT_CACHE=0` turns it off).
- **Indirect headroom 1** (`LARP_INDIRECT_HEADROOM`, `0..=3`): twice the engine's indirect budget per list.
- **Thin-list quantum 1** (`LARP_THIN_QUANTUM`, `1..=64`) (`a6e2c8c`).
- No longer read by the engine (remove them from your scripts): `LARP_KEEP_WORLD_LOAD`, `LARP_KEEP_DRAWN_PIPELINES`, `LARP_PIPELINE_WAIT_MS`, `LARP_RR_KEEP_SR`.

### New in Tequila
- **Rain fix:** card-side padded SRV/CBV copies are synchronized with enhanced barriers (`e0555b4`, `688db7c`).
- **Mods manager:** `tequila-mods` CLI and a **Mods** tab in the launcher (`docs/mods.md`).
- **Mip streaming policy** (`7066fae`..`3bc5e11`).
- **Frame Warp** (experimental, adapted from tomk134's patch, `7006092`): **off by default**, `frame_warp = on` enables it, warp capped at 1.9°. It needs NVIDIA's `nvngx_latewarp.dll`, which Tequila does **not** ship (`docs/frame-warp.md`).
- `LARP_HEAP_DIRECT` is opt-in (off) (`66b6286`).
- Launcher: experimental engine options (`279de66`), sunset overlay palette (`f389f15`).
- Pipeline manifest: runtime-only variables no longer invalidate the cache (`d325618`).
- Diagnostics (opt-in): `LARP_CULL_TRACE`, `LARP_QUAD_PREWARM`.

### From upstream VODKA (including fixes that started in Tequila 0.2)
- Promoted resource bindings, ray tracing lifetime fixes, VRAM and memory work and the compute-list barrier fix (`4087c3d`).
  - Promoted tables (`LARP_PROMOTE_TABLE_SRVS`, `LARP_PROMOTE_SAMPLERS`, `LARP_PROMOTE_TABLE_UAVS`) are **on by default again, as upstream** (`0` turns each off). Tequila had turned them off (`c0f7983`); on our test machine that cost frame rate and 1% lows.
- `d351f25`:
  - the RTX 40 dark 16×16 tile fix (sun shaders on unpromoted bindings);
  - promoted-binding cache fixes;
  - on-demand translator priority;
  - faster BCPack and detile streaming;
  - audio and `shader-replace/` hardening.
  - Its per-core worker default caps Tequila's `auto` (8 on 16+ threads, 6 on 6-core CPUs).

### Kept from Tequila
- Frame pacing and workers.
- Sun tiles on by default and VODKA #1850 hair shadows.
- RT parallel builds and batch copies.
- DirectStorage prefetch, mip heap index, automatic mip cache.
- G-buffer preload and frame timing.
- The launcher, now with promoted-shader sidecars in `shader-replace/`.

### From the Tequila 0.2.0 waves branch (nerofrizzy, GPL-3.0, authors kept)
- **On:**
  - `LARP_LIST_TYPE_GUARD` (async compute 0x887A0001);
  - `LARP_POOL_PACK` / `LARP_UHD_PACK` (multi-order alias packing, R11G11B10 kept apart);
  - `LARP_OBJECT_DEDUP`;
  - `LARP_COMPACT_TABLES`;
  - `LARP_LEGACY_MUL_FAST`.
- **Off:** `LARP_FENCE_PATHS`, `LARP_PASS_METADATA`.

## v0.3.0 release candidate (2026-12-14, not published) — Whiskey selections, better 1% lows

Everything below is included in the v0.3.0-pre above, except where later upstream work replaced it.

Full engineering record, measurements and what was left out: `docs/TEQUILA_v0.3.0_REPORT.md`.

### Upstream
- **Upstream VODKA** engine changes merged into Tequila (`43b8031`), keeping Tequila's own fixes.
- More **upstream VODKA** engine changes merged (`e8b9775`): particle visibility, shader preparation, stability, Radeon fixes and the replay tools. Tequila's frame pacing, RT batch copies and indexed mip heap lookup are kept. Upstream's adoption of the Whiskey sun-tile fix replaces ours, **kept on by default** (upstream ships it opt-in).
- **VODKA PR #1850** (unmerged upstream): the shadow-mask sampling body stays wave-local on Wave32 for the three hair/shadow-mask passes (`6cd1ff5`, `LARP_LOCAL_WAVE_BODY=0` to disable).

### Selected from Whiskey (credits and original commit IDs kept)
- **16×16 squares in sunlight fixed:** sun tile pack overflow (Whiskey f0df676, `6acd1c6`, `LARP_SUN_TILE_PACK=0` to disable).
- **`LARP_SUBRENDER_WORKERS=auto`** now works end to end (launcher `8248f61`, engine `0c1b084`): 5 workers while the title's async compute runs, all 8 when it is off.
- **Updater journal** (Whiskey cbdcd0f, `d0347ef`): an interrupted update is rolled back on the next start.
- **Worker count:** profiles carried over from 0.2.0 (which saved 8 workers by default) move to Auto once when async compute is on, because 8 workers silently turned the game's async compute off (`cc06618`). Every launch with that combination is now flagged in the log.
- **Device-loss reports** (Whiskey f676dde, `80eeecd`): the launcher keeps the DXGI removal code and no longer guesses "out of VRAM" on 0xC0000409.
- **`LARP_PRELOAD_GBUFFER`** (Whiskey Cove, `009b5d4`), **opt-in**: preloads pipelines measured stalling first draws on camera cuts. On a fresh-cache traversal Tequila had no in-world first-draw stall to remove, so it stays off.
- Not taken: the Whiskey 0.1.1 translator/ABI block (63 default-on switches) — no significant gain on our machine and a worse tail.

### Correctness audit (BuildWatch)
- **Async compute barriers:** barriers on the game's async compute queue used the wrong layout numbers (inherited from upstream): resources could be handed over in the wrong state, or with access the layout forbids. Fixed against the SDK values, with a test (`bc0a224`).
- Release builds report incomplete frames: dropped draws (including two paths that were not counted), RT instances without a structure, waits a present passed unmet (`fdd591d`). All zero in the benchmark runs.
- The Frame Generation readout no longer estimates generated frames after a re-arm; only frames actually presented count.

### Settings
- **Hair:** the white translucent shell on hair comes from RT sun shadows at `medium` and above. Recommended `rt_directional_shadows=low` (with `rt_local_shadows=low`, `local_shadow_quality=high`).

### Measured on the release candidate (not re-measured on this pre-release) (RTX 4080 SUPER, i5-14600KF, 3440×1440, DLSS Q + RR + FG, RT sun `medium`, aligned ABBA, 2 runs each)
| Build | Mean FPS | p99 | 1% low |
|---|---:|---:|---:|
| VODKA (upstream) | 33.3 | 42.5 ms | 24.1 |
| **Tequila 0.3.0** | **33.6** | **35.3 ms** | **28.4** |
| Whiskey-based reference | 34.4 | 42.5 ms | 23.6 |

Means are within run-to-run spread; the gain is in the tail (smoother frame pacing).

### Tools
- `LARP_FRAME_TIMES=<file>` writes every present interval (`827511d`).

### Known issues
- Title assertion `0x80000003` at `+0x31f50` during startup and a DLSS-G crash at exit: also present on upstream VODKA.
- `rt_local_shadows` above `low` still shows 8×8 blocks around local lights (investigation paused).

---

## v0.2.0 (2026-12-12) — Maxed-Out Visuals, Grain-Free RT & Zero-Stutter Engine Overhaul

### Upstream Sync & Core Foundation
- Synced with the latest **[skuza-oss/vodka](https://github.com/skuza-oss/vodka)** & `larp` engine improvements (which also integrated 15 of Tequila `v0.1.0`'s original patches upstream):
  - **GPU BC detiling**, **direct VRAM writes**, **warm manifest** fast restarts, and **DXIL shedding** (`v0.6.0`).
  - **Zoom / ADS stutter elimination** (`dstorage/inflate_cache.rs`, separated `MIP_VERSIONS` / `mips_changed` in `descriptor/stage.rs`, async residency `residency.rs`, `ownedslab::shadow_buffer`, `d3d12ma`, upload arena & heap growth tuning) (`v0.6.1`–`v0.6.2`).
  - **Usable startup menu during pipeline compilation** (`#756`/`#781`) and **16 px DLSS render-target alignment fix** eliminating reflection striping (`#807`) (`v0.6.3`).
  - Retired broken volumetric shader `6697dff15287e544.compute.dxil`, faster `prepare-shaders` (`#690`), live KBM binding reload, and `dstorage`/`texevents` hardening.

### Exclusive Tequila `v0.2.0` Visual Fidelity & Ray Tracing Fixes (Maxed-Out Visuals)
- **Eliminated 8 px grainy local RT shadow columns (`larp#3958`):** Fixed DXC `-O3` ballot sinking in all 4 local-shadow compute replacement shaders (`002e93a6cc2aa355`, `0e64f14fae060d04`, `96ccb14ef981fd85`, `dbdbf36298727135.compute.hlsl`), freshly compiled via DXC into `shader-replace/`.
- **Eliminated 16x16 NVIDIA Wave32 RT shadow blocks (`vodka#468`):** Added `WaveWide` compiler pass in `larp-shader` (`by_hash/whole.rs`, `idle_lds_reads.rs`) for `2620618869072a85` and `eb9a057a81d18c42`.
- **Vectorized RT shadow ray traversal (`larp#3765`):** Vectorized `Load2/Load3/Load4`, hoisted `records`/`palette` shifts, and added `RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES` in `shaders/replace/trace_shadow_rays.hlsli`.
- **Fixed double `mip_bias` & startup texture sharpness (`vodka#672`):** Removed duplicate `mip_bias` application in `sampler.rs`, added `stable` mode, and wired `mip_bias.rs` to read `dlss::render_ratio()` from the very first sampler at boot.

### Exclusive Tequila `v0.2.0` Stutter Elimination, CPU & Memory Optimizations
- **Zero-Hitch Cutscene & Fade Transitions (`rr.rs`, `dlss.rs`):**
  - Restored configurable **`LARP_RR_FRESH_FRAMES`** with a safe default of **`30`** (`1..=600`) so black-screen fades do not force spurious `RR -> SR -> RR` switches.
  - Fixed `prewarm_sr()` in `dlss.rs` to prewarm the DLSS SR feature on the **first** Ray Reconstruction feature creation (instead of only `dispatch == 1`), removing first-fallback transition hitches.
- **CPU Submission & RT Scheduling (`vodka#669`, `vodka#693`, `vodka#641`, `vodka#678`, `vodka#695`):**
  - Zero-copy `O(N log N)` overlap tracking in `heapfeed.rs` and `outside_ranges` in `shadow.rs`.
  - Consolidated `Host::list_wait` to wait only on the highest compute fence; early relay stop + submission buffer reuse (`host.rs`).
  - Enabled **`LARP_THIN_LARGEST_FIRST=1`** (largest-first command-list scheduling) and **`LARP_RT_BATCH_COPIES=1`** (small RT mesh copy batching) by default (opt-out with `=0`), plus lazy RT compaction on compatible refits.
  - Target skipping & resolved G-buffer probe retirement (`dlss.rs`, `draw.rs`, `rr/gbuffer.rs`).
- **Pipeline Workers, Replay & Memory Safety (`vodka#698`, `vodka#670`, `vodka#672`):**
  - Added `StoredShader` (`pipeline.rs`, `pipeline/created.rs`) for faster shared-shader replay.
  - Split worker condvars into `Work::Any / Requested / Parked` with atomic `set_worker_phase` (`pipeline/make.rs`).
  - Added **`LARP_KEEP_MIN_FREE_MB=2560`** with `+512 MiB` hysteresis so brief startup memory dips do not permanently disable RAM PSO retention (`94,442` PSOs kept, `0` in-game stalls).
  - Enabled **`LARP_MIP_HEAP_INDEX=1`** and **`LARP_DSTORAGE_PREFETCH=1`** (`dstorage/prefetch.rs`) by default (opt-out with `=0`), and tuned `inflate_cache.rs` default budget to **256 MiB** on 24–47 GB RAM systems (overridable via `LARP_INFLATE_CACHE_MB`).
  - Absolute frame deadlines in `frame.rs` (`LARP_SMOOTH_FRAME_PACING` & `LARP_RT_PARALLEL` kept strictly opt-in OFF).
- **Build & Verification:** Compiled in **Fat LTO `x86-64-v3` (AVX2, `codegen-units=1`)**; **`738 / 738` unit tests passing, 0 warnings**.

### Vice Album Launcher (`tequila-launcher.exe v0.2.0`)
- Preserved the full **Vice Album** Bento glassmorphism UI, 3D chrome logo, isolated `app.tequila.launcher` profile, and 1-click GitHub auto-updater (`recompdev/tequila`).
- Added **`VRAM Mip Cache` (`keptMipsMb` / `LARP_KEPT_MIPS_MB`)** field in Settings and synced `settings.rs` with `v0.6.3`'s `ini_only()` schema handling (`frame_warp`).

---

## v0.1.0 (2026-12-11) — Initial Community Optimization Release (based on VODKA `v0.5.4`)

### Performance & Frametime Regularity
- **Hybrid CPU `<=12T` awareness (`effective_frame_threads()`):** Fixed MMCSS priority inversion, title priority cap (`+1`), `sendprep` splitting (`parts=2, min_weight=512`), and `shadow` worker scaling on Intel hybrid CPUs.
- **Automatic E-Core Offload (`LARP_BG_ECORES=1`):** Moved `dstorage` decompression workers and in-world pipeline compile workers onto E-cores.
- **Translator Priority & Anti-EcoQoS (`list/thin.rs`):** Boosted `larp-list-*` threads to `THREAD_PRIORITY_ABOVE_NORMAL` and cleared Windows 11 EcoQoS throttling.
- **Bounded `heapfeed::writers_done()` Spin-Yield:** Eliminated multi-hundred-millisecond priority-inversion freezes under Windows scheduling.
- **Cutscene Ray Reconstruction & Pipeline Retention Controls:** Added `LARP_RR_KEEP_SR=1`, `LARP_RR_FRESH_FRAMES=30`, `LARP_KEEP_GRAPHICS_PIPELINES=base`, `LARP_PIPELINE_BANNER=startup`, `LARP_IN_WORLD_PIPELINE_WORKERS`, and `LARP_HITCH_MS`.
- **Cherry-Picked Visual & FG Fixes from `v0.5.5`:** Red/orange smoke fix (`#222`), RR moire fix (`#242`), and two-frame DLSS-G re-arm (`#227`).
