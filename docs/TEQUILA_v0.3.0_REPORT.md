# Tequila v0.3.0 — engineering report

Test machine: RTX 4080 SUPER 16 GB (driver 621.47), Core i5-14600KF (6P+8E), 32 GB DDR5, NVMe,
3440×1440 HDR10 175 Hz, Windows 11. All results below come from this machine; nothing is
extrapolated from other hardware. Benchmarks run on an isolated copy of the game data
(`tequila-bench\data`); the personal saves and the game folder are never written.

Status legend used throughout: **confirmed** (seen in source and in a run), **in source,
not observed** (the path exists, no run hit it), **unverified** (not measured yet).

## 1. Foundation

Tequila is the base. Branch `tequila/v0.3.0` starts from the Tequila v0.2.0 snapshot
(`198a7fb`: v0.2.0 `94e3ef8` + launcher WIP v0.2.1 with Migrate from VODKA).

| Commit | What |
|---|---|
| `43b8031` | VODKA v0.7.0 ported file by file (see §2) |
| `6acd1c6` | Whiskey f0df676: 16×16 sun-shadow tile squares |
| `8248f61` | Whiskey 338eca2: launcher side of automatic worker count |
| `fdd591d` | BuildWatch audit instrumentation (§4) |
| `0c1b084` | Engine side of `LARP_SUBRENDER_WORKERS=auto` (§3) |

Preserved separately, never overwritten: branch `ref/whiskey-based-integ` (VODKA 0.7.0 +
Whiskey 0.1.1 + Tequila ports) and its binary `tequila-bench\ref-whiskey-based\tequila.exe`
(SHA-256 `EBA0D126…CDBC0`). It is the comparison reference.

## 2. VODKA v0.7.0 on the Tequila base

v0.7.0 (`ad61e45`) is one squashed release commit over v0.6.3, so it was ported by file:

- **135 engine files Tequila never touched: taken from v0.7.0.** Radeon/Linux compatibility,
  Blackwell tiled-shadow override, reflection and RT fixes from vodka-rdna, GI Ultra stripe
  fix, 4K indirect dispatch limit, save worker, input, crash reporting, memory and upload fixes.
- **18 files changed on both sides: 3-way merged.** v0.7.0 had already adopted most of
  Tequila v0.2.0 (credited in its changelog). Where both forms existed, the upstream form was
  kept because it is wired into the rest of 0.7.0: shadow ranges (#641), RT compaction (#669),
  `StoredShader`, worker condvars, RR SR prewarm, G-buffer signature, heapfeed overlap check.
- **Tequila kept over upstream:** `LARP_THIN_LARGEST_FIRST` on by default (v0.2.0 measurement);
  CPU placement / E-cores, EcoQoS, keep-SR, frame pacing (`frame.rs`), submit-ahead modules,
  RT batch copies, `LARP_MIP_HEAP_INDEX`, `LARP_DSTORAGE_PREFETCH`, `LARP_MIP_BIAS=stable`,
  256 MiB inflate cache on 24–47 GB RAM.
- **Upstream kept over Tequila:** `LARP_RR_FRESH_FRAMES` capped at 4. The RR guide caches hold
  title addresses, and longer reuse can point at another resource; the SR prewarm covers the
  fade hitch v0.2.0 targeted.
- **Dropped as orphaned by upstream code:** opt-in `LARP_SUBMIT_AHEAD_SEND_AS_PREPARED`
  grouping and `LARP_THIN_THREADS=auto`.
- **Not taken:** VODKA launcher, branding, updater, release/installer scripts, `.github`.

Measured impact on Tequila: **unverified** until the ABBA runs in §6.

## 3. Whiskey on the Tequila base

| Whiskey | State | Why |
|---|---|---|
| f0df676 sun tile pack | Ported (`6acd1c6`) | Proven visual fix (16×16 black tiles in sunlight); two scalar instructions, switch `LARP_SUN_TILE_PACK=0` |
| 338eca2 worker clamp | Ported, launcher (`8248f61`) + engine (`0c1b084`) | See below |
| Binding ABI 5-tier, Ada passes, VSH5 sidecars (0.1.1 snapshot) | Not taken | 63 default-on switches in one squashed commit (+29k lines); ABBA v4 shows no significant gain and a worse tail (§6, §9.2) |
| PSO first-use retention, Cove (`LARP_PRELOAD_GBUFFER`) | Ported, opt-in (`009b5d4`) | `reported` / `related` / `all`; off by default. Keys valid on Tequila as is (§9.6). Benefit not measured yet: needs one traversal run |
| cbdcd0f updater journal | Ported (`d0347ef`) | Rollback journal for an interrupted update; adapted to archives without a launcher. Launcher tests pass |
| f676dde device-loss reasons | Ported (`80eeecd`) | Keeps the DXGI removal HRESULT; no more "out of VRAM" guess on 0xC0000409. TS change reviewed, not type-checked (no Node.js here) |
| 0e429a9 UHD indirect dispatch | Covered | Same fix family as `SPLIT=4` (#775), already in Tequila |

**Automatic worker count.** Whiskey's `auto` keeps the title's 5 recording workers while its
async compute queue runs (1 render + 5×2 = 11 of 12 context slots; more workers switch that
queue off). Tequila adds the title's own `async_compute_enabled`: with it off (the current A5
profile), nothing uses the freed slots, so `auto` takes all 8 workers. Before `0c1b084` the
engine did not understand `auto` and fell back to 8 with a warning.

## 4. BuildWatch audit

Scope: the five areas BuildWatch raised for LARP builds. Source inspection only tells
which paths *exist*; release builds now report each area every ~5 s so runs show which paths
*executed* (`fdd591d`).

| Area | Finding in Tequila | Status | Action |
|---|---|---|---|
| A. Draws skipped while pipelines compile | A draw or dispatch whose PSO is not ready in the frame's budget is dropped (`host_pipeline()` → `None`), counted in "dropped per frame". One dispatch path (graphics pipeline on a dispatch) was not counted. | Confirmed in source; harness reads the count | Fixed the uncounted path; harness marks any measured block with drops as incomplete |
| B. RT missing visible geometry | Release builds reported nothing on structures | Was unmeasurable | Release now logs builds, refusals by cause and TLAS instances naming no host structure (GPU counter) |
| C. Present passing pending waits | `release_held(true)` at every present runs held work even when its fence or memory value is unmet (inherited VODKA design). Memory waits were logged; fence waits passed silently. | In source; 0 memory-value cases in 6 runs | Both now counted per frame; behavior unchanged pending evidence |
| D. Shader/mesh work cut short | Translator caps loops per lane: 128 (pixel), 256 (vertex/mesh), 4,096 (compute), a capped lane is killed. Indirect `DispatchMeshX` dropped and mesh y/z groups ignored, previously counted as drawn. | Mesh paths in source, not observed in 20 runs; loop cap hits unmeasured | Mesh drops now counted as dropped; loop-cap hits need a diagnostics run (`LARP_LOOP_REPORT=1`) |
| E. FG readouts | F9 added the requested generated count for 5 presents after a DLSS-G re-arm (VODKA 0.7.0) | Confirmed in source | Removed; F9 counts only frames Streamline reports. The harness measures native frames from the layer's presents and never uses the overlay |

## 5. White window

Reported during two launches of the Tequila build. In both, the window stayed framed with
title "Americas" and without the layer's per-frame "| larp …" suffix: the window was not
processing the layer's messages (the borderless switch is posted to it at swap chain creation).

Controlled reproduction attempts, all rendering correctly: cold cache (empty) on both the
Tequila and reference builds (black screen + "Compiling pipelines" banner, borderless), warm
cache with A5 and with P1, world reached (6,000–7,800 draws/frame, 0 dropped). Root cause:
**not established**; not reproduced in 5 launches. The harness now records the window title at
world entry and flags any run where the suffix is missing.

Also seen once: a title assertion `0x80000003` at `larp-image+0x31f50` during startup. The
same assertion exists in this copy's crash history on `vodka.exe`; intermittent and
pre-existing (upstream #931/#1237 family). The `nvngx_dlssg.dll` access violation at process
exit is likewise pre-existing (34 entries, mostly `vodka.exe`).

## 6. Benchmarks

Method: `tequila-tools\bench.ps1` on the bench copy, A5 profile, 3440×1440, DLSS Quality + RR,
FG 2×, same input script, 20 s warm-up after entering the world, 120 s measured, ABBA order,
warm caches unless stated. Native FPS = title frames from the layer's presents; displayed FPS
(with FG) is not used as a performance figure.

**Methodology corrections made during this session.** A first ABBA series (vodka / Tequila /
Whiskey ref) was discarded: its camera pans were timed from process start while each build
entered the world at a different time, so the builds measured different views (3,861 to 5,900
draws/frame across runs). The scorer also averaged in-world blocks outside the measured window.
Fixes in `tequila-tools`:
- `bench_input2.txt`: menus until 120 s, still camera until 240 s, pans from 240 s.
- `bench.ps1 -AlignAt 240`: measurement starts exactly 240 s after launch for every build; a
  build that enters the world later than that is rejected, not measured out of step.
- `bench-score.ps1`: only blocks timestamped inside the window count. Per-frame statistics
  (`f_*`: frames/time, true 1% low = mean of the slowest 1%, frames > 50 / > 100 ms) come from
  `LARP_FRAME_TIMES` (Tequila only; `vodka.exe` lacks it, so cross-build comparisons use the
  identical per-block statistics).
- Each run is checked for completeness: blocks with dropped draws, RT instances without a
  structure, waits passed unmet, window title; `complete=False` excludes a run.

- **Same game state for every run.** A second series was discarded too: the game autosaves into
  the bench copy, so each run started where the previous one ended (hospital at first, outdoors
  later; draws/frame varied 3,600–5,900 in the same aligned window). `bench.ps1` now restores
  `saves` and `storage` from a frozen snapshot (`tequila-bench\golden`, taken read-only from the
  personal data) before every run.

Personal data: every one of the 26+ benchmark runs used `LARP_DATA_DIR=tequila-bench\data`
(checked in each run's `.env.txt`). The personal saves changed on 13 Dec at 21:24–21:35, when no
benchmark was running (the user's own play session); the start-of-session hash list is
therefore expected to differ for that reason only.

**Series v4** (`-AlignAt 540`, golden saves, `bench_input3.txt`, all runs `complete`, 5.5–5.7k
draws/frame). Native FPS, A5 profile (FG 2×):

| Build | Runs (FPS) | Mean FPS | p99 (mean) | 1% low (mean) |
|---|---|---:|---:|---:|
| `vodka.exe` 0.7.0 | 34.43 / 32.16 | 33.3 | 42.5 ms | 24.1 |
| Tequila `6cd1ff5` | 32.73 / 34.53 | 33.6 | 35.3 ms | 28.4 |
| Whiskey-based reference (`ref/whiskey-based-v0.3.0-20261213`, carries the 0.1.1 translator) | 34.42 / 34.29 | 34.4 | 42.5 ms | 23.6 |

Without FG (A5noFG): Tequila 35.32, `vodka.exe` 35.78 (one run each). **Confirmed:** the means
sit inside the run-to-run spread (32.2–34.5); Tequila's tail (p99, 1% low) is clearly better
than both. The +0.8 FPS of the Whiskey reference is not significant on two runs.

## 7. Visual work

### Local RT shadows (`rt_local_shadows` above `low`)
Paused at the user's request; shipping settings keep `rt_local_shadows=low`,
`rt_directional_shadows=low` (see "Hair" below), `local_shadow_quality=high`. Findings and the untested
classifier fix: `docs/notes/rt-local-shadows-blocks.md` (on `ref/whiskey-based-integ`).
The bug predates Whiskey (reproduced on `vodka.exe` with A0 settings).

### Hair (translucent white shell, noisy strands)
SDR cutscene captures (`-Burst`, same instant): the shell is there with RT sun shadows at
`medium` and above, with or without the #1850 port and with or without Ray Reconstruction
(`sA`, `sB`, `sD`); it is gone at `rt_directional_shadows=low` (`sC`). **Confirmed** cause: the RT
sun path, not #1850 or RR. Likely mechanism (**unverified**): the sun rays' instance mask
(`0xE5`/`0xA0` in the RTShadowTrace32 replacements) leaves hair out, so it gets no self-shadow;
at `low` the shadow maps include it. The mask experiment (`install-exp`, `0xFF`) was built but
not run, at the user's request. Decision: ship `rt_directional_shadows=low` (user settings and
A5 profiles changed 14 Dec; the v4 series above ran at `medium`).

### Render distance
Series X defaults read from the title: `lod_scale` 1, `grass_lod` 1, texture distances 1
(`tex_lod_scale_lod` 2, `slod1..4` 4/8/16/32), trees and impostors medium, `vehicle_hd_count` 2,
`water_quality` 4 (above `ultra`: never force it lower). Candidate profiles D1 (×1.5, trees and
impostors high) and D2 (×2, ultra), SDR variants `D1sdr` / `D2sdr` = `A5sdr` plus the distance lines.

**Captures (14 Dec, one run each, `entry12`, the same cutscene instant in all three):**
`tequila-bench\runs\dist_far.png`, `dist_right.png`.
- **Mid-distance trees (islands 50–200 m): clear gain.** At the default they are dense LOD blobs;
  D1 and D2 draw real trees (trunk, branches, sky through the canopy).
- **Far shore and horizon: no visible difference.** The haze dominates.
- **D2 vs D1:** hardly distinguishable in these crops.
- **D1 frame:** shows an LOD cross-fade dither patch in progress on one island. It is transient,
  not a defect of D1.

**Cost (indicative only):** one run per profile, and after the cutscene the camera script did not
land on the same views (8.1k / 5.7k / 10.1k draws/frame).

| Profile | FPS | p99 | VRAM peak |
|---|---:|---:|---:|
| default | 40.8 | 29.6 ms | 11.3 GB |
| D1 | 40.0 | 32.5 ms | 11.7 GB |
| D2 | 36.7 | 35.3 ms | 11.7 GB |

**Decision (14 Dec): D1 applied to the user settings** (backup `settings.ini.bak-20261214-d1`).
D1 gives the visible gain; D2 adds no visible detail for a likely
higher cost.

## 8. Root causes kept from the first integration

- **16×16 squares in sunlight:** producer `2f03a2df10503cef` packs two 4-bit fields into an
  R8_UINT; the upper one was not narrowed and saturated the byte, setting the "skip
  classification" bit. Whiskey f0df676 (ported).
- **Local RT shadow blocks:** constant-cost classifier `2620618869072a85` traces some tiles at
  1/8 rate (8×8 blocks); see the note above.
- **#775 DLSS ghosting:** FinalGather indirect dispatch truncated at `SPLIT=2`; `SPLIT=4`
  covers 4K UQ / 3440×1440 DLAA. 5120×2160 DLAA still exceeds it.
- **Shadow-map VRAM:** `local_shadow_quality=ultra` costs ~2.1 GB (13.5 GB vs 11.4 GB, with mip
  drops); kept at `high`.

## 9. Dépouillement du paquet Whiskey

Desk review of `Desktop\Whiskey-to-Tequila` (private package; nothing from it is published). No
new run. Every Whiskey figure comes from their machine and settings: RTX 4080 16 GB +
i9-12900K, **3840×2160 native, hardware RT, no upscaler, no FG**, 60 FPS cap. Ours: 4080 SUPER +
i5-14600KF, 3440×1440, DLSS Q + RR + FG. No number below transfers to Tequila as is.

### 9.1 RUNS.tsv — 132 runs

All 132 runs are at 3840×2160 / hardware RT / no upscaler / no FG, with uncontrolled weather, so
"per resolution" has a single column. 128 are `complete`; `visual_equivalence` and `scene_match`
are `unreviewed` on all 128 (nobody compared images). Zero missing draws and zero missing
indirect operations everywhere. Only the 28 runs of the two screens (`aligned21`, `turns7`)
carry an arm. Medians per arm, Δ against A in the same screen:

| Arm (what it changes) | Scene | n | FPS | Δ FPS | p99 ms | p99.9 ms | worst ms |
|---|---|---:|---:|---:|---:|---:|---:|
| A control | shoreline | 5 | 36.49 | — | 37.8 | 51.8 | 78 |
| B1 skip identical object uploads | shoreline | 2 | 36.69 | +0.20 | 37.4 | 54.8 | 61 |
| B2 mip copies recorded in background | shoreline | 2 | 36.50 | +0.01 | 38.0 | 51.4 | 63 |
| B3 reuse descriptor scans | shoreline | 2 | 36.47 | −0.02 | 36.8 | 51.0 | 61 |
| B4 start recording earlier | shoreline | 2 | 36.55 | +0.06 | 38.8 | 50.3 | 91 |
| B5 recording-worker priority | shoreline | 2 | 36.61 | +0.12 | 35.5 | 43.8 | 60 |
| B6 separate UAV / companion pages | shoreline | 2 | 36.58 | +0.09 | 35.7 | 48.1 | 60 |
| B7 mapped upload slabs | shoreline | 2 | 36.56 | +0.07 | 38.3 | 50.5 | 62 |
| B7c direct committed uploads | shoreline | 2 | 36.64 | +0.15 | 36.9 | 51.0 | 70 |
| A control | deck | 3 | 36.42 | — | 36.9 | 57.1 | 68 |
| B5 | deck | 2 | 35.95 | −0.47 | 36.0 | 51.3 | 60 |
| B6 | deck | 2 | 36.33 | −0.09 | 38.3 | 47.4 | 63 |

- **No arm pays on average.** Every Δ (−0.47 to +0.20 FPS) sits inside the five A controls'
  own spread (36.38–36.72).
- **Only tail signal: B5 and B6 on the shoreline** (p99 −2 ms, p99.9 −4 to −8 ms). It does not
  hold on the deck (B5 −0.47 FPS, B6 p99 +1.4 ms) and is partly a scoring artifact: rescored at
  fixed time, the same B5 recording drops from 25.50 to 23.13 FPS 1% low. Whiskey's own
  decision: keep A, no new default.
- **Urban is where the tail is** (6 runs, p99 60–63 ms against 36–42 elsewhere), and no arm was
  tried there.
- **Unarmed worker screen (deck, 2 runs each):**
  - auto (5 workers + async compute, 11/12 contexts): 36.22
  - 5 + async: 36.90
  - 8 without async: 35.84
  - factory (8 + async requested, async refused): 35.72
  - 5 without async: 33.43
  
  So with async on, 5 workers are at least as good as 8 without. Tequila's A5 runs async off
  with `auto` → 8. The 5 + async combination has never been measured on our CPU (6P+8E).

### 9.2 Switches — Switch-locations.tsv (465 names)

`tequila/v0.3.0` lacks **141** of the 465 names, not 19. Full list with origin, default and
files: `docs/notes/whiskey-switches.tsv`. Defaults were read from each read site in the source:
`env_switch_on`, `optimization()` and "off unless 0/off/false" count as on.

| Origin | Missing | On by default | Off / opt-in | Diagnostics / tests |
|---|---:|---:|---:|---:|
| Whiskey 0.1.1 (`whiskey-011`) | 101 | 63 | 17 | 21 |
| production-dev | 1 | 0 | 1 (`PRESENT_INTERVALS`) | — |
| Cove | 39 | 0 | 39 (explicit `=1` or a parser whose unset value is Off) | — |

The 63 default-on switches of 0.1.1, by the files they touch:

- **Translator only** (`larp-shader/src/emit/`: `bitcode/opt.rs`, `opt/guarded.rs`,
  `bitcode.rs`, `lower.rs`, `abi.rs`, `shader.rs`, `by_hash.rs`), 33:
  - `ABI_WIDE_LOADS` `BINDLESS_WIDE` `BUNDLE_TABLE_SRVS` `EARLY_DEPTH_RECOVER` `EXACT_VIEW_ID`
    `EXEC_CLEANUP` `EXEC_EDGES` `FOG_TILE_BOUNDS` `FORWARD_RAW_LANES` `GFX_REG_OPT` `HALF_INDEX`
  - `INPUT_CASTS` `JOINED_TABLES` `LIGHTING_GATES` `LOCAL_INPUTS` `LOCAL_LANE_READS`
    `LOOP_LIGHTING_GATES` `MATERIAL_READS` `MESH_THREAD_BOUNDS` `NEXTGEN_CODEGEN` `PAIRED_SHADOWS`
    `PINGPONG_EXCHANGE`
  - `PROMOTE_SAMPLERS` `PROMOTE_TABLE_SRVS` `PROMOTE_TABLE_UAVS` `REMATERIALIZE` `SCHED_LOADS`
    `SHADOW_CS_RELIEF` `STAGE_WEIGHTS` `UNIFIED_ABI_PLANNER` `WAVE32_INTRINSICS` `WAVE_FAST_SKIP`
    `WAVE_UNIFORM_OPT`
- **Translator + host root-signature contract** (`shader_cache.rs`, `pipeline.rs`,
  `pipeline/host.rs`), 4: `PACKED_SHIFTS` `PROMOTE_CBVS` `PROMOTE_SRVS` `ROOT_BUDGET_GUARD`.
- **Host only** (`larp-gpu`), 25:
  - `draw.rs`: `ARRAY_VIEWS` `BUNDLE_RUNS` `BUNDLE_SUBRANGES`
  - `host.rs`: `FENCE_PATHS` `PLANE_RANGES` `QUEUE_RANGES` `SHADOW_PAD_ELIDE` `TWIN_STRIPS`
    `TWIN_VERSIONING`
  - `poolheap.rs`: `POOL_COMPACT` `POOL_PACK` `UHD_PACK`
  - `barriers.rs`: `COALESCE_LIST_BARRIERS` `TRANSITION_RUNS`
  - `pipeline/make.rs`: `CUT_PSO_PRELOAD` `UHD_STRICT` `WARM_SIBLINGS`
  - `texevents.rs`, `texevents/versions.rs`: `OBJECT_DEDUP` `DIRTY_MIPS`
  - one each: `queues.rs` `ASYNC_DEP_SCHED`, `lib.rs` `CUT_BATCH`, `dlssfg.rs` `FG_COMPACT`,
    `sparse.rs` `SPARSE_SLICE`, `staging.rs` `UPLOAD_TAILS`, `cardmem.rs` `VRAM_TRIM`
- **HLE**, 1: `placement.rs` `DISABLE_ECOQOS`.

**Porting cost.** In the repo, 0.1.1 is a single squashed commit on top of 0.7.0: +29,144 / −4,909
lines over 87 engine files, 16,140 of them in `bitcode/opt.rs`. The 37 translator switches cannot be taken
one by one without that rewrite and the ABI planner; root-signature changes also invalidate the
shader cache. The 25 host switches are separable, but each one needs its own A/B. Measured value
of the whole unit on our machine: the ABBA v4 reference carries it and lands at +0.8 FPS
(not significant) with p99 42.5 vs 35.3 ms and a 1% low of 23.6 vs 28.4 (§6). **Not ported.**

### 9.3 Smoothness report (13 Dec)

- **Decision:** keep A; no candidate earns a default. The 28 comparisons: A at 36.37–36.56 FPS,
  1% low 22.08–23.16. No arm reaches their 28–30 FPS 1% low target.
- **Why the score changed:**
  - A 5 s window that waits for ≥1,000 draws can start 5 s late and skip the first look-back.
  - Nominally identical runs had 155k vs 217k pre-turn draws (door closed vs open).
  - Same class of problem as our §6 corrections. One extra lesson for us: also check the draw
    count right after each input, not only the window mean.
- **What blocks:** first-use pipeline waits.
  - 1,914 ms in a street.
  - 2,315 ms at frame 39,621: 4 workers on one state, 9,215 ms summed but a 2,310 ms union.
  - 161 + 567 ms at the waterfront.
  - In the 2-hour run, 10 of the 13 intervals > 100 ms are first-use waits on unretained base
    states.
  - Separately, ~80 ms texture copies overlap `CreateHeap` and retirement on other threads.
    That is a correlation, not a proven cause.
- **Fix tried:** Cove `LARP_PRELOAD_GBUFFER=reported` retains 12 exact states and 11 mesh/pixel
  pairs. On two launches, all 12 were ready before any request and none was requested on the
  route. **The benefit is unmeasured.**
- **2-hour run:**
  - p99 33.9–36.7 ms per half hour.
  - Private commit +364 MiB/h with R² 0.21: a possible leak, unconfirmed.
  - Minimum budget margin 1,864 MiB.

### 9.4 0.1.1 → 0.1.2

0.1.2 was never released. `production-dev` adds 8 commits to 0.1.1 (+1,077 / −62 lines):

| Commit | Content | For Tequila |
|---|---|---|
| e37e712 | `auto` workers + observed runtime activity | Already in (`8248f61`, `0c1b084`, plus the async-off case) |
| cbdcd0f | Updater write journal; restores a package interrupted mid-update (`updater.rs` +213) | **Take** (robustness; Tequila has `updater.rs`) |
| ca9010c 9e0a1ea 976f258 61e5be5 689980c 45cc617 | Stage clock (`critical.rs`), trace fields in `thin.rs`, gameplay scripts | Skip (instrumentation, no behavior change) |

**Experiments described in the 0.1.2 report, not in production:**
- E queued / F mapped (7eba1a6): +0.57 FPS mean (36.44 → 37.01), but 1% low −10.5 % / −13.3 %,
  p99 +3.6 / +5.3 ms, frames > 50 ms going from 2 to 7 / 10. Whiskey held them back.
  **Rejected** under our priorities (lows and pacing come before the mean).
- D/C (93b5a40): C +2.24 % on a route whose draw count drifted 16–54 %; never qualified.

**Title assertion.** `0x80000003` at `+0x31f50` (frame 32/33) is the one we see on `vodka.exe`
(§5): upstream, not Whiskey-specific.

### 9.5 Native-4K reports (12 Dec), "Why the progress looks small in FPS"

- **Per-shader rewrites barely move FPS.** Six rewrites total 82.2 µs/frame of isolated GPU time,
  about 0.11 FPS at 36.6 FPS. A 20 % gain on a 0.5 ms shader is worth 0.13 FPS, and overlap
  across queues makes the per-pass sums an overestimate.
- **The visible gains were host-side loading changes.** The first heap publication moved to
  64 KiB placements in 16 MiB upload heaps: object creation went from 633–656 ms to 114.6 ms,
  and the first pass from 863 to 314 ms. This removes hitches; it does not raise steady FPS. The
  `LARP_OBJECT_SLAB` / `LARP_HEAP_FIRST_PUBLISH` / `LARP_TEX_LAYOUT_CACHE` switches are in
  neither 0.1.1, Cove nor Tequila.
- **"AM" report (WCT1 bank).** 19 shader selections + 3 lighting layouts gave +2.62 % (35.24 →
  36.17 pooled, p99 45.6 → 42.9 ms). Caveats: 2 pairs only, B always first, uncontrolled weather,
  and the bank is not in 0.1.1.
- **They are GPU-bound** (99 % busy, 2,730 MHz, 137.7 M pixel invocations/frame). At 3440×1440
  DLSS Q, host-side stalls weigh more for us than shader microseconds.

### 9.6 first-use-012.json — reusable for `LARP_PRELOAD_GBUFFER`?

**Contents:** 3 records.
- The 2-hour run: 1,450 base depth pipelines observed/requested, and 11 episodes ≥ 100 ms, 10 of
  them matched to 9 keys.
- The two Cove candidate runs: 39 and 44 pipelines observed; 12/12 "prepared + preloaded,
  request unobserved".

**The keys are reusable as is; no recapture is needed for identity.**
- A key is `blake3(stage + title shader hash per stage + GraphicsState::describe())`
  (`pipeline/make.rs::key_of`).
- That code and `describe()` are identical in Tequila and Cove. The shader hashes come from the
  game's containers, independent of the translator and its ABI.
- **Confirmed on data:** 2 of the 12 keys (`d9878628…`, `2aff525b…`) are already in Tequila's own
  `drawn-pipelines.txt` (bench cache, 2,104 keys).

**Limits:**
- (a) The other 10 states were captured at their settings (4K native) and never came up on our
  short route, so they may not occur at ours.
- (b) Even Whiskey measured no benefit (0/12 requested).
- (c) Tequila lacks the `TIER_RELATED` tier and the `make/geometry.rs` plumbing: about 690
  lines across `make.rs` / `created.rs` / `geometry.rs`.
- (d) Only 4 of our 625 bench logs carry a `pipeline: stall on draw/dispatch` line, all during
  loading. **We have no traversal data on Tequila.**

### 9.7 production-dev and Cove beyond 0.1.1

Cove adds 109 commits to production-dev (+22,934 / −630 lines, 88 files). Every new switch is off
by default.

- **First-use PSO retention** (f887dbb, df0a4b3, 0178e68, 0570e90, ace0cb7, 3cc880c, 4aaa152,
  ce6fd1c, 10913b5, 99554e0). This is the only Cove item aimed at an observed freeze (100 ms to
  2.3 s). **Candidate**, conditional on §9.6 (d).
- **f676dde: the launcher keeps DXGI device-loss reasons** and stops diagnosing VRAM it cannot
  prove. **Take** (small, robustness).
- **Host experiments with no stable win in Whiskey's own runs:** `OBJECT_DELTA` (arm E),
  `DIRECT_SLABS` (F, B7c), `MIPS_PRERECORD` (B2), `HEAP_SCAN_*` (B3), `PRIVATE_UAV_PAGES` /
  `TWIN_COLOUR_PAGES` (B6), `THIN_CRITICAL_BOOST` (B5), `PREP_BURST_OPT`,
  `TEXTURE_CREATION_BATCH`, `DETILE_BATCH`, `BARRIER_BATCH`, `RECYCLE_STATE`, `HEAP_PICKS_BULK`,
  `DSTORAGE_POOL`, `PRESENT_PLANE_HOLD`, `INDIRECT_WARM`, `HDR_ALIAS_GUARD`. Skip.
- **The rest: diagnostics and harness** (`ROUTE_*`, `PREP_SPLIT/STAGES`, `BIND_CLOCK`,
  `*_TRACE`, `DRAWN_LEDGER`, `FRAMEHEAP_PROBE`, gameplay scripts). Skip.

### 9.8 EVIDENCE.tsv — where the raw data is

4,120 files in 7 archives, ~1.6 GiB unpacked.

| Archive | Unpacked | Contents | Useful? |
|---|---:|---|---|
| Open-world-012.zip | 177 MiB | Raw data for all 132 RUNS.tsv runs: `engine.log`, `gpu.csv`, `trial.json`, `result.json`. Also the 2-hour run (`engine.log` 6.3 MiB, `ram.jsonl`, `trend.json`) and both Cove candidates (8.8 / 9.6 MiB) | Yes: the only one needed to re-score or re-derive the first-use episodes |
| Campaigns-012.zip | 2.3 MiB | Reports: `first-use-012.json`, `copy_overlap.py/json`, `world-*.pso.json`, `*.lane.json` | Yes if we port `PRELOAD_GBUFFER` |
| GPU-validation-runs / GPU-research / Historical-harness / Early-incremental | 984 / 167 / 182 / 5 MiB | Translator validation (Ada, WCT1, ABI) and older versions | No (only if the 0.1.1 translator were ported) |
| Visual-hotfix-and-playtest.zip | 106 MiB | Sun-tile fix correctness logs | No (fix already ported) |

### 9.9 Conclusion

**What we take, in order:**
1. **A measurement, no code:** A5 with the title's async compute on (`auto` → 5 workers) against
   the current setting (async off, `auto` → 8). This is Whiskey's best worker result, never tried
   on our CPU.
2. **`LARP_PRELOAD_GBUFFER=reported`** (Cove, opt-in), only once a Tequila traversal run shows
   the same first-use waits. Its keys are valid as is (§9.6). Target: freezes of 0.1–2.3 s, i.e.
   tail latency.
3. **Launcher:** f676dde (device-loss reasons) and cbdcd0f (updater journal). Robustness, no
   rendering impact.

**Not taken:**
- The 0.1.1 translator/ABI unit (63 default-on switches, +29k lines): not significant on our
  machine, worse tail.
- The E/F bundles: they cost 1% lows.
- Cove's host experiments: no stable win.
- The diagnostics.

**Done (14 Dec):** item 3 ported (`d0347ef`, `80eeecd`); item 2 ported as opt-in (`009b5d4`,
without `cold_cut`, warm siblings or route-wait timing; larp-gpu tests 586/586). Item 1 started then stopped after
one run at the user's request (too much bench time for the expected gain); not measured.

**Next measurements (only if worth it):**
- (a) An ABBA of async on/5 workers vs off/8 workers, same harness (v4).
- (b) A traversal run on Tequila (driving + neighborhood) that records
  `pipeline: stall on draw/dispatch`, to decide on item 2.

## 10. Mesures du 14 décembre

### 10.1 `LARP_PRELOAD_GBUFFER=reported` on a traversal (fresh caches)

**Protocol:**
- RC `3cc598c`, A5 profile (RT sun `low`), the same golden save for both runs.
- An empty, dedicated pipeline cache for each run (`cache-pg-A`, `cache-pg-B`).
- Keyboard route timed from world entry (`tequila-tools\routes\house.txt`, new `bench.ps1 -Route`): deck → stairs → lower deck → ground, then a camera sweep, 75 s.
- Order B (`reported`) then A (unset): the NVIDIA driver cache can only help A, so the comparison is conservative for B.
- Analysis: `tequila-tools\first-use.py`.

**Route limit:** I could not script a reliable path into the street. Beyond the deck, the game's movement physics vary from run to run (four exploration runs).

| | B `reported` | A unset |
|---|---:|---:|
| Launch → end of startup hold | 1,262 s | 206 s |
| First-draw stalls before the world (≥ 50 ms) | 8, Σ 631 ms, longest 127 ms (frame 3, menu) | 0 |
| First-draw stalls after world entry | **0** | **0** |
| Hitches ≥ 80 ms after world entry | 5, longest 109.6 ms | 4, longest 114.4 ms |
| `pso_wait` in those hitches | 0 ms | 0 ms |
| Frames > 50 / > 100 ms | 16 / 2 | 31 / 2 |
| p99 | 41.7 ms | 54.3 ms |

**Reading:**
- The 1,262 s vs 206 s gap, and B's 8 stalls in the menu, are the driver cache being cold for the first run, not the option: it only marks 12 states and 11 pairs.
- After world entry, neither run waited on a single pipeline. With up-front compilation (the default, `LARP_LAZY_PIPELINES` unset), the startup hold makes everything the title creates before the world becomes playable.
- The hitches are `thin_wait` (title recording on 23k–28k-draw frames at world entry), `gpu_wait` 55–88 ms, and a loading screen.
- The p99 / > 50 ms gap is not attributable to the option (no PSO wait at all). It is route and traffic variance.

**Verdict:** `reported` reduced nothing, because on this route there is nothing to reduce. **Do not enable it by default.**

**Remaining scope:** Whiskey's stalls (0.1–2.3 s) happened after one to two hours of traversal, on states the title creates mid-game. This 75 s route does not cover that, and nothing scripted can reach those areas reproducibly here. The option stays opt-in.

### 10.2 ABBA 0.2.0 vs 0.3.0 (point 540 s)

**Setup:**
- 0.2.0 = `tequila-preview\tequila.exe` copied unchanged to `install-v020`, with its own shader-replace and cache `cache-v020`.
- 0.3.0 = `install-rc2`, build `cc06618` (VODKA 0.7.1 included), cache `cache-tq`.
- A5 profile; both binaries read every A5 key.
- `LARP_RR_FRESH_FRAMES=4` on both arms. 0.2.0 accepts 1..600, 0.3.0 caps at 4.
- 8 workers on both arms (the 0.2.0 value).
- Order v020 / rc / rc / v020, after one unscored warm-up run per build. Measure 120 s, `bench_input3`.

| Run | fps | 1% low | p99 ms | p999 ms | worst ms | draws/frame |
|---|---|---|---|---|---|---|
| ab_v020_1 | 33.82 | 27.0 | 37.09 | n/a | 49.4 | 5,553 |
| ab_rc_1 | 33.52 | 26.1 | 38.28 | 47.8 | 54.4 | 5,541 |
| ab_rc_2 | 34.48 | 29.7 | 33.69 | 37.1 | 61.8 | 5,699 |
| ab_v020_2 | 34.99 | 30.1 | 33.26 | n/a | 56.2 | 5,573 |

- fps, 1% low, p99 and worst come from the 5 s host blocks, which both builds log, so they compare across builds.
- p999 needs `LARP_FRAME_TIMES`, which 0.2.0 doesn't have.
- **±2% draws rule:**
  - Pair 1 (v020_1 / rc_1) differs by 0.2%: kept.
  - Pair 2 (rc_2 / v020_2) differs by 2.25%: excluded by the rule. It points the same way (v020 +1.5% fps).
- No hitch ≥ 80 ms and no pipeline stall in any of the four runs.
- 0.3.0 per-frame data: 2 frames > 50 ms in rc_1, 1 in rc_2; none > 100 ms.

**Audit lines 0.2.0 lacks:**
- per-frame times (`LARP_FRAME_TIMES`, so no p999 or per-frame 1% low);
- ray tracing completeness per frame;
- present waits passed unmet (fences / memory values);
- pipeline cache reuse, both startup and render phases;
- the warm manifest;
- the DLSS bias mask and the denoiser switch;
- dstorage workers.

**Other differences seen:**
- 0.2.0 takes a `0xc0000005` in `nvngx_dlssg.dll` at shutdown, after the window has closed, in both runs. It doesn't affect the measurement. 0.3.0 shuts down cleanly.
- 0.3.0 logged 16 `shader replacement refused` warnings. They are Whiskey-era sidecars (`.cbvs/.srvs/.tsrvs/.tuavs`) left in the shared `target/shader-replace` folder, which build.rs never prunes, and they got copied into the package.
  - The engine ignores them, and the `.dxil` files are byte-identical to the clean set. No effect on rendering or on this measurement.
  - The official `scripts/build-release.ps1` is not affected: it only takes outputs that have a source in `shaders/replace`. The leftovers came from my manual bench packaging, which will copy `target/release/shader-replace` (staged by build.rs with exactly the built files) from now on.

**Verdict:** on this CPU-bound point (≈ 5,550 draws/frame), 0.3.0 neither gains nor loses against 0.2.0. The gap is −0.9% fps on pair 1 and within the noise between pairs. All of the frametime advantage (1% low ≈ 27–30, p99 ≈ 33–38 ms, no hitch) was already there in 0.2.0. What 0.3.0 adds here is measurability (per-frame audit) and correctness (VODKA 0.7.1, worker migration), not frame rate.

### 10.3 VODKA 0.7.1 (`e8b9775`)

**Import:**
- Upstream tag `v0.7.1` (0585b40) fetched as `vodka-v0.7.1`; backup tag `backup-20261214-pre-vodka071` taken before any change.
- 0.7.1 is 11 commits over 0.7.0, 233 files, +40k lines (the release commit is a squash).
- Three-way port (base 0.7.0) of `crates/`, `apps/`, `shaders/` and the replay / visual-comparison tools with their docs: 179 files, +35,377 / −4,195.
- Not imported: launcher, `linux/`, install and release scripts, README, CHANGELOG, CI.
- 7 files in conflict, resolved by hand (detail in the commit message).

**Whiskey cross-check** (inventory `docs/notes/whiskey-switches.tsv`, credits in the diff):

| 0.7.1 change | Whiskey origin? | Decision |
|---|---|---|
| Sun tile pack, `2f03a2df10503cef` (`LARP_SUN_TILE_PACK`) | **Yes**: f0df676, credited to @frizzynero | Upstream's form taken. **Kept on by default in Tequila** (upstream ships it opt-in, writing "unverified"); it is our visually confirmed 16×16 fix. `=0` turns it off. Our 6acd1c6 is replaced by the upstream form. |
| Shader cache: a write failure no longer keeps a failed translation (`shader_cache.rs`, `larp-pipeline` `Cache::store`) | **Yes**: credited "Whiskey v0.1.1 by @frizzynero" | Taken in upstream's form (robustness; not one of the 63 switches) |
| `LARP_REPLAY_CAPTURE` and the replay tooling | Same name as a Whiskey 0.1.1 diagnostic, **no credit**, separate implementation | Taken (diagnostics, off) |
| `LARP_RECORD_PRIORITY` | Same idea as Whiskey arm B5, but credited to ka1qux/clancy-larp 9be9ccf | Taken, **opt-in** (default off) |
| `LARP_TEXTURE_AT_CACHE` | Close to Whiskey's `TEX_LAYOUT_CACHE`; credited to LarpCity #1279 / clancy-larp | Taken, opt-in |
| The other 40 new switches (AMD fixes, frame warp, sharpen replay, mixer, audio…) | No | Taken |

- **None of the 63 Whiskey switches we rejected on measurement is adopted by 0.7.1.**
- **Not in 0.7.1:** VODKA PR #1850 (our `6cd1ff5`, kept) and the `auto` worker count (our `8248f61` + `0c1b084`, kept).

**Verification:**
- Workspace tests: **1,805 passed, 0 failed, 49 ignored**.
- The `diagnostics` and `replay` variants build without warnings.
- Launcher: 47 passed.

### 10.4 The 8-worker trap (`cc06618`)

**Finding:**
- Tequila 0.2.0 wrote `subrenderWorkers: 8` into every profile by default (with `asyncCompute: true`).
- 0.3.0 keeps explicit 5–8 choices, so a profile carried over from 0.2.0 stays at 8: 1 + 8×2 contexts > 12, and the game's async compute queue goes off.
- Until now this was visible only in the engine log, the runtime panel and the option descriptions.
- The user's own profile is in this case. It is harmless there only because their settings already turn the game's async compute off.

**The 0.3.0 default alone did not protect upgrading users.**

**Fix:**
- A one-time migration to Auto for a profile with more than 5 workers and async compute on, tracked by a `workersReviewed` marker (true for new profiles, so a later explicit choice is kept).
- A warning line in the launcher log at each launch where the combination is still incoherent.

### 10.5 Textures et réflexions

**Textures:**
- Already at the top on every key in A5 and in the user profile: `texture_detail = full`, ultra streaming and per-class limits, HD LOD scales.
- Remaining question: the sampler bias. The launcher passes `LARP_MIP_BIAS=-0.6`, i.e. log2(2288/3440) = −0.59 at DLSS Quality.
  - `f59ac2c` makes the sampler histogram appear in release logs. Before, it waited for a sampler made 30 s after the first, and the title makes all of them at startup.
  - Result: all **86 title samplers carry a bias of 0**. The −0.6 applies once, with nothing stacked on top.
- **Limit:** the title also holds an upscaler bias global, which it uses for streaming distance (`texevents`, diagnostics builds only). Whether it also applies that global in shaders is not established. The sampler descriptors themselves are clean.
- No change.

**Reflections:**
- VODKA 0.7.1 made two presets usable:
  - Ultra GI: the water pass and tile coordinates are corrected, and the finite reflection ranges are restored in the table (`gi_ultra.rs`).
  - `reflection_quality = ultra`: saved for the next launch, because a crash was reported when it changed during play.
- One capture run each against `ab_rc_1`: `install-rc3`, same 540 s point, `bench_input3`, captures at t002…t115.

| Run | fps | 1% low | p99 ms | worst ms | draws/frame | frames > 50 ms | VRAM peak |
|---|---|---|---|---|---|---|---|
| ab_rc_1 (A5, `high`/`high`) | 33.52 | 26.1 | 38.28 | 54.4 | 5,541 | 2 | 11,841 MB |
| ab_rc_2 (same) | 34.48 | 29.7 | 33.69 | 61.8 | 5,699 | 1 | 11,887 MB |
| refl_reflultra | 37.45 | 30.5 | 32.79 | 81.9 | 5,491 | 2 | 11,658 MB |
| refl_giultra | 32.95 | 20.4 | 48.99 | 117.9 | 7,995 | 33 | 12,515 MB |

- **`reflection_quality = ultra`:**
  - Same scene, same draws (−1%).
  - The window reflection on the left is cleaner: tree silhouettes are less blocky and less noisy. Water is identical.
  - No measurable cost: the tail is within the A5 pair's range.
  - Its one in-window hitch (81.9 ms) is a Reflex wait on an ordinary 5,218-draw frame.
  - The +12% fps is a single run and is not claimed as a gain.
  - **Candidate.** Applies only at launch.
- **`global_illumination_quality = ultra`: inconclusive.**
  - The character turned toward the vegetation instead of leaning on the rail (captures t030+), so the scene differs.
  - The +44% draws and the in-window hitches (18–25k-draw frames, Reflex / CPU time, no PSO wait) belong to that scene, not necessarily to the setting.
  - No image comparison was possible. +670 MB VRAM peak.
  - A fair test needs a run on the same scene.

### 10.6 Le build « waves » (Tequila 0.2.0 + ABI Whiskey) — preset Performance

**Source:** a parallel fork of Tequila v0.2.0 (`6c2f699`, engine tree identical to our `94e3ef8`), branch `perf/tequila-4k-max` at `5206339`, received as a git bundle (checksums verified).
- 15 commits: Wave 1 (the promoted resource ABI and Ada/Wave32 compiler passes, `e43f82e`/`100fed0`), its GPU scheduling commits, Wave 2A (async compute fix `76ead81`, `element=12` padding `334e5b3`) and Wave 2B (`86cb4e1`, `8a89dbb`).
- Its own measurement: native 4K, no DLSS, GPU-bound, 27.2 → 38.2 fps. The raw logs confirm the figures. Frame-to-frame jitter p95 rose from 1.1 ms to 4–15 ms.
- `e43f82e` is Whiskey's ABI block: `abi.rs` and `guarded.rs` are identical line for line to our Whiskey reference, `opt.rs` 99%.

**Port:** all 13 non-merge commits are on branch `tequila/v0.3.0-perf` (authors and `cherry-pick -x` kept), merged with VODKA 0.7.1:
- descriptor upload failures (0.7.1) carrying the port's slot shapes;
- the shader cache keeping 0.7.1's keyed entries plus the promoted fields (format `TQS1`), and keying the optimisation profile per program;
- 0.7.1's Radeon branch handling combined with the port's profiles (Radeon leaves the class-cone multiply out);
- VODKA #1850's hair-shadow ranges kept;
- `aca5460` dropped: 0.7.1 already had the worker/async logic;
- `b2029e9` reduced to the multi-order packer: the isolation policy already existed.
- The four rewritten volumetric/GI replacements, and the froxel and shadow-ray header changes, live in `shaders/replace-abi`, built into `shader-replace/abi`. That folder is read only by the Performance build.
- `build.rs` now removes stale replacement outputs (stale sidecars in `target/shader-replace` would rebind default programs).

**Why two executables:** with every switch of the port off, translating the game's 25,758 programs (`translate --list`, `LARP_EMIT_DUMP`, NVIDIA Wave32 host) still gave **23,626 programs different** from v0.3.0. The port rewrites translator functions in place (load coalescing among them), so no switch restores v0.3.0. The release therefore ships:
- **`tequila.exe`**: branch `tequila/v0.3.0`, v0.3.0's translator.
  - Translating the same 25,758 programs gives **25,758 identical** to `install-rc3`.
  - Its replacement set is identical (179 files).
  - Added from the waves branch, runtime only: the `element=12` lead lines (`334e5b3`) and no unordered access in the shared COMMON layout on compute lists (`76ead81`).
- **`tequila-performance.exe`**: branch `tequila/v0.3.0-perf`, the port on by default.
  - `LARP_PERFORMANCE=0` turns its 50 switches and gated paths off for A/B checks. That does not make it v0.3.0.
  - Uses its own shader cache.
- **Launcher:** `performance` (off by default) starts `tequila-performance.exe` with `LARP_PERFORMANCE=1`, or the standard engine with a message if that file is missing.

**Tests:**
- standard workspace: 1,809 passed, 0 failed, 49 ignored;
- Performance workspace: 1,921 passed, 0 failed, 49 ignored;
- launcher: 48 passed.

**Launch check (A5, 3440×1440 DLSS):**
- **Standard** (`install-std`, `28ca2f1`): world after 330 s; 0 errors, 0 hitches, 0 pipeline stalls.
- **Performance** (`install-perf`, `1ca933b`, fresh cache):
  - World after 1,210 s: the new translator fills an empty shader cache.
  - 0 errors, no device loss. The world renders correctly (capture `smoke_perf_t115`).
  - One pipeline exceeded the 64-DWORD root budget and fell back to unpromoted translations, as designed.
  - The measurement window was missed (late world entry), so no frame figures.

**Performance measurement, warm cache (`perf_1`, same protocol as `ab_rc_1/2`):** not comparable.

| Run | fps | 1% low | p99 ms | frames > 50 ms | draws/frame | VRAM peak |
|---|---|---|---|---|---|---|
| ab_rc_1 / ab_rc_2 (0.3.0) | 33.5 / 34.5 | 26.1 / 29.7 | 38.3 / 33.7 | 2 / 1 | 5,541 / 5,699 | 11.8 GB |
| perf_1 | 35.2 | 19.1 | 52.4 | 67 | 7,276 | 13.5 GB |

- The game played a cutscene in the measured window (capture `perf_1_t115`), so draws/frame are +31% and the ±2% rule excludes the run.
- Its 11 hitches are on 15k–20k-draw camera cuts: Reflex wait and preparation time, no PSO or GPU wait.
- The cutscene renders correctly: hair, skin, backlit shadows and liquids show no artifact.

**Not done:**
- No comparable performance measurement of the Performance build on this machine yet (an ABBA on the same scene is needed). The waves branch's own numbers are native 4K, GPU-bound.
- The waves branch reports Wave 2 and the async fix as merged but pending live tests.
- Long play sessions (interiors, night, gunfights) and other GPU generations are untested.

### 10.7 Standard vs Performance vs VODKA 0.7.2 (14 December, evening)

| Run | fps | 1% low | p99 ms | frames > 50 ms | frames > 100 ms | hitches | draws/frame | VRAM peak |
|---|---|---|---|---|---|---|---|---|
| pa_std_1 (`tequila.exe`) | 38.89 | 29.9 | 33.46 | 19 | 3 | 11 | 5,529 | 11.4 GB |
| pa_perf_1 (`tequila-performance.exe`) | 38.68 | 21.5 | 46.57 | 63 | 0 | 4 | 5,550 | 12.1 GB |
| pa_vodka072_2 (VODKA 0.7.2) ⚠ | 33.33 | 19.2 | 52.01 | n/a | n/a | 14 | 8,086 | 11.7 GB |
| pa_vodka072_3 (VODKA 0.7.2) ⚠ | 37.65 | 24.3 | 41.07 | n/a | n/a | 8 | 8,340 | 11.6 GB |

⚠ The game lost the foreground during both VODKA windows, so these rows are not comparable. The 0.7.2 binary logs no per-frame times, hence no counts over 50/100 ms. Worst frames: 153.9 and 112.4 ms.

- Same scene: draws differ by 0.4%.
- The ABBA was cut after these two runs, at the user's request.
- On this CPU-bound setup (3440×1440 DLSS Quality) the Performance build gains no fps. Its pacing is worse: 1% low −8.4 fps, p99 +13 ms, three times the frames over 50 ms, +0.7 GB VRAM. It has fewer large hitches.
- This matches the waves branch's own finding: its gain is GPU-side, and its frame-to-frame jitter rose. One pair: an indication, not a verdict.

**VODKA 0.7.2** (`eeb86ae`, built from the tag with the same flags, Agility 620, its own cache): no usable measurement.
- `pa_vodka072_1`: cold cache, world reached after the aligned window.
- `pa_vodka072_2` and `pa_vodka072_3`: another window took the foreground during the measured window (captures at t060 show the desktop). The scripted route then misses the game (8,086 and 8,340 draws/frame), and Streamline logs flip-queue errors.
- Measurements stopped there.
- Seen in its runs:
  - **16×16 dark squares in sunlight:** 0.7.2 keeps `LARP_SUN_TILE_PACK` opt-in (`== Some("1")`). Tequila's default-on override is still needed.
  - No pipeline stalls; VRAM peak 11.6 GB.

**VODKA 0.7.2 for Tequila:** upstream now ships most of the waves/Whiskey work on by default: promoted root bindings (`LARP_PROMOTE_BINDINGS=0` to disable), the four sidecar replacements, early-depth recovery, per-shader profiles, paired shadows, barrier coalescing and transition runs. It also has the compute-list barrier layout fix.
- Under the port rule (take the upstream form once upstream adopts a fix), rebasing Tequila on 0.7.2 would bring that ABI in upstream-maintained.
- It would replace the separate Performance branch.
- Before shipping it on by default, it must be measured against Tequila's pacing.

## 11. Synchronisation sur VODKA 0.7.2 (branch `tequila/v0.4.0-vodka072`)

**Method:**
- Backup tag `backup-20261214-pre-vodka072`; copy of the current build in `tequila-bench/backup-std-20261214`.
- The engine tree (`crates`, `apps`, `shaders`, `Cargo.lock`) is VODKA v0.7.2 (`eeb86ae`). Tequila's diff over v0.7.1 (36 files, +2,416/−519) is replayed three-way on top (`4087c3d`).
- 33 files applied cleanly; 3 conflicted (`barriers.rs`, `pipeline/make.rs`, `rt.rs`). Each resolution is noted in the commit.
- Exceptions to "0.7.2 wins":
  - in `rt.rs`, a build's scratch over an earlier result (or the reverse) stays a dependency, never redirected (parallel builds);
  - `TIER_RELATED` moved to 5 beside 0.7.2's `TIER_PREDICTED`.
- Pacing: `subrender.rs` is v0.3.0's byte for byte; `frame.rs` is v0.3.0's plus 0.7.2's five lines for adaptive mip limits (off by default).

**From the perf branch:**
- `LIST_TYPE_GUARD`, `POOL_PACK`, `UHD_PACK`, `OBJECT_DEDUP`, `COMPACT_TABLES`, `LEGACY_MUL_FAST`: on.
- `FENCE_PATHS`: off.
- `PASS_METADATA`: off.
- `SHADER_SPECIALIZE`: left out.
- Not taken from `86cb4e1`: the root-budget trim. It retranslates a stage uncached while its pipeline is made; 0.7.2's fallback to the cached unpromoted translation is kept (regularity first).

**Defaults:**
- `LARP_PROMOTE_CBVS` / `LARP_PROMOTE_SRVS`: on.
- `LARP_PROMOTE_TABLE_SRVS`, `LARP_PROMOTE_SAMPLERS`, `LARP_PROMOTE_TABLE_UAVS`: off (0.7.2 has them on).

**Launcher:**
- Tequila's UI and backend kept.
- The shipped-shader list and `build-release.ps1` include the promoted-shader sidecars.
- The Performance toggle is reverted.

**Tests:** engine workspace 1,987 passed, 0 failed, 51 ignored; launcher 49 passed.

**Translation attribution (25,758 programs, NVIDIA Wave32 host):**

| Comparison | Differ | Attributed to |
|---|---|---|
| port, defaults, vs raw 0.7.2 | 21,545 | table promotions off (Tequila default) + the 5 below |
| port, tables on, vs raw 0.7.2 | 5 | 3 `CS_GenerateShadowMasks*` (VODKA PR #1850, `LOCAL_WAVE_BODY`), 1 `CS_DepthProcessingHBO` (sun tiles on, `6acd1c6`), 1 `PS_EntityFireResolve` (`COMPACT_TABLES`, identical with it off) |
| port vs Tequila 0.3.0 | 25,645 | 0.7.2's translator and ABI |

**Replacement shaders:** identical to raw 0.7.2 (196 files, sidecars included).

**ABBA, A5, 540 s point** (current = `install-std`, port = `install-v072port`, built at `c0f7983`):

| Run | fps | 1% low | p99 ms | worst ms | jitter p95 median / worst block | blocks > 2.5 ms | hitches in window | frames > 50 ms | draws/frame | VRAM |
|---|---|---|---|---|---|---|---|---|---|---|
| s72_cur_1 | 34.30 | 26.4 | 37.92 | 176.2 | 6.4 / 42.8 | 23/23 | 7 | 18 | 5,466 | 11.9 GB |
| s72_port_2 | 41.15 | 30.5 | 32.80 | 74.3 | 7.45 / 22.5 | 24/24 | 0 | 7 | 5,617 | 11.3 GB |
| s72_cur_2 | 38.56 | 32.0 | 31.23 | 78.3 | 6.2 / 9.4 | 24/24 | 0 | 2 | 5,443 | 11.5 GB |

- `s72_port_1`: invalid. The warm-up was never launched (script error), so the cold-cache startup missed the window.
- `s72_port_3`: game in focus but a cutscene played at the measurement point (9,337 draws/frame, capture `s72_port_3_t060`). Not comparable.
- Draws/frame: `s72_port_2` is +2.8% / +3.2% against the two current runs, just outside the ±2% rule.
- Dropped draws: 0 in all runs. RT completeness unchanged (0 missing, 0 refused).
- **The absolute jitter criteria (block p95 median ≤ 1.5 ms, ≤ 2 blocks > 2.5 ms) fail on the current build itself** under this protocol (6.2–6.4 ms, every block above 2.5 ms). They cannot decide here; the relative ones can.

**Verdict:** not accepted as the default.
- No valid pair under the ±2% rule.
- On the closest one, the port has higher fps (+7% / +20%), no in-window hitch, fewer frames over 50 ms and less VRAM.
- But its frame-to-frame p95 is about 1 ms worse than both current runs (7.45 against 6.2 / 6.4 ms), and its 1% low and p99 fall between the two current runs.
- Under the regularity-first rule, `tequila/v0.3.0` stays the default until a clean pair settles the jitter question.

### 11.1 VODKA 0.7.3 on top (`d351f25`)

**Method:** VODKA's v0.7.2 → v0.7.3 engine diff (`8ae22b0`, 37 files, +8,435/−2,827) applied three-way in one pass. 32 files clean; 5 conflicts.
- `thin.rs`: 0.7.3 now has `LARP_THIN_LARGEST_FIRST` on by default, as Tequila did.
- `mips.rs` and `maintenance.rs`: 0.7.3's `RwLock` mip map, with Tequila's kept limit and `LARP_MIP_HEAP_INDEX` re-applied.
- `shader_replace.rs`: 0.7.3's refusal reasons with Tequila's package name.
- `subrender.rs`: Tequila's worker logic (auto with async compute, explicit counts), with 0.7.3's per-core cap for the unset and `auto` cases (6 on ≤ 12 threads, 7 on 14, 8 on 16+; 8 on the i5-14600KF).

**What 0.7.3 changes by default:**
- **RTX 40 sun tiles:** `2f03a2df10503cef` and `9991e29feaa26e3e` take unpromoted bindings on NVIDIA. That removes the promoted-binding cause of the dark 16×16 tiles, which the 0.7.2 sync was exposed to.
- **Promoted-binding cache fixes:** snapshot expiry on GPU writes, exact overlap checks, no forced CBV copies from unrelated barriers.
- **CPU scheduling:** translator priority on demand (`LARP_THIN_PRIORITY`), early priority and `WORKER_QUANTUM=1`. Upstream measured −14% median p99 on a 6-core Ryzen; not measured here.
- **Streaming:** BCPack decode 2×, detile scratch pool to 16 MiB plus a livelock fix, `RwLock` mips with background compaction, heap teardown on its own thread.
- **Robustness:** `shader-replace/` integrity checks and SMT audio fixes.
- Not on this machine: the DirectStorage overflow workers (≤ 12 threads only).
- Off by default: DLSS 5 on all RTX cards.
- Not taken: 0.7.3's launcher (Tequila's launcher stays).

**Tests:** engine 2,064 passed, 0 failed.
- `v072_cache_compat.rs` pins Tequila's own translator and rule digests.
- Its `shipped_replacements` check expects VODKA's release DXC. With the Windows SDK DXC the outputs are byte-identical to a raw 0.7.2 build on this machine, so it is skipped here, as its header documents.

**Measurement:** the three-way bench (Tequila 0.3.0, this sync, raw VODKA 0.7.3) was prepared with draws-checked runs and cancelled at the user's request before any run. The sync stays off the default (§11 verdict); bench installs `install-v073port` and `install-vodka073` are ready.
