# What the classic version patches, and whether the native one has it

State: v0.6.0 (`520ac57d`) with `native/` of `native/gaps`, 24 December 2026. A checklist for the port, not for players. The changelog line by line:
[PARITY_FIXES.md](../../native/docs/PARITY_FIXES.md).

**Has it** says what `native/` holds today:

| Word | Meaning |
| --- | --- |
| yes | the code was read, the file is named |
| partly | there, but something named is missing |
| **no** | wanted, and neither its addresses nor its names were found in `native/crates` |
| not needed | the cause does not exist there |
| not found | looked for by name only; whoever owns the place should look again |
| own way | another solution to the same problem; it was read, not compared in the game |

Nothing here was seen running. "Yes" is about code, not about the picture. **Who** is the part of the work that owns the place: engine, input, launcher,
menu, pack, present, start, upscale. A dash: nothing to do.

"Not needed" mostly has one of these reasons, given as a letter:

* **M** no console memory is emulated: the native version makes its own resources where the engine asks for them, so there are no host copies of title memory, no write watch, no heap feeds.
* **D** the engine's functions that make views and tables are replaced, so there are no shadowed descriptor heaps.
* **P** all programs are translated before play into `render.pack`; there is no translation while playing.
* **S** the engine's own functions for files, saves, sound or input are replaced, so the console's system libraries are not called.
* **T** a tool for looking at faults of the classic layer.

"The same file": `engine/mod.rs` compiles the classic version's with `#[path]`, so a change to it is a change of both.

## The gaps

The thirty that stood here are closed. What is left, and every switch and setting one by one, is in [native-gaps.md](native-gaps.md).

## Patches of the engine's code

### `apps/larp/src`

| Module | What it does | Has it | Where, and what differs | Who |
| --- | --- | --- | --- | --- |
| `hooks::range_allocator` | the shared range allocator takes and frees in constant time | yes | `engine/ranges.rs` | - |
| `hooks::global_tables` | the race of the global tables | yes | `engine/tables.rs` | - |
| `hooks::sysdep_futex`, `thread_policy.rs` | a user-space lock for the job system's dependencies | yes | `engine/futex.rs` (`LARP_JOB_FUTEX`), and `engine/jobs.rs`: workers look on before they sleep | - |
| `hooks::spin_fixes` | three spots where the engine's threads spin on one another: a lock, the frame heaps, a queue | yes | `engine/spins.rs` (two of the three; the frame's memory without divisions is `render/on256.rs`) | - |
| `hooks/node_lock.rs`, `node_wait.rs` | a node of the motion tasks whose lock is never given back is freed, and the log says which | yes | the same file, `node_wait.rs` | - |
| `hooks/watchdog_table.rs` | a lookup without a match and without an empty byte ends (#4766) | yes | the same file | - |
| `hooks::camera_source`, `first_person_fov.rs` | the first-person angle at the camera's last hand-over | yes | `engine/view_angle.rs` | - |
| `hooks::first_person`, `larp-hle/firstperson.rs` | the first-person view | yes | `engine/first_person.rs` | - |
| `hooks::turn_limit` | the camera's limit for turns | yes | `engine/small.rs` | - |
| `hooks::aim_vignette` | the dark edge while aiming | yes | `engine/small.rs`, `engine/effects.rs` | - |
| `hooks::stream_band_choice` | texture detail by the streaming band | yes | `engine/small.rs` | - |
| `hooks::population` | crowds and traffic | yes | `engine/crowds.rs` | - |
| `hooks::rain_height_range`, `larp-hle/rainrange.rs` | the rain volume's height is taken with its own view | yes | `engine/rain_range.rs` | - |
| `hooks::reflex` | the driver's hold at the start of a tick | yes | `render/reflex.rs`, with `LARP_REFLEX_CPU_SLEEP` and `render/cpubound.rs` | - |
| `hooks::settings` with `lod_scale` | draw distance really moves objects (the engine puts its own value back) | yes | `engine/draw_distance.rs`: the scale is written again as the classic version does | - |
| `hooks::upscaler_mode`, `upscaler_fallback` | the engine draws at the chosen size for the upscaler | yes | `render/upscaler.rs` | - |
| `hooks::mip_counts`, `mips.rs` | streamed mips stay on the card | yes | `engine/textures.rs`, `system/streamed.rs` | - |
| `hooks::view_pool_free`, `larp-gpu/slotfree.rs` | a view's place goes back when no list can name it | yes | `render/given_back.rs` | - |
| `hooks::speech` | narration without a voice | own way | `system/absent.rs` | - |
| `hooks::spatial_audio_init`, `larp-hle/spatial_fallback.rs` | another output if Windows' one has no spatial sound | yes | `tequila-sound/endpoint.rs` | - |
| `hooks::audio_mix_unlock` | a lock of the mixer that was not given back | yes | `tequila-sound/program.rs` (`UNLOCK`) | - |
| `hooks::constant_uploads`, `constant_alignments` | constants on 256 bytes | yes | `render/on256.rs`, `render/kept.rs` | - |
| `hooks::fence_wait`, `render_phases`, `render_phases_create`, `descriptor_tables`, `wcheap_final`, `streamed_final`, `stream_pager`, `bvh_memory`, `capacities`, `video_planes` | tell the layer when memory is final, or make room in its emulation | not needed | M, D. Films: `system/movies.rs` | - |
| `pieces.rs`, `heap_events.rs` | addresses and writes of buffers told to the layer | not needed | M | - |
| `heap_events/view_guard.rs` | the search for an instance in a full map ends | yes | `engine/view_guard.rs` | - |
| `copyback.rs` | textures the card writes and the processor reads (phone photos, exposure) | yes | `render/read_back.rs` | - |
| `subrender.rs` | recording threads: five with async compute, eight on Intel P+E and X3D | yes | `engine/threads.rs`: as many as classic, `auto` too | - |
| `jobpool.rs`, `larp-loader/frame_batch_take.rs` | four times the batch contexts, and a wait instead of the end of the process | yes | `engine/jobpool.rs` | - |
| `poolfix.rs` | 48-byte and 32-byte record pools enlarged | yes | `engine/record_room.rs` (48 bytes), `engine/record32.rs` (32 bytes) | - |
| `record_room.rs` | a scratch record when the pool is empty | yes | `engine/record_room.rs` | - |
| `poolfull.rs` | an empty element pool gives nothing instead of trapping | yes | the same file | - |
| `vehfree.rs` | the vehicle buffer pool's list walks are bounded | yes | the same file | - |
| `vehlock.rs` | one thread at a time in that pool | yes | the same file | - |
| `weather.rs` | the weather goes on: seasons, scripts' locks, missions, a hold that nobody lets go | yes | `engine/weather.rs`, on unless `0` | - |
| `rain.rs` | rain in free roam, and the sky and wetness that go with it | yes | `engine/rain.rs`, on unless `0`; `rain_fix` in the menu | - |
| `gi_ultra.rs` | Ultra reflections get finite ranges | yes | `engine/small.rs` | - |
| `gi_ultra::full_reflections` | reflections on the whole grid at every quality, on request | yes | `engine/ultra.rs` | `LARP_FULL_REFLECTIONS` |
| `hair.rs` | hair keeps its shadow in the sun with local ray-traced shadows at Low | yes | `engine/hair.rs` | - |
| `tree_quality.rs`, `tree_keys.rs` | quality above the engine's own without vanishing trees | yes | `engine/tree_quality.rs`, `tree_keys.rs` | - |
| `title_opt.rs` | faster spots in the engine, four of them on: a cache in front of the pipelines' table (`+0xB5A5D0`), 44 counters without a loop, a scan with AVX2 (`+0x4DA9EC0`), a division (`+0x4D9F2F8`) | yes | `engine/hotspots.rs`; the pipelines' table is replaced whole (`render/engine.rs`) | - |
| `mods.rs` | `.dll` and `.asi` files in `mods` | yes | `mods.rs`, `mods/host_name.rs` | - |
| `census.rs`, `inspect.rs`, `shader.rs`, `translate*.rs`, `agility.rs` | tools and start-up | not needed | T, P; Agility: `render/libraries.rs` | - |

### `crates/larp-hle/src` (outside `modules`)

| Module | What it does | Has it | Where, and what differs | Who |
| --- | --- | --- | --- | --- |
| `recguard.rs` | the 16-bit overflow of record sets | yes | `engine/record_guard.rs` | - |
| `crashguard.rs` | a child entity that no longer exists | yes | `engine/crashguard.rs` | - |
| `repairguard.rs` | repeated repairs of a vehicle that has nothing to repair | yes | `engine/repairguard.rs` | - |
| `joinwake.rs` | the main thread looks on before it sleeps at a join | yes | `engine/joinwake.rs` | - |
| `rtultra.rs`, always-on part | roughness rows and six live vectors of Ultra, `SR_UPSCALE` in step with the quality, tile-list pointers cleared before the pass goes | yes | `engine/ultra.rs` | - |
| `rtultra.rs`, spacing of light probes | no longer stuck at Ultra's | yes | `engine/small.rs` | - |
| `rtultra.rs`, tuning | opt-in | not needed | off by default | - |
| `rrtitle.rs` | the engine hands out raw reflections for Beer RR | yes | `render/raw_title.rs`: the same seven places, all or none | - |
| `water_order.rs` | order of the water's disturbances | not needed now | off by default in the classic version too | - |
| `viewwatch.rs` | a log line when the first-person view drops | yes | `engine/view_watch.rs` | - |
| `mouselook.rs`, `native_actions.rs`, `vehicle.rs` | mouse aiming, native actions, vehicle camera | yes | `tequila-input` files of the same names | - |
| `settings*`, `settings/menu*` | F10 and the settings file | own way | `settings/`, `panels/f1/` | menu |

### `crates/larp-loader/src`

| Module | What it does | Has it | Where, and what differs | Who |
| --- | --- | --- | --- | --- |
| `script_guard.rs` | a script reads or writes a field of no object | yes | `larp-loader/script_guard.rs` in `native/crates` | - |
| `parachute_guard.rs` | the parachute's object cleared too early | yes | on unless `0` | - |
| `ps5_rumble.rs`, `vehicle_notch.rs` | the PS5 version's rumble curve and throttle notch | yes | `tequila-input` | - |
| `console_insn.rs` | the console processor's instructions | yes | native `larp-loader/console_insn.rs` | - |
| `console_insn/insertq_thunk.rs` | `insertq` patched into plain code instead of a fault each time | yes | `larp-loader/console_insn/` | - |
| `crash.rs`, `stacks.rs` | says where it broke | yes | `system/ending.rs`, native `larp-loader` | - |
| `prepare.rs`, `relocate.rs`, `resolve.rs`, `thunks.rs`, `tls.rs`, `threads.rs`, `windows.rs`, `after.rs`, `detour.rs`, `callhook.rs`, `replay.rs`, `hooks.rs` | how the program is loaded and hooked | own way | native `larp-loader` (its own state of the same crate); preparing on several threads: see `start.rs` | start |
| `tls_watch.rs` | | not needed | T | - |

## Settings that are held

`crates/larp-hle/src/settings.rs`, `floor`: values the engine takes and draws wrongly with. The native version offers these settings, marked untested, and
holds them by the same rules (`settings/held.rs`, `RULES`), with the same switches.

| Setting | Held | Why | Released by |
| --- | --- | --- | --- |
| `alpha_transmission` | not above the engine's own | coloured noise on faces | `LARP_THIN_LIGHT_ABOVE_RETAIL=1` |
| `tree_quality`, `imposter_quality` | not above the engine's own, unless `tree_quality.rs` is in | trees vanish | `LARP_TREES_ABOVE_RETAIL=1` |
| `rt_local_shadows` | not above the engine's own on a Radeon, Native only (`held::LAMPS_ON_RADEON`) | the card stops answering | `LARP_RT_LOCAL_SHADOWS_ABOVE_RETAIL=1` |
| `global_illumination_quality` | Ultra by the rule in `clamp_gi_ultra` | white fog, mirrors blown out | `LARP_RT_GI_ULTRA` |
| `directional_screen_space_shadow_quality` | off | shadows cut off on cars, people and edges | `LARP_SSS_ABOVE_OFF=1` |
| `vrs_enabled` | off | 2x2 blocks at shadow edges and in reflections | `LARP_VRS_ALLOW=1` |
| `tree_tessellation_enabled` | off | trees flicker | `LARP_TREE_TESSELLATION_ALLOW=1` |
| `volumetrics_raymarch_resolution_unclamped` | off | light in the air out of place under DLSS | `LARP_VOLUMETRICS_UNCLAMPED_ALLOW=1` |
| `manual_mip_bias` | 0 under DLSS, FSR and XeSS, unless the player set it | Series S's -1.5: stripes and dots in textures | `LARP_TITLE_MIP_BIAS=1` |
| `async_compute_enabled` | off with more than five recording threads | the engine has twelve places for contexts; past that, structures for rays go missing | - |
| `reflection_quality` | Ultra with Beer RR | the same: `render::raw::holds` | - |
| `directional_shadow_quality`, `shadow_soft_shadows` | only on request | | - |

## The system's side: `crates/larp-hle/src/modules`

| Module | What it does | Has it | Where, and what differs | Who |
| --- | --- | --- | --- | --- |
| `achievements*` | offline achievements | yes | `achievements/` | - |
| `apu*`, `dsp.rs`, `larp-opus` | Opus, XMA, reverb | yes | `tequila-sound` | - |
| `audio.rs`, `audio/scheduling.rs` | the mixer under Windows' "Pro Audio" | yes | `tequila-sound/scheduling.rs` | - |
| `audio/device.rs` | `LARP_AUDIO_DEVICE_MS` | not needed | the variable has no effect in the classic version either: the engine plays through `ISpatialAudioClient`. `LARP_AUDIO_BUFFER_MS` is there | - |
| `display.rs` | Photo Mode pictures, SDR and HDR10 | yes | `player/photos.rs` | - |
| `display.rs` | the screen stays on | yes | `system/comfort.rs` | - |
| `dstorage.rs`, `dstorage/*` | reads: order, shielded first readers, stores, read-ahead | yes | `system/reads.rs` (order), `shield.rs`, `ahead.rs`, `store.rs`, `warm.rs`, `quiet.rs` | - |
| `dstorage.rs` | a read that fails for want of memory is tried again | yes | `system/files.rs` (`AGAIN`), `larp-core/patience.rs` | - |
| `files.rs`, `files/opens.rs`, `storage.rs`, `kernel.rs`, `media.rs`, `net.rs` | drives, opens, films, no network | yes | `system/files.rs`, `movies.rs`, `network.rs` | - |
| `xgamesave*` | saves, with patience for scanners and sync clients | yes | `system/saves.rs` | - |
| `placement.rs` | processors: V-Cache, P and E cores | yes | `engine/placement.rs`, `LARP_CORES` with `split`, `title`, `primary`, `no-lpe`. On an AMD processor of two equal halves `auto` leaves the threads to Windows, where the classic version splits | - |
| `lifecycle.rs` | the end of the game | yes | `system/ending.rs` | - |
| `waits.rs`, `xmem*`, `xg.rs`, `d3d12x.rs`, `host.rs` | console memory, layouts, device | not needed | M | - |
| `xasync*`, `xgame*`, `xnetworking.rs`, `xpackage.rs`, `xstore.rs`, `xsystem.rs`, `xuser.rs`, `xgameui.rs`, `speech.rs` | the console's services, offline | own way | `system/services.rs`, `user.rs`, `store.rs`, `title.rs`, `absent.rs`, `tasks.rs` | - |

### `modules/gameinput`

| Module | What it does | Has it | Where, and what differs | Who |
| --- | --- | --- | --- | --- |
| `mnk.rs` | keyboard and mouse as a pad | yes | `mnk.rs` | - |
| `mnk.rs`, wheel (`a8b93338`) | notches stay apart; the other direction counts at once | yes | `tequila-input/mnk.rs` | - |
| `mnk.rs`, `bindings.ini` | one bad line does no harm; one changed key moves no other | yes | `tequila-input/mnk.rs` | - |
| `taps.rs`, keys | presses between two frames | yes | `keys.rs` (`Latch`) | - |
| `taps.rs`, pads (`191058da`) | the same for a pad's buttons and triggers | yes | `tequila-input/taps.rs` | - |
| `menumouse.rs`, `touchpad.rs`, `ps5_trigger.rs`, `script.rs`, `sdl.rs` | menus by mouse, touchpad, triggers, scripts, pads | yes | files of the same names | - |
| `playstation.rs` | PlayStation pads by HID | yes | `playstation.rs`; reading while rumble is sent: to be compared, its writes have an overlapped wait of their own | input |
| `playstation.rs`, light bar | it no longer goes dark or stays on one colour after a change of windows (`9138a806`, `e0ebb537`) | yes | `tequila-input/playstation.rs` | - |
| `haptics.rs`, `band.rs` | haptics by USB | yes | `tequila-input/haptics.rs`, `band.rs` | - |
| `haptics.rs` | haptics by Bluetooth, the controller's speaker (phone, radio, interface) | yes | `tequila-input/haptics.rs` | - |
| `feel.rs` | the engine feel of the PS5 version | yes | `tequila-input/feel.rs` | - |
| `feedback.rs` | strength of rumble, triggers and haptics | yes | `feedback.rs`, `strength.rs` | - |
| `padlights.rs`, `xbox_led.rs` | lights of other controllers | yes | `tequila-input/padlights.rs`, `xbox_led.rs` | - |
| `mouselook.rs` | the mouse back at full rate after an overlay | yes | `mouselook.rs` asks Windows who has the raw mouse and takes over | - |

## The renderer: `crates/larp-gpu/src`

### Picture

| Module | What it does | Has it | Where, and what differs | Who |
| --- | --- | --- | --- | --- |
| `dlss.rs` | DLSS in the engine's place | yes | `render/dlss.rs` | - |
| `dlss.rs`, model | K on RTX 20 and 30, else M; K at full size | yes | `render/dlss.rs` (`PRESET_K`) | - |
| `dlss/sanitize.rs` | cleaned colour and movement; a broken texel takes its neighbours' colour | yes | `render/dlss_inputs.rs` | - |
| `dlss/mask_combine.rs`, `bias_mask.rs` | the engine's masks as DLSS's bias mask | yes | `render/dlss_inputs.rs` | - |
| `dlss/menu.rs` | RR guides behind a menu are brought to size | not needed | guides are found per picture; a picture without them is DLSS's | - |
| `dlss/colour_check.rs`, `sharpen/replay*` | | not needed | T | - |
| `dlss/nr*` | DLSS 5 neural rendering | yes | `render/neural.rs`, `neural_direct.rs` | - |
| `rr.rs`, `rr/convert.rs`, `rr/gbuffer.rs`, `rrdecode.rs`, `rrhit.rs` | Ray Reconstruction and its guides | yes | `render/rr.rs`, `shaders/guides.hlsl` | - |
| `rr.rs`, model | E from Balanced up, F below | yes | `render/rr.rs` | - |
| `rr/water.rs` | water in the guides | not needed now | off by default; Beer RR's guides replace it | - |
| `rrraw.rs`, `rrraw/*` | Beer RR: raw reflections; layers; hit distance | yes, not seen in the game yet | `render/raw.rs`, forms 80 and 82 of the pack. `LARP_RR_RAW_KEEP`, `_GUIDES` and `_SPECMV` do nothing and the log says so (classic's defaults for them are what runs) | - |
| `raw_shadows.rs` | raw shadows for RR | yes, not seen in the game yet | `render/raw_shadows.rs`; off by default | - |
| `fsr.rs`, `ffx.rs` | FSR | yes | `render/fsr.rs`; colour and movement not cleaned, see above | upscale |
| `xess.rs` | XeSS | yes | `render/xess.rs` | - |
| `sharpen.rs` | RCAS, CAS | yes | `render/sharpen.rs` | - |
| `sampler.rs`, anisotropy | 16 texels | yes | `render/samplers.rs` | - |
| `mip_bias.rs` | bias by the size drawn | yes | `render/samplers.rs` (`MIP_AUTO`, `MIP_AUTO_SOFT`) for samplers the engine makes | - |
| `texture_policy.rs`, `keptagain.rs`, `frame/mip_limits.rs` | how much streaming may keep | own way | `render/limit.rs`, `engine/budget.rs` | - |
| `hdr.rs`, `tonemap.rs` | HDR10; grading | yes | `render/hdr.rs`. The grading (`LARP_RENODX=1`) has no effect in v0.6.0: nothing hands its constants to a program ([PARITY_FIXES.md](../../native/docs/PARITY_FIXES.md)) | - |
| `hdr.rs` (`88578030`) | HDR refused: the engine draws SDR, and F10 says why | yes | `render/hdr.rs` (`REFUSED`) | - |
| `pipeline/host.rs` (`145ce873`) | depth bias scaled for the stand-in of 16-bit depth | yes | `render/formats.rs` (`depth_bias`) | - |
| `primitive.rs` | rectangle lists | yes | `render/rectangles.rs` | - |
| `draw/water.rs` | water at full resolution | not needed now | a switch in the classic version | - |
| `rt.rs`, `rt/*`, `bvh.rs`, `t4.rs`, `rtmiss.rs` | structures for rays | own way | `render/structures.rs`, `rays.rs` | - |
| `overlay*` | F9, F10 | own way | `panels/` | menu |
| `cullfirst.rs` | culling never runs without its pipelines | not needed | pipelines are made before play (`prepare.rs`, `finished.rs`) | - |
| `retired_shaders.rs` | breakable glass | not needed | the pack holds one form of each program | - |

### Pictures between, and when they are shown

| Module | What it does | Has it | Where, and what differs | Who |
| --- | --- | --- | --- | --- |
| `dlssfg.rs`, `streamline.rs`, `slfg.rs` | DLSS frame generation | yes | `render/generate.rs`, `dlssg.rs`, through the driver, without Streamline | - |
| `hudless.rs` | frame generation gets the picture without the interface | yes | `render/screen_generated.rs`, at 4K too | - |
| `planes.rs`, `LARP_UI_PLANE_4K` | the interface's own plane at 4K | yes | `settings/`, `render/screen_generated.rs` | - |
| `LARP_FG_HITCH_RESET` | generation begins anew after a hitch | yes | `render/generate.rs`, off by default as there | - |
| `framewarp*` | Frame Warp, pictures with interface left out | yes | `render/warp.rs`, `render/warp/` | - |
| `fsrfg.rs`, `xefg.rs` | FSR and XeSS frame generation | yes | `render/fsrfg.rs`, `xefg.rs` | - |
| `pacing.rs`, `host/vblanks.rs`, `frame.rs`, `shown.rs`, `present_queue.rs` | limit, vsync, even spacing | yes | `render/frames.rs`, `refresh.rs`, `pace.rs`, `vblanks.rs` | - |
| `reflex.rs` | Reflex | yes | `render/reflex.rs` | - |
| `tickhold.rs` | no work ahead of the card with 2x | yes | `render/tickhold.rs` | - |
| `cardawake.rs` | light work keeps the card's clocks up behind menus and black screens | yes | `render/cardawake.rs` | - |
| `window` checks | overlays' and mods' windows are not taken for the game's | not needed | the window is made by us (`system/window.rs`) | - |

### Card, memory, pipelines

| Module | What it does | Has it | Where, and what differs | Who |
| --- | --- | --- | --- | --- |
| `indirect.rs`, clamps | counts of indirect work are bounded | not needed | M: the classic version bounds counts that its own emulation may have written wrongly. Here they are the engine's own; past 65,535 groups `render/parts.rs` cuts | - |
| `indirect.rs` (`0dcf2319`), `pipeline/manifest.rs` | lists of rays past 65,535 groups in parts | yes | `render/parts.rs` | - |
| `barriers.rs`, `memory.rs` | the engine's waits; raw addresses | yes | `render/recorder.rs`, `turns.rs`, `space.rs` | - |
| `cardmem*`, `residency.rs`, `coldtargets.rs`, `hostmem.rs` | the card's memory as one budget | own way | `render/limit.rs`, `space.rs`, `card.rs`, `system/trim.rs` | - |
| `cardmem/commit.rs` | memory refused: give back, try once more | yes | `render/card.rs` (`again`): asked for once more after giving back | - |
| `nvprofile.rs` | driver profile | yes | `render/driver_profile.rs` | - |
| `drivercache.rs`, `ramtrim.rs`, `cache_space.rs` | working set and disk caches | own way | `system/trim.rs` | - |
| `pipeline/make.rs` (`87c56864`) | "Precompiling shaders" goes on if a driver stands still | own way | `render/prepare.rs`: another process compiles, and it is ended when nothing more is heard of it for `LARP_STARTUP_STALL_S` (240); the game goes on in any case | present |
| `pipeline*`, other | caches, catalogues, canonical forms | not needed | P; own ones: `compiled.rs`, `finished.rs`, `cached.rs` | - |
| `pipeline/samplers.rs` | static samplers in one order for NVIDIA | yes | `render/sampler_places.rs` | - |
| `shader_replace.rs`, `shaders/replace` | our own programs | yes | `larp-pack/src/ours.rs` `allowed`: all but two, and one that is for NVIDIA alone; where a card cannot run them, the title's own | pack |
| `aftermath.rs`, DRED | what the card was at when it stopped | partly | `render/crash.rs`; with `LARP_D3D12_DRED=faults`, which the launcher sets after a lost card. No Aftermath (a tool) | - |
| `stall.rs` | what threads wait for when nothing moves; the engine's watchdog is fed while Windows moves card memory | yes | `system/ending.rs`, `system/window.rs`, `render/slow.rs` (`Paging`) | - |
| `vendor.rs`, `pipeline/compiler_guard.rs` | faults of single drivers | yes | `render/card.rs`, `guard.rs`, `theirs.rs` | - |
| `allocators`, `bufahead`, `bufobj*`, `card_pool`, `copyback*`, `copyslab`, `depthahead`, `depthmem`, `descriptor*`, `detile_gpu`, `directslab`, `fillclose`, `finals`, `formatviews`, `hairtables`, `halves`, `heapahead`, `heapfeed*`, `heaps`, `host*`, `list*`, `mips*`, `nvapi`, `ownedslab`, `pager`, `pagetable`, `pieces`, `poolheap`, `refill`, `regions`, `rootsize`, `safecopy`, `shadow*`, `sparse`, `staging`, `streamed`, `submitahead`, `tablefill*`, `texevents`, `texheap`, `texslab`, `texture*`, `titleviews`, `untile_sw4kb`, `watch`, `wcdemand`, `wcheap` | the emulation of the console's memory and heaps, and its speed | not needed | M, D | - |
| `abtest`, `again`, `askwhy`, `capture`, `cardzones`, `constcheck`, `copystat`, `culltrace`, `cutlog`, `framewaits`, `kernelcalls`, `loopreport`, `made`, `mips/trace`, `nullviews`, `passes`, `passrec`, `pickwatch`, `pix`, `shows`, `skinstat`, `submitzones`, `tableslots`, `texlevels`, `uber_dump`, `vmcalls`, `writers` | | not needed | T | - |

## Fixes in the programs

`larp-pack` uses the root `crates/larp-shader` and the root `shaders/replace`, so these come with the pack. That holds when the pack is made anew, not for
one made before.

| Fix | Where it is | In the pack |
| --- | --- | --- |
| Local shadow denoisers averaged (0.5.2) | `shaders/replace` | yes |
| Sun shadow's edge over four angles (`1679e23b`) | `191ecaed66eea3b1`, `922e1d0ee1e19a85`, `ab5455fc6abb804f`, `be6ce5d849d51127` | yes |
| Dark blocks in lamp shadows | `shaders/replace`, `shadow_atlas.hlsli` | yes, with a history of its own: `shaders/native-replace/lamp_history.hlsli`, `render/lamp_history.rs` |
| Stripes in the ray tables at native 4K (`732ce362`) | translator and 0873f80d... among the programs | yes; `0873f80dd84a3c5c` is translated on NVIDIA, and the translator has the fix too |
| A light probe's ray goes through its own lamps (`f153c485`) | translator | yes |
| Finite lighting on a mirror (`7211fc13`) | translator | yes |
| Rays that hit nothing, terrain indices, black squares of the ray tiles (0.5.0) | translator | yes |
| Raw reflections for Beer RR | translator, on request | yes, form 80 of the pack |
| Lists of rays in parts | translator and `indirect.rs` | yes: `render/parts.rs` |

## Beside the game

| What | Has it | Who |
| --- | --- | --- |
| Discord Rich Presence | yes | the launcher does it for both |
| Presets for Series S, Series X, PS5 Pro (0.6.0: people's textures, graphics options only) | yes: the launcher writes them for both; F1 has some of its own besides | launcher |
| F9 alerts that show only what is true, F11 | yes: `tequila-overlay` compiles classic's own files | - |
| HDR peak, paper white, black level as settings | yes | rows of the menu |
| Ultrawide (`larp-ultrawide`) | yes, `engine/shapes.rs` | - |
| Achievements, save profiles, screenshots | yes | - |

## Our own commits and v0.6.0

`git cherry v0.6.0 a58ec4a0e7` marks 21 commits as missing. None is: v0.6.0 has each of them in a rewritten commit. Their added lines were looked for one
by one, and where a line is gone, the code that stands there now was read. Nothing had to be brought over.

| Commits | In v0.6.0 |
| --- | --- |
| `78eb18e2`, `4fd40e73`, `a7742f9b`, `04482f23`, `e5db8718`, `1f98cd6a`, `5233e5d1`, `008c956f`, `a2653f67`, `5807fb14`, `2b37b851`, `d24a8ace` | as they were, but for wording and small changes around them |
| `8a121881` | the same, lost ranges counted by length instead of end (`bd7cd17a`) |
| `d625e4bc`, `c4cf9b3a` | `0240ed32`, which does it under HDR10 on the start screens too; copies of an earlier time go with `hudless::let_go` |
| `65d49769`, `1448489b` | `ui_plane_at_4k` in `larp-hle/settings.rs`, `auto` included |
| `195654ce` | `framewarp::direct_inputs` and `WarpPath::for_generation`. The switch `LARP_FRAME_WARP_KEEP_UI` and the line in the log are gone |
| `1679e23b` | `ba9b1267`, on newer forms of three of the four programs |
| `97a50243` | `descriptor/lent.rs`, `descriptor/room.rs` |
| `fdab381d` | there, but nothing is let go unless `LARP_COLD_PSO_EVICT` asks for it. That is on purpose: lights far away came in late |

The changes in `scratch/tequila-v050` that were never committed are in v0.6.0 too. What is not: `memprobe.rs`, a tool for measuring, and an own way of saving
HDR10 frames as pictures, for which v0.6.0 has a better one (`capture.rs`).
