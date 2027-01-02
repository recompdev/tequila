# What the native version lacks of the classic one

State: Tequila v0.6.0 (`520ac57d`) with `native/` of the branch `native/gaps`, 24 December 2026. For the port, not for players. Read from the source
of both; what was tried on a card is said in [What was tried](#what-was-tried). The changelog line by line, with the reasons
for what stays out: [PARITY_FIXES.md](../../native/docs/PARITY_FIXES.md).

How it was made: every `LARP_*` and `TEQUILA_*` name in the sources of `crates/`, `apps/larp` and `launcher/src-tauri` was looked for in `native/crates`
(1212 names in the classic version: 303 are read by both, 909 by the classic one alone; 245 are native's own). Then every row of
`settings.ini`, every option of the launcher, and the patches of [native-patch-parity.md](native-patch-parity.md).

| Word | Meaning |
| --- | --- |
| same | it has the same effect |
| own way | the same end by other means, which that switch does not reach |
| not needed | the cause does not exist natively, or the switch does nothing in the classic version either |
| not taken | a trial that is off by default in the classic version |
| **differs** | there, with another default or bound |
| **missing** | not there |

Why something is not needed: **M** no console memory is emulated; **D** the engine's functions for views, tables, lists and queues are replaced;
**P** all programs are translated and compiled before play; **S** the engine's own functions for files, saves, sound or input are replaced;
**T** a tool of the developers.

## What is left

The first one is on by default in the classic version.

| What | Classic | Note |
| --- | --- | --- |
| Structures for rays are built beside other work, on the compute queue | `LARP_T4_P78_BUILDS`, **on** | speed: done, and off natively: they take 0.3 to 0.4 ms a frame there, and beside the graphics queue the frame was no shorter (24.86 ms against 24.95 at night, three runs and two). `LARP_T4_P78_BUILDS=1` asks for it |
| A way around a fault of NVIDIA's driver under Wine | `LARP_WINE_NO_SPARSE`, **on there** | cannot be had: the engine's memory is one tiled buffer natively. Native was never tried there |
| Hot functions of the engine written anew; trials of the clock, of spinning and ranks; data other than textures kept unpacked | off | not taken; why is in PARITY_FIXES.md |

What is there, but not the same by default:

| What | Classic | Native |
| --- | --- | --- |
| The interface's own plane at 3840x2160, `LARP_UI_PLANE_4K` | off | on: generated pictures and Frame Warp need the picture without it |
| The recording of the lighting cut in parts, `LARP_LIGHTING_SPLIT` | on | off: the longest job is first in line |
| Rank of the mixer's threads, `LARP_AUDIO_MMCSS` | as others | "Pro Audio" |
| Free room the unpacked textures leave on the disk, `LARP_KEEP_MIN_FREE_MB` | 4 GiB | 40 GiB |
| A draw whose pipeline is not there, `LARP_PIPELINE_WAIT_MS` | effects are left out for a while | in the world, graphics draws known to come again with the next frame share a wait budget of 8 ms per frame and are left out while their pipeline is still not there; other draws, compute and all before the world wait for it. `0` turns the budget off |

## settings.ini

The 124 rows of the classic version's F10 are the first 124 of native's, with the same key, label, variable, choices, default and place in the engine's
settings: `larp-game` has a test that compares the two tables. Native has more behind them. The classic table has three rows apart from these: `rr_mode`,
`rr_preset` and `exposure`. No renderer is ever connected to them there (`LIVE_PICTURE` is set by its tests alone), so they are not shown and do nothing.

| Keys | Native | Checked in |
| --- | --- | --- |
| `resolution`, `display_mode`, `sync_interval`, `frame_rate`, `scaling_mode`, `taa` (with "0" as jitter alone under an upscaler), `motion_blur*`, `gamma` | same | `settings/mod.rs`, `held.rs`, `shape.rs`, `scale.rs` |
| `hdr`, `hdr_peak_brightness`, `hdr_black_level`, `hdr_brightness`, `hdr_paper_white` | same | `settings/mod.rs`, `render/hdr.rs` |
| `upscaler`, `upscaler_mode`, `upscaler_sharpening`, `upscaler_sharpener` | same | `render/upscaler.rs`, `dlss.rs`, `fsr.rs`, `xess.rs`, `sharpen.rs` |
| `ray_reconstruction`, `beer_rr`, `neural_rendering`, `neural_rendering_scale` | same | `render/rr.rs`, `raw.rs`, `neural.rs` |
| `rr_mode` | not needed: no effect in the classic version either | `larp-hle/settings/menu.rs` |
| `rr_preset`, `exposure` | native's own: they work here | `render/rr.rs`, `laid.rs` |
| the engine's graphics settings (quality of shadows, light, water, trees and so on, some 80 rows) | same: put into the engine's block, with the same ones held where a value breaks the picture | `settings/mod.rs`, `held.rs`, `late.rs` |
| `frame_generation`, `frame_generator` | same: DLSS, FSR and XeSS; 3x and 4x of DLSS as the card, its driver and the player's unlocker allow, 5x and 6x with DLSS by itself on an RTX 50 and with ANR. Changed in play, not at the next start | `render/generate.rs`, `dlssg.rs`, `fsrfg.rs`, `xefg.rs`, `unlock.rs` |
| `reflex`, `frame_warp`, `frame_warp_reach` | same | `render/reflex.rs`, `warp.rs` |
| `depth_of_field`, `vignette`, `aim_vignette`, `dark_edges`, `heat_haze` | same, and at once: the classic version needs a new start for four of them | `engine/effects.rs` |
| `texture_detail`, `draw_scale`, `crowd_density`, `traffic_density`, `yellow_filter` | same | `engine/mod.rs`, `draw_distance.rs`, `crowds.rs`, `color_filter.rs` |
| `full_reflections` | same: three switches in the engine's table of reflection qualities, from the next start | `engine/ultra.rs` |
| `first_person`, `first_person_fov`, `rain_fix` | same | `engine/first_person.rs`, `view_angle.rs`, `rain.rs` |
| `panel_scale`, `panel_opacity`, `panel_corner`, `perf_alerts` | same | `panels/` |

## The launcher's options

The whole table is in [native-launcher-options.md](native-launcher-options.md). Everything it offers has its effect natively, but for these, which belong
to parts the native version does not have: `keptMipsMb`, `texturePolicy`, `quadPrewarm`, `rainBarriers`, `lazyPipelines`, `prepareMode` and `shaderReplace` (a
folder of translated programs).

## Around the game

| What | Native | Checked in |
| --- | --- | --- |
| How a run ended | same: the codes the launcher knows (1 not started, 3 crashed, the card's own when it was lost), and the reason in its log | `start.rs`, `render/crash.rs`, `larp-loader/crash.rs`, `launcher/src-tauri/src/process.rs` |
| Support bundle | same: the launcher adds native's logs | `launcher/src-tauri/src/support.rs` |
| Performance alerts | same | `panels/` |
| "Pipeline recovery" | not needed (P): in the classic version it only lets more threads compile | `larp-gpu/pipeline/make.rs` |
| A safe mode | not in either version. When native cannot start, the classic one does, and says why | `apps/larp/src/native.rs` |
| Mods (`.asi`, `.dll`, `winmm.dll` too) | same, and hooks of ours that some of them clash with are left out while one of those is loaded (`LARP_MODS_KEEP_JOB_HOOKS`, `LARP_MODS_DISABLE_JOB_HOOKS`). The script hook is native's only | `mods`, `engine/jobs.rs` |
| Folders beside `tequila.exe` (`dlss`, `fsr`, `xess`, `streamline`, `mfg`, `dlss-int8`, `ultrawide`) | same, from the folder `native` too | `render/libraries.rs` |
| Too large counts of indirect work | not needed (M): the classic version bounds counts its emulation may have written wrongly. More than 65,535 groups are cut into parts in both | `render/parts.rs` |
| Alerts, achievements, photo mode, language, saves | see [native-patch-parity.md](native-patch-parity.md) | |

## What was tried

On an RTX 4080 with driver 621.14 (Windows), by the tests of `tequila-pc`, in windows of their own and without the game: the generators of DLSS, FSR and
XeSS with the real files, 4x with the player's unlocker, Frame Warp by our programs, all 151 of the game's own programs compiled, presents with two to four
buffers, black bars. The INT8 package says `device_not_supported` there. Not tried anywhere: every rule for Radeon, Intel, RTX 50, laptops with two kinds
of cores, small cards.

## Switches only classic reads, one by one

219 of the 909.

### Picture

| Name | What it does | Native | | Checked in |
| --- | --- | --- | --- | --- |
| `LARP_RENODX`, `LARP_HDR_JOIN` and the 22 `LARP_HDR_*` of the grading | HDR10 with a grading of its own (tone curve, shadows, highlights, hue) | not needed | no effect in classic either: `hdr_join.rs` `HOST_WIRED` is false, and nothing hands the grading to a program. HDR itself and its four rows are the same | `larp-gpu/tonemap.rs`, `render/hdr.rs` |
| `LARP_VIGNETTE_RUNTIME` | the darker edges can be switched in play | same | natively always (`vignette`, `dark_edges`: "now"; classic: next start) | `engine/effects.rs` |
| `LARP_GI_ULTRA_RANGE` | how far Ultra global illumination reaches | not taken | a number to try out; the three ranges themselves are there | `engine/small.rs` |
| `LARP_STATIC_SAMPLER_BIAS` | sharper mips for the samplers inside the G-buffer programs | not taken | unset by default | `larp-gpu/pipeline/samplers.rs` |
| `LARP_SHARPEN_RCAS_TILE`, `LARP_NR_ENCODE_ONE_TAP` | the same picture with fewer samples | same | the first is off by default, the second on | `render/sharpen.rs`, `neural.rs` |
| `LARP_SAMPLER_ONE_TAP` | a certain sampler reads one texel instead of an anisotropic mean | not taken | off by default "until its pictures are compared" | `larp-gpu/sampler.rs` |
| `LARP_NR_ROOM_FIRST` | DLSS 5 stops first when a new size needs its memory | own way | the model goes when the card is over its room, comes back when there is enough | `render/neural.rs` |
| `LARP_RR_WATER`, `LARP_RR_CAMERA`, `LARP_RR_GBUFFER`, `LARP_RR_HIT`, `LARP_RR_TRANSLATION`, `LARP_RR_CUT_GUIDES`, `LARP_RR_FOLD_CLEAN`, `LARP_RR_HIT_ONE`, `LARP_RR_HIT_SHARED` | leave one part of Ray Reconstruction's inputs out | own way | the inputs are made by native's own passes; single parts cannot be left out | `render/rr.rs`, `rr_hit.rs` |
| `LARP_RR_RAW_SURFACES`, `LARP_RR_RAW_GLASS_ALBEDO`, `LARP_RR_RAW_FAULT`, `LARP_RR_RAW_STAMP_VERDICT`, `LARP_RR_RAW_STOCK_ONLY`, `LARP_RR_RAW_WORDS` | trials of "Max Ray Tracing" | own way | `beer_rr` itself is the same row | `render/raw.rs`, `raw_title.rs` |
| `LARP_RR_HOLD_FRAMES`, `LARP_RR_PREWARM_SR`, `LARP_DLSS_KEEP_SR` | what stands in for a picture Ray Reconstruction has no inputs for | same | the last clean picture for up to eight, then DLSS alone | `render/dlss.rs`, `rr.rs` |
| `LARP_LOW_MEMORY`, `LARP_DLSS_SR_IDLE_RELEASE`, `LARP_RR_PLAIN_AHEAD` | which of DLSS's two models stay in memory | own way | `KEEPS_BOTH` and `UNWANTED`; `LARP_RR_FORCE` is the same, as is `ray_reconstruction = force on` | `render/dlss.rs`, `rr.rs` |
| `LARP_FRAME_WARP_BACKEND`, `_EDGE_PAD`, `_FG_FIELD`, `_INPUT_DELAY_MS`, `_ORBIT`, `_PITCH`, `_TRACE`, `_WITH_FG` | Frame Warp | same | the same programs by default | `render/warp.rs` |

### Pace, latency, generated pictures

| Name | What it does | Native | | Checked in |
| --- | --- | --- | --- | --- |
| `LARP_XESS_FG` | how many pictures XeSS makes, from the launcher | same | by `frame_generator` and `frame_generation`, which the launcher takes it from | `settings/mod.rs`, `render/xefg.rs` |
| `LARP_REFLEX_FRAME_LIMIT`, `LARP_SL_REFLEX_LIMIT` | the driver keeps the frame limit instead of the game | same | both off by default | `render/reflex.rs` |
| `LARP_SMOOTH_FRAME_PACING`, `LARP_VSYNC_HOLD` | the least time between two ticks; a picture for each second refresh and so on | same | the first is off by default. The clock itself is the same (`LARP_FLIP_REBASE`, `LARP_ADAPTIVE_SPIN`) | `render/pace.rs`, `vblanks.rs` |
| `LARP_FRAME_CATCH_UP` | a trial with the clock | not taken | off by default, and its own comment advises against it | `larp-gpu/frame.rs` |
| `LARP_MENU_FG_PAUSE`, `LARP_MENU_PAINT_OFF_PRESENT` | no generated pictures under Tequila's menu | not needed | the menu is laid over each picture, generated ones too | `render/screen_generated.rs` |
| `LARP_FG_AHEAD`, `LARP_FG_ONLY_GENERATED`, `LARP_FG_PAIRS_IN_TURN`, `LARP_FG_SPIN_US`, `LARP_FG_HUDLESS_KEEP`, `LARP_HUDLESS_RING_GROWS`, `LARP_WARP_HUDLESS`, `LARP_SL_*` | how classic feeds Streamline | not needed | there is no Streamline: DLSS's generator is asked directly | `render/dlssg.rs` |

### Processor and engine

| Name | What it does | Native | | Checked in |
| --- | --- | --- | --- | --- |
| `LARP_ASYNC_COMPUTE`, `LARP_ONE_QUEUE` | the game's compute lists on a queue of their own (classic: on, one queue for all to look for faults) | own way | natively they always are where the engine puts them. The game's own `async_compute_enabled` decides whether it does, and is a row of the menu; it goes off with more than five recording threads, as in classic | `render/submit.rs`, `engine/order.rs` |
| `LARP_RECOMP`, `LARP_RECOMP_*` (13), `LARP_ANIM_LPT_PRIO`, `LARP_STREAM_BIT_TEST_OR` | some hot functions of the engine written anew | not taken | off by default, "surgical" trials; several of those functions (tables, constants, memory) are native's own anyway | `crates/larp-recomp` |
| `LARP_FAST_SCAN_4D9D9F0`, `LARP_FAST_TANF`, `LARP_RT_COLLECTOR_PREFETCH`, `LARP_ADAPTIVE_MIP_LIMITS`, `LARP_WATER_DISTURBER_ORDER` | small changes of the engine to try | not taken | all off by default, two of them "not bit-exact" | `apps/larp/title_opt.rs`, `run.rs`, `hooks.rs`, `larp-hle/water_order.rs` |
| `LARP_WAIT_SPIN_US`, `LARP_CS_SPIN_FLOOR`, `LARP_RECORD_PRIORITY`, `LARP_RECORD_POOL_FALLBACK` | how long threads look before they sleep; ranks | not taken | off by default. `LARP_CORES`, `LARP_TTAS_*`, `LARP_JOB_FUTEX`, `LARP_MAIN_PRIO` are the same | `larp-hle/modules/waits.rs`, `placement.rs` |
| `LARP_ALIAS_MAP_WHOLE` | the pool of the render targets is mapped at once, not page by page (1.4 to 2.6 s at a start) | not needed | M: a target is a texture of the card, nothing is mapped for it | `system/memory.rs` |
| `LARP_HITCH_MS` | from when on a long frame has a line in the log | same | | `render/slow.rs` |
| `LARP_LOCK_SHARD`, `LARP_OPT_FENCE_WAIT`, `LARP_SKIP_TITLE_CLWB` | locks and waits of classic's own hooks | not needed | D, M | `engine/tables.rs`, `render/submit.rs` |
| `LARP_PHASE_AWARE_SPIN`, `LARP_SYSDEP_RENDER_PARK` | how long a worker of the engine looks for work before it sleeps: longer in the first half of a frame | own way | one length for the whole frame, `LARP_PC_JOB_LOOK` | `apps/larp/thread_policy.rs`, `engine/jobs.rs` |
| `LARP_SMT_POLICY` | background threads on the efficiency cores | own way | `LARP_CORES`, `LARP_BG_ECORES` | `engine/placement.rs` |
| `LARP_LARGE_PAGES` | large pages for the program's own allocator, where Windows allows | the same | the allocator is mimalloc in both. On by itself where the account has the right to lock pages, which few have: never tried on a PC that has it | `larp-core/large_pages.rs` |
| `LARP_GUEST_LARGE_PAGES`, `LARP_XMEM_LAZY_COMMIT` | the console's memory | not needed | M | `larp-hle/modules/xmem.rs` |
| `LARP_VIEW_LIMIT`, `LARP_TITLE_SETTINGS` | a tool each | not needed | T | `apps/larp/main.rs` |
| `LARP_NO_MODS` | no mods are loaded | same | read by the shared `larp-modman` | `crates/larp-modman` |
| `LARP_TLS_ELIDE`, `LARP_TLS_KEEP_INDEX`, `LARP_TLS_LEGACY_47118ED` | how classic's loader gives the game its thread data | not needed | the program is made into a Windows program, which has it from Windows | `apps/larp/native` |

### Card, memory, disk

| Name | What it does | Native | | Checked in |
| --- | --- | --- | --- | --- |
| `LARP_VRAM_TRIM`, `LARP_COPY_ADMIT_RESERVE_MB`, `LARP_FIRST_LOAD_HEADROOM_MB`, `LARP_SMALL_CARD_HEADROOM`, `LARP_ALIAS_SHARE`, `LARP_PLACE_MOVE` | what classic gives back when the card is full | own way | `LARP_CARD_BUDGET_MB` takes any number here too; what is given back is decided in `render/pool.rs`, `given_back.rs` | `larp-gpu/cardmem.rs` |
| `LARP_KEPT_MIPS_MB`, `LARP_TEXTURE_POLICY`, `LARP_COMPACT_TEXTURES` and the others of `mips.rs` | classic's second place for texture levels | not needed | M: the engine's own streaming pool is as large as Tequila's (`LARP_STREAM_POOL_12G`, `_16G_CAP`) | `system/pool_size.rs`, `streamed.rs` |
| `LARP_KEEP_MIN_FREE_MB` | how much of the disk stays free | **differs** | unset, the unpacked textures leave 40 GiB and not 4, on purpose; the pipelines leave 4 as in classic. What is asked for, from 2 GiB on, counts for both | `system/saves.rs` (`stays`), `store.rs` (`LEAVES`) |
| `LARP_CACHE_MAX_GB` | a bound for shaders and pipelines on disk | not needed | no effect in classic either: `cache_space.rs` is called by nobody | `larp-gpu/cache_space.rs` |
| `LARP_DSTORAGE_STORE_ZLIB`, `LARP_DSTORAGE_ZLIB_CAP_MB`, `LARP_DSTORAGE_CACHE_CHECK` | other data than textures kept unpacked on the disk | not taken | off by default: writing it costs more time than unpacking it again | `larp-hle/modules/dstorage/store.rs`, `system/store.rs` |
| `LARP_DSTORAGE_SHIELD`, `_PREFETCH`, `_BARRIER_PRIO`, `_LOW_IO_PRIO`, `LARP_INFLATE_CACHE_MB` | rank of what a frame waits for, reading ahead, order, data kept unpacked in memory | same | the last but one is off by default | `system/shield.rs`, `ahead.rs`, `reads.rs`, `quiet.rs`, `warm.rs` |
| `LARP_DSTORAGE_*` (the others), `LARP_INFLATE`, `LARP_INFLATE_*` | threads and trials of classic's DirectStorage | not needed | S: `system/reads.rs` has its own threads | `system/reads.rs`, `streams.rs` |
| `LARP_RESIDENCY_PRIORITY` | targets stay on the card first | same | always | `render/pool.rs` |
| `LARP_DRIVER_CACHE_TRIM`, `_AFTER_STARTUP`, `_PRESSURE`, `_WARM` | memory of the driver's shader cache | own way | `forget` and `wake` | `render/driver.rs` |
| `LARP_RTAS_COPY_BARRIER`, `LARP_VIEW_AGE` | ways around faults under Wine and Proton | not needed | nobody asks for them in classic either | `larp-gpu/vendor.rs` |
| `LARP_WINE_NO_SPARSE` | the same | cannot be had | native was never tried there; its renderer needs tiled resources | `larp-gpu/sparse.rs`, `vendor.rs` |
| `LARP_RT` | `off`: rays find nothing | own way | `ray_tracing = off` (`LARP_RAY_TRACING`); the launcher always gives `hardware` | `render/light.rs` |
| `LARP_DROP_UNBUILT_RT`, `LARP_RT_FULL_TLAS` | structures for rays that were never built, on Radeon | not needed | such a one is replaced by an empty one that is built | `render/rays.rs`, `structures.rs` |
| `LARP_WARP` | the software card, for tests | not needed | T | `larp-gpu/pipeline/created.rs` |

### Programs of the card

| Name | What it does | Native | | Checked in |
| --- | --- | --- | --- | --- |
| `LARP_PIPELINE_RECOVERY`, `LARP_LAZY_PIPELINES`, `LARP_QUAD_PREWARM`, `LARP_WAIT_PIPELINES` and the others of `make.rs` | who compiles what, and when, while the game runs | not needed | P: all of it is made before play, and a draw waits for what is missing (shadows too: `LARP_SHADOW_WAIT`), but for those the frame's budget may leave out (`LARP_PIPELINE_WAIT_MS`) | `render/pipelines.rs`, `prepare.rs` |
| `LARP_PIPELINE_WORKERS`, `LARP_IN_PLAY_WORKERS` with their older names, `LARP_PIPELINE_BANNER` | with how many threads, and whether play says so | same | | `render/pipelines.rs`, `panels/building.rs` |
| `LARP_MERGED_GROUPS`, `LARP_REPLACE_TSRV_BUNDLE` | which of our programs stand in for two of the game's | own way | settled when the pack is made; `LARP_SHADER_REPLACE=0` and `_SKIP` take ours out | `render/theirs.rs` |

### Sound and input

| Name | What it does | Native | | Checked in |
| --- | --- | --- | --- | --- |
| `LARP_AUDIO_DEVICE_MS` | how far ahead the device plays | not needed | no effect in classic either: the engine plays through `ISpatialAudioClient` | `tequila-sound` |
| `LARP_XMA_HOLD_MS`, `LARP_XMA_REFILL`, `LARP_AUDIO_ASYNC`, `LARP_AUDIO_LOGICAL_CAP`, `LARP_APU_AHEAD`, `LARP_OPUS`, `LARP_NATIVE_OPUS`, `LARP_ASYNC_OPUS`, `LARP_DSP_SIMD`, `LARP_AUDIO_TIMING` | how classic divides the work of the console's sound chip | not needed | S | `tequila-sound/crew.rs` |
| `LARP_DS_TRIGGER_RUMBLE` | `wall`: another way for the triggers to shake | not needed | no effect in this build of classic either | `larp-hle/modules/gameinput/playstation.rs` |
| `LARP_KEYS_ON_EVENT` | a key counts when its message comes | not needed | natively they do | `tequila-input/keys.rs` |

## Switches only classic reads, by area

The other 690. What a file's switches are for stands at its head; the reason is the same for all of an area.

### Tests and tools: 155

Not needed (**T**): what somebody looks for faults or measures with: tests, captures, replays, logs, counters. Native has its own (`LARP_SCENE`, `LARP_PC_RENDER_*`, `TEQUILA_TEST_*`, `render/slow.rs`, `render/crash.rs`).

* `apps/larp/build.rs`: TEQUILA_NATIVE_DIR TEQUILA_NATIVE_LIST
* `apps/larp/native/follow.rs`: TEQUILA_TEST_ASKS
* `apps/larp/native/list.rs`: LIST_AGAINST LIST_FROM LIST_OUT
* `apps/larp/run.rs`: PSO_CACHE_VERIFY
* `apps/larp/title_opt.rs`: PRIORITY_SCAN_TEST_IMAGE RT_COLLECTOR_TEST_IMAGE TITLE_OPT_TEST_IMAGE
* `apps/larp/translate/prepare.rs`: PREPARE_STALL_S
* `larp-core/logging.rs`: TEST_LOG_FLUSH
* `larp-core/phase.rs`: GANTT_FRAME LIGHTING_PARITY PHASE_LOG TEST_PHASE_CHILD
* `larp-gpu/abtest.rs`: AB ANY X Y
* `larp-gpu/aftermath.rs`: AFTERMATH AFTERMATH_PATH
* `larp-gpu/askwhy.rs`: ASK_WHY
* `larp-gpu/capture.rs`: CAPTURE_SCENE DUMP_DRAW_BYTES DUMP_TARGETS (the other `CAPTURE` names work: `render/capture.rs`)
* `larp-gpu/cardmem.rs`: TEST_DEDICATED_MB
* `larp-gpu/cardmem/placeline.rs`: LOG_STREAM_PRESSURE
* `larp-gpu/cardzones.rs`: CARD_TIMES_KINDS CARD_TIMES_SLOW SHADER_NAMES
* `larp-gpu/culltrace.rs`: CULL_TRACE
* `larp-gpu/cutlog.rs`: CUT_LOG
* `larp-gpu/descriptor/setnames.rs`: VIEW_SHAPES VIEW_SHAPES_FRAMES
* `larp-gpu/dlss.rs`: DLSS_LOG TEST_UPSCALER_PROFILES DLSS_JITTER
* `larp-gpu/dlss/colour_check.rs`: DLSS_COLOUR_CHECK
* `larp-gpu/draw.rs`: HEAP_PASS_TRACE_MS
* `larp-gpu/fence/waits.rs`: LOG_FENCE_WAITS
* `larp-gpu/finals.rs`: STREAMED_FINAL_CHECK WCHEAP_FINAL_CHECK
* `larp-gpu/heapfeed.rs`: HEAP_CHECK
* `larp-gpu/host.rs`: ASYNC_METER CARD_CLOCK D3D12_GBV FRAME_BENCH FRAME_REPORTS GPU_TIMING NAME_OBJECTS NOTE_BUFFERS
* `larp-gpu/host/cardwait.rs`: CARD_WAIT CARD_WAIT_BOUND_S
* `larp-gpu/host/slow_submit.rs`: SLOW_SUBMIT_MS
* `larp-gpu/hostmem.rs`: MEM_LOG
* `larp-gpu/kernelcalls.rs`: KERNEL_ZONES
* `larp-gpu/list/thin.rs`: THIN_TRACE_MS
* `larp-gpu/mips/trace.rs`: MIP_TRACE
* `larp-gpu/passrec.rs`: RECORD RECORD_BACKLOG_MB RECORD_CHUNK_MB RECORD_CONSTANTS RECORD_COPIES RECORD_CROP RECORD_DEPTH RECORD_FIRST RECORD_FLASH
  RECORD_POOL_MB RECORD_RING_MB RECORD_TOGGLE_GB
* `larp-gpu/pickwatch.rs`: WATCH_PICKS
* `larp-gpu/pipeline/cache_hardware.rs`: TEST_COMPUTE_CONTAINER
* `larp-gpu/pipeline/disk.rs`: TEST_BLOB_DISK_SWITCHES
* `larp-gpu/pipeline/gfx_canon.rs`: ROOT_AUDIT_DIR
* `larp-gpu/pipeline/host.rs`: PSO_BIND_TRACE_US
* `larp-gpu/pipeline/manifest.rs`: ALLOCATOR_RETIRE_UNKNOWN CAPTUREX CAPTURE_UNKNOWN CAPTURE_WORLD_UNKNOWN DS_UNKNOWN FLIP_REBASE_UNKNOWN
  FRAME_RATE_UNKNOWN FSR_PATH_EXTRA INPUT_SCRIPT_2 LOG_ MEM_LOG_UNKNOWN MIXER_CADENCE MIXER_CADENCE_UNKNOWN PIPELINE_BLOBS PIPELINE_RECOVERY_UNKNOWN
  PRELOADX PRELOAD_ PRELOAD_FLUSH_S RECOMP_ REPLAY_UNKNOWN SEND_AS_PREPARED_UNKNOWN SWAP_BUFFERS_UNKNOWN TABLE_REPLAY_UNKNOWN VIEW_STRIPES_EXTRA
  WARM_MANIFEST X1 XMEM_LAZY_COMMIT_UNKNOWN
* `larp-gpu/pipeline/meshtrim.rs`: TEST_MESH_PAIRS
* `larp-gpu/pix.rs`: PIX
* `larp-gpu/regions.rs`: ALIAS_POOL_DUMP
* `larp-gpu/rr/gbuffer.rs`: RR_PROBE RR_PROBE_DIR
* `larp-gpu/rrraw.rs`: TEST_RR_RAW_BOOT_RAYS
* `larp-gpu/rrraw/guides/surfaces.rs`: TEST_RR_RAW_SURFACE_SEQUENCE
* `larp-gpu/rrraw/state.rs`: TEST_RR_RAW_BOOT_WORDS
* `larp-gpu/rtmiss.rs`: RT_MISS_TRACE
* `larp-gpu/sharpen/replay.rs`: REPLAY_CAPTURE REPLAY_LIVE
* `larp-gpu/sharpen/replay/record.rs`: REPLAY_AFTER
* `larp-gpu/shown.rs`: SHOWN_TIMES
* `larp-gpu/stall.rs`: HITCH_STACKS TEST_STALL_LEASE_CHILD
* `larp-gpu/stall/ticks.rs`: LOG_TICKS
* `larp-gpu/tablefill/replay.rs`: TABLE_REPLAY_AFTER TABLE_REPLAY_CAPTURE
* `larp-gpu/texevents.rs`: TEXEVENTS_WAIT_LOG
* `larp-gpu/tonemap.rs`: TEST_LIVE_TONEMAP
* `larp-gpu/uber_dump.rs`: UBER_DUMP
* `larp-gpu/w4.rs`: W4_STATS
* `larp-hle/modules/dstorage.rs`: TEST_DSTORAGE_COLD_BCPACK
* `larp-hle/modules/dstorage/inflate_cache.rs`: TEST_DSTORAGE_PRESSURE TEST_INFLATE_PARKED TEST_INFLATE_SHARED TEST_INFLATE_SPARES
* `larp-hle/modules/gameinput.rs`: TEST_ALERT_KEY_MENU TEST_PAD_QUICK_MENU
* `larp-hle/modules/gameinput/haptics.rs`: TEST_CONTROLLER_FEEDBACK TEST_PAD_ROUTE
* `larp-hle/modules/gameinput/mnk.rs`: TEST_BRACKET_STEPS
* `larp-hle/modules/xgameui.rs`: TEST_ACHIEVEMENT_UI
* `larp-hle/modules/xuser.rs`: TEST_ACHIEVEMENT_TOKEN
* `larp-hle/repairguard.rs`: TEST_REPAIR_MS
* `larp-hle/settings.rs`: TEST_PANEL_SCALE TEST_PERF_ALERTS
* `larp-hle/settings/menu.rs`: TEST_F10_UPSCALER TEST_PAD_CONTROLS TEST_QUALITY_RESTART TEST_REBIND_ESCAPE TEST_VISUAL_MENU
* `larp-loader/tls.rs`: TEST_SCARLETT_EXE
* `larp-tracy/slow.rs`: SLOW_ZONES SLOW_ZONES_US

### The translator: 177

Same: `crates/larp-shader` makes the pack too (`crates/larp-pack`), with the same defaults, and its switches are part of the pack's digest: set while the pack is made they count, in play they do not. One difference: of the card the pack is told only NVIDIA, AMD and the wave size; classic also knows RDNA 2, RX 9000, Blackwell and Wine.

* `apps/larp/translate.rs`: EMIT_DUMP HOST_MAX_WAVE HOST_NATIVE_16BIT HOST_NVIDIA WORKER_STACK_MB
* `larp-gpu/uber_guard.rs`: UBER_PREDICATE_CBV
* `larp-shader/emit/abi.rs`: BUNDLE_TABLE_SRVS COMPACT_TABLES PROMOTE_SAMPLERS PROMOTE_TABLE_UAVS UNIFIED_ABI_PLANNER
* `larp-shader/emit/bitcode.rs`: JOIN_EDGES
* `larp-shader/emit/bitcode/d2.rs`: D2_OPT
* `larp-shader/emit/bitcode/lds_preload.rs`: LDS_PRELOAD
* `larp-shader/emit/bitcode/load_vec.rs`: E3_LOAD_VEC_WIDE LOAD_VEC_ALIGN LOAD_VEC_CLAMP LOAD_VEC_MIXED LOAD_VEC_STALE TEST_RAW_CHILD TEST_WIDE_CHILD
* `larp-shader/emit/bitcode/loops.rs`: LOOP_SHAPE LOOP_SHAPE_DEMOTE LOOP_SHAPE_OFF
* `larp-shader/emit/bitcode/mesh_fold.rs`: MESH_FOLD
* `larp-shader/emit/bitcode/opt.rs`: ABI_WIDE_LOADS ADA_FEEDBACK AUDIT_ADA AUDIT_DIR AUDIT_MAX_WAVE AUDIT_OUT BINDLESS_WIDE DEAD_CHAN_NARROW
  E3_DEMAND_SINK EXACT_VIEW_ID EXEC_CLEANUP EXEC_EDGES FORWARD_RAW_LANES GFX10_IDIOMS GFX_REG_OPT HALF_INDEX INPUT_CASTS LEGACY_MUL_FAST LICM_CBUF
  LOCAL_INPUTS MATERIAL_READS NEXTGEN_CODEGEN REMATERIALIZE SCHED_LOADS SHADER_SINK_LCA SHADOW_CS_RELIEF W32_PRESSURE_HOIST W32_PRESSURE_V2 W4_CLIFF
  WAVE32_INTRINSICS WAVE_UNIFORM_OPT
* `larp-shader/emit/bitcode/opt/bitcode_passes.rs`: BITCODE_PASSES W11C_DXIL_OPT
* `larp-shader/emit/bitcode/opt/bounded_loops.rs`: BOUNDED_LOOPS
* `larp-shader/emit/bitcode/opt/cbv_remat.rs`: SHADER_TUNE_JSON TEST_CLIFF_CHILD W32_CBV_REMAT
* `larp-shader/emit/bitcode/opt/flm3.rs`: FLM3
* `larp-shader/emit/bitcode/opt/gfx_flow.rs`: GFX_FLOW
* `larp-shader/emit/bitcode/opt/guarded.rs`: LIGHTING_GATES LOOP_LIGHTING_GATES PIXEL_WAVE_SKIP PS_UNIFORM_SKIP WAVE_FAST_SKIP
* `larp-shader/emit/bitcode/opt/guarded_facts.rs`: GUARDED_FACTS
* `larp-shader/emit/bitcode/opt/half_lanes.rs`: HALF_LANES
* `larp-shader/emit/bitcode/opt/lanes.rs`: DEDUP_QUAD_LANES
* `larp-shader/emit/bitcode/opt/mesh_fold_v2.rs`: E3_MESH_FOLD_DYN MESH_GUARD_MERGE
* `larp-shader/emit/bitcode/opt/widen.rs`: WIDEN_32_GROUPS
* `larp-shader/emit/bitcode/pass.rs`: FIXED_LDS_STORES OPT_BISECT PASS_STATS PRINT_AFTER UNREAD_QUERY_STATE_DROP VERIFY WAVE_SCALAR_TESTS
* `larp-shader/emit/bitcode/reuse.rs`: REUSE_OPT
* `larp-shader/emit/bitcode/structural.rs`: T253_BYPASS
* `larp-shader/emit/bitcode/uniform_analysis.rs`: UNIFORM_ANALYSIS
* `larp-shader/emit/buffer_tests.rs`: DXIL
* `larp-shader/emit/by_hash.rs`: CLASSIFIER_UINT CUBE_ARRAYS HAIR_SHADOWS LMB_TUNE_PROFILES LOCAL_WAVE_BODY OWN_LIGHT_WALKS ROAD_GRADIENTS RR_RT_BLEND
  RT_OPAQUE SHADER_PROFILES SUN_TILE_PACK TILED_SHADOWS TILED_SHADOWS_OPEN WATER_TAPS WHOLE_PLACES
* `larp-shader/emit/by_hash/tune_table.rs`: E3_NATIVE_F16_EXT TEST_JSON_RULES TEST_STATIC_TUNE_MODE
* `larp-shader/emit/exchanges.rs`: EXCHANGE_GATHER
* `larp-shader/emit/f16native.rs`: F16_EXPAND F16_NATIVE
* `larp-shader/emit/hdr_join.rs`: HDR_TEST_CORPUS HDR_TEST_MODE
* `larp-shader/emit/interphigh.rs`: INTERP_HIGH_HALF
* `larp-shader/emit/lower.rs`: BOUNDED_ROOT_BYTES BVH_FENCES COHERENT_VIEWS DECAL_FINITE_MATH FINITE_BLOOM GUARD_EXITS HEAP_FIRST_LANE HOST_FLOAT
  JOINED_TABLES LDS_SCAN LOCAL_LANE_READS LOOP_EXIT MESH_THREAD_BOUNDS PACKED_SHIFTS PINGPONG_EXCHANGE PLAIN_INTS PROMOTED_ROW_ZERO PROMOTE_BINDINGS
  PROMOTE_CBVS PROMOTE_SRVS PROMOTE_TABLE_SRVS ROOT_BUDGET_GUARD SOUND_LEGACY_MULS STAGE_WEIGHTS UNIFORM_FIRST_LANE VS_ROOT_PACK
* `larp-shader/emit/lower/perm.rs`: PERM_SHORT
* `larp-shader/emit/lower/rr_raw.rs`: CORPUS_DXBC_DIR RR_RAW_REQUIRE SHADER_OPT
* `larp-shader/emit/meshexact.rs`: MESH_EXACT
* `larp-shader/emit/mod.rs`: AMD_FAST_FP E3_FMAD_CONTRACT E3_UNIFORM_VIEWID F16_SSA F1_FAST_SCAN FLAT_TABLE_ULDC GFX_STATIC_SAMPLER_ROOT GFX_ULDC_S3
  KILLS_GO_ON LOOP_REPORT MESH_EDGE_FLAGS NATIVE_F16 NO_LIVE_QUADS NV_UNIFORM_SIZE_VIEW PROMO_CBV_ULDC SHADER_LOOP_LIMIT SITES_LOCAL_ONLY W4_BYTE_LOOP
  W4_EARLY_COUNTS W4_TABLE_SPAN
* `larp-shader/emit/postfx.rs`: TEST_HEATHAZE_DIR
* `larp-shader/emit/shader.rs`: EARLY_DEPTH_RECOVER
* `larp-shader/emit/shader/nonuniform.rs`: HEAP_NONUNIFORM
* `larp-shader/emit/sites.rs`: SITES_DERIVE
* `larp-shader/emit/sites/derive.rs`: SITES_DERIVE_ALL_OUTPUTS SITES_DERIVE_DUMP SITES_DERIVE_DUMP_AFTER SITES_DERIVE_WHY SITES_WRITE_LISTED
* `larp-shader/emit/sites/local.rs`: SITES_LOCAL SITES_WRITE TEST_LOCAL_SITES
* `larp-shader/emit/tile_balance.rs`: TILE_BALANCE_CLAMP
* `larp-shader/lib.rs`: PAIRED_SHADOWS PROMOTED_CBV_SHIFT
* `larp-shader/tests/sort_ray_tiles.rs`: TEST_LDS_RACE_DIR

### Pipelines: 24

Not needed (**P**): root signatures, variants and files of pipelines that classic makes while the game runs.

* `apps/larp/run.rs`: PSO_CACHE
* `larp-gpu/pipeline.rs`: PROMOTED_CBV_BOUNDS QUAD_PREWARM SHADER_SAVE SHED_DXIL SKIP_PIPELINES
* `larp-gpu/pipeline/catalog.rs`: CATALOG_MMAP
* `larp-gpu/pipeline/created.rs`: COLD_PSO_AFTER_S DRAWN_KEEP_RUNS
* `larp-gpu/pipeline/cs_canon.rs`: CS_CANON_ROOT CS_S23_SINGLE_BANK CS_SINGLE_ROOT
* `larp-gpu/pipeline/disk.rs`: PACKFILE_CACHE
* `larp-gpu/pipeline/dual.rs`: UBER_PRECOMPILED_DIR
* `larp-gpu/pipeline/gfx_canon.rs`: GFX_UNIFIED_ROOT
* `larp-gpu/pipeline/host.rs`: PASS_METADATA PSO_FIRST_BIND_LOCK
* `larp-gpu/pipeline/meshtrim.rs`: MESH_TRIM
* `larp-gpu/pipeline/repeats.rs`: CREATE_REPEATS
* `larp-gpu/shader_links.rs`: LINK_CACHE
* `larp-gpu/uber_spec.rs`: UBER_CONSTS_MIN_DRAWS UBER_CONSTS_SPEC UBER_MAX_WORDS_PER_HASH UBER_SINGLE_WORD_ONLY

### Descriptors and draws: 138

Not needed (**D**): what classic does to follow the console's descriptor tables and to bind them quickly. Natively the engine's functions for views and tables are replaced (`render/engine.rs`, `space.rs`, `views.rs`) and a draw binds what is there.

* `larp-gpu/allocators.rs`: ALLOCATOR_AFFINE ALLOCATOR_LAZY_RESET ALLOCATOR_POOL_OPT ALLOCATOR_RESETS ALLOCATOR_RETIRE COMMAND_MEMORY_AHEAD
* `larp-gpu/barriers.rs`: ASYNC_SCHED_OPT BARRIER_MERGE COALESCE_LIST_BARRIERS COALESCE_MIXED_BARRIERS COALESCE_REPEAT_BARRIERS COPYBACK_OPT
  DISCARD_ZERO LIST_START_DEDUP PLANE_RANGES S3_FAST_CLEAR TRANSITION_RUNS TWIN_COALESCE TWIN_FAST TWIN_SCOPED
* `larp-gpu/descriptor.rs`: COPIED_VIEW_REMAKE DESCRIPTOR_COARSE_STRIPES OWNERLESS_VIEWS V2_DESC_FAST
* `larp-gpu/descriptor/host.rs`: COPY_MEMO HEAP_SLOT_FOLLOW UNCAPPED_VIEWS
* `larp-gpu/descriptor/lent.rs`: DESC_HOLD DESC_LEND
* `larp-gpu/descriptor/room.rs`: DESC_WAIT_MS
* `larp-gpu/descriptor/stage.rs`: BUFFER_SEQ_ISOLATE ENTRY_BUSY_DIRECT STAGE_FAST STAND_PREFETCH STRIPED_SWEEP VIEW_IDLE_FRAMES VIEW_IDLE_VRAM
* `larp-gpu/draw.rs`: ARRAY_VIEWS BUNDLE_RECORD_CACHE BUNDLE_RUNS BUNDLE_SUBRANGES CARRY_STREAM_ISOLATE DEPTH_READ_STICKY DRAW_BORROW_FED
  DRAW_BYTE_VIEWS_CACHE DRAW_FAST_BINDINGS FAST_BIND FAST_HEAP_PASS HEAP_HELD_SNAP HEAP_PASS_DEFER_WAIT HEAP_PASS_HELP IA_DEDUP
  OPT_FAST_HEAP_TABLES PARALLEL_HEAP_PASS PROMOTED_SPLIT_GEN PROMOTED_STAGE_CACHE STAGED_MEMO TABLE_MEMO TRANSIENT_KEEP_ON_STREAM
  TRANSIENT_TABLE_CACHE VB_SLOT_DIRTY VIEW_CACHE_HOST_KEY WINDOW_FENCE
* `larp-gpu/hairtables.rs`: HAIR_SNAPSHOT
* `larp-gpu/list.rs`: IDLE_INDIRECT_CAP_MB
* `larp-gpu/list/thin.rs`: BURST_PROMOTE DEFER_LISTS THIN_BACKLOG THIN_CORES THIN_EARLY_LARGE THIN_EARLY_PRIORITY THIN_LARGEST_FIRST THIN_PRIORITY
  THIN_PRIORITY_HOLD THIN_QUANTUM THIN_STREAM_YIELD THIN_TAIL_BOOST THIN_TAKEOVER THIN_TAKEOVER_SLOW THIN_THREADS THIN_WAIT_HELP
* `larp-gpu/list/v2_bind.rs`: V2_BIND_DEDUP
* `larp-gpu/perf_flags.rs`: ASYNC_RESIDENT BARRIERS_SORTED_RT BIND_PLAN CONSTANTS_ONCE CONST_RAW_SRV_CACHE COPY_BATCH_BARRIERS DEEP_BARRIERS
  DESC_BATCH_32 DESC_SHAPE_FAST ENDED_VIEW_SWEEP FAST_VALUE_WATCH HEAPFEED_FAST HEAPFEED_SHARD_INFLIGHT HEAP_GROW_ONE HEAP_PASS_CLAIM
  HOST_BOUNDED_REAP HOST_OFFLOCK_PREP NATIVE_FENCE_WAIT NEAR_BASE_TARGET OPT_COPY_BATCH OPT_RELEASE_HELD PLACED_WORDS_FAST PLANE_MAIN_HEAP
  PROMOTED_SRV_EXACT PROMO_FAST_USE_AT RT_FAST_BUILD_TLAS RT_FAST_READ RT_LEAN_BARRIERS RT_LIVE_CACHE RT_LIVE_CHUNKED RT_PARALLEL_BLAS
  RT_TRANSIENT_POOL SINGLE_READ_STAND STORE_PROVENANCE TWIN_ASKED_GATE TWIN_GIVE_LATE TWIN_LEDGER UPLOAD_ARENA_AHEAD UPLOAD_ARENA_SHARED
  UPLOAD_HEAP_RETAIN UPLOAD_POOL WDDM_BATCH
* `larp-gpu/queue.rs`: HELD_RUN_MERGE
* `larp-gpu/renderopt.rs`: DESCRIPTOR_STRIPES OPT_VIEW_MIRROR VIEW_STRIPES
* `larp-gpu/resource.rs`: PLACED_DROP_EVICT PLACED_RECLAIM PLACED_UNMAP_EVICT
* `larp-gpu/resource/texture_at_cache.rs`: TEXTURE_AT_CACHE
* `larp-gpu/slotfree.rs`: RESET_LET_GO
* `larp-gpu/w4.rs`: W4_GUEST_READ_FAST W4_MEMO_V2 W4_PLACED_SRV_CACHE W4_STAGE_ELIDE

### Rays: 23

Not needed (**D**): how classic finds, builds and keeps structures. Natively: `render/rays.rs`, `structures.rs`, `scratch` in them.

* `larp-gpu/bvh.rs`: GATHER_BARRIERS
* `larp-gpu/perf_flags.rs`: RT_PREFER_STATIC_TRACE
* `larp-gpu/rt.rs`: RT_BARRIER_COALESCE RT_BATCH_COPIES RT_BATCH_OPT RT_COMPACT_MOST RT_COMPACT_PREBUILT RT_COMPILE_AHEAD RT_PARALLEL RT_POSITIONS_MB
  RT_SPARE_SLABS RT_TL_REFIT RT_TL_REFIT_EVERY V2_NARROW_RT_BARRIERS RT_FAST_TRACE
* `larp-gpu/rt/opt.rs`: OPT_RT_KEPT_PLACE OPT_RT_LIVE_LEAN OPT_RT_NO_POSITIONS OPT_RT_ONE_READ OPT_RT_PREBUILD_MEMO OPT_RT_SAID_LOCAL
* `larp-gpu/rt/scratch.rs`: RT_RECORD_SCRATCH
* `larp-gpu/t4.rs`: T4_P78_BUILDS

### Memory: 125

Not needed (**M**): copies of the console's memory on the card, and what keeps the two alike. Natively there is one memory: `render/pool.rs`, `buffers.rs`, `textures.rs`.

* `larp-gpu/bubbles.rs`: BUDGET_ZERO_AT_CLOSE
* `larp-gpu/bufahead.rs`: BUFFER_AHEAD BUFFER_AHEAD_FRAME_MB BUFFER_AHEAD_FRAME_N BUFFER_AHEAD_IDLE_MB BUFFER_AHEAD_LEAD_MS BUFFER_AHEAD_SKIP_MADE
* `larp-gpu/bufobj.rs`: OBJECT_DIRECT OBJECT_ONCE OBJECT_SLAB
* `larp-gpu/card_pool.rs`: CARD_POOL
* `larp-gpu/coldtargets.rs`: COLD_TARGETS
* `larp-gpu/copyback.rs`: COPYBACK_INLINE
* `larp-gpu/copyback/staged.rs`: COPYBACK_STAGED
* `larp-gpu/copyslab.rs`: COPY_SLABS COPY_SLABS_MB ONE_MAKER
* `larp-gpu/depthahead.rs`: DEPTH_COPIES_AHEAD
* `larp-gpu/depthmem.rs`: DEPTH_MEMORY_AHEAD
* `larp-gpu/detile_gpu.rs`: GPU_DETILE GPU_DETILE_SCRATCH_AMPLE
* `larp-gpu/directslab.rs`: DIRECT_SLAB SLAB_AHEAD
* `larp-gpu/heapahead.rs`: HEAP_AHEAD
* `larp-gpu/heapfeed.rs`: HEAPFEED_COALESCE HEAPFEED_SMALL_MAX HEAP_COALESCE HEAP_DIRECT_STRIPES HEAP_FAST_DRAIN HEAP_GAP HEAP_MISSED_AGAIN
  HEAP_RECOVER HEAP_SCATTER OPT_FEED_UNLOCKED
* `larp-gpu/heapfeed/direct.rs`: CUT_WAKE HEAP_DIRECT HEAP_DIRECT_LINES HEAP_DIRECT_POST_CUT HEAP_DIRECT_SHARDED
* `larp-gpu/heapfeed/fastcopy.rs`: HEAPFEED_FAST_COPY HEAPFEED_FAST_COPY_MIN HEAPFEED_FAST_COPY_SPIN_US HEAPFEED_FAST_COPY_THREADS
* `larp-gpu/heapfeed/keep.rs`: OPT_FEED_KEEP_UPLOAD
* `larp-gpu/heaps.rs`: CARD_HEAPS_FIT CARD_HEAP_MB CARD_HEAP_PREFILL CARD_MAPPED_HEAPS PC_HEAPS_QUICK RT_HEAP_BORROW RT_HEAP_LEND RT_SLAB_HEAPS
* `larp-gpu/keptagain.rs`: KEPT_AGAIN
* `larp-gpu/ownedslab.rs`: COPY_SLAB COPY_SLAB_BINS COPY_SLAB_BUDGET COPY_SLAB_REUSE SHADOW_SLABS SLAB_REUSE
* `larp-gpu/pager.rs`: ARENA_KEEP PAGER_BG_DECOMMIT REFUSAL_PARK STREAM_KEEP_COMMIT
* `larp-gpu/pieces.rs`: GEOMETRY_CHUNK_MB LOD2_GUARD PIECES_FALL_BACK PIECES_READ_IN_PLACE
* `larp-gpu/poolheap.rs`: ALIAS_HDR_PAIRS ALIAS_LET_GO ALIAS_OVERLAP_LIMIT ALIAS_OWN ALIAS_RR_GUIDES ALIAS_SHARE_MIN ALIAS_TILED ALIAS_WHOLE
  DEFER_POOL_RESET POOL_CLEARABLE_UAV_RTV POOL_PACK RESIDENCY_ALIAS_POOL UHD_PACK
* `larp-gpu/residency.rs`: BUFFER_COPY_UNGATED RESIDENCY_RECLAIM
* `larp-gpu/safecopy.rs`: SAFECOPY_SSE2_CUTOFF SAFECOPY_VEX128
* `larp-gpu/shadow.rs`: OFF_GRID_VIEWS PC_COPIES SHADOW_DYNAMIC_COPY SHADOW_RADIX SHADOW_RCU SHADOW_UNMAP_DROP UNLOCK_COPY_OFFLOCK WIDE_PIN
* `larp-gpu/shadow/cold_skip.rs`: COLD_SKIP WATCH_PRUNE
* `larp-gpu/shadow/objdirect.rs`: OBJECT_BLOCKS
* `larp-gpu/shadow/objdirect/watched.rs`: OBJECT_WATCH
* `larp-gpu/shadow/wide_small.rs`: WIDE_SMALL
* `larp-gpu/sparse.rs`: RT_WHOLE
* `larp-gpu/staging.rs`: UPLOAD_TAILS
* `larp-gpu/texevents.rs`: BATCH_REMAKE BINK_POOL FILLED_LEVELS OBJECT_DEDUP TEXEVENTS_DEFER_BLOCKED TEXEVENTS_ISOLATED_TEST TEXEVENTS_OURS_ASYNC
  TEXEVENT_THREADS TEX_UPLOAD_BOUND_MB
* `larp-gpu/texheap.rs`: TEXHEAP_AHEAD TEXHEAP_FAST_SEARCH TEXTURE_ALLOC_INFO_CACHE TEX_BLOCK_MB
* `larp-gpu/texslab.rs`: TEXTURE_READY TEXTURE_SLAB
* `larp-gpu/texture.rs`: ALIAS_DIRECT
* `larp-gpu/untile_sw4kb.rs`: GPU_UNTILE_SW4KB
* `larp-gpu/watch.rs`: DIRTY_4K EPOCH_SHIFT GAP_WAIT_ALL GUARD_HOT LIGHT_REFRESH WATCH_PARALLEL
* `larp-gpu/wcdemand.rs`: WCDEMAND_FAST WC_KEEP
* `larp-gpu/writers.rs`: WRITERS

### Submitting: 44

Not needed (**D**): threads, order and bundling of what goes to the card. Natively: `render/submit.rs`, `turns.rs`, `joined.rs`.

* `larp-gpu/frame.rs`: REPLAY_UNPACED
* `larp-gpu/host.rs`: ASYNC_CLOSE ASYNC_PRELUDE_SPLIT BIND_SPARE_TRIM COALESCE_SENDS COPY_ENHANCED_BARRIER COPY_WAIT_SPIN_US DEFER_CLOSE DEVICE_AHEAD
  EARLY_SENDS_SIGNAL FENCE_PATHS FILL_RUNS HOST_RAM_FLOOR_MB LATE_MOST LIST_TYPE_GUARD MMCSS_RELAY RELAY_CORES SHADOW_PAD_ELIDE SPARE_IDLE_TRIM
  TILES_AFTER_COPIES TWIN_BATCH_BARRIERS TWIN_OPT TWIN_SKIP_CLEAN TWIN_STRIPS TWIN_VERSIONING UPLOAD_OVERLAP
* `larp-gpu/host/sendprep.rs`: SEND_AS_PREPARED SEND_AS_PREPARED_MAX_INFLIGHT SEND_AS_PREPARED_MIN_WEIGHT SEND_AS_PREPARED_PARTS
* `larp-gpu/host/submit_batch.rs`: SUBMIT_PRELUDE_MERGE
* `larp-gpu/host/sweepfree.rs`: BURY_LAG SWEEP
* `larp-gpu/host/upload_prelude.rs`: PRELUDE_UPLOADS
* `larp-gpu/indirect.rs`: CLAMP_REUSE GUARD_RT_DISPATCH INDIRECT_ADAPTIVE_SPLIT INDIRECT_HEADROOM
* `larp-gpu/present_queue.rs`: REQUIRE_GPU_TEST
* `larp-gpu/submitahead.rs`: SUBMIT_AHEAD SUBMIT_AHEAD_PREWAIT SUBMIT_AHEAD_SEND_AS_PREPARED SUBMIT_AHEAD_UNTHROTTLE SUBMIT_AHEAD_WAIT

### The menus' pictures: 4

Same: the same files are compiled into native, so these are read there as well.

* `apps/larp/native/window.rs`: OVERLAY_THEME
* `larp-game/settings.rs`: DLSS_RR_SCALE
* `larp-gpu/overlay/tequila_perf.rs`: TEQUILA_F9_PREVIEW_OUT
* `larp-gpu/overlay/tequila_ui.rs`: TEQUILA_MENU_PREVIEW_OUT

## Switches both read

303. The names and what they do were compared where one was ported in this work or an option of the launcher sets it; the others by their
comments only.

ACHIEVEMENTS ACHIEVEMENT_PROGRESS ACHIEVEMENT_TOASTS ACHIEVEMENT_VOLUME ADAPTIVE_SPIN AIM_VIGNETTE ALLOW_TAA_OFF AMD_GLASS_PREPASS ANISO_16
AUDIO_BUFFER_MS AUDIO_CORES AUDIO_LOCK AUDIO_MIXER_DEMOTE AUDIO_MMCSS AUDIO_PACER_HIRES AUDIO_PRIO AUDIO_PRIORITY BCPACK_CASES BCPACK_OLD_BC7
BCPACK_SAMPLES BCPACK_STREAM BCPACK_TABLES BG_ECORES BORDERLESS_COMPOSED BORDERLESS_EXACT BORDERLESS_STRETCH CACHE_DIR CARD_AWAKE CARD_BUDGET_MB
CAS_TO_LOCK_ADD CHILD_GUARD CLZERO_STATS COLD_PSO_EVICT COMMIT_GIVE_BACK COMPILER_GUARD CONSOLE CONTROLLER_LED CORES CROWD_DENSITY CVV D16_BIAS
D3D12_DEBUG D3D12_DRED D3D_BG_WORK DARK_EDGES DATA_DIR DEFLATE_SRC DENORMALS DEPTH_OF_FIELD DISABLE_ECOQOS DISPLAY_MODE DIV4_PATCH DLSS_BIAS_MASK
DLSS_INT8 DLSS_INT8_DIR DLSS_INT8_FG DLSS_KEEP_SR DLSS_MASK_COMBINE DLSS_PATH DLSS_PRESET DLSS_RR_PRESET DLSS_SANITIZE DLSS_SANITIZE_FILL DRAW_SCALE
DSTORAGE_CACHE_GB DSTORAGE_TWO_HIT DS_BT_SPEAKER DS_HAPTICS DS_LIGHTBAR DS_POLICE_RADIO DS_PS5_FEEL DS_SDL DS_SPEAKER DS_SPEAKER_GAIN_DB DS_TOUCHPAD
DS_TRIGGERS DS_TRIGGER_STRENGTH DUALSENSE ENGINE FAST_SCAN_4DA9EC0 FG_HITCH_RESET FG_HUDLESS FG_UI_ALPHA FILES_BUFFERED FIRST_PERSON
FIRST_PERSON_WATCH FLIP_REBASE FRAME_CAP FRAME_GENERATION FRAME_GENERATOR FRAME_RATE FRAME_WARP FRAME_WARP_MAX_DEG FSR_AUTO_EXPOSURE FSR_PATH
FSR_PRE_EXPOSURE GAME_DIR GAME_LANGUAGE HAIR_TILE_SHADOWS HAPTICS_GAIN_DB HAPTICS_LOG HDR HDR_BRIGHTNESS HDR_MAX_NITS HDR_PAPER_WHITE HDR_PEAK_NITS
HDR_REFRESH HDR_UI_LIGHT HEAT_HAZE HIDE_PAD_CURSOR INPUT_SCRIPT JOBPOOL_LOG JOBPOOL_SCALE JOBPOOL_WAIT JOB_CORES JOB_FUTEX JOINWAKE_5DF640 JOIN_WAKE
JOIN_WAKE_MS LATEWARP_PATH LIGHTING_3WAY_SYNC LIGHTING_4WAY_C_AFTER_A1 LIGHTING_BOOST LIGHTING_PROF LIGHTING_REFLECTION_SYNC LIGHTING_SPLIT
LIGHTING_SPLIT_3WAY LIGHTING_SPLIT_4WAY LOAD_HAND_OVER LOAD_POLL_US LOG LOG_FILE LPT_DYNAMIC_POP LPT_HOIST_DEP MAIN_PRIO MFG_STREAMLINE_MOST
MFG_UNLOCKER MIP_BIAS MNK MNK_BINDINGS MODS_DIR MODS_DISABLE_JOB_HOOKS MODS_KEEP_JOB_HOOKS MOUSE_RAW_RECLAIM MOUSE_RAW_THREAD NODE_LOCK_PAIR
NODE_WAIT_S NO_TEARING NO_VIGNETTE NR_AHEAD NR_DIRECT_LEGACY NR_GUARDRAILS OPUS_AVX2_SILK OPUS_SRC OVERLAY_LEGACY OVERLAY_PAD_CHORD OWNED P11_SPLIT
PAD_EFFECTS_LOG PAD_SECONDS PAIRED_GROUPS PANEL_OPACITY PANEL_SCALE PARACHUTE_GUARD PATCH_CLZERO PATCH_INSERTQ PATCH_WAITS PC_RENDER_COMPILE
PC_RENDER_PREPARE PERF_OVERLAY PHOTO_LAYOUT PIPELINE_WORKERS POOL_FULL_GUARD PRELOAD_JOBS PRESENT_QUEUE PRIORITY_BOOST PROMPTS RAGE_REFCOUNT_PATCH
RAIN_FIX RAM_TRIM RANGE_PATCH RAW_SHADOWS RECORD_POOL RECSET_GUARD REFLEX REFLEX_CPU_SLEEP REFLEX_SIM_END REFLEX_WITH_XEFG RELAUNCHED_FROM RESOLUTION
RR RR_BRIEF_MISS RR_DENOISER RR_FORCE RR_FRESH_FRAMES RR_HIT_DISTANCE RR_MENU_PLAIN RR_PRESET RR_RAW RR_RAW_GUIDES RR_RAW_KEEP RR_RAW_SPECMV
RR_RAW_TITLE RT_EXPERIMENTAL RT_GI_ULTRA RT_PHASE_BOOST RT_PROBE_ATLAS_32 RT_Q3_PROBES RT_ULTRA
SCRIPT_GUARD SDL_PATH SHADER_REPLACE SHADER_REPLACE_SKIP SHARPENER SHARPENING SHORT_SLEEP_HIRES SL_REFLEX_SLEEP SOFT_SHADOWS_ABOVE_LOW
SOFT_SHADOWS_LOW SPLIT_FIT SSS_ABOVE_OFF STACKS STALL_S STARTUP_STALL_S STEADY_SHADOW_EDGES STREAMLINE_DIR STREAM_BUDGET_MB STREAM_POOL_12G
STREAM_POOL_16G_CAP SUBRENDER_A1_FIRST SUBRENDER_A2_FIRST SUBRENDER_BOOST_PRIORITY SUBRENDER_DEFER_WAKE SUBRENDER_FAST_POP SUBRENDER_FIFO_RESERVE
SUBRENDER_LPT SUBRENDER_UNLOCK_WAKE SUBRENDER_WORKERS SUN_LEAF_SHADOWS SUN_SHADOWS_ABOVE_MEDIUM SUN_SHADOWS_MEDIUM SWAP_BUFFERS SYNC_LOG
SYSDEP_EXACT_WAKE SYSDEP_LINKED_RECHECK TEST TEST_SEH_LOG TEXTURE_BIAS TEXTURE_DETAIL THIN_LIGHT_ABOVE_RETAIL TICK_HOLD_BY_FRAME TICK_HOLD_KEEP
TICK_HOLD_MARGIN_US TICK_HOLD_STEADY TICK_HOLD_TIMES TICK_HOLD_TURN TICK_HOLD_USEFUL TICK_HOLD_VSYNC TITLE_DENOISERS TITLE_MIP_BIAS TITLE_PRIORITY_MAX
TITLE_WATCHDOG TRACE_FOV TRACY_FINE TRACY_WAIT TRAFFIC_DENSITY TREES_ABOVE_RETAIL TREE_TESSELLATION_ALLOW TTAS_SPINFIX TTAS_SPIN_CAP TURN_LIMIT
UI_PLANE_4K ULTRAWIDE UNFOCUSED_FPS UPSCALER UPSCALER_AHEAD UPSCALER_SANITIZE UPSCALER_SCALE VEHICLE_REPAIR_GUARD VEH_FREELIST_GUARD VEH_LOCK
VEH_REALLOC_FREE VIEW_FINISH_GUARD VIGNETTE VOLUMETRICS_UNCLAMPED_ALLOW VRS_ALLOW VSYNC WEATHER_FIX WEATHER_LOCK_LIMIT XBOX_LED XESS_ALLOW_TEARING
XESS_JITTER XESS_PATH XMA_PRIORITY XMA_SIMD TEQUILA_BUILD_ID TEQUILA_CLASSIC TEQUILA_SHARED TEQUILA_STARTER TEQUILA_TEST_COMPILES TEQUILA_TEST_PICTURE
