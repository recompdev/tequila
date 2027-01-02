# The PC renderer

The game's own renderer decides what to draw; on the console it wrote packets for the console's graphics chip. Here the engine's functions that wrote
those packets are ours, and they make ordinary Direct3D 12 calls on Windows: `crates/tequila-pc/src/render`. The device the engine asks for everything,
its queues, lists and fences, the loading of the game's textures and the picture on the screen are ours as well. Nothing stands between the engine and
Direct3D, and nothing is translated while the game runs: its shaders were rebuilt once, as PC programs, and lie finished in a pack.

The rest of the system is in `docs/PC_SYSTEM.md`.

## The engine's functions

`hooks.rs` has the table, with `hooks_rays.rs` for ray tracing: 84 functions. A place is compared with what this build of the game has there before the first one is changed; one
difference and nothing is changed, and the start stops with an error.

* **Ours**: draws (five kinds), dispatches (graphics and compute contexts), clears, copies, queries, barriers, structures for rays and their memory.
  The engine's code does not run.
* **Passed on**: waits for other queues, writes behind the work, segment ends. The engine's code runs and puts them into its own list, which is an
  object of ours; our list ends before them (see "Submission").
* **Listened to**: lists taken, a texture's first use in a segment, the writing of a view's record, entries of its ready tables, the arena, buffers made, unlocked and released, the end
  of a query segment, the end of the frame.

Calls are entered with every argument register and the vector registers kept. Nothing unwinds into the engine: a panic is counted, the call
returns. A hook of a context that comes from inside another of the same context is refused and counted (`busy`).

A yes or no among the engine's arguments is one byte; the rest of its register is whatever was in it (`hooks::yes`).

## The engine's state

`engine.rs` has the places in the engine's context that passes write and the flushes read: targets, viewport, scissor, topology, vertex and
index buffers, root tables and constants, the pipeline or the program, and the mask of what changed. The mask is used for the engine's tables
only; everything else is compared with what our list has.

There is one main graphics context (`+0x75DEFE8` points at it) which other code of the engine borrows, one graphics and one compute context for each
recording thread, and more for async compute: 11 in all, 9 without async compute. A recorder belongs to a context, not to a thread.
(`LARP_PC_TRACK_SLOTS=1`, off by default: those for async compute have track slots of their own and there are up to six of them, `engine/slots.rs`.)

Constants with nothing bound have a record of their own at `+0x75E7540` (views at `+0x75E7570` and `+0x75E7598`): an empty slot is named by
these, never by nought.

## The card

`card.rs`. A console has one graphics chip and its game never asks what that can do. A PC has any card, or several, so this is asked first: shader model
6.6, a million views (binding tier 3), memory filled in piece by piece (tiled resources tier 2), mesh shaders, ray tracing out of ordinary programs
(DXR 1.1), enhanced barriers, and memory of the card's that the processor writes in place (resizable BAR). The first card that has all of it, in
Windows' order for games, is the one; if there is none, the game does not start and the message says what each card lacks.

Windows has such heaps from 11 24H2 on. An older one, 10 included, is asked for them before the first device (`D3D12GPUUploadHeapsOnUnsupportedOS`), here
and in the check before the start, and agrees only in its Developer Mode. `LARP_UPLOAD_HEAPS_OPT_IN=0`: it is not asked.

Where Windows or the driver has no such heaps, NVIDIA's driver may still make them through NVAPI (`cvv.rs`; `LARP_CVV=0` leaves it out). It is good enough
if it shows the processor more than 256 MiB, which is what a card without resizable BAR shows. Those heaps then are what the renderer's memory for the processor is placed in.

The device and the queue for graphics are made here, before anything asks for one, with the debug layer (`LARP_D3D12_DEBUG=1`) or the record of
what the card is at (`LARP_D3D12_DRED=1`) in front of it if they are wanted.

## The device

`device.rs`. The engine asks one object for everything it draws with, by the places of its methods in the console's table (160 of them). It was found
to call 45 of those; it calls them through twelve copies it keeps of the device's address (`+0x75DEFF8` to `+0x75DF048`, and `+0x8759D00`), so
the object itself is ours and not a few of its methods. Everything else in the table answers "not there" and is said once in the log, with who
called it (`objects::missing`). Methods that give back a structure get the place for it first and the device second.

What it hands out is what the engine's own code goes on with. Nothing on the card is made for it:

| asked for | is |
|---|---|
| a buffer or a texture | an object that says what it was described as and where it lies in the title's memory (`resources.rs`): in memory the engine has, at a handle of our loader's (see "The files' textures"), or in memory of its own from the title's allocator |
| how large something is | the console's answer, by its way to lay out textures (`sizes.rs`): the engine checks its files against it |
| a view's record | ours, see "Records"; a sampler's is a number in 16 bytes (`samplers.rs`), a target's says object and view (`targets.rs`) |
| a pipeline | the description in the words of the list on disk (`created.rs`) |
| a queue, a list, memory for lists, a fence | see "Submission" |
| a root signature, a heap for queries, a signature for indirect commands | an object that is only there: ours do without theirs |
| what it can do, its screens | what the engine's data and programs are made for |
| the beginning of a frame | see "Pace" |

**An object's place is never memory of something else later.** The engine's code (and ours) looks at objects it may have let go of; the places are ours
for good, the first thing in one says whether an object is there, and a place rests until 1,024 others were used. So a texture of ours goes when the
engine lets go of its object (`Hears::gone`), and no thread has to look for those that went.

### Pace

`pace.rs`. The engine tells its device how long a frame is to be and waits for events: the beginning of a frame, which it only looks at, and the
turn of the picture, for which it does wait before each present. One clock stands for both. It ticks once in the length of a frame, counted from
its start, so being late once does not add up; an event happens once a tick; and what has happened since the last wait is not waited for again. A
picture that comes after its tick begins the count anew, so that no short frame follows the long one (`LARP_FLIP_REBASE=0`: it does not). The end of a
wait is not slept, but only as much of it as Windows was late with the last ones (`LARP_ADAPTIVE_SPIN=0`: always 1.5 ms). The engine's settings end
at 60 a second: what is as short as that is as short as the player's frame rate (`LARP_FRAME_RATE`) says.

`sync_interval` sets the title's frame interval when its cap is zero. In `refresh.rs`, `LARP_VSYNC=1` waits for one refresh per present, and
`pace` keeps each frame of the world for the same number of refreshes; `auto` does it only where it costs less than an eighth of the frames, and lets them
go as soon as the card has time to spare. With VSync and a rate that is a whole part of the screen's (30 at 60, 60 at 120, 40 at
120; two to four refreshes, no generated pictures, no Frame Warp) each picture stands for so many refreshes, the clock is a thousandth shorter than they
are, and one picture waits for its turn at the most (`vblanks.rs`, from Tequila's; `LARP_VSYNC_HOLD=0`: no). `LARP_SMOOTH_FRAME_PACING=1` leaves at least three
quarters of a frame between two ticks after a late one; off, as in Tequila. With `pause_idle`, a game paused and untouched for that long makes five frames a second until somebody
touches something: a pad, a key, the mouse (its cursor on the map and in a menu too) or a DualSense's touchpad on the map; F9 and F10 name it meanwhile. That is a longer wait in our own clock; the card's clocks and power are not touched.

`cardawake.rs` (`LARP_CARD_AWAKE`) asks the driver to keep the card's clocks up behind menus and black pictures, until the world is back. It stands back while
`idle.rs` rests. With `LARP_CARD_AWAKE=1` the card is given something to do on a black screen too. That is off by itself: on an RTX 4070 Ti the first such piece
now and then never came back, and the game stood still at its start. It goes there in pieces of 1.3 ms, one behind the other, from a thread of its own (`pc-awake`),
which stops as soon as the engine draws again: the graphics queue waits until such a piece is over. In Tequila one takes 42 ms and goes out with every empty
frame, the one between two shots too, and the frame behind it stood for 39.5 ms. `LARP_FRAME_CAP` (`off`, `auto`, a rate) limits what is shown, generated pictures counted, `LARP_UNFOCUSED_FPS` the
engine's frames while another program is in front; both are off by themselves.

After the player raises the frame rate the engine asks for the old length once more and then for nothing, so a game that went from 30 to 60 stayed at 30
until something else made it ask (the map and the menus too). A request for the old limit's length within eight frames of the change is left out
(`frames.rs`, `Changed`), as in Tequila; a film's 30 pictures a second are not. `LARP_FRAME_CAP` counts generated pictures only while some are shown: with 2x
and a cap of 60 the map, which has none, was held to 30. `LARP_PC_MAP_FPS_FIX=0`: both as before.

## Memory

`space.rs`. The engine has one address for processor and card, does arithmetic on it and stores it in views. So the card has the same space:
reserved buffers of 4 GiB, one every 2 GiB; card memory stands behind the 64 KiB granules that hold buffers, from the first buffer there until
six frames after the last one went (frames that count, see below). It is card memory the processor writes in place (`GPU_UPLOAD`, resizable BAR).

* **Without Resizable BAR**, `LARP_PC_RENDER_SHARED=1` lets Native use ordinary memory when neither Windows nor NVAPI provides a local
  upload heap. For individually allocated buffer tiles, the CPU writes an L0 mapping and the GPU reads a matching buffer in VRAM.
  The mapping queue copies each dirty range after the tile mappings and before their fence signal. A batch of copies alone signals too.
  Gaps between writes can contain GPU results and stay untouched. The CPU mapping contains the CPU's last writes. Readback buffers,
  the frame arena, explicit spills and heaps without room for a local copy retain their direct mappings. The end of that arena, which
  the processor reads too, gets no copy here: the copy would be ordinary memory as well, and the card reads either over the bus
  (`LARP_PC_SPACE_DIRECT_TAIL=0`: a copy as before). On a card with local upload
  heaps the staging path stays off, including after an individual allocation falls back to L0.
* **Where Windows does not leave them on the card.** With Windows Insider build 29728 more than 2 GiB lay in ordinary memory while 13 GiB of the
  card were free, and the world ran at 0.5 to 3 frames a second (RTX 5090 Laptop; #381 has the same build). With the staging path above it ran at 26
  to 37. `astray.rs` finds it: at least 512 MiB outside the card, 1 GiB that would stay free if they came back, and only frames of 100 ms and more,
  for ten seconds. It is written to `%LOCALAPPDATA%\larp\upload-heaps-astray.txt` with the Windows build, the driver and the card, and the next start
  stages without being asked. Another build, driver or card tries the heaps again. `LARP_PC_RENDER_GPU_UPLOAD=1` keeps them in any case, and
  with `LARP_MEMORY_GOVERNOR=0` nothing looks for it. (`=watch`, the launcher's switch turned off, still does.)
* **Comparing buffer costs.** The ignored `render::space_cost` test measures sequential and scattered GPU reads and a round of 160 CPU writes
  totalling 18 MiB followed by a scattered 16 MiB read. Set `LARP_PC_RENDER_GPU_UPLOAD=0` and `LARP_CVV=0` to mask both local providers,
  then compare `LARP_PC_RENDER_SHARED=1` with `LARP_PC_RENDER_SHARED=bus` in separate test processes. These timings exclude game rendering.
* **Adjacent mappings on Wine and Proton.** Addresses can descend. After trying the card heap first, the arena allocator tries ordinary
  memory first on alternate attempts. It always checks that ordinary memory follows the card mapping and retains the same retry and
  memory limits. Native Windows keeps the card-first order. The log reports the successful attempt or the fallback to one shared arena.
* **What the engine only writes lies in the card's memory. What it reads back lies in ordinary memory, with a copy on the card.** The processor
  needs 649 ns to read a word of the card's memory and 10 ns for one of its own; with the whole block of the frames' data (220 MiB: arena, frame
  heaps, the pool of materials' constants) on the card the game ran at 12 frames a second. So the first 120 MiB, which the engine only writes, are
  the card's, mapped, and the last 100 MiB behind them (three frame heaps, pools of transforms, the lasting data of what is placed in the world) are
  ordinary memory: one stretch for the processor, for the engine takes one address from another to get the card's.
* **The engine says when the card is to see the copied part** (`cached.rs`). On the console it is memory the processor keeps in its caches, which the
  card does not look into, so the engine has them written back over each stretch it is done with (`+0x4E4B670`, a loop of `clwb`, called from 33
  places: the frame heaps and the lasting data once a frame in a job (`+0x2678250`) the card waits for, single draws as they are described). That is
  where the bytes go to the card's copy: 17 MiB a frame on the street, nothing watched or guessed. Reading them over the bus instead cost the card 1.5 ms
  of a frame at 2560x1440 (lists of culled things, cables).
  The engine forgets one thing: `+0x35A3B80` says a draw's block is done and then writes the draw's record of 92 bytes behind it. The function that puts
  the draw into a batch says so again; the record of a draw that goes into none stays in the caches, from where it reaches the console's memory by itself,
  for the caches are small. We say it at the call (`draw_described`). `LARP_PC_RENDER_CACHED_CHECK=1` finds such things: it keeps what was said, and
  at each turn of the frame heaps looks whether what was written by the turn before has been said since, by whom how much, and now and then
  at all of the memory. What is left there are the links between the free pieces of the transforms' pools, which are the processor's own.
* **The frame heaps' turn does not overtake the copying** (`turns.rs`). With each frame the engine counts on (`+0x302810`), starts that job, and soon
  after turns the heaps (`+0x26784B0`: its variables name the memory of the frame after). The job reads the variables as it comes to each heap, and
  nothing keeps the turn from being first; on the console the job was over in time. Copying takes longer: 0.7 ms a frame, and 34 ms in a build with
  counters in every loop. There a job copied heaps that had just begun anew, the frame's own data never reached the card, and it drew with what two
  or three frames before had left: arms without skin for single frames, and in the strand hair's programs numbers of descriptors that are none, which
  lost the device (an MMU fault, always at the same instruction). So what is to be copied is written down at the count, a job takes the oldest frame
  that is left, the counts reach the card's queue in their order, and a turn that would use a heap again before it was copied waits for that or does
  it. `LARP_PC_RENDER_LATE_FRAMES=<ms>` has every job come so much later, to see that it does no harm.
* **The newest bytes win.** Of two that write a line back from a cache none can put old bytes over new ones; of two that copy, one can. The job copies the
  lasting data whole while threads go on with it, so it looks behind every 64 KiB whether somebody said meanwhile that a piece there is done, and
  copies those again.
* **The title's own memory is shown to the card only where somebody needs it** (`Space::show`, `Wants`). Some buffers are the processor's and the
  card's at once, without a word when one of them has written; those lie in the title's own memory, which the card reaches over the bus. So do the rows
  of a texture that the processor reads in place (`InPlace`), for as long as the engine has the texture. (Where the card has memory of its own from a
  buffer that is just gone, the rows wait for a later frame's end, 60 of them at the most: `rows for the processor lie where the card has memory of its
  own` in the log is what never got there.) And so does what is named by an address of
  which nobody said what lies there, or until when: rows for one copy, results of queries and clocks. The piece of 16 MiB around it is opened as a
  whole, but only the granules asked for are shown, and it is kept who needs them and which bytes were named.
* **Streamed memory is not.** Windows opens memory for the card by its address, and then reads the first byte of every page and writes it back (`pieces.rs`):
  what another thread wrote there in between is lost, and the page never goes back to Windows. So only pieces that were opened when they were new are
  shown. In streamed memory lie the dents of cars: the engine makes a mesh's vertices anew, in memory both processors use, when something hits it. They get
  a copy when the engine has filled them, like any other vertices (`Buffers::filled`). And a view of streamed memory that no buffer was announced for yet
  shows the place on the card where that will be. (Until 12-23 each such page was opened by its address. In the log that was "did not go back".)
  What still is says so in the log ("opened by their address"), with who asked.
* **A buffer of the card's alone takes their place** (`Space::hold`) unless a buffer that both use, or something named beside its bytes, lies in the same
  64 KiB. What was named within its bytes was this buffer, before the engine said so, or is gone: no two things lie at one address. The engine writes a
  buffer's views before it says that it made it; a view nobody has said anything about for 0.2 ms shows the title's memory until then
  (`Views::settle`), and when a buffer takes the place the views written before are written again (`Views::moved`).
* Until 12-23 the whole piece stayed shown for good: after a few changes of the lighting's settings its work buffers lay behind the bus, or partly nowhere,
  and the picture was blurred, dark, and took up to five times as long. The log's `space:` line counts what is named and which buffers lie with
  others; `LARP_PC_RENDER_SPACE=1` writes down each (`vtest\named_memory.py` reads that).
* **Memory goes back.** Granules are dealt out of heaps of 2 MiB (vkd3d-proton packs smaller ones into blocks of 16 MiB that do not go back while
  one of them is there), the first heaps first; one that nothing was in for 300 frames or five seconds
  goes back to the card (all but 24), and at once when the card's memory is short. Places in the windows still show a heap's tiles after their buffers went, so before a heap goes those are pointed at
  nothing: they read as noughts, and no stray read finds memory that is somebody else's or nobody's. The field that structures for rays lie in
  does the same with blocks of 2 MiB (`field.rs`). (Until 12-22 nothing went back: at 2560x1440 a trip from the street to the beach left 3.5 GB of
  heaps for 1.4 GB of buffers and 1.6 GB for 0.2 GB of structures, the card's 12 GB ran over, and the game went at 3 to 5 frames a second.)
* **A frame counts only when the card is through with the older ones** (`ends.rs`). What lists used goes to others six frames after nobody wants it any
  more: granules, textures, views and their places, structures for rays, memory for the processor's copies. That is long enough while the engine waits
  for the card, which it lets fall two frames behind. But a loading screen goes by at four milliseconds a frame while another thread still fills a
  list; lists there took up to 58 ms, and six such frames are over in 25. So all these counters go on together (`Renderer::frame`), and only when the
  card is through with every list that was begun before the last three frames that counted (`Submission::through`, which pipelines go by as well). Until
  then a frame of the engine's changes nothing. After ten seconds they go on all the same, and the log warns: there is a list that does not
  end. The log's line with the frames says how many did not count.
* **Ray structures and the data beside them** can give back addresses after four counted frames on cards with more than 6,400 MiB and at most
  12 GiB of dedicated memory. This applies when the last frame's local budget, including the player's cap, had less than 1,536 MiB free.
  With more room or no sample, the usual six frames apply. At frame three `field.rs` records a time and the mapper fence for each batch of
  returns. Reuse waits for that fence and for `Submission::through` to confirm that every list begun by that time has finished or been discarded.
  A frame timeout cannot override either check. A 2 MiB block that empties early gets one turn to serve another build before the usual trim.
  The heap stays alive until the mapper finishes unmapping it. Live addresses and the buffer tile reserve stay in place.
  `LARP_PC_VRAM_PASS2=0` restores the original six-frame policy. Either `LARP_PC_FIELD_PRESSURE_TRIM=0` or `LARP_PC_VRAM_TRIM_OPT=0` also disables this path.
* **The hair's buffer has memory in pieces** (`hair_pieces.rs`, `LARP_PC_DYNAMIC_HAIR=0`: all at once, as before). The engine makes one buffer of 90
  MiB (45 to 120, by its settings) for the strands of everybody in sight, and deals it out anew in each frame: seven parts, from the start, from the
  middle and at the very end. In measured runs pieces of 24 MiB were enough for four usual views, and 40 after close looks at people in a hotel's
  lobby. So it gets 16 MiB when it is made, and 4 more when a part first lies where there is none, right behind the engine's dealing. Those are the
  card's even when other new buffers go beside it. What has memory keeps it as long as the buffer is there. If anything is not as it always is, the
  whole buffer gets memory; the log says so (`hair:`).
* **When there is not enough**, Windows puts some of it away into ordinary memory, and what it put away stays there for a while after there is
  room again. It begins with what counts least, and by itself Direct3D counts only textures that are drawn to for more than the rest: structures
  for rays in a heap of ours went first, and the light then read them from there, at 3 frames a second. So those come above everything, the
  engine's buffers beside the drawn textures (`card::stays`), and the textures of the files are the first to go. Every five seconds the
  log says what lies on the card and beside it.
  Direct3D makes a buffer of `GPU_UPLOAD` one step below the textures of the files (0x77ffffff, they have 0x78000000), so the shifts and strides of
  raw views and the places of structures for rays, 48 MiB, would go before all of them. They come beside the engine's buffers too
  (`residency_priority.rs`); pieces of uploads, which a copy reads once, do not. `LARP_PC_RESIDENCY_PRIO=0`: all as Direct3D made them.
* **The old pictures go before the new ones come.** After a change of some settings the engine gives up 2 GB of pictures and makes as much in one
  frame. A texture that is given up otherwise waits for six frames to pass; both sets were more than the card had, and who went through such
  settings quickly had one more with each, until there was no memory at all. The engine puts the new ones into the memory of the old ones: so when it
  makes their *objects*, neither the card nor anybody who records for it uses the old ones. That is the moment (`Textures::make_room`, from
  `Hears::made`): when 256 MiB are waiting, the renderer sees to it that no list of its own is begun that the card is not through with
  (`Submission::still`; none can be begun meanwhile), takes the old ones out of every view (the engine's tables have records of them for longer) and
  lets them go. It takes a millisecond to come to that. If it does not in 20, the frames pass as before. A texture somebody still holds waits too.
  The log tells of both (`pictures anew: …`). When a list first *uses* a new one it is too late for this: others are begun by then, and may have
  copies of views of the old. Doing it there lost the card after eighteen changes.
* **One change at a time.** The next change of a setting goes to the engine when less than 512 MiB of the pictures before are left to go
  (`settings::asked`).
* **Nobody waits for memory.** Memory of the card that the processor sees takes 0.35 ms for each MiB to make and 0.25 ms to give back, whatever
  the size of the heap (a heap only the card sees: 0.2 ms). So a thread keeps 32 MiB ready and gives back what is not needed (`Space::work`).
  Putting tiles behind addresses is work of a queue, done 0.1 ms later (`mapper.rs`). The processor needs none of it: it writes through the
  heap's own address. The card's queues wait for it before the next list, on the card, if it is not done yet (`Submission::run`).
* **What is to be mapped goes to that queue in one go.** One call and its signal take 40 to 60 us, for one tile or a hundred, and until 12-23 each buffer had
  its own, under the lock all others wait at: when a street came into sight, 283 of them took 12 ms of a frame of 38. Now it is only written down, and a thread
  that does nothing else takes it to the queue a moment later, or whoever submits lists before that. Of a place that was asked for twice the last counts.
* A buffer the processor fills is copied there when it is made and at each unlock (`buffers.rs`).
* **Light-grid indices.** The writer appends four-byte indices from the start of the list and records their count at grid offset
  `+0x24`. Its lock describes the whole allocation, up to 2,211,840 bytes for the 32 × 32 × 36 grid. At the list unlock
  (`+0xA05D80`), `engine/buffer_eh.rs` gives the renderer the written byte count for lists up to one eighth full. An empty list
  has no bytes to copy. Denser lists keep the usual shadow comparison, which can skip unchanged data. A different call sequence,
  buffer layout, mapping or lock range keeps the original behavior. The texture unlock, resource unmap and upload fences stay in place.
  Set `LARP_PC_BUFFER_EH=0` or `off` before startup to leave the call untouched. The ignored `engine::buffer_eh::tests::grid_unlock_cost`
  test times the CPU work of both paths and checks the full buffer by GPU readback outside the timer.
* Memory both read and write at any time is shown to the card where it lies (a placed cross-adapter buffer over it). That takes whole granules of
  64 KiB that Windows gave in one piece. The title commits its heap for both processors page by page, so for this mode it is laid out larger and
  committed in granules, and those the card sees are not given back (`system/memory.rs`).
* **An unlock that says nothing new sends nothing.** The title fills many of its buffers in every frame with the bytes they had. From the third unlock
  of a whole buffer on (16 KiB to 4 MiB, of the processor's alone), each block of 256 bytes is summed up in 128 bits, and only blocks with another sum
  than last time go to the card. Before, the bytes were compared with a copy of those sent last. Nobody touches that copy between two unlocks, so
  all of it came from memory each time, as much as the buffer itself. `LARP_PC_BUFFERS_V3=0` goes back to it, and so does a processor without AES
  instructions. `unlock_cost_with_sums_and_with_copies` in `buffers.rs` times both ways: 13.8 MiB that say nothing new, about a frame's in the city, take
  0.9 ms of threads and not 1.5, and 0.3 and not 1.0 where the title had just written them (i9-12900K, RTX 4080; in the game it is not measured yet).
  A block is sent whole now, where one of its four lines was before. Two contents of a block with one sum would leave the old one on the card: no
  comparison of sums can rule that out, but with 128 bits it is not to be expected in any game (`files.rs` sees textures change by 64).
* **What the card may write goes whole at each unlock**, changed or not. A page that ever had a view for writing over it counts as such for good
  (`Space::unordered_view`). `buffers.rs` hears of the making of such a view, and of root views at each use, but not of the draws and dispatches that
  are given one in a table. If it kept an unlock back that says nothing new, bytes the card wrote since would stay. So `uav_guarded` in the
  log is what this costs, and `uav_skipped` is 0 as long as every such buffer has a view. `LARP_PC_BUFFER_PROFILE=1` says for the buffers that cost
  most, by size, bind and flags, how much of it was the same as at the unlock before. That much could stay away at most, if the recorder called
  `Buffers::invalidate` for each view for writing of each draw and dispatch (those of kept runs too).

**Never ask Windows about memory (`VirtualQuery`) on a path that runs in every frame.** It walks to the end of the region of the same kind: 136 us for
64 MiB, 2.1 ms for the title's gigabyte. One such question for each word a queue waits for, under a lock, brought the game from 50 to 10 frames a
second. `files::word` reads one without asking.

The programs name constants by an address below 2 GiB. Constants above get a second, short address that shows the same memory.

The space spans 47 bits; only stretches that hold something are reserved. A view must begin at a multiple of its element, counted from its buffer's
beginning. That is given by where the buffers begin for all elements but one: **texels of 12 bytes** (three floats). For those there are more windows
over the same memory, which begin one and two granules earlier (a granule is 4 more than a multiple of 12), so that one of the three fits any
address (`Space::on_twelve`). They are made on demand; the log counts their granules.

### Constants

A PC card takes constant buffers on multiples of 256 bytes, the console's on 16. So: constant buffers get memory on 256 when they are made
(`hooks.rs::constants_memory`); the pool of materials' constants hands out blocks on 256 (`pool.rs`, and see Sizes); where the engine asks its allocators for room
for constants of a frame, the number in its code that said 16 says 256 (`on256.rs`, 18 places); constants inside the files' memory are copied once and kept until their 64 KiB are written again (`kept.rs`, which tells by
`Space::stamp`). Whatever is left is copied for the list that uses it and counted (`beside`). Copies of constants that the card itself writes would go
stale; no such constants are copied since they lie on 256 from the start.

Where a program reads at a fixed place behind the end of the view the engine gave it, a copy with noughts behind it is bound, as the console would read noughts there
(`LARP_CBV_PAD=0`: the view's address, and what lies behind it is read). The pack says how far each program reads; `recorder.rs` counts how often that is.

Bytes that are no constants have a short address too, and it does not say where they end. That matters where a program works out the place: the programs that shade
what a ray hit get one row of 64 bytes and read the row of the instance that was hit, which is noughts on the console for all but the first. With the short address
they read what lies next in memory, and props of one batch (the yellow posts at the motel) turned black in windows and mirrors for single frames. A dispatch
therefore reads a view of up to 64 bytes through a view of its own (`recorder.rs`, `Cell::short_for`; `LARP_PC_ROWS_END=0`: by the short address).

### Sizes

The engine has fixed sizes for what it keeps constants in, measured with 16 bytes from one to the next. With 256 they fill up faster, and nothing
of the engine's says so. **Whatever has a fixed size and holds constants has to be watched.**

* **The pool of materials' constants** had 18 MiB, of which the old path used 3 to 13. With blocks on 256 it ran full within four minutes, in
  one burst of 18,000 blocks as the camera came close to the player. The engine's own way of taking a block then answers with the address 16
  bytes before the pool and marks everything up to its cursor as taken for good. Now it has 64 MiB: the engine reads how large the parts of
  the frames' data are to be at one place (`+0xA943918`) and how they are shared out from a list of numbers in KiB (the eighth of the first
  argument of `+0xCC8170`); both are raised before it reads them, and the block, the pool, its map and the views of all that come out right by
  themselves. When it is full all the same, everybody gets the same spare piece at its beginning: a wrong colour, not a wrong write.
* **Pages of the frames' memory** (216 of 128 KiB): a thread that finds none sleeps a millisecond at a time until the card is done with the oldest
  one. A street takes 65 a frame. The log says how long threads waited.
* **The frame heaps** (draw records, transforms, lists of instances) stop the game when they run over; they hold no constants. The log has the
  most a frame used of each.
* **Memory for lists**: one object for a page, see Submission.

## Textures

`textures.rs`. A target, a depth texture or one that shaders write is a texture of ours, made from the engine's description in the PC's own layout
**when something is first done with it**: it is bound as a target, copied into, or a barrier of the engine's says that shaders write it next. The
engine makes 1,190 of them while it starts, 4 GB at 2560x1440 (on the console, too, their memory is dealt out up front); a frame works in 380 to 540, about half
of that. Views written before show nothing; `Views` notes them by the object, and `Views::born` writes them anew when the texture is made. A use
that is missed shows as something missing in the picture, never as a card that stops. The log counts the textures nothing was done with yet and
those of them that have a view for shaders to write. One of the game's files that is copied into becomes ours at its first copy, and begins as the
file's: what is not copied over stays.

A depth texture cannot be written by shaders on a PC. One the engine writes so has a twin for each plane (`Tex::twins`) in a plain format; it is copied
there before and back behind. The engine's formats 118, 119 and 120 are depth formats that are read as 32-bit, 16-bit and packed ones.
(The light classes depend on it: a program writes each block's class into a depth texture, and the lighting's draws test for "equal". Without the
twin whole blocks of 128 pixels stayed dark.)

The twins are made when it comes to that: before a barrier of the engine's that says shaders write the texture, or before a view of one draw for
writing (`Textures::to_write`). A view for writing in a slot of the title's own is no reason. The title has one of nearly every texture from the
start (1,011 of the 1,166 nothing was done with at boot), and most are never written: such a slot shows nothing until the twins are there, and
`Views::twins_turned` writes it anew when they come or go. A barrier for shaders' writes names the twins and never the depth texture, which has no
such layout; while there are none, nothing is said to the card.

When the card's memory is short (`limit::Pressure::Tight`), twins that nobody was to write for 1,800 frames go, 128 MiB at a time, those first that
wait longest. The texels lie in the depth texture between lists, so nothing is lost: when shaders are to write it again, there are new twins, which
have the texels first and stay twice as long (up to sixteen times). A recorder that named them in a barrier holds them, and then they stay. What
went waits for its frames like a texture that was given up, because lists on their way may have copies of the views.

Nothing else goes by its age. That no list wrote a texture for long does not say that none reads it: programs find it by the number of its slot, and
nobody hears of that. The engine also draws many things once and keeps them; one that came back empty would stay empty. But a texture the
engine gave up can live on in a slot the title left as it was. When memory is short, slots that show one 600 frames after its own had passed are
emptied.

The log's line `textures:` has how many depth textures have twins, their MiB (`twins_mib`), how many were made again, refused and evicted, and what
was given up and is held yet. `LARP_PC_LAZY_DEPTH_TWINS=0` makes the twins with their texture, as before; `LARP_PC_IDLE_TEX_EVICT=0` lets nothing go
for want of memory.

### Targets made ahead

The title has a set of shadow maps for its lamps, in a handful of sizes from 128 to 1024 texels with one, three or six slices, and first draws into one
when a lamp comes near: some 240 of them in a benchmark's flight through the city, and none is given up on the way. Its texture was made then, by the
thread that records. That takes a tenth of a millisecond as a rule, but in 77 benchmark logs 76 of 19,573 textures made after the start took 5 ms and
more, 87 at the most. They were 1,338 ms together, 55 of them with 981 ms for lamps, and most came alone.

So one or two *unused* textures of each such description lie ready (`textures/spare.rs`). Whoever needs one takes it, and the thread `pc-target-spares`
makes up for it; a stall of Windows' is that thread's then. Nothing was ever recorded with them: they are what would have been made, with the same
description, castable formats and clear value to the bit, in the same layout, and empty. Nothing that was given up comes back as one, so there is no rule
about what is in them, and one that is not wanted can go without a word to the card. One that was taken is a texture like any other and waits for its
frames in the end. A taker never waits: if none fits or somebody has the lock, it makes its texture itself, as before.

* **What comes again**: a square depth texture of up to 1024 texels after the first, anything else the card writes after the second. Nothing counts in
  the first 600 frames, in which the game makes what it has for good.
* **How many**: two of up to 1 MiB, one of a larger one, and none that would take more than a third of the limit. The limit is 24 MiB, 6 on a card that
  gives us 10 GiB or less, 2 when memory is short, and nothing when it is short with no room left or was refused (`limit::copies_full`).
* **How long**: a minute after the last request, or five seconds when another one needs the place. All go at once before memory that was refused is asked
  for again.

The twins of depth textures are not among them. A flight makes some twenty, and none took 5 ms in the 36 logs that tell of them.
`LARP_PC_TARGET_SPARE=0`: every target is made when it is needed. The line `textures:` says how many were made ahead, how many of them were used and what lies ready; a slow one that
was made ahead has `ahead=true` in its own line and is not in `making the engine's textures`.

In a test program that makes the lamps' sizes in clusters (RTX 4080, three runs of 4,520 textures each way, on a PC that was busy with other work, which
made each of them slower than in play), nine of ten came from the reserve. The recording thread waited 5.9 s in place of 48.7 for all of them, and 287
in place of 2,657 took 5 ms and more, most of them those the reserve did not have. What lay ready for all seven sizes was 13 MiB. More than two of a
size gained little (94 % from the reserve with three, 95 % with four). In the game it is not measured. The logs have about two slow lamps
in three runs, so expect a single long frame less now and then, and the same rate (`textures/spare_tests.rs`, `what_a_lamp_costs`).

### Targets in heaps of their own

NVIDIA's driver is said to take three times the memory for a committed target in a format a screen can show, 96 MiB and not 32 at 4K, and the exact size
for the same texture placed into a heap. `placed_rt.rs` does that: a heap as large as Direct3D says the texture is, which the resource carries as private
data, so that the two go together, and which counts as much as other targets when memory is short. It is for cards of NVIDIA's, and for plain 2D targets
with one sample in `R8G8B8A8_UNORM` (and its sRGB), `R10G10B10A2_UNORM`, `B8G8R8A8_UNORM` and `B8G8R8X8_UNORM`; whatever cannot be placed is committed.

**It is off, because the card it was tried on saves nothing by it.** RTX 4080, driver 621.14, ten textures of 3840x2160 of each format, by what Windows
says this process has on the card:

| | by Direct3D's word | committed | placed |
|---|---|---|---|
| each of the five formats | 318.75 MiB | 318.75 MiB | 318.75 MiB |

At 4K it was the same with the runtime of Windows and with that of the Agility SDK 620, with and without a window that shows 4K pictures, and before and
after something was drawn to them, and `nvidia-smi` agreed. So it was for other formats, and for eighteen sizes from 1x1 to 8192x8192. Drawing to placed
ones, reading and copying them takes the card as long as it does with committed ones. Making one takes the processor longer: 1.8 to 2.1 ms in place of
1.1 to 1.4 in one run. So there is one heap more for each target and nothing for it, unless a driver does what is said of it.

`LARP_PC_RENDER_PLACED=1` turns it on, and the line `textures:` then says how many were placed. `NV_PLACED_RT=0`, the switch of the drop-in it comes
from, keeps it off. `cargo test -p tequila-pc --lib placed_rt -- --nocapture` says what the card at hand and its driver take: where `committed` is more
than `placed` there, it is worth turning on.

Textures of the engine's (`textures.rs`, those made ahead too), ours that are drawn to (`generate.rs`) and copies of the engine's (`overlap.rs`) go that
way. What is left is buffers and textures that only shaders write (`passes.rs`, `rays.rs`, what the lamps' shadows remember), which are none of these, and
copies that prove a program (`prove.rs`). Nobody sets the priority of a single target or takes one from the card; whoever begins to has to name its heap,
for Direct3D refuses placed resources there.

### What the processor reads

The game's code reads a few textures the card draws (the exposure, what lies under the crosshair, a map's tiles, the water's heights). Those it lays out in
plain rows (word 11 of the description is `0x100`), one level and one slice; 68 at the beach. At the end of a frame in which the card wrote one, its rows
are copied to where the title expects them, over the bus into its own memory (`Tex::in_place`, `Recorder::rows_in_place`).

But plain rows do not say that the processor reads them. Of 29 copies and 9.2 MiB a frame (0.40 ms) eight with 6.25 MiB were the working textures of the
water's simulation, 512x512 and 256x256 in the formats 16 and 41, which only the card uses. So a copy is made only if the title can have the address
(`asked.rs`, `resources::Way`): it gave the memory itself, or it asked the texture's object where that lies (`0x58`), or it locked the texture (`0x40`).
Where the engine takes the memory while it makes the object, the address is written down nowhere, and every way to it leads through our object. This is
told behind the two calls of the engine's function for it (`0x193de10`), which are compared with the bytes expected; if they are others, every texture
counts as known, and all are copied.

* The mark lies in the object: it is there before the texture of ours is, and gone with the object, whoever has its place next.
* The first 64 copies of a texture are made though nobody asked. Who has it made and looks some frames later finds what he always did.
* What was left out is remembered. If somebody asks later, it is copied at the next frame's end (one more, if it was written on the compute queue).
* What we ask ourselves to make a view (`resources::lies_at`) does not count.

The log says of each such texture once how the title came by its address, or that it is left out from now on (`rows for the title's processor`),
and the line `textures:` how many copies there were in a frame, and how many were left out.

What a list of a compute queue wrote (asynchronous compute is on) is not left for the frame's end, which is on another queue: the list brings it itself.
Over the bus that takes 0.17 ms at the end of a list of 0.8, while the graphics queue stands and waits for the word behind it. So the list only puts the
rows aside in the card's memory (`shelf.rs`, a ring of 16 MiB; 0.07 ms), and a list behind the word takes them on (`Recorder::bring_rows`, `Order::Late`). Nobody on
the card waits for that one, and the engine hears of the batch only when it is through too, so the title finds the rows no later than it is told.
A texture that is written twice in a frame goes there with its lists from then on: what is behind a word could come after what a later list of another
queue brought. The one time that is noticed it goes there once more. `LARP_PC_RENDER_ROWS_LATE=0`: in front of the word, as before.

Items of the engine's that read a level of any other texture are copied into a block of the title's when the engine asks (`copy_item`). The title reads
either a frame or more later, without a fence.

Buffers it reads come in rings of three: the card writes one, the engine notes the frame (`+53f1950`), and looks into it some frames later. Where the
title's own memory is shown to the card there is nothing to do. A buffer of such a ring that has memory of the card's instead is copied right behind
the note, and its bytes go to the title's memory when the card is through with that list (`rings.rs`; the line of the buffers counts them). The bounds
of the particles' emitters are the card's on purpose (`rings::alone`): programs write them with atomics, seven for each particle, and over the bus
that took 660814153af43185 ten times as long (0.30 to 0.55 ms in a storm; 0.033 to 0.043 since). So is the list
of what the reflections' rays hit (8192 of 8 bytes), written once for each hit: 6d7fe7745ab9c6d8 took 2.5 to 2.8 ms over the bus with Max Ray Tracing in
front of a door of glass, with dropouts of Dolby Atmos over HDMI, and 0.4 to 0.5 since, with none (an RTX 5090).

## The files' textures

`files.rs` (the books), `files_card.rs` (memory, textures, the queue that copies), `files_tiles.rs` (how a texture lies in its bytes).

The engine streams a texture's levels by itself: it decides which it wants, asks its storage queue for their bytes, and writes the views. The
functions in which it took, grew and gave back their memory are replaced for good (`engine/textures.rs`), so there is no console memory for
them on the PC: where the engine kept an address it has a **handle** (`handles.rs`), which they put where the engine's own
streaming put an address.

| | |
|---|---|
| whole | all levels from one on, read as one piece; a texture that gets finer gets a new handle |
| in place | grows and shrinks under the same handle, one read for the new levels, or one for each level and slice |
| loaded | came whole with its resource; the title's memory is free as soon as the handle is there |

A handle has a row of **changes**: the levels it is to have next. The way of one:

1. Its reads land in ordinary memory of ours (`Blocks`). Requests come in any order and may overlap; bytes are counted once.
2. The thread that brings a read's last byte finds the levels that lie whole in it and lays their tiles out in rows (`Read::lay`, about 2 GB/s for
   each thread), in buffers the card can read.
3. When all reads of a change are there, and it is the handle's oldest, it is completed: a texture for exactly these levels, filled with the rows
   and with the levels the older texture has. If a read failed, or levels in between never came, the older one stays. What is whole is never given
   up for something that is not.
4. The thread `pc-files` makes the texture and sends the copies to a **copy queue** of its own. When that has passed its fence, the slots that show
   the handle are written anew (`Shows::arrived`). No list of the frame waits for it, and no slot shows a texture that is not finished.
   It, the two threads `pc-loads` and the one that maps memory stand above normal priority: the engine's workers spin while they wait, and where
   there are more of them than processors, a thread of their rank stands aside for up to 90 ms while a frame waits for it.
   `LARP_PC_TEX_THREADS_FIRST=0` leaves the two threads `pc-loads` at normal priority. The one that maps memory has a higher priority of its own.

Such a texture is written by nobody once it can be seen. It lies in the layout COMMON for good: no barriers.

**A frame makes only so much, but nothing waits long.** When the camera turns, hundreds of textures come at once. In the world the thread spends 4 ms a
frame on making new ones (`LARP_PC_FILE_NEW_MS`), and what somebody waits for goes at once. A stream that goes on must not be held back so: while one
drives fast 3,000 come in a second. What waits keeps its rows in the 16 buffers for them (256 MiB, about 3,800 textures). When those are full, the threads
that read the game's files and the two `pc-loads` stand still, a frame waits 50 ms for each texture they should have brought, and longer frames let less
go. v1.0.0 did that: it counted finer levels as well, at most 128 textures in a frame. So what has waited for 100 ms goes, and so does everything when
somebody waits for such a buffer; after that nothing is held until there was less than a frame may make for half a second (`Pace::relieve`).
`LARP_PC_TURN_SMOOTH=1` counts finer levels and copies too, with the same end to waiting. `=0` only counts new ones, and lets them wait for as many
frames as it takes. In the log's line of the files' textures "waits for room" is 0 as a rule; "times too much waited for a later frame" says how often
something was let go.
Nor does the copy queue have any (`eh_repairs.rs`, after EngineHook). A texture that gets finer copies the levels it has out of the older one, and that
may have been filled a moment ago: a list ends where its next job needs what the same list fills, and between two calls of `ExecuteCommandLists` on one
queue the card finishes and flushes everything. Jobs are put in an order that needs the fewest lists; those of one handle keep theirs. Other projects
saw AMD's copy engine hang at barriers there (not seen here). On an RTX 4080 a list of 64 such textures takes the copy queue 0.09 ms instead of 0.20;
the frame's own queues have none of these barriers, so this is no frame rate. A list more costs `pc-files` some 0.05 ms.
`LARP_PC_EH_REPAIRS=0`: one list, with a barrier in front of every such texture.

**Work that is done only once** must not find a texture that is still on its way. The engine copies tiles of a map out of a texture it has just
loaded, once, and lets go of it; on the console the bytes are there by then. A tile copied from nothing stays empty (a patch of the sea was
missing at the beach, in two visits of ten). So a slot says that something is coming (`Views::is_coming`), and a draw or dispatch that is about to
read it waits (`Views::bring`), up to 50 ms, for one that is on its way; never for one that is not there at all.
`LARP_PC_RENDER_LATE_FILES=<ms>` makes all of them late, to see what depends on it.

Whole textures nobody shows any more are kept by their name in the files and their first level, for as long as Windows says the card has room (1 GB is left
to everybody else), the oldest go first. When the engine wants one again nothing is read. On a card that gives more than 12 GiB, as many are kept as
leave 2,560 MiB of it free, 320 MiB at the least and 1,536 at the most, and what is kept is not counted against itself (`LARP_PC_KEPT_BY_ROOM=0`: a fixed
768 MiB under 18 GiB, and 320 MiB at once where less than 2,560 MiB are free).
An experiment for cards with memory to spare: `LARP_PC_KEPT_ROOMY=1` lets a card that gives 10 GiB or more keep up to 2,560 MiB of them (a card of
12 GB keeps 320 MiB otherwise), bounded as before by what is left to everybody else, and not while the card is tight or short.

Memory comes in nominal heaps of 32 MiB, dealt out in steps of 64 KiB; textures eligible for the small alignment come from heaps of 4 MiB in steps of 4 KiB. A texture larger than its nominal heap gets a heap of its own size. The
first heap with room is taken, so that the last ones run empty and go. When the card is short of memory, and when many heaps have holes, the textures that are
left in the emptiest move together: each is copied into a new place, its slots change over, and the old one goes when the last list that read it
is done. (A trip into the rain went 824 MB over the card's memory before, 52 MB with it.)

For file textures, `tex_fast_eh.rs` keeps up to two immutable allocation answers in each of 1,024 buckets (176 KiB per card on x64).
A hit compares every field of `D3D12_RESOURCE_DESC1`, including the requested alignment. Misses and full buckets go through the existing
allocation cache. Failed queries are retried. Only sizes and alignments are reused. Heap selection, resource creation, view updates and
fence ordering are unchanged.
`LARP_PC_TEX_FAST_EH=0` or `off` selects the original lookup. `LARP_PC_STREAM_OPT=0` disables both caches. Both paths count hits in the
same `allocation queries reused` total.

From `native/`, run `cargo test -p tequila-pc --lib --config 'profile.test.package.tequila-pc.opt-level=3' render::tex_fast_eh:: -- --test-threads=1 --include-ignored --nocapture`
to compare warm lookups and cold starts on WARP. The measurement covers allocation metadata only. The original target texture tests and
tracing now use `render::textures_impl`. Callers still use `render::textures`.

For an isolated experiment, set `LARP_PC_FILES_CARD_HEAP_MIB=16` before starting the Native Renderer. The value is read once when the files' card is
created; absent, invalid and other values keep the normal 32 MiB size. Small heaps, staging buffers, texture quality and the conservative recovery
headroom do not change. Compare identical workloads before choosing a heap size: more, smaller heaps can also cost memory and CPU time.

`LARP_PC_FILES_CARD_HEAP_TRACE=1` writes a bounded prefix of successful placement and return events to the info log. Sequence numbers, heap-local
offsets and sizes identify allocation lifetimes without title addresses. Failed/no-placement requests and actual empty-heap reclamation are not
recorded; this stream alone is not an exact allocator replay or GPU-residency measurement. Run tracing separately from performance benchmarks,
since logging can add work to the streaming thread. During periodic cleanup the worker writes a `snapshot` after draining new events, and once
when truncation is first observed. For a replayable prefix, choose a snapshot with `truncated=false`, require `recorded=seen` and every sequence
number from zero through `recorded - 1` before the marker. It covers only that point in the capture, not subsequent events or the full session.
At most 16,384 events are recorded; a truncated snapshot reports how many were seen when sampled, not all their details. An optional end marker
with `complete=true` and no gaps covers the card's entire lifetime. Normal process exit need not drop the streaming worker's card, so a missing end
marker is expected; ignore unmarked trailing events when using a snapshot.

**How fast textures go to the card** can be set for one's own PC. Unset, nothing changes. Both take whole MiB from 4 to 256 (a number outside
counts as the nearer end, anything else as unset) and are read when the files' card is created, so set them before starting the Native Renderer.

| | unset | what |
|---|---|---|
| `LARP_PC_FILE_FINER_MIB` | 48 | bytes of rows in one frame for textures that are shown already and become finer |
| `LARP_PC_FILE_AT_ONCE_MIB` | 64 | bytes of rows in one copy list |

A larger value counts only while neither video memory nor slow frames press (`pressure.rs`); under pressure the budgets are what they would be
unset. A lower one always holds. Textures somebody waits for go regardless, and a level larger than the frame's budget still goes first. More can
bring detail sooner at the price of longer or uneven frames: compare the same drive before keeping a value.

The log's line "PC renderer: file streaming:" says what counts of these two, of `LARP_PC_STUTTER_GUARD` and of `LARP_PC_FILE_NEW_MS` (the
milliseconds a frame has in the world to make new textures; 0: no limit).

**Nobody hands a slot what it is to show.** A slot hears "look again" and looks itself, under its own lock (`Shows::arrived`, `awaited`: they get a
function to ask, not an answer). Two threads that each carry an answer of their own time to a slot may arrive in the wrong order: the older one stood
there for good, and draws waited 50 ms for something that had come.

Textures of the game's that lie in its own memory at a plain address (about ten in a frame) are read from there by the same books: when the engine makes
an object there, when it closes a lock it wrote through, when its film player has a picture ready, and now and then, for what nobody says.

## A limit for the card's memory

By itself the renderer goes by what Windows gives the game of the card's memory, and keeps a part of that free (`limit::margin`, `RESERVE`). `limit.rs` takes
less than that as the whole: `LARP_CARD_BUDGET_MB`, or the menu's "Video memory limit" while the game runs. Everything that asks how much there is goes
by it: whether a card counts as a small one (at the start only), when textures of the files are taken away, the figures, the log.

A card of 6 GB counts as one with 5,632 MiB, though Windows gives about 5,150, and its margins are 512 MiB (768 with generated pictures) instead of 768
and 1,024: the game needs 5.0 to 5.6 GiB there. That ends for 30 seconds when Windows puts some of ours away (`strayed.rs`), and while it gives less than
5 GiB. The player's own limit still holds. `LARP_PC_VRAM_6GB_OPT=0`: as other cards.

**Cold buffer heaps.** On single-node discrete Windows cards above the 6 GiB tier, `vram_tune_eh.rs` reuses the frame's effective DXGI LOCAL
budget and the NON_LOCAL samples already taken for the panel, log and residency counters. Shared usage includes title memory mapped in place,
upload buffers and driver allocations. A large shared total alone cannot identify a spill. The renderer uses the fresh estimate from
`strayed.rs` for demotions. Those bytes are already charged to LOCAL.

Once the world has drawn, empty heaps can go back after two seconds when local headroom falls below one eighth of the effective budget,
bounded to 1,024–1,536 MiB plus 256 MiB with frame generation. That becomes one second if at least 64 MiB has moved out and less than 2 GiB
is free locally, or if the renderer has used shared fallback and less than 512 MiB remains in the shared budget. The ordinary rules apply if
the NON_LOCAL reading is missing, more than four seconds old or has a zero budget. `LARP_PC_VRAM_TUNE_EH=0` or `off` disables this policy.

The extra checks admit at most eight cold entries per frame across buffer and ray heaps. The normal reserve, six-frame retirement and mapper
fences still apply. Releasing a staged buffer heap also releases its CPU-visible staging allocation. File texture uploads, mip levels, active
effects and the existing emergency trim thresholds are unchanged.

`LARP_RRB=1` (the menu's "Reverse ReBAR") is for a card that is too small for the textures of the files: when there is no more room, further heaps for
them are made in the PC's memory, where the card reads them over the bus, instead of taking textures away. Only these textures go there: the card
only samples them, and they are far more than anything else. As soon as there is room on the card for a heap, and 512 MiB beside it, one of those outside
gives its textures back and they come again into the card. 2 GiB of the PC's memory stay free. The log's line of the files' textures ends with
"N MiB of heaps beside the card". What it costs in frames is not measured.

The engine's buffers are another matter (`space.rs`, `LocalRoom`). On a card of 8 GiB or less, new heaps for them go into the PC's memory only when the
card has no room that is safe to take: the card reads a buffer outside over the bus in every frame that draws with it, and the buffer stays outside until
the engine lets it go, long after there is room again. What has to be left under the card's limit, with all heaps counted that were made since the last
look, is what the card lost within five seconds at the most in the last minute (`limit.rs`, `Falls`: by what the game took and by what Windows took back
of what it gives): between 384 and 768 MiB, and 768 while loading, for 15 seconds after, and after memory was refused or moved out by Windows. While either
of the last two lasts there is no room at all. A card of 6 GB always keeps 512 MiB of the 5.5 GiB it counts as, which is just below what Windows gives it.
While there is room, heaps and copy destinations are made ahead though the card is short, so that the recording threads need not make them.
`LARP_PC_SPACE_SPILL_UNDER_MB` is a fixed number in its place (from 1536 on: outside whenever the card is short; on a card of 6 GB no less than 512),
`LARP_PC_SPACE_SPILL=0`: never. The log's line of the space says how much is outside, and how much is to be left.

`LARP_PC_SPILL_FREE_MB` is how much of the limit new file textures leave free on the card before they go beside it (unset or 0: a tenth of the
limit, 512 MiB at the least). A smaller reserve holds more textures on a full 8 GB card, and leaves less for what comes at once.

### Local residency and texture pressure

Windows can move a local heap into system RAM while DXGI still charges it to the local budget. The DXGI figure beside the card also includes
intentional allocations such as uploads. To distinguish them, the frame log adds `WDDM` figures in MiB. Resident means the process's local
request less demotions across all five priority classes. The adapter total includes other processes. The `space:` line separately counts
buffers that the renderer explicitly placed in system RAM. The slower performance-counter estimate in `strayed.rs` still drives texture recovery.

At frame end, at most once every 50 ms, `residency.rs` asks `D3DKMTQueryStatistics` for the process and adapter local segment groups.
`governor.rs` estimates what fits as 95% of dedicated memory less other processes' resident bytes, bounded by the effective budget above.
The 5% allowance for fragmentation is a heuristic from LarpSandwich Native. Free space accounts for our whole request, including what must
come back to the card, or DXGI usage if higher. This estimate never raises the player's limit.

The file worker checks upload bursts with 960 MiB in reserve, 640 MiB below 7 GiB and 1,536 MiB from 10 to under 14 GiB.
On that last group the governor uses 1,024 MiB for cache pressure. This keeps the early check for scene changes without forcing
the cache to give up every unused mip as soon as free space falls below the 1,536 MiB frame generation reserve.

Below the cache reserve the governor tightens unused mip retention, heap reclamation and compaction, and suspends the automatic
boost to mip upgrades. At least 8 MiB demoted also triggers this policy while free space is below the reserve plus 256 MiB.
After 750 ms at or above that margin the governor releases pressure even if Windows still reports demotions. Independently,
idle buffer and ray heaps are released early below 400 MiB free or with at least 32 MiB demoted, until at least 750 MiB are
free and demotions fall below 32 MiB. The DXGI checks, texture detail, Ray Reconstruction and `LocalRoom` budget are unchanged.

Set `LARP_MEMORY_GOVERNOR_FIX=0` before launch to restore the original cache reserves and count demotions at any free space.
Set `LARP_MEMORY_GOVERNOR=watch` to keep the queries, the log's line and the search for stray upload heaps, without the additional pressure rules.
Set `LARP_MEMORY_GOVERNOR=0` or `off` before launch to disable both kernel queries and the additional pressure rules. Wine, unified memory,
multi-node devices and unavailable or inconsistent counters retain the existing DXGI policy. A failed kernel call backs off for 30 seconds.

The usage tiers of `pressure.rs` (`LARP_VRAM_GUARD=0`: none) are another matter, and count towards "trimmed under pressure" in the log as well. By the share of
the budget in use they cut the unused mips to 48 MiB (tier 2, from 85 % on) and 16 MiB (tier 3, from 92 % on). Cards of 10 GiB and more keep to the limits
above in tier 2: 85 % of 14 GiB leave 2 GiB free, and cut there the cache was emptied and filled in turns while neither DXGI nor the governor saw pressure.

## Views

`views.rs`. The engine names a view by its number in one heap of its own; slot `n` of the card's heap is view `n`, written when the engine writes
the view's record. Programs read a table of words, one for each entry: the slot, or the short address of constants. The words of all persistent
views lie in the engine's order, so its ready tables need no copy at all. A table the engine puts together for a draw is a run of words of ours.

| slots | what |
|---|---|
| 0 .. 606,781 | the engine's persistent views |
| 606,782 | nothing (null) |
| 606,783 | the arena, raw |
| 606,784 .. +3 | tables, shifts, null, strides: the table every root signature has |
| behind | a ring for the views made for one draw |

A raw view on the PC begins at a multiple of 16 bytes; the rest is a shift, which stands in the word of a table and in `t253`.

**Wine and Proton.** With vkd3d-proton a list can still read a shader-visible descriptor through
`VK_EXT_descriptor_buffer` after the CPU starts preparing another frame. Native rotates the view and sampler heaps over six
counted frames. A replacement or clear updates the current heap immediately. Older lists keep their bound heap and the same slot
numbers. Before a heap returns, changed persistent slots are copied from the plain heap and its samplers are refreshed.
This takes five additional visible heap pairs. Native Windows uses one pair by default.

### Streamed mip transitions

When a persistent view changes resolution, Native eases the change over 250 ms at a constant rate in mip levels
(`render/fade.rs`). The file path hash and texture index must match, even when the engine replaces a whole handle.
Only block-compressed 2D views and arrays with matching format, mapping, slices and final mip qualify. The finer range
must contain at least four levels. A new picture appears immediately. Mesh distances and streaming requests are unchanged.

For an upgrade, the new texture starts at the old level. For a downgrade, the old texture stays visible until it reaches
the new level. A reversal starts from the current fractional level. The shader-visible SRV starts at the finest whole
mip in use so `Load`, `Gather` and `GetDimensions` see that mip at index zero. Between levels, `ResourceMinLODClamp`
sets the sampling limit relative to the resource. This needs no additional shader or draw. Descriptor copies use the
complete destination view from the plain heap. Named reads finish the transition and suppress another for 120 frames.

Up to 512 slots can fade at once. Downgrades may hold up to 256 MiB of outgoing allocations, or 32 MiB when
`card::short()` signals memory pressure. Excess changes take effect immediately. The usual six-frame retirement
period still applies after the last use. Set `LARP_PC_TEXTURE_FADE=0` or `off` before startup to disable transitions.

### Records

The engine keeps a record of 32 bytes for each view and has its device write it (`Writer`). Ours (`records.rs`) are a tag, the kind of view, and all
that a view needs, with nothing to look up elsewhere. Copies of a record are as good as the record. The functions in place of the title's
streaming write views of handles without a device; they come to the same `Writer` (`pc_interop::own_views`).

**A record outlives what it is of.** The engine keeps copies in its ready tables and never says that one is old. On the console such a record shows whatever
is in the memory by then, which does no harm. Ours name the object, whose address is used again, so a record says which of the objects at that address it
means (`resources::Name`: 16 bits that count them). One that is gone shows nothing. (When a setting makes the engine set up its pictures anew, some
2,300 records of that kind are read in a second. Before they had the count, one of a stencil came upon a buffer, and the card's device was gone.)

**No view reaches the card that it could not make**, for it answers with the loss of the device: a texture is asked for its dimensions, levels, slices and
formats first (`Tex::view`, `Tex::target_view`, for the files' textures `files_card.rs`), and the card for the formats it reads buffers in.

**Places of single views go back late** (`given_back.rs`). The engine takes them from a list of free places and gives one back while lists that read it are
still on their way; on the console a counter of the queue holds it. Ours keeps what was given back for as many frames as the card may be behind and
then puts it on the engine's list: 1.3 million in five and a half minutes of driving between two places, at most 38,330 held at a time.

### Copies of records

**A persistent view is always in the slot with its place's number.** Many programs index the heap by such numbers out of the game's data, so nothing may
stand elsewhere, and nothing else may stand there.

The engine fills its ready tables with copies of persistent records. A place of a table need not have a view of its own then: it may **borrow** the slot of
the place it was copied from (`places.rs`). But the engine also makes views in one scratch place, copies them and uses the scratch place again. So a
borrower keeps to the slot only for as long as the view in it is made from the very words the borrower holds; it gets a view of its own before the
lender's slot is written with other words. Nobody borrows from a place that changed within the last 120 frames. (Without this rule a table named
whatever the scratch place held last: the sky's light came out orange.)

**The shared tables are filled as a whole** (`desc_eh.rs`, `LARP_PC_DESC_EH=0`: entry by entry). 62 tables are shared by the passes of a frame, and the engine fills
each once a frame: some 4,500 entries, one in eight with a view of its own. Its function (`0x4FD29E0`) goes entry by entry through one that has the
device copy the record, and that one is listened to as well, so every entry was told to `views.rs` twice and its own view made twice, while other
recorders wait for the table (`engine/tables.rs`). In its place the records are gathered in the same order, with what still has to be brought to the
card, and handed over as one copy for each stretch of entries. A table outside the heap goes to the engine's function as before. Seen in the log:
"places of ready tables" is about as many as "entries of ready tables written", and was twice that.

The engine's fills of the draws' own tables (`0x4D9EFC0`, `0x4EEC8D0`) never run: the flushes that call them are only called by draws and dispatches, which are ours.

## Barriers

`layouts.rs`. Every texture is in the layout `COMMON` at both ends of every list of ours. In a list, three things leave it: what shaders write
(the engine says so by its barriers and by first uses), targets while they are bound, and depth. A barrier of memory waits for everything before it.
A texture's change of layout names exactly what is done in the layout it is written in (`Layout::uses`): with "anything by anybody" on both
sides such a change costs the card 2.6 us, with the use named 0.5 us, whatever else is in the call (`barriers_cost.rs` measures it). With 2,000 to
3,000 changes a frame that was 1 to 1.6 ms.

## The recorder

The `recording:` line gives the mean gap in milliseconds between the last two recording jobs to finish. `engine/order.rs` keeps both finish times in
the same atomic update, using the existing microsecond clock. Ties count as zero. Frames with fewer than two finishes contribute no sample. The gap
estimates how much sooner recording could end if only the last job finished earlier and all the others finished at the same time as before.

`recorder.rs`: one for each context of the engine. It opens a list at the first command, compares the context with what the list has, and sets
what differs. A draw waits for a pipeline that is not made yet, up to a minute (`LARP_PC_RENDER_WAIT=0` leaves it out instead): the engine draws
many things once and keeps the result, and a draw that is left out is missing for good. Only what is drawn again with each frame waits no longer than
the frame's budget (below). Where the driver has been at one pipeline for more than half a
minute, no draw waits for that one any more: it may never be done with it, and every frame would wait for it again. What cannot be drawn is counted
by reason, and the first of each reason is logged.

### Draws that are never left out

In the world, draws wait for pipelines no longer than 8 ms a frame altogether (`LARP_PIPELINE_WAIT_MS`), and what is not there then is left out until
it is. That is right for what comes again with the next frame and wrong for everything the engine draws once. It never looks whether that was drawn.
EngineHook 3.1 left such draws out, the tables of the lights among them, and walls, roads and cars stayed black until the game ended.

So `no_drop_once.rs` says which draws may be left out: those of the scene's geometry, known by the picture's own targets and its own depth
(`D32_FLOAT_S8X24_UINT`, tested). All others wait for their pipeline as they did before there was a budget, also those nobody knows. It is only looked
at when a pipeline is not there.

| may be left out | targets |
|---|---|
| what things are made of; decals on it; mirrors | `RGBA8_SRGB`, 3 `RGBA8`, `RGBA8` or `RG16F`, `RGBA8` |
| the same for foliage, far trees and terrain | `RGBA8_SRGB`, `RGBA8`, `RG16F` |
| which thing a pixel shows | `RGBA8`, `RG8` |
| depth of glass and hair ahead of them, without writing depth | `R32F`, 2 `R8` |
| glass, hair, smoke, sparks, lights' volumes, without writing depth | `RGBA16F` or `R11G11B10F` alone |

| always waits | what it would leave behind |
|---|---|
| `PS_IntegrateEnvBRDF` and its two siblings, `PS_AreaLightIlluminance`, `PS_IridescenceSpectralIntegration`, `PS_AnisotropicPhaseFunction` | the tables all light is read from: black surfaces until the game ends |
| `PS_BakeDecorations`, `PS_DecorationBlend` | a character without skin or clothes until it is loaded again |
| `PS_VirtualTextureWrite`, `PS_TrailMapPropGrassFlatten_UAV` | a page of the ground, a trail in the grass until it is made anew |
| `PS_STUDIOSHOT_...`, `PS_StudioPedTextured_Eight` | a portrait, taken once |
| shadow maps of the sun and of lamps, all with depth alone | a kept cascade without what should cast into it |
| `PS_PuddleDetect`, `PS_FlowDirection`, `PS_RainCollision`, `PS_OctaOrtho` | maps many frames work on. Nobody knows whether each draws the same part again |
| light by tiles, weathering, filters, the map, the interface | black tiles, a frame without its picture |

How it was found: the names of the title's programs (`larp-archive`), its 103,887 graphics pipelines, the 3,277 that drives through the map drew with, and
79 lists of a whole frame's draws. In none of the 79 are the tables, the bakes, the pages and the portraits, which a drive has drawn with all the
same: they are made now and then or once. Materials, foliage and glass are in all of them. 15,845 of the 103,887 may be left out, 1,312 of the 3,277
(forms for quads counted apart). The logs of players and of flights with 0.8.3-rc2 name the first 16 draws a run left out. All of those are of these
kinds but seven, of particles that start on a body (`PS_VfxVBuffer`). Nobody knows whether those come again, so they wait now.

What this does not cover: the engine draws a portrait's materials with the scene's own pipelines, into targets of the same kind. A pipeline does not tell
them apart. The context does (`at::PIPELINE_WAIT` is 1 then), and only the recorder knows it.

The line `pipelines:` of the log has how many draws waited past the budget because of this, and the first 16 are told with their programs and how long
it took. `LARP_PC_NO_DROP_ONCE=0` lets the budget apply to every draw in the world again, `LARP_PIPELINE_WAIT_MS=0` to none.

The recorders of the engine's threads share no counts: each has its own and hands them in when a list ends. Adding to a shared one from eight threads
at each draw cost a third of the frame.

Indirect draws and mesh dispatches already use the title's buffer and offset in `Recorder::indirect`. They need no staging copy or extra
transition. Only compute dispatches that need splitting or pairing use the private arguments in `parts.rs`.

At the per-instance mesh call (`+0x6b7d6`), `engine/indirect_mesh.rs` can pass a final CPU count to the same recorder through `draw_mesh`.
It reads a record only if the phase waited for the batch's owner and the address names a whole record in that batch's CPU array.
Only `(x, 1, 1)` with `1 <= x <= 65535` becomes a direct dispatch. Empty records still reach the recorder for pending state and barriers.
GPU-culled batches, rings, tessellation and any uncertain counts keep the original indirect path.

Corner cases that are the console's: rectangles are three corners (`Rectangles`), fans and quads use the engine's own index buffers, a part of
each quad of pixels is drawn by the program's own form for it (stage `Quad`).

## Pipelines before play

The interface builder and the PC preload list do different work. The builder asks the title for descriptions. Of its 50,436 distinct combinations
on the verified build, 28,781 cannot be selected by a draw. `engine/pipeline_eh.rs` skips these startup requests, allowing every alias of an
interned blend or depth handle. A mismatch at any of the builder calls leaves the original calls in place.

Automatic PC preload also proposes variants of familiar programs. For 25 exact interface shader pairs from `often.bin`, the renderer defers
combinations that write colour in a stencil-only mode or suppress colour in a colour mode. The entry retains its normal key and recipe, with
no job pending until a real request. The pipeline log counts skipped builder calls and deferred PC warmups separately. Neither count measures
draws. Explicit preload sizes, preload-all and keep-graphics still warm the requested set.

Title jobs record descriptions while Native's own workers create D3D12 states. A first draw can still wait for its state. Deferring all unseen
graphics states could exhaust the frame's draw budget and drop one-time draws. Compute, quad masks, demand priority, wait budgets and depth
ordering in the precompiled pixel shaders are unchanged.

Without filtering, the engine describes some 84,000 pipelines at startup and draws with a few thousand. The first
compile of a pipeline takes the driver 100 to 400 ms, and with `LARP_PC_RENDER_WAIT` a draw stands still that long: the first visit to a place
stuttered for half a minute. So, as other games of the PC do it, everything is compiled before play and kept:

* **`compiled.rs`: what the driver made** (its "cached blob") is kept in `pipelines/pc/` of the cache folder: `pipelines.bin` with the blobs one
  behind the other, `pipelines.list` with a line of 48 bytes for each. Both only grow, a blob first and its line behind it, so breaking off costs one
  pipeline at the most. They begin with the card, the driver's version and the build of Direct3D (the program's own, `D3D12\D3D12Core.dll`; what
  one build kept another refuses, Windows' own too): with another one both begin anew. The name of a blob is made of the
  pipeline's description, its root signature and the digests of both programs, so a changed program makes only its own pipelines compile again.
  A blob the driver refuses is counted and made anew. From disk a pipeline takes about a millisecond, but only if its other half is there, too:
* **The other half is with Windows.** The blob has the first half of the compiler's work, five sixths of it. The code the card runs is the second. The driver
  gives that to Windows, which keeps it in a folder that belongs to the path of the program (`D3DSCache\<number>` in the user's `AppData\Local`), and
  no call says whether it has one. Where it is missing, a pipeline with a blob takes 14 ms in the middle and up to 660, and for each the driver's own threads
  ("D3D Background Thread") go on for 0.28 s behind the game's back. So `finished.rs` writes down the names of those that were made in a program at this
  path (`finished-<number>.bin`, beside the blobs). It begins with the time Windows' file was made: if somebody empties the folder, as Windows
  offers when it tidies up, there is another file afterwards, and nothing counts as finished.
  The file can also stay and lack some of what it is to have. A report of 12-28 (RTX 5080, everything prepared) had 36 draws that waited for 50 ms and
  more of the driver's work, for pipelines from disk. The game counts those; six in one run, and the next step before play goes through all names once more.
  What Windows has is loaded in a millisecond or two, what it lacks is made from its first half. That is done three times at the most for each of
  Windows' files, and not within a day of the last time. Why Windows lacks them is not known.
  A run that misses six or more in between, or after the last time, writes down which ones it missed (`missed-<number>.bin`), up to 256, and the next step
  before play makes those alone. Where it misses more, Windows keeps next to nothing, and nothing is made. A thread of its own writes the list, two seconds
  behind the first new one and at the end of the game. The list goes once the names are replaced, so what fails is tried again at the next start.
* **With AMD's cards it is with the driver.** There a blob is less than a KiB (2 MiB for 3,072 of them in the log of an RX 7600, 12-28; NVIDIA's have
  32 KiB each), and what it stands for is in files of the driver's own, `AMD\DxcCache\<number>.*.parc` in the user's `AppData\Local`. The number is made
  of the name of the program's file alone, wherever it lies: `34b286d2` is `tequila.exe` (FNV-1a over its UTF-16). Whoever empties that folder, as AMD's
  settings offer, leaves Windows' file and our names as they were: everything counted as finished, and a whole session was compiled in play before
  its slow draws had the next start look. So on these cards a start looks at when the driver's files were made (`finished.rs`, `judge`). As EngineHook
  found, the driver makes them when a program opens the card and goes on in the same ones. If all of them are younger than the last name that was written
  down, or none is left where an earlier start saw some (`driver-<number>.bin` beside the names says that), they were emptied, and the step before
  play goes through all names in its usual order. One file that is as old as the names is enough to change nothing, and so is a folder that cannot be read,
  a clock that was set back, or another card, driver or file of Windows'. A driver that begins anew at every start has it done twice in a row and no more.
  The files are only looked at in the folder's listing, none is opened, and the blobs stay. `LARP_PC_DRIVER_EPOCH=0`: nobody looks. (Tested with made-up
  folders alone: nobody has emptied the cache of a real card for it yet.)
* **And Windows' file is not always at hand.** It is a database that every lookup of the driver's goes through. While the game runs the driver compiles some
  programs again by what it saw of them, and puts them in there; once a minute or so Windows works 4 MB of its journal into the file, which takes 60 to 90 ms on
  this PC's disk, and whoever looks for a program meanwhile waits that long (`D3DSCache.dll` holds a lock; seen in the stacks of the long frames of 12-23). In
  22 minutes of driving this made nearly all of the longest frames. Seven of ten programs made in that time had been drawn with before and were only not
  there. So all of those are made at the start, and stay (below). For one a draw waited 20 ms and more for, the log says how much of that its thread was at
  work: next to nothing means that it stood at that lock.

  What was tried with 568 pipelines that had been drawn with, on one thread, each time in a program at a path the driver had never seen
  (`trial.rs`, 12-23, driver 621.47):

  | | made in | the driver's own threads |
  |---|---|---|
  | with our blobs | 27.5 s | 160 s |
  | the same program started again | 0.9 s | 1.4 s |
  | with blobs taken anew when the driver was through | 26.9 s | 157 s |
  | from a library of Direct3D's (`ID3D12PipelineLibrary`) | 26.9 s | 157 s |
  | started again without the driver's own file (`NVIDIA\DXCache`) | 0.9 s | 1.4 s |
  | started again without Windows' folder | 27.3 s | 158 s |
  | started again without blobs | 118.5 s | 1.3 s |
* **`list_bias.rs`: a shadow's shape is one pipeline, whatever its depth bias.** The engine has one for each depth bias, clamp and slope it draws a shape with:
  the four of a shadow map's cascades, for each of its five sizes. That is 25,000 of the 100,914 in the list, and 1,250 shapes. Where the card and Windows
  take the three values from the list (`DynamicDepthBiasSupported`, `RSSetDepthBias`) a shape is compiled, kept and held once, without a bias and under a name
  of its own, and the recorder sets the values behind it. The picture is the same to the bit (`list_bias_tests.rs`, on the card and on the software device).
  What was kept of them before stays on disk for `LARP_PC_EH_EXTRA=0`, and the first start with this compiles the 1,250. It saves
  a first start 99 s of threads and 570 MiB of disk, and nothing in play (`list_bias_tests.rs` measures all of it).
* **`ahead.rs`: what was drawn with** is written down in `drawn.bin` when a draw first wants it, and every two minutes which of them were drawn with
  since. The next start makes the most recently used ones first, behind what draws wait for. Normally this uses up to three quarters of what may stay.
  When sharing lets the complete local draw history fit, it may use the remaining quarter too. The checks for free RAM and commit still apply.
  (The lists of the last minutes begin so that a version that does not know them passes over them. When there is too much of them, a start writes the
  file anew in the order they say.)
* **One request per pipeline state.** When the command list sets the depth bias, the first description of a shadow also covers the other biases of that
  shape. On a reference drive 4,550 descriptions needed 3,808 states, within the 4,096 limit. Fixed biases remain distinct. Both preparation and preload
  select the first request before allocating scan slots or truncating the list. Compute forms and the quad mask keep their own states. The lists, names
  and preparation markers on disk stay the same.
* **Not all stay.** The driver has 0.3 to 0.5 MB of ordinary memory for a state, none of the card's. The engine's 84,000 are out of the question, and all
  that was ever drawn with grows with every hour of play. So 4,096 stay at the most, 12,288 on a PC with 12 GB or more and 16,384 on one with
  more than 32 (`LARP_PC_RENDER_PIPELINES=<n>`; with less than 1 GiB free it is 4,096 again on a PC with 20 GB or less, beside the compute programs, which stay (`LARP_PC_KEEP_COMPUTE=0`: those go too), on others only with
  `LARP_PC_SHORTAGE=0`: those let go of mapped files instead when less than 2 GiB are free, `system/trim.rs`): once a second
  (`Pipelines::turn`, the thread `pc-pipelines`) those nobody wanted for longest go, but none that a draw wanted within the last minute. When a
  draw wants one again it is made from disk, in two thousandths of a second. On a PC with more than 20 GB what a draw ever wanted stays altogether, and only
  what was made ahead goes (`LARP_COLD_PSO_EVICT=1`: that too). The driver does not give the memory back to Windows, but takes it for the
  next ones: 4,454 pipelines made one after the other took 1.1 GB when 1,000 could stay, and all of them together 2.0 (`ahead.rs` has the test that
  measures it).
  * A draw first notes the turn in the pipeline and then looks for its state; who takes the state away takes it first and looks at the note then. So one
    of the two always sees the other. A draw that finds none asks for it behind the same lock the state is taken away under.
  * A list does not hold on to the states set in it. One that was taken away goes when the card is through with all lists begun before that
    (`Submission::through`).
* **`src/often.bin`: what others drew with.** Names of 6,403 pipelines that Tequila's and Water's own drives through the map wanted, by the
  number of runs. They are compiled right behind this PC's own `drawn.bin`, and read from disk behind it at every start. A first start prepares 99,787
  forms instead of 96,022: those that fade outside the world's own passes were left to play before.
  `ahead::tests::what_was_drawn_with_is_written_down_for_others` writes the list anew.
* **All compute programs** are made ahead on a PC with 12 GB or more, behind `drawn.bin` and before `often.bin`, those first that are often drawn with
  (`ahead::rest_of_compute`). There are 2,682, and they take longest: on a drive of three minutes 119 of the 127 pipelines that draws stood still for and
  no list had were of these. The first 3,072 pipelines come in any case, more only while 2 GiB of memory are free. When less is, the driver's own cache
  files are taken out of the process' memory first (`trim::the_drivers`), and that is looked at again (`Programs::ahead`).
* **`src/met.bin`: what others created.** The engine creates some pipelines in the middle of play that the list beside the pack does not have: in 98 on this PC
  the programs are known together (but for 3), and the state is another one (depth test, bias, blending, or the world's programs into one target). A draw
  wants such a one in the same frame, and it is a compile: 77 to 500 ms each in a player's log of 12-27, two in one second. So 118 of them from four
  folders of runs are compiled before play, too (`created::tests::what_was_created_is_written_down_for_others`), and one that no list has goes before all
  that is made ahead ([`Pipelines::prepare_next`]).
* **`created.rs`: what is created is written down once each.** For its 84,000 pipelines the engine names some 170,000 programs, of which 19,000 are different,
  and each was summed with BLAKE3 every time, on the engine's threads that load. Now a sum is kept under the program's bytes: 128 bits of all of them (two
  rounds of AES each), the compiler's own digest and the length. That key is made anew from the code at every call, never from its address, and nothing of it
  is kept on disk: so there is no sum that could be out of date, neither after an update nor with a mod's program in the place of the game's. The words are
  written where they stay, instead of each part apart, and a list on disk is counted before it is read, so that its pipelines are not moved fifteen times as it grows.
  All that Classic kept of its starts (88,553 pipelines, 649 MB of code with what repeats) takes 211 ms instead of 524, and comes out the same byte for byte; a
  list of as many is read in 49 ms instead of 74 (the least of seven, i9-12900K with other work beside it, `a_whole_start_is_written_down_the_same_and_sooner`).
  Most of the rest is the first sum of each program. That is the processor's time: how much sooner a game is there has not been measured.
  `LARP_PC_CREATED_CACHE=0`: every program is summed each time, and parts and lists take their room bit by bit, as before.
* **`preload.rs`: the rest of what may stay is filled while the game loads.** What lists name is some 5,300 of 114,000. For the rest a draw waits 4 to 8 ms
  from disk, and longer when Windows is at its file, each for itself: a street full of them is a second. So on a PC with 20 GB or more the places that are left
  are filled when nothing was missing before play: the compute pipelines first (of 3,670 that no list had, two other drives wanted 837), then what is
  made of programs something was drawn with. Never more than there is memory for: 0.5 MB each of what is free at the start, less 14 GB for the game.
  It pauses while somebody plays, and goes on at a loading screen or in the pause menu.
  All of them would be 15 to 48 GB: 4,040 states that were drawn with took 1,728 MB, and 12,000 of which most were only made 2,562 (RTX 4080, driver
  32.0.16.2114). The 6,727 of those that no list names were there after 2.8 s on eight threads.
  `what_a_fuller_start_would_have_had` and `what_a_fuller_start_costs` (`ahead.rs`) measure both.
  * **What play asks for itself is there, too.** As soon as something is drawn whole, play asks for the form with the quad mask that it fades with
    (`Programs::described`), on a PC with 20 GB or more, and one thread makes those behind the game. None of them was among what is filled: they stood
    behind all that shares a program with what was drawn with. In 84 saved benchmark runs of 0.8.1 to 0.8.3-rc2 (64 GB, everything on disk, some 4,500 drawn
    with before) play made 154 pipelines in a drive through the city and 113 where nothing moved (the middle ones), in 1.6 and 1.3 s of that thread, nearly half
    of them in the first two seconds of the world. What was drawn with there names 655 whole forms that may fade, and for 223 the start lacked the other one
    (`what_play_asks_for_that_a_start_has`). So up to 512 forms that fade of what lists name come first, those of what was drawn with last in front, and
    besides: nothing likely goes for them, and they take places that are kept for play. None of the 223 is missing then; what play would not have asked for
    is some 30 MB. With only the first 3,000 of the 4,550 known, 12 forms that fade of the others are missing instead of 67, and 85 whole ones instead
    of 92. Draws hardly waited before (28 ms in the worst of those runs, not at all in 76), so this is no gain of frames to be seen, only work that is done
    before play and not in it. Not measured in the game yet.
    `LARP_PC_PSO_USED_FIRST=0`: they are left to play. (After EngineHook's `used_first.rs`, which makes the forms a draw will ask for with what was drawn with.)
* **The compute programs come first** (2,682, about 40 % of the work): the engine wants them one after the other while it enters the world, up to five
  seconds each. "Play now" therefore waits until these are done. If nothing could be prepared, the game compiles them side by side as soon as it starts.
* **`prepare.rs`: the step before play.** What is kept is of use to one driver only, so a first start and every new driver leave nothing. The start then has
  everything compiled that the engine is known to create, and shows a window (`panels/waiting.rs`): how far it is, how long that takes, and "Play now" for
  whoever does not want to wait. What is done by then stays, and the next start goes on there.
  * Whether something is missing takes two seconds to find out (the lists have 111,000 pipelines, and each asks for its programs in the pack). From a hard
    disk it was 36, so the pack is read ahead there, in order: 6. Once nothing is missing, `ready-<number>.bin` says so (a number for each path the program
    was started from), with a name made of the card, its driver, the build of Direct3D, the pack and the lists, this program's own programs in the
    place of the pack's (a new version with others would otherwise compile them in play), how long the list of what is kept was, and
    which file Windows had its half in. With that a start looks at six files.
  * Another process compiles: this program once more, from the same place, because of Windows' half. So what the compiler takes of memory goes with it. It
    runs below normal priority, on all of the processor's threads but two. The two share a page of memory: how many are done of how many, whether the game
    wants to begin, and at the end which files the driver and Windows have something of it in. If the game goes, the other one does, too, and one that
    gives no sign of life for two minutes before it has said how much there is to do is ended.
  * **Another driver or build of Direct3D** has no use for the blobs, and the files begin anew. Under Wine the build of Direct3D is vkd3d-proton's, which
    changes with Proton and goes back with it: there the store before is put aside (`pipelines-<head>.bin` and `.list`) and taken back when its head
    returns. One is kept, or `LARP_PC_RENDER_SHELVES=<n>` (0: none, as on Windows).
  * **When the driver's compiler crashes** it takes that process with it (`broken.rs`). What is written by then stays. In the shared page each thread also
    notes the name of what it compiles, and that outlives the process; so whoever started it starts another, which first makes what was in hand then,
    one at a time. A pipeline it crashes on alone, too, goes on a list, `broken.txt` beside the blobs, with its name and programs, and the log says so. What is on the list
    is not compiled, here or in play: what draws or computes with it is left out, as with one the driver refuses. The names are those of the
    blobs and the list begins with the same card, driver and build of Direct3D, so with another driver or another program everything is tried again.
    So that no PC stands still over such a program even once, the process looks at its own memory ten times a second (`filling.rs`). With 16 GB, or with
    half of the PC's while less than an eighth of that is free (or Windows has less than 2 GB left to give), it ends itself with Windows' error for no memory.
    That counts as a crash: what was in hand is made alone, and what takes as much again alone goes on the list. (4,000 pipelines on 14 threads: 1.2 GB at
    the most, no more at the end than after the first thousand.) What is first compiled in play or beside it, after "Play now", has no such guard.
    After 30 crashes, or three in a row that brought nothing, it is over, and the next start goes on there. Only an end by an error of
    Windows' (0xc...) is a crash; one that was ended from outside is none.
  * **When the driver refuses everything** the process ends itself at once and nobody starts another. Two PCs of 12-30 (RTX 5070, 621.47) had each new
    pipeline refused for want of memory (`E_OUTOFMEMORY`) with 11 and 94 GB to give. Each left some 10 MiB behind, so the process came to 16 GB in half a
    minute, ended for that, and the next one heard the same: 30 times, 18 minutes in one of them, for nothing. On one of the PCs a clean installation of
    the driver and an empty shader cache ended it. Now 128 that were refused so, with none made and at least 4 GB left, are enough. The end is the
    driver's own answer (`0x8007000E`), and the step says what to do.
  * How far it is goes by what is left to do and not by how many: a pipeline whose two programs the driver has just had takes it 3 ms, the first of a pair
    220 on average and one of the large programs of compute 15 seconds. The driver's time goes with the length of a program's code
    (`Pipelines::work`: so many milliseconds for each KiB, by kind), and what is expected this way was within 5 % of what it took.
  * Where there is no list at all (a build of `darner.exe` without one, below), the pipelines of compute are compiled, for each is a program of the pack and nothing else (`alone`): 2,682, the very
    ones the engine creates. By `Pipelines::work` that is 2,909 s of a thread, 860 of them take more than a second each and have 83 % of it; on 14 threads
    some three and a half minutes. In a first session up to the world (12-23) they were 85 % of what was drawn with. What draws has a state besides its
    programs, which only the engine says: that is still compiled when it is first drawn with. Such a step never says that nothing is missing.
  * With less than a minute of one thread's work missing there is no window, unless it takes longer than six seconds. What this PC's own list has (below)
    is compiled beside the game, a few after each run.
  * The window stays until the game's own is in front: otherwise Windows gives the foreground to another program, and the game begins behind that one.
  * `LARP_PC_RENDER_COMPILE=<threads>` (1: all of the processor's but two) starts a process that only does this and ends, by hand as well.
    `LARP_PC_RENDER_PREPARE=0`: the start does not look.
  * **What is left after "Play now" can go on beside the game** (`prepare.rs`, `beside_play`), as in the classic version. It is **off** until a session
    has shown what it costs the game; `LARP_PC_RENDER_REST=2` turns it on. Without it the other process ends, and of the rest a draw has to want each one,
    or the next start goes on with it. The game's own process does it, on as many threads as asked for (the classic version takes two), below normal
    priority and on the processors the game leaves free. It begins when all that the start itself asks for is made, and waits before each
    pipeline while a draw or the start wants any other, or while the PC has less than 3 GB of memory left. What was drawn with goes first, then what is made
    of programs something was drawn with. Each is written to disk and let go: a draw has it from there in some milliseconds. The log says how many are left
    when it begins, every five minutes how far it is, and when it is through; whatever is left then, the next start goes on with.
    It does not begin where the other process failed or stood still, because the same would happen to the game.
    `LARP_PC_RENDER_REST=<threads>`: so many, also where the start does not look; `0` or unset: none.
  * **States that take long to set** (tried and left out, 12-24). The first time a state is set the driver finishes something, on the thread that records.
    Outside the game setting it once before, in a list that is never sent, takes that away (`what_the_first_set_of_a_state_costs`, 900 pipelines, all from
    disk, one thread): 450 first sets took 31 ms in all and 450 that had been set aside before 1 to 2 ms, also in a list of compute. In the game it did
    not help: the threads that make pipelines ahead set 4,998 of 5,000 aside, and 111 first sets still took a millisecond or more (246 ms in all, every one
    of a state set aside), against 122 (258 ms) without (one pair of drives). It cost 43 MiB of ordinary memory for 450 states. So it is not built in.
    What those drives showed: of 538 sets of a millisecond and more (1.3 s in all, on eight threads) 416 were of states set before, 406 of them of mesh
    pipelines, most of them once in the state's life after some 20 sets, and in bursts when the world appears and when play begins. Nothing was new around
    409 of them (formats and sizes of the targets, topology, root signature). At the most they held groups of lists up by 0.4 s in 100 s, one by 14 to
    26 ms. First sets on one thread hold up first sets on another, never sets of what was set before (`what_holds_up_a_set_on_another_thread`); threads
    that make pipelines do not make the longest longer. Why the driver takes long a second time is open. The log tells of the first 500 long calls alone:
    a whole drive has more.

  `render.pipelines` is made on the player's PC at a start (`darner pipeline-list <out>` by hand): from the list `darner.exe` carries and those the runs
  here wrote. The one it carries is handed in when it is built (`DARNER_NATIVE_LIST`) and has the hashes of the programs and the states the engine draws
  with, no program. `darner pipeline-list <out> --carry --from <list>` makes it: each pipeline once, sorted, all padding nought. It has 99,168, and all of
  the 83,498 that the engine created in a run here (12-24). In a build without it the game has to have been in its world once; until then only the
  pipelines of compute are compiled before play. A run lists the shadow maps' pipelines of one map size alone.
  (What was met since that list was made is in `apps/larp/src/native/more.pipelines`, and `build.rs` puts it into the list handed in. In six sessions on
  record with a finished preparation 87 pipelines were compiled in play, and 84 of them were in no list; one picture stood for 2 s. A PC writes what
  it meets into `cache\pipelines\pc\created.bin`: `--carry` makes a new `more.pipelines` of such files and the old one.) The
  engine multiplies the clamp and slope of their depth bias, four values each, by 1024 / the size, and the command makes the other sizes' pipelines with
  the values and sizes it reads from the player's `game_scarlett_master.exe` (one known build). Measured on 12-23: one run's list of 83,506 became one with
  98,506 of the ready file's 99,168 (`--against <list>` counts them), and 5,000 for maps of 4096 that the ready file does not have.

  Known is what this PC saw (`created-pipelines.bin`, which grows with every run) and what any run saw (`<name of the pack>.pipelines` beside
  the pack, in the same format). It takes both: the engine makes nearly all of its pipelines while it starts, but some only where it needs
  them. A trip over the whole map met seven that a list of 83,600 did not have; the lists of four caches together have 99,168. In order of how much
  they are wanted: what was drawn with, what shares its programs, the rest, and at last the forms with the quad mask (what fades in or out is drawn with
  those) of every kind that was ever drawn with it, and of the world's passes (`ahead::WORLD`) also when nothing was drawn yet. Among those that are wanted alike, first one of each pair of programs, the largest first, and then all
  the others, which cost next to nothing by then; so no long one is left for the end, when only a few threads would have something to do. All 99,162 took
  8.5 minutes with 14 threads (on a Ryzen 7800X3D, 12-23), 3.2 GB of memory at the most and 2.2 GB on disk; breaking off and beginning again is fine.
  Six cannot be made: a pixel program without a plain form. Where the blobs are there and only Windows' half is missing (the program lies somewhere else
  now, or the folder was emptied), 111,426 took 2.9 minutes and 1.0 GB in Windows' folder.

  Making only what is likely to be drawn with is no way out: of 368 pipelines that a drive through the city met for the first time, 120 stood among the
  first 16,000 of that order and 139 among the first 64,000.

The driver keeps something of its own besides, in files that belong to the path of the program, too (`NVIDIA\DXCache`). It can be told not to
(`ShaderCacheControl`) only where Windows is set up for developers; the start's line says which (`driver.rs`). (Only the driver's own is switched off
there, never Windows' file for it. Until 12-24 both were, so in developer mode no finished code was kept and every pipeline took 35 ms in play.) It opens its file at the first pipeline it has
to compile itself, and reads it whole. With one of 4 GB, which is what compiling everything once left, the game stood still for 2.3 seconds in the
middle of play and had 3.6 GB less memory from then on; and it is of no use to us, as the table says. Hence:

* the process that compiles says at its end which files these are, and the game deletes them before the driver has opened them there;
* at every start the driver gets a small program to compile that it cannot know (`driver::wake`), so what it loads and opens, it does then.

`LARP_PC_RENDER_KEEP=0` does without all of this.

**What a start costs can be tried** (`trial.rs`): with `LARP_PC_RENDER_TRY=<folder>` the process of `LARP_PC_RENDER_COMPILE` makes pipelines as a run does
instead, and writes how long each took into `trial.csv` there, and what it could keep of them into `trial.kept`. `_MOST=<n>`: so many of those drawn with
(1,000); `_PART=<from>-<to>`: of the step's whole order, on all threads; `_FROM=<trial.kept>`: with the blobs of another trial (an empty file: with none);
`_LIBRARY=write` or a file: with a library of Direct3D's; `_WAITS=0`: ends without waiting for the driver's own threads. It says nothing true about a first
time in a program at a path that was there before.

### Outputs that nothing reads

NVIDIA's cards keep room for all that a mesh program *declares*, for every vertex and primitive it may give out, from the start of a group until its triangles
are set up. Measured on an RTX 4080: a pair of processors (38 of them) holds `49152 / (vertices × components × 4 + primitives × 3)` groups. The title's programs
declare 128 of both, so with 25 components it is three groups, from 48 on it is one, and the processors stay nearly empty while those wait for their loads.
A program of the title's writes what any of its pixel programs reads. `meshtrim.rs` takes what this pixel program does not read out of the finished
code of both, where the card then holds more groups and held fewer than eight. The other instructions stay as they are. Such a pipeline is kept
under a name of its own. `LARP_MESH_TRIM=0`: none; `all`: also those that hold more. `LARP_PC_RENDER_MESH_VERTICES=1` is for measuring only: the programs say
that they have as many triangles as vertices, so that a listing's counts tell how many vertices the groups have (the picture is nonsense).

Where that is not enough, a pair may have a form with its 16-bit values two to a dword ([MAKING_THE_PACK.md](MAKING_THE_PACK.md), "Packed pairs"), out of which
what is not read is taken as well. That is off by itself: `LARP_MESH_PACK=1` turns it on where the card holds fewer than eight groups, `all` wherever packing gives more room.

### Samplers in programs

Most of the game's programs have samplers of their own ("static" ones, in the root signature). NVIDIA's driver has a table of all different ones, in the
order it hears of them, and what it compiles has their places in that table in it. So has what we keep, and the driver takes it in the next run
whatever the places are then: the pipeline reads through other samplers, and neither an error nor the log says so. (Seen as few colours and
blotches on faces: the table the last pass looks colours up in was read without mixing. The driver's own files do not have this mistake.)

Hence `sampler_places.rs`: the 27 samplers of the game's 27,649 programs are named to the driver before anything else is made with the device, always in
one order, and stay. **The list may only grow at its end.** A pipeline with a sampler that is not in it is not kept. And because somebody else may
have been first, an overlay or a mod, one program is kept with the others (`places.bin`) that reads through all 27 and has to read what it should;
if it does not, the kept pipelines are left alone in this run, and the log says why. That takes 5 ms.

Five of the 27 are anisotropic, with 2 to 8 samples: 276 pixel programs read surfaces through them, the ground among them. They get 16 in the root
signature, as the engine's own samplers do (`samplers.rs`). The four that makes have places behind the 27, whether they are used or not, so the places
before them and `places.bin` stay good. Pipelines with them have other names, and one more preparation compiles those. `LARP_PC_STATIC_ANISO=0`: as the game has them.

## Structures for rays

On the console the engine builds these with programs of its own, in the console's format. Ours are the card's: `rays.rs` (memory and what is in it),
`structures.rs` (the builds), `hooks_rays.rs` (the engine's fifteen places: memory, sizes, release, files' structures, and the build, copy and unpack
functions of both kinds of contexts), `shaders/rays.hlsl`.

* **Memory.** The engine asks for memory for a structure and gets an address of a reserved buffer of ours (2 GiB, filled as it is dealt out). It is
  the card's own address, so the engine's instance descriptions and views name the right structure without any translation. Sizes come from the
  driver.
* **The engine's arena.** Memory for structures the engine makes itself comes out of one stretch it deals out alone; it gets a stretch of the same buffer.
  No piece is taken from it, though (`rays/bvh_mem_eh.rs`, after EngineHook): when a place has loaded, a few pieces are left all over the stretch and keep the
  memory behind every block that was full once. The hook on its allocator answers with a place among all other structures instead, which fill such
  gaps, and what is freed there rests for six frames like the rest of them. The engine's own function deals a piece out only if there is no
  stretch of ours or no room. The counters' line ends with how many MiB lie among the others that way.
* **The console builder's work space** (`ray_scratch.rs`). The engine keeps a buffer of 64 MiB for that builder's notes. Ours takes its own, so nobody uses it: it keeps
  its address and gets no memory of the card's. `LARP_PC_RAY_SCRATCH=0` gives it some again.
* **Structures of the game's files** are in the console's format. What we build comes from the geometry the file's record names, at the time the
  engine asks for the copy.
* **Packed geometry.** Triangles packed by the console's tool and positions of 8 bytes are unpacked on the card before the build
  (`triangles`, `corners` of `rays.hlsl`).
* **Corners.** Six programs (reflections) also look up the triangle a ray hit. Each structure of triangles has them
  in a pool (`u254`), and a top level has a list, one word for each instance, of where (`u248`, `u249`). The word is `all ones` where there is
  none: the program has a path for it. All six want the corners for nothing but the direction the triangle faces, so that is what is kept: 8 bytes
  a triangle (`rays_normals.hlsl`, `renewed/normals.rs`) in place of 36. The six read both forms (`shaders/programs/kept_normals.hlsli`); the
  highest bit of the first word says which it is. The corners are kept as before with `LARP_PC_RT_NORMALS=0`, for every structure built while
  VIPT is on (of older ones it reads the direction, and the size, 12 bits in the same 8 bytes: `vipt/kept_triangle.hlsli`; with
  `LARP_PC_VIPT_CORNERS=1` it waits for the next start instead), with Tequila's own path tracing on at the start,
  where one of the six is not ours, and where a shader the six are made from was changed since: `build_normals.rs` sees that and warns, and
  `shaders/programs/build_normals.py` makes them anew. (For the change of #147 a second program is there, and the build takes it.) That path tracing switched
  on later finds no corners and goes without them.
* **Smaller copies.** A finished size is written into the engine's own buffer for it; nought there means "not yet, ask again". On NVIDIA cards an update
  neither carries the flag for this nor asks for a size: the driver may hang.
  On NVIDIA under Wine a structure that takes updates keeps its full size: the engine reads that as the smaller one, and the copy is a clone. Updates of
  shrunken copies could end in reads from addresses nothing was bound to (Xid 13, 109). `LARP_PC_RT_KEEP_WHOLE=0` shrinks them as before. The structures
  line counts the copies kept whole, those there was no room for, and the updates of copies. After dekrom (larpcity/larp #4021) and lysergia25 (#6204); the older renderer has it too.
* **Beside the graphics queue.** The builds of a graphics list wait for its end (`Recorder::build_apart`) and go to a compute queue of our own, in a list
  of their own (`Order::Beside`), while the graphics queue goes on with shadow maps and depth. Everything a build reads is put on the recorder's
  bench by the graphics list in front of it: unpacked triangles and corners, the cleaned list of instances, and copies of corners it could have read
  where the engine has them, as the engine may have the card write there again. So nobody has to know who writes a build's inputs. A list
  that binds, copies or builds structures says so (`Open::traces`), and the graphics queue waits for the builds before the first such list and before any
  word it writes, which is all another queue can wait for. The end of a batch is told to the engine only when the builds that were sent in it are
  through too. A structure used in the list it is built in is built there, as before.
  `LARP_T4_P78_BUILDS=1` turns it on; without it they are built in the engine's order. (The idea is the classic version's, `crates/larp-gpu/src/t4.rs`.)
* **Returned scratch benches.** The renderer normally keeps up to two committed scratch buffers for reuse by the recorders.
  Experimental `LARP_PC_RT_SCRATCH_TRIM=trace` reports their pool size, return age, eligible bytes, pool requests, allocations, and returns about every five
  seconds without changing retention. `LARP_PC_RT_SCRATCH_TRIM=trim` (or `1`) also releases at most the oldest spare after 30 seconds since return
  and at least two seconds of sampled tight memory pressure, provided all older lists have finished across every queue and the device is healthy.
  Each trim leaves at least one returned bench for reuse; no GPU wait is introduced. The switch is off by default, and `LARP_PC_VRAM_TRIM_OPT=0` disables retirement.
  `eligible_bytes` is the candidate capacity on the report tick; `eligible_samples` counts all ticks with an eligible spare since startup
  (including repeated sightings of the same spare), and `max_eligible_bytes` is the largest single candidate capacity observed since startup.
  These two cumulative opportunity fields retain observations between reports, not bytes saved. Logged bytes are requested or allocated capacity,
  not measured physical residency; compare the trace and trim modes on the same hardware and route.
* **What cannot be built** becomes an empty structure and is counted, so that rays come through.
* **The driver's builder on AMD's cards** (`rays_warm.rs`, after EngineHook). Direct3D has no call to make it: AMD's driver compiles a program of its
  builder when a list first records a build that needs it, on the thread that records. EngineHook measured 2.9 s in the game's first build, once, 0.2 s of
  them for two programs of its own (ours are made at the start anyway). So a thread of its own records each kind of build the engine asks for while the game loads (eight kinds for geometry, their updates, the
  smaller copy, and those for instances), with the recorder's flags and waits, into a list that is closed and dropped. It never goes to a queue, and no
  structure of the game's is touched. The log says how long it took (`the driver's builder of structures for rays was made ready`). NVIDIA's cards and
  Intel's get neither thread nor list. The stall itself has not been seen in a log of ours yet: the one there is of an AMD card ends in the menu,
  before the first build.
* **An entry's address says nothing about which structure it is.** The engine keeps its entries (one a structure) in two pairs of hash tables and
  carries those in use over from one half to the other each frame, so the place an entry stood in belongs to somebody else soon after. What was not
  carried over goes on a list, and the function that works that list off is the only one that gives a structure of a file back. Ours are given back
  there and nowhere else (`hooks_rays.rs`). (Until 12-22 a structure was also given back when a new one came to the same entry: other builds
  got its memory while instances still named it, and in some runs a piece of far scenery stood over the street and kept the sky's light out.)
* **Lists of instances are cleaned** all the same, as a guard: a card's builder may never come back from an instance whose address is no structure.
  The build takes a copy of the list, in which `instances` of `rays.hlsl` has struck out (address 0) every instance whose structure is not a
  built one of ours or that lies nowhere. The list of places tells: `all ones` is "no structure here", one less is "a structure without
  corners". It is marked when a structure is given back. With the crash record on (`LARP_D3D12_DRED=1`) each such instance is counted with its reason:
  there should be none.
* **Lists of instances are written here.** The engine's loop calls two functions for each instance and puts the description together on its stack.
  `rays/bvh_mem_eh.rs` (after EngineHook) stands in its place and writes the same bytes; the flags come from the same function as before. The whole
  loop is compared first; other code there stays as it is. `LARP_PC_BVH_MEM_EH=0` turns this and the places among the others off.
* **Addresses as numbers.** The 13 programs that trace also read their structure's address (they compare it to tell what a hit is in). The word
  comes out of the same view (`Source::Address`).

A program names a structure by a view in a table; it is bound as a root view (`t248` and on). `rt_pack.py` of the notes puts these rows into the
binding data. The setting `ray_tracing` = off (`LARP_RAY_TRACING`; `LARP_PC_RENDER_RAYS=0` does the same) builds nothing: every structure is an empty one,
and the engine is told that one of geometry takes no memory, so it keeps none for them. (All but its own cubes and quads: they take theirs through
`+0x56ABF90`, which stops the game at a breakpoint when it gets no address, so each has the least a structure can take.) It counts from the start of the program.
The engine's own scene for the rays rests then too (`engine/ray_scene.rs`, from COROQ 1.5.1; `LARP_PC_RAY_SCENE_REST=0`: it is prepared in every frame).

**Programs written by hand take a table's word as a view's number** wherever they do not read constants with it. The binding data has to
name those entries (`slot_views`), or the recorder hands out the short address the other programs understand as well, the program looks up
an empty view and reads zeros. Six of the 13 are such programs. (Until render-3.pack those rows were missing: every ray of the reflections and of the shadows that go with
them began at "not a number", which looks like glass that reflects nothing but sky.)
Which entries those are is read out of the compiled program (`table_reads.py` beside the pack's tool): every load from t252 is followed back to the word of `b0` and the entry it belongs to, and
an entry counts as "a number only" when nothing asks for its top bit. All 64 programs of the game that trace rays are written by hand or converted and in the pack since render-4.pack, with them
the six that do not convert at all (their data comes from their `.interface` files), so no program of the game is missing.

### Lists of rays

`parts.rs`. A dispatch goes to 65,535 groups a direction, and at 4K the engine's lists of rays and tiles are longer. The programs for them are cut so that a
list runs in parts, one after the other, each with its first group (`shaders/parts.hlsl` writes the parts' counts). `LARP_SPLIT_FIT=0`: as before, the end is
missing.

What to look at when rays go wrong: `LARP_PC_RENDER_LOOK=rays` with a `shot` keeps all structures of the frame, each one's life (`-past.txt`), the lists of
instances and the corners.

## Light the player leaves out

`light.rs`. Some of the engine's passes are known by the sums of their programs, and a draw or dispatch with one is not recorded while the player wants it so:
shadows of far lights by rays (`distant_rt_shadows`), the light in the depth of water (`water_light`), and the heap's defragmentation with the shimmering air
(`leave_out`). What they write stays as it was. Without rays the memory of the layer one sees through is left out as well: glasses glow indoors with it.
A left-out draw counts as `left out` in the log's line of counts.

## Light without rays

`estimate.rs`, `shaders/estimate.hlsl` (from Darner's `ambient.rs`, `mirror.rs` and `light_records.rs`). With `ray_tracing` off the engine's rays find
nothing, and its programs leave the sky's light or none where walls, floors and lamps should give some. Programs are known by the sums of their code, and
passes of ours follow right behind them in the same list; with rays on none of this runs.

| Behind the engine's program that | Ours | Setting |
| --- | --- | --- |
| keeps the light surfaces send out | adds it up in 64x36 cells, and their slow mean | |
| resolves the light from others | gathers the cells at 160x90 points and writes the light of each pixel in place of the engine's | `light_estimate` (0.8) |
| the same | writes one grey light everywhere instead | `neutral_probe` (off) |
| lights the air, and the layer one sees through | no brighter than a multiple of the light around | `fog_cap` (1; for the second always 1) |
| gives reflections without a hit the sky | indoors the sky is left out; with the setting, the gathered light along the reflected ray | `reflection_estimate` (off) |
| the same, on what the game marks as outdoors | the sky stays, in glass as much of it as is chosen; or as indoors | `reflection_estimate_outdoors` (sky), `reflection_estimate_glass_sky` (100%) |
| gives the rays of its probes the sky's light | what was seen where each goes; then nothing is put over the light of surfaces | `light_estimate_probes` (on) |
| measures light at places (a phone's screen has its light from there) | no less than three times the light around | |
| makes a mirror's mask, then draws the sky into the mirror's view | the light around on the colours of what the mirror shows | `mirror_light` (1) |

The light of surfaces is the engine's own work: its probes on the screen send out rays, and all it does with what those find runs without rays too, where
every ray finds the sky. So the pass of ours (from Darner #1335) goes behind the program that gives those rays the sky's light, and gives each the light of
what is where it goes. That is known from 32x32 directions of the world around the camera, which keep the light that was seen there and how far off it was.
Past all of it is the sky, which stays as the engine has it. When the camera has gone 0.2 metres all of it is looked at anew from its new place. The camera
is in the constants of the engine's programs. Where that program did not run for 60 frames, or something it reads is not what we know, the light is put over
the picture instead, as with the setting off.

Whether a reflection belongs to a room or a street is the engine's own mark, not a guess from brightness: bit 28 of the word each ray of reflections has,
which comes from the stencil of the surface. The depth and the normal of the texels around make its edge soft on one surface and keep it sharp between two.
Where that word is not found the whole picture is as indoors, as before. Water (the layer from 2 on) keeps the sky always.

The settings count from the next frame on; their variables are `LARP_AMBIENT`, `LARP_PROBE_NEUTRAL`, `LARP_AMBIENT_AIR`, `LARP_AMBIENT_SPECULAR`,
`LARP_AMBIENT_SPECULAR_OUTDOORS` (1 as indoors), `LARP_AMBIENT_GLASS_SKY`, `LARP_AMBIENT_PROBES` and `LARP_MIRROR_AMBIENT`, with any number. Water keeps the sky it reflects. The log says once for each program
`light estimate: follows the engine's program that Resolves, 2560x1440, at 0.8`; if something is not where it is looked for, the reason is among those
of the line of counts and the engine's light stays.

`sun_shadow_layers` (on, `LARP_SUN_SHADOWS_FAR`) is for the same cards: the engine draws the sun's shadow maps near the camera alone and has rays for what is
farther, so without rays the far side of a street had no shade. With it all four layers are drawn (`hooks.rs`, `engine/small.rs`). It counts from the next
start on and does nothing while rays make those shadows.

## Fog and smoke filter

F1 > Screen effects > Fog and smoke filter takes effect on the next matching dispatch. The default is off. While off, `Recorder::smooth`
returns after a relaxed flag load. The first matching dispatch with valid inputs creates the compute pipeline and two intermediate textures.
After a resize, the renderer keeps the previous textures until the GPU has finished all lists that could use them.

The engine reconstructs fog from one fresh sample in four and the previous frames. Moving light can reveal the repeating sample pattern.
After `db967f7b25eba39a` or `e1a4af1d3785a7ab`, `smooth/fog.rs` reads depth, light and transmittance at entries 14, 21 and 24 in table 1.
The last tiled pass (`982f3cccd5c04294`) shifts each entry by one. The earlier tile pass runs unchanged.

`Recorder::aside` runs `fog_even.hlsl` horizontally and vertically with weights (1, 2, 2, 2, 1) / 8. Depth rejection keeps edges sharp.
The shader preserves the confidence bits and changes only the current image. The engine keeps its original history for the next frame.
If the textures are missing or incompatible, the engine's output stays intact and the log records the first failure.

## Copies

`transfer.rs`: clears with the values the engine keeps for them, copies between textures, buffers and rows of texels in memory, and queries with
heaps of ours whose answers go where the engine reads them.

## Submission

`objects.rs` (what the engine takes for the console's queues, lists and fences) and `submit.rs` (what goes to the card).

The engine's lists are the order. A list of the engine's is an object of ours with a row of orders in it: run this list of ours, wait until a word is at
least so much, write a word, tell when the card is here. Our recorder's lists are filed there as they end; the waits and writes come from the
engine's own code, which calls the list's methods for them. When the engine gives a list to its queue the row is taken out at once: it uses the list
again right after the call.

The queues: one for graphics and four for computing, each a queue of the card's, and a sixth of our own for builds of structures. `Submission::go` works the rows off: what follows one another without a
wait goes to the card in one call (110 calls a frame before, about 5 now).

**Early graphics batches.** Recording jobs can finish out of order. The render thread takes their events in frame order and adds each job's lists to
the graphics queue. Normally the size check publishes a batch at 32 lists. If the next job in this wave is still recording, the GPU can run out of work
while a smaller batch waits. In that case `engine/hand_over.rs` lets the engine publish 8 or more lists before it gives the next job its turn.
The tradeoff is an extra submission when the smaller batch would otherwise have joined a later one.

Only the size check in the ordered graphics append changes. The next job's completion byte is a hint. The render thread still waits for its event
before using its lists. Worker submissions, forced flushes, compute queues, callbacks and fence handling keep their usual paths. The engine retains
the 32-list threshold on the last job of a wave and when the renderer predicts that a frame's end can overlap the next frame.

* **Words.** The engine's waits compare for "at least", and its values only rise; each word is a place in the title's memory. A write behind work of ours
  becomes a signal of the queue's fence, and a wait for that word a wait for the signal, on the card. A wait for a word the processor writes
  (one a frame) holds that queue's row back until the word is there.
* **Behind a word.** A list of ours that nobody on the card waits for (`Order::Late`) runs behind the next word of its queue, or in front of the next
  list there if no word comes first; at the latest it ends the batch.
* **Whoever sleeps on a word has to be woken.** On the console the engine's threads watch the memory of a word; here they sleep on it (`Word::wait`, in
  place of the engine's `+0x4FB0A90`), so `Word::reached` stores and wakes. Without the call they woke by their time-out: 40 frames a second
  instead of 47. The log says how many waits ended which way; "not woken" has to stay at nought.
* **Allocators.** The engine has an object "memory for lists" for each page of its arena (216 for each kind) and nobody there checks for an empty
  pool. Two noted on one page are one too many when many threads record, so `tokens.rs` gives the older one back. Ours are only there to be asked for: the
  allocators of our lists are the recorders'.

What this brought: the frames of a still camera follow each other within 0.1 ms (2.3 to 2.8 ms before), and computing beside the graphics works
(50 frames a second at the beach against 47 without, with five recording threads instead of eight).

### Calls that take long

`ExecuteCommandLists` takes some 40 us. In 77 runs of the benchmark (RTX 4080, 12-28 to 12-30) `handing lists over` was in 47 of 399 long frames with 461 ms
together, 54.7 ms at the most. The guess was that a heap is brought to the card in the first call behind its making. It is not:

| First call behind (RTX 4080, driver 621.14, on a busy PC: some ten other programs had the card too, so go by the middle) | Middle | Longest |
|---|---|---|
| nothing new | 0.07 to 0.13 ms | 10.6 ms |
| 16 heaps of 1 MiB, or one of 32 MiB for textures, used in the lists or not | 0.07 to 0.09 ms | 31.1 ms, one of 600 |
| 510 textures, as the world's first frame makes them, with noughts in them or not | 0.05 to 0.11 ms | 2.4 ms |
| 600 heaps another queue has just shown in a buffer | 0.09 ms | 0.24 ms |
| anything, while two threads make and drop heaps and textures | 0.07 to 0.12 ms | 15.0 ms |
| **200 compute pipelines no list had before** | **0.99 ms** | **57.0 ms** |
| the same list again | 0.11 ms | 0.40 ms |
| **200 graphics pipelines no list had before** (smaller programs) | **0.33 ms** | **41.0 ms** |
| the same list again | 0.11 ms | 1.7 ms |

`CreateHeap` and `CreateCommittedResource` come back when the memory is there, so it is they that take long (up to 0.47 s for 16 heaps here). There is
nothing of that to do ahead of a call, and nothing is.

The logs of those runs fit that. The frames with much of it (all calls of a frame together) are of three kinds, but for two of 22 and 35 ms:

* **The world's first frame**, in 76 runs of 77: 12.7 to 34.4 ms go into handing lists over, 18.7 in the middle. In the second or so around it 800 to 1,430
  pipelines are drawn with for the first time (`pipelines: <n> objects` before and after). Players' logs have up to 94 ms in such a frame.
* **The first seconds in the city**: 24 to 56 ms in ten frames, each with 140 to 1,250 new pipelines in the one to three seconds around it. (Heaps are made
  then too, up to 1.3 GiB in that time. The logs alone do not tell the two apart, the table does.)
* **In the middle of a flight**: four of 27 to 31 ms with 8 to 18 new pipelines, and around three of them no heap for buffers was made at all. Not explained.
  "A present that takes long" below looks the same: 13 to 41 ms in the driver's kernel part, whoever calls.

So what is worth trying is to hand pipelines over once before a frame needs them. NVIDIA's driver leaves out what it sees is empty: a list with
`SetPipelineState` and `Dispatch(0, 0, 0)` for each changed nothing (0.79 ms). `ExecuteIndirect` with a count of nought in a buffer of the card's does it, on
another queue: the first call behind it took 0.14 ms for the 200 compute pipelines and 0.15 for the graphics ones, 0.31 at the most, and the time went to the
call that warmed (1.0 and 0.5 ms). A queue that worked meanwhile was not held up (0.17 ms against 0.16). **That is not built.** It belongs where a start asks
for the pipelines of earlier runs (`start.rs`, behind `programs.ahead(&before, 0)`). Each state has to be set with `Made::set`, for two threads that set a new
one at once have brought the driver down. Nobody has tried it in the game, or on a card of another maker.

`submit_warm_eh.rs` notes what was made since the call before and meanwhile. A call of 5 ms or more has a line (the first 64): the lists and the queue, how
much of it went before the driver had them, for how much of the time the thread was running, and how much memory was new. The line `lists:` counts all of
them, and how many had any. A look costs 0.6 us a call at the most (the unoptimised test build), and there are some 27 calls a frame. Copies that go ahead
of a frame's end count too now: they were in no sum. `LARP_PC_SUBMIT_WARM=0`: nobody looks, and those copies are not counted.

## Present

`present.rs` knows when a frame ends, `screen.rs` shows it. When the engine calls its queue's present, on the thread that feeds the queues, one small list
draws a triangle into the next buffer of the window: the engine's picture, its interface over it, the panels, and for a test scene a copy to read back.
Then the window's present (`screen.rs`; the window itself is `system/window.rs`). The picture's
buffers are ours, three of them. HDR is the player's setting and changes the buffers' format and the last step of the shader (`shaders/screen.hlsl`).

**UI recomposition with Streamline.** Set `LARP_FG_UI_ALPHA=1` to try it with DLSS Frame Generation on an SDR screen. Native draws the interface's
coverage into an R8 texture using the same coordinates as the final image, including radar scaling. Streamline receives the mask and the picture without
the interface together. This can help keep subtitle edges stable over moving scenery. Text already drawn into the scene cannot be separated this way.
The extra pass is off by default on Native Streamline. If the runtime rejects the option, Native retries the same multiplier without recomposition.

With generated pictures, with neural rendering beside the engine's frame, with Ray Reconstruction (see below) and on cards with less than 10 GB the window has a queue of its own, which goes before the engine's
(`LARP_PRESENT_QUEUE`; `0`: never, `1`: always). A present waits for all its queue was given earlier; on the engine's a generated picture would wait for a good part
of the next frame. With Frame Warp alone it has none: the engine's queue would wait for it between two frames, 0.2 ms at 4K. Fences keep the order: the window's list comes after the engine's picture is finished, and the engine goes on with that picture after the list.

**Beside the next frame.** Neural rendering and DLSS's generated pictures only compute, and together they take about 13 ms at 4K on an RTX 4080. On the engine's queue
the engine's next frame waits for them. So that queue only copies what they work on (picture, interface, depth, movements), and they run on a queue for
computing while the card draws the next frame. They get the same inputs in the same order, so the pictures are the same. Two sets of pictures take turns, and no
frame is begun before the last but one is through. It needs the window's own queue. AMD's generator and Intel's keep to the engine's queue, and so does
neural rendering without generated pictures while Frame Warp is on, which has to turn its picture last. `LARP_PC_RENDER_BESIDE=0`: all on the engine's queue; `normal`: without
the higher rank. With `LARP_PC_RENDER_NAMES=1` pipelines carry their programs' names in a profiler.

**AMD's pictures are shown beside the next frame.** Where the card is the limit, the first picture of a frame is made only shortly before the engine is at its
next frame. The engine's own picture, shown at once then, came right behind the generated one, and the next one long after. So it keeps its time, and the next
frame's pictures wait until it was shown (one frame at the most), in a second set of pictures. That needs the window's own queue: with AMD's generator the window's
buffers are therefore not Streamline's, also without `LARP_SL_ON_DEMAND=1`. `LARP_FRAME_GENERATION_OVERLAP=0`: the engine's own is shown when its next frame is here.

**The end of a frame beside the next one** (`overlap.rs`; the queues in `submit.rs`). Ray Reconstruction takes 6 ms of a frame at 4K on an RTX 4080 and only computes, and
what the engine does behind it (exposure, bloom, the interface) is about 2 ms more. The engine has sent the next frame's lists by then, but on one queue they
wait. So Ray Reconstruction runs on a queue for computing, and what follows it up to the present on a second one for graphics, the window's; the engine's own queue
goes on with the next frame at once, which begins with culling and geometry. No picture is held back: each frame's end still comes behind all of its beginning, in the same order.

* **Who waits for whom.** Every list says what it reads and writes (`Touch`): textures, bytes in the title's memory, structures for rays. A list of the next frame
  that writes what the end still reads, or reads what it writes, waits for the end, and with it all that follow on that queue. A list that does not say
  (a table of views whose length the engine does not give) waits too, so what is not known costs time and is never wrong. All else is known: a program
  finds its views in the tables it is given, and the pack takes none that reads the title's memory by address.
* **Copies.** Where one texture stands in the way, the end reads a copy made at the end of the frame's geometry (`Twin`): the depth buffer, two small volumes, and so on. They are found while playing: the
  first frame waits, the next one has the copy. At most 16 of them and 128 MiB. A program that is given a view's number in a table is given the copy's.
* **The light's measure.** Sixteen bytes that say how bright the picture is to be. The engine has two places for them and writes them in turn at the end of a
  frame. The next frame's draws read the new one, its lights and all behind them the older one. The end writes the new one into memory of ours, and it is
  brought to its place just before the next end begins: until then the draws find there what it had two frames before. So their measure is one frame older
  than that of the lights, where it was one frame newer. It moves slowly, and where the picture changes at once there is no end beside the next frame.
* **Copies for the title's processor.** The last thing in a frame are copies of textures and buffers to where the processor reads them. A list that does nothing
  else, of things the end was not at, runs in front of the end, on the engine's queue: the next frame may write them early on.
  The card's clock, read in such a list, stands in one of its own.
* **Tried and left out.** What prepares Ray Reconstruction (0.4 ms: clean colours and movements, guides, copies) on its queue as well, with a signal of its own for the
  lists that draw those textures anew: -0.04 ms, give or take 0.03. The rows for the title's processor over the bus on a queue of their own:
  0.21 ms slower, give or take 0.02. The engine's queues for computing in front of its graphics queue, with its own asynchronous work and an end beside the next frame: slower.
* **Tried and left out: the title's asynchronous compute for some of its passes only.** The title has a word at `+0x76b8fe0` with a bit for each pass that may go to a
  compute queue (`+0x522dda0` asks it; `0xde4f` at the start, 11 bits). Once a frame `+0x2629530` copies it for the threads that record. A word written right behind that
  copy holds for whole frames, so the choice can change in play. Each word in turns of 4 s with an empty word between, standing by day at 4K, an end beside the
  next frame, no generated pictures; milliseconds a frame against the empty word, with the standard error over the turns:

  | word | passes, by the program they begin with | by day |
  |---|---|---|
  | `0x800` | 0e45e59e, before the geometry | -0.20 ± 0.04; again: -0.25 ± 0.04 |
  | `0x808` | that and `0x8` | -0.22 ± 0.06 |
  | `0x1808` | that and `0x1000` | -0.17 ± 0.05 |
  | `0x8` | cabb8759, 2561af95 | -0.11 ± 0.04 |
  | `0x5c08` | `0x1808`, `0x400`, `0x4000` | -0.10 ± 0.06 |
  | `0x5400` | 42848ef4, 2c21eabe, 627936a2 | -0.03 ± 0.08 |
  | `0x8000` | a1f6cdf8, late | +0.23 ± 0.09 |
  | `0x8045` | all four late ones | +0.30 ± 0.12 |
  | `0x5` | 2f03a2df and 4e7bba07, late | +0.40 ± 0.09 |
  | `0x40` | 82a2ad6d, late | +0.44 ± 0.06 |
  | `0xde4f` | all, as the title has it | +1.18 ± 0.10 |

  The night decides nothing: that scene moves between 22 and 30 ms by itself, and the errors are 0.1 to 1 ms. The two large late passes lose because they are not late enough. The end of
  the frame before is through only 9 to 11 ms after the geometry begins, and they start at 7 and 9 ms. The list of 82a2ad6d (with the
  structures for rays) takes 0.45 ms on the graphics queue and 3 ms beside the end: two of its programs, 0.04 and 0.02 ms long, wait 1.1 and 1.6 ms for their turn. It is
  done when the end is, and the graphics queue waited 0.8 ms in the frame looked at. a1f6cdf8 is small and comes about when the end is through; why it loses is not known.
  `0x2` and `0x200` (91b10a73 and be54fcb6, early, 3 and 5 ms long beside Ray Reconstruction) were measured only with all the others.
  `0x800` is left out too: asynchronous compute needs the title's five recording threads in place of eight, the empty word had five as well, and what
  the three threads are worth was not measured against these 0.2 ms.
* **Words.** A word the end writes is said by the end's queue; if the next frame says it again, by the same queue, behind both.
* **The next frame but one.** The engine's thread for the frames waits until the card is done with the one before the last (`+0x2474740`), and then has little more than
  half a frame's time to get the first lists out. If it waits for the end too, they come too late, and the card runs dry for 1.3 to 2.4 ms in each frame. So it goes
  on when all but the end is through (`Word::wait_soon`), if the end is no concern of the frame that begins (`End::is_apart`). What the engine writes anew
  for each frame it has three times, or keeps by the card's own word, but for one frame heap (18 MiB) that had two turns. It gets a third where
  the engine reads how many there are (`engine::three_turns`). An end that is at one of the other two heaps with fewer, or that
  hands the processor an answer (the card's clock, a copy), is waited for as before, and so is a frame without an end. `LARP_PC_RENDER_RUNS_ON=0`: always.
* **With generated pictures** the window keeps a queue for itself, since each of them is shown when its time has come, and the end of a frame is not to wait for
  that. Then the last thing in the end is the copy of what DLSS works on (`State::gathers`), and the queue beside the engine's waits for that one.
  `LARP_PC_RENDER_OVERLAP_GENERATED=0`: no end beside the next frame then.
* **With neural rendering** it saves 1.0 ms of 38 at 4K (`LARP_PC_RENDER_OVERLAP_NEURAL=0`: no end beside the next frame then).
* **When not.** With AMD's or Intel's generated pictures, which are made on the engine's queue; while the renderer takes pictures of its lists; when the window changes; in the first
  eight pictures of Ray Reconstruction. Then the engine's queue waits for the end and goes on as before.

The log says how many ends ran beside the next frame, how often a list had to wait and for what. `LARP_PC_RENDER_OVERLAP=0`: all on the engine's queue; `says`: the log has
every reason to wait there is, with the list it is in; a folder's path: the same, and a file for each hundredth such frame with what its lists touch.

The title's own asynchronous compute wants the same units of the card at the same time: with both a frame takes longer than with this alone. So where it is chosen for the
player (`ASYNC_BY_ITSELF` in `settings/held.rs`; it is not now) that is only where the end of a frame does not run beside the next. (There it is worth it: DLSS without Ray Reconstruction,
standing by day, 23.85 ms without and 22.67 ms with it, two pairs of runs, -0.88 and -1.48.) It is settled at the start, with the
number of recording threads. When the player's settings change that in play, asynchronous compute goes off or comes back at once if the title runs with its own five threads;
with eight it cannot come, and the log says that the next start has it. What the player says about it himself counts always.

`canvas.rs` says where the picture lies in them. If the window has another shape there is black beside it (`stretch`: it is stretched instead). If
the engine draws a larger picture than the window is for (`supersampling`), a pixel is the mean of what is under it, as light. Beside an interface that
is narrower than the picture all is black while a menu stops the game (`pause_bars`), and the engine's bars of its scenes go on there. A picture of a
size the engine does not have gets into its list of sizes (`engine/shapes.rs`).

### HDR

`render/hdr.rs` checks the display at startup if `hdr` or `LARP_HDR` requests HDR. The default is off. Edits take effect next start.
The title asks before it makes its window, so the display checked is the one the window will come on: `LARP_DISPLAY`'s, or else the primary one.
`hdr` is `off`, `on` (or `hdr10`) or `renodx`. The last has the same HDR10 window, and `screen.hlsl` rolls the highlights off toward the
screen's peak before the interface is laid over the picture.
With Windows HDR enabled the title gets the screen's luminance range and the window requests HDR10 (ten bits a colour, PQ, BT.2020).
If Windows refuses the colour space twice, the renderer presents SDR and withdraws HDR capability from the title. The refusal survives
SDR buffers. A new ten-bit chain can retry. The saved request and the Windows switch stay as they were.
`LARP_HDR_PAPER_WHITE` (80 to 500 nits, 150 by itself) is how bright the interface's white is, `LARP_HDR_MAX_NITS` stands for the screen's brightest.
`LARP_HDR_PEAK_NITS`, `LARP_HDR_BRIGHTNESS` and `LARP_HDR_UI_LIGHT` are Tequila's. Here the last is on at every size of the picture: the interface is
laid over it as light, and its white is `LARP_HDR_PAPER_WHITE` if that is set, else the title's own. `LARP_HDR_UI_LIGHT=0` mixes the encoded colours instead.

`dolby_vision` (`LARP_DOLBY_VISION`: `off`, `auto`, `on`; off by default, read at the start) is Windows Dolby Vision compatibility
(`render/hdr/dolby.rs`). The game puts out PQ over BT.2020 as before, and Windows does the Dolby processing. Engaged, the swap chain is told
`DXGI_HDR_METADATA_TYPE_NONE` instead of the HDR10 static metadata. `auto` engages when the wire format of the window's screen is Dolby Vision; it is
asked at each new set of buffers (at most 500 ms), so a window moved to another screen is judged again only when its buffers are made or resized.
Not yet verified on Dolby Vision hardware, nor what Streamline's and XeSS frame generation's swap chains pass on to the real one.

### Reflex

`render/reflex.rs`. On an NVIDIA card the driver may hold the engine's thread before each tick of the game until the card can take the frame the tick
makes, and it is told where a frame's simulation, its lists and its present begin and end. The frame's number goes from the tick over the turn of the
frame heaps and the thread that draws to the one that feeds the card. The setting `reflex` (off, on, boost; `LARP_REFLEX`) counts at once. The log says
how often and how long the driver slept, and how many presents had a tick's number. While DLSS generates frames the driver gets On
even if the saved choice is Off. That choice takes effect again when generation stops.

`tickhold.rs`: with no generated pictures or one a frame (up to three on an RTX 40 with its gate opened, unless the INT8 proxy makes them, as many as an RTX 50 makes by itself, and up to five by ANR), and presents the screen does not hold, we hold the tick ourselves instead (`LARP_SL_REFLEX_SLEEP`:
`1` leaves it to the driver; `LARP_PC_REFLEX_MFG_HOLD=0` leaves it what an RTX 50 makes above 2x). It follows on a fence when the card is done with each submission, and lets a tick begin just so early that its lists come as the card runs out of work.
Where a limit of the frame rate holds the pictures, a tick begins as much later as they wait for its clock, in DLSS's 3x and 4x (not XeMFG's) over some frames
(`LARP_TICK_HOLD_CAP=0`: not, and the driver may take the ticks there but with XeMFG, as with `LARP_PC_TICKHOLD_TRANSITIONS=0`). `LARP_TICK_HOLD_...` are Tequila's switches for trying. Where presents stand however late the ticks begin, the hold gives up for half a minute, twice as
long each time. On a loading screen or in the front end that says nothing of the world, so there it ends as the world comes and makes no later one longer
(`LARP_TICK_HOLD_LOADING=0`: it does not; after COROQ 1.5.1).

In automatic mode, sustained tick holds near 15 real frames per second during focused gameplay hand DLSS pacing to the driver
for the rest of the session. This covers 2x and unlocked RTX 40 modes paced like 2x, including 3x and 4x with a frame limit
above 30. XeMFG keeps its own pacing. Set `LARP_PC_REFLEX_FG_FIX=0` before launch to use driver pacing from the start for
Streamline frame generation in automatic mode, including XeMFG.

When another application holds the old window buffers during a queue or frame generation change, `screen.rs` retires them after the queues settle.
A resize gives overlays a chance to release their references. If DXGI still cannot attach a new chain to the window, `screen_over.rs` presents the
ordinary chain through DirectComposition with tearing disabled. The log records the failed attachment and the fallback.

What the player wants of the finished picture stands in `laid.rs`, and the same draw does it. `exposure` multiplies the light of the engine's picture, on a
screen in HDR in nits, on another one with a gamma of 2.2; the interface and the panels stay as they are. `hud_scale` and `hud_placement` are for the radar: the
lower left corner of the interface's picture (a fifth of its width, a quarter of its height) is laid down larger, smaller or further left than the rest.
The card with a vehicle's name stands on the radar and is higher than that corner, and the game's large radar is wider. If something lies across its upper or its
right edge, `laid_corner` in `screen.hlsl` puts that edge beyond it, in the first gap as wide as 1.5 % of the height, so that it is not cut in two.
On a picture wider than 16:9 the interface is as wide as the picture (`engine/wide.rs`), and what the game made for 16:9 keeps its place and its shape in it (`engine/wide_interface.rs` and `crates/larp-wide`, which the classic version has too). There `hud_placement` says, from the next start on, where the HUD and the menus are: in the 16:9 middle or at the screen's edges. At the edges the game's slider for its Safe Zone (Settings > Display) goes on past its own 93 % until the interface is as wide as 16:9, 2560 of 5120 pixels; the world keeps the whole width (`engine/hud_width.rs`). In such a zone that corner begins at the edge of the zone, and is only as wide as the radar needs.
A menu may have something in that corner, so this is done only while the engine draws into the texture its radar has for itself. On a picture wider than
the interface, that lies in the middle in its own shape, and `hud_placement` moves the radar alone, at once. (On one of 16:9 or a narrower one it does nothing, and
the menus say so or leave it out.) At 3840x2160 the engine would draw it into the picture; ours
has it keep the picture of its own there too (`engine/budget.rs`; `LARP_UI_PLANE_4K=0`: it does not, and neither option does anything).

F10 **Native** previews the following controls live and saves them in `settings.ini`. Drag a slider or use Left and Right. Down resets a slider,
Enter saves a keyboard change and Esc cancels the preview.

| Setting | Default | Effect |
| --- | --- | --- |
| `color_temperature` | `0%` | From `-100%` (blue) to `+100%` (yellow), in 1% steps. The present shader adjusts the scene in linear light, preserving grey luminance in SDR and HDR. Separate UI and panels retain their colours. `LARP_COLOR_TEMPERATURE` overrides the file. |
| `darkening_strength` | `custom` | From `0%` to `100%` in 1% steps. Scales the screen gradient and overlay together. Reset to `custom` to use the two individual switches. `LARP_DARKENING_STRENGTH` overrides the file. |
| `sharper_textures` | `off` | When on, the engine requests up to one finer mip level according to the render scale and continues loading detail above 28 m/s. This can increase streaming traffic and video memory use. |

### Neural rendering

`render/neural.rs`, the options `neural_rendering` and `neural_rendering_scale` (off unless chosen, changed while the game runs). NVIDIA's model works on
the engine's picture before the interface and the panels are laid over it; its answer lies in a texture of ours, which the present draws in the picture's
place. It needs the frame's depth and movements: they are copied where the engine calls its upscaler (`neural::copied`, `neural::recorded`), so there is
nothing for it while the engine's own upscaler makes the picture. NVIDIA's `nvngx_dlssnr.dll` is the player's: it is looked for (`render/nvidia_files.rs`)
where `LARP_DLSS_PATH` says, in `dlss` beside the program, beside the program, and in the folder `darner get-dlss` fills; a signed one goes first. It is made on a thread while a menu or a loading screen is shown (`LARP_NR_AHEAD`),
and lets go of its memory while the card has too little (`LARP_NR_GUARDRAILS`).
With frame generation on, it comes first: the pictures between are made of its answer (`screen_generated.rs`), and both use one copy of depth and movements.
If the card's device is lost after the model has worked, the next start turns the option off and says so in the log and the settings' menu.
If file, card or driver will not do, the log has one line that says which, and the picture stays as it is.
The file of the same name that Darner's releases come with is refused by NGX, so it is called past NGX (`render/neural_direct.rs`), as Darner does. It is
looked for in the folders above, then in the game's folder beside `darner.exe` and in `dlss5-compat` there. The calls go through `tequila_nvngx.dll`, which
the program has in it and writes beside itself. `LARP_DLSS5_DIRECT=0` leaves that file out.

`neural_rendering_scale` is 25% to 100% of each side in 5% steps. The menus name three marks: 70% Quality (the default), 60% Balanced and 50%
Performance. They come from still pictures of a street (day, dusk and night; six runs at 4K, one at 1440p) beside pictures at 100%: each mark down took
0.5 to 0.8 ms less on an RTX 4090 at 4K and left about a tenth more of the model's effect different. Above 70% the picture hardly came closer to 100%
(3.6 ms against 6.5 ms), and below 50% little time was won.

`nr_intensity`, `nr_structure`, `nr_tone` (0% to 100% in 5% steps; default 100%, 100% and 0%) and `nr_skin` (the same, or `auto`, the
default) are given to the model with each picture. They are in F10 with either version of the game and in the F1 **DLSS 5** tab; levels an
older version kept in `dlss5.ini` go over to `settings.ini` at the first start.

F10 **Native** and the F1 **DLSS 5** tab share two live `settings.ini` choices. `nr_passes` runs the model 1 to 10 times per picture (default 1).
Each pass has its own temporal history and reads the previous result. Additional passes cost GPU time and memory. If only some fit, the log and
menu report how many ran. `nr_color_tone` blends in the model's colours from 0% to 100% in 5% steps (default 100%). At 0% the model still changes
lighting and detail. Changing the pass count or crossing the 100% colour boundary reloads the model.

### Panels

`src/panels/`: how the game runs, in a corner of the picture (F9: how fast, all of it, off), what limits it and what helps (F2), and the player's settings (F1, or F10). Nothing of a panel is
`src/panels/`: how the game runs, in a corner of the picture (F3: all of it or nothing; F9: one line, all of it, off), and the player's settings (F1, or F10). Nothing of a panel is
drawn by the card but the panel itself: a thread of ours works out what it says (`page.rs`), Windows' own drawing makes a picture of it in ordinary
memory (`paint.rs`), and the present lays that over the frame, texel for texel, from memory the card reads directly. A panel is painted anew when
something on it changes, the figures twice a second at most. While none is open, that is a look at one number a frame, and the thread sleeps.

The figures look as Darner's do (`panels/overlay/`). They come from the frames' times, from `render/figures.rs` (what the renderer counts, the card's
memory by what it is for, what the picture is made with) and from Windows. The bar "HELD UP" is what `render/slow.rs` notes, for each frame and all threads
together, so it is no part of the frame's time as Darner's bar of phases is. Not shown, since nothing here knows it: the milliseconds the card was busy,
what a frame copied, the card's temperature. `LARP_PANEL_CORNER` (`top-left`, `top-right`, `bottom-left`, `bottom-right`; else `panel_corner`),
`LARP_PANEL_OPACITY` and `LARP_PANEL_COLOR` (the one line's shade), `LARP_PANEL_SMALL_DETAIL=0` (only how fast), `LARP_PANEL_SEE` (percent one sees through
the whole one's ground), `LARP_UI_PCT` (its scale), and `LARP_PANEL_<part>=0` for `FPS`, `GAME`, `PICTURE`, `GPU`, `MEMORY`, `CPU`, `SPECS`, `GRAPHS`
(`COST=1`: what the panel costs) are Darner's options; `overlay::set` changes them while the game runs, by the names in Darner's menu.

The keys come from the window (`panels::message`, before the input side sees them), pads are read by the thread while the menu is open, and the game
hears of neither then.

Pixels are drawn four at a time, and at a panel's edge some of the four lie outside of it. Nobody sees what comes of those, but they read too, and
memory given by its address alone has no length the card could hold them to: the first version lost the device. The shader keeps them inside.

## Long frames

`render/slow.rs`. A player feels the few long frames. Whatever of ours can hold one up adds how long it did to a sum of its kind: a draw that waits for its
graphics program or for a texture, a texture that is made, memory that is mapped or comes from Windows, lists and pictures handed over, a thread that
sleeps until the card is so far. When the window shows a frame that took half as long again as they did before (and 6 ms more), the sums' growth since the
last frame is kept; with the rate, every five seconds, the log has the four longest: their number, how long they took, when they were over, and what there
was of each kind. All threads count together, so it can be more than the frame took. What is usual is the middle one of the last ninety.

When no frame has begun for 20 s the log says so once, with what is waited for and what ended meanwhile, and again when the game goes on (`LARP_STALL_S`;
0: never). Where Windows moves card memory out and in and a submit or a wait for the card stands still for more than two seconds, the engine's watchdog is
told that the game goes on, for two minutes at the most, and after five seconds spare card memory is given back once (`Paging`, Tequila's `stall.rs`;
`LARP_PC_PAGING_HOLD=0`: neither).

A frame of the world over 50 ms (`LARP_HITCH_MS`; 0: none) has a line at once, `long frame <n>`: the longest wait of each kind and how many there were, for how long there
was any where several came one after the other (`together`), what is left unexplained when the usual time and the kind that lasted longest are taken away, the card's memory against its budget, and how much the driver's own threads work (they compile
again what it learnt: `LARP_PC_RENDER_LEARN=0`). `compiling programs`: a pipeline that was not on disk; `programs from disk that stood still`: Windows'
lock, also for what is made behind the game and no draw waits for (below); `lines for the log`: the many lines every 300 frames; `making the engine's textures`: what the engine draws into, made at its first use
(one that takes 5 ms or more has a line of its own, with what it is); `waiting for the window`: the thread that shows generated pictures has it, and is
in a present that does not come back.

**Programs from disk that stood still** are not by themselves why a frame was long. 17 long frames of 84 saved benchmark runs had some, 711 ms in all, and in none
of them did a draw wait for a program: it was the thread behind the game, which is at it for most of the time when the world has just appeared, and so in the
long frames there as well. If a draw waited 20 ms for one, a line of its own says so. For the others the log names what it can have been
(`ahead.rs`, `Stands`): `pipelines from disk stood still at Windows' file for <n> ms`, and behind that what play has asked for since the last such line and the
start had not. Each with its programs, whether with the quad mask, the best list it is in (this PC's own with its place by how lately, `often.bin` with
its place by how often, or none) and how long ago it was asked for. They are made one after the other and nobody says which one stood, so with several it was one
of them. 32 lines a run at the most, and only where the start fills what may stay (20 GB or more). What stands there again and again belongs to the lists of the start.

**A present that takes long.** Now and then a present, or memory asked for, takes 13 to 41 ms in the driver's kernel part, whoever calls. The thread that
shows generated pictures has the window's lock while it draws one, but not during its present: then it has only the window's turn (`State::turn`), and the
engine's next frame is taken and its pictures made meanwhile. It waits only if a picture of the frame before is still to be shown.
`LARP_PRESENT_UNLOCKED=0`: the lock is kept.

**What is asked again and again.** In play, with all panels closed:

| What | How often | On which thread |
|---|---|---|
| Windows: the card's memory used and allowed (`QueryVideoMemoryInfo`) | each frame, twice with neural rendering (`card::look`, `neural.rs`); every 250 ms, both kinds (`facts.rs`); every 5 s and with each long frame (`frames.rs`); each round of the files' thread (`files.rs`) | the one that shows the frame; `pc-panels`; the files' |
| Windows: free memory, and what the program has (`GlobalMemoryStatusEx`, `K32GetProcessMemoryInfo`) | every second (`system/trim.rs`); every 500 ms (the advisor) | `pc-trim`; `larp-perf-advisor` |
| Windows: the window's place and dots an inch | every 250 ms | `pc-panels` |
| Windows: the screen's mode | every 5 s, only with V-Sync | the one that shows the frame |
| Windows: pads that came or went | every 2 s | threads of their own (`tequila-input`) |
| The driver: Reflex's markers | six a frame, only with `reflex` | the engine's, and the one that shows the frame |

With a panel open come: the processor's load and the memory's figures twice a second (`pc-panels`, `larp-perf-overlay`), and with the imported menu's
figures the card's temperature by NVIDIA's NVML once a second (`pc-temperature`). None of the others asks the driver.

NVIDIA's driver used to be asked once a second how busy the card is, whether anybody saw it or not. That question was the only one of ours that ever took
long. Four drives of a minute with a generated picture each (4K, RTX 4080, 12-24, no other program that asks the driver), calls of the driver's kernel part
that took 5 ms or more:

| Drive | Asked once a second | Long calls | Of them the question | Late frames | Longest frame |
|---|---|---|---|---|---|
| 1 | yes | 3 | 3 (6.6, 6.6, 19.1 ms) | 1 | 128.9 ms, two programs one after the other (*) |
| 2 | no | 1 | - | 1 | 68.0 ms, memory for a texture |
| 3 | no | 3 | - | 3 | 171.7 ms, two programs one after the other (*) |
| 4 | yes | 4 | 1 (15.7 ms) | 1 | 52.9 ms, memory for textures |

It took 1.1 to 1.4 ms on average, other questions of that kind a hundredth. None of these late frames was its doing: without it there is one thing less that
can hold a present up, and no gain in frame times to be seen. What is left is memory for textures (12 to 43 ms).

(*) The folder these drives ran from had never been through the step before play, so Windows had no finished code for programs new to it ("Pipelines before
play"). It does not happen where that step was: in ten minutes of play on 12-24 480 programs were made at 5.7 ms each, and no draw waited 20 ms for one from
disk. So measure with a prepared folder, and leave out the first run after programs changed: it takes 18 to 65 ms for each while it loads, and not 4.

With generated pictures there is one more line every five seconds, `with the generated ones a picture every ...`: how far apart the window was given its pictures, the engine's
and the generated ones, and by how much one step differs from the one before it (nought: perfectly even). The first generated one counts from when the card
has made it, not from when the window was given it: that is up to half a frame earlier.

If next to nothing is there, the engine itself was slow. `LARP_PC_RENDER_LOOKS=1` shows with what (`render/looks.rs`): a thread looks at the stacks of all
threads every eight milliseconds, and when a frame was late the log has every look at it, from its beginning, by numbers, and each stack once. A thread is
stopped for some microseconds then, and only if it worked since the last look. One usual frame every three seconds is told of too, to compare with.

With the same switch the calls into the driver are timed (`slow::begins`): one that takes a millisecond or more has a line of its own, with the programs,
how long ago their state was made and how often a list had it set. (The first dispatch or draw with a program costs no more than the others, a microsecond,
measured with 300 of the game's programs that came from disk. What takes long now and then is the driver putting another version of a program in place, one it
compiled behind our back while the game ran.)

**Wait by wait.** The sums above say what of ours took long, not whether the frame waited for it. `LARP_PC_HITCH_CHAIN=1` goes through a long frame from its
picture backwards (`render/hitch_chain.rs`): while the thread that showed it was at work the time is that thread's, and where it waited the walk goes on
with the thread that ended the wait, at the moment it did, until the frame's beginning. The pieces have no gap, so they add up to the frame. Each long
frame of the world, six in five seconds at the most, has three lines:

```
the long frame <n>, wait by wait: <ms> ms, usual <ms>; <ms> ms <thread> "<name>" at work (<k> of <n> looks: <where> < <who called> ...), ..., unexplained <ms> ms: ...
the long frame <n> from its beginning: at <ms> for <ms> ms <thread> <what it was at>; ...
a usual frame beside it, <m>, wait by wait: ...
```

What the usual frame does not have is what made the other one long. The numbers of the threads are those of `LARP_PC_RENDER_LOOKS=1`, which can be on as
well.

* `at work`: the thread ran, by its cycles, and no work of ours with a name was going on: the engine's code. A thread that waits by turning on the spot is
  at work too. Where it was then is known if it was looked at: once a frame is late the eight threads that work most are, every four milliseconds, a
  hundred milliseconds long at the most. What held it up earlier only `LARP_PC_RENDER_LOOKS=1` sees.
* A name of ours (`compiling programs`, ...): such work took a millisecond or longer. `but stood still in it`: the thread did not run meanwhile, so it stood
  in Windows or in the driver.
* `waited for the card`: whether the card had much to do or got its lists late this does not say. `while lists still went there`: other lists were handed
  over during the wait, it may have been for those, and it counts as unexplained.
* `was woken and did not run yet`: the wait was over, and Windows gave the thread no processor.
* `unexplained`: nobody was seen to end a wait (Windows itself, the driver, a file that was read), its time ran out, or the thread did not run and no wait
  of it is known: it may have had no processor. The time is never given to anything else.

The waits are seen by ours in the place of Windows' functions in two tables of imports, the game's program's and our library's: waits for events,
semaphores, mutexes and addresses, sleeps, timers and what ends them, and of the game also critical sections, slim locks and `std::mutex`. Those of the
driver, of Direct3D and of mods have tables of their own and are not seen. A wait is noted from 20 us on, in 512 KB of memory each thread gets for that.
Noting one takes 0.4 us, and a wake some 20 ns more than before (`hitch_chain::tests::what_it_costs`, 12-29). Without the switch no function is replaced and
no thread started: what is left is one look at a value for each frame and each time lists are handed over or the card is waited for, 1 to 2 ns. What it
does to a frame in the game has not been measured. From EngineHook.

Nothing slow happens under a lock that every draw needs: textures of the engine's are made outside the book's lock and only entered under it (two threads
may make the same one at once; the first in stays), and each of the engine's shared tables has a lock of its own while it is written (`engine/tables.rs`).

### Busy threads

Every 15 seconds the log has the process's busiest threads (`render/busy.rs`), as the classic version's has: `threads over 450 frames (33.3 ms each), by
their share of one processor ...`, up to twelve of them, each with how much of its time it spent in Windows. The line ends with how busy all processors were
with the game and with everything. A thread near 100 % works all the time, and what waits for it cannot be faster. Far below, it waits, or the PC is full.

The engine gives most of its threads no names. So they are called by what they were seen to do: `does jobs`, `records lists`, `ends frames`. A mod's is
called by the file it began in (never its folder). No thread is stopped for it, and one of low priority asks: no frame waits.

## Looking at it

* Every `LARP_PC_RENDER_EVERY` frames (300) each part writes a line of counts. What was refused, and why, is in the first and the last line.
* F2, F9, the menu and the advisor's bar (`perf_alerts` on "always") say how busy the card is: how much of a usual frame any list of ours ran, on the
  queues that draw and those that compute, generated pictures too (`work.rs`). As in the classic version nobody asks NVIDIA's driver ("What is asked again
  and again"); what other programs draw is not in it. Lists have that clock only while one of these is open, and the first answer takes a second.
  `LARP_CARD_BUSY=driver`: the driver is asked too, once a second, all the time.
* `LARP_PC_RENDER_TIMES=1`: the card's own time for each program, target and kind of work (`clock.rs`); `=2` names more. With work on several queues it
  also says how long each of them worked and how long the graphics queue did so beside another. "No queue had work" counts the times
  none of our lists ran for a millisecond or longer: then the card waited for the processor. (Shorter ones are left out, as what puts the picture on the
  screen has no clock and takes up to 0.55 ms.) `LARP_PC_RENDER_TIMELINE=<folder>` with it writes the
  last 1700 lists before each report to a file: queue, begin, end and length in microseconds, its name (as in the notes of `LARP_PC_RENDER_LABELS=1`,
  which say who waits for whom), and what was in it.
* `LARP_PC_RENDER_MEMORY=1`: with those lines comes one that says who has the card's memory, by the library that made it ("Whose memory it is").
* `shot` also writes `<shot>-list.txt`: each draw and dispatch with its programs and what was bound, the order the lists ran in (`RAN`) and what was
  left out (`LEFT OUT`). `t2.5=` is entry 5 of the table in slot 2; `n2.5=` one a program takes by its number alone.
* `LARP_PC_RENDER_LOOK=<hash>+<hash>` with a `shot`: `<shot>-look.txt` says from where in the engine such a program was called (`called from`), and has
  the buffers it read, word by word; `<shot>-tex<n>.bin` is each
  of our textures it named, whole: `HTEX`, then width, height, depth, format, bytes of a row and rows as words, then the rows.
  Its buffers are there as they were right behind the call, in `<shot>-<program>-<entry>.buf`.
  The word `rays` among the hashes keeps all that rays can hit: each list of instances (`-top-<address>.bin`, 64 bytes an instance), every
  structure's line (`-structures.txt`), what became of each since the start (`-past.txt`), the corners of every triangle (`-corners.bin`) and
  where each structure's are (`-places.bin`).
* When the card is lost, the log and `crashes.log` say what it was at, for everybody (`trail.rs`): how many of our lists were under way and how many not
  begun, and of each under way the piece it came to with those before it, as `[<number> dispatch <hash>]`, `draw <hash>` or work of ours by its place in
  the source. In front of each piece (the same program again is none) the list writes its number into memory that outlives the device, without
  waiting, so the work that hangs is the last piece named or one shortly before it. "none of our lists was under way" means generated pictures, the
  window's own lists or the driver. 4000 pieces cost 0.2 ms of the processor and 0.1 ms of the card (RTX 4060). `LARP_PC_RENDER_TRAIL=0`: none of it. `TEQUILA_TRAIL=1`: the tests have it too.
* `LARP_D3D12_DRED=1`: when the card is lost, the host's failure line says which command of which of our lists it was at, by name (`crash.rs`:
  a marker in front of every draw, dispatch and build), and the address it could not read, if it kept one, with what lies there and what went
  lately. (Windows' system log has the driver's own record beside it, source `nvlddmkm`: the same `ESR` address in two losses is the same
  instruction.) With it the lists of instances are also gone through on the processor, slowly, and the first bad instance of each kind is
  written down.
* The scene runner's `shot` also asks for a contact sheet (`sheet.rs`): `<shot>-targets1.bmp` and on, every texture we draw into in a tile of 320 x
  180 with its number, and `<shot>-targets.txt` with size, format, least, greatest and mean value and texels that are no numbers. The first
  tile that is wrong names the pass to look at.

* Scenes (`docs/scenes/test-spot.txt`): `camera X Y Z PITCH HEADING` takes the picture from a camera of the scene's own, so that two builds or
  this renderer and the old path can be compared texel by texel; `ready S` waits until every pipeline asked for is made. The title's idle camera is
  sent away while a scene runs, and time is not stopped while the title saves.
* **Pads, keys and mouse always reach the title, in a test too.** Whoever sits there can take over: from the first touch to ten seconds after the
  last the scene lets go of its camera, of time and of the player, and the title does not end before a minute without a touch. The log has `the
  player takes the controls` and `has left the controls`; what is measured or pictured in between is not compared.
  Ten seconds after the last touch the scene goes back to its place, its time of day and the title's camera (`scene: back to`), and goes on from there;
  a wait begins again.

### A switch against itself in one run

What a change is worth is less than what one start of the game differs from the next: four flights of 60 s through the city with one build and the same
settings took from 22.9 to 23.5 ms a frame. `LARP_PC_AB_SWITCH=<NAME>` turns a switch off and on within one run instead, every 12 frames, from when the
world is drawn (`ab.rs`, after EngineHook). Every 384 frames the log has what came of it so far; the last line counts:

`LARP_DLSS_CLEAN_PAIR in turns: +0.084 ms a frame saved by it, give or take 0.061; 19.912 with it off, 19.828 on; 40 times 8 blocks of 12 frames, 3 long
frames left out with it off and 2 on; the last: +0.11 -0.02 +0.19 +0.07` (the numbers are made up)

* **More than nought means on is faster.** The truth lies within "give or take" 95 times of 100. Where that is more than what was saved, nothing was found,
  and that is all it says. The last four numbers are those since the line before, for whoever wants only a part of the run.
* **`,same` first.** `LARP_PC_AB_SWITCH=<NAME>,same` does all that and turns nothing. What it finds then is what the method makes up.
* `<NAME>+<NAME>` turns several together. `,block=<frames>` and `,skip=<frames>`: how long a block is, and how many frames at its beginning do not count
  because their lists were recorded before the turn (12 and 4). What the variable of the switch itself says counts until the turns begin.
* It sees how far apart the engine's frames end, nothing else. A limit of the frame rate hides every gain; the card's time is only in it where the card is
  what frames wait for, so try shaders and passes standing still at a high resolution. (`LARP_PC_RENDER_TIMES=1` has the card's own time.) A frame
  that takes three times what is usual is left out, and counted for its side.

How little it can tell was tried on the frame times of 80 recorded flights (RTX 4080, 1080p and 1440p), without the game. Nothing was turned in them, so
all that is found is made up: `rms` is how much, "give or take" the usual interval.

| Plan | city, 60 s at 22.5 ms | its interval holds nought | standing, 30 s at 18.2 ms | its interval holds nought |
|---|---|---|---|---|
| `LARP_PC_RENDER_SIDES`, 200 frames | rms 0.53 ms | | rms 0.37 ms | |
| EngineHook's, 40 frames, 10 of them left out | rms 0.26, give or take 0.56 | 96 % | rms 0.09, give or take 0.28 | 99 % |
| EngineHook's order, 12 and 4 | rms 0.17, give or take 0.28 | 91 % | rms 0.10, give or take 0.15 | 84 % |
| this one, 12 and 4 | rms 0.15, give or take 0.29 | 95 % | rms 0.07, give or take 0.16 | 97 % |

So a tenth of a millisecond takes some 80 s of standing still or 8 to 9 minutes of flight, in one run or in several (four times as long halves the interval).
The order matters: ABBA BAAB again and again comes back every eight blocks, and so does something in the game; it found gains that were none more often than
its interval says. This order goes on with all there was the other way round (ABBA BAAB, BAAB ABBA, and so on), which never comes back.

These can take turns; for all others the log says after 2,000 frames that nobody asked, and nothing is turned:

| Switch | What takes turns | Why it may |
|---|---|---|
| `LARP_PC_HOOKS_OPT2` | how the recorder finds the program of a draw again; whether the engine's waits split a list or end it | what is kept of programs is held against the engine's object before it is used; each wait is decided by itself either way |
| `LARP_PC_SCREEN_OPT2` | the memory of a frame's lists is kept or taken anew | the lists are empty between frames |
| `LARP_DLSS_CLEAN_PAIR` | the picture and its motion are cleaned by one dispatch or by two | the same texels, and both lie at home before and after (only where a DLSS picture is made) |

**To add one**, ask with `super::ab::ab_on!("LARP_PC_...")` where `says` stood behind a `OnceLock`; it costs no more. It may take turns if each use is
decided by itself, both ways leave everything as either expects it, and the picture is the same. What is read once when something is made is none of
these, nor what has to agree in several places of a frame (`LARP_PC_DLSS_SANITIZE_BATCH`: how a texture lies between frames), nor what makes textures
anew at each turn (`LARP_PC_RR_GPU_OPT` without masks).

### Proving our programs

About 160 of the title's programs run in a form we wrote anew (`shaders/replace`). The pack holds the title's own beside them (form 82), and
### Whose memory it is

`render/ledger.rs`. Windows says how much of the card's memory the game has, and each part of ours how much it asked for. The upscaler's library makes
textures with the same device, though, and the driver keeps programs there, so the sums do not meet. With `LARP_PC_RENDER_MEMORY=1` the ledger tracks
heap and committed-resource creation calls on the instrumented device, removes entries when objects are released and groups live allocations by library.
It reports both DXGI segments independently (process usage / raw budget), the effective local budget after the player's cap, and the signed difference
between local usage and tracked local allocations. A missing reading is N/A, not zero. The difference can be negative: allocation and residency are
different measures, sampled at different times; it does not measure the driver's memory. A sustained change of 16 MiB is logged. With
`LARP_PC_RENDER_MEMORY=<file>` the latest timestamped sample and live allocation sites replace the previous snapshot, largest sites first.
The Native-specific overlay can also display either valid segment. The shared overlay and memory-control paths keep their existing paired samples.

`LARP_PC_RENDER_PROVE=1` holds the two against each other while the game runs (`prove.rs`, `compared.rs`):

* A call whose turn it is runs three times on the same inputs: the title's own program, that once more, and ours, which the game goes on with.
  What the first two wrote is copied out and taken back, so nothing depends on two runs of the game being alike, and the picture stays ours.
* `proofs.txt` in the folder gets a line for each thing a call wrote and one for the call (`IN ALL`): `Same` bit for bit; `Near`, no number further off
  than its format's rounding; `Set`, a list with the same things in another order; `Restless`, no more apart than the title's own is from itself;
  `Different`. The numbers that led to it stand beside: how many differ and by how many steps of the format, the means, where, an example.
* The first call of a program that is `Different` is kept in `<hash>-<n>`: what each thing held before, by the title's twice and by ours; the
  next call has all it read too (`case.txt` names the files).
* A program has four turns at once, eight in the next seconds and then one now and then, each at another of its calls in the frame.
* Compute programs, and the pixel programs of draws. Not: draws inside a query or with part of the pixels of a quad, targets with several samples,
  the raw forms (they write another picture on purpose), and what has no form 82.
* It costs up to 640 MB of the card's memory and frames; it is no run to measure.

### Mesh programs outside the game

A mesh program is compared and timed without the game, on what it read in a frame of it.

* `LARP_PC_RENDER_KEEP_DRAWS=<file>` with a `shot`: the draws of the programs the file names are kept with all they read, in `<file>.kept`
  (`keep_draws.rs`; about 600 MB for the ground cover of a frame). A line of the file is a program and the entries it takes, `<hash> <slot>.<entry> ..`,
  or `follow <hash> <slot>.<entry> <stride> <first> <step> <count>`: numbers of textures in that buffer. `kept.txt` has the draws and what lies in
  which `<n>.bin`; `LOST` is what was not there or too large. `native/tools/meshes/ground-cover.txt` has the nine programs of the ground cover.
* `native/tools/meshes`: `b.bat replay` and `b.bat asm` make the tools (Visual Studio's compiler and the Windows SDK). `probe.py` and `asm.exe`
  make a program that also writes its outputs down, from the text of either one (`dxc -dumpbin`); `replay.exe <kept> <hash> compare A B` says for
  every output how often and by how much two of them differ, over all vertices, `time` how long the card takes for all the draws (programs in
  turns; `SMALL=1`: without their pixels; `SECS`). With a game beside it the lowest tenth of short runs is what repeats. `fill.py` stands in for
  the list of a packed draw's pieces, which is too large to keep: every group is taken for full. `synth.py` makes up draws that reach the
  branches a frame does not.
* `shaders/native`: programs of ours with the bindings of the translated ones ([MAKING_THE_PACK.md](MAKING_THE_PACK.md), "Mesh programs in the
  translation's terms"). The pack has both; to try one, `LARP_PC_RENDER_SWAP` takes `<hash>.mesh.dxil` and `<hash>.mesh-packed.dxil` from a folder.

Milliseconds for the draws of a frame by day, without their pixels (RTX 4080), and what else differs:

| program | draws, groups | usual form: translated, ours | packed form: translated, ours |
|---|---|---|---|
| `a6a6702e5c2a8ba9`, plants | 184, 2821 | 0.470, 0.285 | 0.355, 0.220 |
| `df4b2c7798c14c90`, plants that flutter and give way | 302, 2768 | 0.616, 0.430 | 0.477, 0.334 |
| `fd08d25a8c755b78`, things on one bone | 23, 633 | 0.188, 0.071 | 0.095, 0.037 |
| `0a2ea81ca59d6510`, the same with less handed on | 132, 532 | 0.067, 0.026 | 0.067, 0.026 |
| `29f7805ffefc2e63`, things on up to four bones | 36, 267 | 0.034, 0.019 | 0.034, 0.019 |

* In all five, in both forms, by day and by night: counts, triangles and SV_Position are the same bits. All values in 16 bits are too. Texture
  coordinates differ in the last place at a few vertices in a hundred. Normals and tangents of the plants are the same bits.
* The largest difference left is in the plants' motion: where a vertex was in the frame before differs at 82 of 267569 vertices in the picture
  (`a6a6702e5c2a8ba9`, by 0.012 pixels at the most) and at 298 of 231731 (`df4b2c7798c14c90`, by 0.058). By night at none. It is the translation that is
  off: it works some values out a second time for the frame before, free to be fused. On made-up draws where nothing moves it says at up to 67 of 68813
  vertices that something did; ours says so at none.
* SV_Position has to be `precise`. The depth pass draws some of `fd08d25a8c755b78`'s pieces first, with `3cb9c0c4c2b74d03`, and the main pass tests
  GREATER_EQUAL against that depth: one bit less, and what is behind shows. It costs nothing. In 139 frames the plants were drawn by no other program
  and in no other pass; shadows have maps of their own. A list of a frame's draws (`<shot>-list.txt`) says it: the same address at `T3` is the same mesh.
* What makes the plants slow is not the length of the chain of loads alone: a version with every load at the start and four gusts a turn had the
  shortest chain, held the most, and took 0.50 ms. For things on bones it is: fifteen to twenty loads one after the other, now seven.
* `1c451759513efb4c`, `867e520305f703b2`, `89a622617919c92a` and `fe660f2d6d57de76` have few groups and many pixels: another mesh program gains nothing.
* Compute programs that hold fewer values are not quicker for it. Eleven big ones for tiles (`f3c00fa863debb3b` and its kin) and `be6ce5d849d51127`
  were rewritten so that what only waits through their fullest place is made again after it: 8 to 28 % fewer values held in the DXIL, the same flow of
  data. The eleven took 0.914 ms before and 0.909 after, the last one 0.276 and 0.296 (one day run, 4 samples against 9). Whether the driver does
  this itself already was not looked into.
* `VW=56` or `72` for `replay.exe`: words a vertex, as `probe.py` made them (more than 28 values). `LOW=19,21`: words with a single half in them, whose
  upper bits nobody reads (the translation leaves something there). `synth_touched.py` is `synth.py` for `df4b2c7798c14c90`.

## Switches

| switch | |
|---|---|
| `LARP_INDIRECT_MESH=0` | Leave the per-instance mesh call untouched at startup. `off` also restores indirect execution for all batches. |
| `LARP_PC_MAP_RESOLUTION=1` | Experimental. Render pause map targets at the selected output size when it is smaller than the UI plane and has the same aspect ratio. The HUD keeps its original size. Downscaling requires the stock map shader. On 4:3 output with a 3840×2880 interface, this option also extends the map menu background to the top and bottom without resizing the list. Unset by default. |
| `LARP_PC_RENDER_PACK=<file>` | the finished programs, with the list of the engine's pipelines beside them (`.pipelines`); without it `render.pack` beside the program |
| `LARP_PC_RENDER_COMPILE=<threads>` | compiles every pipeline that is not kept yet, and ends; the title does not run |
| `LARP_PC_RENDER_PREPARE=0` | the start does not look whether pipelines are missing, and compiles none before play |
| `LARP_PC_STATE_SCAN=0` | count descriptions again during preparation and preload, keep the usual quarter free and omit the recording gap |
| `LARP_PC_RENDER_REST=<n>` | on so many threads what was left after "Play now" is compiled beside the game; `0` or unset: only when it is wanted, or at the next start |
| `LARP_PC_STALE_CACHE_REPAIR=0` | the game does not look whether Windows lost finished pipelines, and none are gone through again because of it |
| `LARP_PC_DRIVER_EPOCH=0` | on AMD's cards: a start does not look whether the driver's own shader cache was emptied since everything was compiled (`finished.rs`) |
| `LARP_PC_RENDER_KEEP=0` | compiled pipelines are neither kept nor used from disk |
| `LARP_PIPELINE_WAIT_MS=<ms>` | in the world, draws that come again with each frame wait so long a frame for pipelines, all together (8); `0`: every draw waits until its pipeline is there |
| `LARP_PC_NO_DROP_ONCE=0` | draws the engine may make only once are left out as well when that time is over ("Draws that are never left out") |
| `LARP_PIPELINE_EH=0` | restore all original interface builder requests and automatic PC warmups (`off` also works) |
| `LARP_PC_STARTUP_PRELOAD=0` | only what lists name is made ahead (`drawn.bin`, `often.bin`), as before `preload.rs` |
| `LARP_PC_PRELOAD_ALL=1` | as many pipelines as there is memory for are made ahead, and stay; what is left when play begins goes on one by one |
| `LARP_PC_PRELOAD_LIMIT=<n>` | the same for `n` altogether (`auto`: as without it) |
| `LARP_PC_PSO_USED_FIRST=0` | the forms that fade of what lists name are not made at the start, only when play asks for them |
| `LARP_PC_PRELOAD_WAIT=0` | the game begins at once. Without it, it begins when what is made ahead is there, at most 75 seconds later, behind the window with "Play now" |
| `LARP_PC_TARGET_SPARE=0` | no texture the card draws into is made ahead: the recording threads make each when they need it ("Targets made ahead") |
| `LARP_PC_RENDER_PLACED=1` | on cards of NVIDIA's, targets in formats a screen can show get a heap each of exactly their size ("Targets in heaps of their own"); `NV_PLACED_RT=0` keeps it off |
| `LARP_PC_RENDER_PIPELINES=<n>` | so many pipeline states stay at the most, whatever memory the PC has (few of them: a test of taking away and making again) |
| `LARP_CARD_BUDGET_MB=<n>` | the game takes no more of the card's memory than this (4096, 6144, 8192, 10240, 12288) |
| `LARP_RRB=1` | textures of the files that the card has no room for lie in the PC's memory |
| `LARP_PIPELINE_RELEASE=0` | no pipeline state is taken away while the game runs, however many there are |
| `LARP_FOG_TARGETS=0` | the fog program `d9978c76c746d809` of a pack made by 0.7.1 or before writes where it did then (blocks in the sky and clouds). Usually its table is put right as the pack is read, since such a pack is played with until the new one is made. In the classic version: an older `shader-replace` folder's `.tuavs` for it is not refused |
| `LARP_FOG_FILTER=1` | smooth fog and smoke after reconstruction. Defaults to `0`. `DARNER_FOG_FILTER` is the fallback when the primary variable is absent or empty. |
| `LARP_WHAT_LIMITS_FPS=1` | the panel that says what limits the frames (F2) is there from the start |
| `LARP_PC_RENDER_LEARN=0` | tells the driver every second that what it learnt about the programs is of no use any more, so that it compiles none again beside the game (`driver.rs`) |
| `LARP_D3D_BG_WORK=0`, `1`, `fixed` | whether the driver may compile programs anew beside the game: not on NVIDIA's cards, by default. Windows forbids it only on a PC in developer mode (`driver.rs`) |
| `ray_reconstruction = force on`, `LARP_RR_FORCE=1` | Ray Reconstruction stays on a card with less than 9.5 GiB for us while pictures are generated or memory is short (`rr.rs`) |
| `LARP_AMD_GLASS_PREPASS=1`, `0` | on AMD's cards: the program for the depth of panes of glass is made on all, or on none; by default on RDNA 3 alone (`guard.rs`) |
| `LARP_DLSS_EXPOSURE_SCALE=<number>` | what the exposure DLSS Super Resolution finds itself is multiplied with; `0.25` by default, `1` as it was before. Not with Ray Reconstruction, which never finds it itself (`dlss.rs`) |
| `LARP_FSR_AUTO_EXPOSURE=0`, `LARP_FSR_PRE_EXPOSURE=<number>` | FSR has the engine's exposure alone; and this for what the picture was multiplied with (`fsr.rs`) |
| `LARP_ANR_PRE_EXPOSURE=<number>` | ANR's Ray Reconstruction is always told that the picture was multiplied with this (1: what the engine says), instead of a number that fits how bright the picture is (`anr_light.rs`) |
| `LARP_SWAP_BUFFERS=<2 to 4>` | buffers of the window (3) |
| `LARP_XESS_ALLOW_TEARING=1` | pictures shown by Intel's library do not wait for the screen's refresh either |
| `LARP_DRIVER_THREADS=0`, `1` | By default the driver's `D3D Background` threads stay on all slower cores (E-cores) of an Intel that has two kinds of cores and at least four slower ones; elsewhere Windows schedules them. `0` leaves them to Windows everywhere. Set `1` to restore pinning to the two highest-numbered logical processors available to the process when at least twelve are allowed (`driver.rs`). |
| `LARP_FRAME_GENERATOR=anr` (the option `frame_generator`) | Apex Neural Rendering makes the pictures between the engine's (`anrfg.rs`, experimental), one to five to a frame on any card, from the folder `LARP_ANR_PATH` names or `anr` beside the program. Shown and paced as FSR's are. With two or more to a frame the engine's next present waits until the card has made the last one's pictures, so that none come too late to be shown. While it gets ready the frames are shown as they are |
| `LARP_PC_PLACEMENT_OPT=0`, `1` | By default, on an Intel that has two kinds of cores and SMT, with `LARP_CORES=auto` and the game unbound, the main and queue threads prefer the fast cores that drawing and recording prefer (`engine/placement.rs`). `0` turns this off. `1` also gives the draw and recording threads distinct ideal processors. |
| `LARP_FRAME_GENERATOR=xess` (the option `frame_generator`) | Intel makes the pictures between the engine's (`xefg.rs`): `libxess_fg.dll` and `libxell.dll` from `LARP_XESS_PATH` or the folder `xess` beside the program. The window's buffers are Intel's then, which shows the pictures at even steps itself; Reflex and Frame Warp rest, Intel's latency library is at work in their place. One picture to a frame, up to three on Intel's cards. Switched while the game runs |
| `LARP_PRESENT_UNLOCKED=0` | the thread that shows generated pictures keeps the window's lock during a present ("Long frames") |
| `LARP_PC_SUBMIT_WARM=0` | calls that hand lists over are not looked at: no line for one of 5 ms or more, and copies that go ahead of a frame's end are in no sum ("Calls that take long"). Nothing is warmed either way |
| `LARP_CARD_BUSY=driver` | NVIDIA's driver is asked once a second how busy the card is, whether anybody sees it or not; otherwise the figure is our own clock's (`work.rs`) |
| `LARP_FRAME_GENERATION_EVEN=0` | the first generated picture of a frame is shown at once; otherwise it waits, half a step at the most, until a step has passed since the last picture (`generate.rs`, `Pace`) |
| `LARP_FRAME_GENERATION_OVERLAP=0` | with AMD's generator, what is left of a frame's pictures is not kept for its time when the engine's next frame is here: the engine's own is shown at once ("Present") |
| `LARP_PC_RENDER_ROWS_ALL=1` | whatever the card writes into plain rows goes to the title's memory at the frame's end, whether anybody there can read it or not ("What the processor reads") |
| `LARP_PC_RENDER_ROWS_SAID=1` | the log says each of those copies |
| `LARP_PC_RENDER_ROWS_LATE=0` | a list of a compute queue copies its rows in front of its word, and the graphics queue waits for that too ("What the processor reads") |
| `LARP_PC_RENDER_SHARED=1` | opt into shared memory with staged VRAM copies when local upload heaps are unavailable. The Native renderer also accepts `bus` for direct reads over the bus. Use `1` with the launcher because its preflight does not recognize `bus`. Classic remains the default. |
| `LARP_PC_DESC_EH=0` | the engine fills the tables its passes share entry by entry, and each entry is told of twice ("Copies of records") |
| `LARP_PC_DEFER_VIEWS=1` | force six-frame descriptor heap rotation. `0` disables it. By default Native checks for `wine_get_version` in `ntdll.dll` once and enables rotation on Wine and Proton. |
| `LARP_PC_TEXTURE_FADE=0` | Show changed streamed mip ranges immediately. The default transition takes 250 ms. |
| `LARP_ULTRAWIDE=1` | the size of the picture, the camera's angle and the size of the interface come from `ultrawide\uw-options.ini` beside the program, made at the first such start (`engine/wide.rs`). A `resolution` the engine does not list comes before it. `0`: at such a size the interface keeps 16:9 in the middle instead of taking the whole width |
| `LARP_PC_SCALE=<0.2 to 1>` | how much of the output's width and height the title draws itself under its own upscaler (`scale.rs`). Its own is two thirds: 1706x960 for 2560x1440. 1 draws every pixel |
| `LARP_PC_SPACE_DIRECT_TAIL=0` | without Resizable BAR (`LARP_PC_RENDER_SHARED=1`) the end of the frame arena, which the processor reads too, gets a copy in ordinary memory, and the card reads that one |
| `LARP_PC_SPACE_BURST_STOCK=0` | a card of more than 8 GB gives its empty buffer heaps back, and makes none ahead, as soon as its caches have to go; otherwise it keeps that stock until less than 256 MiB are left |
| `LARP_PC_RENDER_GPU_UPLOAD=0` | Windows is taken not to have heaps of the card's that the processor writes, to try those of NVIDIA's driver |
| `LARP_UPLOAD_HEAPS_OPT_IN=0` | a Windows before 11 24H2 is not asked for heaps of the card's that the processor writes |
| `LARP_VSYNC=1` | every present waits for the screen's refresh, including generated pictures |
| `LARP_ASYNC_COMPUTE=0` | the launcher CPU profile can select direct dispatch queues and lists at startup. The default uses compute queues. The title's own async setting is separate |
| `LARP_PC_HAND_OVER=0` | leave the original 32-list graphics batch check in place at startup. Also accepts `off` |
| `LARP_MIP_BIAS` | stable by default, auto, auto-soft, off or a numeric offset clamped to ±16. Zero keeps the sampler's secondary bias |
| `LARP_NO_TEARING=1` | presents are left to the desktop, which shows them with the refresh |
| `LARP_PERF_OVERLAY=mini`, `=full` | the figures (F3, F9) are there from the start: the thin strip, or all of them |
| `LARP_PERF_MINI=0` | F9's first size is the small card of before instead of the thin strip |
| `LARP_PANEL_CORNER` | the corner of F9's panels: `top-left`, `top-right`, `bottom-left`, `bottom-right`; goes before the setting `panel_corner` |
| `LARP_PANEL_SMALL_DETAIL=0` | the strip without the frame time, the 1% low and the RAM |
| `LARP_ANISO=<0 to 16>`, `LARP_ANISO_ALL=0` | Slanted surfaces use 16 samples by default, including trilinear samplers. Set `LARP_ANISO_ALL=0` to restrict this to anisotropic samplers or `LARP_ANISO_16=0` to use the engine's settings. |
| `LARP_PC_STATIC_ANISO=0` | the anisotropic samplers in programs (ground and other surfaces) keep the engine's 2 to 8 samples instead of 16. They keep them too where `LARP_ANISO` is not 16 |
| `LARP_PC_RENDER_WAIT=0` | a draw whose pipeline is not made yet is left out instead of waiting up to 60 s |
| `LARP_PC_RENDER_RAYS=0` | no structures for rays are built: all are empty |
| `LARP_PC_RENDER_OVERLAP=0` | Ray Reconstruction and what follows it in a frame run on the engine's queue, not beside the next frame; `says`: the log has all that stands in the way |
| `LARP_PC_RENDER_OVERLAP_GENERATED=0`, `LARP_PC_RENDER_OVERLAP_NEURAL=0` | not with DLSS's generated pictures; not with neural rendering |
| `LARP_PC_RENDER_SIDES=<name>[+<name>][,<frames>]` | the old and the new way of something take turns within one run, and the log says what a frame gains (`sides.rs`): `overlap`, `depth` |
| `LARP_PC_AB_SWITCH=<NAME>[+<NAME>][,same][,block=<frames>][,skip=<frames>]` | a switch is turned off and on every 12 frames of one run, and the log says what a frame gains (`ab.rs`, "A switch against itself in one run"); not together with the one above |
| `LARP_PC_RENDER_RUNS_ON=0` | the engine begins a frame only when the card is done with all of the one before the last, its end too |
| `LARP_PC_RENDER_BESIDE=0` | neural rendering and generated pictures are made on the engine's queue, not beside the next frame |
| `LARP_PC_DLSS_CPU_FAST=0` | what the engine asks its upscaler (where the next picture lies within a pixel) waits again while DLSS or Ray Reconstruction records a picture (about 0.27 ms with an RTX 4080, longer while a feature is made); the answers are the same. While FSR or XeSS is in use it always waits |
| `LARP_MESH_TRIM=0` | mesh programs hand on what no pixel program reads ("Outputs that nothing reads"); `all`: also those of which the card holds eight and more leave it out |
| `LARP_MESH_PACK=1` | mesh programs hand on values of 16 bits two to a word where the card holds fewer than eight groups (off by itself); `all`: wherever it gives more room |
| `LARP_NATIVE_MESHES=0` | the title's mesh programs as translated, none of those written anew (`shaders/native`) |
| `LARP_PC_MESH_2EE0=1` | opts back into the embedded `2ee026ab4e20bbd5` mesh override (off by default to avoid local light/shadow flickering) |
| `LARP_PC_RENDER_NAMES=1` | pipelines carry the names of their programs, for a profiler of the card's maker |
| `LARP_T4_P78_BUILDS=1` | structures for rays are built beside the graphics queue, not in the engine's order on it |
| `LARP_PC_RENDER_TIMES=1`, `=2` | the card's clock (`LARP_CARD_TIMES=1`: the first) |
| `LARP_CAPTURE=<folder>` | pictures of what the window shows, at half the size (`LARP_CAPTURE_FULLRES=1`: whole): of the frames 1, 2, 4, 8 and so on, or of those `LARP_CAPTURE_FRAMES=<n,n,..>` names. A file `now` in the folder asks for one more, or for as many as `LARP_CAPTURE_FRAMES=<n>` says; `LARP_CAPTURE_WORLD=1` counts from when the world is there, every `LARP_CAPTURE_WORLD_EVERY` frames (8) (`capture.rs`; docs/visual-regression.md) |
| `LARP_FRAME_TIMES=<file>` | every five seconds a line more in it: the clock in milliseconds and how long each frame took, in microseconds |
| `LARP_PIPELINE_WORKERS=<low, medium, high, max or 1 to 32>` | threads that make pipelines, at the start and in play (`LARP_PRELOAD_THREADS`, `LARP_PRELOAD_CPU` are older names) |
| `LARP_IN_PLAY_WORKERS=<n>` | so many of them at the most make things ahead of their time while one plays (six; `LARP_IN_WORLD_PIPELINE_WORKERS` too), and so many compile what was left after "Play now" (none) |
| `LARP_PIPELINE_BANNER=off`, `=startup`, `LARP_HIDE_PIPELINE_BANNER=1` | no note while a draw waits for a pipeline in play |
| `LARP_REFLEX_FRAME_LIMIT=1` | NVIDIA's driver holds the frame limit as well, if nothing is generated; `LARP_SL_REFLEX_LIMIT=base`, `=output` or microseconds: with generated pictures too |
| `LARP_SHARPEN_RCAS_TILE=1` | the sharpener for pictures of light reads each pixel once for a group; the same picture |
| `LARP_NR_ENCODE_ONE_TAP=0` | the picture the neural model sees is the mean of four samples at its own size too, where they are all one pixel |
| `LARP_PC_JOB_LOOK=0` | the engine's workers sleep at once when there is no work; so it is by itself while a mod is loaded |
| `LARP_PC_RENDER_TIMES_NAMED=<n>` | how many kinds of work it names (36, and 14 kinds of draws) |
| `LARP_SHADER_REPLACE=0`, `LARP_SHADER_REPLACE_SKIP=<hash>,..`, `LARP_STEADY_SHADOW_EDGES=0` | the title's own programs run in the place of Tequila's: all, these, or the four of the edge of the sun's shadow (`theirs.rs`; the pack's form 82). What is then missing is compiled before play. A folder as `LARP_SHADER_REPLACE` changes nothing |
| `LARP_RDNA2_BENT_CONES=0` | Radeon RX 6000 with ray tracing: the pack's own program for the bent cones runs instead of the one that keeps a negative tilt (`renewed.rs`) |
| `LARP_RDNA2_NIGHT_SHADOWS=0` | Radeon RX 6000 with ray tracing: the pack's own upscaled pixel pass runs instead of the dark-shadow exposure compensation (`pack/night.rs`) |
| `LARP_STEADY_INDIRECT_LIGHT=1` | opts into the updated indirect light program (`renewed.rs`) to reduce flashing soft spots on small surfaces, and dots of light and patches that jump on far ceilings beside small lamps. Leaves, twigs and whatever else sways are not held as the rest is: they take the light kept for the likest pixels around them (see the next row). Off by default from 0.8.1; Steady Indirect Light in the launcher |
| `LARP_STEADY_LEAVES=1` | with the light above, and off by default. Without it, leaves, twigs and whatever else sways take the light kept for the likest pixels around them, over up to 48 frames (`LEAF_FRAMES`); with Max Ray Tracing and without the light above, so does the ground beside them. With it they keep up to eight frames, are looked for around and averaged with their neighbours like all else, but are still not held for the 32 frames. It calms thin cover; where neighbouring pixels share one grain it changes little (`34fb51b8a0312e82_leaves.dxil`). Read at the start |
| `LARP_STEADY_STRAIGHT=0`, `=1` | which of two builds of the light above runs, on any card. They make the same picture; one reads the sixteen near pixels of the reflections one by one with a branch for each, the other (`34fb51b8a0312e82_straight.dxil`) four at a time without. Without it, an RTX 50 has the second and every other card the first: the second takes 5 % off the pass on an RTX 5070 Ti, and a form much like it (all sixteen at once) added 13 to 15 % on an RTX 2080. `LARP_PC_RENDER_TIMES=2` says what the pass takes. Not with `LARP_STEADY_LEAVES=1`, which has a build of its own. Read at the start |
| `LARP_PC_RENDER_LEAN_LISTS=0` | a list for graphics begins with a wait for everything again, though the one before it ended with one, and textures go home and back where the engine only splits a list |
| `LARP_PC_RENDER_EXACT_WAITS=0` | every wait the engine asks for is one for everything |
| `LARP_PAIRED_GROUPS=0` | a group of the card does one of the engine's everywhere |
| `LARP_PC_RT_BUILD_WARM=0` | AMD's cards: the driver compiles its builder of structures in the game's first build, not beside the loading |
| `LARP_PC_RENDER_TOP_BUILD=1` | a trial: structures of instances are built as the engine asks (fast to build), not to be traced fast |
| `LARP_PC_BUFFERS_V3=0` | an unlock of a whole buffer is compared with a copy of the bytes sent before, not with sums of its blocks ("Memory") |
| `LARP_PC_BUFFER_PROFILE=1` | the log's line on buffers says where the time and the bytes of unlocks went, and names the kinds of buffers that cost most |
| `LARP_PC_RENDER_CACHED_CHECK=1` | looks for what the engine wrote into memory it shares with the card and never said it is done with (slow) |
| `LARP_PC_RENDER_LOOK=<hash>+<hash>+rays` | with a `shot`: what these programs were given, word by word, what they wrote, and all that rays can hit |
| `LARP_D3D12_DEBUG=1` | the debug layer of Direct3D (very slow) |
| `LARP_PC_RENDER_TRAIL=0` | when the card is lost nobody knows what it was at |
| `LARP_D3D12_DRED=1` | when the card is lost: which command of which list it was at, by name; every instance of a ray list is looked at (slow). `hw`: without the names and the look; `faults`: only the address it could not read |
| `LARP_STARTUP_STALL_S=<s>` | before play: so long without one more finished pipeline (240), and the game begins without the rest; 0: it waits |
| `LARP_COMMIT_GIVE_BACK=0` | card memory that was refused is not asked for once more |
| `LARP_D16_BIAS=0` | the depth bias of lamp shadows is taken as the engine says it, not in steps of the card's depth |
| `LARP_PC_EH_EXTRA=0` | every depth bias of a shadow is a pipeline of its own again (`list_bias.rs`) |
| `LARP_VRS_ALLOW=1` | opt-in D3D12 Variable Rate Shading Tier 1 (`RSSetShadingRate` on slot `+0x3F0`, pass-through combiners only); strictly off by default because coarse 2x2 shading can soften shadow edges and reflections |
| `LARP_PC_RENDER_PROVE=1`, `=<hash>+<hash>` | all our programs, or these, are held against the title's own ("Proving our programs") |
| `LARP_PC_RENDER_PROVE_TO=<folder>` | where what comes of it goes (`tequila-proofs` in the folder for temporary files), 8 GB at the most |
| `LARP_PC_RENDER_PROVE_MOST=<n>` | so many calls of one program (48) |
| `LARP_PC_RENDER_PROVE_WHOLE=<hash>+<hash>` | the first calls of these are kept with all they read, whatever comes of them |
| `LARP_PC_RENDER_KEEP_DRAWS=<file>` | with a `shot`, the draws of the mesh programs it names are kept with all they read ("Mesh programs outside the game") |
| `LARP_PC_RENDER_SWAP=<folder>` | `<hash>.<stage>.dxil` in it run in the place of the pack's |
| `LARP_PC_RENDER_EVERY=<frames>` | how often the counts are logged |
| `LARP_PC_RENDER_LATE_FILES=<ms>` | every texture of the files comes so much later (to find work that does not wait for one) |
| `LARP_PC_RENDER_LATE_FRAMES=<ms>` | the data of every frame is copied so much later (to find work that does not wait for it) |
| `LARP_PC_BUSY_THREADS=0` | no line of which threads are busy ("Busy threads") |
| `LARP_PC_RENDER_LOOKS=1` | while a long frame goes on, the log gets the stacks of all threads ("Long frames") |
| `LARP_PC_HITCH_CHAIN=1` | the log says of a long frame which thread held it up, wait by wait back from its picture ("Long frames", "Wait by wait") |
| `LARP_PC_RENDER_WATCH=<width>x<height>x<format>` | logs every call, in every frame, that writes a texture of this size and format of the card's |
| `LARP_PC_RAW_UAV_TWIN=0` | skip creating a raw `R32_TYPELESS` view twin when a typed `R32_UINT` table UAV is bound to a raw shader slot (previous behaviour) |

## Its neighbours

| `LARP_PC_RENDER_MEMORY=1`, `=<file>` | the log says who has the card's memory, and the file from where in the code ("Whose memory it is") |
| | |
|---|---|
| `system/window.rs` | the window; it hears how large the pictures are |
| `system/memory.rs`, `streamed.rs` | the game's memory; the renderer hears of memory before it goes back (`memory_goes`), and lends the engine's own allocator for the device's few structures |
| `system/files.rs`, `reads.rs` | reads into textures (`landing`, `landed`) |
| `system/ending.rs` | the end when the card is lost, with what is known of it (`crash.rs`) |
| `engine/textures.rs` | the engine's streaming of textures, which names them by handles (`handles.rs`) |
| `generate.rs`, `dlssg.rs`, `screen_generated.rs` | `frame_generation`: pictures between the engine's frames, by DLSS (`nvngx_dlssg.dll` in the folder `dlss` beside the program, or where `LARP_DLSS_PATH` says) |
| `frames.rs` | which frame it is, how long one takes at least, what the log says about them |
| `pictures.rs` | pictures of the window for whoever asks |
| `libraries.rs` | what the game asks of the console's graphics libraries: the device, sizes of structures, the few that have a meaning here |
| `driver_profile.rs` | NVIDIA's profile for the program: room for all of its shaders; how busy the card is, where our own clock does not work |
| `src/panels/` | what of ours lies over a picture |

## Upscalers

`upscaler.rs` has the player's choice and the engine's questions about it, `dlss.rs` the engine's calls to its upscaler, which are answered in a
list of ours where they stand.

| Setting | Environment | What it does |
|---|---|---|
| `upscaler` | `LARP_UPSCALER` | `dlss`, `fsr`, `xess` (`xess.rs`; Intel's `libxess.dll` from `LARP_XESS_PATH` or the folder `xess`, loaded only for this choice), `anr` (`anr.rs`, experimental; `anr.dll` and its files from `LARP_ANR_PATH` or the folder `anr`; until it is ready the best of the others does it), or `off` for the engine's own (then `LARP_PC_SCALE` says how large it draws). Not set: DLSS where the card has it, else FSR where its library is there, else the engine's own. `LARP_UPSCALER=off` loads nothing of NVIDIA's or AMD's at all |
| `upscaler_mode` | `LARP_UPSCALER_SCALE` | how much of the output's width and height is drawn: `quality` (two thirds) if not set |
| `fsr_version` | `LARP_FSR_VERSION` | which FSR upscales: `auto` (the library's choice: FSR 4 where the card has it) if not set, or `3.1`. Where the one tried first is refused, the library's choice and then each FSR 3 follow. Frame generation is not touched by it. With `fsr4_int8` the player's library is asked: one with FSR 4 alone goes on with that |
| `ray_reconstruction` | `LARP_RR` | DLSS takes the noise out of traced light too (`rr.rs`): `off` if not set |
| `rr_preset` | `LARP_RR_PRESET` | the model for that, a letter: D if not set; E stands in for F where the driver is older than 580.00 |
| `dlss_preset` | `LARP_DLSS_PRESET` | DLSS model A–O or an unsigned 32-bit number. Automatic selection tries M with K as fallback, or K on older cards |
| `fsr4_int8` | `LARP_FSR4_INT8` | from the next start: FSR with the player's `amd_fidelityfx_upscaler_dx12.dll` in `%LOCALAPPDATA%\darner\fsr4-int8`, in a copy of AMD's folder; not with `LARP_FSR_PATH` |
| `upscaler_sharpening` | `LARP_SHARPENING` | how much the picture is sharpened after it (`sharpen.rs`), 0 to 1: 0.2 if not set. Nothing with the engine's own |
| `upscaler_sharpener` | `LARP_SHARPENER` | with what after DLSS: `rcas` or `cas` |

The first two and `fsr_version` count while the game runs: once a choice has stood for 1.2 s and the world is there, the engine is asked for its frame reset, which makes its
targets anew; the log says `upscaler: from now on ...` when it did. `LARP_DLSS_PATH`, or the folder `dlss` beside the program, has `nvngx_dlss.dll`. `LARP_FSR_PATH`, or the folder `fsr`, has AMD's `amd_fidelityfx_loader_dx12.dll` and
`amd_fidelityfx_upscaler_dx12.dll` (`fsr.rs`). AMD's library records with the older kind of barriers, so what it reads leaves home for
`SHADER_RESOURCE` and what it writes for `UNORDERED_ACCESS`, and all of it is at home again behind it. FSR sharpens by itself, with the same strength. What DLSS made
is sharpened with the Classic programs (`shaders/sharpen.hlsl`, `nis.hlsl`). HDR CAS also limits the linear peak to 5/3 of the brightest
of the five colour taps, preventing bright diagonal neighbours from causing white dots. It scales all three channels together.

Ray Reconstruction wants `nvngx_dlssd.dll` beside `nvngx_dlss.dll`. It needs the surfaces' colours, normals and roughness, how far mirrored light
went, and the camera; all of those are the engine's, found by the formats of its targets and by a few of its programs. What is not found is said once
(`Ray Reconstruction: a picture without it`), and DLSS makes that picture alone. Where DLSS's own feature is not there the last clean picture stands for one or
a few such pictures (`LARP_RR_HOLD_FRAMES`, 8 at the most; 0: none), and those of a menu are only made large evenly. On a card with 10 GiB or more that feature is made
beside Ray Reconstruction's when there is room (`LARP_RR_PREWARM_SR=0`: not; `LARP_DLSS_KEEP_SR=1` or `0`: it always stays, or never). It can be switched while the game runs. The engine's own filters of mirrored light stay on with it, as in
Tequila; `LARP_TITLE_DENOISERS=reflections` leaves them out from the start, `0` their histories too. Native captures visible water and the signed reflection distances on the GPU
(`rr_reflections.rs`). Water is left out unless `LARP_RR_WATER=1` asks for it (v1.0.0 had it in by default). Set `LARP_RR_GPU_DISTANCE=0` to use the older distance copy (`rr_hit.rs`).
`LARP_RR_HIT_DISTANCE=0` disables both distance captures.

Consecutive RR pictures with matching cameras can supply `GBuffer.SpecularMvec`. Set `LARP_RR_SPECULAR_MOTION=0` to disable this guide.
`LARP_PC_RR_MOTION_OPT=0` keeps camera reprojection and skips object tracking and its GPU buffers. With tracking enabled, opaque reflection
hits use the nearest instance of the same BLAS within four metres. The low 24 bits of InstanceID can break an exact distance tie only after
two consecutive unambiguous matches, and only when one tied candidate has that nonzero ID. The visibility mask never counts.
A missing hit buffer skips the search and pairing passes while the current instance list still becomes history. Each matched instance
stores three rows of the relative transform minus identity, with the camera offset included (48 bytes).
With Max Ray Tracing an endless sample of what is mirrored counts as none everywhere (`LARP_RR_RAW_FINITE=0`: not where no ray was traced, as before;
packed, it was a white dot that nothing behind it could tell from light).

What DLSS, FSR and XeSS read is a copy without texels that are no numbers (`dlss_inputs.rs`; `LARP_DLSS_SANITIZE`, `LARP_DLSS_SANITIZE_FILL`,
`LARP_UPSCALER_SANITIZE`), and DLSS gets the engine's masks (`LARP_DLSS_BIAS_MASK`, `LARP_DLSS_MASK_COMBINE`). Features are made on a thread as soon as the
engine begins with its upscaler (`LARP_UPSCALER_AHEAD=0`: by the first picture). The engine draws in steps of 16 pixels and never more than 4096 in a row.

## Frame Warp

`warp.rs`, for `frame_warp = on`, turns a picture just before showing it. Tequila 0.6.0's own programs (`warp/own.rs`, `warp_own.hlsl`) run by default.
`LARP_FRAME_WARP_BACKEND=ngx` requests the player's own `nvngx_latewarp.dll`, version 310, on cards with DLSS. It is looked for beside DLSS's libraries
and in `LARP_LATEWARP_PATH`. If it is missing or fails, and always in the first person, Tequila uses its own programs.

* What the mouse and the right stick said after the engine read its camera comes from `tequila-input`'s `aim.rs`; `warp/foretell.rs` makes an angle of it. By
  how much a count of the mouse turns the camera is checked against the camera itself, and until that is known nothing is turned.
* `frame_warp_reach` (`LARP_FRAME_WARP_MAX_DEG`) is the most a picture is turned, 1.9 degrees if not set: from 2 on NVIDIA's library works another way, which can
  leave holes.
* In the first person the eye is carried on too, by at most 15 cm, unless a vehicle is driven. Ours then moves each thing by its depth: what is nearer than
  0.75 m (hands, weapon) stays, and what comes into view behind something is what was seen there before.
* For NVIDIA's library `warp_edges.hlsl` lays 96 mirrored pixels around the picture, so that the strip a turn brings into view shows something.
* The interface and the panels are laid over it afterwards and stay where they are. A picture with the interface in it is not turned.
* With DLSS frame generation the engine's picture is turned before the others are made from it, only about the eye, and `warp_field.hlsl` writes for DLSS where
  everything went. If DLSS refuses that, pictures of that size are not turned any more.

`LARP_FRAME_WARP_...`, for trying: `WITH_FG=0` (not with generated pictures), `FG_FIELD=0` (DLSS is not told), `EDGE_PAD=<0 to 256>`, `ORBIT` and `PITCH` (the
camera behind a person moves as it turns), `INPUT_DELAY_MS`, `TRACE=1` (every turn in the log). The log says `Frame Warp: turns the pictures now` at the
first one, and with the figures how many there were and how it stands. Nobody has yet seen the game run with it.

## Full-detail reflections

The engine traces reflections in water, on glass and on solid things on half the grid, except at Ultra. `full_reflections` (or `LARP_FULL_REFLECTIONS=1`;
off by default) takes the three switches for it from the qualities low, medium and high, before the engine runs (`engine/ultra.rs`), so it counts from the
next start. Nothing else of Ultra comes with it and no program changes. With Max Ray Tracing the whole grid is there already.

## Ray-traced lamp shadows

The five normal lamp traces share `shaders/native-replace/07c93bfb77fecebb.compute.hlsl`. One group covers four 8 × 8 tiles in
`96ccb14ef981fd85`, two in `0e64f14fae060d04` and one in each of the other three. All tiles finish the first ray before any tile decides
whether to trace three more. Only the two waves of a tile share its vote. Every wave in the group must reach the same barriers, even when
neighbouring tiles take different numbers of rays. Run `python shaders/native/test_lamp_shadows.py` with DXC to check the traces and both blurs.

These are form 0 programs in `render.pack`. Rebuild `tequila.exe` with `native-pack` so the pack recipe picks up the changed DXIL at startup.
Replacing `tequila_native.dll` alone leaves the previous programs in the pack. Form 81 has separate sources.

## Raw rays for Ray Reconstruction

Max Ray Tracing (`beer_rr`, or `LARP_RR_RAW_TITLE=beer`, which goes before it; off by default) counts from the next start, for the engine is changed for it
before it runs (`raw_title.rs`: eight places, all or none). It needs DLSS, Ray Reconstruction and forms 80 and 82 of the pack; what is missing is in the log,
and everything is as without it then. While Ray Reconstruction works, reflections are traced for every pixel that is drawn and reach it as they came
(`raw.rs`); what a ray finds on the screen itself has its light from the last frames' drawn pictures, mixed without their jitter
(`raw_seen.rs`); the quality of reflections stays at Ultra, and another upscaler has to wait for the next start. `LARP_RAW_SHADOWS=sun` or `1` does the same for
shadows (`raw_shadows.rs`, form 81), from picture to picture. The programs of both are compiled before play. Nobody has yet seen the game run with either.

Few rays of water find a lamp, and each that does would flash. With `LARP_RR_WATER` on, F10 > Ray Tracing has for that, at once:

| Setting | What it does |
| --- | --- |
| `water_steady` | what a ray brings above 8, 4 or 2 times the usual around it is gathered over some 24, 48 or 48 frames (`low`, `medium`, `high`; off by default) |
| `water_brightness` | shows that light up to four times as bright, and nothing else of the water |
| `water_sharpness` | `softest` spreads the light of few rays along the reflection, `sharpest` leaves it as the waves shape it, with more spots |

They have no variables (`rr_glow.rs`, `raw_water.hlsl`). `LARP_RR_RAW_WATER_TRY=<file>` goes before them, for trying single numbers while the game runs.

## Light by paths (VIPT)

`render/vipt.rs`, F10 > Ray Tracing > VIPT Path Tracing (`vipt`; off by default), after VIPT 0.4.2 by noasden. It is a hybrid: the engine draws its surfaces and
shades the picture at the end as ever, but the light that falls on each pixel, what each mirrors, the light of lamps and the sun's shade come from paths of ours.
Those go through the structures the engine builds for its own rays ("Structures for rays"), with its materials, textures, lamps, sun and sky. Ray Reconstruction
makes a picture of it, so it runs only with ray tracing, DLSS and Ray Reconstruction on. It turns none of them on by itself. It is not the path tracing of
`path_tracing`, and waits while that is on.

| Setting | What it does |
|---|---|
| `vipt` | `on` or `off`, from the next frames on |
| `vipt_profile` | `light`, `normal`, `high` or `max`: 1, 1, 2 or 4 paths for each pixel that go on 3, 6, 6 or 8 times. With `light` every other pixel sends no new path while it still knows a way |
| `vipt_split` | the left half of the picture keeps the game's light, to compare |

They have no variables. `LARP_VIPT_QUALITY` is for what this renderer puts right on top of VIPT 0.4.2 (below): `0` leaves it out and a number such as `0x3` keeps those
bits alone. Once VIPT has been on since the start, End turns it off and on again and Shift + End does what `vipt_split` does, both until the game closes
(`panels/mod.rs`); a key the player has for something else stays that.

* **Where it stands.** `vipt/record.rs` is a part of the recorder. Before some of the engine's dispatches ours take over what was bound for them (materials, lamps, sky,
  surfaces); at the final gather of its light probes the frame's paths are made; behind the passes that hand light on, ours is put where the final shading reads it.
  `vipt/tracer.rs` has the order. The engine's programs are known by the hashes of the pack.
* **Raw mirrors.** With Max Ray Tracing the engine resolves its mirrors without earlier frames, by other programs. Ours stand behind those as behind the usual ones, and
  what `raw.rs` does to such mirrors is left out where ours go over them. Water's surface and depth are taken where its rays begin, as only that program has them in both.
* **What ours find where.** Such a program runs on the engine's two tables with a root signature of its own. `vipt/places.rs` says for each register which entry of which
  table it is, not how the pack binds the engine's program, and refuses a program that reads what has no place there.
* **What is left out.** In a frame whose light is ours the engine's probes and its rays for mirrors do not run (ten programs, and the one of two for the mirrors that runs).
  Whether it is ours is known from the last gather (`Here::runs`); a frame that stands back leaves nothing out from the next one on.
* **What is put right** on top of VIPT 0.4.2, a bit each (`FIX_ROUND` and on, `shaders/vipt/shared.hlsli`), some of it after Cobalt 1.0.5. Bits `0x1` to `0x80`: the normals of what
  a mirror shows, handles that name no view, cells of the light cache that grow, the lamps of a tile (which, and what it remembers of them), bright rays in dark places, the
  relief after a turn, lamps flat over clothes. `0x100` to `0x400`: leaves and curtains by the pixel, not by tiles of 8 x 8, shade among plants, and no way taken over from
  another surface. `0x800` to `0x4000`: lamps light what is close to them as balls, leaves let through as much of each as the engine has it, lamps of the outdoors stay there,
  and rays end before a lamp where the engine's do. `0x8000` to `0x20000`: the sun through blinds, curtains and leaves is the engine's, its shade under leaves close by ours.
  The bulb's own tiles are still the engine's (`OFF_FIT`), and the highlights of our lamps are not added on dull surfaces: the pass that could has no place for them here.
* **When it stands back** the game's own light stays, whole, and F10 says why. What lasts is looked at once a frame (`Here::wanted`): the programs (a build made without `dxc` has
  none), ray tracing, Ray Reconstruction, DLSS, `path_tracing`, raw shadows (`LARP_RAW_SHADOWS`), the size of the picture against the card's memory. The rest is looked at
  in the frame (`begins`, `scenes`): that Ray Reconstruction made the last pictures, and that the structures were named in these frames and are built.
* **What it holds.** One buffer of 448, 641, 979 or 1590 MiB by the size of the picture before DLSS, a few small ones, the pipelines, and eight textures for Ray Reconstruction.
  Pictures over 2,621,440 pixels before DLSS need a card with 12 GB. Above 4,980,736 pixels and up to native 4K (3840 × 2160), they need 16 GB.
  The count includes padding to whole 8 × 8 groups. A thread makes all of it when it is turned on (a driver takes a minute or more for the programs
  the first time). It goes ten seconds after something it needs is gone, at once when it is turned off in the menu, and a minute after End turned it off (`COMPARES`), for whoever presses that
  wants to see both lights in turn; always once the card is through with the lists that may use it.
* **Room on the card.** Windows puts memory made on a full card into the machine's and leaves it there, where the passes take thirty times as long. So the large buffer is asked
  for first (`limit::ask`: textures nobody shows make room), made in a heap that is not resident, given the highest priority, and only then made resident
  (`vipt/world.rs`). It waits 1.5 seconds for room with 256 MiB to spare, then takes room with 64, and after six seconds what there is. What is asked for does not count
  as a full card for the textures right before the player (`pressure.rs`): it is still free.
* **Ray Reconstruction** does not step aside for want of memory while VIPT is asked for (`rr::force_enabled`), as nothing else makes a picture of this light. It gets seven guides
  in place of ours for the engine's light (`vipt/guides.rs`; an eighth texture, roughness alone, is written and not named), made on the engine's queue before NVIDIA's call, which may
  run beside the next frame. When the light changes hands its history begins anew.
* **Beside the game's own light** (`vipt_split`) the programs leave the left half of the picture alone, so nothing of the engine's light is left out in those frames, its haze stays on
  both sides, and the card makes both lights.
* **What is kept from frame to frame** is let go when the size, the profile or the light's owner changes. A camera that jumps is seen by the programs themselves. When the game's
  clock leaps by more than twenty minutes (a night slept through, a time picked in the trainer) it goes several times over the 22 seconds the sky takes to follow, or the light
  of the old hour would stay in the haze for about a minute.
* **What it did** is in the log's line of the recorder ("VIPT: ... frames of ours"), and every 600 frames what the programs themselves counted (`vipt/looks.rs`), read without waiting.
* **Its programs** (`shaders/vipt`) are compiled while the crate is built (`build_vipt.rs`), for four sizes of picture. None of them is in `render.pack`, and no program of the engine's changes.

## Not done yet

* What else Ray Reconstruction could be told: water, glass, how mirrored things move, colours before what is seen through.
* HDR, Reflex with boost, Frame Warp and the interface's own picture at 4K have been played with on one PC (RTX 4080). The generators of FSR and XeSS, 3x and 4x of
  DLSS and every rule for other cards were only tried by the tests, in windows of their own.
* Its programs are made on a thread of their own as soon as it is wanted, and nothing is turned until they are there: the first picture that was, in the middle
  of a drive, waited 70 to 110 ms for them. `LARP_FRAME_WARP_AHEAD=0`: that one makes them.
