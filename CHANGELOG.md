# Changelog — Tequila

## Unreleased

### Input
- **Numpad `*`, `+`, `-`, `.` and `/` can be bound (Classic, Native and Launcher):** the F1 panel wrote names for these keys that `bindings.ini` was not read with, and the launcher did not take the keys at all. The launcher now also reads the names the game writes for punctuation keys, such as `Semicolon`.
- **A PlayStation controller no longer misses a change when a report to it fails (Classic):** vibration, trigger effects and the light bar are sent again after a short pause, as in Native. A lost report could leave the motors running until the next change.
- **A DualShock 4 keeps its vibration (Classic):** it was taken for a DualSense, whose finer haptics replace the game's rumble, so with a DualShock 4 some rumble was left out, in vehicles too. As in Native. Not yet tried with a controller.

### Stability
- **One rare crash less (Classic):** the game read a part of an object that was gone (`+0xf4e711`), seen after a trainer's "clear wanted" and "heal". It goes on to the next part now, as Native has done since #455. `LARP_CHILD_GUARD=0` turns this off with the other guards. (By **Elinchi**.)

### Performance
- **The keyboard is read in an eighth of the time (Classic):** the game asked Windows about all 244 keys 250 times a second, also with only a controller in use. It asks for the keys in use and 16 of the others in turn now, as Native does (75 → 9 µs a look on one PC). `LARP_KEYS_IN_TURN=0` asks for all of them again. Not yet tried in the game.
- **The launcher's window no longer stands still** while a start is prepared, or while the Mods page reads through the files of large mods.

### Under the hood
- **One copy of four shared crates** (Opus, libdeflate, PE reading, texture formats) and of the two C libraries under them, for Native and Classic. Nothing changes in the game.
- **One file for both versions** for eleven engine patches and input parts that Native had a copy of (the vehicle buffer pool's guards, the node locks, the watchdog's table and others).

## v1.1.0 (2026-12-31)

- **Shader compatibility:** Native rebuilds `render.pack` automatically once at the next start, and Classic refreshes changed programs automatically (#502, `tequila-dev#349`). No reinstall is required.

### Regression Fixes & Streaming Overhaul (from v1.0.0 & v1.0.1-rc1)
- **Mesh packing disabled by default (Classic and Native):** `LARP_MESH_PACK` now defaults to `0` while keeping `LARP_MESH_TRIM` intact, restoring clean vehicle and world geometry after the regressions reported in v1.0.1-rc1.
- **Safer texture streaming defaults & adaptive pacing (Native):** Sharper Textures (`texture_distance`) defaults to off with escalating calm backoff, VRAM headroom gating, and steadier held allowance (`Ememas07#116`, never latching a cap while off); `model_detail` defaults to `1.0` and `textures_at_speed` defaults to `game`. Brand-new texture creation scales adaptively on slower frames, hurried (awaited) textures drain first, overflow clamps `texture_distance` back to `1.0` while in-world without dropping queued jobs, relief lifts the frame budget so fast driving never starves the 256 MiB row pool, `fetch_back` respects governor tightness (`Ememas07#118`), and the unused-texture cache scales dynamically with free VRAM counted without itself (`#513`, `LARP_PC_KEPT_BY_ROOM=0` opts out).
- **VRAM pressure & 4 GiB card tier (Native, #453):** Adds a dedicated 4 GiB card tier alongside 6 GiB and 8 GiB, tracks WDDM demotion and DXGI overage bytes on constrained (`< 10 GiB`) cards with a 64 MiB hold threshold so residual post-alt-tab demotions and roomy 10+ GiB cards step back down cleanly.
- **View-friendly mip fading (Native, #506):** Quantizes `ResourceMinLODClamp` steps (`1/8` mip, `1/4` under Wine) to avoid descriptor/view exhaustion during heavy streaming.
- **Safer DLSS SR recreation, Ray Reconstruction Auto → D & glass-ray sync (Classic and Native, #491, `Ememas07#113`, `#122`):** Recreates DLSS Super Resolution on a dedicated queue off the engine command list with one retry before refusing and immediate refusal on worker disconnect. Ray Reconstruction `Auto` now defaults to Preset **D** (reducing vehicle and road ghosting), clears stale auto-hold after paced frame-generation presents (`Ememas07#116`), and syncs redirected glass-ray parameters once per presented frame regardless of active upscaler (DLSS, FSR, XeSS, or TAAU).
- **Finer hair (Darner) on by default (Native):** Enabled by default with DLSS and DLAA for thinner strands and less blur close up; opt out under Launcher → Upscaling or with `LARP_PC_RENDER_HAIR=0`.

### HDR, Shaders & Visuals
- **RenoDX.4 defaults & LUT fixes (Classic and Native):** Defaults the RenoDX.4 tone-mapper row to Vanilla, uses `white()` in Native `layer_constants()`, bounds `BYTES_IN_HEAP` shifts in Classic even outside table paths, guards the RenoDX.4 LUT baker against invalid `b_lut[0]` entries, and shares `declares_layer_constants` so offline pipeline checks match the runtime root signature.
- **Bloom negative-channel clamp (Classic and Native, #502):** Prevents negative channels from blowing out bloom on bright highlights.
- **Radeon lamp shadow barrier fix (Native, `tequila-dev#349`):** Fixes local ray-traced lamp shadow barriers across five compute shaders.
- **More accurate lighting & RTX 50 guards (Native):** Updates `own_bytes_shown` 16-byte alignment for light estimation (Suspect #179 / Mandy), adds ground-tile, skin-pack, and cloth-on-skin barriers (Darner), disables glass-ray decimation while DLSS Ray Reconstruction is active (Darner), and guards RTX 50 breaking-glass hangs (`LARP_BROKEN_GLASS`, Suspect #151/#158).

### Performance & Stability
- **OptiScaler + DLSS INT8 mutual exclusion (Classic, Native & Launcher):** Prevents startup crashes by enforcing mutual exclusion in config, launch environment, and UI without deadlocking controls when switching upscalers to FSR, XeSS, or Off.
- **Upstream peer stability & perf fixes (Native, GPL-3.0):** Adds ADS/scoped-zoom selection range cap (`aim_selection.rs`, #423) and 262,144-slot GPU release lists (`release_lists.rs`, Rum/PengVIn/Coroq); upgrades Streamline FG input copies to a 4-slot ring matching `KEPT=4` with safe cold-slot eviction and lock ordering (Rum); falls back to read-only `pipelines.bin` when locked by antivirus or other tools (Suspect #152); honors Async Compute Off across five recording threads (Darner); and logs caller details on impossible streamed-memory requests (Darner).
- **Additional integrated fixes:** `Ememas07#96` (title size), `Ememas07#97` (E8 call-hook chain), `Ememas07#100` (frosted-glass F9 micro-pills), `Ememas07#108` (last autosave shown on Native Quit Game screen), `Ememas07#114` (Ray Reconstruction history-filled water pixel preservation, `LARP_RR_RAW_GLASS=0`, and `LARP_RR_RAW_SPECMV=1`), `Ememas07#124` (deferred `ClearArea` crash fix at `+0x50b2645` during teleports and legacy `fg_backend=ngx` → `auto` migration), `Ememas07#126` (RTGI Ultra mirror atlas narrowed to 16 without experimental RT, and accurate OOM `+0x2219650` and 30-second hang watchdog `+0x2215c35`/`+0x23cf683` crash messages), `recompdev#480` (saves), `#483` (job room, `PARTS=30`), `#485` (Turkish), `#486` (Windows GPU order), `#487` (`laid_as_light` at all resolutions), `#492` (fast startup flight), `#494` (scope look), `#496` (Native Photo Mode pictures omit Tequila overlay panels), `#499` (shooting range KBM, Classic and Native), `#504` (RTX 50 3×/4× tick hold), `#505` (`scene/go.rs`), `#514` (`wheelguard` crash fix at `+0x26ea7a` when ground under a wheel unloads, `LARP_WHEEL_GUARD=0` opts out), and `#515` (command-list memory reset after 100 uses under Wine, `LARP_PC_LIST_USES=0` opts out).

### Launcher, Mod Manager, Input & Translations
- **Mod Manager v2 upgrades (`Ememas07#95` & UX):** Adds Replace/dedup/mirroring while keeping VISE packages intact, detects externally modified mod files with one-click **Accept changes**, converts raw RPF9 archive entries into Native virtual overlays using `or-io` without bundled keys (`Ememas07#121`), preserves sounds in optional-only releases, ignores empty `compat` folders, and retains deduplicated shared runtime DLLs in `shared` with automatic handoff so disabling or removing a provider never breaks another enabled mod (with GC and Undo history support plus per-file error tolerance in the overview).
- **Dev updates opt-in & Version Menu (`Ememas07#107`):** Development updates now default to **off** with a one-time migration (`dev_updates_reviewed`) so players only receive pre-releases when they opt in, and a quick Version Menu beside the version number lists recent releases and release candidates (clearly labelled Experimental) while keeping full Rollback in Settings.
- **Dated exports & Benchmark V2 (Experimental) (`Ememas07#121`, `#124`, `#125`):** Launcher, F1, and F10 settings/controls exports and import backup folders include local date and time so repeated exports never overwrite each other; Benchmark V2 (Experimental) adds 10 selectable scenes, presets, custom scene files, and length scaling on a copy of saves.
- **Marketplace & Launcher controls:** Paginated Marketplace (`#489`) and archive filtering (`#501`), MSI Afterburner detection (`#488`), FPS Cap range `10..=1000` (`#495`), Console-Level Detail toggle (`#498`), `OptiScaler.ini` merge preserving cross-vendor routing (`#500`) plus full cleanup failure reporting and env removal when off, AMD-only toggles displayed as off on non-AMD GPUs while preserving saved config, Ryzen X3D SMT warning (`#503`), accurate CPU Profile async-compute status note, NR Preset names (`Auto`, `A`, `B`, `#517`), support reports naming the last session's version (`Ememas07#117`), one-click Version Rollback with RC release-notes lookup, RTL `.scale-tick` layout fix, and `(AMD Radeon)` hints.
- **RTX 50 & controller UX:** Streamlined RTX 50 upscaling banner, best-preset logic, and collapsible optional NR runtimes; configurable **Screenshot** hotkey (`F12`, rebindable or clearable, `Ememas07#115`); opt-in DualSense **Phone Calls on Controller** speaker routing with Bluetooth anti-clipping (off by default, `Ememas07#112`, `LARP_DS_PHONE_CALLS=1`); and `Triangle/Y + D-Pad Down` first-person camera chord in game settings, Native input, and launcher labels.
- **100% translations across all 15 launcher languages:** Backfills `ar`, `de`, `es`, `fr`, `it`, `ja`, `ko`, `pl`, `pt-BR`, `pt-PT`, `ru`, `tr`, `vi`, `zh-CN`, and `zh-TW` to 100% coverage (`2,047` template keys / `2,049+` per locale, verified placeholder parity).
- **Attribution:** Updated `ATTRIBUTION.md` for all upstream GPL-3.0 contributions.

## v1.0.1 (2026-12-30)

- **Shader compatibility:** nothing has to be installed again. The native version makes its `render.pack` anew once at the next start, and Classic prepares its shaders once more (#459, #465). Each takes a few minutes.

### Ray Tracing
- **Steady Indirect Light no longer lets light reflected from walls and floors flicker (native version, off by default):** soft patches at night lit up and faded though nothing moved, and thin edges boiled. The game's rays for that light come round after 32 frames, but it kept 16 at the most, so it forgot a lamp before it was found again: it keeps a whole round now. And DLSS shifts the picture within a pixel in every frame, so a railing's pixel is now the railing and now the wall behind it, which was taken for something that moved, and the light was dropped: the same surface is looked for right beside it now. All the rays stay. It costs frame rate (63 to 59 FPS on an RTX 5080 where it was measured), so it stays a choice: Steady Indirect Light in the launcher or F10, or `LARP_STEADY_INDIRECT_LIGHT=1`. (With Darner #1273 by nandakoin.)
- **Plants no longer flicker at dusk and at night (native version, with Max Ray Tracing or Steady Indirect Light):** patches of light came and went on crops, grass, bushes and trees. A blade or a leaf is a pixel or two wide, so with DLSS's shift of the picture its pixel shows another surface in the next frame, and the light kept for it was dropped. It takes the light kept for the likest pixels around it now, and lets go of it when the light around really changes. In a captured field the patches move by 1.3 to 1.6% and not 3.5 to 5.1%, on trees lit by a flood light by 2 to 5% and not 5 to 13%. On an RTX 5080 at 2560x1440 the pass takes about 0.2 ms more with Max Ray Tracing and 0.6 to 0.9 ms more with Steady Indirect Light. Light that changes takes a few frames longer to reach plants. **It needs one of two settings:** Max Ray Tracing, which itself needs DLSS and Ray Reconstruction, or Steady Indirect Light. With both off you get the game's original lighting, flicker included. Restart the game after changing either one. (By **Alfex**, with the far light rule by **nbidal18**, `Ememas07#26`.)
- **Goods on shop shelves no longer make the light around them flicker (native version, `Ememas07#84`):** caps, bags and other things drawn at an offset from their place counted as moving in every frame, so the light around them started over each time. They count as moving now only when they do. Seen fixed in a shop on an RTX 5080 with Max Ray Tracing; light behind moving cars and people has yet to be checked. (By **r3d**, shared by **3DpCode**.)
- **PS5 Pro RT turns on Steady Indirect Light (native version, `Ememas07#59`):** the switch stays off by default and can be turned off again after the preset. The other presets set it back to off. The light itself takes less card time: 2.6 to 2.2 ms at rest where it was measured. (By **3DpCode**.)
- **Max Ray Tracing reflections write in the card's memory (native version, `Ememas07#75`):** the list of what reflection rays hit no longer goes over PCIe. In front of a glass door on an RTX 5090 that pass went from 2.5–2.8 ms to 0.4–0.5 ms, and Dolby Atmos over HDMI no longer dropped out. (Found, fixed and measured by **Edward Nygma**, brought in by **Kole**.)
- **Ray-traced local shadows stay at Low on Radeon (native version, `Ememas07#73`):** above Low, RX 7900 and RX 9070 cards could stop answering (`DEVICE_HUNG`). They are held at Low until the trace itself is fixed. `LARP_RT_LOCAL_SHADOWS_ABOVE_RETAIL=1` lets them run higher. Other cards keep every level. (By **Kole**.)
- **Two vehicle crashes are fixed (native version, #472, #475):** the game could end when a vehicle was frozen in place while its physics ran (`0x80000003` at `+0x3bf4`), and when the road junction a vehicle was driving towards was unloaded, for example within seconds of the player being moved far away (`0xc0000005` at `+0x4f4a401`). Both were met in test scenes, not in ordinary play. `LARP_VEH_CONTACTS=0` and `LARP_JUNCTION_GUARD=0` turn them off. (By **napfkuchen1**.)
- **A likely cause of the Radeon lamp shadow hang is mended (native version):** two of the programs for ray-traced local shadows shared a counter that Radeon cards count wrongly, and rays for places that do not exist could stop the card. On an RX 6000 card with made-up lamps the hang went from 28 of 51 runs to none of 82. RX 7000 and RX 9000 have not been tried, so Radeon stays held at Low; testers can use `LARP_RT_LOCAL_SHADOWS_ABOVE_RETAIL=1`. (By **r3d**, shared by **3DpCode**.)
- **Crowds no longer rebuild their ray-tracing structures in every frame at Low (native version, #450):** a frame may keep 500 MiB of them, as on the larger console, in place of 250. At a crowded airport terminal on an RTX 3070 8 GB the worst stop went from 21.8 to 29.8 FPS with a limit of 30. Cards with less than 7 GiB keep the old number, and those with 10 GiB or more had more already. `LARP_RT_ROOM=0` goes back. (By **Avngr001** in Darner, ported and measured by **BadmanMassive**.)

- **Leaf shadows as on the PS5 Pro (Classic and Native, off by default, `Ememas07#76`):** with `LARP_PRO_LEAF_SHADOWS=1` a tree's ray-traced sun shadow is a soft shape and not grain: the leaf's texture is read at a level by the sun's width and the distance, layered leaves count their second texture, and blocks that hit nothing but leaves get fewer rays. Leaves in the wind may show blots for that. It takes effect at the next start, needs no new `render.pack`, and does nothing while the raw shadows for Ray Reconstruction run. (By **3DpCode**, after **AyyLMAO**.)
- **Water in Ray Reconstruction is a choice now (Classic and Native, off by default):** v1.0.0 always had it in Native and never by default in Classic. If water flickers at night with Ray Reconstruction, try Launcher → Upscaling → Water in Ray Reconstruction. GeForce RTX only.

### Resolution, Upscaling & Visuals
- **Opt-in XeSS Multi-Frame Generation across GPU vendors:** OptiScaler + `dlssg-to-xefg` now offers a route for detected NVIDIA, AMD, and Intel adapters where XeFG supports the hardware. AMD/Intel require the complete Streamline runtime; the launcher checks this before enabling the route, keeps `Dxgi=false`, and starts without the OptiScaler override when the stack is incomplete.
- **`dlssg-to-xefg` build 37 (was build 34):** the frame generation plugin's makers list less blur at the screen's edges, fewer doubled markers in the middle of it, a steadier interface over lit walls, and faster kernels for AMD's Windows Vulkan driver. If you have build 34, press Repair beside it under Runtimes; until then it keeps working. Not yet tried in the game by us. (Asked for by **Exefer**, plugin by **FakeMichau**.)
- **Fewer dots in leaves, hair and shadows (Classic and Native, `Ememas07#87`):** the game repeats the same 8 dot patterns, so DLSS kept meeting the same dots and they stayed in the picture. The pattern now runs on to 64 pictures. `LARP_LONG_NOISE=0` turns this off. (After **LarpSandwich Native**.) By **freshdyn0**.
- **Resolution on Auto goes by your screen (`Ememas07#49`):** the launcher named no size, so Series X was drawn at 3840x2160 whatever the monitor. Auto now takes the largest of the game's own 16:9 sizes that fits the screen, at most the console profile's, and says which one that is. On 1440p and 1080p screens that means less GPU load and VRAM and a slightly softer picture: choose 3840x2160 by hand to have the old one back. In Native it goes by the monitor chosen in the launcher, in Classic by the primary one. A Resolution chosen in F10 or in `settings.ini` counts before Auto, and the size shown and the VRAM estimate go by it too. 4K screens, Series S, Ultrawide and a size chosen in the launcher are as before. (By **Kole**.)
- **Render scale slider (#426):** Launcher → Settings → Upscaling has a slider from 33% to 100% under the upscaler mode, with the presets marked on it and the sizes it comes to. A value in between is saved as a number (`upscaler_mode = 0.75`), and F1 and F10 show it as a custom percentage. Classic takes it at launch, which locks its in-game mode row for that session. (By **albiiced**.)
- **Rain no longer starts under a clear sky as early (Classic and Native):** Rain Fix let the first drops fall as soon as the weather began to turn, and the last ones until it had turned back. It waits now until 30% of the change is done and stops as much earlier, with a smooth rise and fall: about 45 seconds each way in the hour that was measured. A full shower, changes between two rainy weathers, the weather's own timing and the Rain Fix choice in F10 are as before. How well it meets the clouds has yet to be seen in the game.
- **Street lamps light the road from afar (Classic and Native, `Ememas07#90`):** globe lamps lit the ground only within 60 m, so streets ahead were dark at night. They now do up to 850 m. `LARP_STREET_LAMPS=0` turns this off. (After **crsN**'s Nightlight Fix and **LarpSandwich Native**.) By **freshdyn0**.
- **Third-person FOV (Classic and Native):** a slider from 70 to 120 for the camera behind the player, beside the one for first person, in F10, in the launcher (Game & Paths → Camera) and as `third_person_fov` in `settings.ini`. About 84 is the game's own view, and the default leaves the camera alone. Zoom keeps its ratio, and cutscenes and scripted cameras keep their angle.
- **Depth of field in cutscenes only (native version, #425):** a third choice, `cutscenes`, between Off and On blurs while a cutscene plays and never in play, in the launcher, F1, F10 and `settings.ini`. The default is unchanged, and Classic treats it as On. (By **albiiced**.)
- **Waves in shallow water at the right speed (Classic and Native, `Ememas07#89`):** they went one step a frame, so too fast above 30 fps. They now go by the clock. `LARP_WATER_STEP=game` turns this off. (After **LarpSandwich Native**.) By **freshdyn0**.
- **DLSS Frame Generation no longer stays at 15 real FPS (native version, `Ememas07#74`):** the way out of that lock now also works in 3x and 4x on an unlocked RTX 40, and with a frame limit above 30. (By **Kole**.)
- **Filling gaps at camera cuts is a choice now (native version, off by default, #432):** with DLSS Frame Generation it shows the last picture once more when a frame comes late, so a camera cut does not flash. It was on by itself on RTX 50. A tester's RTX 5070 Ti at 3x had a frame of 50 to 60 ms about every second with it, so it is off on every card until that is explained. Launcher → Upscaling → Fill gaps at camera cuts, or `LARP_PC_FG_FILL_GAPS=1`. (By **mayathaim-hue**, measured by **dd-drs**.)
- **Frame Generation in 3x and 4x at a frame limit (native version, #389):** after a camera cut or when the limit changes, frames move to the limit's beat over some frames instead of at once, which made pictures late. An RTX 20 or 30 with an unlocker is no longer taken for an RTX 40, so the driver paces its 3x and 4x again. 2x and XeMFG are paced as before. Tested without the game. (By **Rahkiin27**.)
- **Chromatic aberration can be taken out of menu blurs and scope lenses (#459):** `LARP_CHROMATIC_ABERRATION=0` in the Debug tab. Without it the picture is the game's. Changing it prepares the shaders once more. (By **dd-drs**, after **PengVIn**.)
- **Photo Mode keeps the quality of play (native version, `Ememas07#80`):** shadows follow the free camera and not the player, and reflections and indirect light settle fully while the camera rests. `LARP_PHOTO_MODE_QUALITY=0` turns this off. Tequila's passive panels are hidden in Photo Mode (Classic and Native) and are not in the photos Native saves; `LARP_PHOTO_MODE_HIDE_OVERLAY=0` shows them. (By **jorjanion**.)
- **XeMFG takes 3× and 4× from its own menu:** while XeMFG is on, the launcher greys out 3× and 4× of Frame Generation and says why: keep 2× there and choose 3× or 4× in the MFG-Unlocker menu (Backspace) while you play. A saved 3× or 4× is set to 2× with a notice and comes back when XeMFG is turned off. (Found by **Hank**.)
- **Quick card for DLSS 5, colour and ray tracing (native version, off by default, #448):** a small card in the lower right corner that leaves the picture in sight while its options change, with looks, three slots, a comparison with the game's own picture and a Neural Rendering resolution that follows a frame rate. `LARP_QUICK_CARD_KEY=f6` (or another key that `overlay_key` can have) opens it. A key that a mod or another panel has stays theirs, so JF PC Native Controls keeps F2. While the card shows, it has the arrows, Page Up, Page Down, Home and End, and the game does not get them. Looks, slots and the comparison last until the game ends. End saves. The card is in English only. (By **XUtility**, adapted.)
- **FSR Native AA draws at the full size (native version, `Ememas07#83`):** at 1920x1080 it drew 1072 lines, and with the Series S profile two thirds. It draws the whole output now, as DLAA does, on Series S up to 2560x1440. That costs more GPU time and VRAM than before. (By **zadyma**.)
- **AMD Foliage Fix also works in Native (`Ememas07#83`):** the launcher's switch against dark, jagged outlines around trees was for Classic only. Changing it can prepare the shaders once more. Tried on RX 6000 only. (By **zadyma**.)
- **AMD Anti-Lag 2 stays as you set it (native version, off by default, `Ememas07#83`):** the choice in F10 was forgotten when the game closed. (By **zadyma**.)
- **Finer hair is on with DLSS and DLAA (native version):** thinner strands and less blur close up. It was a Debug tab experiment. FPS cost and shimmer in motion have not been measured. Launcher → Upscaling → Finer hair turns it off; a change makes two shaders anew at the next start.

### CPU Performance
- **Less card and processor work in many places (native version):** shaders for vehicles, people, foliage, water, fog, hair, shadows and reflections skip work without effect and start their reads earlier, and several loops of the game's jobs take fewer cycles. The Debug tab lists a switch for each of those loops (`LARP_TICK_…=0`). (By **thefrizzynero**.)
- **Shaders created together are loaded together (Classic and Native, `Ememas07#91`):** when something new is drawn, the shaders the game created right beside its own are taken from disk ahead of their first draw. It needs 4 GB of free memory and compiles nothing. `LARP_SHADER_KIN=0` turns this off. (After an idea of **LarpSandwich Native**.) By **freshdyn0**.
- **Less processor work per draw (native version, #398, #399, #404, #406):** looks up a draw's bindings directly in the place of a binary search, hashes short keys in place, and compares buffers with AVX-512 on processors that have it (`LARP_PC_AVX512=0` goes back to AVX2). Threads that record at the same time no longer share one lock for the table of textures (#406, `LARP_PC_TEX_SHARD_OPT=0` goes back to one). The picture is the same. (By **Sebastiannnnnnnnnnnnnnnn**.)
- **Driving fast no longer waits for textures (native version, #449):** v1.0.0 held streamed textures back to 128 a frame, and fast driving stuttered. Only new textures are paced now, and none waits longer than 100 ms. **If you set `LARP_PC_TURN_SMOOTH=0` for v1.0.0, remove it:** it takes that limit away. Launcher → Advanced → Extra smoothing when turning, off by default, paces more of the work, with the same limit.
- **Lighter 3D model data on NVIDIA cards (Classic and Native, `Ememas07#92`):** models hand their 16-bit values to the pixel program two to a word, so the card works on more of them at a time. Native had this until December 25 and has it again; Classic has it for the first time. `LARP_MESH_PACK=0` turns this off. The native version prepares its shaders again once. By **freshdyn0**.

### Memory
- **Shader preparation stops when the driver refuses every pipeline (native version, `Ememas07#81`):** on two PCs it started again up to 30 times for nothing. When 128 are refused for want of memory, none could be made and at least 4 GB are free, it ends at once and says what to do. Whatever was already made is kept. (By **Kole**.)
- **12 GB cards keep more textures ready (native version, `tequila-dev#350`):** the VRAM governor emptied the texture cache as soon as less than 1.5 GB was free. It starts at 1 GB now, and memory that Windows moved out counts only while the card is nearly full. It counts while the governor is on, see below. `LARP_MEMORY_GOVERNOR_FIX=0` goes back. (By **thefrizzynero**.)
- **A way round Windows moving the game's memory off the card (native version, #463):** on some Windows Insider builds the game ran at 0.5 to 3 FPS with gigabytes of VRAM free. Native notices that now and asks for a restart, and from then on copies its buffers to the card, until Windows, the driver or the card changes. `LARP_PC_RENDER_GPU_UPLOAD=1` keeps the old way. (By **johnshepherdxyz**.)
- **Cards of 10 GB and more keep their texture cache at 85% of the memory limit (native version, `tequila-dev#248`):** it was cut to 48 MB there and filled again, over and over. (By **thefrizzynero**.)
- **The graphics memory governor is off by default (native version):** it freed unused textures early when graphics memory ran short, and players reported stutter from it. The basic memory limits stay on, and the game still notices memory that Windows keeps off the card (#463). If it stutters when memory runs short, most likely with 6 or 8 GB, turn it on in Launcher → Advanced → Graphics memory governor. Reports for either setting are welcome.

### Map, Input, Mods & Launcher
- **Hotkeys (Classic, Native and launcher, `Ememas07#86`):** the keys for Neural Rendering (F3), keyboard driving (F5), the mouse release (F6), first person (F7) and vehicle auto-center (F8) can be changed or turned off, in F10 → Controls or on the launcher's Controls page. A game control on one of these keys now has it first, and in Native F3 and F7 can be used for the game. (By **Kole**.)
- **Ray Reconstruction leaves alone what the game let go (native version, #482):** for some frames it could still use a texture that was about to be freed, which can stop the card. Found by reading the code; no reported crash is known to come from it. (By **ranyery**, after **trustno1-coder** in Darner.)
- **More complete logs after a freeze (native version, #481):** when the game ends itself after half a minute without progress, the log now says where every thread stood at all seven places where that can happen, not three. It does not prevent the freeze. (By **ranyery**, after **trustno1-coder** in Darner.)
- **Vehicle radio (Classic and Native, `Ememas07#85`):** the source list now really shows the keys that move it (I and K) and not a mouse. The fix in v1.0.0 did not reach that icon. (By **Kole**.)
- **Ray tracing on NVIDIA under Linux (native version, #471):** ray-tracing structures that take updates keep their full size under Wine, as in Classic. Updating the smaller copies could take the card down. It uses some more memory, and other causes of a hang remain. `LARP_PC_RT_KEEP_WHOLE=0` goes back. Windows is as before. (By **BadmanMassive**, after **dekrom** and **lysergia25**.)
- **A rare case of old picture data is closed (native version, #477):** when both of the card's queues wrote a texture in the very frame in which the game first asked to read it, the game could keep the older contents until the texture was written again. Found by reading the code, not seen in play. (By **ranyery**.)
- **One rare crash less (native version, #455):** the game read a part of an object that was gone (`+0xf4e711`). It goes on to the next part now. `LARP_CHILD_GUARD=0` turns this off with the other guards. (By **Elinchi**.)
- **Saving at high frame rates (Classic, `Ememas07#88`):** the game counts the time a save may wait for a buffer in frames of 30 fps, so above that it gave up too early. Classic now has the fix Native had. `LARP_BUFFER_DEADLINE=0` turns this off. By **freshdyn0**.
- **An endless loop on the card has a guard now (Classic and Native, #465):** the clean-up of the visibility heap went some four billion rounds when its count was 0, which no card finishes. It has nothing to do then. Whether this loop was behind reported hangs is not known. (By **trustno1-coder** in Darner, ported by **BadmanMassive**.)
- **Xbox trigger vibration (Classic, `Ememas07#79`):** the "Xbox impulse triggers" switch now works in Classic as in Native: braking, wheelspin, gear changes and impacts of your vehicle are felt in the triggers, scaled by the game's Vibration & Haptics Strength. It rests in menus, on the map and when another window is in front. It needs exactly one Xbox controller, and leaves the triggers to the Impulse VI mod when that is loaded. `LARP_IMPULSE_TRIGGERS=0` turns it off. (By **freshdyn0**.)
- **DualSense haptics as strong as in Native (Classic, `Ememas07#78`):** with the PS5 feel they were about twice as strong, and were cut off at the limit over Bluetooth, which felt like a buzz. The automatic gain is -6 dB now and strong Bluetooth effects are eased towards the limit. A Haptics Gain of 0 brings the old strength back. (By **freshdyn0**.)
- **Chinese launcher, Marketplace:** a Chinese players' community (Vre+, a third-party site) is there as a source from the start, only while the launcher itself is in Simplified or Traditional Chinese. In other languages it is neither shown nor asked anything. Switched off or removed it stays so, a source you added yourself stays yours, and nothing is installed without you.
- **Typing Chinese, Japanese or Korean in the launcher:** the Marketplace and settings searches no longer break off a word that is still being composed when a source finishes loading. (Reported by **Vre**.)
- **Marketplace, most downloaded:** a new order, there when a source gives download counts. Mods without a count come last.
- **Chinese launcher, the name of the Vre+ source:** old default names change to the new one by themselves, and a name you chose stays.
- **Minimal F9:** the VRAM limit has a decimal too, 5.8/6.5G in place of 5.8/6G (Classic and Native).
- **Chinese launcher:** the Mods page has a small line with a link to a Chinese players' community, a third-party site. It shows only while the launcher itself is in Simplified or Traditional Chinese, and opens your browser only when clicked.
- **No time left above 30 minutes while shaders are prepared (Classic and Native):** a longer estimate is too uncertain, so only the progress shows until 30 minutes or less are left. It used to stay at "about 30 minutes left", and the Classic card in the game showed hours.
- **Idle power saver notices the mouse on maps and menus (#71):** with Native's paused-game saver enabled, cursor movement, wheel turns and DualSense touchpad map movement count as activity. F9 and F10 say when the resulting 5 FPS is intentional. (By **Kole**.)
- **Experiment: controller sounds on a DualShock 4 over Bluetooth (native version, off by default):** `LARP_DS4_BT_AUDIO=speaker` or `=headset` plays the phone, the menus and the police radio on the controller. On a DualShock 4 v2 the speaker played, and rumble worked at the same time; a v1 and headsets still need testers (`native/docs/DS4_BT_AUDIO.md`). Without the variable nothing the controller is sent changes.
- **Exit Game asks the game's own "QUIT GAME?" (native version, `Ememas07#69`):** the Exit Game row in the pause menu opens the game's own question instead of Tequila's, and the second Exit row under Game is hidden while it does. Where the game's question cannot be opened, or a yes to it would not end the game, Tequila asks as before and the row under Game stays. `LARP_EXIT_GAME=0` still leaves the menu as the console has it. (By **albiiced**.)
- **VISE packages stay whole (#427):** the Mod Manager installs a `packages/<id>/` folder with a `vise.mod.json` as it is, for Classic and Native, in the place of spreading its scripts and plugins over the shared folders. (By **albiiced**.)
- **No second copy of VISE Runner (#428):** where VISE Runner is in the library, a mod that brings its own copies of those files is installed without them, and the Mod Manager says how many it left out. (By **albiiced**.)
- **Brazilian Portuguese (#408):** the launcher, the native menus and the trophies are translated in full, with wrong and inconsistent texts corrected and the trophy names from published trophy lists. Mod Manager and Debug texts that no language could translate now can be. (By **lukelemosp**.)

## v1.0.0 (2026-12-30) — RenoDX.4 HDR, Full Ultrawide, LOD & Anti-Pop-In Overhaul, D3DKMT VRAM Governor, Native Perf & Launcher Milestone

- **Shader compatibility:** `render.pack` rebuilds automatically once on first launch in Native (takes a few minutes; no reinstall needed). Classic keeps your existing cache and updates only changed programs.

### LOD, Anti-Pop-In, Shaders & Native Engine Optimizations
- **3D trees, smooth LOD & pop-in overhaul (`#157`–`#161`):** pairs near 3D tree draw distance and far imposter thresholds together (`LARP_TREE_REACH`, `LARP_TREE_DISTANCE`), delays tree imposter handoff for 12 frames while restoring per-instance prop fades and large-tree overlap (`LARP_TREE_CHANGE`), replaces the 5-step 2×2 dither mask with a 16-step rotating mask, 400 ms timed LOD crossfades with 3% hysteresis and 15-frame streamed geometry fade-in (`LARP_LOD_GRADIENT`, `LARP_FADE_IN`), scales nearby texture LOD with `draw_scale` and upscalers while retaining detail at speed (`LARP_TEXTURE_DISTANCE`, `LARP_TEXTURES_AT_SPEED`), and scales model/pedestrian detail by output height (`LARP_MODEL_DETAIL`, `LARP_PEOPLE_DETAIL`).
- **250 ms texture mip fade & stability guards (`#162`, `#163`, `#165`):** fades streamed texture mip transitions over 250 ms via `ResourceMinLODClamp` (`LARP_PC_TEXTURE_FADE`), guards the 47,500-entry visible list against overflow (`LARP_PC_VISIBLE_GUARD`), retries early startup frame heaps (`LARP_PC_EARLY_HEAPS`), indexes shared render-target pages (`LARP_SHARED_PAGES`), and enforces a unified per-frame upload/mip budget on camera turns (`LARP_PC_TURN_SMOOTH`).
- **WDDM D3DKMT VRAM governor & DLSS reset retirement (`#164`, `#166`):** tracks real WDDM local-resident vs demoted shared memory (`LARP_MEMORY_GOVERNOR`) to trim caches before PCIe spills, and retires completed DLSS/NGX feature handles before rebuilding the upscaler to eliminate mode-switch memory spikes.
- **CPU, GPU, RT & 15 optimized shaders (`#167`–`#178`):** batches adjacent stream-pool commits/decommits (`LARP_PC_STREAM_SMOOTH`), hands off batches of 8+ finished graphics command lists before waits (`LARP_PC_HAND_OVER`), defers unused UAV entries and trims copy barriers (`LARP_PC_BARRIER_V2`), cuts queue lock scans in split recording (`LARP_PC_ORDER_V2`), trims per-draw/dispatch recorder overhead (`LARP_PC_RECORDER_V2`), packs 4 buffer SRVs per cache line (`LARP_PC_VIEWS_V2`), skips empty shadow-table address regions (`LARP_PC_BUFFERS_V2`), caches ordered RT prebuild sizes (`LARP_PC_RT_V2`), groups ready file uploads (`LARP_PC_DMA_FILES_V2`), and optimizes 15 heavy Native compute, pixel, and volumetric/fog shaders with zero visual loss.

### HDR, Ray Tracing & Visuals
- **RenoDX.4 HDR & Native LUT bindings (#191):** ports RenoDX.4 across Classic and Native with 21 live F10 calibration/grading controls (`hdr_ui_nits`, `hdr_tonemap`, `reno4_peak_nits`, `hdr_game_nits`, `hdr_gamut_target`, exposure/contrast/saturation/highlights/shadows/bloom/flare/vignette, etc.) and fixed `b13 space50` LUT buffer bindings. Classic offline pipeline checks now declare `b13 space50` too.
- **Ray Reconstruction jitter & auto exposure (Darner #1229):** at least 32 jitter positions and no auto exposure in Classic and Native without recreating the feature every frame.
- **Ray-traced sun & local shadows above Low:** `rt_local_shadows` and `rt_directional_shadows` above Low work again with foliage/fence alpha shadows and paired sun shadow tile writers (`LARP_PAIRED_SHADOWS=0` reverts). (From **Fidelity** by **808squigg** and **larp-more-better** by **r3d**.)
- **Steady Indirect Light & foliage (`Darner #1273`, `LARP_STEADY_LEAVES=1`):** removes far balcony/ceiling lamp flicker dots, adds an opt-in `LARP_STEADY_LEAVES=1` swaying-foliage build, and fixes Classic dusk far trees/water flicker (`Ememas07#26` by **nbidal18**).
- **Power cables & tree fade (#359, `LARP_TREE_FADE`):** keeps power cables clean lines with upscalers (**dd-drs**), lets `tree_quality`/`imposter_quality` above stock take effect, and allows `LARP_TREE_FADE` crossfades up to 100 m.
- **Opt-in Windows Dolby Vision:** preserves Dolby Vision metadata isolation alongside RenoDX HDR10 metadata.

### Full Ultrawide & Custom Resolutions
- **Full 16:9 Ultrawide UI, cutscenes & mini-games (#314):** keeps HUD, menus, films, credits, title cards, scopes/binoculars/camera overlays, and mini-games at 16:9 shape (`larp-wide`), removes cutscene side bars, and adds `hud_placement` (`Centered` / `Screen edges`). (By **sikrohytv125**.)
- **`3840x1200` (32:10) & arbitrary even custom `WxH`:** adds the official `3840x1200` preset and accepts any even custom resolution (`640..=7680 × 360..=4320`) across Launcher, Classic, and Native (including single-field editing and `LARP_RESOLUTION` env parsing).

### AMD Radeon, NVIDIA, CPU & VRAM Performance
- **AMD Radeon optimizations:** keeps render targets and depth in graphics-queue layout on AMD (`LARP_PC_RENDER_NEAR`), lowers light-probe placement to an 8-cell loop (`Darner #1346`), and adds a Launcher AMD Radeon callout for the optional water sparkle workaround.
- **Native RT, barriers & CPU scheduling (`Darner #1364`, `Darner #1350`, `#392`):** caches dynamic BLAS update scratch and unpacked index buffers, gathers non-RT light only for passes that read it, warms LIFO worker wakes (`futex`), uses in-place D3D12 barriers and batched stale view sweeps, scales `mimalloc` purge delay safely above 20 GiB RAM, and enables `ABOVE_NORMAL` process priority on 14+ logical CPUs (`LARP_PC_PROCESS_PRIORITY`).
- **Frame Generation & NVIDIA Dev Mode stutter fixes (`#389`, `Ememas07#47`):** holds ticks in 3×/4× FG on RTX 40 like 2×, falls back to driver pacing in DLSS 2× when held ticks halve 30 FPS (e.g. RTX 4080 15 FPS stretch), disables NVIDIA's implicit driver cache before the shader probe wakes the driver (fixing Windows Developer Mode stalls found by **xalow**), and skips two additional tiled sun shadow shaders on RTX 50 drivers 616–620 (`Ememas07#46`).
- **VRAM, streaming & BC7:** retains compute pipelines under low RAM (`Ememas07#42`), retires idle depth twins sooner on first eviction (`Ememas07#33`), holds one spare empty file-texture heap for 5 s while dropping it under urgent VRAM pressure (`Darner 738fa445`), adds opt-in `LARP_PC_FILE_FINER_MIB` / `LARP_PC_FILE_AT_ONCE_MIB` streaming budgets, decodes BC7 with `fast-bcpack 0.2.1`, logs Native CPU & busiest threads (`LARP_PC_BUSY_THREADS=0` disables), and drops DualSense Bluetooth haptics wait CPU from ~7% to ~1% (`LARP_DS_BT_WAIT_OPT=0` reverts).

### Map, Input, Mods & Launcher
- **Aircraft prompts, F9 CPU & F10 vibration (`Ememas07#53`, `#54`, `#55`):** aircraft prompts now display the actual flight keys instead of on-foot keys, F9 CPU percentages report plain busy time without turbo inflation, and F10 → Controls exposes vibration strength and trigger key strength across all 13 Native locales.
- **Native FasterMP/SixM hosts, GameInput shim & fast Mod Manager (`Ememas07#56`, `#57`, `#58`):** supports Native-aware FasterMP/SixM hosts while skipping already-patched guards, lets mods that wrap `GameInput` in place reach controls, and accelerates large-library Mod Manager scanning with compact Undo history and safe orphan GC.
- **Pause map & vehicle radio fixes (`Ememas07#43`, `Ememas07#52`):** `Space` places/removes saved stars where the mouse points, map markers follow the cursor, and vehicle radio lists were meant to display right-stick keys instead of a mouse (that did not work in the game; fixed in v1.0.1 by `Ememas07#85`).
- **TrueKeys & mod compatibility (`Ememas07#41`, `Ememas07#45`, `Ememas07#51`):** keeps the title lock with TrueKeys so its pressure bar renders, notifies Classic `title_watch` mods after hooks are placed (`LARP_MODS_TITLE_WATCH=0` disables), names conflicting VISE plugins on Native startup errors, and pins built-in **VISE v1.2.1**.
- **Launcher upgrades & 15 locales:** **PS5 Pro RT** preset, unified Neural Rendering resolution naming, Playtime visibility toggles (Launcher UI + opt-in Discord Rich Presence), Multi-monitor selector (`LARP_DISPLAY`, primary-first), hardened Version Rollback / Switch Version (strict URL/SHA-256/symlink/zip-slip protection), side-effect-free Copy Launch Command / Env preview, native COM Direct `--play` Desktop Shortcut, F9 panel side tooltip (`Ememas07#50`), refreshed `debug-variables.json` (1,708 entries), and complete translations across all 15 shipped launcher languages.

## v0.8.3-rc2 (2026-12-29) — Unified RC2: OptiScaler 2×–6× MFG, Shader & Streaming Stutter Fixes, Full PT Foliage/Weather, Translation Mod Support & Marketplace Defaults

- **Unified release:** all safe and stabilized experimental changes now ship in a single build (no separate `.exp` variant).
- **Shader compatibility:** `render.pack` from v0.8.0 / v0.8.1 / v0.8.2 / v0.8.3-rc1 stays compatible. No reinstall or shader cache rebuild required.

### Upscaling, Frame Generation & Neural Rendering
- **OptiScaler + `dlssg-to-xefg` + Intel XeSS 3.0.2 (2×–6× MFG):** opt-in Multi-Frame Generation mode in **Settings → Upscaling** enabling 2× to 6× frame generation on NVIDIA RTX 20/30 series GPUs, with automated SHA-256-verified downloads, reversible `dxgi.dll` proxy/config staging, and automatic mutual exclusion with MFG Unlocker.
- **Standalone XeMFG fixes:** fixed DLL placement, marker cleanup, status reporting, and toggle isolation for standalone XeMFG.
- **DLSS 5 Neural Rendering Style & Preset:** added `nr_style` (`Standard`, `Natural`, `Cinematic`, `Style 3`) and `nr_preset` (`0–3`) across `settings.ini`, Classic & Native renderers, F1, F10 (`Upscaling`), and Launcher (`Settings → Upscaling → Neural Rendering`) in all locales.
- **Camera-cut Frame Generation smoothness (`Ememas07/tequila #18`):** Native keeps Streamline DLSS-G enabled across camera cuts instead of stalling on teardown/rebuild (`LARP_PC_SL_KEEP_ON_CUT=0` reverts; by jorjanion).
- **FSR Frame Generation pacing & cutscene stability (#304):** smoother FSR FG frame pacing and cutscene pause recovery.

### Path Tracing, HDR & Visuals
- **Full PT overcast & rain lighting fix (`Ememas07/tequila #22`):** fixes sun-cloud shadow projection space, CBV binding split, and missing tiled cascade hashes in Full Path Tracing (by jorjanion).
- **Full PT shrub/fern & swaying tree-leaf shadows (`Ememas07/tequila #23`):** restores missing shrub/fern shadows and animates wind-swaying tree-leaf shadows in Path Tracing with live `plant_shadows` / `LARP_PT_PLANT_SHADOWS` control (by jorjanion).
- **Opt-in Windows Dolby Vision compatibility (`Ememas07/tequila #16`):** new Native and Launcher setting (off by default) for Windows Dolby Vision displays (by albiiced).
- **Refined PC keyboard prompt glyphs:** updated vector geometry for `Caps`, `Tab`, `Ctrl`, and `Alt` across Classic and Native (by Kole).

### Shader Stutters, Streaming, CPU & VRAM
- **Mid-game shader stutter reduction (Darner-style):** bounds per-frame graphics pipeline waits with `LARP_PIPELINE_WAIT_MS` (default `8 ms`) so unseen pipelines defer briefly instead of stalling the frame, adds opt-in `LARP_KEEP_GRAPHICS_PIPELINES=1` residency for high-RAM systems, and adds a Launcher `D3DSCache` size warning.
- **Look-behind texture creation pacing:** paces brand-new in-world streamed texture creation with `LARP_PC_FILE_NEW_MS` (default `4 ms`/frame, `0` disables) while leaving loading screens and urgent textures unrestricted.
- **Classic 8 Auto subrender workers on 16–23T CPUs (`Ememas07/tequila #20`):** restores 8 automatic subrender workers on 16–23 thread CPUs (including 8-core X3D) whenever Async Compute is off in `settings.ini` or via `LARP_ASYNC_COMPUTE=0` (by nbidal18).
- **VRAM, ReBAR & memory fixes (#272, #275–#277, #290, #292, #347, #351, #352):** tracks evicted VRAM from both Dedicated and Shared usage while skipping UMA adapters, improves 8 GB card buffer residency, skips copying the unused frame-arena tail on non-ReBAR systems (saving 18 MiB/frame), limits default command-page lending to the 5-thread pool, and folds all stabilized upstream RC2 fixes (#312–#344).

### Mods, Marketplace, Controls & Localization
- **Title-watcher translation mod compatibility (`Ememas07/tequila #25`):** generic support on both Classic and Native for unmodified DLL mods that watch for the title image via `LdrRegisterDllNotification`, wrap `DStorageGetFactory`, and hook text lookups (such as community runtime localization mods), cleanly coexisting with VISF/VISE and Pause Menu hooks (`LARP_MODS_TITLE_WATCH=0` disables; by albiiced).
- **Marketplace one-click default sources:** adds an opt-in **Add default sources** button to the Marketplace welcome view and Manage Sources panel (localized across all 15 launcher languages) with automatic duplicate skipping and partial-failure resilience.
- **Mod Manager recovery (`Ememas07/tequila #17`):** recovers cleanly from mod files deleted outside the launcher and allows removing disabled manual mods (by albiiced).
- **Controller, Pause Menu & 1P/3P improvements (`Ememas07/tequila #13`, `#14`, `#15`, `#24`):** customizable controller hotkey for F10, top-level Pause **Exit Game** row with confirmation dialog, smoother 1P/3P transitions with opt-in prompt (by albiiced), and Steam Input virtual pad support in Native mode (by schema-naps).
- **Updater, Spanish F1 translations & docs (`Ememas07/tequila #19`, `#21`):** dev updater skips `*.exp` builds unless `TEQUILA_EXPERIMENTAL_UPDATES=1`, adds 620 Spanish F1 Trainer/Online/Controller translations (by ardu01), adds `TRANSLATING.md`, and refreshes `debug-variables.json` (1,710 variables).

## v0.8.3-rc1 (2026-12-29) — F10 Overhaul & Game Style, Full Launcher Parity, Mod Manager Updates & Fixes

- **Shader compatibility:** `render.pack` from v0.8.0 / v0.8.1 / v0.8.2 stays compatible. No reinstall or shader cache rebuild required.

### F10 Menu Overhaul, Game Style & Multilang
- **11-category 3-column F10 menu:** reorganized Native F10 into 11 clear categories (Display, Upscaling, Ray Tracing, HDR & FX, Camera & World, Quality, Textures & LOD, Audio, Interface, Controls, Mods) with a left category rail, center list, and right inspector/advisor panel. Classic F10 gets matching 9-category navigation.
- **Opt-in Game-style F10 menu:** new `f10_style = game` switch (Tequila Liquid Glass remains default, live toggle in F10 → Interface and Launcher → Settings → Interface) offering a matte dark monochrome menu matching the game's own settings UI while keeping your Launcher theme on F9.
- **F9 & F10 Multilang + external JSON overrides:** full English, Spanish (`es.json`), and Simplified/Traditional Chinese (`zh-CN.json`, `zh-TW.json`) translations across F9 and F10 with CJK wrapping fixes, English fallback for all other 9 locales, and live `<exe>/locales/<lang>.json` override support for community edits and PRs.

### Launcher Parity, Mods & QoL
- **Full F10 ↔ Launcher settings parity & 11-tab layout:** registered 49 missing Native settings (`f10_style`, `supersampling`, `dlss_preset`, `rr_preset`, `nr_passes`, `nr_color_tone`, `hw_rt_*`, `distant_rt_shadows`, `hdr_brightness_multiplier`, `hdr_peak_nits`, `color_temperature`, `hud_placement`, `hud_scale`, `dsp_gain`, etc.) across a reorganized single-row 11-tab layout (Display, Upscaling, Ray Tracing, HDR & FX, World, Interface, Sound, Controls, Game & Paths, Advanced, Debug) with a full-width global search bar.
- **In-launcher Patch Notes viewer (#257):** view release notes directly from the top bar.
- **Mod Manager & BBC startup updates (Ememas07/tequila #8, #11, #12):** 16 GiB archive/checksum/binary payload support, Liquid Glass styling, undo/preview hardening, F10 read-only Mods tab, and BBC startup/phone texture wait & DGTX warning fixes (by albiiced).
- **Vietnamese translation update (#299):** complete Native and Launcher Vietnamese coverage.
- **Versioned bug-report zips & hardware checks:** bug reports now save as `tequila-v<version>-report-<timestamp>.zip`; expanded NVIDIA BAR1 (> 256 MiB) is recognized as ReBAR On (fixes 16 GB-modded GPUs).

### Ray Tracing, GPU, Input & Audio Fixes
- **Max RT boiling-reflections fix:** made raw-roughness and alike-pixel cutoffs opt-in in `render/raw.rs`, eliminating shimmering/boiling reflections on glossy surfaces under Max Ray Tracing (confirmed with Hank).
- **Path Tracing cloud shadow attenuation (Ememas07/tequila #10):** softens harsh sun shadows under overcast cloud cover (by jorjanion).
- **GPU & VRAM safety (#271, #273, #274):** safe GPU-fenced FSR/XeSS context retirement on resize/reset, improved DXGI VRAM diagnostic samples, and cleaner constant-copy block handling.
- **Fast Startup `CONTROLLER DISCONNECTED` fix:** auto-claims the virtual pad once on account confirmation without simulating a button press.
- **DualSense driving haptics tuning:** defaults PS5-feel output gain to −6 dB (matching the game's +14 dB PC DualSense target) and adds a smooth soft-knee limiter (plus opt-in `gin_feel` support) on Bluetooth `0x32` to stop engine audio clipping.
- **Controller & audio polish (#280, #293, #295):** tapping PlayStation Create opens the map cleanly, aligned PlayStation/KBM prompt glyphs in Classic & Native, and prevented unrelated Windows audio-device events from restarting game sound.
## v0.8.2 (2026-12-29) — Mod Manager V2, XeSS/XeMFG, Debug Tab, Faster Startup, Controller Prompts & Stability

- **Shader compatibility:** `render.pack` from v0.8.0 / v0.8.1 stays compatible. Updated shader programs and `often.bin` pipelines compile automatically on first start.

### Launcher, Mods & UI
- **Mod Manager V2:** install, update, toggle, and remove mods as packages (including multi-ZIP installs), organize sets with Collections, undo updates/removals, and roll back interrupted changes (by albiiced). Paginated mod sources now crawl all pages and eagerly resolve card thumbnails (#102).
- **One-click VISE 1.2.0 switch (#147):** the pinned VISE 1.2.0 runner (by letilav0) appears as an off-by-default switch under **Mods → Installed**; turning it on downloads and installs the SHA-256-verified archive into the right Classic and Native folders (with private payload, stream/texture deployment, DGTX texture streaming, Story save forwarding, and fixed toggle handling). Nothing is downloaded, installed, or loaded while off.
- **Liquid Glass UI alignment:** harmonized the v0.8.2 Mod Manager and Debug tab with Tequila's Liquid Glass aesthetic across dark and `paper` light themes.
- **Debug tab (#143):** set `LARP_*` / `TEQUILA_*` variables right in Launcher Settings without a command window, with a searchable list of ~1,689 variables.
- **XeSS / XeMFG & fixes (#152):** opt-in XeSS frame generation (XeMFG with MFG-Unlocker 1.8 and XeSS engine for DLSS INT8), fixing Enhanced Barriers state mismatches on sanitized XeSS inputs, sanitized motion vectors for Frame Generation under XeSS/FSR, `tickhold` 1× V-Sync refresh leak under Intel XeFG, live multiplier pause/reset, `xefgSwapChainGetLastPresentStatus` checks, and launcher `own_int8` INI scoping/save ordering.
- **VIrage v1.0.0 (headless) benchmark runtime:** optional download on the Runtimes page (by Marc Mas); benchmarks settle at noon and record 1% and 0.1% lows. Benchmark Results opens VIrage's actual results folder.
- **New launcher toggles & tools:** **Clear Shader Cache** beside Prepare Shaders (#85), **Ray Tracing** toggle in Settings › Graphics (#144), **Total FPS Cap** (#142, requested by raduagc), configurable **performance overlay hotkey** and persisted Off/Simple/Full mode (#72), **Steady Indirect Light warning** across all languages (#141), **F10 camera switch notice toggle** (#133), **Allow dev updates** (on by default; official `recompdev/tequila` releases always come first), NVIDIA **Developer Mode tip**, **Export Settings** while playing, multi-profile launch prompt & `VodkaPlayers.asi` warning (#92), **VODKA settings & Series S import fixes** (#55, #168), Native/DLAA persistence & F10 save (#101), MFG-Unlocker mismatch logs & crash advice gated on actual load (#214), and Cancel grace period during Prepare Shaders.
- **Translations:** complete **Simplified Chinese** (#213, by Coalmeow) and **Vietnamese** (#119, by ALei2310) translations across the launcher, trophies, and Native.

### Lights, Reflections, Upscaling & Visuals
- **RTX 50 dark sky/cloud/fog blocks fixed:** bounds-checks the cloud shadow sample in `gather_classified` (Ememas07/tequila #9, by jorjanion), alongside early-depth sky/cloud block fixes.
- **AMD RDNA 2 RT shadow fixes:** preserves negative bent-cone tilt on RDNA 2 with RT (`LARP_RDNA2_BENT_CONES=0` reverts) and softens dark shadows during exposure changes (`LARP_RDNA2_NIGHT_SHADOWS=0` reverts), with an **AMD RDNA2 shadow fix** toggle in Launcher Settings → Advanced (by zadyma and Marc Mas).
- **Path Tracing fixes & stratification (#30, #70, #86, #153):** fixes `PtSlots::snapshot` `raw_bias` stride for `R32_UINT` typed uint descriptors (fixing plain index buffers, cutout sun shadows, and 4× oversized bounds), preserves reservoir `age` in `pt_reuse_spatial.hlsl`, adds Full PT stratification to cut shadow/penumbra boiling, stabilizes headlights/contact shadows/rain, settles indirect GI sooner, and logs clear activation blockers.
- **DLSS 5 (`neural_rendering`) Force On (#151) & HDR black-level fix (#89):** adds `Off / On / Force on` across Native, Classic, F1/F10, and Launcher (matching Ray Reconstruction), bypassing pressure/relapse/lockout auto-disables while keeping DLL/hardware/format checks intact, and fixes HDR near-black lifting/clipping.
- **Full-detail reflections & upscale fix (#139):** new option in Settings → Graphics and F10 (off by default, Native & Classic); full-detail reflections below Ultra are no longer enlarged as if half size.
- **Ray Reconstruction, reflections & shadows:** water RR guides and motion (#61), **16× anisotropic filtering** on static samplers (#93), **street-lamp RT structures** and cleared borrowed view flags (#90), **car-bumper shadow trail fix** restricting GI history searches to foliage (#150, from Fidelity `hustler-10`), **Steady Indirect Light probe grain fix** (#104), **parked cars & people steady RT reflections** (`LARP_RT_STEADY_OBJECTS=0` reverts), **broken `2ee026ab4e20bbd5` mesh override disabled by default**, RT-off truly disabling Max RT and RR, consecutive-failure gating for Max RT with RR, reflection recovery after GI leaves Ultra (#57), satin wrap reflection distances & Max RR glimmer fix (#100), finite reflection samples (#66), lamp shadow tile ordering (#60), **full-resolution sun shadows & Sharp Shadows** (#45), **Blackwell 616–620 sun-shadow fallback** (#48, #107), and **concrete road normal gradients** (#53).
- **Image, sky, weather & display:** **milder night lens-flare resolution floor** (#149, #201; 270 px ceiling, `div = 3` cap), **smoother tree LOD crossfade** (#154; 10 m default), **HDR gray shadow lift** (#252), **0.4 s VRR flicker fix** (#241), **HDR `+Inf`/NaN clamp** on plain RR-miss fallback (#94), **ultrawide Safe Zone**, **16:10 & ultrawide phone photos** (#109), **smooth weather fade** & `varied` weather fix (#32, #56), and **draw distance applied from the first world frame** (#68).

### Stability, Performance, CPU & VRAM
- **Faster Startup (#136):** integrates Faster Startup for the first world load in Native with a launcher toggle (by Zlizz3R, MIT).
- **Hybrid Intel CPU fixes (#49, #148, #209):** automatically detects shared-E-core hybrid CPUs, caps automatic `pc-reads` workers to 2, avoids automatic Full `ReaderShield` hitches (reported by leighstappen), keeps driver compile threads on E-cores (`LARP_DRIVER_THREADS=0/1`), and replaces Toolhelp thread snapshots with `NtGetNextThread` to eliminate 140–340 ms stalls.
- **Shader preload, warmup & cache resilience:** combined preload for driving-stall, `met.bin`, compute, and updated `often.bin` pipelines behind a bounded "Play now" wait window, unified RAM/commit caps, **stale driver-cache self-healing** (#98), and **driver shader cache preserved when `D3DSCache` is truncated**.
- **VRAM & memory stability:** **file-texture heap compaction allowed under severe fragmentation during streaming** plus paced compaction (#114), **idle 4K interface target release made opt-in** (`LARP_PC_RENDER_IDLE_TARGETS=1` to enable), lazy depth twins & idle eviction, deferred D3D12 releases with low-VRAM/retry handling (#73), 6–8 GB VRAM residency & RR headroom (#97, #105, #106, #110, #112, #117), idle DLSS memory release (#54), 2 GiB frame-data arena boundary fix (#224), coalescing short-address allocator (#200), granule `MEM_DECOMMIT` fallback (#177), failed texture upload & abandoned present list guards (#193, #194), and linear-clamp unused sampler fallback (#50).
- **Broad Native GPU, RT, PT, RR, CPU & streaming optimizations (#44, #46, #59, #63, #71, #74–#81, #87, #91, #99, #113, #116, #118–#122, #124–#131, #135, #189, #207):** batched DLSS/RR/RT/PT barriers and in-place PT lit output, precomputed reflected hit displacement, shared BLAS/RT build inputs, 64-entry L1 program cache & 8-shard PSO lookup, combined copy lists & queue coalescing, transient descriptor caching, packed texture transitions & deferred UAV restores, trimmed sparse SIMD uploads, reduced tile-copy lock contention, intact streaming submissions & 64-job upload split, third swap-chain back buffer on Streamline windows when FG is off, 5 auto workers with async compute below 24 threads, command-page lending & Zen 2 placement, retirement-order-independent GPU queue timing, fast non-raw record pre-filter, low-latency audio/film stutter fixes, fewer idle wakeups, and dynamic UI texture recheck stall fixes.
- **Frame rate, FG, crashes & tooling:** **map & pause menu follow player FPS cap** (#65, #137), **Reflex pacing under DLSS 2x FG cap** (#69), **3x/4x FG follow-game & pacing on RTX 20/30** with MFG Unlocker & DLSS INT8 coexistence (#67, #103), single long-frame DLSS-G resilience (#115), **cutscene-pause crash fix** (#145), **Pause menu Exit Game** (#95), **F10 timestamps & Streamline backbuffer hazard fix** (#111), **F9 1% lows fix** (#132), **hitch diagnostics** (#138) & **15 s stall thread stacks** (#62), **PE checksum & per-install stamp** on generated `native/tequila.exe` (#123), **PGO training build parity** (#216), and **Linux `VKD3D_CONFIG` `no_descriptor_heap`** (#251) & consistent `tequila` naming (#215).

### Prompts, Controllers & Mod Compatibility
- **New PlayStation & keyboard/mouse prompts (#140, #146):** redrawn button, stick, D-pad, key, mouse, and wheel icons across Native and Classic (drawn by Kole, triangle & supplemental keys by AeroWeak).
- **DualSense & Xbox controllers:** opt-in USB haptics chain, Haptics/Trigger Boost, touchpad map pan/zoom, and background pads (from GIN TONIC AMERICA); **Xbox impulse triggers** toggle with restored v0.7.1 strength (`LARP_IMPULSE_COMFORT=1` for softer).
- **Mod compatibility:** **ViceHook V2** startup order, **FasterMP 198 V7** adapter, **TrueKeys V2** mods-folder adapter, **Fluid Smoke Dynamics v4.1.7**, **Opus audio bridge**, **Enhanced Gore** overlay support, **`DynamicWeatherSeasons.asi`** weather hook yield (Ememas07/tequila #2), and harmless mods keeping Native CPU job hooks enabled.
- **Input & settings:** map POI snap & hidden Windows cursor, scripted minigame mouse-to-right-stick (#84), aircraft keyboard roll/throttle bindings & `GasRiseMs`/`GasFallMs`, **Alt+Enter persistence** & benchmark resettle (#52), atomic **`bindings.ini` save retry** (#51), and clean `settings.ini` handling for foreign keys.

### Classic version
- Smooth weather fades & `varied` weather fix (#56), heap corruption crash logging (#62), Full-detail reflections & upscale fix (#139), DLSS 5 Force On (#151), milder night lens-flare floor (#149), Pause menu Exit Game (#95), and new PlayStation / keyboard / mouse prompts (#140, #146).

## v0.8.1 (2026-12-28) — Stability, lower VRAM fragmentation, less GI ghosting and safer shader preparation

- **No shader pack rebuild required:** v0.8.0 shader packs (`render.pack`) remain compatible on NVIDIA and Intel cards.

### Native version: stability and memory
- **More resilient shader preparation:** a driver-compiler crash on one pipeline no longer stops Prepare Shaders on every start (`broken.rs`), and preparation caps its RAM use so the PC does not run out of memory (`filling.rs`). Progress is no longer double-counted after a final crash.
- **Better VRAM behavior on 8–12 GB cards:** buffer heaps drop from 4 MiB to 1 MiB to cut fragmentation, released texture slots are batched per frame, and Windows-evicted textures are tracked via PDH (`MOVED OUT` in the overlay above 64 MiB) and moved back into fresh VRAM heaps once headroom stays steady and respects the shared-memory reserve.
- **Shorter waits on rewritten textures:** textures rewritten repeatedly (such as video frames and small depth maps) wait at most 8 ms instead of 50 ms.
- **Safer ray-tracing structure inputs:** streamed memory whose buffer is already gone is copied temporarily instead of pinning the page in place; unannounced sibling ranges in the same 64 KiB granule and updates in later frames are always re-copied, and live buffers or in-place pages are left untouched.
- **Larger engine pools:** world object (3,000) and named-thing (60,000) pools are enlarged to prevent pool-full crashes.
- **Matching null descriptors:** empty UAV and SRV slots emit matching null descriptors instead of SRV-only nulls.
- **Low ray-traced reflections:** cars keep Medium's corner budget in Low ray-traced reflections (`LARP_RT_ROOM=0` disables it).
- **UI and input:** skips `DrawTextW` on empty strings in the F10 panel, and lets an input mod's virtual pad claim the player slot when no physical controller is connected.

### Picture
- **Lower CPU overhead by default (Native):** **Far RT Reflections** (`LARP_RT_FAR_OBJECTS`) is now an opt-in switch in Settings → Graphics (off by default) instead of forcing moving objects into ray-traced reflections from 1 degree at every quality level.
- **Steady Indirect Light is now off by default** (opt-in in Settings → Graphics; existing profiles are switched off once on upgrade and can be turned back on). When enabled, the updated `34fb51b8a0312e82` program keeps stable diffuse GI on glossy/translucent resets (including full `HOLD_COUNT`), rejects occluded foreground history, and releases stale shadow/light behind moving vehicles while keeping gather fills on the same plane.

### Classic version
- **Startup crash guards:** waits for uninitialized frame pools (`+0x31f50`), steps over the `+0x2279daa` stall breakpoint, and guards missing script-list entries (`+0x3de39f1`) while honoring `LARP_SCRIPT_GUARD=0` even when the parachute guard is active.

## v0.8.0 (2026-12-28) — Smoother native version, Marketplace, new picture options, sound settings and settings search

### Native version: smoother and faster
- **Fewer stutters on the first drives.** 659 more pipelines are compiled before play (by Marc Mas in #156), and a new version prepares its own programs once instead of compiling them while you play.
- **No wait on a stuck pipeline.** When one has been compiling for more than half a minute, what it draws is left out until it is ready. Before, every frame waited for it anew (from Darner by trustno1-coder, brought by Marc Mas).
- **Optimized GPU shaders:** 124 of the game's programs come in a shorter form that draws the same picture.
- **Textures arrive sooner:** the threads that bring them to the card go before the engine's waiting workers (by Marc Mas in #153), and first views no longer wait behind finer levels.
- **Memory goes back after a rush:** the buffers textures are loaded through are given back, also while others are in use (by Marc Mas in #155). A texture let go before it was loaded is no longer kept uncounted, so the memory limit holds (from Fidelity by 808squigg).
- **Steadier frame times** after a late picture or a changed FPS limit, and less work for the processor.
- **Less work with ray tracing off:** the engine's scene for the rays rests (from COROQ).
- **8 GB cards:** Ray Reconstruction no longer switches on and off when memory is short, and texture streaming is tuned for them (#112).
- **PCs with two graphics cards:** the dedicated one is chosen on its own (#110).
- **Updating from 0.7:** Prepare Shaders no longer stops with "pipelines cannot be kept". Pipelines kept from before are used again, and compiled anew only when they cannot be trusted.
- **The driver's shader cache is kept** on PCs where Windows has no cache folder of its own (#113, #114, #116).
- **When the graphics card stops,** the end of the log and `crashes.log` name what it was working on.

### Picture
- **RenoDX HDR**, next to HDR10: choose **Off**, **HDR10** or **RenoDX HDR** in the launcher, in the native version and in Classic. It rolls bright highlights off softly, keeps their colour and protects contrast in the shadows. HDR10 stays as it was. Uses the tone mapping of RenoDX by clshortfuse.
- **Yellow filter** (F10, native version and Classic): how much of the game's warm tint stays, from 100% (the game's own look, the default) to 0% (neutral). It applies at once and costs no performance (by Marc Mas, from Beer by Beer-XOF).
- **DLSS 5 neural rendering has four levels** on the Picture page of F10: Intensity, Local Structure, Local Tone and Skin Structure. The defaults are the model's own (by Marc Mas, options from Beer).
- **Sharp Sun & Night Shadows**, a new option in Settings → Graphics, off by default: sharper shadows from the sun with a wider range, and crisper shadows from lamps at night (by Peacerabbit).
- **Steady Indirect Light** (native version, on by default): light coming from other surfaces no longer flashes with DLSS and DLAA, for example on the shelves in shops (by Marc Mas, from Beer, Fidelity and Darner).
- **Ray-traced reflections reach farther** in the native version: cars and people come into them from farther away, at every quality level (by Marc Mas).
- **Sharper Textures**, a new option in Settings → Graphics for the native version, off by default: textures are loaded for the resolution of your screen and not for the smaller one DLSS or FSR works at. It uses more video memory.
- **Experimental Path Tracing** now sits directly under Max Ray Tracing. **Lite** adds contact shadows and guides the reflections. **Full** adds shadows from the sun and light bouncing from surfaces. It needs the native version and DLSS Ray Reconstruction.
- **Televisions and the beginning of a new game are no longer green** (from Darner and LMB).
- **Clouds:** an older shader pack or folder no longer brings the blocks back.
- **Native version:** a texture could show the wrong picture when the engine wrote a new view at the same moment (by albiiced, brought by Marc Mas).

### AMD Radeon and Intel Arc: early support
- **Tequila now supports AMD Radeon and Intel Arc cards, as early support.** It does not work on every card yet, and some cards can show picture faults: please report what you see. NVIDIA RTX stays the recommended choice.
- **AMD Foliage Fix (RX 6000)**, a new option for Classic, off by default: made for the dark, stair-stepped outlines around trees on the Radeon RX 6000 series. It applies to Play and to Prepare Shaders.
- **Native version:** the light estimate looks for the depth texture where AMD cards keep it.
- **Shader pack:** the changes for AMD apply only to the cards that need them. NVIDIA and Intel cards keep the shaders they had.

### In the game
- **Ray Reconstruction: Off, On or Force on**, in the launcher and in the F10 and F1 menus. **Force on** keeps it and Max Ray Tracing active on cards with less than 10 GB. It replaces the older switch in the launcher and takes your choice over (by Marc Mas).
- **No mouse arrow over the game with Keyboard and mouse off.** It still shows in our own menus and while another program is in front.
- **F9** starts as a thin strip in the corner. Press it again for a small card, and once more for the full panel.
- **F3** switches DLSS 5 neural rendering on and off while you play.
- **DualSense speaker:** all off, only the police radio, or all on. The radio now works alone, while phone and menus stay on your main output (by Marc Mas).
- **PlayStation triggers no longer vibrate while they zoom the map** (by Marc Mas).
- **5.1 and 7.1 outputs** get surround sound and not headphone stereo (#103).
- **Weather:** a weather cheat no longer stops the check that frees stuck weather (#108).
- **The game's own pause menu is back as it was**, without entries for Trophies and the Tequila menu. **F1** still opens the Tequila menu.

### Mods
- **Marketplace**, a new page in the launcher: add the address of a mod source, then browse, install, update and remove its mods. It comes without any source. A source on the web cannot reach into your own network, and one that does not answer no longer stops the update check of the others.
- **Homestead** loads first in the native version, and the other mods wait until it has found the game (by albiiced and Marc Mas in #146).
- **GameInput mods and TrueKeys** are supported in the native version, and the log names a mod that switches off work on the processor (#77, #87, #93).
- **VISE and other mod loaders** no longer take the low addresses the native version needs (#115).
- **MFG-Unlocker 1.8.2** (by Marc Mas in #148). The launcher says when another version is installed and has a button for the update. Its menu no longer opens over the native version on the first start.
- **For mod makers:** a mod can hear which Story Mode save was loaded or written (by albiiced and Marc Mas in #147).

### Launcher
- **Search settings:** one field over all tabs of Settings, in your language and in English. **Ctrl+K** opens it from every page (by Marc Mas in #122).
- **Settings → Sound** for the native version: output device, volume, mute in the background, speakers, latency, audio cores and real-time audio (from COROQ).
- **Report a problem:** one click makes an anonymized .zip with logs, crash records, facts about your PC, your settings and the list of your mods, and copies it so you can paste it. Nothing is sent on its own, and it holds no saves, memory dumps, screenshots or game files (by Marc Mas).
- **A start that fails says why.** You see the error itself, or what to check when there is none (by Marc Mas).
- **A warning before Max Ray Tracing is lost:** when too little video memory is free, you choose before the start to force it on, play anyway or cancel (by Marc Mas).
- **Without Resizable BAR** the launcher tells you before Play what to change and where to check it (by Marc Mas).
- **A new folder plays without a visit to Runtimes:** the Direct3D 12 component is put in place on its own (by Marc Mas).
- **`--play`** starts the game with your saved settings and without the launcher's window (#97).
- **The fog filter** can be set in the launcher and is kept from the start of the game.
- **Moving saves** waits for an antivirus or OneDrive that has one open.
- **The opening film** is the first thing you see. The page no longer shows before it.
- **Taskbar icons** of the launcher and the native window are right again (by Marc Mas).
- **Linux:** the scripts start `tequila.exe` (#25).
- **Discord Rich Presence is off by default.** You turn it on in the launcher under Settings.

## v0.7.2 (2026-12-26) — Trophies, fixes for the native version, mods and Series S

**Your shaders are kept** when you come from 0.7.1: only the one for fog is made again.

### Trophies
- **The game's 54 trophies, on your PC.** A new **Trophies** page in the launcher shows the ones you have and how far you are with the others. Those worth 50 G or more have a golden cup and a sound of their own.
- **A notice in the game** when you unlock one, in the colours of your theme with a soft sound.
- **Make it yours:** **Customize** on that page has three sizes, six places on the screen, and how loud it is.
- **Classic and native** share the same list. What your save already has is taken over at the first start, without a row of notices.
- **On by default;** **Record trophies** on that page turns it off. It stays on your PC and has no link to an Xbox account.

### Fixed in both versions
- **Fog and clouds:** one of our programs wrote its light into the wrong textures (found by Stervakim in #91, by Marc Mas in #95).

### Fixed in the native version
- **It starts with ray tracing off** (#55, #59, by Marc Mas in #96). It closed there with 0x80000003.
- **Series S: pitch-black shadows** (#55, by ssobii2 in #57, with pictures before and after). In that mode a program of the game wrote past the end of its list and wiped the settings of the light probes behind it. This may help with the white glare too, but that is not confirmed.
- **Textures that were already gone** no longer stay in use by the graphics card, which could show wrong textures or end the game (by spidercraft in #60).
- **Roads, walls and floors seen at a flat angle are sharp:** 16x anisotropic filtering on every surface texture (from Darner). `LARP_ANISO_ALL=0` goes back.
- **Stains and markings** no longer lose whole squares of 8 by 8 pixels (from Darner).
- **Moving objects no longer go missing from ray traced reflections** in crowded places, on cards with 10 GB or more (from LMB).
- **HDR:** no more white dots with sharpening (from Darner).
- **Sound no longer drops out at high frame rates,** and saving works at any frame rate (from LMB).
- **Phone camera:** its picture is no longer too bright. The dark edges when aiming and driving fast follow your setting (from LMB).
- **Loading screens and the main menu stop at 60 FPS,** so the graphics card no longer runs at full load there. The pause menu, the map and the game are not capped. `LARP_LOADING_FPS=0` turns it off.
- **Frame Generation** starts once the picture is steady after a loading screen, and its panels are drawn right in borderless.
- **Windows 10, and Windows 11 before 24H2:** the native version can start there with Resizable BAR on and Windows' Developer Mode on. The message says what is missing (#61, by Marc Mas in #67).
- **RTX 20 and other cards Windows says no for:** NVIDIA's driver is asked for the memory too, without a setting (by Marc Mas in #67).
- **PCs without Resizable BAR stay on the classic version,** which is much faster there. `LARP_PC_RENDER_SHARED=1` starts the native one anyway, at 7 to 15 FPS (by Marc Mas in #67).
- **PCs with two graphics cards:** the card that was checked is the one that is used.
- **Cards under 10 GB:** Max Ray Tracing stays off where Ray Reconstruction would have to step aside for lack of memory. F10 shows if it is really on (by Marc Mas in #73).

### Mods
- **New Mods page:** drop a `.zip`, a folder, a `.dll` or an `.asi` on it, or use **Add files…** and **Add folder…**. It asks before it replaces a file, says when a mod cannot load and why, and **Remove** keeps the mod in `mods\removed`.
- **Mods made for the classic version, and VISE, load in the native one too** (by Marc Mas in #66).
- **MFG Unlocker's dynamic mode** works in the native version, also with a DLSS preset of your choice (by Marc Mas in #74).

### Controllers
- **First-person shortcut** for controllers, off by default, in F10 of the native version: Square/X with D-Pad Down, L3 with R3, or a Steam grip (from LMB).
- **Xbox controllers:** vibration follows the game's slider and no longer stays on (by Marc Mas in #66).
- **PlayStation button pictures** corrected (by Marc Mas in #35).
- **A button that is stuck when the controller connects** is ignored until it is let go (from Darner).

### New options in the native version (F10, all off or neutral by default)
- **Sharper textures**, **Color temperature**, and the strength of the dark screen edges without a restart (from Darner).
- **NR Passes** and **NR Color Tone** for DLSS 5 neural rendering (from Darner).

### Launcher
- **Lists (resolution, aspect ratio, DLSS and the others) open in the look of the launcher,** no longer as a grey Windows list.
- **Prepare Shaders works for the native version** (by Marc Mas in #52): prepare everything before you play.
- **Import from Previous TEQUILA**, in PC Setup: brings your saves, settings, keys, mods and compatible shaders from another folder. It only copies, and backs up what is there first.
- **NVIDIA shader cache:** the button works on Windows accounts that are not administrators.
- **Keybinds** opens even when `bindings.ini` has lines Tequila does not know, and keeps them (#54, by Marc Mas in #75 and timorjay in #70).
- **All 14 translations** have the new texts.

### Not tested
- Tested on one PC (RTX 4080 SUPER, Windows 11). Windows 10, AMD cards, cards without ray tracing, PCs without Resizable BAR and PCs with two graphics cards were not tested by us.

## v0.7.1 (2026-12-26) — Native PC version: the update brings all its files

**Your shaders are kept:** nothing is rebuilt when you come from 0.6.0 or 0.7.0.

### Fixed
- **Native version: the automatic exposure waits for its measurement to be reset**, as the classic version already did. This may help with the white glare some players get in Series S mode, but that is not confirmed.
- **The native version's files now come with the update.** The updater of 0.6.0 left the `native` folder out, and the launcher then said **Files missing**. `tequila.exe` now carries every file the native version needs, its Direct3D 12 component included, and puts them in place when you turn it on.
- **The native version showed "v0.6.0"** in the performance overlay and in the F1 menu. It was only the label.
- **Native version: the Ray Reconstruction preset (D, E, F) is now saved** and used again at the next start. The PS5 Pro and Series S/X presets put it back to Auto.
- **DualSense: the phone and menu sounds play on your main output again** (#44, by SPIN0ZAi). They went to the controller's speaker by default. **DualSense Speaker** in Settings → Keybinds sends them there again; it is off once for everybody.

### Launcher
- **Keyboard and mouse**, in Settings → Keybinds: turn it off to play with a controller only. From the next start the game ignores both, and the cursor stays free for other apps.
- **Aspect ratio**, in Settings → Graphics (after VK): 16:9, 16:10, 21:9, 32:9, 3:2 or 4:3. It sets Resolution to the largest size of that shape that fits your screen. With **Window mode** on Windowed you get an ultrawide window on a 16:9 screen.
- **14 more resolutions**, 1920x800, 2560x1080, 3840x1600 and 5120x1440 among them, grouped by shape in the list.
- **Hide Pipeline Banner** (#4), in Settings → Graphics: hides the "Compiling pipelines" bar. The pipelines are still made in the background.
- **When the native version does not start, the launcher says why** next to "playing the classic one", instead of leaving the reason in `tequila.log`.
- **PC Setup** no longer reports files as missing when Tequila makes them itself at the first start.

## v0.7.0 (2026-12-26) — Native PC version (experimental), faster textures, new launcher

**Your shaders are kept:** nothing is rebuilt when you come from 0.6.0. The classic version stays the default.

Figures below were measured on one PC (RTX 4080 SUPER, Core i5-14600KF, 32 GB, 3440×1440) with VIrage. The gain depends on your PC and on the place.

### Experimental: Native PC renderer (off by default)
- **A native Windows version of the game, made on your PC from your own copy.** Turn it on with **Experimental: Native PC renderer**, in Play or in Settings → Game & Paths. If it cannot start, the classic version starts instead and says why.
- **More FPS in the city:** 42.1 FPS against 30.0 for the classic version over about 35 minutes of laps (26 of 26 laps each), P99 frame time 28.8 ms against 39.8 ms, and no hitch over 100 ms in either.
- **The first start prepares it once.** It can take half an hour or more. The progress is shown in the Play tab, with **Play now** as soon as the game can start and **Cancel**. Tequila comes with a list of 83,596 pipelines, so they are built before you play instead of during the game.
- **Works with** DLSS, Ray Reconstruction, Frame Generation 2× (and 3×/4× on RTX 40 with `MFGUnlocker.dll`), 4K HDR, ultrawide, screen effect switches and `.asi` mods.
- **Same saves, settings, keys and mods** as the classic version. Options that have no effect there are dimmed and explained.

### New
- **FPS caps above 60 without Frame Generation** (by CubanLegend, after VK): 80, 100, 120, 144 and 240 in the launcher and in F10. The game itself used to stop at 60. How far it goes depends on your PC and on the scene: in the city the processor or the graphics card is often the limit before the cap is.
- **Shader progress** (by Katkat95): the first start shows how many pipelines are made each second and about how long is left.
- **Frame Gen Camera** setting: Real (default) or Projection, to try if generated frames look wrong on your PC.

### Smoother
- **Textures arrive faster (#19):** more loading threads on hybrid Intel processors, more texture upgrades per frame when video memory is free (20, 10 or 5), and a limit of 48 MB per frame so that they do not cause hitches.
- **Uploads are sent ahead of the frame on NVIDIA.** `LARP_PRELUDE_UPLOADS=0` goes back to the old way.
- **Behind menus and black screens,** the graphics card is kept awake by a thread that adapts, instead of fixed waits.
- **Frame Generation 3× and 4× on RTX 40** are paced like 2×.
- **DLSS neural rendering** waits longer before it tries again after a slowdown (from VK 0.9.2).

### Fixed
- **Mods** (by Marc Mas) load once the game is mapped and ready, instead of before it.
- **Ultrawide pause map** (by moistman7): the icons on the map keep their right shape instead of being stretched sideways.
- **Ray Reconstruction** gets the right camera direction.
- **Launcher** (by Katkat95): the top bar no longer overlaps in narrow windows, number fields are wide enough for their numbers, and the French update texts are complete.

### Launcher
- **Redesigned** in its four themes (Vice, Obsidian, Paper and Ink), with a cleaner Play page and Settings.
- **3D chrome intro** of about 3 seconds. Click or press a key to skip it; About plays it again.
- **Nothing runs behind the game:** animations, timers and checks stop while you play.
- **Clearer help:** shows whether `MFGUnlocker.dll` is there for 3×/4× on RTX 40, and explains crashes in `nvgpucomp64.dll`.
- **All 14 translations** have the new texts.

### Known limitations / not tested
- Wheels can still flicker in generated frames (#3).
- The input lag of Frame Generation 4× was not measured on screen.
- Reports on 8 GB cards (#38, #39) and on PCs with two graphics cards (#37) are still open.
- We did not test this build on RTX 50 or low-memory cards. AMD and Intel cards are not supported.
- The native version can use more or less video memory than the classic one, depending on the PC.
- In French, the title "Ready to play" stays in English.

### Credits
Thanks to **VIrage-bench**, **TrustNo1** (Darner), **skuza** / **skuzadev** (VK up to 0.9.2), **larp-more-better** (LMB up to 0.8.1), **CoinTosser** (Hustler), **MochaMishu** (LarpSandwich Native), **WaterFB** (PadLights), **Marc Mas**, **CubanLegend**, **Katkat95**, and **moistman7**. See [ATTRIBUTION.md](ATTRIBUTION.md).

## v0.6.0 (2026-12-23) — Max Ray Tracing, smoother play, less input lag, DualSense

**Your shaders are rebuilt once:** the shader translator changed. The first start takes longer, later starts are fast again.

**If you use a preset, press it again once:** Series X and PS5 Pro have changed.

Most of what is below was measured or tried on one PC (RTX 4080 SUPER, Intel i5-14600KF, 32 GB). If something is not better for you, send a Support Bundle from the launcher.

### New
- **Max Ray Tracing, sharper reflections (Beer RR by larp-more-better):** DLSS Ray Reconstruction gets the raw reflection rays instead of reflections the game has already blurred. Water, wet roads, glass and car paint keep more detail, and car windows and paint crawl with less noise while the camera turns. It needs DLSS with Ray Reconstruction and takes effect at the next start. In the launcher: Settings → Graphics. In game: F10. Off by default; the PS5 Pro preset turns it on for cards with 12 GB or more. It uses more video memory than Ray Reconstruction alone, so watch the memory line in F9 on a card with 8 GB.
- **PS5 Pro preset:** Max Ray Tracing is on in it for cards with 12 GB or more. And it changes graphics options only now: frame generation, the FPS limit, Reflex, the view, draw distance, crowds and traffic, screen effects, sharpening and the overlay stay as you set them.
- **DualSense haptics (by Marc Mas)** over USB and Bluetooth, with the strength and the engine feel of the PS5 version. The **controller's speaker** plays phone calls, the police radio and interface sounds, with or without the cable. With headphones in the controller they stay on your normal sound output. Each has its own volume.
- **Light bar and controller lights (by Marc Mas):** the light bar no longer turns off or stays on one colour after switching windows, and DualSense and Xbox / other controllers have separate settings. RGB lights of other controllers such as GameSir work too (PadLights by WaterFB). Your own can be added in `PadLights.ini`.
- **Photo Mode pictures** are saved to the game's own folder in `Pictures`, with HDR on too.
- **Discord Rich Presence:** friends see that you are playing and what you are doing. It is on by default: Settings → Game & Paths → Discord Rich Presence turns it off.
- **Portuguese (Portugal)** in the launcher, beside Portuguese (Brazil).

### Smoother
- **Fewer stutters:** upscaler features, ray tracing passes and texture heaps are made ahead of time instead of in the middle of play, and F10 no longer holds the picture while it is painted.
- **Far fewer stutters after the pause menu and after black screens:** the graphics card fell asleep there and took a quarter of a second to wake up. It now stays awake, for up to three minutes. In our test five to six slow frames after every return are gone, about one is left.
- **Less input lag with Frame Generation 2x** where the graphics card is the limit: the game no longer works ahead of it. In our test the delay went from about 65 to 53 ms.
- **Textures and objects are read in the order the game needs them.** The ones it waits for no longer stand behind ones it can do without.
- **Less work for the graphics card:** 50 new and about 100 revised hand-written shaders for lighting, sun shadows, fog, clouds and ray tracing.
- **Less video memory:** heaps that are no longer needed are given back, small textures and buffers share heaps, and old render targets go before a quality change makes the new ones. Trimming on 12 GB cards no longer has gaps.
- **Intel P+E processors:** the launcher's "Intel P+E cores" profile records on eight threads instead of five. In a busy city scene this gave 36 instead of 31 fps on an i5-14600KF.
- **RTX 20 and 30 cards:** DLSS uses model K by default instead of M, which costs these cards 14 to 24% of their FPS in press tests, and more memory. M can still be chosen in the launcher (DLSS Render Preset).
- **PCs short of memory:** the game no longer stops for a moment to give memory back.
- **Faster loading:** the game's code is prepared on several threads and the waits while a save loads are shorter.

### Fixed — picture
- **Draw distance really moves objects.** Until now the setting changed the grass and nothing else, because the game put its own distance back. Above 100% things far away keep their detail for longer and cost more processor time, below 100% a slow processor gets some FPS back.
- **Tree quality above Medium no longer makes trees vanish.** Trees far away keep their leaves for longer instead. It takes effect at the next start.
- **Series S mode, much less noise:** textures no longer show stripes and dots that change with every frame. The console sharpens its textures by hand, far too much for DLSS, FSR and XeSS, so that is left out with them.
- **Shadows:** no more shimmering edge of the sun's shadow (most visible behind moving cars), and no more dark, flickering blocks in the shadows of lamps.
- **People in the PS5 Pro and Series X presets:** skin and clothes were one step less sharp than on the console.
- **Interface smeared in generated frames:** DLSS Frame Generation is now told where the interface is (not yet in HDR at 4K).
- **Black dots:** a broken pixel in the picture given to DLSS is filled from the pixels around it. FSR and XeSS now get the same cleaned picture.
- **Layers of dirt or paint** that showed through where they are painted over.
- **HDR that Windows or the screen refuses:** the game now draws for SDR instead of showing wrong colours, and F10 says why.

### Fixed — freezes and crashes
- **The game standing still for good** when it leaves one of its own locks taken: the lock is given back, and the log says which one it was.
- **"Precompiling shaders" that never ends:** the game goes on when a graphics driver stands still for too long there. It never happened on our PC, so tell us if you still see it.
- **Crash when a script reads something that no longer exists,** reported with older saves: the game goes on instead. Tell us if you still see it.
- **Crashes during missions** when the game looks for something that is not there, and when the processor is overloaded.
- **Streaming when Windows is short of memory:** a failed read is tried again instead of being given up.
- **Weather stuck after a mission or a script.**
- **After a crash of the graphics driver** the next start writes down what the card was doing, for the Support Bundle.

### Fixed — F9 panel and alerts
- **No more false alarms:** "VRAM FULL", "LOW MEMORY" and "CPU BOUND" now show only when they are true and last.
- **F11 dismisses an alert everywhere:** the bar at the top and the red block in F9 both go, for the rest of the session.

### Fixed — controls, saves and launcher
- Quick presses on a controller are kept when a frame is slow, and PlayStation controllers are read while rumble is being sent.
- Mouse wheel notches no longer run together, and turning the wheel back works at once.
- Changing one key in F10 no longer moves others, and a bad line in `bindings.ini` no longer turns the keyboard and mouse off.
- The mouse comes back at full rate after an overlay such as NVIDIA's (Alt+Z) is closed.
- Saving no longer fails while a virus scanner or a sync client looks at the new files, or while DLSS 5 is on.
- A launcher setting this version does not know no longer blocks Save and Play.
- The launcher's window buttons are inside the window in every language (in French and German, among others, the close button was cut off), and the window no longer stands still while settings are being saved.

### Known issues
- Changing the DLSS mode in F10 can hold the game for one to three seconds.
- Memory use still grows in long sessions. On a card with 8 GB the frame rate can stay lower once the memory was full, until the next start.
- Frame Generation 4x still has more input lag than 2x.
- A few new launcher options are in English in some languages.

### Credits
Thanks to **Marc Mas** for the DualSense, light, photo and Discord work, to **larp-more-better** for Beer RR and the DualSense audio code, to **WaterFB** for PadLights, and to **skuza** and **skuzadev** (VK) for fixes adapted from v0.9.0 and v0.9.1. See [ATTRIBUTION.md](ATTRIBUTION.md).

## v0.5.2 (2026-12-21) — Less grain and flicker, fewer freezes

**No shader rebuild:** the shader translator is the same as in 0.5.1, so your shader cache is kept. Only the two local shadow shaders below are rebuilt, in a fraction of a second.

### Fixed
- **Grainy shadows on and around characters:** the local shadow denoisers summed nine samples without averaging them, so the packed shadow value overflowed. Shadows from street lamps, car lights and other local lights are clean again.
- **Lighting, car and texture flicker with Frame Generation or when VRAM is full:** stale cached descriptors are no longer reused mid-draw, constant buffers are never read past their end, swapped textures are no longer sampled from their old copy, and views still in use are kept when VRAM pressure rises suddenly (notably on 8 GB cards). The lighting split (`LARP_P11_SPLIT`) is now opt-in.
- **Phone selfie preview stayed black:** texture readbacks now keep the bytes they do not copy and honor the destination position and the source mip size.
- **Streaming freezes and RAM growth in long sessions:** the cache of texture shapes is bounded and frees evicted entries outside its lock, and large DirectStorage decompressions are accounted for and retried after freeing optional cache copies when RAM runs short.
- **Missing or broken ground when VRAM runs out:** shared texture memory keeps each tile at its place across holes and repeated pages.
- **Wrong VRAM figures in the F9 overlay:** shared memory spill, retained pipelines, overlay buffers, descriptor and query heaps, and the DLSS, Ray Reconstruction and Frame Warp scratch memory are now counted. Cold texture trimming also keeps running when Windows lowers the VRAM budget.

## v0.5.1 (2026-12-20) — Update fix, fewer gunfight stutters, rebalanced console presets, sharper cars

**No shader rebuild:** the shaders and the shader translator are the same as in 0.5.0, so your shader cache is kept.

### Fixed
- **Stutters in gunfights and busy streets:** the per-frame GPU heap pass now runs on several CPU threads, repeated copies are skipped and streaming work is spread more evenly (by recompdev). In our gunfight test the worst frames went from about 280 ms to 45-55 ms, with less VRAM used.
- **Black photos from the in-game phone:** the photo was read back with the wrong row layout. Photos you take and send now show the picture.
- **PS5 Pro preset turned HDR off:** it now keeps your HDR, HDR calibration, gamma and display mode as they are.
- **"Unsupported shader pack entry" when updating from 0.4.3:** the 0.4.3 updater refused the new `shader-replace/raw/` folder, so the whole update. The raw Ray Reconstruction shadow programs are now built into `tequila.exe`, and the updater skips a shader folder it does not know instead of failing.
- **Series S, Series X and PS5 Pro presets rebalanced:** switching console now adjusts the graphics to match (your previous `settings.ini` is backed up; ↺ restores it).
- **Blurry or blocky car liveries and faces up close:** profiles started on Series S, whose texture pool is 3977 MiB instead of 6236. PCs with a 12 GB or larger card now start on Series X, and older profiles on Series S move to Series X once on such cards. 8-10 GB cards keep Series S.
- **Freezes on PCs short of RAM:** the driver shader cache is trimmed once when RAM runs short again, not every 30 s (each trim made the next pipeline compilations reload it).

## v0.5.0 (2026-12-20) — Smoother, lighter on the CPU, cleaner launcher, launcher in 14 languages

Built on v0.4.3, with VK v0.8.0/v0.8.1 and larp-more-better v0.7.0 work adapted in. Not every fix below has been confirmed in game yet: if one is still there for you, send a screenshot and a Support Bundle from the launcher.

**Your shaders and pipelines will be rebuilt once:** the shader translator and the shader cache identity changed.

### Fixed — smoothness and streaming
- **Stutters (frame hitches), worst while the world streams in:** deferred command-list translation ("thin") is now off by default. In a warm-cache A/B it removed every `thin_wait` hitch (29.8 to 11.9 hitches per minute) with the same average FPS. `LARP_DEFER_LISTS=1` turns it back on.
- **Distant building lights loading late in a plane or a fast car:** background streaming reads at normal I/O priority and night pipelines are kept in memory. `LARP_DSTORAGE_LOW_IO_PRIO=1` and `LARP_COLD_PSO_EVICT=1` bring the old behaviour back.
- **Road textures loading late when driving fast:** urgent DirectStorage requests go first and redundant streaming work is skipped during bursts.
- **Textures stuck half-loaded:** a streamed texture whose read failed or finished partly is read again and repaired, and in-flight streaming slots are no longer reused before DirectStorage is done with them.
- **FPS drop when aiming with a scope or binoculars:** CPU fence waits no longer settle every frame in flight.
- **Low physical RAM:** the driver shader cache is trimmed again every 30 s while RAM pressure lasts.

### Fixed — visuals
- **Black squares / blotches in the sky and with DLSS below Native:** the ray-tile sort shaders now wait for the whole group before their wave scan (larp-more-better v0.7.0). `LARP_F1_FAST_SCAN=0` restores the v0.4.3 behaviour.
- **Flickering object textures on RTX 50 cards:** constants read at a computed offset are no longer promoted to root constants, which had no bounds check. `LARP_PROMOTED_CBV_BOUNDS=0` turns the guard off.
- **Moving light on trees and grass at night:** distant street lamps are sampled as cube arrays again, and the GI probe spacing no longer stays stuck at the Ultra value after switching to High. A Global Illumination change in F10 now applies at the next start.
- **Reflections, sampler sharpness and the RT fallback:** filtering and sharpness fixes, and lamp and decal shader rules corrected.
- **Ray tracing shaders** no longer read hit data of a ray that hit nothing (VK v0.8.0), and terrain texture indices are clamped.
- **GPU barrier ordering:** some merged barriers could drop a wait the game asked for (possible flicker or corruption); they no longer do.
- **Weather stuck on one cycle:** the weather fix (larp-more-better v0.7.0) is now on by default. `LARP_WEATHER_FIX=0` or the launcher toggle turns it off.

### Fixed — stability and frame generation
- **Crash or 30 s hang while working out at the gym:** the dynamic descriptor heap no longer fragments, and DLSS Frame Generation never presents without its depth and motion inputs.
- **XeSS Frame Generation:** starts on NVIDIA and AMD, falls back to FSR FG when Intel's proxy fails, presents without tearing (`LARP_XESS_ALLOW_TEARING=1` restores tearing), and now gets correct XeLL frame markers and frame times, so it paces like DLSS FG.
- **Opening the phone paused DLSS 5** for 300 frames on 16 GB cards.
- **Overlay and mod windows** (Discord, Steam, etc.) are no longer taken for the game window (VK v0.8.0).
- **Ultrawide:** the patch is applied before any hook runs, so it no longer races with image loading.
- **GPU crashes** now write one DRED report to the log, so Support Bundles explain them.
- **Map:** keyboard navigation works again.

### Improved — CPU and performance
- **Intel CPUs (and any CPU without SSE4a):** an instruction the game runs every frame (`insertq`) raised thousands of exceptions a second; it is now patched to native code where it first runs (VK v0.8.0 / larp-more-better v0.7.0). `LARP_PATCH_INSERTQ=0` turns it off.
- **Thread placement:** spin loops calibrated for Intel 12th gen and later, Intel and Ryzen placement tuned, and on Ryzen with two CCDs (e.g. 9950X3D) frame threads stay on the V-Cache CCD.
- **Reflex** pacing adapts to CPU load (`LARP_REFLEX_CPU_SLEEP=always/never` overrides it).
- **Fewer CPU stalls:** the global table lock is now per block (VK v0.8.0), native command lists close on the recording worker, and idle join and audio work is skipped.
- **Audio:** tiled reverb, parallel audio, faster SILK and XMA decoding, faster BC7 (VK v0.8.0 / larp-more-better v0.7.0).
- **GPU:** about thirty replacement shaders tuned one by one, translator optimisations, cheaper DLSS input cleaning (one pass instead of two).

### Improved — VRAM
- **8 GB and 12 GB cards and long sessions:** VK v0.8.0/v0.8.1 memory changes, smaller ray tracing slabs on cards under 10 GB, idle Ray Reconstruction guides and frame generation copies released, idle texture memory and unused pipelines released (`LARP_VRAM_TRIM=0` turns it off).
- **Launcher:** Auto ultrawide estimates VRAM at the native resolution, and F9 shows fractional VRAM.

### New look
- **Cleaner launcher and overlay:** new panels in the launcher and in game, with a new frame-time graph in F9.
- **F9 and F10 redesigned:** a quieter, minimal F9, pipeline bar and alerts; F10 in the same style, now usable with the mouse, plus an F9 opacity setting.
- **Cleaner type and no outlines:** Unbounded display type for headings, tabs and big numbers; outlines and rims removed everywhere.
- **New launcher background art.**

### Launcher
- **Share settings:** Export saves your graphics settings and launch options to one file, Import loads a friend's. Resolution, HDR calibration, folders and owned content stay on each PC, and your current settings are backed up first (Restore Previous brings the graphics back).
- **PS5 Pro preset** now sits beside Series S / Series X on the Play page, lights up while it is applied, and has a one-click restore.
- **Languages:** a Language option in Appearance with 14 languages plus Auto (system language). In-game F9/F10 stays in English for now.
- **Updates:** the version check survives GitHub rate limits, and downloads are verified.
- **Portable mode** (`tequila-portable.txt` beside the launcher, VK portable markers recognised too), safer DLL loading, hardened PS5 Pro preset.
- **Shader cache:** profiles imported from VK no longer write Tequila's shaders into VK's own cache folder, and the cache identity follows the effective settings (VK v0.8.1).

### Controllers
- **DualSense:** speaker peak limiter and live controller lighting.

### Opt-in, off by default
- Raw sun and lamp shadows for Ray Reconstruction (`LARP_RAW_SHADOWS=1`) and the RR guide decode fix (`LARP_RR_GUIDE_DECODE=1`), adapted from NEAT v0.2.0; submit-ahead worker (`LARP_SUBMIT_AHEAD=1`), RenoDX HDR hook (`LARP_RENODX=1`), offline achievements.

### Known issues
- Some tiled cloud / sky rectangles can still appear: the same issue is open upstream in VK.
- ASI mods turn off the job-system CPU hooks (as in 0.4.3), so a little more CPU use with mods.

### Credits
Thanks to **Devcloud**, **saintsrfb**, **Dark**, **Wr250r**, **exotxmarzog** & **Aces** for testing the 0.5.0 builds, to **skuza** (VK) for fixes adapted from VK v0.8.0/v0.8.1, to **larp-more-better** for its v0.7.0 fixes, to **NEAT** (clemthohere) for the Ray Reconstruction raw shadows, to **sov87** for the weather fix, and to every contributor in [ATTRIBUTION.md](ATTRIBUTION.md).

## v0.4.3 (2026-12-19) — T-pose fix, DLSS 5 back, black squares fix

0.4.2 said the NPC A-pose was fixed and it was not fully. This fix was tested in game by players before release.

**Updating from 0.4.2, 0.4.1 or 0.4.0: your shaders and pipelines do NOT need to be rebuilt.**

### Fixed
- **T-pose / A-pose characters:** heap prerecording (`LARP_HEAP_AHEAD`) is now off by default. It recorded descriptor refreshes ahead of the frame, so a skeleton the game wrote afterwards was shown one frame late, in its bind pose. This also fixes the split-second A-pose when putting on a hat or glasses. `LARP_HEAP_AHEAD=1` turns it back on.
- **DLSS 5 (neural rendering) paused itself:** with DLSS Frame Generation and the MFG Unlocker both active, the openNR route paused DLSS 5 on RTX 40 cards, so it never ran. It now keeps running. Set `LARP_NR_DIRECT_LEGACY=0` to get the old pause back if your card misbehaves with that combination.
- **DLSS 5 turned off every other launch:** closing the game normally ended the process without clearing the DLSS 5 session marker, so the next launch thought the game had crashed and disabled DLSS 5 for that run ("Previous NR session was interrupted"). A normal close now clears it.
- **Black squares with DLSS below Native, and in the sky:** DLSS now reads cleaned copies of the colour and motion-vector inputs. Invalid values (NaN / infinity) there were kept in DLSS's history and grew into black blotches. Not confirmed in game yet: if you still see them, send a screenshot and a Support Bundle. `LARP_DLSS_SANITIZE=0` turns the cleaning off.
- **ASI mods stopped working since 0.4.0:** the job-system CPU hooks added in 0.4.0 (from larp-more-better) clash with most ASI mods. When mods are loaded from `mods\`, they are now turned off, so the mods work again; players without mods keep them. Expect a little more CPU use with mods. `LARP_MODS_KEEP_JOB_HOOKS=1` keeps them on.

### Improved
- **Support Bundle:** it now describes the last game session instead of the last 300 lines of the log, which often covered only a menu. It lists the session's key lines (version, GPU, settings and setting changes, how the game ended), every warning and error once with its count, then the last 300 lines without the periodic counters. It is still anonymized.
- **Launcher picks the right engine:** extracting a new release into a new folder and starting its launcher kept running the `tequila.exe` of the old folder. When the engine beside the launcher is from the same release and the saved one is not, the launcher now switches to it.
- **CPU Profile Auto on large Intel P+E CPUs (24+ threads, e.g. Core Ultra 9 275HX, i9-13900K):** Auto now picks 8 Subrender Workers with Async Compute Off, as for AMD X3D. A tester gained 3-4 base FPS with it. Smaller Intel hybrids keep 5 workers with Async Compute On. Custom settings are not touched.

### Credits
- Thanks to **Yol**, **Mj** and **Toxik** for testing the T-pose fix in game before release, and to **Devcloud** for tracking down the ASI mod clash.

## v0.4.2 (2026-12-19) — NPC flicker fix, calmer CPU after an update

**Updating from 0.4.1 or 0.4.0: your shaders and pipelines do NOT need to be rebuilt.** The first start after updating takes a little longer on the loading screen while Tequila re-indexes the pipelines already on disk. That happens once.

### Fixed
- **NPC flicker and see-through A-pose characters:** 0.4.1 stopped building most quad-mask pipeline variants at startup (about 560 instead of about 13,700). Those variants draw the game's dithered fades, such as people spawning in. Without them, a fading-in NPC, still in its bind pose and meant to be almost invisible, was drawn fully opaque for a frame, and DLSS / frame generation smeared it into a ghost. Startup builds them again as in 0.4.0. A fade that is nearly invisible is also no longer drawn whole while its variant is still being made: it draws no pixel, and its animated vertices are still computed.
- **CPU at 100% during the first session after an update:** 0.4.1 lifted the in-play pipeline compile cap whenever the backlog was large, which also happened in the open world. The cap is now lifted only on menus and loading screens, and two workers compile in the open world as in 0.4.0.

## v0.4.1 (2026-12-19) — ragdoll A-pose fix, lighter pipeline loading, two experimental launcher tools

**Updating from 0.4.0: your shaders and pipelines do NOT need to be rebuilt.** Existing caches stay valid and nothing is recompiled. The first start after updating takes a little longer on the loading screen (a few minutes) while Tequila re-indexes the pipelines already on disk. That is expected and happens once; later starts are as fast as before.

### Fixed
- **One-frame A-pose on ragdolls and skinned characters:** the sharded global-table lock (on by default in 0.4.0) could let a table rewrite land while a draw was reading it, so a draw bound an empty entry for one frame and the body snapped to its bind pose. Rewrites are fully serialized again; sharding is opt-in with `LARP_LOCK_SHARD=1`.
- **Heavy CPU/RAM use while pipelines load:** the in-play compile cap is lifted while the backlog is large (2048 or more), startup quad variants are only built when prewarm asks for them or they were drawn before, and the driver cache is trimmed as soon as physical RAM pressure starts.
- **Quad prewarm** now defaults on only from 40 GiB of RAM (existing configs are reviewed once).
- **DualSense speaker** is off unless `LARP_DS_SPEAKER=1`.

### Launcher & overlay
- **DLSS:** the default Super Resolution preset is labelled `Default (M)`.
- **F9 / F10 overlays restyled:** cleaner cards, one accent colour for metrics, a smaller compact F9 view (FPS, GPU, VRAM, 1 % low; a warning line only under memory pressure) with the other stats and the VRAM pool breakdown in the Full view.
- **CPU Profile (experimental):** Auto / AMD X3D / Intel P+E cores / Safe / Custom. A profile sets Subrender Workers and Async Compute at launch (X3D: 8 workers, async off; Intel P+E and Safe: 5 workers, async on). Auto detects hybrid cores and X3D parts and says what it found. Custom, the default, keeps your manual values. Values are still being tuned with tester feedback.
- **Copy Support Bundle (experimental):** a button in the Console tab copies an anonymized report (version and build id, CPU, GPU, VRAM, RAM, OS, launcher settings, `LARP_*` values, last 300 lines of the launcher log) and saves it to `logs\support-bundle.txt`. Your user folder and user name become `<USER>`, personal paths are cut down to file names, and tokens, passwords and webhook URLs are removed.
- `tequila-portable.txt` next to the launcher marks a portable install.

### Credits
- The CPU Profile and Support Bundle ideas come from a friend of the project. Thank you!

## v0.4.0 (2026-12-18) — visuals, smoothness, multi-GPU/8–12 GB VRAM & redesigned launcher

### Launcher & in-game overlay
- **Redesigned desktop launcher (`1280×720` centered 16:9):** unified dark interface with custom artwork backdrop, sliding segmented controls, uppercase display headings, Fluxer + Buy Me a Coffee links, and a skippable 2-second signature intro on startup.
- **New Tequila F9 performance HUD & pipeline progress card:** off-present glassmorphism F9 telemetry overlay and matching top pipeline compilation card.
- **F10 settings menu polish:** fixed 4K FPS drop and 2 Hz synchronous redraws while the menu is open, and paused DLSS Frame Generation while the F10 menu is visible to prevent UI smearing under FG 2×/3×.

### Visual & shadow fixes
- **Removed breakable-glass vanishing artifacts:** retired an unverified breakable-glass replacement shader that caused car windows and taillights to disappear at certain angles.
- **Transparency & reflections under DLSS SR/RR:** combined the title transparency mask into DLSS SR/RR to eliminate perforated glass flicker, and wired live pre-DLSS `mip_bias` sampler rewriting for sharper textures.
- **Artifacts, sky & TAA fixes:** resolved translucent rectangle artifacts on horizon/edges, ported native ray-tile sorting fixes to eliminate black sky squares even without shader replacements, fixed TAA2 full-tile flicker voting, and wired pre-UI hudless output for FSR Frame Generation.
- **Shadow & visual safety defaults:** added built-in clamps against broken `[untested]` toggles (screen-space shadow clipping, VRS 2×2 coarse shading artifacts, flickering tree tessellation, unclamped volumetric raymarch under DLSS, and RT shadow/foliage bounds) and cleaned up the **PS5 Pro preset** (including automatic medium texture streaming under 14 GiB VRAM).

### Performance, smoothness & multi-CPU threading
- **Restored Tequila 0.2 smoothness defaults:** hybrid P/E-core thread scheduling (`HybridAuto`), spin-then-yield lock contention handling, tuned thin command-list workers, and `LARP_SUBMIT_AHEAD` opt-in.
- **Smarter CPU scaling:** automatically expands recording workers to 8 on 16+ logical thread CPUs (with synchronized async-compute safety) while keeping 5 workers on 6-core CPUs, unified DirectStorage/mip pool sizing, and LP-E core exclusion.
- **Lower CPU overhead:** lock-free 64 KiB radix page table for shadow buffer lookups, fast-path skip in `card_before` when no card work is pending, one-shot post-warmup NVIDIA DXCache trim, and measured NVIDIA Wave32 native-f16 shader pairs.
- **Frame pacing & VSync:** fixed double frame-capping under Reflex, unified FSR FG / XeFG frame-cap handling, wired unfocused window FPS limiting, and added whole-refresh VSync support.

### VRAM (8–12 GB) & multi-GPU support
- **8–12 GB VRAM stability:** restored `100%` default draw distance (still configurable), stopped crediting texheap holes as free VRAM below 15 GiB, added bounded single-retry OOM commit give-back, refusal parking, tighter 8–10 GB streaming and bind-pool caps, copy-slab parity, and `< 9.5 GiB` Ray Reconstruction deferral under FG/recovery.
- **AMD & Intel Arc gating:** properly gated NVIDIA-only and Wave32 shader replacements, tune tables, and parallel BLAS/background-work paths by GPU vendor, added native AMD `LARP_ALIAS_TILED=1` opt-in, and added a `LARP_SHADER_REPLACE=0` kill switch.

### Stability & crash protection
- **Stability guards:** added freed child-entity null-vtable crash guard, record-set capacity truncation guard, always-on RT Ultra safety guards, and WDDM paging-stall watchdog lease.
- **Barrier & submission safety:** flushed pending enhanced barriers before indirect clamp and DLSS mask dispatches, kept experimental barrier/heap fast paths opt-in, and reset unsubmitted FSR-FG overlay upload flags cleanly.

### Credits
- Built on upstream **VK** (GPL-3.0-or-later) with selected fixes and guards adapted from **larp-more-better (LMB)** and community contributors. See [ATTRIBUTION.md](ATTRIBUTION.md) for details.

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
Many fixes first shipped in Tequila 0.2 have since been adopted by VK upstream; this version brings them back in through the upstream engine work, alongside Tequila's own changes.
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

### From upstream VK (including fixes that started in Tequila 0.2)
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
- Sun tiles on by default and VK #1850 hair shadows.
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
- **Upstream VK** engine changes merged into Tequila (`43b8031`), keeping Tequila's own fixes.
- More **upstream VK** engine changes merged (`e8b9775`): particle visibility, shader preparation, stability, Radeon fixes and the replay tools. Tequila's frame pacing, RT batch copies and indexed mip heap lookup are kept. Upstream's adoption of the Whiskey sun-tile fix replaces ours, **kept on by default** (upstream ships it opt-in).
- **VK PR #1850** (unmerged upstream): the shadow-mask sampling body stays wave-local on Wave32 for the three hair/shadow-mask passes (`6cd1ff5`, `LARP_LOCAL_WAVE_BODY=0` to disable).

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
| VK (upstream) | 33.3 | 42.5 ms | 24.1 |
| **Tequila 0.3.0** | **33.6** | **35.3 ms** | **28.4** |
| Whiskey-based reference | 34.4 | 42.5 ms | 23.6 |

Means are within run-to-run spread; the gain is in the tail (smoother frame pacing).

### Tools
- `LARP_FRAME_TIMES=<file>` writes every present interval (`827511d`).

### Known issues
- Title assertion `0x80000003` at `+0x31f50` during startup and a DLSS-G crash at exit: also present on upstream VK.
- `rt_local_shadows` above `low` still shows 8×8 blocks around local lights (investigation paused).

---

## v0.2.0 (2026-12-12) — Maxed-Out Visuals, Grain-Free RT & Zero-Stutter Engine Overhaul

### Upstream Sync & Core Foundation
- Synced with the latest **VK** & `larp` engine improvements (which also integrated 15 of Tequila `v0.1.0`'s original patches upstream):
  - **GPU BC detiling**, **direct VRAM writes**, **warm manifest** fast restarts, and **DXIL shedding** (`v0.6.0`).
  - **Zoom / ADS stutter elimination** (`dstorage/inflate_cache.rs`, separated `MIP_VERSIONS` / `mips_changed` in `descriptor/stage.rs`, async residency `residency.rs`, `ownedslab::shadow_buffer`, `d3d12ma`, upload arena & heap growth tuning) (`v0.6.1`–`v0.6.2`).
  - **Usable startup menu during pipeline compilation** (`#756`/`#781`) and **16 px DLSS render-target alignment fix** eliminating reflection striping (`#807`) (`v0.6.3`).
  - Retired broken volumetric shader `6697dff15287e544.compute.dxil`, faster `prepare-shaders` (`#690`), live KBM binding reload, and `dstorage`/`texevents` hardening.

### Exclusive Tequila `v0.2.0` Visual Fidelity & Ray Tracing Fixes (Maxed-Out Visuals)
- **Eliminated 8 px grainy local RT shadow columns (`larp#3958`):** Fixed DXC `-O3` ballot sinking in all 4 local-shadow compute replacement shaders (`002e93a6cc2aa355`, `0e64f14fae060d04`, `96ccb14ef981fd85`, `dbdbf36298727135.compute.hlsl`), freshly compiled via DXC into `shader-replace/`.
- **Eliminated 16x16 NVIDIA Wave32 RT shadow blocks (`VK #468`):** Added `WaveWide` compiler pass in `larp-shader` (`by_hash/whole.rs`, `idle_lds_reads.rs`) for `2620618869072a85` and `eb9a057a81d18c42`.
- **Vectorized RT shadow ray traversal (`larp#3765`):** Vectorized `Load2/Load3/Load4`, hoisted `records`/`palette` shifts, and added `RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES` in `shaders/replace/trace_shadow_rays.hlsli`.
- **Fixed double `mip_bias` & startup texture sharpness (`VK #672`):** Removed duplicate `mip_bias` application in `sampler.rs`, added `stable` mode, and wired `mip_bias.rs` to read `dlss::render_ratio()` from the very first sampler at boot.

### Exclusive Tequila `v0.2.0` Stutter Elimination, CPU & Memory Optimizations
- **Zero-Hitch Cutscene & Fade Transitions (`rr.rs`, `dlss.rs`):**
  - Restored configurable **`LARP_RR_FRESH_FRAMES`** with a safe default of **`30`** (`1..=600`) so black-screen fades do not force spurious `RR -> SR -> RR` switches.
  - Fixed `prewarm_sr()` in `dlss.rs` to prewarm the DLSS SR feature on the **first** Ray Reconstruction feature creation (instead of only `dispatch == 1`), removing first-fallback transition hitches.
- **CPU Submission & RT Scheduling (`VK #669`, `VK #693`, `VK #641`, `VK #678`, `VK #695`):**
  - Zero-copy `O(N log N)` overlap tracking in `heapfeed.rs` and `outside_ranges` in `shadow.rs`.
  - Consolidated `Host::list_wait` to wait only on the highest compute fence; early relay stop + submission buffer reuse (`host.rs`).
  - Enabled **`LARP_THIN_LARGEST_FIRST=1`** (largest-first command-list scheduling) and **`LARP_RT_BATCH_COPIES=1`** (small RT mesh copy batching) by default (opt-out with `=0`), plus lazy RT compaction on compatible refits.
  - Target skipping & resolved G-buffer probe retirement (`dlss.rs`, `draw.rs`, `rr/gbuffer.rs`).
- **Pipeline Workers, Replay & Memory Safety (`VK #698`, `VK #670`, `VK #672`):**
  - Added `StoredShader` (`pipeline.rs`, `pipeline/created.rs`) for faster shared-shader replay.
  - Split worker condvars into `Work::Any / Requested / Parked` with atomic `set_worker_phase` (`pipeline/make.rs`).
  - Added **`LARP_KEEP_MIN_FREE_MB=2560`** with `+512 MiB` hysteresis so brief startup memory dips do not permanently disable RAM PSO retention (`94,442` PSOs kept, `0` in-game stalls).
  - Enabled **`LARP_MIP_HEAP_INDEX=1`** and **`LARP_DSTORAGE_PREFETCH=1`** (`dstorage/prefetch.rs`) by default (opt-out with `=0`), and tuned `inflate_cache.rs` default budget to **256 MiB** on 24–47 GB RAM systems (overridable via `LARP_INFLATE_CACHE_MB`).
  - Absolute frame deadlines in `frame.rs` (`LARP_SMOOTH_FRAME_PACING` & `LARP_RT_PARALLEL` kept strictly opt-in OFF).
- **Build & Verification:** Compiled in **Fat LTO `x86-64-v3` (AVX2, `codegen-units=1`)**; **`738 / 738` unit tests passing, 0 warnings**.

### Custom launcher (`tequila-launcher.exe v0.2.0`)
- Preserved the custom Bento glassmorphism UI, 3D chrome logo, isolated `app.tequila.launcher` profile, and 1-click GitHub auto-updater (`recompdev/tequila`).
- Added **`VRAM Mip Cache` (`keptMipsMb` / `LARP_KEPT_MIPS_MB`)** field in Settings and synced `settings.rs` with `v0.6.3`'s `ini_only()` schema handling (`frame_warp`).

---

## v0.1.0 (2026-12-11) — Initial Community Optimization Release (based on VK `v0.5.4`)

### Performance & Frametime Regularity
- **Hybrid CPU `<=12T` awareness (`effective_frame_threads()`):** Fixed MMCSS priority inversion, title priority cap (`+1`), `sendprep` splitting (`parts=2, min_weight=512`), and `shadow` worker scaling on Intel hybrid CPUs.
- **Automatic E-Core Offload (`LARP_BG_ECORES=1`):** Moved `dstorage` decompression workers and in-world pipeline compile workers onto E-cores.
- **Translator Priority & Anti-EcoQoS (`list/thin.rs`):** Boosted `larp-list-*` threads to `THREAD_PRIORITY_ABOVE_NORMAL` and cleared Windows 11 EcoQoS throttling.
- **Bounded `heapfeed::writers_done()` Spin-Yield:** Eliminated multi-hundred-millisecond priority-inversion freezes under Windows scheduling.
- **Cutscene Ray Reconstruction & Pipeline Retention Controls:** Added `LARP_RR_KEEP_SR=1`, `LARP_RR_FRESH_FRAMES=30`, `LARP_KEEP_GRAPHICS_PIPELINES=base`, `LARP_PIPELINE_BANNER=startup`, `LARP_IN_WORLD_PIPELINE_WORKERS`, and `LARP_HITCH_MS`.
- **Cherry-Picked Visual & FG Fixes from `v0.5.5`:** Red/orange smoke fix (`#222`), RR moire fix (`#242`), and two-frame DLSS-G re-arm (`#227`).
