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
| depth of field | the object that has it knows a way to be off; it is that at the beginning of every frame |

## What is changed in the engine

`src/engine/`, apart from the functions that reached for the console. Each change compares the bytes it replaces.

| | |
|---|---|
| `threads` | eight recording threads instead of five |
| `jobs` | workers look a moment longer for the next job before they sleep (below) |
| `ranges`, `tables` | two races between recording threads that a PC's speed brings out |
| `textures` | streaming of textures names files and levels instead of memory |
| `small` | the upscaler there is only on the console; a limit on how far the camera turns in a frame; how far reflected light reaches at the finest quality; the limit on how far apart the light's probes are, which the engine overwrote (after "ultra" every other quality was dark, dotted and slow); the dark edges when aiming |
| `budget` | room for the back buffers of this output |
| `rain_range` | the ground's fog jumped in the rain |
| `first_person`, `view_angle`, `crowds`, `effects` | what the player's settings ask for |
| `weather`, `rain` | only when asked for |

### Retail 1.0.2.1 switches

These Native changes are enabled by default. Set a switch to `0` before launch to opt out. A mismatch at a required site leaves the original behavior in place. If a partial installation cannot be undone, startup stops.

| Variable | Behavior |
|---|---|
| `LARP_AUDIO_RING_8` | Give the frame audio client eight command slots. An allocation failure keeps the original two. |
| `LARP_PHONE_EXPOSURE` | Keep exposure adaptation running when the phone opens or closes. Other modifiers retain their reset. |
| `LARP_BUFFER_DEADLINE` | Count the save buffer allowance in unpaused milliseconds. The original 100 frames at 30 FPS allow about 3.33 seconds at any frame rate. |
| `LARP_BVH_LARGE_POOL` | Use the 1,024-entry moving-object pool on cards with at least 10 GiB of dedicated memory. Smaller cards and unknown capacities keep the original allocation. |
| `LARP_RT_FAR_OBJECTS` | Opt-in (`1`; off by default from 0.8.1). Take moving objects (cars, people) into the ray-traced reflections from 1 degree of apparent size on, at every ray-tracing structure quality. The original is 2 degrees at Low and 1.5 from Medium to Ultra. |
| `LARP_RT_STEADY_OBJECTS` | Cars and people at the edge of the ray-traced reflections stay in them. The engine drops an object from the ray-traced scene in one frame when its angular size falls below a fixed number, so the sway of a standing player's camera could take a parked car's reflection off a wet road and bring it back every second or so. With this, one that is in stays until it is 15 percent below that number. Nothing comes in earlier than before. |
| `LARP_RT_ROOM` | More room for ray-tracing structures. At Low (what Series S has), a frame has room for as many corners of moving objects as at Medium: 3,145,728 instead of 1,048,576, for 40 MiB of the card's memory. Without it, cars can leave the ray-traced reflections while others are near the camera. At Medium and High, cards with at least 9 GiB get the pool Ultra has. |
| `LARP_LOADING_FPS` | Limit loading and front-end screens to 60 FPS. Use 1 to 1000 to choose a limit or 0 to disable it. Gameplay, the pause menu, benchmarks and scripted runs retain their own pacing. |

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

One object it does find: the one for screenshots, which Photo Mode asks for (`player/photos.rs`). Its pictures go to `Pictures\Grand Theft Auto VI`.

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
  next save into it puts them out of the way (`v<n>.broken`; nobody deletes them, and no version of the game looks at them) and begins anew.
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

**Our own allocator** is mimalloc, as in the classic version. Where the account may lock memory ("Lock pages in memory" in Windows' security policy, which
nobody has by himself) it begins with 128 MiB in pages of 2 MiB; the log says so then. `LARP_LARGE_PAGES=0` leaves it at the usual pages.

How much the engine aims for (its *budget*) is the console's. A card with less than 10 GiB (about 4000 MiB with 8 GiB; `small_card`, Tequila's rule), NVIDIA's
cards under Wine (3000 MiB), or a figure of the player's lower it by the same ratio for every category.

## Memory goes back

`system/trim.rs`, from Darner's RAM trim. When the PC has less than a tenth of its memory free (3 to 8 GB), what the graphics driver has mapped of its
files with programs leaves the game's working set, 4 MiB at a time. `LARP_RAM_TRIM`: `driver-cache` (this), `soft` (other files that are only read as
well, and also when the game has two fifths of the PC's memory, 6 to 20 GB), `whole` (everything at once, at most every 30 s), `off`. Nothing goes while a
pipeline is wanted or the driver's threads work, nor for 60 s after that (10 s for other files when memory is short). The log says "memory went back".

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
nought at `+0x2215C35` or `+0x2215DA9`). Of such a crash the log says where every thread is (`larp_loader::dump_stacks`).

`engine/title_code.rs` and the nine files that use it put guards into the title's code where it was seen to end: a pool of events two threads read at once,
a vehicle's distances with no model behind them, an interior without bounds, entities and lists that went meanwhile, and the like; each file says which.
Each compares the code it was written for first and is left out where it differs; the log says so of every one. `LARP_PC_GAME_GUARDS=0`: none of them.

## Threads

`system/threads.rs`. The engine lays its threads out for fourteen processors of the console. Here Windows says where they run; only their importance is
passed on, a little lower where there are few processors. What the engine's arithmetic counts on is kept on every thread: numbers next to nothing are
nothing. The process asks for waits as short as a millisecond, for its own pixels, and for full speed behind other windows. With `record_side` the
engine's threads that record and send the drawing are as important as those of its jobs.

`system/naps.rs`. The engine's sleeps and waits of one or two milliseconds go by a timer of each thread's own (`LARP_SHORT_SLEEP_HIRES=0`: by Windows'),
so do the mixer's of up to ten (`LARP_AUDIO_PACER_HIRES=0`). While a save loads, the main thread's sleeps between two looks are set to 800 microseconds
(`LARP_LOAD_POLL_US`), and at the hand-over of each tick of the loading screen the main thread and the render thread wake each other
(`LARP_LOAD_HAND_OVER=0`: they do not). The places in the engine's code are the ones of Tequila's `waits.rs`.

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
| Unit tests | All: `cargo test --release --locked -p tequila-pc --lib -- --test-threads=1` (some measure time or the processor's work, and fail now and then beside others or on a busy PC). Parts: `cargo test -p tequila-pc --lib system::`, `settings::`, `engine::`, `start::`; `cargo test -p tequila-input -p tequila-sound` |
| Input's places against the exe | `TEQUILA_TEST_PROGRAM=<exe>`, `cargo test -p tequila-input program_tests -- --ignored` |
| The table against the exe | `TEQUILA_TEST_PROGRAM=<exe>`, `--ignored the_table_is_the_programs` |
| The trainer's places against the exe | the same, `--ignored every_place_is_the_programs` |
| The program made from the exe | the same, `--ignored the_games_exe_becomes` |
| The saves' files | `TEQUILA_TEST_SAVES=<a copy of a configuration's folder>`, `--ignored the_saves_there_are` |
| The imports against the exe | `TEQUILA_TEST_PROGRAM=<exe>`, `--ignored the_program_asks_for` |
| Descriptors against the engine's own function | the same, `--ignored the_engine_reads_a_word` |
| Every file of the game's | `TEQUILA_TEST_GAME=<its folder>`, `--ignored the_games_own_files` |
| Textures kept by earlier versions | also `TEQUILA_TEST_UNPACKED=<cache>/dstorage`, `--ignored earlier_versions_kept` |
| What is in the program | `cargo tree -p tequila-game`: no `larp-gpu`, `larp-hle`, `larp-shader` |
| In the game | `build_own.sh <branch> <tag>`, `render_run.ps1 -Own -More 'LARP_PC_HEAP_CHECK=1'`, on a copy of the saves |
