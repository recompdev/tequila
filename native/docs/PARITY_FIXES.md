# The changelog, line by line

For the port, not for players. Every line of [CHANGELOG.md](../../CHANGELOG.md) from v0.1.0 to v0.6.0, and whether a player of the native version has it.
Read from the source of both, 24 December 2026; what was seen in the game is said at the end. The numbers are the file's lines; letters are for lines
that name several things. Settings and switches one by one: [PARITY_SETTINGS.md](PARITY_SETTINGS.md).

Short paths: `render/`, `engine/`, `system/`, `settings/`, `panels/`, `player/` are in `native/crates/tequila-pc/src`, `tequila-*` and `larp-loader` in
`native/crates`, the other `larp-*` in `crates`, `launcher/`, `shaders/`, `apps/`, `scripts/` at the top.

| Word | Meaning | Lines |
| --- | --- | --- |
| there | native has it, by code of its own or taken over | 119 |
| same code | both run or compile the same source | 61 |
| now there | it was missing or less when this list was begun, and is there now | 29 |
| own way | the player gets the same end by another way | 17 |
| not needed | the cause does not exist natively, or it has no effect in classic v0.6.0 either; the row says which | 61 |
| differs | on purpose; the row says why | 1 |
| open | not decided, or built and not measured yet | 2 |

## v0.6.0

| Line | What | | Where, or why |
| --- | --- | --- | --- |
| 12 | Max Ray Tracing | there | `render/raw.rs`, `raw_title.rs`, `raw_shadows.rs`; the raw programs are made with the pack. `LARP_RR_RAW_KEEP`, `_GUIDES`, `_SPECMV` (for tests) do nothing, and the log says so. |
| 13 | PS5 Pro preset | same code | `launcher/src-tauri/src/settings.rs` `ps5_pro_values_for`; a native test reads each line of it. |
| 14 | DualSense haptics, speaker | there | `tequila-input/src/haptics.rs`, `playstation.rs`, `feel.rs`. |
| 15 | Light bar, controller lights | there | `tequila-input/src/padlights.rs`, `xbox_led.rs`, `playstation.rs`; `PadLights.ini` from the same place. |
| 16 | Photo Mode pictures | there | `player/photos.rs`, HDR ones too. |
| 17 | Discord | same code | The launcher does it. |
| 18 | Portuguese | same code | Launcher. |
| 21 | Upscaler, ray programs, heaps ahead of time | there | `render/dlss.rs` `make_ahead`, `neural.rs` `ahead`, `sharpen.rs` `ahead`, `render/prepare.rs`; F10 is painted beside the picture (`panels/`). |
| 22 | Card stays awake | there | `render/cardawake.rs`: classic's rule and times. |
| 23 | Less lag with Frame Generation 2x | there | `render/tickhold.rs`. |
| 24 | Reads in the order they are needed | now there | `system/reads.rs`: what a frame waits for goes first, also in Windows' own queue; `LARP_DSTORAGE_BARRIER_PRIO=0` turns it off. |
| 25 | New hand-written shaders | same code | `shaders/replace`; the pack takes them (`larp-pack/build.rs`), but for those that only fit classic's way to bind (`ours.rs` `allowed`). |
| 26 | Less card memory | there | `render/pool.rs`, `card.rs` (empty heaps go after five seconds), `given_back.rs` (old targets before new ones), `files.rs` `trim`. |
| 27 | Intel P+E: eight threads | there | `engine/threads.rs`. |
| 28 | DLSS model K on RTX 20 and 30 | there | `render/dlss.rs` `PRESET_K`, `is_older`. |
| 29 | No stop to give memory back | there | `system/trim.rs`: on a thread of its own. |
| 30 | Faster loading | not needed | The time went into getting the console's program ready; native starts a Windows program. The waits while a save loads: `system/naps.rs`. |
| 33 | Draw distance | there | `engine/draw_distance.rs`. |
| 34 | Tree quality | there | `engine/tree_quality.rs`, `tree_keys.rs`. |
| 35 | Series S: noise | there | `render/mip_bias.rs`: the console's own bias is left out with an upscaler. |
| 36 | Shadows: edge of the sun's, blocks of lamps | same code | `shaders/replace`. |
| 37 | People in the presets | same code | Launcher `settings.rs`. |
| 38 | Interface in generated frames | there | `render/screen_generated.rs`, `engine/budget.rs` `apart`; in HDR at 4K too, where classic does not. |
| 39 | Black dots | there | `render/dlss_inputs.rs` `clean`, for DLSS, FSR and XeSS. |
| 40 | Layers of dirt or paint | there | `render/formats.rs`: the bias of depth. |
| 41 | HDR refused | there | `render/hdr.rs`. |
| 44 | A lock left taken | there | `apps/larp/src/hooks/node_lock.rs` (one file for both versions), `engine/node_wait.rs`. |
| 45 | "Precompiling shaders" goes on | there | `render/prepare.rs` `stands`; `LARP_STARTUP_STALL_S`. |
| 46 | Script that reads what is gone | there | `larp-loader/src/script_guard.rs`. |
| 47 | Crashes during missions | there | `apps/larp/src/hooks/watchdog_table.rs` (one file for both versions), `engine/jobpool.rs`, `crashguard.rs`. |
| 48 | A failed read is tried again | there | `system/files.rs` `PAUSES`, for five seconds; a drive that went and came back is opened anew. |
| 49 | Weather stuck | there | `engine/weather.rs`. |
| 50 | What the card was doing | there | `render/crash.rs`, `LARP_D3D12_DRED`. |
| 53 | No false alarms | same code | `larp-gpu/src/overlay/*`, which `tequila-overlay` compiles; the numbers come from `render/facts.rs`. |
| 54 | F11 | same code | The same. |
| 57 | Quick presses | there | `tequila-input/src/taps.rs`, `playstation.rs`. |
| 58 | Mouse wheel | there | `tequila-input/src/mnk.rs`. |
| 59 | Bindings | there | `tequila-input/src/mnk.rs`: a bad line is told of and passed over. |
| 60 | Mouse after an overlay | there | `tequila-input/src/mouselook.rs`. |
| 61 | Saving beside a virus scanner | there | `system/saves.rs`: it tries again with patience. |
| 62 | An unknown launcher setting | same code | Launcher. |
| 63 | Window buttons | same code | Launcher. |
| 66 | Known: DLSS mode change takes seconds | there | The same: NVIDIA's library makes its model anew. |
| 67 | Known: memory grows | not needed | Classic's copies of the console's memory; native has none. What it has is bounded (`render/files.rs`, `card.rs`). |
| 68 | Known: 4x has more lag | there | The same. |
| 69 | Known: English options | same code | Launcher. |

## v0.5.0 to v0.5.2

| Line | What | | Where, or why |
| --- | --- | --- | --- |
| 76, 88, 103 | Shader rebuild notes | not needed | Native makes a pack; `crates/larp-pack/src/lib.rs` `recipe` decides which programs are made again. |
| 79 | Grainy local shadows | same code | `shaders/replace/b1eb5db361c10621`, `c07823591d4c66c0` (`.compute.hlsl`); `ours.rs` `allowed` does not exclude them. Counts once the pack is remade. |
| 80a | Stale cached descriptors mid-draw | not needed | Classic's descriptor cache. `render/recorder.rs` caches per list; replaced slots in `views.rs` stay 6 frames. |
| 80b | Constants never read past their end | now there | Where a program reads further than a view of constants goes, the card reads noughts and not what lies behind it: `render/bindings.rs`, `recorder.rs`; `LARP_CBV_PAD=0` turns it off. Places reckoned while a program runs: same code (`larp-pack` `chosen`). |
| 80c | Swapped textures sampled from old copy | not needed | No second copy natively; `render/files.rs` `tell`/`moved`/`arrive` update every slot of a handle. |
| 80d | Views in use kept under VRAM pressure | not needed | Native has no sweep of idle views. |
| 80e | `LARP_P11_SPLIT` opt-in | there | `engine/split.rs`, off as in classic. The general split of the lighting job (`LARP_LIGHTING_SPLIT`), which classic has on, is there and off: see "Defaults that differ". |
| 81 | Selfie preview black | there | `render/transfer.rs` `texels`, `rows_to`, `rows_of_item`. Destination z is ignored (always 0). |
| 82a | Texture-shape cache bounded | not needed | Cache of emulation only: `crates/larp-gpu/src/texevents.rs`. |
| 82b | Large decompressions accounted, retried when RAM is short | now there | `system/reads.rs`: room for what is unpacked is asked for, not taken; if there is none, what waits for the store and what was kept in memory goes first, and the read is tried again. |
| 83 | Ground missing when VRAM runs out | not needed | Only classic's shared tile pool, `crates/larp-gpu/src/poolheap.rs`. Native targets have their own card textures. |
| 84a | Right VRAM figures in F9 | now there | Used, budget and shared come from Windows (`render/facts.rs`); what it is made of stands below the bar as in classic: `tequila-overlay/src/readings.rs` `rest`, `render/figures.rs`. |
| 84b | Cold trimming when Windows lowers the budget | there | Own way: `render/files.rs` `trim`, `system/pool_size.rs` `next`, both with the fresh DXGI budget. |
| 91a | Parallel heap pass, repeated copies skipped | not needed | Both serve classic's comparison of emulated memory; the card reads the game's memory in place natively. |
| 91b | Streaming work spread evenly | there | `system/reads.rs` `Lanes`, `system/shield.rs` (`LARP_DSTORAGE_SHIELD`), `system/ahead.rs` (`LARP_DSTORAGE_PREFETCH`). |
| 92 | Black phone photos | there | `player/photos.rs` `begin_reader`, `as_they_lie`, `distances`; `LARP_PHOTO_LAYOUT=0` turns it off. The rows begin on 512 bytes in memory that begins on 16 (`render/read_back.rs` `rows_in`). |
| 93 | PS5 Pro preset turned HDR off | same code | `launcher/src-tauri/src/settings.rs` `apply_ps5_pro_preset_for`: resets only graphics quality keys. |
| 94 | "Unsupported shader pack entry" on update | same code | `launcher/src-tauri/src/updater.rs`. The raw programs lie in the pack: `larp-pack/src/ours.rs` `raw`. |
| 95 | Console presets rebalanced | same code | `settings.rs` `console_values`. What only native has among the options a preset leaves alone. |
| 96 | Series X from 12 GB on | same code | `config.rs` `default_console`, `review_console`. Native reads `LARP_CONSOLE` (`start.rs`, `settings/mod.rs`) and sizes its pool in `system/pool_size.rs`. |
| 97, 111 | Driver cache trimmed when RAM is short | there | `system/trim.rs`, on as in classic. While memory stays short it looks again each minute, classic once. |
| 106 | Deferred lists ("thin") off | not needed | Classic only (`LARP_DEFER_LISTS`); native has just the list the engine records. |
| 107a | Distant lights: normal I/O priority | now there | Reads have the usual rank for the disk. `LARP_DSTORAGE_LOW_IO_PRIO=1`, the old way for who wants it, is there now: `system/quiet.rs`. |
| 107b | Distant lights: night pipelines kept | now there | What was drawn with stays whatever the memory: `render/start.rs`, `pipelines.rs` `drawn_stay`. (Below 20 GB it went after a minute.) `LARP_COLD_PSO_EVICT=1` as in classic. |
| 108 | Road textures: urgent reads first | there | `reads.rs` `Lanes::next`, `streams.rs` `make`. The skipped redundant work is classic's `larp-gpu/src/streamed.rs`. |
| 109 | Half-loaded textures repaired | there | `system/files.rs` `PAUSES` (retries up to 5 s), `reads.rs` `do_it`, `render/files.rs` `bytes_landed`. |
| 110 | FPS drop with scope or binoculars | there | `render/submit.rs` `Word::wait` waits for the exact value; there is no settling of all frames. |
| 114 | Black squares in the sky | same code | `crates/larp-shader/src/emit/lower.rs` `fast_scan_barrier_applies`. |
| 115 | Flickering objects, RTX 50 | same code | `crates/larp-pack/src/lib.rs` `chosen`. `LARP_PROMOTED_CBV_BOUNDS` is not read natively. Fixed offsets: A1. |
| 116a | Street lamps as cube arrays | same code | `lower.rs` `array_kind`; native views take the array forms (`render/textures.rs` `shows_as`). |
| 116b | GI probe spacing; GI from next start | there | `engine/small.rs` `probes`; `settings/mod.rs` `when_of`. |
| 117a | Reflection, lamp and decal shader rules | same code | `crates/larp-shader/src/emit/by_hash`. |
| 117b | Sampler sharpness and anisotropy | now there | `render/samplers.rs`: the filter alone decides which samplers are made sharper, as in classic. |
| 117c | RT fallback and guards | there | `engine/ultra.rs`, `engine/small.rs` `reflections` (header and constants read). |
| 118 | Rays that hit nothing; terrain indices | same code | The 13 compute replacements and `d9fcb8a4425fc59b.pixel.hlsl` are present and not excluded. |
| 119 | GPU barrier ordering | there | Own code: `render/waits.rs` `Waits::add`/`with`, `recorder.rs` `barriers`, `layouts.rs` `emit_said`. |
| 120 | Weather stuck on one cycle | there | `engine/weather.rs`, on unless `LARP_WEATHER_FIX=0`; the launcher passes it. |
| 123a | Gym crash: DLSS FG without depth/motion | there | `render/generate.rs` `take`, `screen_generated.rs` `generates`: the frame is shown as it is. |
| 123b | Dynamic descriptor heap fragmenting | not needed | Classic's staging ring, `larp-gpu/src/descriptor/stage.rs`. |
| 124 | XeSS frame generation | now there | `render/xefg.rs`. New: one long frame counts at most a quarter longer than usual, and `LARP_XESS_PATH` falls back to the folder beside the program. Its pictures wait for the refresh as in classic; until this round they went past it, `LARP_XESS_ALLOW_TEARING` or not. |
| 125 | Phone paused DLSS 5 | there | `render/neural.rs` `Room::lacks`. Classic constants I could name match: 12 frames, 64 MiB, 256 MiB twice, 1800. |
| 126 | Overlay windows taken for the game's | there | Native creates the window itself and keeps its handle: `system/window.rs` `create`. |
| 127 | Ultrawide applied before hooks | there | `engine/wide.rs` `install`, once in the start order, from `settings/mod.rs`; `engine/shapes.rs` stands in if it fails. |
| 128 | GPU crash report in the log | there | `render/crash.rs`, once for each loss. After a loss the launcher asks native for the address alone (`LARP_D3D12_DRED=faults`): what costs frames is asked for by hand (`1`). |
| 129 | Map keyboard navigation | there | `tequila-input/src/menumouse.rs` `on_keys`, called from `frame.rs`. |
| 132 | `insertq` patched to native code | there | `native/crates/larp-loader` `insertq_thunk.rs`: same as classic but one test line; armed in `patch_clzero_loops`, caught in `crash.rs`. |
| 133a | Spin loops calibrated for Intel 12th gen | there | `engine/spins.rs`, same cap (1024) as classic. Classic's Intel halving serves only opt-in `LARP_CS_SPIN_FLOOR`, which native lacks. |
| 133b | Dual-CCD Ryzen: frame threads on V-Cache | now there | `engine/placement.rs`. Two halves of six cores each are told apart too now. |
| 134 | Reflex adapts to CPU load | there | `render/cpubound.rs`: all thresholds equal `larp-gpu/src/reflex.rs`; `LARP_REFLEX_CPU_SLEEP` is read. |
| 135a | Table lock per block | there | `engine/tables.rs`, one lock per table. |
| 135b | Lists close on the recording worker | there | By construction: the engine's recording thread writes the card's list directly (not traced to the `Close` call). |
| 135c | Idle join work skipped | there | `engine/joinwake.rs`: same functions as classic, compared by name. |
| 136a | Tiled reverb, parallel audio | there | `tequila-sound/src/reverb/convolver.rs` (tiles, silent points skipped), `crew.rs` (2-3 threads). |
| 136b | Faster SILK, XMA, BC7 | same code | `larp-opus/src/lib.rs`, `larp-formats/src/{xma,bcpack,texture}.rs`: files identical in both trees. |
| 137a | Tuned replacement shaders, translator | same code | `shaders/replace`, `crates/larp-shader`. |
| 137b | DLSS input cleaning in one pass | there | `render/dlss_inputs.rs` `clean_with`: colour and motion between one pair of barriers. |
| 140a | Smaller ray tracing memory below 10 GB | there | `render/field.rs`: blocks of 2 MiB on each card, given back after 300 frames without use. |
| 140b | Idle RR guides, FG copies released | there | `render/rr.rs` `forget_guides`, `generate.rs` `copies_go`. Also RR deferral on small cards: `rr.rs` `no_room`. |
| 140c | Idle textures and unused pipelines released | there | `render/files.rs` `trim`, `pipelines.rs` `turn`. `LARP_VRAM_TRIM=0` has no effect natively. |
| 141a | Launcher VRAM estimate for ultrawide | same code | `launcher/src-tauri/src/hardware.rs`. |
| 141b | F9 shows fractional VRAM | same code | `crates/larp-gpu/src/overlay/perf.rs`, compiled into `tequila-overlay`. |
| 144, 145 | New F9/F10, graph, mouse, opacity | same code | `tequila-overlay/src/overlay.rs` takes classic's files by `#[path]`; input in `panels/tequila/mod.rs`. Native F9 leaves the upscaler version empty. |
| 146, 147 | Type, no outlines, background art | same code | Launcher `src/fonts`, `src/assets`; in the game `overlay/font.rs`, `theme.rs`, which both compile. |
| 150 | Share settings: Export and Import | same code | `launcher/src-tauri/src/share.rs`. Options that only native has are not in the file; F1 has an export of its own for them (`panels/f1/share.rs`). |
| 151 | PS5 Pro preset on the Play page | same code | `settings.rs` `ps5_pro_preset_values`, `restore_settings_backup`. |
| 152 | 14 launcher languages | same code | `launcher/src/i18n.ts`, `locales/`. |
| 153 | Update check and verified downloads | same code | `updater.rs`, which knows the files in `native/` too. |
| 154a | Portable mode | same code | `launcher/src-tauri/src/main.rs` `portable_directory`; native gets `LARP_DATA_DIR` and `LARP_CACHE_DIR`. |
| 154b | Safer DLL loading | same code | It protects the launcher: `platform/windows/dll_search.rs`. |
| 155a | VODKA profiles keep their own cache | same code | `config.rs`, `migrate.rs` (from commit 126bb219). |
| 155b | Cache identity follows effective settings | there | `larp-pack/src/lib.rs` `recipe` hashes `emit::effective_settings()`. |
| 158a | DualSense speaker peak limiter | not needed | Classic lost it itself in v0.5.3 (`034536b9`): both cut what is louder than the speaker takes. |
| 158b | Live controller lighting | there | `panels/tequila/controls.rs` `Pad` (light bar, other lights, triggers). |
| 161a | Raw shadows for RR | there | `render/raw_shadows.rs`, off by default, `sun` or both; `LARP_SUN_LEAF_SHADOWS` too. |
| 161b | RR guide decode fix | there | `shaders/guides.hlsl` always applies the F0 formula (0.0464609563, 21.5234489). Classic no longer reads the switch either. |
| 161c | Submit-ahead worker | not needed | It moves work of classic's emulated submission; the engine's own thread hands lists over natively. |
| 161d | RenoDX HDR hook | not needed | Has no effect in v0.6.0: `larp-shader/src/emit/hdr_join.rs` has `HOST_WIRED = false`, nothing calls `hdr_join::set`, and no shader reads what it would give. See "Switches without an effect". |
| 161e | Offline achievements | there | `achievements.rs`, `LARP_ACHIEVEMENTS=1` (header read). |
| 164 | Known issue: cloud/sky rectangles | same code | Same shaders, so I expect the same. I found no native-only fix by name. |
| 165 | ASI mods turn off job-system hooks | there | `mods.rs` `JOB_HOOKS`, `quiet_job_hooks`, same switches, but only for a mod that has to do with that code (`mods/job_code.rs`). `LARP_PHASE_AWARE_SPIN` does not exist natively. |

## v0.4.0 to v0.4.3

| Line | What | | Where, or why |
| --- | --- | --- | --- |
| 177 | T-pose: heap prerecording off by default | not needed | Classic `larp-gpu/src/heapahead.rs` (`LARP_HEAP_AHEAD`) records refreshes early. Native has no such pass; `render/turns.rs` copies heaps in the engine's count order. |
| 178 | DLSS 5 beside FG and the MFG unlocker | there | `render/neural.rs` `beside_unlocked`, `render/generate.rs` `unlocked`, `render/unlock.rs` `at_work`. `LARP_NR_DIRECT_LEGACY=0` brings the pause back. |
| 179 | DLSS 5 off every other launch | own way | Classic leaves the model out once after any run that did not end properly. Native: when the card was lost with it on, or the run crashed in its library (`render/neural.rs` `lost`, `crashed`), the option goes off, and a notice says so; F10 turns it on again. A run ended with the Task Manager does not count. |
| 180 | Black squares: inputs cleaned | there | `render/dlss_inputs.rs` `clean`. `shaders/clean.hlsli` is classic's `CLEAN_HLSL` (diffed). Used for DLSS, RR, FSR and XeSS. |
| 181 | ASI mods: job hooks off | now there | `mods.rs` `quiet_job_hooks`, now with the look at the job queues (`LARP_PC_JOB_LOOK`), and only for a mod that has to do with that code. |
| 184, 213 | Support bundle | same code | `launcher/src-tauri/src/support.rs`, with a part for native. |
| 185 | Launcher picks the matching engine | same code | `launcher/src-tauri/src/config.rs` `follow_matching_engine`. |
| 186, 212 | CPU profile, Auto on large Intel | there | `cpu_profile.rs` (same code); native reads the workers (`engine/threads.rs`) and the queue for compute (`render/submit.rs` `dispatch_type`). |
| 196 | Quad variants: NPC flicker, faint fades | own way | `render/recorder.rs` `graphics_program`, `render/programs.rs`: the form for all pixels is never drawn in place of the right one. If the right one is not made yet, the draw waits for it. |
| 197 | CPU at 100 % in the first session | own way | Everything known is made before play, in a process of a low rank (`apps/larp/src/native/prepare.rs`). In play at most six threads make things ahead; `LARP_PIPELINE_WORKERS`, `LARP_IN_PLAY_WORKERS` say otherwise (new). |
| 204 | One-frame A-pose: table rewrites serialised | there | `engine/tables.rs`. I disassembled both bind functions: the byte is stored after the last entry (+0x4D5A79, +0x102A31), so the lock-free path is right. |
| 205a | Compile cap lifted | own way | `render/start.rs` `pipeline_threads` = max(8, n - n/4). |
| 205b | Driver cache trimmed under RAM pressure | there | `system/trim.rs` (`LARP_RAM_TRIM`, default `driver-cache`), `render/driver.rs`. |
| 206 | Quad prewarm from 40 GiB | own way | Quad forms are compiled before play whatever the RAM. `LARP_QUAD_PREWARM` has no native reader (grepped). |
| 207 | DualSense speaker | there | `tequila-input/src/haptics.rs`, same rule as classic today (on with a PlayStation pad; "off unless 1" was changed later). |
| 210 | `Default (M)` label | same code | `launcher/src/controls.ts`; the choice is made in `render/dlss.rs` `models`, `is_older`. |
| 211 | F9/F10 restyle | now there | `tequila-overlay` compiles classic's painters. What card memory is made of was left out in F9 and stands there now. |
| 214 | `tequila-portable.txt` | same code | `launcher/src-tauri/src/main.rs`. |
| 222 | Launcher redesign | same code | `launcher/`. |
| 223 | F9 HUD and pipeline card | there | `panels/tequila/mod.rs` `Starts`, plus `panels/building.rs`. The card's "Low free RAM - up to 2 workers" line is absent. |
| 224 | F10 polish, FG paused in menu | own way | Panels are laid on every picture after generation (`render/screen_generated.rs` `put`), so nothing smears and FG need not pause. |
| 227 | Breakable-glass shader retired | same code | `larp-gpu/src/retired_shaders.rs`, filtered by `crates/larp-pack/build.rs`. |
| 228a | Transparency mask for SR and RR | there | `render/dlss_inputs.rs` `mask`, `render/rr.rs` `guides`; both set `DLSS.Input.Bias.Current.Color.Mask`. |
| 228b | Mip bias | there | `render/mip_bias.rs`, `render/samplers.rs`. |
| 229a | Translucent rectangles on horizon and edges | same code | 9fa208f7 made `LARP_FINITE_BLOOM` opt-in in `larp-shader/src/emit/lower.rs`; the pack uses that translator. |
| 229b | Ray-tile sorting, black sky squares | same code | `larp-shader/src/emit/by_hash.rs` `SORT_RAY_TILES`. |
| 229c | TAA2 flicker | same code | `shaders/replace/df11dcd012cd7382.compute.hlsl`; `ours.rs` does not exclude it. |
| 229d | FSR FG gets the picture without UI | there | `render/screen_generated.rs`, `engine/budget.rs` `apart` (off with `LARP_UI_PLANE_4K=0`). |
| 230a | Clamps on broken Ultra settings | there | `settings/held.rs` against `larp-hle/src/settings.rs` `floor`: same keys, limits and switches. |
| 230b | PS5 Pro preset, medium streaming below 14 GiB | same code | `launcher/src-tauri/src/settings.rs` `ps5_pro_values_for`. A native test covers every line of the preset (not run). |
| 233a | Hybrid thread placement | there | `engine/placement.rs`: the threads of a frame prefer the fast cores. On processors with fewer fast ones than 14 nothing is bound, as in classic. |
| 233b | Spin, then yield | there | `engine/spins.rs`. |
| 233c | Thin workers, `LARP_SUBMIT_AHEAD` | not needed | They run classic's own command lists (`larp-gpu/src/submitahead.rs`); natively the engine's thread hands the card's list over. |
| 234a | 8/5 workers | there | `engine/threads.rs` `default_workers`. |
| 234b | Stream pool sizing | there | `system/pool_size.rs`: same constants as `larp-gpu/src/pager.rs` `resolve_unlocked_stream_budget`. |
| 234c | LP-E cores left out | now there | `engine/placement.rs`: threads of a frame keep off cores outside the large cache where there are others. Not measured: no such processor here. |
| 235a | Radix page table, `card_before` | not needed | Bookkeeping of the console's memory (`larp-gpu/src/shadow.rs`); native has none. |
| 235b | DXCache trim | there | As in 97. |
| 235c | Wave32 f16 pairs | same code | `larp-shader/src/emit/by_hash/tune_table.rs`; the pack's card kind (`+half`, lanes) reaches it through `larp-pack/src/lib.rs` `set_card`. |
| 236a | Double cap under Reflex | there | `render/reflex.rs` always gives `least_us: 0`; own clock in `render/pace.rs`. |
| 236b | Cap with FSR FG and XeFG | there | `render/frames.rs` `caps::own` divides by generated pictures + 1 for any generator. |
| 236c | Unfocused FPS | there | `frames.rs` `caps::behind`; unset means no limit on both sides. |
| 236d | Whole-refresh VSync | now there | `render/vblanks.rs`: 30 at 60 Hz, 60 at 120, 40 at 120 stand for whole refreshes, and one picture waits at the most. `LARP_VSYNC_HOLD=0` turns it off. |
| 239a | Draw distance 100 % by default | there | `engine/draw_distance.rs`: unset leaves the engine's own scale. |
| 239b | Texheap holes, refusal parking, bind-pool caps, copy slabs | not needed | Pools of the emulation (`texheap.rs`, `cardmem*`, `bufobj.rs`, `copyslab.rs`). |
| 239c | One retry when memory runs out | there | `render/card.rs` `again`, `LARP_COMMIT_GIVE_BACK`. |
| 239d | Streaming target on 8-10 GB cards | now there | `system/mod.rs` `small_card`: classic's rule, about 4000 MiB on 8 GB. (It was a third of the card.) |
| 239e | RR deferral below 9.5 GiB | there | `render/rr.rs` `has_room`, `no_room`; same constants. |
| 240a | NVIDIA-only and Wave32 gating | there | `larp-pack/src/ours.rs` and the card kind (`apps/larp/src/native/card.rs` `kind_of`). |
| 240b | Parallel BLAS gating | not needed | Classic `larp-gpu/src/perf_flags.rs` `rt_parallel_blas` gates its own deferral. Native records builds in `render/structures.rs`; `LARP_RT_PARALLEL_BLAS` is not read. |
| 240c | Driver background work, NVIDIA only | there | `render/driver.rs` `leaves_programs` (`LARP_D3D_BG_WORK`). |
| 240d | `LARP_ALIAS_TILED` for AMD | not needed | It chooses how classic puts the console's overlapping textures into heaps; native makes card textures. |
| 240e | `LARP_SHADER_REPLACE=0` | there | `render/theirs.rs`. |
| 243a | Freed child-entity guard | there | `engine/crashguard.rs`, on, `LARP_CHILD_GUARD=0`. |
| 243b | Record-set capacity guard | own way | `engine/record_guard.rs`, on, `LARP_RECORD_GUARD=0`; also `record_room.rs`. |
| 243c | RT Ultra guards | there | `engine/ultra.rs` `install`: the guards run whatever `LARP_RT_ULTRA` says. `LARP_RR_DENOISER` does nothing natively and the log says so. |
| 243d | Watchdog lease during paging stalls | now there | `render/slow.rs` `Paging`, `render/start.rs` `alive`: while Windows moves card memory and a submit stands still, the engine's watchdog is fed, for two minutes at the most. `LARP_PC_PAGING_HOLD=0` turns it off. |
| 244a | Barriers flushed before indirect clamp and mask | there | `render/recorder.rs`: `tracker.emit_said` before indirect draws and dispatches. |
| 244b | Experimental fast paths opt-in | not needed | They are paths of the emulation. |
| 244c | FSR-FG overlay upload flags | not needed | The panels are drawn onto each picture after it was made (`render/screen_generated.rs` `put`). |

## v0.3.0 and before it

| Line | What | | Where, or why |
| --- | --- | --- | --- |
| 254 | FG capped at 60 | there | No Reflex limit is ever set. `render/reflex.rs` `own_hold` holds only for one generated picture. |
| 255a | Shader fixes | same code | Translator and `shaders/replace`. |
| 255b | Blue artifacts from pool heaps | not needed | `larp-gpu/src/poolheap.rs`: native has no pool of tiles for targets. |
| 255c | RTV/DSV guard | there | `render/recorder.rs`: the draw is left out if `bind_targets` fails. |
| 255d | Dispatch clamp | now there | `render/recorder.rs`: no direct dispatch or mesh draw asks for more than 65535 groups in one direction. What stands in the engine's own records is run as it is. |
| 258 | Keep drawn graphics pipelines | now there | See 107. |
| 259 | Tiled pool heaps | not needed | `larp-gpu/src/poolheap.rs`. |
| 260 | Submission fast paths | not needed | `submitahead.rs`, `heapfeed/direct.rs`: native hands over the engine's lists and tables themselves. |
| 261 | Idle trims | not needed | Heaps of the emulation (`heaps.rs`). Native gives empty heaps back after five seconds (`render/card.rs`). |
| 262a | CPU detile default | not needed | Native lays the console's tiles out when a file is read (`render/files_tiles.rs`, `files_card.rs`). |
| 262b | Workers auto | there | As in 234. |
| 262c | Quad waits bounded to 4 ms | own way | As in 196. |
| 265 | Waves W1-W5 | - | A summary; its parts are in the other rows. |
| 266 | Faster `prepare-shaders`, cache key | own way | `apps/larp/src/native/making.rs` makes the pack once. `render/compiled.rs` keys on card, driver and Direct3D build. |
| 267 | DualSense lag, 250 Hz | there | `tequila-input/src/frame.rs`: fresh read each frame, plus a 4 ms loop in between. |
| 268a | DLSS 5, Frame Warp, mip bias | there | `render/neural.rs`, `render/warp.rs`, `render/mip_bias.rs`. |
| 268b | Prepare mode | not needed | Native prepares itself; the launcher's note says so. |
| 268c | `LARP_DATA_DIR`, About | there | `native/crates/larp-core/src/config.rs`; launcher. |
| 271-278 | Measurements | - | No feature to compare. |
| 288 | Draw distance 150% default | there | Classic default is 100% today (`larp-hle/src/settings.rs` `DEFAULT_DRAW_SCALE`). Native `settings/mod.rs` `at_distance`, `engine/draw_distance.rs`: same three keys, 20-150%, default 100%. |
| 289 | Pipelines kept in RAM | now there | See 107. `LARP_KEEP_GRAPHICS_PIPELINES`: native keeps what was never drawn with as well, up to 16384 states. |
| 290 | Wait for quad variants | own way | As in 196. |
| 291 | Texture address cache | not needed | `resource/texture_at_cache.rs` caches classic's own lookup. |
| 292 | Indirect headroom | not needed | The bound is in classic's own rewriting of the records (`indirect.rs`). Native has the card run the engine's records as they are, as the console does. |
| 293 | Thin-list quantum | not needed | `list/thin.rs` translation threads; native records directly. |
| 294 | Switches no longer read | there | Neither reads KEEP_WORLD_LOAD, KEEP_DRAWN_PIPELINES or RR_KEEP_SR. For `LARP_PIPELINE_WAIT_MS` see "Switches that stay classic's". |
| 297 | Rain fix | not needed | It mends the order between classic's copies of constants; native binds the memory the card wrote. Constants that must be copied first (not on 256 bytes) are not among what the card writes (PC_RENDER.md). |
| 298 | Mods manager | same code | `crates/larp-modman`, used by launcher and native `mods.rs` |
| 299 | Mip streaming policy | own way | `LARP_TEXTURE_POLICY` is off by default in classic. Native `render/files.rs` `Store`/`trim` keeps textures up to card budget minus 1 GiB. |
| 300 | Frame Warp | there | `render/warp.rs`: off by default, 1.9 degrees, `LARP_FRAME_WARP_BACKEND=ngx` for NVIDIA's DLL, as classic now. |
| 301 | `LARP_HEAP_DIRECT` opt-in | not needed | Classic has it on today (`heapfeed/direct.rs`) |
| 302a | Launcher experimental options | not needed | texturePolicy, quadPrewarm, rainBarriers are classic-only; launcher says so (`controls.ts` `nativeNotes`) |
| 302b | Sunset palette | same code | `native/crates/tequila-overlay/src/overlay.rs` includes classic's `overlay/theme.rs` by `#[path]` |
| 303 | Manifest ignores runtime variables | not needed | Native's note goes by card, driver, D3D build, pack, lists (`render/prepare.rs` `Ready`); pack recipe counts translation switches only. |
| 304 | CULL_TRACE, QUAD_PREWARM | not needed | Diagnosis tools; native makes quad forms before play. |
| 307a, 308 | Promoted bindings and tables | same code | `crates/larp-shader` through `larp-pack/src/lib.rs` (`set_card`, `chosen`), same card flags as `host.rs` |
| 307b | RT lifetime, VRAM, list barrier fixes | not needed | `rt.rs`, `cardmem.rs`, `barriers.rs` of the emulation; native has its own (`render/rays.rs`, `layouts.rs`). Not compared line by line. |
| 310 | RTX 40 dark 16x16 tiles | there | `larp-pack/src/lib.rs` `SUN_TILES`, same two hashes as `pipeline/host.rs` |
| 311 | Promoted-binding cache fixes | not needed | Caches of classic's `draw.rs` |
| 312 | On-demand translator priority | not needed | No translation during play. |
| 313 | Faster BCPack and detile | same code | `larp-formats` files are byte-identical in both trees; used by `system/reads.rs`, `render/files_tiles.rs` |
| 314a | Audio hardening | own way | `tequila-sound`: a bad packet is silence (`opus.rs`), a fault in a mixer thread is caught (`crew.rs`), a lost output comes back (`endpoint.rs`). Which cases the entry means its commit no longer tells. |
| 314b, 323 | `shader-replace/` hardening, sidecars | not needed | `larp-pack/build.rs` embeds shaders and sidecars; a folder has no native effect and the launcher says so. `0`/`_SKIP` work (`render/theirs.rs`) |
| 315, 347, 349 | Worker count, auto, profile move | there | `engine/threads.rs` equals classic `subrender.rs` (8 with 16+ threads, else 5; clamp 5-8). Launcher part shared. |
| 318, 409a | Frame pacing, absolute deadlines | there | `render/pace.rs` `Clock::next`, `system/naps.rs`, `render/refresh.rs` |
| 319, 343, 346 | Sun tiles, hair shadows #1850, 16x16 squares | same code | `larp-shader/src/emit/by_hash.rs` `SUN_TILE_PACK`, `LARP_LOCAL_WAVE_BODY`; they count when the pack is made. |
| 320, 402b | RT parallel builds, batch copies | there | Both on by default in classic today. `render/structures.rs` `Batch`, always. |
| 321a, 408b | DirectStorage prefetch | now there | `system/ahead.rs`, `reads.rs` `soon`; `LARP_DSTORAGE_PREFETCH=0`. |
| 321b, 408a | Mip heap index | not needed | `mips/maintenance.rs` |
| 321c | Automatic mip cache | own way | `render/files.rs` `Store` |
| 322a, 351 | G-buffer preload | not needed | Opt-in in classic. |
| 322b, 372 | `LARP_FRAME_TIMES=<file>` | now there | `render/frames.rs` `times_out`: the same file as classic's. |
| 327 | LIST_TYPE_GUARD | not needed | `render/submit.rs` makes queue, allocator and list from one type; classic guards reused lists (`host.rs`) |
| 328 | POOL_PACK, UHD_PACK | not needed | `poolheap.rs` packs classic's placed copies. |
| 329 | OBJECT_DEDUP | not needed | `texevents.rs` |
| 330, 331 | COMPACT_TABLES, LEGACY_MUL_FAST | same code | `larp-shader` switches, counted by the pack. |
| 332 | FENCE_PATHS, PASS_METADATA | not needed | Off in classic. |
| 341, 342 | Upstream merges | same code | The shaders and the translator; card flags and `LARP_AMD_GLASS_PREPASS` in `render/guard.rs`. The entries name no single fixes, so nothing more can be compared. |
| 348 | Updater journal | same code | Launcher `updater.rs` `plan_rollback`/`recover`; also covers the native files. |
| 350 | Device-loss codes | there | `render/crash.rs` writes `dxgi_removal_reason`; launcher `process.rs` reads it for both. |
| 352 | Whiskey ABI block | - | Not taken. |
| 355 | Async compute barrier layouts | not needed | `render/layouts.rs` uses COMMON and UNORDERED_ACCESS on the compute queue; classic maps queue-specific numbers. |
| 356 | Incomplete-frame reports | own way | `recorder.rs` `left_out`, `programs.rs` `late`, `structures.rs` `structure_of`. "Waits a present passed unmet" has no counterpart: own queues. |
| 357 | FG readout counts presented only | there | `render/frames.rs` `given`/`with_generated`, `screen_generated.rs` |
| 360, 376 | Hair shell; 8x8 blocks above low | there | `settings/held.rs` RULES hold both shadow settings; same two override switches as classic. |
| 363-370 | Measurements | - |  |
| 375a | Assertion 0x80000003 at +0x31f50 | open | Nothing in either code names it, and no native run has shown it. |
| 375b | DLSS-G crash at exit | not needed | `system/ending.rs` ends the process after saves, nothing torn down; DLSS-G by NGX (`render/dlssg.rs`), not Streamline. |

## v0.1.0 and v0.2.0

| Line | What | | Where, or why |
| --- | --- | --- | --- |
| 384 | GPU detile, direct writes, manifest, DXIL shedding | not needed | `render/files_card.rs`, `files_tiles.rs`, `prepare.rs`, `compiled.rs` do these steps their own way. |
| 385a | Zoom/ADS stutter: mips, residency, slabs | own way | `render/files.rs` `Store` and its own thread; classic pieces repair its own memory. |
| 385b, 408c | Inflate cache | now there | `system/warm.rs`: the same sizes by memory, `LARP_INFLATE_CACHE_MB`. |
| 386a | Menu usable during compile | open | A window with a bar and "Play now" (`panels/waiting.rs`). What is left then is made when a draw wants it, or at the next start. Classic goes on with it in play on two threads; here that is built (`render/prepare.rs` `beside_play`) but off until its cost is measured: `LARP_PC_RENDER_REST=2`. |
| 386b | 16 px alignment | there | `render/upscaler.rs` `drawn` equals `dlss.rs`, incl. 4096 cap and Series S. |
| 387a | Retired volumetric shader | same code | `larp-pack/build.rs` includes `retired_shaders.rs` |
| 387b | Faster prepare-shaders | not needed | Native makes a pack. |
| 387c | Live KBM binding reload | there | `tequila-input/src/mnk.rs` `watch_bindings` |
| 387d | dstorage/texevents hardening | not needed | Classic's own `dstorage` and `texevents`. |
| 390 | Grainy local shadow columns | same code | Four shaders packed; `ours.rs` does not exclude them. |
| 391 | 16x16 Wave32 blocks (WaveWide) | same code | `by_hash/whole.rs`, `idle_lds_reads.rs` |
| 392 | Vectorised RT shadow traversal | same code | Same `trace_shadow_rays.hlsli` |
| 393 | mip_bias | now there | `render/mip_bias.rs`, `samplers.rs`, `upscaler.rs`: now from the sizes really drawn, and for all samplers classic takes. |
| 397a | `RR_FRESH_FRAMES` | own way | Classic clamps to 1-4 today (`rr.rs`). Native `render/rr.rs` `FRESH`=12; surfaces held by object, so none can be stale. |
| 397b | No picture jumps at fades | now there | `render/dlss.rs` `Rebuilt`: the last clean picture stands for the one or two frames without what Ray Reconstruction needs; `LARP_RR_HOLD_FRAMES` (8, 0 is off). |
| 398 | SR made ahead of first fallback | now there | `render/dlss.rs`: from 10 GB on, when there is room; `LARP_RR_PREWARM_SR=0`, `LARP_DLSS_KEEP_SR`. |
| 400, 401 | heapfeed, shadow, list_wait, relay | not needed | Classic's own bookkeeping. |
| 402a | `THIN_LARGEST_FIRST` | not needed | `list/thin.rs` |
| 402c | Lazy RT compaction | not needed | Native compacts only when the engine asks (`structures.rs`) |
| 403 | Target skipping, probe retirement | not needed | Native knows which surfaces they are from the draw itself (`render/rr.rs`). |
| 405, 406 | StoredShader, worker condvars | not needed | Native has its own queues (`render/pipelines.rs`), whose threads sleep until there is work. |
| 407 | `KEEP_MIN_FREE_MB` | not needed | It is for pipelines kept in memory that nobody drew with; native bounds their number. The name counts for the room that stays free on the disk (`system/saves.rs` `stays`). |
| 409b | SMOOTH_FRAME_PACING off | now there | Off as in classic, there for who wants it: `render/pace.rs` `smooth`. |
| 410 | Fat LTO, v3, one codegen unit | now there | `scripts/build-release.ps1`: one unit for the native library too. |
| 413 | Launcher UI, updater | same code | `launcher/` |
| 414 | Kept mips field, `frame_warp` row | not needed | `keptMipsMb` is classic's cache, marked in `controls.ts`; `frame_warp` read by native settings. |
| 421a | Title priority cap | there | `engine/placement.rs` `at_most`/`rank` (+1 at 12 threads or fewer) |
| 421b | MMCSS | differs | The mixer's threads have Windows' rank "Pro Audio" natively, and only on request in classic (`LARP_AUDIO_MMCSS`). On purpose: no crackling when the processor is full. |
| 421c | sendprep, shadow workers | not needed | Classic's own threads. |
| 422 | `LARP_BG_ECORES` | there | `engine/placement.rs` `behind`, for the threads that make pipelines and those that read. |
| 423a | Translator priority | not needed | Native raises its submit threads (`submit.rs` `in_front`) |
| 423b | Anti-EcoQoS | there | `placement.rs` `full_speed`, `LARP_DISABLE_ECOQOS` |
| 424 | heapfeed spin-yield | not needed |  |
| 425a | RR and retention controls | there | See 294, 397, 289. |
| 425b | `PIPELINE_BANNER` | now there | `panels/building.rs`: a note only while a draw really waits, and `panels/tequila/mod.rs`: the bar of the start; `LARP_PIPELINE_BANNER=off` or `startup`, `LARP_HIDE_PIPELINE_BANNER=1` hide it. |
| 425c | `IN_WORLD_PIPELINE_WORKERS` | now there | At most six natively, a sixth of the threads in classic. `LARP_IN_PLAY_WORKERS` and `LARP_IN_WORLD_PIPELINE_WORKERS` are read now (`render/pipelines.rs`). |
| 425d | `LARP_HITCH_MS` | now there | `render/slow.rs`: frames over 50 ms with their causes; `LARP_HITCH_MS` sets the bound, 0 is never. |
| 426a | Red/orange smoke #222 | same code | `larp-shader/src/emit/bitcode/opt.rs` (regression test near l.20031) |
| 426b | RR moire #242 | there | `native/crates/tequila-pc/shaders/guides.hlsl`: signed N.V in `view_angle`, `saturate(abs(NoV))`, same as `rr/convert.rs` |
| 426c | Two-frame DLSS-G re-arm #227 | own way | `screen_generated.rs` `generates`: a frame without inputs, then one that only resets, then generation. Stalls: `generate.rs` ~613-672. |

## Defaults that differ

| What | Classic | Native | Why |
| --- | --- | --- | --- |
| The interface's own plane at 3840x2160 (`LARP_UI_PLANE_4K`) | off | on | Generated pictures and Frame Warp need the picture without the interface; classic copies it before the interface comes into it |
| The lighting's recording job in parts (`LARP_LIGHTING_SPLIT`) | on | off | The longest job is first in line natively (`engine/order.rs`); `1` cuts it as classic does. One pair of runs (night, 4K, 24 December): 25.2 ms with it, 25.9 without, with 3 % fewer draws in the run that had it: a hint, no result. The two pictures show no fault of it |
| Free room the unpacked textures leave on the disk (`LARP_KEEP_MIN_FREE_MB`) | 4 GiB | 40 GiB | A full system disk is worse than a slower load. With less free the store does not grow; it does not shrink either |
| Rank of the mixer's threads (`LARP_AUDIO_MMCSS`) | as others | "Pro Audio" | No crackling when the processor is full; `0` is classic's |
| A pipeline that is not there yet | a passing effect is left out for up to three seconds | the draw waits | See `LARP_PIPELINE_WAIT_MS` below |
| Frame Generation's own interface input in HDR at 4K | not given | given | Follows from the first row |

## Switches without an effect in v0.6.0 either

| Switch | Why |
| --- | --- |
| `LARP_RENODX`, `LARP_HDR_TONEMAP`, `_JOIN`, `_GAME_NITS`, `_EXPOSURE`, `_HIGHLIGHTS`, `_SHADOWS`, `_CONTRAST`, `_SATURATION`, `_HIGHLIGHT_SATURATION`, `_BLOWOUT`, `_FLARE`, `_HUE_CORRECTION`, `_GRADE_STRENGTH`, `_VIGNETTE`, `_WHITE_CLIP`, `_GAMMA_CORRECTION`, `_HUE_PROCESSOR`, `_PER_CHANNEL`, `_BLOWOUT_RESTORATION`, `_SATURATION_CORRECTION`, `_GRADE_HUE_CORRECTION`, `_DITHER`, `_RENODX_UPGRADE` | `larp-shader/src/emit/hdr_join.rs`: `HOST_WIRED` is `false`, nothing calls `hdr_join::set`, and no program in `shaders/replace` reads the constants (b13, space50) the grading would come through. `LARP_HDR_BRIGHTNESS`, `_PEAK_NITS`, `_MAX_NITS`, `_PAPER_WHITE` do have one, natively too |
| `LARP_AUDIO_DEVICE_MS` | The engine plays through `ISpatialAudioClient`; the stream the switch is for is opened in none of 374 runs of the classic version whose logs were kept |
| `LARP_VIEW_AGE`, `LARP_RTAS_COPY_BARRIER` | `larp-gpu/src/vendor.rs`: nobody asks for them |
| `LARP_KEEP_GRAPHICS_PIPELINES=0` | `larp-gpu/src/pipeline/make.rs` `retention`: everything but `base` and `all` is `drawn`, the default |
| `rr_mode`, `LARP_CACHE_MAX_GB`, `LARP_DS_TRIGGER_RUMBLE` | Read, and used by nobody |

## Switches that stay classic's

| Switch | Why |
| --- | --- |
| `LARP_PIPELINE_WAIT_MS`, `VIKING_PIPELINE_DROP_MS` | They bound how long a draw waits and leave it out after that: a first muzzle flash is missing instead of a frame being late by 30 to 80 ms. Natively everything known is made before play, and what comes from disk in play takes 1 to 4 ms (three minutes of play on 24 December: 255 pipelines, 364 ms of waiting in all), so nothing is left out. `LARP_PC_RENDER_WAIT=0` leaves draws out for tests |
| `LARP_SHADER_REPLACE=<folder>` | A program of the console's is replaced by its hash, and goes into the pack with the places its registers have there. A folder of the classic version says nothing of those. `0` and `LARP_SHADER_REPLACE_SKIP` work; the launcher says the rest does not |
| `LARP_WINE_NO_SPARSE` | It takes tiled buffers from classic's copies of memory. Natively the console's addresses are one tiled buffer (`render/space.rs`): there is nothing else to use. Native was never tried under Wine |
| `LARP_ALIAS_TILED`, `LARP_HEAP_RECOVER`, `LARP_TWIN_*`, `VODKA_SCOPED_BARRIERS`, `LARP_THIN_*`, `LARP_RT_PARALLEL` | Paths of the emulation |
| `LARP_CULL_TRACE`, `LARP_FENCE_PATHS`, `LARP_PASS_METADATA`, `LARP_LOOP_REPORT`, `LARP_INFLATE_STATS` | Reports on parts native does not have. `LARP_CARD_TIMES`, `LARP_FRAME_TIMES`, `LARP_CAPTURE*`, `LARP_HITCH_MS` work |
| `LARP_CARD_TIMES_KINDS`, `_SLOW` | `LARP_PC_RENDER_TIMES_NAMED` |
| `LARP_SMT_POLICY`, `LARP_RECORD_PRIORITY`, `LARP_RECORD_POOL_FALLBACK`, `LARP_WAIT_SPIN_US`, `LARP_CS_SPIN_FLOOR` | `LARP_CORES`, `LARP_BG_ECORES`, `LARP_TTAS_*` and `LARP_PC_JOB_LOOK` are native's for the same threads; the locks and waits the others are for are classic's hooks |
| `LARP_DSTORAGE_STORE_ZLIB`, `LARP_DSTORAGE_ZLIB_CAP_MB` | Off by default for a reason: writing what is no texture costs more than unpacking it again. The memory for it (`LARP_INFLATE_CACHE_MB`) is there |

## Trials that are off

| Switch | Natively |
| --- | --- |
| `LARP_RECOMP`, `LARP_RECOMP_*` | Not taken. Functions of the engine written anew: those for tables, constants, memory and binding are replaced by native's renderer already; the locks and queues are changed by hooks of ours that both versions have (`engine/spins.rs`, `jobs.rs`, `futex.rs`), which it would overwrite; what is left (small look-ups, a cull, bit counts) does the same work with the same instructions |
| `LARP_FAST_TANF`, `LARP_FAST_SCAN_4D9D9F0`, `LARP_RT_COLLECTOR_PREFETCH` | `engine/hotspots.rs` says why each is out: not the same numbers, a table native replaces, no gain |
| `LARP_FRAME_CATCH_UP` | Not taken: its own comment warns of uneven steps of the game |
| `LARP_SMOOTH_FRAME_PACING`, `LARP_SHARPEN_RCAS_TILE`, `LARP_DSTORAGE_LOW_IO_PRIO` | There, off |
| `LARP_ADAPTIVE_MIP_LIMITS`, `LARP_WATER_DISTURBER_ORDER`, `LARP_GI_ULTRA_RANGE`, `LARP_STATIC_SAMPLER_BIAS`, `LARP_SAMPLER_ONE_TAP` | Not taken: each changes the picture or what the engine does, none is offered or described to players, and no measurement of one is known |

## Seen in the game

On an RTX 4080 at 3840x2160 with DLSS and Ray Reconstruction, 24 December. None of these runs had a panic.

| What | Seen |
| --- | --- |
| Speed against the build before this work (`82bd7826`), night, four runs in turns | 25.52 and 25.56 ms before, 25.88 and 25.50 after; the card worked 24.4 ms in both. No difference beyond the noise (0.35 ms) |
| Sharpening | Bit for bit the classic shader's output (`the_picture_is_the_classic_versions`): RCAS, RCAS in tiles, CAS; NIS was not compared |
| VSync with 30 wanted on a screen of 120 Hz | Once the world is there every picture stays four refreshes, 33.3 ms, within 1 ms; but for the one the test's own screenshot held up |
| Night with F9 open, captures, frame times and the card's times | The parts of F9's card memory add up to its total; pictures and files are written |
| Day in HDR with 2x, neural rendering and sharpening in tiles | A clean picture, 24 frames made and 48 shown |
| Constants read past their end | They are: 80 bytes given and 84 read, 38 times a frame in the world |

Not seen, for want of the machine: AMD's processors of two halves, Intel's low power cores, Wine, cards with less memory.
