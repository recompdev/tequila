# The game's side of the system on a PC

The renderer (`docs/PC_RENDER.md`) replaced what the game asks of the graphics card. This is about everything else it asked of the console:
how it is started, memory, files, saves, the player, work in the background, sound, input. It is a PC program: Windows starts the
game's own exe, what Windows has is asked of Windows, and what only a console has is code of ours (`crates/tequila-pc/src/system/`,
`crates/tequila-input`, `crates/tequila-sound`). Nothing of the layer that ran the game before is compiled any more.

Nothing here translates calls. A console function that has a meaning on a PC is replaced by a PC function that does it; one that has none
goes away where the game calls it.

## The program

`tequila-native pc-program <the game's exe> <out> [<the version's name>]` (`system/program.rs`) writes a copy of the exe with two sections added at its end.
No byte of the game's code moves.

- `.pcdata`: what our library needs of the original (its hash, its headers' values), what this version is called, a new import table, exports. The name
  is there so that no two versions have the same file: what is new in one is in our library, and launchers tell programs apart by their files.
- `.pctext`: one jump, to our beginning.

The new import table begins with our library (`tequila_native.dll`, function `tequila_start`) and goes on with every function of the original's
that this Windows has: 437 of 587, asked of Windows when the program is made. Their addresses go straight into the game's own slots, before
any code of the game's runs. That matters: Windows calls the program's thread callbacks for every new thread, ours included, and they call
plain functions of the C library.

Three things that are easy to get wrong:

- Windows passes over a library whose first address slot is empty. Our own row's slot therefore holds the name's address in the file.
- The name of a library has to lie in a section of the file like any other text; ours are written into `.pcdata`.
- Libraries whose names Windows knows but that mean something else on the console (`ws2_32`, `winhttp`, `gameinput`) are never asked of Windows:
  the game stays off the network.

Windows starts it. Our library sets everything up and the program's first thread jumps to the game's own beginning. The process *is* the
game's program, so its thread-local storage, its exception tables and its handle are the real ones: 53,246 rewritten reads of the thread's
storage, which mapping the exe like a library needed, are gone.

Library and tool are built one after the other, `cargo build --release -p tequila-game --lib` and then `--bin tequila-native`: at once they write over
each other's passing files.

The program needs beside it: `tequila_native.dll` (`apps/game`) and `render.pack` with its list `render.pipelines` (PC_RENDER.md). The game's folder is
the program's own or `LARP_GAME_DIR`.

## Who starts it

A player starts `tequila.exe run <the game's exe> --execute`, as for the classic version (`apps/larp/src/native.rs`). `LARP_ENGINE` says which version:
`native`, `classic`, or `auto`: then `engine` in `menu_style.ini` beside `settings.ini`, then `DEFAULT` in that file. For the native one it

1. looks at the game's build and at the card, the latter in a process of its own, for a driver may fail there;
2. writes the parts it carries (`TEQUILA_NATIVE_DIR` when it is built; a release may bring them as files instead) and `D3D12Core.dll` to `native\` beside
   itself;
3. has the pack made there from the game's files (feature `native-pack`), the list of pipelines, and the program, `native\tequila.exe`;
4. has the pipelines compiled into the cache (PC_RENDER.md, "Pipelines before play"), with a window in which the player can go on without;
5. starts the program, and stays until it is over, also when it begins anew.

Each of these can be stopped at any time and goes on at the next start. None writes to the game's folder, and none begins without the room it needs and
4 GiB more. Where one fails, a line `native: not used: <why>` says so and the classic version starts. That holds until ten seconds after the program has said
in its log that the game begins; what goes wrong later is no reason to start another game.

The two processes know of each other by `TEQUILA_STARTER` (two inherited handles). If `tequila.exe` is ended, the game ends in good order
(`system/ending.rs`). If the player chooses the classic version in the menu, the game sets an event and ends, and `tequila.exe` goes on with that. The
classic version holds the same file of the saves as this one (`system/alone.rs`), so only one of them plays.

The program's log lies beside that of `tequila.exe` (`LARP_LOG_FILE`) as `<its name>-native.log`; without one it is
`<data>/7952987A/logs/tequila-native.log`, and is said on the console too.

## The start

`src/start.rs` takes the program from Windows' first call to the engine's own beginning. See [Loading and menu timings](LOADING.md) for measurements.

1. A game that begins anew waits for the one before it to be gone.
2. The program says which original it was made from. Another build ends here.
3. Folders: the game's, the player's (`<data>/7952987A/`: `saves`, `storage`, `temp`, `settings.ini`, `crashes.log`), and what can be made again
   (`<cache>/`: `pipelines`, `dstorage`, `images`). What can be made again leaves the last 4 GiB of its disk alone: they are the saves'.
   (The process that only compiles pipelines goes no further than this: PC_RENDER.md, "Pipelines before play".)
4. Nobody else plays with the same saves (`system/alone.rs`): two would write over each other's. A file in the player's folder is held open that nobody can
   open meanwhile. If another game has it, that one's window comes to the front and this one ends; if it is just about to end, it is waited for.
   Then the saves are copied to `save-backups` beside them, if something in them is new (`crates/larp-backups`, shared with the classic version;
   `LARP_SAVE_BACKUPS=0`).
   Then Windows' HDR is switched on if the game is to have it (`crates/larp-hdr`, shared with the classic version; `LARP_HDR_AUTO=0`).
   `system/ending.rs` puts that back.
5. Mods (`src/mods.rs`): others change the program as it is, before us. The `mods` folders are those `tequila.exe` reads (above it, beside it, in `%LOCALAPPDATA%`), then the one beside this program; a `winmm.dll` proxy beside `tequila.exe` comes first. `LARP_NO_MODS=1`: no folder is read.
6. The settings, for the next steps ask for them.
7. While the first thread makes the device, `pc-recording` aims the engine's instructions at larger arrays. The first thread joins it before anything copies instructions. If the worker cannot start, the first thread does both jobs in order.
8. The size the game draws in, the sound, the changes in the engine, the settings' hook and the renderer.
9. The system: its services, memory, files, and the last free places of what the program asks others for. One that nobody fills ends the start by name.
10. Input; it leaves the game alone while our menu is open, and never else: whoever watches a test can take over at any time.

Whatever goes wrong is said in the log, and in a window if there is nobody to read one. What tests ask for (`LARP_SCENE`, `LARP_PC_CENSUS`) comes in
between and does nothing otherwise.

### Fast Startup

Native enables **Fast Startup** by default. Turn it off in the launcher's Game tab
(`fastStartup`) or start with `LARP_FAST_STARTUP=0` to bypass the entire feature.
Skip Intro Movies (`LARP_SKIP_INTRO`) still controls the videos. The separate
`skip_start` setting still sends A periodically if explicitly enabled.

On build 1.0.2.1 the first idle account screen continues once a player is signed
in. An open account picker is left alone. Until the first load ends, only the
controller-disconnected prompt gets an automatic answer. The opening camera
must match both a name returned by the opening script and a scene it created
under the loading picture. Only then can the two streaming waits be shortened.
After loading, the hooks pass through for the rest of the process.

Native reads small ranges of `shaders.rpf` from a temporary snapshot (about
393 MiB on this build), released at the end of that load. An explicit
`LARP_LOAD_POLL_US` takes precedence over the fast file polls. NVIDIA's
Streamline and NGX readers can reuse a profile session during initialization
when the driver export matches its file and is reachable. Native keeps its
writable shader heap and ReBAR session separate. The log reports cache use.
No VISE plugin or proxy DLL is needed. Remove the standalone Faster Startup
mod before using the native version to avoid competing hooks.

## Settings

`src/settings/`. One file, `settings.ini` beside the saves, with the keys and meanings it has always had, so other programs that share the saves
read it too: a key we do not know is said in the log and left as it is, and a change replaces one line. Darner's file is read as it stands: options have its
names (former ones are read and written again under those), and what only Darner has something for stays without a warning. `resolution` counts from the next start on. An editor may write it in any of the usual ways.
Whoever has it open just then is waited for, up to three seconds; if it cannot be read at the start, the panel says so.

Most options are fields of the engine's own settings, for which the console's version has no menu. They go into every block of settings the engine is
about to make current, the first one included. Some are ours: `frame_rate` also sets how long a frame takes (`render/frames.rs`), `display_mode` the
window, `texture_detail`, `first_person` (F7), the people and cars in the streets, `reflex`, `hdr` (from the next start), frame generation, and the four effects of the screen that the engine has no setting
for. The log names those that are set and that this program has nothing for yet.

**While the game runs** the player changes them in the menu (F1 or F10, `src/panels/`). Ours change by themselves. For the engine's own, the function its
keeper of settings is asked by once a frame, whether there is anything to do (+0x4F6C90), gets a step before it: a copy of what is current with the
new values in it goes to the keeper's own function for that, the way the console's menus would do it, and it makes them current when it is time. It is
given one change at a time: while a former one still waits, the next one does too.

### Tree distance

In Native, `tree_quality` controls how far trees stay 3D and how far they keep their finer meshes.
Default, Low and Medium keep the original distances. High uses 1.5× and Ultra uses 2×.
For a tree that normally switches to a flat picture at 60 m, the new transition is at 90 m or 120 m
before the scene's draw scale. Longer distances can increase drawing and memory costs.
`imposter_quality` controls the detail of the flat pictures independently.

The mesh steps follow menu changes during play, stopping short of the last mesh's end.
**Restart after changing tree quality to move the 3D transition.** The map stores the distance
when it creates each tree. Pictures still load at the original distance so they remain available
while nearby models stream in.

Two environment variables override these distances independently at launch.

| Variable | What it changes | Values |
|---|---|---|
| `LARP_TREE_REACH` | Where 3D trees give way to pictures | `auto` (startup quality), `1.5`, `2`, `0` or `off` (original distance) |
| `LARP_TREE_DISTANCE` | Steps between finer and coarser meshes | `auto` (live quality), `1.5`, `2`, `0` or `off` (original steps) |

Unset variables use `auto`. Set both to `0` to restore both original distances. At 1× reach
Native skips the extra map, batch and streaming hooks. If any required retail instruction or
table entry differs, the settings safety limit stays in place.

### Texture distance and driving

Draw Distance (`draw_scale`) scales the original values of `tex_lod_scale_global`, `tex_lod_scale_buildings`,
`tex_lod_scale_objects`, `tex_lod_scale_hd`, `tex_lod_scale_orphan_hd` and `tex_lod_scale_mat_high` at startup and on live changes.
An explicit value wins for that field. The first five accept numbers from 0.25 to 4 and high materials accept 0.0625 to 1,
including values between menu steps. Distant models and the lower material tiers keep their own settings.
The title multiplies the applicable global, object type, model and material scales together. Raising several can cost considerable VRAM.

Both `[picture]` and `[untested]` work. For these six keys the last valid number wins even if a generated `default` follows it.
Resetting a key in the menu comments out earlier copies so the reset survives a restart. The launcher can reset untested keys
when applying a preset. Check the first engine settings line in the log for the actual values sent to the title.

The separate `texture streaming` log line gives the requested multiplier, what the memory budget allows and the current multiplier.
The sampler bias log reports how textures are sampled and can stay at −0.585 at DLSS Quality when streaming reaches farther.
With room to spare, automatic streaming targets about 2.9× at Quality, 3.3× at Balanced and 3.9× at Performance.
It returns to 1× at native resolution or with `mip_bias = off`. `auto-soft` uses only the render-size correction.
Mode changes move at 0.25 mip per second. A small memory budget or a 7 to under 10 GiB card halves the extra mip levels,
so the boost cannot exceed 2×. Unknown capacity, less than 7 GiB or tight VRAM removes the boost immediately.
After pressure clears, recovery waits eight seconds and ramps up again. These limits also apply to fixed multipliers.

With `sharper_textures = default`, Native uses automatic distance and soft driving limits. Explicit `on` uses automatic distance and
fine driving detail. Explicit `off` keeps the game's rules. The environment can override either choice independently.
Soft mode spreads the limit for objects smaller than 7 m over 28 to 33.6 m/s, allowing grade 2 on small objects and grade 3
on larger ones. Fine mode allows the requested grade. With tight VRAM both use the game's upgrade limits while retaining
already loaded detail. The engine can still request a downgrade. Neither mode changes the order of disk reads.

### First-person shortcut

Open **F10**, go to **HDR & FX** and confirm a **First-person shortcut** to use it immediately. The menu saves `pad_first_person` in `settings.ini`. The environment variable `LARP_PAD_FIRST_PERSON` takes precedence over the file.

| Value | Input |
|---|---|
| `off` (default) | Disable this shortcut |
| `square_dpad_down` | Square or Xbox X with D-Pad Down |
| `stick_clicks` | Press L3 and R3 together |
| `steam_grip` | Upper right grip on an SDL Steam controller |

The shortcut changes the view for the current session. F7 still saves the view. Both use the same first-person FOV setting.

To hide the “First person” and “Third person” messages for both shortcuts, turn off **Camera switch notice** in F10 next to **First-person shortcut** (`camera_notice = off`). The messages are on by default.

A fully held trigger reserves the two button combinations for gameplay. After Square/X and Down toggle the view, both buttons must be released before either can act again.

**The effects** (`engine/effects.rs`) are left out at their source, so that no work is done for them and no program of the game's is another one:

| | |
|---|---|
| dark edges | after the engine has worked out the colours and strengths of the darkening towards the top and the bottom of the picture (+0x25F2A60), they are white and nought |
| vignette | The general corners change live. At startup, disabling either `vignette` or `dark_edges` also removes the aim and speed vignette unless `aim_vignette` or `LARP_AIM_VIGNETTE` explicitly overrides it. |
| edges and overlay by a part (`darkening_strength`) | the colours go so far towards white, and the strengths of the edges and of the overlay are multiplied; it has the say over their own two options |
| overlay | how much there is of the texture the composite lays over the picture (+0x1FB4190) is nought, and its program skips it |
| lens flare | every frame, where the engine goes through what changes its picture (+0x494DCB), it is handed its own set of numbers without flares |
| heat haze | the engine asks itself whether a frame has any (+0xAA1290): it has none, and the engine skips that part |
| blur of what is far away (`distance_blur`) | while the engine fills in the numbers of its programs for the air (called at +0xD3ADFB), the two rates at which the blur grows with the distance (+0x849B328, +0x849B324) are a part of its own; afterwards they are as before |
| depth of field | the object that has it knows a way to be off; it is that at the beginning of every frame |

## What is changed in the engine

`src/engine/`, apart from the functions that reached for the console. Each change compares the bytes it replaces.

| | |
|---|---|
| `threads` | eight recording threads instead of five |
| `tick_cscene_b` | On AVX2 and FMA CPUs, scene workers clear task flags with one mask when a reset spans both words and decode packed X and Y together. Both changes require matching retail code. `LARP_TICK_CSCENE_B=0` keeps both original routines. |
| `jobs` | workers look a moment longer for the next job before they sleep (below) |
| `crit_path_opt` | the lighting's recording job, cut in four, keeps no second contexts from the jobs that need one (`LARP_PC_CRIT_PATH`) |
| `tick_4da0` | On processors with AVX2, FMA and POPCNT, the direction weight scan reuses the input coordinates and counts negative weights by their sign bits. It checks the whole retail function and the constants it replaces. Set `LARP_TICK_4DA0=0` before launch to keep the original scan. |
| `tick_63cd0` | store a completed graph node directly in the worker's scratch space. `LARP_TICK_63CD0=0` restores the original jump and helper call. |
| `ranges`, `tables` | two races between recording threads that a PC's speed brings out |
| `joinwake`, `update_spin` | the update thread wakes workers before it waits for their jobs, and looks a moment longer before it sleeps (below) |
| `textures` | streaming of textures names files and levels instead of memory |
| `tick_96f50` | When a visibility worker updates an object, it asks the CPU to fetch the flags three records ahead in the same batch. Visibility tests, object writes and atomic updates keep their original order. Set `LARP_TICK_96F50=0` before launch to use the original loop. |
| `small` | the upscaler there is only on the console; a limit on how far the camera turns in a frame; how far reflected light reaches at the finest quality; the limit on how far apart the light's probes are, which the engine overwrote (after "ultra" every other quality was dark, dotted and slow); the dark edges when aiming |
| `tick_world` | Finish short runs of 32-byte records with the sort key held in registers. While combining child bounds, request the cache line for a box four places ahead. Set `LARP_TICK_WORLD=0` to leave both functions unchanged. |
| `budget` | room for the back buffers of this output |
| `rain_range` | the ground's fog jumped in the rain |
| `first_person`, `view_angle`, `crowds`, `effects` | what the player's settings ask for |
| `tick_2628` | Prefetch object data during visibility updates and use streaming records' state and reference counts to skip calls with known results. Set `LARP_TICK_2628=0` to keep both original loops. |
| `weather`, `rain` | only when asked for |
| `rt_gather` | the ray-traced scene's instances are gathered with a second thread's help (below) |

### Model detail distances

Set these Native environment variables before launch. They control when a visible object switches to a coarser mesh. The output height is the height of the game picture before any window scaling, independent of the internal DLSS, FSR or XeSS render size.

| Variable | Default | Override |
|---|---|---|
| `LARP_MODEL_DETAIL` | Output height divided by 1080, from 1× to 2×. Unknown or smaller outputs keep 1×. | `1` to `2`, including fractional values. `1`, `0` or `off` keeps the game's distances. |
| `LARP_NEAR_BUILDINGS` | 1×. Real buildings give way to their simpler stand-ins at the usual distance. | `1` to `3`. Larger values can increase memory use and rendering cost. `0` or `off` restores 1×. |
| `LARP_PEOPLE_DETAIL` | Follows the requested model factor. | `1` to `2` for bodies, faces and clothes. `game`, `off` or `0` keeps the game's distances. Crowd limits and simulation distances stay unchanged. |

At 2560×1440 the default model factor is about 1.33×, at 3840×1620 it is 1.5×, and at 3840×2160 it is 2×. Finer meshes can cost more triangles. The existing `draw_scale` and `lod_scale` still control overall draw distance.

The model and building factors are applied when a world starts. Disabling that hook with `LARP_DRAW_DISTANCE_AT_START=0` leaves both at the game's values. Model scaling also requires the tree and group distance hooks so that groups and their shadows agree with mesh selection. Pedestrian distances are applied separately when the game loads its data.

### The waits of the update thread

`engine/update_spin.rs`. A tick of the update is a list of systems, one after another, and several of them wait for a graph of jobs the workers run. The
wait is one function of the title's (`+0x5098940`, called at 15 places and jumped to from two). It reads how much of the graph is left (`+0x48`). If that
is anything, it sets the word's top bit and sleeps at the graph's event, and whoever does the last job sees the bit and signals the event. That costs the
same however little was left to do: about 5 microseconds until the update thread goes on, and 2 to 3 for the worker.

So the thread reads that word for up to 30 microseconds first (`LARP_UPDATE_SPIN_US`). If the graph is done meanwhile, nobody sleeps and nobody
signals. No other place of the title is changed for it: `joinwake.rs` has its hook at the start of the function already, wakes the workers there, and then
lets the thread look. We only read, and the title's function then runs as it is, as if the thread had come a little later.

A look for nothing takes a processor from others, so each place that waits is judged by itself. After eight looks for nothing in a row only one wait in
64 is looked at there, until one of those is short again. And with fewer than eight processors there is no look unless it is asked for.

It goes with `LARP_JOIN_WAKE`: a mod that has to do with the engine's code for its jobs turns both off, and `LARP_JOIN_WAKE=report` changes nothing
unless `LARP_UPDATE_SPIN_US` is set too. The wait for a single job (`+0x5df600`) and the workers' own sleep are not touched.

Measured on an i9-12900K with the title's own function, Windows' events and a busy PC (`--ignored what_a_look_is_worth`), half of the waits within:

| | Sleeps at once | Looks first |
|---|---:|---:|
| From the end of the last job until the thread goes on, job of 2 to 28 us | 5.0–6.5 us | 0.2 us |
| The same, job of 40 / 100 / 400 us | 5.9 / 7.1 / 10.5 us | 6.0 / 7.2 / 10.5 us |
| A graph of 13 jobs of 3 us on 13 workers, 8 to 24 processors | 19.6–34.6 us | 17.4–30.0 us |
| A graph of 100 jobs of 10 us, the same | 150–221 us | 147–221 us |
| 13 jobs of 3 us on 4 processors, nine tenths within | 31–56 us | 43–60 us |

**What it is worth in the game is not known yet**, for nobody has counted how many waits are that short. `LARP_UPDATE_WAITS=1` counts: every ten seconds
the log says how many waits a frame has, how long they are, how many were over in the look, and the same for each place. With `LARP_UPDATE_SPIN_US=0` the
lengths are those of the title's own waits, getting up included. It adds a hook at the end of the wait and a thread that writes, so leave it off otherwise.

### Retail 1.0.2.1 switches

These Native changes are enabled by default. Set a switch to `0` before launch to opt out. A mismatch at a required site leaves the original behavior in place. If a partial installation cannot be undone, startup stops.

| Variable | Behavior |
|---|---|
| `LARP_FADE_IN` | Fade in houses, walls and props that finish loading in sight. The engine adds 17 opacity units per frame for 15 frames. Intermediate levels keep their original behavior so coarse roads and walls can clear. Set to `0` or `off` to restore the original mask and five-frame step. |
| `LARP_LOD_GRADIENT` | Blend standalone meshes over 400 ms. The camera must move 3% inside the boundary to switch back to finer detail. Group bands cover 25% of the distance to each boundary, limited by the gap between levels and respecting wider authored fades. A rotating 16-step CPU mask slips one phase every 32 pictures to break repetition with DLSS jitter. Set to `0` or `off` to restore the original transitions. Tree quality and imposter distances remain independent. |
| `LARP_PC_VISIBLE_GUARD` | Keep concurrent writers within the 47,500 visible records and 5,500 batch entries. A batch uses the remaining space. Excess objects are skipped for this frame and logged at increasing intervals. In-flight reservations can leave a few slots unused near the limit. Draw distances and detail settings stay unchanged. |
| `LARP_PC_EARLY_HEAPS` | If a loading-screen allocation sees an uninitialized frame heap, wait up to ten seconds for its layout and retry from either end before the assertion lock. A full heap or timeout follows the original failure path. |
| `LARP_SHARED_PAGES` | When a resolution or DLSS change rebuilds render targets, index their 64 KiB pages to find overlaps. The engine still builds the same ordered barrier lists. Small lists and page IDs outside the index use exact comparisons. |
| `LARP_AUDIO_RING_8` | Give the frame audio client eight command slots. An allocation failure keeps the original two. |
| `LARP_DRAW_TEXTURE_DISTANCE` | Set to `0` or `off` to restore the previous Draw Distance and texture INI rules. |
| `LARP_TEXTURE_DISTANCE` | `auto` follows the upscaler. A number from `1` to `4` sets the multiplier. `game` means 1×. `0` or `off` restores the previous Sharper Textures scaling. |
| `LARP_TEXTURES_AT_SPEED` | `soft` or `1`, `fine` or `2`, or `game` for the original driving limit. `0` or `off` restores the previous Sharper Textures behavior. |
| `LARP_SOUND_FLAGS` | Read two flags of a sound's settings with an instruction every processor has. The original `insertq` (SSE4a) is only on AMD's processors; elsewhere these two places raised an exception for each entry of a sound, every time, as the loader cannot replace them while the game runs. |
| `LARP_PHONE_EXPOSURE` | Keep exposure adaptation running when the phone opens or closes. Other modifiers retain their reset. |
| `LARP_UPDATE_SPIN_US` | `30`. How many microseconds the update thread looks at a graph of jobs before it sleeps until it is done, up to 200. `0`: it sleeps at once, as the title has it, and so it does by itself where the frame's threads have fewer than eight processors. |
| `LARP_BUFFER_DEADLINE` | Count the save buffer allowance in unpaused milliseconds. The original 100 frames at 30 FPS allow about 3.33 seconds at any frame rate. |
| `LARP_TREE_CHANGE` | Keep the distant picture behind a tree that loads in view during its 12-frame transition. Standalone trees, walls, houses and props in model batches use their individual CPU fades. Trees with a radius over 8 m keep their mesh up to 40 m farther to close the gap before the picture appears. Set `0` or `off` to disable all three changes. The existing `LARP_TREE_FADE` and `LARP_TREE_FAR_FADE` controls remain independent. |
| `LARP_PC_CRIT_PATH` | With six to eight recording threads there are only five, four or three second contexts, for work the card does beside the drawing, and a job that needs one waits until one is free. Three of the four parts of the lighting's job took one each without using it, which kept the last part and job 14 waiting. Now a part takes one only where the whole job would. The order the card gets the lists in, who may go ahead of whom and the pages a job may take stay as they were. What it does shows in the log's `recording:` line, with and without: when `lighting` and `job 14` begin (`from`) and end the frame (`last done`). It has to go on saying `0 dispatches kept on graphics`; more would be work that moved off a compute queue. |
| `LARP_SLOW_FRAMES` | Go on when the engine has waited three frames or more for the same thing. Its own check stops at a breakpoint then (`+0x2279DAA`), which ends the game without a debugger, most often on a card short of memory. |
| `LARP_DRAW_SEARCH` | End the engine's search of the frame's instance map (`+0x50EB750`) at the first group with a place never used, as its other searches of that map do. An object that left the map is left out for the frame and does not keep a worker searching for ever. This takes the place of the full search `LARP_VIEW_FINISH_GUARD` made before each of the engine's own; `0`, or `LARP_VIEW_FINISH_GUARD=report`, brings that one back. |
| `LARP_TEMPORAL_MASK` | Focus mode marks the right places under the engine's own upscaler where that shows more pixels than are drawn: with `LARP_CONSOLE=series-s` and `LARP_UPSCALER=off`, with `LARP_PC_SCALE` below two thirds, and for outputs wider than 6144. The engine writes its mask into a pair of textures too small for it there and never fills the pair it reads; the function it has for that under FidelityFX (`+0x28F0D50`) is called in this place as well. Series X at its own two thirds, DLSS, FSR and XeSS are as before. |
| `LARP_BVH_LARGE_POOL` | Use the 1,024-entry moving-object pool on cards with at least 10 GiB of dedicated memory. Smaller cards and unknown capacities keep the original allocation. |
| `LARP_RT_FAR_OBJECTS` | Opt-in (`1`, off by default from 0.8.1). Cars and people enter ray-traced reflections farther away. Caps both visibility and scene insertion thresholds at 1 degree before engine scaling. The original visibility threshold is 1.5 degrees. Insertion uses 2 degrees at Low and 1.5 from Medium to Ultra. More distant objects can increase ray-tracing work. |
| `LARP_RT_FAR_SCAN` | With Far RT Reflections enabled, set `0` to restore the previous behavior that extends scene insertion alone. |
| `LARP_RT_TREE_DISTANCE` | On (`4`; `2`, `3`; `0`: the title's own). In the scene the rays are traced in, a tree keeps its mesh at least that many times the distance of its kind before its flat stand-in takes over, so reflected trees are trees and not blocks. The picture itself and all other objects stay as they are. |
| `LARP_TREE_FADE` | On (10 m). The dither crossfade between a tree's flat stand-in and its mesh runs over this many metres, not the title's 5. `0`, `5` or `off`: the title's own. `15`: 15 m. A number above 15 asks for a longer band, at most 100 m; only 10 and 15 m use the title's own constants, and longer bands have not been tried in the game. Other values count as unset. The distance at which the stand-in takes over stays as it is. |
| `LARP_RT_STEADY_OBJECTS` | Objects at the edge of the ray-traced reflections stay in them. The engine drops an object from the ray-traced scene in one frame when its angular size falls below a fixed number, so the sway of a standing player's camera could take a parked car off a wet road, or a post out of the reflection in a window, and bring it back every second or so. With this, a car or a person that is in stays until it is 15 percent below that number, and anything else until it is 8 percent below. Nothing comes in earlier than before. |
| `LARP_RT_ROOM` | More room for ray-tracing structures. At Low (what Series S has), a frame has room for as many corners of moving objects as at Medium: 3,145,728 instead of 1,048,576, for 40 MiB of the card's memory. Without it, cars can leave the ray-traced reflections while others are near the camera. The structures of a frame may take 500 MiB there instead of 250, the engine's own number for the larger console: what goes past it is thrown out and built anew in the next frame, in a crowd up to 256 a frame. That is a limit, not memory in use. Cards with less than 7 GiB keep 250. At Medium and High, cards with at least 9 GiB get the pool Ultra has. |
| `LARP_TITLE_CAP_EH` | Two parts from EngineHook. The pool of 48-byte records for draws' resources is laid out with 40,000 of them instead of 20,000, in a region one MiB longer; `LARP_RECORD_POOL` still says how many (20,000 to 40,000, `0`: the title's). The renderer makes that region longer for the materials' constants, and `engine/record_room.rs` leaves a region of that length alone, so until now the pool kept the title's 20,000. Draws past the last record go without their textures. And the list of a map object's instances goes to the card again when the title has moved, hidden or brought back one of them and a fire burns on it; it was copied once, as it was loaded. The start log says "record pool: laid out with 40000 records", then "record pool: keeping the title's capacity records=40000". |
| `LARP_MASKED_STORES` | Only on AMD processors from Zen to Zen 4 (families 17h and 19h), which need 12 cycles for each store of eight 32-bit values through a mask. Two loops that run in every frame store plainly there: the lists of batches the card culls (`+0x25d88cd`) and the first and last lamp of each slice of the depth (`+0x16c8961`). The values and their places are the same. Intel, Zen 5 and all others keep the game's code. Not timed on an AMD processor yet. `cargo test -p tequila-pc --lib what_the_loops_cost -- --ignored --nocapture` times both versions. |
| `LARP_TICK_4DCD` | Two loops of the engine's jobs, with the same results in fewer cycles. Triangles that hide things (`+0x4DE9760`): whether one shows its front is asked before the game's function for it is called, 13 to 23 percent less a triangle on made-up boxes. A filter of the sound mixer's (`+0x4DCD7D0`): 27 percent less a block. The mixer has a worker of its own that the update tick never waits for, so the filter saves processor time and does not shorten a frame. |
| `LARP_LOADING_FPS` | Limit loading and front-end screens to 60 FPS. Use 1 to 1000 to choose a limit or 0 to disable it. Gameplay, the pause menu, benchmarks and scripted runs retain their own pacing. |
| `LARP_WIDE_CLEAR` | A frame without projected decals does no work for them (`engine/wide_clear.rs`). Their 128-bit target is not cleared again while it still holds only zero, and it is not searched for tiles to blend: one dispatch over the whole picture, four of no groups, and six G-buffer targets that change their layout and back. The picture is the same to the bit. The log says how many frames had none. |
| `LARP_STALE_JOB_GUARD` | The engine's job worker leaves out a job whose object is gone (`engine/stale_job.rs`). It called a method through the first word of memory that had long been used for something else, which ended the game with `0xC0000005` at `+0x27EFBE`. An object counts as gone when that word does not point into the program's constant data, where all its tables of methods lie. The log counts them. |
| `LARP_WORLD_CLEAR` | The world is cleared, after a teleport or for a script, only when the people of the frame have been placed in it (`engine/world_clear.rs`). Both use one pool and could run at once on two threads. |
| `LARP_SCRIPT_RATE` | A script that asks for the frame rate is told 60 at most, and not a higher limit or the 1,000 the engine aims at without one (`engine/script_rate.rs`); scripts that make numbers of frames out of seconds waited many times too long. The frame rate itself does not change. |
| `LARP_SUN_SHADOW_CHEQUERED` | The other way round: `1` turns the change off. The sun's shadows are worked out for every pixel on beaches, coast roads and motorways too (`engine/sun_every_pixel.rs`). The engine does every second pixel there and leaves the rest to its own temporal anti-aliasing, which does not run beside DLSS. The mask costs as much there as it does everywhere else. |

### Gathering the ray-traced scene

In each frame with ray tracing one job (kind 78, `+0x93cd30`) goes through every entity of the scene for the rays (`+0x3261fd0`) and adds the instances: 6
to 8 ms of one processor in a city. `engine/rt_gather/` is that walk in two steps. A block of 64 records is looked at first, which only reads, and
then committed in the list's order on the job's own thread, through the engine's own functions. One thread of ours looks at blocks ahead. What it has not
finished when the job gets there the job looks at itself, so it never waits for a block. The instances, their order and their bits are the engine's,
but for one thing. Things of the same model with moving parts (gates, doors) are strands of one entity, and the engine keeps one bit (the sign of
`+0x360`) for all of them: posed, or as the model was made. Each strand writes it as it is added (`+0x4f13a50`), in an order that changes from frame to
frame, and the last one stands. An open gate with a shut one of its model down the road so threw a shut gate's shadow in about every second frame. Where
only some of an entity's strands have a pose (`+0x310` differs from `+0x338`), each is asked for itself here (`parts::poses`).

| `LARP_RT_GATHER` | |
|---|---|
| unset | With the second thread, where the game's threads have twelve processors or more. With fewer the engine's walk stays: on one thread this one is no faster. |
| `alone` | Without the second thread, to measure. |
| `0` | The engine's own walk, also for gates and doors. |

`LARP_RT_POSES=0` keeps this walk and asks the entity's one bit, as the engine does.

All of the engine's code that is written again is compared before the walk goes in (`REPLACED`). A change of somebody else's inside it would be lost, so the
engine's walk stays then, and the log names the place. One such change is known and followed: the load at `+0x32649b9`, by which trees keep their meshes
farther into reflections. The walk goes in at its entry, behind `pt_plants`, which has the only call of it.
`LARP_RT_COLLECTOR_PREFETCH` is a hint in the engine's loop and does nothing while this walk stands in for it. In the log's `recording:` line the job is
`job 78`.

## The trainer

`src/trainer/` is Darner's: what F1's Trainer tab does (`rows.rs` is what the menu shows and calls), by the engine's own script functions, called after its script update (`src/scripthook.rs`). Each function is checked by the hash its handler names before the start; one that does not match is never called, and without the player's all are off. `trainer.ini` beside `settings.ini` keeps the switches, the keys and "Don't tempt me". Time, weather, wind, rain, waves and the sea's level are among its rows. Bound keys and noclip's steering are taken out of the frame's input before the game sees it (`tequila-input`'s `flight.rs`).

## The census

`LARP_PC_CENSUS=<file>` (`system/census.rs`) counts every call through every import slot and every request for a service, with who asked, a line
each ten seconds. Of a tour through the city (seven minutes):

| | |
|---|---|
| Places called at all | 659 |
| Services called | 65 of 161, and 40 of those only by the online service's library |
| Decoder and reverb commands | 8,600 and 467 a second |
| Pages mapped | 53,276, all at the start |
| Files opened / read | 81 / 107,368 at the start, 4 reads a second later |
| Clock asked | 593,000 times a second |

## The services

The game reaches the console's services through 161 small functions of its own. Each asked a helper for an object by two identifiers and
called one of its methods. Eighty-odd are replaced at their first instruction by ours (`system/services.rs` has the table: where, how each
begins, what stands in its place). So no object of the console's exists any more, and no library is looked for.

The helper itself is replaced by one that finds nothing. A function that is not in the table then answers "not implemented" (or no, or nothing),
which the game handles everywhere, and the log says once who asked:

    the game asks for a service there is none of: +55dce7c, asked at +5a75f9e

One object it does find: the one for screenshots, which Photo Mode asks for (`player/photos.rs`). Its pictures go to the game's folder in `Pictures`.

**The online service's library is part of the exe** (+0x55EA000 to +0x5640000, with its own HTTP client). It is begun by one call (+0x55EA1B0), whose
answer the game does not look at. That call does nothing here. Everything else in the library checks whether it was begun and says that it was not;
the game takes that as "no service". With it go the calls that made up more than half of the services' traffic.

### Tasks

`system/tasks.rs`. The game has queues of callbacks with two ports, one for work and one for telling that it is done. A port's callbacks run when
asked for, on the Windows pool, on the pool one after another, or at once.

For work it does not wait for the game hands in a block of 0x38 bytes: queue, context, callback, and room for us, where the answer and the size
of the outcome stand. **The game frees the block in the callback, or as soon as it reads an answer other than "pending".** Hence:

- what is needed of the block later is copied when the work begins;
- the answer is written last, and whoever waits is woken by the address alone (`WaitOnAddress`);
- work that is called off before it began never looks at the block again.

A callback handed in is always run, also by a queue that has ended: a block is only freed by its own.

### The player

`system/user.rs`. One, signed in from the start, grown up, allowed everything a player may do; no token, because there is no service that
would want one. **Their number must stay 0009000000000001: the saves are filed under it.**

### Saves

`system/saves.rs`. The files are those the saves always had, so either way of starting reads the other's:

    <data>/7952987A/saves/0009000000000001/<configuration>/<slot>~<hash of its name>/v<n>/
        manifest   the slot's name, the name to show, the parts' names, each behind its length
        blobs      how many parts
        0, 1, …    the parts, by name

- A change is written into `v<n+1>.new`, flushed, and renamed: a version is there whole or not at all. What the change leaves alone is linked.
- Reading takes the newest version that is whole and removes nothing. If there are versions and none is whole, that is an error, not an empty slot. The
  next save into it puts them out of the way (`v<n>.broken`, or `v<n>.broken-2` and so on where that is taken; nobody deletes them, and no
  version of the game looks at them) and begins anew. A save that is refused (too large, no room) leaves them where they are.
- Once the new version is in its place and has been looked at, the ones before it go, but for two: the last one, and the one there was when the game
  started. If a whole evening's saves turn out to be of no use, those of the evening before are still there.
- **What somebody else has open** just then is waited for, up to five seconds for one thing the game asks (`system/patience.rs`): a virus scanner or a
  backup looks into every file that is a moment old, and Windows renames no folder as long as anybody has a file of it open.
- **A slot Windows keeps from being read**, all of it or a part, is an error at first and not an empty slot, or the next automatic save would go over it.
  But the game asks for the list of slots before all it does with saves, and reads a part of each; so only the first time: from then on the slot is left
  out until all of it can be read, the others can be played, and nothing is written to one whose names cannot be read.
- A file that leads elsewhere is no save's. One that OneDrive looks after is marked as well, but it is itself.
- Everybody who touches the saves waits for those who asked before, updates under way included.
- 256 MiB in all, 16 MiB in one update.
- When the game ends, updates handed in have eight seconds to get to disk. (It takes some hundredths of a second.)
- **A mod may ask to hear of the story's saves** (`system/story_events.rs`; the program's `tequila_story_subscribe_v1(listener, mode)`, 1 to register, 0 to
  stop): `listener(what, slot, version, hash, hash)`, `what` 1 for a load the game has, 2 for a save that is on disk as a whole. The hash is the first 16
  bytes of the BLAKE3 of `Save Game Data`, in slots `SARC0000` to `SARC9999`; what is shorter than 64 KiB is no story. Who registers late hears of the last
  load at once. One mod at a time, one call after the other. A thread of its own calls it, so no save and no load waits for the mod; only at the end of the
  game it has half a second to hear of the last save. Without a mod none of this happens.

### The game and its machine

`system/title.rs`. The game's number; the names of the machine (the game picks its settings by them); the screen's high range; the folder for other
files, a real path; no network; the game as a package that is there whole; the add-ons the player says they own (`LARP_OWNED`), and no
others.

## Memory

`system/memory.rs`, `system/pieces.rs`, `system/streamed.rs`, `system/imports.rs`. The console gives a program pages of four kinds and lets it say which of them show the
same memory. Here all of it is ordinary memory from Windows, and the renderer lays the card's view over it where a draw needs one
(PC_RENDER.md, "Space").

| What | On the console | Here |
|---|---|---|
| The engine's own heaps | one range each | the same, each one piece for the card |
| The heap both processors use | one range, mapped piece by piece | a range of our own, given a piece of 16 MiB wherever the engine's allocator hands something out for the first time |
| The engine's pools of objects | the smaller console: 220 MiB of pages shared by all, put behind whatever part is in use | each has memory of its own, with either console's settings (as on the larger one), and the heaps they are in are as large as there |
| Render targets | aliased pages | the engine's pool with a table of our own; the pictures themselves are the renderer's |
| The frames' data | written combined | the first 120 MiB on the card, the rest ordinary memory with a copy (PC_RENDER.md) |
| Streamed resources | a pool of 64 KiB pages, mapped twice | `streamed.rs` |
| `XMemAlloc` and its like | the console's library | the engine's own heap; what it wants below that, whole pages of 64 KiB, are pieces |

**Memory the card is shown where it lies.** The card writes results the processor reads, and reads what the processor writes with no window around it, in
the middle of the engine's heaps. The renderer opens that memory for it (`Space::show`). Windows can open memory by its address: then it reads the first
byte of every page and writes it back. That is not one step, and what another thread wrote to that byte in between is lost: with twelve threads counting
in the first words of 4096 pages, about 140 of the counts for each time. The engine's heap for small blocks has its books there, one word at every 16 KiB with
the first free block and how many there are. When it lost a step of them, two threads got the same block, and the game crashed some milliseconds later, wherever that
hurt first; that was one start in ten, or in three on a bad day. The other way is by the handle of a section, whose bytes nobody touches; but Windows
(11, build 26300) keeps such a section for good, whatever is closed, even when the process is gone. Every start of the game cost the PC 2 GB until its own next
start: after some 40 of them nothing was left to promise to anybody. (`nothing_stays_behind_when_the_program_ends` sees to that: it starts itself and looks.)

So a piece is opened by its address *when it is new* (`system/pieces.rs`): nobody has it yet, there is nothing in it to lose. It is let go again at once
(`Evict`), and comes into the card's reach as a whole when somebody first wants to see it there (`MakeResident`, which touches nothing). Bytes of two
pieces cannot be opened as one. So no block of the shared heap may cross from one into the next: the engine's allocator can see to that, it does it for
pages of the card's elsewhere.
Memory that came from somewhere else is still opened by its address, no more of it than somebody asks for; the log counts those, and there are none.

**The pool of what is streamed** is 6.09 GiB by the engine's will, as on the console. On a card with 14 GiB or more it begins with 8 GiB, from 19.5 GiB on
with 12, so that a way back does not read the same textures again; while a new scene is refused memory it grows by 32 MiB a frame as long as the card and the
PC have room, and it shrinks again when it is quiet or the card is full (`pool_size.rs`, from Tequila's `pager.rs`, with its switches
`LARP_STREAM_POOL_12G=0`, `LARP_STREAM_POOL_16G_CAP=0` and `LARP_STREAM_BUDGET_MB`). The engine counts the free pages in 16 bits with a sign, so its job for
textures is told of 2 GiB at the most. The log says "streamed memory: a pool of ... MiB in the place of the engine's".

**Streamed resources.** The engine asks for a resource's chunks all at once and gives them back when it likes, in pieces if it likes: a chunk
of 64 KiB may come back as 13 parts of 4 KiB and later 3 more. So the pool counts parts, not chunks. What is under 61,442 bytes shares a page with others
of its side (processor or card), everything else gets pages of its own in blocks of a power of two. 256 MiB of what came back stays filled with
what was in it, for it is often asked for again.

- The renderer hears of memory that goes back **before** anybody else can get it (`render::memory_goes`).
- A place a read is still going to rests until the read has landed (`reads::into`).
- When nothing is left the engine asks again next frame. After 16 refusals in a row we wait up to a millisecond for something to come back.

**Packed ray-tracing structures.** On Windows, `engine/packed_bvh.rs` trims the console data when the BVH store finishes placing a resource.
The original readers still see the two offsets and header word at their original addresses. Both graphics and compute build the PC structures
from geometry in `render/structures.rs`. The moving-object pool and its quality settings are independent.

The two stores that place a BVH root at `+0x4b2160` must supply one objects chunk and one dedicated GPU chunk in whole 64 KiB units.
The separate dictionary layout, shared chunks and invalid size tables stay untouched.
Of the unused 4 KiB pages, up to 256 KiB per resource is discarded immediately. Windows can reclaim the rest
without writing it to the page file (`MEM_RESET`). The log counts successful immediate discards cumulatively, including reuse of the same pages.
This reduces resident RAM. Archive reads, the stream pool's commit and budget, and card allocations are unchanged. Wine keeps the original
path. Set `LARP_PACKED_BVH=0` or `off` before startup to disable the change.
The streaming manager normally breaks a map into one pool request per chunk. For two to four direct chunks, `engine/streamed_geom_eh.rs` sends
one list through the engine's pager, saving repeated trips through the pool lock. Returns still run last chunk first. The pager counts every
chunk and the renderer still hears about each range before reuse. A small slab entry (2 KiB or less), a partial return, a queue change or a
flush boundary keeps the original calls. An allocation too close to the budget or refused as a list also takes the original path.
Set `LARP_STREAMED_GEOM_EH=0` or `off` before startup to leave both calls unchanged.

Vertex, index and meshlet records keep their CPU addresses. Native reads those bytes directly and uploads them to the card. EngineHook's
geometry readers need a separate readback path because its GPU chunks can have tokens in place of those addresses.

**Our own allocator** is mimalloc, as in the classic version. Where the account may lock memory ("Lock pages in memory" in Windows' security policy, which
nobody has by himself) it begins with 128 MiB in pages of 2 MiB; the log says so then. `LARP_LARGE_PAGES=0` leaves it at the usual pages.

How much the engine aims for (its *budget*) is the console's. A card with less than 10 GiB (about 4000 MiB with 8 GiB; `small_card`, Tequila's rule), NVIDIA's
cards under Wine (3000 MiB), or a figure of the player's lower it by the same ratio for every category.

## Memory goes back

`system/trim.rs`, from Darner's RAM trim. When the PC has less than a tenth of its memory free (3 to 8 GB), what the graphics driver has mapped of its
files with programs leaves the game's working set, 4 MiB at a time. `LARP_RAM_TRIM`: `driver-cache` (this), `soft` (other files that are only read as
well, and also when the game has two fifths of the PC's memory, 6 to 20 GB), `whole` (everything at once, at most every 30 s), `off`. Nothing goes while a
pipeline is wanted or the driver's threads work, nor for 60 s after that (10 s for other files when memory is short). The log says "memory went back".
Where less than 2 GiB are free, the renderer asks for it (`trim::pressed`): then two seconds of quiet are enough, and other files that are only read go too.
It looks at every address a file may be mapped at. (It began at 1 TiB, and the driver's files can lie below that: then nothing went back.)

`LARP_AUDIO_HEAP_LOCK=1` (or Tequila's `LARP_AUDIO_LOCK=1`) holds the block with the sounds' waves in memory (`tequila-sound/src/memory.rs`).

## Files

`system/files.rs`, `reads.rs`, `streams.rs`, `store.rs`, `shield.rs`, `ahead.rs`, `quiet.rs`, `warm.rs`. The console had a chip that read, unpacked and put in place, and a service to give it orders.
The engine has one object for that (its "device" for the game's files) and calls it through its functions only. Those functions are ours, so the service is
never asked for.

- **Paths** all go through one function of the engine's. The game knows two drives: `g:` is its folder, `t:` the folder for what it needs for a while.
- **Files** stay open once opened. They are opened for overlapped reads, so any number of threads read one at once, each at its own place.
- **A packed file** (`RDS5`) is a table and blocks. A word of the table says where a block lies, how it is packed, and which bytes of the
  whole it has: not at all, as zlib, or as a texture packed the console's own way, by format. A packed block can only be had whole, and
  the engine never asks for less.
- **Streams**: the engine puts reads into one, hands them in, and asks now and then whether they are done. Handing in is one list appended to another.
- **Threads**: a quarter of the processor's, 2 to 6. A read has one of three degrees of urgency; the more urgent pays less of what it costs
  (1 : 4 : 16), and whoever has paid least is next. So music does not wait for scenery, and scenery is never forgotten. Among the urgent ones those a
  frame already waits for go first (`LARP_DSTORAGE_BARRIER_PRIO=0`: in the order they were asked for).
- **Rank**: the first threads that read for a waiting frame stand above the engine's own for as long as a read takes, up to a share of the time
  (`shield.rs`; `LARP_DSTORAGE_SHIELD=0`: only for what is late). With `LARP_DSTORAGE_LOW_IO_PRIO=1` what is read ahead, and is no texture, goes behind
  other programs' reads (`quiet.rs`); off, for lights of far buildings came late with it.
- **Ahead**: while one read goes on Windows is told of the one behind it, up to 1 MiB of it (`ahead.rs`; `LARP_DSTORAGE_PREFETCH=0`).
- **Kept in memory**: what was packed with zlib and is no texture, once unpacked: 768 MiB on a PC with 48 GiB or more, 256 with 24, 192 with 15, else none
  (`warm.rs`; `LARP_INFLATE_CACHE_MB`, up to 2048, 0 is none). It goes when memory is short.
- **When there is no room** in memory for what a read unpacks, what waits for the store and what was kept goes, and the read is tried again.
- **Other files** the engine opens itself. Those it only reads go through Windows' cache here, although it asks for the contrary, so that a second start
  does not read them from the drive again (`opens.rs`; `LARP_FILES_BUFFERED=0`).
- **What fails** because the file cannot be read just then (a drive wakes up, a cable was touched, Windows has no memory for the read) is tried again
  for two seconds, and for ten if the drive has gone. A handle to a drive that went stays dead though the drive is back, so the file is opened anew
  meanwhile, if it is still the same one. Bytes that make no sense are read once more. Then it is said with file and place, and its bytes are
  nought. Whoever waits goes on.
- **A read into a texture** goes to the renderer's memory for it (`render::landing`), which hears when it is there (`render::landed`).

### Textures kept unpacked

Unpacking a texture takes longer than reading it. `<cache>/dstorage/data.bin` and `index.bin` keep them as they are once unpacked, by file (name, size,
time), place and format; both files begin with a sum over the unpacking code, and another sum empties them. The layout is that of the versions
before, so their folders are still good. Data goes first and the entry behind it, each with a sum: a run that ends in the middle costs at most what it
was writing. At most 256 GB, as in the classic version (`LARP_DSTORAGE_CACHE_GB`; 0 = none), and 40 GiB of the disk stay free (`LARP_KEEP_MIN_FREE_MB`,
2048 or more; the classic version leaves 4). With less than that free it does not grow, nor does it shrink; one of under 1 GiB takes nothing new then. When it
is full, or the disk is, the stretch of 256 MiB that nobody has read from for longest is written over; with
32 GB or less, or on a PC with 24 GiB of memory or less, a large texture is then only kept if a run unpacks it twice (`LARP_DSTORAGE_TWO_HIT`).

## The window

`system/window.rs`. The engine makes one window and asks for its messages once a frame, on the same thread. The window is made here: over the whole
screen it is on, or an ordinary one with an edge; Alt+Enter changes that, and it follows to another screen, or to another size of its own, also if that
changed while it was minimised. A wish to close it ends the game. Keys and the mouse go to the input side first.

Another thread of the engine's ends the game when the first one has not come by for half a minute. Windows holds that thread for as long as a menu of the
window is open or somebody holds its title or an edge. So none of the ways to such a menu opens one, and while the window is moved a timer says for the
thread that it goes on.

Pictures of another shape than the screen's keep it: the window lies in the middle of the screen, a black one of ours behind it covers the rest, and both
stand above the taskbar while the game is in front (`system/bars.rs`; `LARP_BORDERLESS_STRETCH=1` fills the screen instead).

Its title bar is as dark as Windows' own, or as `dark_title` says; the screen stays on while the game runs unless `keep_awake` is off (`system/comfort.rs`).
Its icon is made from the pictures in the game's folder (`system/icon.rs`).

Before the game's window there may be a small one, while graphics programs are compiled (PC_RENDER.md, "Pipelines before play"). It stays until the game's
is in front.

## The player's things

`src/player/`, for the menu's rows. **Profiles**: `profiles.txt` in the player's folder lists them; the first has its saves where they always were, each
other one in `profiles/<id>`. `LARP_PROFILE` names the one that plays. Settings are everybody's. **Saves to share**: a zip in `Saves` beside the game's
program, or one put there; it waits in `import-pending` and is put in place at the next start, before the game asks for saves. What it replaces is zipped
first, nothing that is there is written over, and if a step fails everything is as it was. The game's own settings are in no such zip. **Logs**: the
logs, `settings.ini`, `crashes.log` and `bindings.ini` in a new zip in Darner's `logs`, without the player's name in paths.

What would replace or delete something says so and does nothing until it is called again with a yes.

## The end

`system/ending.rs`. However the game ends, three things happen in this order: the engine is told that it is put aside (it has a routine for that,
which gets a second), saves on their way go to disk (eight seconds at the most), gamepads stop shaking. Then the process goes at once, with all threads as they
are. Nothing is taken down, for everything runs until the last moment. A game that begins anew starts the same program with the new arguments.
The player can have it begin again as it is, or with another profile (`system::again`).

If the card stops answering, what is known of it is written down and the game ends (`render/crash.rs`). The game's own reporter of crashes would send
them away; it is kept and never called.

A crash is written down first; then the same is done as far as it goes, by a thread of its own that is waited for four seconds: whoever crashed may hold
what the others need. When the game has made no progress for half a minute, a thread of the engine's ends it by a crash on purpose (it writes to address
nought at `+0x23CF683`, `+0x2215C35` or `+0x2215DA9`, or at `+0x258B000`, `+0x29E0880`, `+0x390E0C0` or `+0x402AC70` where a part of the engine that takes
long has put its own routine in place of the first). Of such a crash the log says where every thread is (`larp_loader::dump_stacks`).

`engine/title_code.rs` and the nine files that use it put guards into the title's code where it was seen to end: a pool of events two threads read at once,
a vehicle's distances with no model behind them, an interior without bounds, entities and lists that went meanwhile, and the like; each file says which.
Each compares the code it was written for first and is left out where it differs; the log says so of every one. `LARP_PC_GAME_GUARDS=0`: none of them.

`engine/job_room.rs` gives the engine four times the places for its jobs, and for what is waited for: with 448 of 448 jobs written down it stopped itself
at `+0x54A19` while much was loaded at once. The log says how many are in use. `LARP_JOB_ROOM=0`: the engine's own numbers.

## Threads

`system/threads.rs`. The engine lays its threads out for fourteen processors of the console. Here Windows says where they run; only their importance is
passed on, a little lower where there are few processors. What the engine's arithmetic counts on is kept on every thread: numbers next to nothing are
nothing. The process asks for waits as short as a millisecond, for its own pixels, and for full speed behind other windows. With `record_side` the
engine's threads that record and send the drawing are as important as those of its jobs.

`engine/job_wake.rs` helps with short handoffs after a worker has cleared its awake flag and retried its local queue.
With at least 16 processors available to frame threads, pool 0 can watch that flag before entering the normal address wait.
The producer can claim the worker while it is still running and skip the Windows wake. The first empty retry in each
world frame and retries more than 200 µs apart get no extra polling. Each later look lasts at most the previous interval,
within a shared time budget for that worker in that frame. Workers 0 through 7 get 200, 200, 100, 100, 50, 30, 20 and
10 µs respectively. The clock is sampled every 16 pauses. Ready work in the linked pool goes straight to the usual recheck.

Set `LARP_JOB_WAKE=0` or `off` to restore the original retry and keep Native's normal queue polling and futex.
The extra look also stays off for kernel events (`LARP_JOB_FUTEX=0`), shared efficiency cores, explicit
`LARP_PC_JOB_LOOK` or `LARP_PC_JOB_ADAPTIVE` settings, `LARP_PC_JOB_OPT=0`, `LARP_PC_FUTEX_OPT=0` and
`LARP_SYSDEP_LINKED_RECHECK=0`.

`system/naps.rs`. The engine's sleeps and waits of one or two milliseconds go by a timer of each thread's own (`LARP_SHORT_SLEEP_HIRES=0`: by Windows'),
so do the mixer's of up to ten (`LARP_AUDIO_PACER_HIRES=0`). While a save loads, the main thread's sleeps between two looks are set to 800 microseconds
(`LARP_LOAD_POLL_US`), and at the hand-over of each tick of the loading screen the main thread and the render thread wake each other
(`LARP_LOAD_HAND_OVER=0`: they do not). The places in the engine's code are the ones of Tequila's `waits.rs`.

### The update tick

A frame's world is made by one thread, the title's update thread, in one function (`+0x812620`). After the settings and the pads it goes through a list of
32 systems (`+0x54267a0`), one after another; the title registers them at `+0x589f120` (ten) and `+0x589f200` (22), each with the hash of a name. Then
it hands the frame to the render thread (`+0x23cf6a0`), and waits there if that one is still busy.

Many of the systems do little themselves: they wait for jobs the workers run. Such a wait (`+0x5098940` for a graph of jobs, `+0x5df600` for one job) is a
plain wait at an event. The update thread takes none of the jobs meanwhile, so the tick is as long as what the workers need, one graph behind the other:

| System | Waits in |
|---|---|
| 1.7 `Network` | `+0x1da200` |
| 2.2 | `+0x6c3960`, one job |
| 2.3, the world | `+0x67b770`, then a second graph in `+0x67b790` |
| 2.4 | `+0x539a00` |
| 2.11 `CTheScripts` | `+0x29e0b10`, right after `+0x29e0890` has begun it |
| 2.12 | `+0x5df580`, one job |
| 2.13 | `+0xa057f0`, if the job of before still runs |
| 2.15 | `+0x674b20` |
| 2.16 | `+0x470a40` |
| 2.19 | `+0xa2d5b0` |
| behind the systems | `+0x7b5a90`, `+0x6c5390` |

No wait of these is a spin. The title's `pause` loops on the way (`+0x644920`, `+0xcdd0f0`, `+0x29e0b10`) give up after a fixed number of tries. The one
`Sleep` in the hand-over (`+0x23cf729`) is the loading screens'.

`LARP_UPDATE_PROFILE=<file>` tells where the time of the tick goes (`engine/update_profile.rs`). A thread of ours looks at the update thread's stack every
1000 microseconds (`LARP_UPDATE_SAMPLE_US`, 250 to 50000; Windows ends no wait much sooner than after 500). Where that thread waits inside its tick, the
look goes to the jobs the workers have at that moment, in equal parts: so the times add up to the whole tick, and a job everybody waits for is at the top.
The file has

* how long a tick is, how much of it is for the render thread, and how much is work of the thread's own, waits with jobs running, and waits with none;
* the 30 functions with the most time of their own, and the address with the most of it; the 30 with the most together with what they call;
* the 30 that take the most more in the slowest quarter of the ticks than in the fastest (each tick is compared with the 128 before it);
* who calls whom, from 1 % on.

Addresses are offsets in `game_scarlett_master.exe`, in our library, or in another module. It is written anew every 5 seconds from the first frame of the
world on, and not when the game ends: that comes without a word in a crash or a benchmark. So the last 5 seconds can be missing. The equal parts are a
rule and no proof: that a job ran while the thread waited does not say that the wait was for that job.

A look stops the thread for as long as its stack is read (the file says how long that took), and then each worker that has something to do: do not
measure frame rates with it. Without the variable there is nothing of it but the question whether it is set, once, before the title runs.

## The network

`system/network.rs`. None. What the game would send are reports about crashes and about how it is played. Sockets, connections and requests answer with an
error; names are answered only as far as this computer knows them by itself.

### Playing together

`online/mod.rs`, `online/menu.rs`, `scripthook.rs`. The one thing of ours that goes out: Darner's multiplayer (`crates/darner-coop`, `darner-mp`,
`darner-mp-relay` of the repository this workspace lies in: Menyoo DX12 v4.3.2's engine by joeplenty, MIT). Its sockets are its own, not the game's.

- Off until the player hosts, joins or asks for something on the Online tab: before that there is no socket and no thread, and nothing of the game is
  touched but one hook on the script update (`+0x4f677a0`), after which a flag is looked at.
- From then on the engine takes its step right after the script update, by its own table of addresses (`rvas-1.0.2.1.json`). The game runs that
  update on whichever of its worker threads takes it, several a frame: a thread that finds another in the step skips its turn. In a session it puts hooks of its own on functions of the game, comparing the bytes first: 26 places, none of them one this
  port changes, and their bytes are those of this build's file (compared 2026-12-23).
- Its files are in `online\` beside `settings.ini` (`menyooConfig.ini`), the same as Darner's.
- `online::menu` has the rows of F1's Online tab with Darner's names: `rows`, `label`, `value`, `switch`, `about`, `run`, `field`, `commit`, `page`,
  `parent`; each takes `online::settings()`. The words are Darner's own (`larp_core::i18n`, twelve languages).
- In the log: "script update: hooked" at the start, "online: Menyoo DX12's multiplayer attached" with the first session.

## Layouts of textures

`system/layouts.rs`. The textures in the game's files, and those its processor writes, lie in the order they were made in. The engine asks a library
for that order: which one, how large, where each level begins. That is arithmetic about the game's data (`larp_formats::texture`), answered in the form
the engine reads. The card's own textures have nothing to do with it.

It goes both ways: the game lays rows into a texture (`laid_out`), and takes a level out of one (`taken_out`). It does that when the card has worked out
where the water of a river goes, for whatever swims in it: 64 by 64 texels at a time. (Until 12-23 it was told that there was no such function, and what
swims in a river heard of no current.) The four questions it was never seen to ask have no answer yet; the log says which one if it does.

## Cached light-map depth copies

`engine/depth_copy.rs` watches the direct and queued copies on build 1.0.2.1 at `+0x1065252` and `+0x3281907`.
The game's code still sets the views and finishes the segment. At the graphics dispatch (`+0x3281BBF` or
`+0x56BB5`), only the matching context on the recording thread can consume the request. The queued path
also checks the graphics method on the interface. Set `LARP_DEPTH_COPY=0` or `off` before startup to leave all four calls alone.

For two distinct D16 maps of the same size, with one level, one sample and full coverage of every slice,
Native sends one whole-resource copy through `render/transfer.rs`. Both textures visit COMMON. Matching pending
transfers to and from the writable depth twin cancel in `render/layouts.rs`. If a twin is already in use, the
tracker preserves its data and restores the requested layout. Twin allocation and retirement stay with `render/textures.rs`.
Partial masks, larger destinations, pending pass callbacks and unrecognized views keep the game's shader.

## Films

`system/movies.rs`. A library that comes with the game plays them. It is the processor's code alone. It is mapped beside the program and gets what it
asks for from Windows, its memory from the engine's heap, and its threads from us.

`skip_intro` has the first film of a run, the one before the menu, end as it begins, and with `all` the menu's moving pictures too
(`system/skip.rs`); `skip_start` presses A until the world is there. No other film is left out: the televisions of a saved game open theirs before the
world is drawn, and the beginning of a new game does. Up to 0.7.2 those that play once were left out as well, and since the engine shows a film's
pictures whether the library unpacked anything into them or not, they were green: the engine makes them of noughts, and nought for the colours is no
gray but as far from it as it goes. `LARP_PC_SKIP_FIRST_FILM=0` has it so again.

As the library is told of a film's pictures they are made black (`LARP_FILM_BLACK=0`: they are not), so that one that cannot be unpacked is dark.
The classic version does the same (`crates/larp-hle/src/modules/bink.rs`). It leaves out the film before the menu by the game's own
`-skipToIIS`, which touches no other.

## Input

`crates/tequila-input`. Ten functions of the engine's, one level above the console's library, are ours: they give it one pad, which all pads, keys and
the mouse are together, and the keyboard, all read once as a frame begins. Pads come through XInput, Sony's directly (triggers, light bar, touch pad,
feel). A report to one of those that did not go out is sent again: it may be the one that stops the motors. Keys and mouse follow `bindings.ini`; where
the game can take them as they are (the camera, menus, the map, driving), it gets them so.

What the player wrote into `bindings.ini` is theirs. A line that is not understood is left out by itself, and the panel (F1) says which. A file that
cannot be read is played without, never written to, and counts as soon as it can be. Another text takes its place only as a whole and once it is on
disk. "All as it was in the beginning" keeps what was there as `bindings.ini.old`.

## Sound

`crates/tequila-sound`. The engine mixes on the processor and plays through Windows by itself. Three things it had left to hardware are ours, on three
threads at the mixer's importance: its waves (XMA2), its streams (Opus), its reverb. The mixer never waits for a decoder; when a voice is about to fall
silent it decodes a frame itself. Every ten seconds the log says how many voices began, and how often something was late.
The mixer's own thread is put under Windows' "Pro Audio" (`scheduling.rs`; `LARP_AUDIO_MMCSS=0` leaves it out).
Waves are decoded some 40 to 85 ms ahead, and the engine has 80 ms more behind that; `LARP_AUDIO_BUFFER_MS=<up to 500>` makes the first part longer. The three
threads' priority: `LARP_AUDIO_PRIORITY=0` leaves it at the usual one, `LARP_XMA_PRIORITY=highest`, `above_normal` or `normal` sets it.
`LARP_AUDIO_CORES`: they run where the renderer's threads do (`fast`), on one processor of each core there (`primary`), or anywhere (`all`).

The engine plays on the output Windows names, if that has spatial sound (`endpoint.rs`). If it has none, or another program has it for itself, the others
are tried, each also in plain stereo. The engine looks again only when Windows reports another output, so somebody here tells it to, every two seconds
while there is no sound at all, and when the right output can be had again.

The player may choose (launcher: Settings > Sound; the menu's Sound rows; `settings.ini`; after COROQ 1.5.1). With everything at its default nothing
stands between the engine and Windows, and no thread of ours stays for it.

| Key | Variable | Default | What it does |
| --- | --- | --- | --- |
| `audio_device` (and `audio_device_name`) | `LARP_AUDIO_DEVICE=<Windows' name for it>` | Windows' own | The output, at once. While it is gone the usual way above is gone, and the sound comes back to it by itself (`endpoint.rs`). |
| `audio_volume` | `LARP_AUDIO_VOLUME=<0 to 100>` | 100% | The volume of the game's streams, at once (`level.rs`). It ends with them: nothing stays behind in Windows' mixer. |
| `audio_mute_background` | `LARP_AUDIO_MUTE_BACKGROUND=1` | off | Silent while another program's window is in front. |
| `audio_speakers` | `LARP_AUDIO_SPEAKERS=stereo`, `5.1` or `7.1` | auto | How many channels the output is said to have (`proxy.rs`). |
| `audio_latency` | `LARP_AUDIO_LATENCY=low` or `safe` | auto | 2 frames of 512 samples decoded ahead, or 4 more than usual (43 ms). |
| `audio_cores` | `LARP_AUDIO_CORES` | fast | As above, from the next start on. |
| `audio_realtime` | `LARP_AUDIO_REALTIME=1` | off | The decoding threads are under "Pro Audio" too, a step below the mixer, from the next start on. |

The engine used to begin its output anew when any device went away, and when any became the usual one, microphones too. It now hears only of what concerns
the output it plays on (`endpoint.rs`), for some receivers and soundbars stay silent after a new beginning. `LARP_AUDIO_RESTART_ANY=1`: of everything, as before.

A 5.1 output whose surround loudspeakers are behind the listener gets the sound of the sides there (`LARP_AUDIO_51_REMAP=0`: not), and the four channels
of a DualSense are taken for headphones, as two of them shake it. `LARP_AUDIO_PROXY=0` leaves every output as it is: then there is no choice of loudspeakers, volume
or muting.

## What nobody has

`system/absent.rs`. A few functions the program names and never needs, or only for tools and reports: the console's library for requests over the
network, AMD's for its upscaler on the console, the console's memory by its pages. Each has a stand-in that answers with an error, and the log says
once which was called:

    the game calls <name>, which there is none of

## Memory written after it was given back

`LARP_PC_HEAP_CHECK=1` (`system/heap_check.rs`) sets a trap for a mistake that shows only much later, elsewhere: blocks the game gives back to its main
heap are filled with a pattern and kept for a while. One that is not as it was filled when its time is over was written to by somebody who had no
business there any more; the log says what was written, when, and who had given the block back. It costs some speed.

`LARP_PC_HEAP_CHECK=2` (`system/heap_watch.rs`) is the other trap, one that changes nothing of what the game does: it writes down who took each small
block of the heaps and who gave it back, and looks at a block whenever it changes hands. A free block's first word says where the next free one is; a
single write into a block that was given back therefore breaks the list, and what crashes is whoever comes two blocks later. The watch tells a block
that was written to after it had been given back, one that is given back twice and one that is handed out twice, each with everybody who had to do with
it (`+…` in the game, `ours+…` in our library) and with the block before it. (It found what "Memory the card is shown where it lies" tells: a block that two
threads had though nobody had given it back.) It is for the mistakes that need the memory to be used again at once, which the first trap prevents.
When the program crashes, the report shows the words the registers point at (addresses in the program by their place, which names an object's class),
and with this trap whose the memory is.

## What the launcher reads

When a session has ended, the player's launcher goes through its log and shows which version ran, as which console, how fast it was, where it was held up
and whether the card was lost. It looks for the words of the programs it was made for, so some lines are there for it (`src/session.rs`): the console,
the folder of the saves, the sum of the program's file, the settings and the driver's room for programs at the start, each without a time in front; and
every five seconds how long frames took, how many draws they had and how much of the card's memory is in use, under the name `larp_gpu::host`. Their words
have to stay as they are. Everything else in the log says it in its own.

## Checks

| | |
|---|---|
| Unit tests | All: `cargo test --release --locked -p tequila-pc --lib -- --test-threads=1` (some measure time or the processor's work, and fail now and then beside others or on a busy PC; which, and why: [testing.md](../../docs/testing.md)). Parts: `cargo test -p tequila-pc --lib system::`, `settings::`, `engine::`, `start::`; `cargo test -p tequila-input -p tequila-sound` |
| Visibility and streaming loops | With `TEQUILA_TEST_PROGRAM=<exe>` and default switches, `cargo test -p tequila-pc --lib engine::tick_2628:: -- --test-threads=1 --include-ignored --nocapture` compares results and times the original and patched code on synthetic records. |
| Input's places against the exe | `TEQUILA_TEST_PROGRAM=<exe>`, `cargo test -p tequila-input program_tests -- --ignored` |
| Visible list, frame heaps and page overlap | Set `TEQUILA_TEST_PROGRAM` to the retail exe. From `native/`, run `cargo test --locked -p tequila-pc --lib -- engine::visible:: engine::early:: engine::shared_pages:: --test-threads=1 --include-ignored --nocapture`. The image tests run isolated routines on private copies and time the forward overlap scan over 65,000 synthetic page entries. |
| The table against the exe | `TEQUILA_TEST_PROGRAM=<exe>`, `--ignored the_table_is_the_programs` |
| The update tick's places and systems against the exe | the same, `--ignored the_places_are_the_programs` |
| The trainer's places against the exe | the same, `--ignored every_place_is_the_programs` |
| Record pool and map instances against the exe | `TEQUILA_TEST_PROGRAM=<exe>`, `cargo test -p tequila-pc --lib engine::title_cap_eh engine::map_instances_eh -- --test-threads=1 --include-ignored --nocapture`: the title's own layout, hiding, moving and fire functions run on private copies; the last one says what the hooks cost |
| The program made from the exe | the same, `--ignored the_games_exe_becomes` |
| World sort and child bounds | With `TEQUILA_TEST_PROGRAM=<exe>`, run `cargo test --release --locked -p tequila-pc --lib engine::tick_world -- --test-threads=1 --include-ignored --nocapture`. Compares isolated calls with the original code and times both on the same inputs. The join still waits for both graphs when required. |
| The saves' files | `TEQUILA_TEST_SAVES=<a copy of a configuration's folder>`, `--ignored the_saves_there_are` |
| Direction weights | Set `TEQUILA_TEST_PROGRAM` to the retail 1.0.2.1 exe. From `native/`, run `cargo test --locked -p tequila-pc --lib engine::tick_4da0:: -- --include-ignored --nocapture --test-threads=1`. The comparisons and timings use the retail routine and a patched copy with synthetic inputs. |
| The imports against the exe | `TEQUILA_TEST_PROGRAM=<exe>`, `--ignored the_program_asks_for` |
| The walk for the ray-traced scene against the engine's own code | the same, `--ignored rt_gather::program::the_walk_is` (`TEQUILA_TEST_SCENES=<how many>`): both go over the same made-up scenes, and every call, with its arguments, and every byte they leave must be the same. How long both take: `--release`, `--ignored how_long_the_walk_takes` |
| Loops of the engine's jobs against the game's own | the same, `--ignored both_give_what_the_title_gives`; how long they take: `--release`, `--ignored --nocapture how_long_they_take` |
| Descriptors against the engine's own function | the same, `--ignored the_engine_reads_a_word` |
| The update thread's wait, run as it is in the exe | the same, `--ignored the_wait_is_the_programs` |
| Every file of the game's | `TEQUILA_TEST_GAME=<its folder>`, `--ignored the_games_own_files` |
| Textures kept by earlier versions | also `TEQUILA_TEST_UNPACKED=<cache>/dstorage`, `--ignored earlier_versions_kept` |
| What is in the program | `cargo tree -p tequila-game`: no `larp-gpu`, `larp-hle`, `larp-shader` |
| In the game | `build_own.sh <branch> <tag>`, `render_run.ps1 -Own -More 'LARP_PC_HEAP_CHECK=1'`, on a copy of the saves |
