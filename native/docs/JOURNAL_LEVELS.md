# What each level of the session journal records

The short version, to judge the journal by. How to read one, and how to add to it, is in [`JOURNAL.md`](JOURNAL.md).

The level is chosen in the launcher (Settings › Debug › Session Journal) and counts from the next start. Each level has in it all that is below it.

| Level | In one sentence | Use it for | How long |
|---|---|---|---|
| **0 Off** (default) | Nothing | Everybody | - |
| **1 Overview** | Totals for every area, and each long frame with what held it up | Bug reports, "it gets slower after an hour" | Hours |
| **2 Frames** | Also each frame: threads, SSD, waits, and where every thread stood when the game froze | Stutter, freezes | An hour or so |
| **3 Objects** | Also single trees, objects, shadows, textures and buffers | Pop-in, blurry textures, full memory | Some minutes |
| **4 Everything** | Also what each part of a frame costs the card, and after a press of Insert a second of every single draw | "Which part of the frame is slow?", "What is that thing there?" | Some minutes |
| **5 Lab** | Also, after Insert, draws timed one by one and two whole frames with their pictures | Flicker, noisy shadows, the price of a single draw | Moments; it slows the game on purpose |

## 0: Off

- No thread, no file, no folder.
- Nothing of the game is hooked for it. (`journal::listens` places a hook only if the level needs it.)
- No clock is asked, nothing is counted, nothing is allocated.
- What is left: the places that would tell it something look at one number in memory (`tequila_journal::wants`, a relaxed load) and go on.
  Once at the start its variables are read.

## 1: Overview

What it adds to nothing. All of it are totals, written once a second (or as often as chosen), and events as they happen.

| Area | Recorded |
|---|---|
| Frames | Frame rate and the slowest hundredth; **each frame half as long again as usual, with the waits that held it up** |
| Session | Camera place and speed, time of day, weather, menus, settings that changed, marks |
| VRAM | In use, budget, what Windows moved out; by textures, targets, buffers, ray structures and heaps with holes in them; what sharing memory between targets would save, on paper |
| Picture | Drawn and shown size, textures made finer and coarser, work left out and why, upscaler restarts, Ray Reconstruction gaps, generated frames |
| Graphics card | How busy, how warm |
| Processor, RAM | How busy, the game's memory, the pool of what is streamed |
| SSD | Reads, bytes, time from asked to done, failures |
| Shaders | Compiled, from disk, waiting, failed, draws left out meanwhile |
| World | Cars, people and objects there, and how full the engine wants its streets |

**Answers:** did it stutter, when, and which known wait was it? Does something grow over the session?

## 2: Frames

| Area | Recorded on top of level 1 |
|---|---|
| Processor | What the main thread, the drawing thread, the recording threads and the workers did in every frame; threads that were ready and got no processor; other programs on the PC, by kind |
| Freezes | **In a frame that does not end, where all threads stand** and what they wait for |
| Graphics card | Power, clocks and what holds them down; how long it had nothing to do between two lists |
| SSD | Where the time of a read went (queue, drive, unpacking), slow reads one by one, moments the drive stopped answering, its health |
| RAM | Pages that had to come back from the SSD |
| Shaders | Each draw that waited 20 ms or longer for a program, and which |
| VRAM | Who made the memory (Tequila, driver, DLSS, ...); buffers by what they are for |
| Picture | Each time the upscaler lost its history, and why |

**Answers:** was the freeze the SSD, a shader, a lock, or another program?

## 3: Objects

| Area | Recorded on top of level 2 |
|---|---|
| Picture | **Each tree and object in sight that changes its detail**, at which distance, and where the game's rule has that border; lamps that get or lose a shadow; jumps of the sun's shadow map |
| Textures | Each texture coarser than wanted and what is missing for it; the way of each from its file to the screen, with the time of every step |
| World | Cars and people that appear, vanish or change; which of them the ray-traced reflections leave out, and why |
| VRAM | Each texture the engine draws into: its size, age and last use; buffers of 4 MiB and more; whether freeing an idle one would have gone wrong. A dry run: nothing is freed |
| VRAM | Who in the game's program asked for each of these textures and each buffer of 64 KiB and more; whether the bytes of large buffers that seem unused change |
| SSD | The same piece of a file read twice |

**Answers:** what popped in, how far away, and is that the game's own rule or a fault? Why is that wall blurry?

## 4: Everything

| When | Recorded on top of level 3 |
|---|---|
| All the time | What each part of a frame costs the card |
| For about a second from Insert on | **Every draw and dispatch** with its programs, targets and thread; when the card was at it; every read |
| Before the press | Each draw and dispatch of the last seconds (10, if nothing else is chosen), kept in memory until then |
| In that second | **What each draw had bound**: every buffer by its address, every texture by its number |
| At the press | Everything around the camera with its model and detail, in the picture, in the shadows and in the reflections |

**Answers:** which effect costs the most? What is the thing in the middle of my screenshot, and in which detail is it drawn?

## 5: Lab

| When | Recorded on top of level 4 |
|---|---|
| Right after that second | Three frames, each draw timed with the card to itself |
| Then | One buffer before and after each draw of a frame: who writes it |
| Then | 30 whole frames as lists (2 to 60 in the launcher), the first two with their pictures |
| Only if switched on | The largest unused buffer without its memory for some frames, and the picture then |

**Answers:** in which step does the flicker begin? `pictures 1` holds the two frames against each other. Stand still after the press until the screen says "Mark 1: done".
A mark takes up to 1.5 GB of the disk. Do not judge speed or memory by a recording of this level.

## What it costs

From single drives on one laptop (RTX 3070 Ti Laptop, 8 GB), so take them as a rough idea:

| | |
|---|---|
| Its own thread | 0.2 to 4.4 % of one processor at level 3 |
| In the game's threads | About 0.006 ms a frame at level 3, without what single records take |
| File | About 3 MB an hour at level 1, 12 MB an hour at level 2, 4 to 7 MB a minute at levels 3 and 4; 1 GiB at the most, then it stops and says so |

**Frames a second**, on v1.1.0-rc1 (31 Dec 2026): VIrage's route `city_60s`, a new start of the game for each flight, one flight to warm up and one that counts. No generated frames, no limit.

| | Off | Level 1 | Level 2 | Level 3 |
|---|---|---|---|---|
| 1440p, DLSS balanced, Ray Reconstruction | 23.6, 23.5, 23.0, 23.0 | 22.5, 23.1, 23.3, 23.3 | 23.2, 23.8 | 22.5 |
| 720p, DLSS performance (the card is mostly idle) | 26.2 | 26.9 | 27.5 | not flown |

Flights at the same level differ by up to 0.8, so a cost of some percent cannot be told from chance. At 1440p five of the seven counted flights with a journal had one frame of
0.2 to 0.46 s, and none of the four without. Over the whole sessions such frames came with the journal off too (1 to 4 in each). The cause is not known.

**Levels 4 and 5** were flown later (night to 1 Jan 2027) on the same route, in turns: off, 4, 5, 5, 4, off. 1440p, DLSS balanced, Ray Reconstruction on, Neural Rendering off, and nobody pressed Insert.

| | Off | Level 4 | Level 5 |
|---|---|---|---|
| Frames a second | 22.8, 22.9 | 22.3, 22.0 | 21.8, 22.2 |
| 1% low | 16.1, 16.5 | 14.2, 16.0 | 15.3, 15.0 |

So about 3 to 4 % less. Most of it is keeping each draw of the last seconds for a mark (`TEQUILA_JOURNAL_BEFORE=0` turns that off) and looking at the trees. None of these flights had a frame over 0.17 s.
After a press of Insert level 5 slows the game a lot, for about 26 seconds in one drive. Where the processor is the limit, levels 3 to 5 were not measured.

The journal writes down what it cost (`Itself`, `OwnWork`), and the summary begins with "CAREFUL" if that was a lot.

## What is not in it

No name of the Windows user, no folders. The PC, card, driver, settings and Tequila's variables are in it on purpose. Nothing is sent anywhere.
