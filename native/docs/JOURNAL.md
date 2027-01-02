# The session journal: measure first, then change

The journal is a logger for the whole native engine. It writes down what the engine did while somebody played, and says it in plain words afterwards.
It only watches: it frees nothing, shares nothing and fixes nothing.

This document is for whoever works on Tequila next, person or AI agent. It has three jobs:

1. Say what was found with the journal so far, how sure each find is, and what to try first (part 3).
2. Show how to get the most out of the journal (parts 1, 2 and 4).
3. Show how to make it see more when it cannot answer a question yet (parts 5 and 6).

**The one rule: do not guess at a cause.** A player's report ("it stutters in the city") says what was felt, not why. Get a journal of it, find the
moment in the file, and only then change code. If the journal cannot tell causes apart, add the measurement that can. That is cheap here.

How sure a statement is:

| Mark | Meaning |
|---|---|
| **[measured]** | Counted from recordings |
| **[read]** | Seen in Tequila's or the game's code, not seen happening |
| **[guess]** | Not checked. Never build on one without checking it |

## Instructions for an AI agent

Work in this order for every report or idea about speed, memory or looks:

1. **Turn the report into a question the journal can answer.** "Stutter" becomes: which frames took long, and what held them up?
2. **Ask for a journal** of the problem at level 3 (level 2 if it is about stutter alone, level 1 for a long session), with the `.tqj`, not only the `.txt`. If the player has none, say how to make one (part 1).
3. **Read the `.txt` first, then the tables** (part 1). Find the second it happened in. Look at what else changed in that second.
4. **Check part 3**: it may be known already. Check part 4: it may be a trap somebody has already fallen into.
5. **Write down at least two possible causes, and what the journal would show for each.** If both would look the same in it, add a measurement first (part 5).
6. **Change one thing.** Say beforehand which number should move, and by how much.
7. **Record the same scene before and after**, more than once each. Compare that number, and also those that must not get worse.
8. **Report** what is measured, what was only read and what is a guess. A change without a before and after is not known to work.

Do not:

- take a number from part 3 as true for every PC. All of it comes from one (see there);
- call something fixed because one recording looks better. Two drives of the same build already differ a lot;
- free or share memory because the journal calls it "unused". It says that nobody *heard* of a use. Part 6 says what is missing before that is safe;
- change the game's behaviour inside a probe. What disturbs belongs to level 5 (part 5).

## 1. Making and reading a journal

**In the launcher:** Settings › Debug › Session Journal. It counts from the next start of the game, and only with the native engine.

| Level | What it writes | For |
|---|---|---|
| 0 Off (default) | nothing | everybody |
| 1 Overview | totals for every area, each long frame with what held it up | hours of play, bug reports |
| 2 Frames | also what each thread worked in every frame, and in a frame that does not end where all threads stand and what they wait for | stutter |
| 3 Objects | also each tree, object and shadow that changes in sight, each texture coarser than wanted, the way of each from its file to the screen, the life of each texture the engine draws into, buffers, mistakes on paper | sessions of some minutes |
| 4 Everything | also what each part of a frame costs the card, and after each mark a **burst**: a second in which every draw, every dispatch and every read is written down | sessions of some minutes; how much it costs is not measured |
| 5 Lab | also, after each mark, draws that have the card for themselves one by one, and two whole frames with their pictures | flicker, noisy shadows, the price of a draw; it disturbs the game on purpose |

Each level has in it what is below it. What each one adds, area by area, is in [`JOURNAL_LEVELS.md`](JOURNAL_LEVELS.md).

**Without the launcher** the same is chosen by variables. (By hand in the launcher's Debug tab they are refused, because the launcher sets them itself.)

```
TEQUILA_JOURNAL=3                   level
TEQUILA_JOURNAL_EVERY=1s            frame, 10 (frames), 1s, 5s: how often numbers such as "memory in use" are written
TEQUILA_JOURNAL_AREAS=vram,picture  picture, vram, card, processor, ram, ssd, shaders, world, or all
TEQUILA_JOURNAL_KEY=insert          the key that marks a moment: insert, f1 to f12, or none (this one the Debug tab takes)
TEQUILA_JOURNAL_BEFORE=10           levels 4 and 5: so many seconds of draws are kept in memory for a mark that may come (0: none, 60 at the most)
TEQUILA_JOURNAL_FRAMES=30           level 5: so many whole frames are written down after a mark (2 to 300), the first two with pictures
TEQUILA_JOURNAL_BUFFER=0x2e9220000  level 5: this buffer is watched draw by draw, not the one the journal would choose
TEQUILA_JOURNAL_TAKE=1              level 5: the largest unused buffer loses its memory for some frames. Can break the picture or the game
```

Things that *happen* (made, gone, long frame, pop) are written whatever "how often" says.

**The files** are in `<data folder>/7952987A/journal`; the launcher has a button for it.

- `journal-<date>.txt`: the summary in plain words.
- `journal-<date>.mark-<n>.png`: the window at a moment the player marked, in full size.
- `journal-<date>.tqj`: everything. It describes itself: a list of all kinds of records with their fields and units is in it, so old files stay readable.

If the game was killed or ended before the summary was ready, the next start with a journal writes the missing one. Paths and the name of the
Windows user are taken out. Nothing removes old journals: the Debug tab says what they take on the disk, and has a button for their folder.
**"Report a problem"** in the launcher takes the journals of its sessions along, in `journals/`: the summary always (made there if the game could not), the `.tqj` while all of them
are under 14 MiB, never a picture. `report.json` says what is there and why something is not. A file grows to 1 GiB at the most; then the journal stops and says so. The PC, card, driver, settings and Tequila's variables are in the file on purpose.

**Tables for your own analysis**, from the folder `native`:

```
cargo run --locked -p tequila-journal -- <file.tqj>        the summary again, made by the reader of today
cargo run --locked -p tequila-journal -- <file.tqj> csv    one table per kind: <file>.<Kind>.csv
cargo run --locked -p tequila-journal -- <file.tqj> trace  a timeline: <file>.trace.json
cargo run --locked -p tequila-journal -- <file.tqj> trace 18:31:40 18:31:50    of that part only
cargo run --locked -p tequila-journal -- <a.tqj> compare <b.tqj>    the numbers of two side by side: <a>.compare.txt
cargo run --locked -p tequila-journal -- <file.tqj> at 1       what stood in the middle of the picture of mark 1, or `at 1 20 60` for another point
cargo run --locked -p tequila-journal -- <file.tqj> pictures 1 level 5: what changed between the two whole frames of mark 1
cargo run --locked -p tequila-journal -- <file.tqj> who 1      which programs had each of the largest buffers bound in the burst of mark 1; `who 1 0x2e9220000` for one
cargo run --locked -p tequila-journal -- <file.tqj> before 1   the seconds before mark 1, from the draws kept in memory
cargo run --locked -p tequila-journal -- <file.raw> table      any raw file as a table: <file>.csv
cargo run --locked -p tequila-journal -- <file.tqj> mark 1     what led up to mark 1: 30 s before it and 2 after, or `mark 1 60` for 60 s before
```

**A mark:** the player presses Insert when something looks wrong. "The wall was blurry" then has a time, a place and a picture; begin there, not with the whole session. The picture has the window's full size.
`mark` writes `<file>.mark-1.txt`, the summary of that stretch alone, and `<file>.mark-1.trace.json`, its timeline. Taking the picture holds one frame up; the summary
puts that frame down to it. A key that Tequila, the imported menu or a mod uses already stays theirs.

It begins with the textures that were coarser than wanted at that moment, those that lacked most first: how sharp each was, why, when it came and where its time went.
Which of them is on the wall in the picture nobody can say yet; which thing stands there, `at` can (below).

**A burst** follows a mark at level 4: about a second of whole frames, a few frames after the press. The summary has what a frame of it was made of (draws, dispatches, reads, the
dearest programs by name). `mark 1 5` puts each draw into the timeline, on the thread that recorded it, and above it when the card was at which part. Writing it all down slows the game, so
the reader leaves that second out of the frame rate and puts its long frames down to it.

**Raw files** lie beside the journal for each mark at level 4: `.mark-1.before.raw` (each draw of the seconds before the key), `.mark-1.burst.raw` (each draw of the burst) and `.mark-1.bound.raw`
(all that each of these had bound: buffers by their address, textures by their number). They describe themselves: `TQRAW1`, a line with the columns and their bytes, then the rows. Nothing is
summed up in them, so a question nobody thought of can still be put to them. `who`, `before` and `table` read them.

**Everything around the camera** is written down with a burst: each thing the engine chose a mesh for, in the picture and in each shadow map, also if it never changes (`Near`), and what the
scene of the rays did with it (`NearRays`). Trees and plants have a list of their own (`NearTree`): in which detail in the picture, in which in the sun's shadow. A tree stands there with its foot: point at that, not at its crown.
The summary names what is large in the picture and in no shadow map or not in the reflections. Grass is not in it.

**"What is that there?"** `at 1` says what stood in the middle of the picture of mark 1, `at 1 20 60` what stood 20 % from its left and 60 % from its top: the smallest thing first, with its
model, its mesh and how often it changed. So point the camera at the thing and press the key. Each thing is taken for a ball as large as its box, so a few that stand near are named too.

**Level 5, the lab,** disturbs the game: never use it for speed or memory. After each mark it does these things more, one after the other, and then the screen says "Mark 1: done":

- Three frames in which the card is timed at every single draw (`Lab`, `DrawAlone`). Draws that overlapped on the card before wait for each other then: go by the order and the shares, not by the sum.
- One buffer is copied in eight places before and after each draw of a frame (`Watched`, `WroteThere`): who writes it, also if the program finds it by a number out of the game's data. A change seen in two lists the card worked at together is one change, and the summary says so. It is the largest nobody
  was heard to use whose bytes change, else the largest nobody was heard to use, else none.
- Two frames in a row are written whole, as files beside the journal (`<file>.mark-1a*`, `1b*`): the list of what was done, and the pictures it drew into, the smallest first, up to 384 MiB a frame
  (`TEQUILA_JOURNAL_WHOLE`, in MiB). **A mark takes up to 1.5 gigabytes of the disk.**
- The frames after these are written as lists alone (`<file>.mark-1f003-list.txt` and so on, about 7 MB each).
- With `TEQUILA_JOURNAL_TAKE=1` the largest buffer nobody was heard to use, and whose bytes did not change, loses its memory for some frames (`TakenAway`): one of them is written whole as `1c`, and
  `pictures 1` holds it against `1b`. If nothing differs more there than between `1a` and `1b`, the picture did not need it at that place and moment.
- `pictures 1` holds those two frames against each other: how much of each picture changed, and which step wrote it last. Stand still for it, until the screen says "done". What changes then flickers, and the first
  picture in the order of the frame that does is where it begins.

**The game's own names:** every program for the card has one in its container (part `PSV0`, plain text): `CS_BatchCullMeshlets_445ed429` is the function and a sum of the file it came from.
The journal writes it behind the number. For a journal from before that, put a `programs.txt` beside it (a line for each program: its number first, its name last), and the reader takes them from there.

**The comparison** begins with whether the two can be compared at all: build, card, settings, minutes in the world. What happened is told per minute in the
world, a number one file lacks is "not recorded" and never 0. "small" (under a tenth) and "few" (under 5 on both sides) are rules of thumb. For a before and after
use the same scene (below); of two drives by hand it says where to look, not what is better.

**The timeline** shows what lay beside what: a long frame, what its threads did, the reads that hung and the stop of the drive, one below the other. Drag
the file into <https://ui.perfetto.dev>; it is read in the browser and not sent anywhere. Of a whole session only changes that were large have a mark
(80 pixels, 4 MiB) and a curve counts them all; of a part all have one. A part is told by the time of day, as the summary has it, or in seconds since the
beginning. A thread seen once at a place has a bar of 1 ms there: how long it really stood is not known.

Every row begins with `seconds` and `frame`, so tables can be joined by time. Units are in the head of each column. Times are nanoseconds, sizes bytes.
A new reader also improves old files: if only the summary was wrong, no new recording is needed.

**The same scene twice:** `LARP_SCENE=<file>` puts the player at a place with a fixed time and weather (`docs/scenes/test-spot.txt` has the grammar).
Use it for every before and after. Two drives by hand over "the same" road are not the same. (Use a copy of the save: a scene also sets the highest wanted level to 0,
and whether that gets saved is not known.)

## 2. Which question goes to which record

| Question | Kinds | How |
|---|---|---|
| What was that stutter? | `LongFrame`, `HeldUp` | `unexplained` is what no known wait accounts for. Join `HeldUp` by `shown` |
| What else happened in that second? | `Place`, `Moment`, `CardMemory`, `Reads`, `Programs`, `Streamed`, `CardWork` | Compare with the ten seconds before |
| What did the threads do in that freeze? | `LookedAt`, `ThreadLook`, `ProgramLook` | Join by `shown`. `standing`: runs, ready without a processor, or waiting and for what. The text of a `stack` or `thread` number is in the `.tqj` and in the summary, not in the tables. `stack` 0: the thread did not say where it stood before the frame was over, which happens to those that wait inside Windows, or it had gone on before it was asked. `asking`, `meeting`, `looking`: the longest of each step of the looking itself; if one is long, the looks have a hole there |
| Which thread sets the length of a frame? | `FrameWork`, `Threads` | The one that works nearly as long as the frame takes |
| Is the laptop too hot or short of power? | `CardState`, `CardWork` | `slowed` is a sum of bits, the summary has them in words. NVIDIA only |
| Does the card stand idle in between? | `CardPace` | Time between Tequila's lists on the card |
| What costs the card its time? | `PassTime`, `PassFrames` | Level 4. Both grow from the start of the game: take differences. The name of a `pass` is in the `.tqj` and the summary, not in the tables. `beside` 1: not on the queue that draws. The summary sums them up by purpose |
| What was the card given in that second? | `Burst`, `Drawn`, `CardStretch`, `ReadDone` | Level 4, after a mark. `program`, `into` and `pass` are numbers of facts (`drawn by <n>`, `drawn into <n>`, `pass <n>`). A `list` number is used again when the card is through with it. `CardStretch` is written up to some seconds later: go by `began` |
| Do cars or people pop in, or stay coarse? | `ThingChange`, `ThingsDrawn` | Level 3. `there` 0: the engine had taken it away; 1: it can be behind something |
| Do cars change their detail in sight? | `CarDetail` | Level 3. The engine asks for a car's detail by distance (`wanted`), and all cars of a model have what is loaded of it (`to`). `to` above `wanted`: it is still on its way. `ThingChange` cannot show this: a car's first mesh is whatever is loaded |
| When does something come into the reflections or leave them? | `MirrorChange` | Level 3. One row each, with the reason and the size on the screen |
| What is in the picture and has no shadow, or no reflection? | `Near`, `NearRays`, `NearTree`, `Eye` | Level 4, after a mark. `Eye` is the camera, so each thing's place in the picture can be worked out |
| Which draw costs the most? | `DrawAlone`, `Lab` | Level 5, after a mark |
| Who asked for this buffer or texture? | `BufferMade`, `BufferGone`, `TextureMade`, `TextureIs` | Level 3. `by` is the number of a fact `made by <n>`: the way there through the game's program, the nearest place first. Join textures to `Target` by `TextureIs` |
| Does anybody write a buffer that counts as unused? | `BytesChange` | Level 3. Buffers of 4 MiB and more nobody was heard to use for a minute are read whole every few seconds. Who only reads one leaves no trace |
| Can a program get at a buffer without being heard? | `ByNumber` | Level 3, each buffer of 4 MiB and more: the engine's views of it by number. None: no program gets there that way |
| Who uses this buffer? | `who 1 0x<address>` (raw files), `Watched`, `WroteThere` | Level 4 for what is bound, level 5 for who writes it |
| How long did it take to load after a teleport? | `Place`, `Textures`, `Reads`, `LongFrame` | The summary has a line for each leap: what was missing there, when nine tenths of it had come, what was read |
| What do the reflections lack? | `InReflections`, `NotReflected`, `ReflectionTest`, `ReflectedFrom` | Level 3, only with ray tracing. If all are "never asked about", the journal does not recognise the things there: believe nothing. `ReflectedFrom` has the same by distance, with the engine's own marks of the things as bits: one that all in them have and none of the others is likely what decides |
| Why is there no person (or no car) in the file? | `ThingAsked` | Level 3. How often each type of thing was asked for its mesh, by part of the picture. Rows with `followed` 0 only: they are drawn in a part the journal does not count as the picture. None of type 3: they come another way. `no_mesh`: so often the answer was not to draw it |
| How many cars and people are there? | `ThingsThere`, `Streets` | Types 2 and 3 are cars and people, the others have no name yet |
| What did the picture have to do without? | `LeftOut`, `Upscaled`, `HistoryLost`, `WithoutRays`, `Generated` | The reasons of `WithoutRays` are facts of the file, by number |
| Does the SSD stand still? | `DriveStop`, `DriveWork`, `DriveHealth`, `ProgramFiles` | A `DriveStop` ends where its record stands. `answered`: how fast the drive said how it is while its reads stood; compare with `asked` of `DriveHealth` (once a minute; the first of a session takes longer). `DriveWork` counts the whole PC, not only the game |
| Is the SSD slow, or the queue before it? | `ReadStages`, `SlowRead`, `ReadsAgain` | waited: for a thread. disk: the SSD or Windows' copy in memory. rest: mostly unpacking |
| Which draw waited for a program? | `ProgramWait` | 20 ms and longer; from disk, compiled or refused, and whether the thread worked meanwhile |
| Do other programs get in the way? | `OtherPrograms`, `ProgramLook`, `Paging` | Only by kind (browsers, protection against viruses ...), never by name |
| What fills the card's memory? | `CardMemory`, `CardPools`, `MemoryMaker`, `Target`, `BufferKind`, `LargeBuffer`, `RayStructures` | `CardMemory` is what Windows counts; the makers and the driver's rest add up to it |
| What grew and never came back? | `Target` and `TargetGone`, `BufferSize` | The summary has it: "What came after the world's first minute and did not go again" |
| Could this texture be freed? | `Targets`, `TargetIdle`, `TargetLook`, `WrongFree` | How long unused, how often needed again after that, and whether its old content was read |
| Could textures share memory? | `TargetShare`, `SharePlan`, `WrongShare` | A plan on paper, held against each watched frame |
| Which buffers are used, and for what? | `BufferKind`, `BufferUse`, `BufferSize`, `LargeBufferLook` | No byte is counted twice |
| Why is this wall blurry? | `Textures`, `TextureChange`, `TextureQueue` | wanted > allowed: held back by the budget. allowed > loaded: it came late |
| Why did it come late? | `TextureWay`, `Readers` | One row for each change that arrived; join by `texture`. In their order: `asked` (until the engine queued it; `refused`: how often it said not now), `queued`, `waited` (for a thread), `read` (with unpacking), `card`. `bytes` 0: it was there already or became coarser |
| Why does this tree or house pop? | `TreeChange`, `ObjectChange` | The distance of the change against the distance of the game's rule, and frames of the fade |
| Why do shadows jump? | `LampShadow`, `LampShadows`, `SunShadows`, `SunJump` | |
| Can I trust the recording? | `Itself`, `OwnWork` | Records dropped, and what the journal itself cost. `OwnWork`: for each part of it the time it worked in the game's own threads, all of them together. More than 100 ms of a second, and the summary begins with "CAREFUL" |

**Kinds of a pop**, because each needs another fix:

| Kind | What it means | Where to look |
|---|---|---|
| By the rules, faded | The game wanted the change there | Nothing is broken; a longer fade or another distance |
| By the rules, hardly a fade | Fewer than 4 frames | The fade itself |
| Late | It was not where the rule has it | Loading |
| Gone and back | Not drawn for some frames | Hidden behind something, or left out: the journal cannot tell yet |
| Back and forth | Again and again at the border | A tolerance |

**With the LOD gradient** (`LARP_LOD_GRADIENT`, on unless it is switched off; not in 0.8.2) the rule is another one, and the journal goes by it: a single object changes over 0.4 s from where the
rule turns, so its `border` is the rule's distance plus what the camera moved in that time; what is drawn in groups is blended by distance on the card, so `faded` there is worked out from the
width of that band and the camera's pace, not watched. Recordings from before have the old rule's numbers: do not compare "hardly a fade" across the two without saying so.

`place` and `model` in `ObjectChange` and `place` in `LampShadow` are the same in every session: pair two files by them. `object` only holds within one run.

## 3. What was found so far

**Where it comes from:** recordings of 30 December 2026. One PC: RTX 3070 Ti Laptop with 8 GB (Windows gives the game 7,616 MiB), Ryzen 9 6900HX, 16 GB
of memory. 2560x1440, DLSS balanced, Ray Reconstruction, XeSS 2x, 16 to 22 real frames a second. Tequila 0.8.2 with the journal, quick builds without whole-program
optimization. **So frame rates here are not Tequila's; shares, causes and memory are what counts.** Six drives of 4 to 10 minutes with 150 % draw distance
carry most of it, not on the same route. In one of them (12:49) a mod menu set the time to night and moved the player.

Sorted by what looks most worth a try.

### Stutter

**A. A freeze of about a third of a second, roughly once a minute: the SSD does not answer.** [measured, on one laptop]
36 in seven drives, nearly all of 270 to 460 ms. They also come while standing still and in menus, with and without a full card. Tequila's log calls them "unexplained".

- With a journal at level 2, all 6 freezes of one drive looked the same: every read on its way took 380 to 454 ms, from several files, and all ended within 1 to 4 ms of
  each other. The frame ended 5 to 50 ms after them. Tequila's six readers all waited for a page of memory meanwhile, threads of the engine and of the driver with them.
- **It happens without the game too:** reading 64 KiB pieces with six threads for 95 seconds had three such stops of 405 to 452 ms, for all six at once. So neither the engine
  nor Tequila sets them off. Whether it is the SSD itself, its driver, Windows or another program is not known.
- In two more stops without the game the SSD said how it is in 4.6 ms, as fast as ever, while 8 and 14 reads stood. So it is there, and only its reads and writes stand still.
- With the game the same: 15 stops in one session (128 to 456 ms, most of them 408 to 456), answered in 4.5 to 4.9 ms each time. [measured] In its undisturbed part no burst of writing came before a stop.
- Over all seven drives 31 of the 36 have such a read. The other 5 do not, and have no cause yet.
- Many of the stops do not freeze the picture. So it depends on which reads a frame waits for.
- **First steps:** on another player's PC look at `DriveStop` first (in older files at `SlowRead`: many that end at the same moment, with a long `disk`). Then find which reads the main thread waits for,
  and whether they could be asked for earlier.

**B. 454 ms of waiting for shader programs that were already on the disk**, once, in a new place. [measured] First step: which programs, and could they have been read earlier?

**C. Does a full card cause hitches? Not settled.** [measured] While driving, without a menu:

| Drive | Within the limit: seconds, frames over 100 ms | Over the limit: seconds, frames over 100 ms |
|---|---|---|
| 13:31, city | 96 s, 3 | 93 s, **17** |
| 13:44, city | 95 s, 5 | 80 s, **12** |
| 14:24 | 83 s, 1 | 83 s, **2** |

Two drives say yes, the third was over the limit just as long and says no. The parts over the limit were also the busy ones. First step: one scene, once with room and once over the
limit, everything else the same.

**D. The game's streaming budget may be too large for 8 GB.** Its budget was 6,236 MiB in every drive and it used 4,464 at the most, so it never saw a shortage and never held a texture
back [measured], while the card was up to 890 MiB over what Windows gives. First step: the same scene with a smaller budget.

### The card's memory

A usual moment of the 15:12 drive, together about 7,200 MiB [measured]: Tequila 5,891, frame generation 702 (486 in `dlssg_for_sm86`, 216 in XeSS), the driver 616.
Of Tequila's part: textures the engine draws into about 1,860, buffers about 1,840 with 310 more for the frames' own data, textures from files about 1,180, structures for rays 380.

**E. Textures the engine draws into stay after nobody uses them any more.** [measured]
Two drives with this part of the journal, textures of 1 MiB and more:

| Unused for | 14:24 drive: usually, at the end | 15:12 drive: usually, at the end |
|---|---|---|
| 10 s and longer | 639, 790 MiB | 233, 335 MiB |
| 60 s and longer | 441, 767 MiB | 120, 329 MiB |
| 2 minutes and longer | 178, 635 MiB | 97, 329 MiB |

The textures of the window are still among them in the 14:24 column (about 100 MiB); a later version takes them off.

What would have gone wrong if they had been freed (15:12 drive, on paper, time in menus not counted):

| Freed after | Needed again | Old content was read: a wrong picture | Written or cleared first: only time lost | Not heard |
|---|---|---|---|---|
| 10 s | 452 | 65 (160 MiB) | 276 | 111 |
| 60 s | 90 | 10 (4 MiB) | 46 | 34 |
| 2 minutes | 40 | **0** | 30 | 10 (96 MiB) |
| 3 minutes | 12 | **0** | 8 | 4 |

- So 2 minutes is a sensible first limit to try, not a proven one: 10 cases were not heard, and it is one drive.
- **Time in a menu or on the map must not count.** Nobody uses the world's textures then: 1,230 of 1,588 comebacks followed one.
- A switch for a part of this exists and is off: `LARP_PC_RENDER_IDLE_TARGETS=1` frees textures of 3840x2160 after 300 unused frames. It is off because not every use is heard
  [read, `render/textures.rs`]. 300 frames are about 15 seconds here. For all textures together the table calls that too short; for the 4K ones alone it was not counted.

**F. Opening the map adds about 191 MiB that stays.** [measured, several times] Six textures of 3840x2160 (four of 32 MiB, one depth of 64), made when the menu or map first opens, used only while
it is open. They are 4K although the picture is 1440p. The smallest and clearest thing to try first: give them back when the map has been closed for a while, and measure how much longer it takes to open.

**G. Textures that are never needed at the same time each have their own memory.** On the console they take turns. On paper, held against 442 frames of the 15:12 drive:

| Plan | Saved at the end | Mistakes found on the way |
|---|---|---|
| Only textures a frame clears before anything else | 61 MiB | 59 |
| Also those it writes first | 537 MiB | 244, most in the first minute, the last one 15 seconds before the end |

Each mistake takes its texture out of the plan, so what is left is what never failed. That is not proof: **"written first" does not mean written as a whole.** If a part keeps its old content, sharing breaks the picture.
First step: record whether the first write covers all of it.

**H. E and G together:** usually 200 to 650 MiB in the 15:12 drive and 560 to 880 in the 14:24 one, more towards the end (up to 970 and 1,180). They do not overlap: G only counts
what a frame uses, E what it leaves alone for over a minute. It is a ceiling, most of it depends on G's larger plan, and a full gigabyte is the top end, not the usual case.

**I. Six large buffers nobody was heard to use:** 64, 24, 24, 4.5, 4.3 and 4 MiB, 125 together, there since loading. [measured, one drive]
Perhaps work space the console needs and Tequila does itself. [guess] First step: who makes them? A use by the number of a view out of the game's own data is not heard; `ByNumber` says whether there are such views.

**J. Not a leak: geometry.** The buffers add up to about 1,800 MiB, and nothing grew for good: vertices about 700 MiB, written by programs 806, read by programs 265. [measured] Do not search here first.

**K. Textures made again and again in the same shape:** about 1,100 in the 14:24 drive, 875 MiB in all. [measured] Normal if each holds another picture. [guess]

### Looks

**L. Trees and objects change detail with hardly any fade.** [measured] Of the changes in sight, 25 to 49 % of the objects' and 2 to 38 % of the trees' took fewer than 4 frames (six drives).
The fade goes by distance, about 5 m, not by time, so the faster you drive, the shorter it is [read]: for objects of 50 pixels or more, 12 frames at 5 to 15 m/s and 3 at 25 to 40 m/s [measured].
First thing to try: a fade by time.

**M. A larger draw distance moves the pop, it does not cure it.** [measured, tree by tree in two drives, 3,073 trees for this change] The last mesh turns into a flat picture at 110 m in place of 70, and is 75
pixels high in place of 117. Where the far trees come in hardly moves, and that is most of all changes.

**N. Shadows of lamps vanish at once.** [measured] In every drive with lamps nearly every shadow that went did so without a fade (460 against 2 in the 13:21 drive). At night some are gone and
back within a second, often while all 16 places are taken: lamps seem to push each other out [guess]. To try: keep a lamp's place for a moment.

**O. Most lamps that want a shadow get none:** about 18 to 21 want one, 6 have one. [measured; "want" is our reading of a flag] All 16 places are full only part of the time, so another limit holds as well. Which one?

**P. The sun's shadow zones shrink to about half for a moment, then grow back.** [measured] Cause unknown.

**Q. Textures are late, not refused.** While driving faster than 20 m/s about 295 were on their way at a time, standing still about 15; the longest took 7 seconds. The budget held none back. [measured, one drive]
So a blurry wall is a question of order and speed of loading, not of memory. The engine never loads more than four steps of sharpness of a texture [read], and none of 64,769 textures seen has more [measured]: nothing is lost there.

**R. People farther than 32 m are never in the reflections: a limit of the game's own.** [measured and read] Its view for reflections has one farthest distance for each sort of thing: 32 m for people and 500 m for cars at
Medium, High and Ultra, 20 m for people at Low, 64 m at a fifth level no setting leads to. In one drive on foot practically all people within 20 m were in them, 10 % from 32 to 36 m, and none of 7,438 beyond that.
`LARP_RT_FAR_OBJECTS` does not reach it: it changes the size test, which comes later. To try: the 64 m of the fifth level, with memory and card time before and after.

### The card's time

**S. What a frame costs the card, by purpose.** [measured, one drive of 11 minutes, 20:45, 1488x832 drawn, everything on] 50 ms a frame on the queue that draws, 6 beside it. Two parts that
overlap count for the later one, so take these as shares.

| On the queue that draws | ms | Share |
|---|---|---|
| Draws with colours | 20.8 | 42 % |
| The upscaler with Ray Reconstruction | 7.8 | 16 % |
| Draws of depth only (shadow maps and the like) | 4.8 | 10 % |
| Light that comes from other surfaces | 3.9 | 8 % |
| Light in the air: fog, clouds, sky | 2.7 | 5 % |
| The surfaces that rays hit, by their material | 1.9 | 4 % |
| Reflections by rays | 1.0 | 2 % |
| Shadows of lamps and of the sun by rays | 0.8 | 2 % |

Beside it: choosing what has to be drawn 2.4 ms, structures for rays 1.7, bodies that bend 0.8, hair 0.5, wind 0.4. The purposes go by the programs' names, checked against the part of the game's
sources each belongs to. **What the draws with colours are made of is not told by this:** that is what a burst is for.

### Looks like a fault, is probably none

- **Some lamps have two shadows.** The game picks one lamp and gives it a second, tight map aimed at one stored spot, probably the player. [read; the spot is a guess]
- **The game asks for the sun's shadow map at half size in every frame.** Tequila keeps the large one on purpose. [read]
- **Frame generation needs 700 MiB.** A known price, but the largest single block one setting can free on 8 GB.

## 4. Traps somebody has already fallen into

- **"Unused" means "nobody heard of a use".** Not heard: a texture that a program takes by a number out of the game's data, and a buffer by the number of a view out of that data (skinning writes one of its outputs so). `ByNumber` says of each large buffer whether there are such views at all. Views that stay are only
  heard in watched frames, one a second. **Files made before 31 Dec 2026, evening, call more buffers unused than are:** what a program got through a view that stays, in a table made for one draw, was not heard then.
  A buffer of 24 MiB that counted as never used was named 322 times in one frame's list. [measured]
- **One frame a second is watched closely.** What happens in between can be missed, so counts of mistakes are the least there were.
- **A drive is not a benchmark.** Frame rates of two drives cannot be compared. The one that was over the memory limit the longest was also one of the fastest.
- **Nearly every line about a long frame has the word "unexplained".** Read the number behind it.
- **`Gone and back` is not proof of flicker.** Something may have stood before it.
- **A freeze is looked at from twice the usual length on**, every 16 ms at first. What happened before that is only in `FrameWork`. And where a thread *stands* is not yet why: follow who holds what it waits for.
- **Generated frames are counted apart.** Frames in the journal are the engine's own.
- **Averages hide the end of a session.** Look at the minute by minute table: memory grows.
- **A probe can be wrong and look right.** Three of ours were: a list read one entry off, a strength taken the wrong way round, a program's arguments read one dispatch too early. Each gave neat, believable
  numbers. Check a new probe against something known by another way (the F9 panel, Windows' own count, the engine's own table) before believing it.
- **The journal costs something.** At level 3 its own thread worked 0.2 to 4.4 % of the time, and about 0.006 ms per frame in the game's threads, without what single records take. [measured] Its price in frames a second was not measured.
- **One recording was slowed by the journal itself:** `journal-2026-12-31-001630`, level 4, build of 30 Dec, 23:43 (its level 3 has the same mistake). After three minutes in the world its table of queued textures was full and was
  walked through for each new one: 19.5 frames a second before, 10.3 from 00:22 to 00:23:50, 19.9 after. [measured] **Do not use it for speed, or for the part `queued` of a texture's way, after 00:20:20.** Corrected on 31 Dec;
  files made since have `OwnWork`, which would show such a thing.

## 5. Making it see more

If a question cannot be answered, extend the journal rather than guess. The parts:

| Where | What |
|---|---|
| `crates/tequila-journal` | Table of kinds, file, reader, summary. Knows nothing of the game; its tests run in seconds |
| `crates/tequila-pc/src/journal/` | The probes, one file per area. The only place where journal and engine meet |
| `crates/tequila-pc/src/render/lives.rs` | One whole frame watched closely, on request: every use of textures and buffers |
| Everywhere else | Single lines that call a probe, and small functions that only read a number |

**A new measurement takes two steps.**

1. An entry in `kinds.rs`: a number never used before, name, area, level, what it is in plain words, and up to 12 fields with units.

   ```rust
   173 DoorOpened World 3 "A door that was opened, and how long that took" { door: Number, took: Time }
   ```

2. One line where it happens. If nobody asked for that kind, nothing in it is worked out.

   ```rust
   note!(DoorOpened { door, took });
   ```

File, reader and CSV know it by themselves. (`DoorOpened` is an example, it does not exist. 173 is the next free number at the time of writing.) For something that is asked for now and then rather than when it happens, put it into `sample()`
of the area's probe, which runs on the journal's own thread. A paragraph in the summary goes into `summary.rs` or `summary/`, with a test on made-up records.

**Rules that keep it trustworthy**

- Up to level 4 it only watches: nothing is written into the game's memory, nothing is decided another way.
- The game never waits for the journal. No room: drop the record and count it.
- **Never walk through a whole table in one of the game's calls**, also not "only when it is full": a full table stays full. On 31 Dec that made 18 frames a second into 10 (see the traps). Let the older half go at once (`Lately` in `journal/way.rs`).
- What a new probe does on the game's threads begins with `Inside::of(Part::...)` (`journal/inside.rs`), so the file can say what it costs.
- A hook into the game compares the bytes there first (`before` in `engine/mod.rs`). If they do not fit, the hook stays out, the file says "not available" and the rest works. Place it only if the chosen level needs it.
- What nobody knows is `UNKNOWN`, never 0.
- A kind's number is never used for something else.
- Every probe says in the summary what it cannot see.

**Watchers worth adding, by the question they answer**

| Question | Watcher | How intrusive |
|---|---|---|
| Does something regular cause them? | Time since the last one, and what ran just before: saves, cache files being written, other programs | Watches |
| Is the first write a whole one? (G) | Size of the target against the area drawn, cleared or computed | Watches; programs that compute are the hard part |
| Is a texture read by a number out of the game's data? (E, G) | Fill a texture that "could go" with a loud colour in place of freeing it: a mistake is then seen on the screen | **Disturbs: level 5** |
| Is a buffer read by address? (I) | Built (level 5): its memory taken away, and the pictures compared. No program in the pack reads by a raw address: `larp-pack` refuses those (`render.pack.missing.txt` says which) | **Disturbs** |
| What is a program for that has no purpose in the list of parts? | The summary has its name. Add a word of it to `WORDS` in `summary/passes.rs` | Reader only: old files gain by it too |
| Is a card of AMD's or Intel's too hot or short of power? | The same as `CardState`, from their libraries | Watches |
| Is a pop real or hidden? | What the card's own visibility test said | Watches; needs research |
| What do people and cars cost the processor? (How many there are is recorded.) | Their time per frame | Watches; needs research |
| What exactly happened there? | A burst: each draw and wait for two seconds, on the key | Heavy, but short. Built (level 4), without where each thread waits in every frame |

**When something more intrusive is needed**, build it, but as level 5: off unless asked for, named in the file, only for a test copy with saves nobody minds losing, and never used to measure speed at the same time.

## 6. Before anything is really freed or shared

The journal is ready to judge such a build. The records for mistakes are the same on paper and for real: `WrongFree` has the field `took`, which is the time for making a texture again when Tequila had really given it back, and 0 when it
was only a thought.

1. Begin with F, then E with 2 minutes and without the time in menus. G last: it can break the picture in ways E cannot.
2. Before it: find out about the uses nobody hears, with the loud colour of part 5.
3. Put it behind a switch that is off.
4. Drive twice with it at level 3. Look at `WrongFree`, `WrongShare`, `OwnTextures`, `CardMemory`, and the long frames in the seconds after something was freed.
5. Success is: less memory in `CardMemory` (not only in Tequila's own count), no old content read, no new long frames, and no difference in the picture between two shots of the same `LARP_SCENE`.

## 7. What this document does not know

- Other cards, AMD and Intel, more or less memory, other settings, and the full build. **A few journals from other PCs would be worth more than another ten from this one.**
- Grass, things drawn in groups, what the reflections show other than cars and people, sound, physics and scripts, and the delay from button to picture: not recorded.
- Whether the last correction of the listener brings down the "not heard" column in E. It is tested without the game, not yet seen in a drive.

Keep it alive: when a find is settled, write here what was tried and what the numbers said before and after, also when it did not work.
