# The Tequila benchmark

Plays the same scenes with the same traffic, weather and time of day in every run, and says how many frames your PC renders. Two builds, two settings, two pull requests or two PCs can be compared that way.

It measures the **native version** of Tequila. It lives in the folder [`benchmark`](../benchmark), whose [README](../benchmark/README.md) is the quick start. This document is the complete guide.

**Part A, getting started:** [In short](#in-short) · [Context](#context) · [What you need](#what-you-need) · [Set up](#set-up) · [Build](#build)

**Part B, using it:** [Run it](#run-it) · [Read the result](#read-the-result) · [Use cases](#use-cases) · [Compare fairly](#compare-fairly) · [Frame generation](#frame-generation) · [The picture in motion](#the-picture-in-motion) · [Scenes](#scenes)

**Part C, looking things up:** [Options](#options) · [What is switched off, and why](#what-is-switched-off-and-why) · [What the benchmark sets itself](#what-the-benchmark-sets-itself) · [Limits outside Tequila](#limits-outside-tequila) · [Files and exit codes](#files-and-exit-codes) · [Troubleshooting](#troubleshooting) · [Known problems](#known-problems) · [Scenario matrix](#scenario-matrix)

**Part D, changing it:** [How it works](#how-it-works) · [Change it](#change-it) · [Rules to keep](#rules-to-keep) · [Tests](#tests) · [Questions and words](#questions-and-words)

---

# Part A: getting started

## In short

After the [set-up](#set-up), three commands cover most needs. All commands in this document are run in the folder `benchmark\bench`, unless they say otherwise.

| I want to | Command |
|---|---|
| measure my PC once | `python run.py my-run` |
| know what a setting costs | `python series.py "base:" "quality: --ini upscaler_mode=quality"` |
| know whether my branch is faster than `main` | `python versions.py main my-branch` |

Which part do I need?

| You are | Read |
|---|---|
| a player who wants one number | [Set up](#set-up), [Build](#build), [Run it](#run-it), [Read the result](#read-the-result) |
| the author of a pull request | the same, then [use case 3](#3-my-branch-against-main) and [Compare fairly](#compare-fairly) |
| reviewing somebody's numbers | [Read the result](#read-the-result), [Compare fairly](#compare-fairly), [Scenario matrix](#scenario-matrix) |
| changing the benchmark | [Part D](#part-d-changing-it) |
| stuck | [Troubleshooting](#troubleshooting) |

## Context

### Why it exists

"It feels faster" is hard to review. Playing the same street twice does not help much either: other cars, other weather, another hour, and the fps differ by more than most changes are worth. This benchmark takes those differences out:

| What changes while you play | In the benchmark |
|---|---|
| traffic | recorded once, every vehicle is at the same place in the same second |
| your way through the city | the car, the walk and the camera follow a fixed line by the clock, whatever the frame rate |
| weather, date and time of day | set for each part, and kept |
| your settings, mods and variables | left out: every run starts from the same settings |
| frame limits, V-Sync, Reflex, generated frames | off, see [What is switched off](#what-is-switched-off-and-why) |
| shaders that are made on a first visit | a warm-up run before, which does not count |
| loading between two places | covered, and not measured |

On an RTX 4070 Ti with an i9-13900K, three runs of one build gave 56.7, 56.6 and 57.0 fps.

What still differs from run to run: the colour of cars, pedestrians, and messages on the phone.

### What it does not tell you

- **How fast your own game is.** That depends on your settings and limits. The result names them, so that you can see the reason for a difference.
- **Anything about the Classic engine.** The scenes are steps of the native one.
- **How the picture looks.** A gain counts only at the same picture quality. For that there are the pictures of each run and [`motion.py`](#the-picture-in-motion).

### The other benchmarks of the project

Several things in Tequila are called a benchmark. They answer different questions:

| Name | Where | Question |
|---|---|---|
| **this one** | `benchmark\` | Which build or setting renders more frames? |
| Flicker and lighting benchmark | [native/docs/FLICKER_BENCHMARK.md](../native/docs/FLICKER_BENCHMARK.md) | Does a place flicker, or is it lit wrongly? |
| Benchmark V2 (Experimental) | the launcher | The flicker test with selectable scenes, started from the launcher |
| Settings advisor (`LARP_BENCHMARK`) | the F1 menu | Which settings reach a goal, such as a stable 60 fps, on this PC? |
| VIrage | the launcher, Runtimes page | A separate program that can be downloaded there |

Their numbers do not compare with the ones here.

## What you need

To run:

| Need | Notes |
|---|---|
| Windows 10 or 11, 64 bit | |
| the game, title build 1.0.2.1 | the scenes work only with this one |
| an ordinary Tequila, installed or unpacked | it lends its upscalers, and is only read |
| [Python](https://python.org) 3.10 or newer, 64 bit, with Pillow | `python -m pip install pillow` |
| a build of Tequila that has the scenes | see [Build](#build). Releases up to v2.0.0 do not have them |
| a save after the prologue, not in the middle of a mission | copied once; your own is not touched |
| free space | 10 GB for the first run of a build, 2 GB after that |

To build:

| Need | Notes |
|---|---|
| a git clone of Tequila with its history | not a ZIP, not `--depth 1` |
| [Git for Windows](https://git-scm.com) 2.40 or newer | |
| [Rust](https://rustup.rs) | |
| Visual Studio Build Tools | with "Desktop development with C++" and the Windows SDK |
| free space | 10 GB, and 6 GB more for each build |

Optional. The benchmark works without them:

| Program | Without it |
|---|---|
| `nvidia-smi` (comes with the NVIDIA driver) | no clock, temperature, power and memory of the card, and no warning if it runs too slowly |
| PresentMon, or RivaTuner, which contains it | no `pm.csv` with the time of every shown picture |
| MSI Afterburner, running | no `ab.csv` with its values |
| ffmpeg | no `--record`, and no `--screen` in `motion.py` |

## Set up

1. **Get the source.** If you have no clone yet:

   ```powershell
   git clone https://github.com/recompdev/tequila
   ```

   If you work in a clone of your own fork, add the original, which `main` and pull requests come from:

   ```powershell
   git remote add upstream https://github.com/recompdev/tequila
   git fetch upstream
   ```

2. **Install Pillow**, in the Python you will use:

   ```powershell
   python -m pip install pillow
   ```

3. **See what is found.** This only looks. It starts nothing and changes nothing:

   ```powershell
   cd tequila\benchmark\bench
   python tools.py
   ```

   Each line is a path, or `NOT FOUND` with what is missing without it. `game`, `tequila` and `build` are needed; `build` comes in the next section.

4. **Name what was not found** in `benchmark.ini`, see below. Without it, a run that is started in a terminal asks for the game and Tequila once and writes them down.

### Folders

Tequila refuses to keep data of the game inside its own source. So there are two places:

| Place | Holds |
|---|---|
| `benchmark\run` in the clone | the results, as text |
| the **data folder** beside the clone, `tequila-benchmark` if the clone is called `tequila` | builds, pictures, logs, shaders, the copy of your save |

### benchmark.ini

Optional. Create it in the folder `benchmark`, one `key = value` a line:

```ini
game = D:\games\game\game_scarlett_master.exe   # or the folder it is in
tequila = D:\apps\Tequila
data = E:\tequila-data
```

| Key | Meaning | Without it |
|---|---|---|
| `game` | `game_scarlett_master.exe`, or its folder | the one in `%LOCALAPPDATA%\AmericasLauncher\config.json`, else a question |
| `tequila` | folder of an ordinary Tequila, with `dlss` and `streamline` in it | `runtime` in the data folder, then `%LOCALAPPDATA%\tequila-n`, else a question |
| `data` | the data folder. It must not be inside the source of Tequila | beside the clone |
| `build` | the build to measure | the newest |
| `source` | the git clone that `versions.py` builds from | the one this folder is in |
| `nvidia-smi`, `presentmon`, `ffmpeg`, `bash` | path of that program | the `PATH`, then the usual places |

- Behind ` #` a comment may follow. A path that itself holds ` #` goes between quotation marks.
- Relative paths start at the folder `benchmark`.
- A path that does not exist is an error. Nothing else is taken in its place.
- UTF-8, UTF-16 and the code page of Windows are all read.

Git ignores this file and the folder `run`. They hold paths and the names of your hardware: leave them out when you pass the folder on.

## Build

```powershell
python versions.py HEAD --build-only
```

This builds the commit that is checked out, from a fresh copy and without leftovers. It takes about 5 to 10 minutes. The build goes to the data folder as `build-<version>-<commit>`, for example `build-c-1a2b3c4d5`.

- **Changes that are not committed are not in it.** The script says so if there are some. Commit them first; a local commit is enough.
- **Other versions** are built the same way: a release (`v2.0.0`), another tag, a commit, a branch, or a pull request. See [Options](#versionspy).
- **A version from before the scenes** gets them added while it is built. That works for v2.0.0, v1.1.0 and what is based on them. If a version has changed the same places in the code, the script names the files and stops.
- **You rarely need this step alone.** `versions.py` without `--build-only` builds what is missing and then measures.

---

# Part B: using it

## Run it

1. Close Tequila and its launcher.
2. Close videos, recordings, overlays and wallpapers that move. They take time from the card.
3. Start it, and do not touch the PC until the result appears.

With the menu: double-click `Start-Benchmark.cmd` in the folder `benchmark`, type a number and press Enter.

Without it, in `benchmark\bench`:

```powershell
python run.py my-run
python run.py my-run-2 --scene medium --profile ps5-pro
```

Or from the folder `benchmark`, with the scene first:

```powershell
.\Start-Benchmark.cmd short my-run-3
```

`my-run` is the name of the run, and every name can be used once: the first result stays. Without a name the run is called after the scene and the time.

| Scene | Measured | Takes about | Content |
|---|---|---|---|
| `short` | 1 min | 2 min | on foot at night past a police scene and the bars, then a highway drive at sunset |
| `medium` | 3 min | 6 min | Short, and heavy rain, fog, a camera flight and explosions |
| `long` | 7 min | 11 min | Medium, and a sandstorm and changing weather in city and country |

**To break it off** press Ctrl+C, or close the window. The game is closed with it, and the run does not count.

### What you will see

1. `Running short on build-... as Series S: about 4 minutes, warm-up and measurement.`
2. The game starts, loads your copied save and goes to the first place. The picture is covered while it loads.
3. Each part is played. The terminal prints its fps when it is done.
4. The game closes by itself, and the [result](#read-the-result) appears.

The display at the top left shows the state while it runs:

| Value | Meaning |
|---|---|
| FPS | frames the game really renders each second |
| ms | frame time |
| 1% | fps during the slowest 1 % of the frames of the last minute |
| GPU, CPU, VRAM, RAM | load and memory |

`--overlay full` adds graphs, `--overlay off` hides it. Compare only runs with the same one.

### The warm-up

On the first visit to a place the game may still wait for shaders, which shows as hitches that later runs do not have. So the first time a build plays a scene, the scene is played twice: a warm-up (`my-run-warm`) that does not count, then the run that does.

| Situation | What happens |
|---|---|
| a new build | the warm-up takes some 4 minutes longer, because the game converts its shaders |
| the build has played this scene before | no warm-up |
| a run still waited 10 ms or more for shaders in its measured parts, for example with another profile | it is taken as the warm-up and played once more by itself |
| `--warm-up` | one in any case, for example after a new graphics driver |
| `--no-warm-up` | none. If the run then waited for shaders, it is not compared with others |

### If the game crashes

The run is repeated by itself, up to three attempts in all, as `my-run-w2` and `my-run-w3`. The same goes for a game that hangs. A scene that was lost in the middle is repeated once. The result says which attempt it is from. After a problem of the graphics driver nothing is repeated: restart the PC first.

## Read the result

It appears on the screen and is saved to `benchmark\run\<name>.log`. This is a real one (Short, RTX 4070 Ti), shortened:

```text
Build       room2   (folder build-room2)
Graphics    NVIDIA GeForce RTX 4070 Ti, driver 621.47
Processor   13TH GEN INTEL CORE I9-13900K
Memory      63.7 GiB
Upscaler    DLSS Balanced (E) 1488x832 > 2560x1440   (what the game drew > what it made of it)
Screen      3440x1440, the picture of 2560x1440 in the middle of it. --resolution 3440x1440 measures the whole screen
Picture     frame generation off, reflex off
Profile     Series S   (--profile series-s; the game ran as Xbox Series S)
Display     small   (compare only runs with the same display)
Warm-up     not needed, this build has played short before
Shaders     all there, no measured frame waited for one

PART           SECONDS     FPS  1% LOW  LONGEST FRAME  CARD BUSY  CARD CLOCK  CARD TEMP
city-walk           27    41.3    36.2          32 ms       67 %    2775 MHz       63 C
sunset-drive        30    69.8    52.8          21 ms       99 %    2760 MHz       69 C
---------------------------------------------------------------------------------------
OVERALL             57    56.3    44.9          32 ms

Graphics card   84 % busy, 2767 MHz, 144 W, at most 72 C
Game alone      processor 33 %, memory 15.1 GB (18.1 GB reserved), graphics memory 6.1 GB, graphics card 71 % as Windows counts it, 100 % of all its work
Whole PC        processor 35 %, its busiest thread 77 %, memory 37.9 GB (22.1 GB before the game), graphics memory 7.4 GB of 12.0 GB (1.3 GB before the game)
Other programs  0.7 % of the processor
Before the game  the card was 2 % busy at 210 MHz, as good as idle

WHAT COULD HOLD THE FRAMES BACK
  V-Sync            off
  Frame limit       frame_rate=240, the highest there is
  Frame generation  off
  MFG Unlocker      not loaded
  Reflex            off
  Delayed frames    none
  NVIDIA, RivaTuner no frame limit, V-Sync not forced (looked at before the start)

RESULT: VALID. Every part was measured completely.
```

What it says: in `sunset-drive` the card is 99 % busy, so a faster card or less work for it gives more fps. In `city-walk` it is only 67 % busy: there the processor sets the pace, and a change for the card shows little.

| Line | Meaning |
|---|---|
| **Upscaler** | its mode, its preset (the letter of the DLSS model, or the version of FSR or XeSS), the size the game drew and the size it was made into. The same mode is not the same work at another size |
| **Profile** | the [console profile](#8-the-console-profiles), and the console the game really ran as |
| **Warm-up**, **Shaders** | whether the run was warm, see [The warm-up](#the-warm-up) |
| **FPS** | frames the game renders each second. Generated ones are never in it |
| **1% LOW** | fps during the slowest 1 % of frames. The closer to FPS, the smoother. Under OVERALL it is the mean of the parts by their length |
| **LONGEST FRAME** | the worst single hitch |
| **CARD BUSY** | near 100 %: the graphics card sets the pace. Well below: the processor does. It is that of the whole card, from `nvidia-smi` |
| **Game alone** | what the game itself used, see [The game and the whole PC](#the-game-and-the-whole-pc) |
| **Whole PC** | the same with Windows and every other program, and how much was taken before the game was there |
| **Other programs** | what everything beside the benchmark took from the processor. From 5 % on there is a warning with the names, from 10 % on the run is not compared |
| **Before the game** | what other programs took from the card before the game was there. The same limits |
| **WHAT COULD HOLD THE FRAMES BACK** | every limiter and how it was, by the game's own log. `!!` in front means it did hold frames back |
| **Your own settings.ini has ...** | what limits *your* game, from your `settings.ini` (`frame_rate`, `reflex` and so on) and `launcher-config.json` (`vsync`, `allowTearing`, `frameCap`, `useMfgUnlocker` and so on). The benchmark neither uses nor changes these files |
| **PROFILE** | every setting of the profile, what was left out of it, and which profile your own game is nearest to |

### The game and the whole PC

Compare the lines of the game. Those of the whole PC change with whatever else is open: of two runs of one build the memory of the whole PC was 40.1 GB in one and 31.7 in the other, that of the game 15.2 in both.

| Value | The game alone | The whole PC |
|---|---|---|
| processor | the time Windows counted for the game's process, as part of all threads | all programs |
| memory | what it has in the RAM, and what it has reserved | all programs, with what was taken before the game |
| graphics memory | what Windows counts for the game's process | the whole card, from `nvidia-smi` |
| graphics card | how long its busiest engine worked for the game, and how much of all its work that was | `CARD BUSY`, from `nvidia-smi` |

**The two values of the card are counted differently.** For Windows it is busy while it works. `nvidia-smi` counts a moment as busy in which anything ran at all. At the limit of the card both say 99 %, but where the processor sets the pace Windows said 38 % and `nvidia-smi` 65. That is not other programs: Windows counted the same 38 % for all of them together. Never set one against the other.

If Windows does not give a value, the result says `not known for the game alone`. Nothing is estimated from the whole PC. Runs from before this was asked for only have the game's memory.

### The verdict

| RESULT | What to do |
|---|---|
| `VALID` | use it |
| `VALID, WITH WARNINGS` | read the warnings. A run whose warning says "Do not compare" is left out by `series.py` and `versions.py` by themselves |
| `NOT VALID` | do not use the numbers. The reason stands behind it, see [Troubleshooting](#a-run-that-does-not-count) |

### The pictures

In the data folder, `play\<name>\shots`: one picture of every part, and `screen.jpg` as the player sees it, with the display. Look at them before you believe a gain. A build that draws less is faster, too.

## Use cases

Times are for Short with builds that are warm, and were measured on an RTX 4070 Ti. A new build adds about 6 minutes for building and 6 for its first warm-up.

### 1. My PC, once

```powershell
python run.py my-pc
```

About 2 minutes. Read [the verdict](#the-verdict) first, then OVERALL. For a number you want to show others, run it a second time under another name; the two should be within 1 to 2 %.

### 2. What a setting costs

```powershell
python series.py "base:" "quality: --ini upscaler_mode=quality"
```

About 8 minutes: two runs of each, in turn. Each variant is a name, a colon and the options of `run.py`, all between quotation marks. The first one is the base that the others are compared with. One without options may be just its name: `base`.

- `--ini` takes any line of Tequila's `settings.ini`, `--set` any `LARP_*` variable.
- A mistyped name does not pass: the result says `The game did not take ...`.
- Several variants work as well: `"base:" "quality: ..." "performance: ..."`.

### 3. My branch against main

```powershell
git commit -am "what I changed"
python versions.py main my-branch --plan
python versions.py main my-branch
```

`--plan` shows what would be built and measured and how long it takes, and does nothing. The second call does it. `main` is the one of recompdev/tequila as GitHub has it now: the script fetches it, also in a clone of your own fork if the original is one of its remotes. Your own is `refs/heads/main`.

If your branch is not on top of `main`, the difference is not that of your change alone. Rebase it, or give the commit it branches off as the base: `python versions.py 1a2b3c4 my-branch`.

Choose the profile your change is for. One in ray tracing may not show at all with Series S: add `--profile ps5-pro-rt`.

### 4. Somebody's pull request

```powershell
python versions.py pr:450
```

A pull request is **foreign code that runs on your PC**. The first call builds nothing: it shows the changes, names files that run while building, and prints the command to read them. After you have read them, name exactly that commit:

```powershell
python versions.py pr:450 --reviewed 1a2b3c4d5
```

If the pull request gets a new commit, it has to be read again.

It is measured as `main` will have it once it is merged, against `main` without it. So the difference is that of the pull request alone. The merge happens only in the database of git: your branches and files stay as they are.

| Situation | What the script does |
|---|---|
| conflicts with `main` | names the files. Alone it is measured against the commit it branches off, if the scenes fit there |
| changes nothing the game is built from | says so and stops |
| changes nothing in `native\` | a note: it may make no difference here |
| does not build, or crashes, among several | the others are still measured |

Several at once, all against `main`: `python versions.py main pr:450 pr:451 --reviewed 1a2b3c4d5 --reviewed 6e7f8a9b0`.

### 5. A pull request on top of another

```powershell
python versions.py pr:450 pr:460 --reviewed 1a2b3c4d5 --reviewed 6e7f8a9b0
```

Give the lower one first: it is the base. Against `main` the result would be that of both together.

### 6. Two releases

```powershell
python versions.py v1.1.0 v2.0.0
```

The scenes fit into v1.1.0-rc1, v1.1.0 and v2.0.0. They also fit into v1.2.0-rc2, by the code: it was not built or played with them. They do not fit into v1.0.0, v1.0.1-rc2 and 2.0.0-rc1, where the code around them differs; the script says so and names the files.

A version that has all of `main` that is in your checkout gets the scenes as they are now, with everything corrected in them since. An older one gets them as they first were. So v1.1.0 comes without the later corrections, and its traffic can be another one than in v2.0.0; the commit `44305603`, which is v1.1.0 with all of them, is the fairer one to compare with.

### 7. DLSS, FSR and XeSS

```powershell
python series.py "dlss:" "fsr: --ini upscaler=fsr" "xess: --ini upscaler=xess"
```

About 12 minutes. `compare.py` notes that the upscalers differ, which is the point here. The same mode does not promise the same picture: compare the pictures, and [the picture in motion](#the-picture-in-motion).

The benchmark uses DLSS preset E for every card. The game by itself takes M, or K on an RTX 20 or 30. For another: `--set LARP_DLSS_PRESET=11` (A is 1, K is 11, M is 13).

### 8. The console profiles

```powershell
python run.py pro-1 --profile ps5-pro
python series.py "s:" "x: --profile series-x" "pro: --profile ps5-pro" "rt: --profile ps5-pro-rt"
```

| `--profile` | The game runs as | Settings |
|---|---|---|
| `series-s` (default) | Xbox Series S | the game's own, upscaler balanced: the lightest |
| `series-x` | Xbox Series X | upscaler quality, the finest textures of cars, people and decals |
| `ps5-pro` | Xbox Series X | the launcher's tuned preset, with Ray Reconstruction and Max Ray Tracing where the card can do them |
| `ps5-pro-rt` | Xbox Series X | the same, and rays for the shadows of the sun and of local lights |

The settings are read from the source of the launcher and fitted to the card as the launcher does. `frame_rate`, `reflex`, `frame_generation`, `frame_generator` and `desired_fps` of a profile are left out, as they limit frames or add generated ones. Compare only runs of one profile.

### 9. Generated frames

```powershell
python run.py fg-2x --frame-generation 2x
python run.py fg-4x --frame-generation 4x --mfg-unlocker
```

A test of its own, see [Frame generation](#frame-generation).

### 10. A mod

```powershell
python series.py "without:" "with: --set LARP_MODS_DIR=D:\mods\one"
```

Mods are off in every run. This one loads those in the folder you name. A mod is foreign code with full access to your PC, see [mods.md](mods.md).

### 11. A gain below 2 %

```powershell
python versions.py main my-branch --times 4
```

About 16 minutes. Two runs of each find about 3 %; for less, more runs are needed. Look at `OVERALL` and at its `+/-`. If it still says `no clear difference`, the honest result is that none was found with this many runs.

### 12. A scene of my own, in the rain

```powershell
python scenes.py new my-way --start=-655,-372 --points "-513,-400 -265,-453"
python scenes.py new my-rain --from my-way --begin 0 --end 60 weather=heavy-rain clock=12:00
python run.py rain-1 --scene my-rain
```

The first call starts the game and lets its own driver drive the way once. The second needs only seconds and no game. See [Scenes](#scenes).

## Compare fairly

`series.py` and `versions.py` compare by themselves. Runs that are there already are compared by name, those of A, `--`, those of B:

```powershell
python compare.py run-1 -- run-2
python compare.py a-1 a-2 a-3 -- b-1 b-2 b-3
```

A real comparison of two groups of one build, three runs each. B only had a library loaded that did nothing, so the two should be equal:

```text
FPS                            build A |                 build B
city-walk         42.1    41.9    42.2 |    40.1    42.5    40.5   B is  -2.5 % +/-4.9   no clear difference (runs of one build differ by 5.8 %)
sunset-drive      69.8    69.9    70.4 |    70.2    69.6    72.0   B is  +0.8 % +/-3.0   no clear difference (runs of one build differ by 3.4 %)
overall           56.7    56.6    57.0 |    55.9    56.8    57.1   B is  -0.3 % +/-1.8   no clear difference (runs of one build differ by 2.0 %)
```

| Part of the line | Meaning |
|---|---|
| `B is -2.5 %` | how far the mean of B is from the mean of A |
| `+/-4.9` | what chance alone may make with runs that differ this much (a t-test at 95 %) |
| `a real difference` | the difference is larger than that |
| `no clear difference` | it is not. That does **not** mean equal: more runs make `+/-` smaller |

Between two equal versions chance still looks like a difference in about one line of 20. So `overall` counts more than a single part, and one part that stands out alone deserves more runs before it is reported.

### Rules

1. **At least two runs of each**, four or more for differences below 2 %. One run of each says nothing about chance, and `compare.py` says so.
2. **In turn, there and back** (A B, B A), so that a PC that grows warm favours none. `series.py` and `versions.py` do that.
3. **Same scene, profile, size, display and driver.** `compare.py` prints a `NOTE` if one of them differs.
4. **The same picture quality.** Compare the pictures of both, zoomed in.
5. **On the same PC, on the same day.** A new driver or a Windows update may move the numbers.
6. **Read the warnings** before you trust a small difference.

### What to put into a pull request

- the output of [`report.py`](#reportpy) for your series: versions, settings, frames, use of the hardware, and the PC;
- whether the change acted, by the game's log, and whether the picture is the same;
- what you did not test.

```powershell
python report.py --check ..\run\report-0101-213455-pr550.md
```

`series.py` and `versions.py` save that report at their end and name the file. `0101-213455` is the time of the series. This command looks for what should not be published, such as paths and names.

### What cannot be compared

- runs of different scenes, profiles or sizes, as a statement about a build;
- a test of generated frames with an ordinary one;
- results from before the limits were switched off (with `frame_rate=60`, Reflex and 2x) with those of today;
- your number with that of somebody else's PC, as a statement about a build.

## Frame generation

Generated frames are off in every ordinary run: they are none of the version's own, and making them takes time from those that are. They have a test of their own:

```powershell
python run.py fg-2x --frame-generation 2x
python series.py "fg3-old: --build BUILD-1 --frame-generation 3x --mfg-unlocker" "fg3-new: --build BUILD-2 --frame-generation 3x --mfg-unlocker"
```

The result then has both numbers. A real one, 4x on an RTX 4070 Ti (one run, in which the game was behind another window for 7 s):

```text
FRAME GENERATION 4x with the MFG Unlocker
  city-walk       41 fps rendered, 164 shown
  sunset-drive    54 fps rendered, 205 shown
```

`rendered` is what the game itself made, and what `FPS` and `compare.py` count. `shown` is with the generated ones.

| Card | Generator | Possible |
|---|---|---|
| RTX 50 | DLSS | 2x, 3x, 4x |
| RTX 40 | DLSS | 2x; 3x and 4x with `--mfg-unlocker` |
| RTX 20 and 30 | FSR, with `--mfg-unlocker` DLSS | 2x |
| GTX, AMD, Intel | FSR | 2x |

- **Reflex is on here** where DLSS generates the frames, which needs it. The result lists it with that reason.
- **The MFG Unlocker** is a library that comes with your Tequila. `--mfg-unlocker` loads it, for a GeForce RTX and only together with `--frame-generation`. It is in no other test, whatever your launcher says (`useMfgUnlocker`). A run in which it was loaded without having been asked for is `NOT VALID`, also if it came from a `version.dll` beside the program.
- **Its menu stays closed.** The unlocker opens it over the game at the first start of every new build, unless its settings say otherwise. The benchmark writes those settings (`RTX40MFG-UI.ini` in the build's `native` folder) before each run, so nothing you choose in the menu is in the next one. If the menu was opened all the same, for example with Backspace, the result says so and the run is not compared.
- If fewer pictures were shown than asked for, the result says how many, and the run is not compared.

To *see* generated frames, record the screen with [`motion.py --screen`](#the-picture-in-motion).

## The picture in motion

Upscalers lose most of their quality while the picture moves. A screenshot of a standing camera does not show that. This does:

```powershell
python motion.py dlss "balanced:" "quality: --ini upscaler_mode=quality"
```

A bit more than a minute a variant, and a warm-up first for a build that has not played it yet. The camera drives, turns and goes sideways past palms and trees, and stops from one frame to the next in a frozen world. The first standing frame still consists of what was seen in motion. The same view a second later shows what it should have been.

A real result for one of the three stops:

```text
STOP      VARIANT     LOST AT STOP  AFTER 1  AFTER 2  AFTER 4  AFTER 8  DETAIL IN MOTION  AT REST  FLICKER
forward   balanced            4.70     4.20     3.82     3.36     2.64             100 %    100 %     1.40
forward   quality             4.60     4.11     3.65     3.24     2.50             110 %    107 %     1.41
```

| Column | Meaning | Better |
|---|---|---|
| LOST AT STOP | how far the first standing frame is from the settled one, in the detailed parts | lower |
| AFTER n | the same, n frames later: how fast the picture recovers | falls faster |
| DETAIL IN MOTION | edges in the first standing frame, the first variant is 100 % | higher, if the pictures agree |
| AT REST | the same in the settled one | higher, if the pictures agree |
| FLICKER | how much the settled picture still changes from frame to frame | lower |

Two runs of one variant differ by up to 15 % in what was lost and 5 % in the detail in motion. Smaller differences say nothing; here only the detail is one. **The pictures decide**: shimmer has edges, too. They are `run\motion-<name>-<stop>.jpg`, with the frames of all variants side by side, enlarged where they lose most.

| Option | Does |
|---|---|
| `--windy` | trees sway in a strong wind. They sway on after the stop, so only the pictures count |
| `--night` | ropes of light and neon signs at night |
| `--again` | evaluates the pictures of `NAME` once more, without the game |
| `--screen` | records the monitor instead (needs ffmpeg), so that generated frames are seen as well |

```powershell
python motion.py fg --screen "off:" "generated: --frame-generation 2x --set LARP_FG_ONLY_GENERATED=1"
```

`LARP_FG_ONLY_GENERATED=1` shows nothing but the generated frames. The fps of these runs count for nothing.

## Scenes

Short, Medium and Long are the ones to compare results with. Two runs compare only in the same scene.

| Part | In | What happens |
|---|---|---|
| `city-walk` | all | on foot at 22:00 past a police scene and bars, with a crowd and 97 to 119 vehicles. On an RTX 4070 Ti the processor sets the pace here |
| `sunset-drive` | all | a drive on the highway at 20:05. On an RTX 4070 Ti the card sets the pace here |
| `rain-drive`, `fog-drive` | Medium, Long | drives in heavy rain and in fog |
| `camera-flight` | Medium, Long | the camera flies along a street at night |
| `explosions` | Medium, Long | a drive at night with explosions |
| `sandstorm-drive` | Long | a drive through a sandstorm at 14:00 |
| `weather-change-city`, `weather-change-country` | Long | drives during which the weather changes. Two measurements each |

### A scene of your own

```powershell
python scenes.py list
python scenes.py map
```

`map` draws the known roads with their coordinates into `recordings\map.png`, to choose points from. Then there are two ways.

**A new way.** The game's own driver drives it once and records it with all traffic:

```powershell
python scenes.py new my-way --start=-655,-372 --points "-513,-400 -265,-453"
```

**A stretch of a recording**, in another situation. Seconds, and no game:

```powershell
python scenes.py places my-way
python scenes.py new my-rain --from my-way --begin 0 --end 60 weather=heavy-rain clock=12:00
python scenes.py new my-storm --from my-way --begin 0 --end 60 weather=sunny "at=30 weather thunderstorm"
```

`places` shows where the recording is at which second. Everything of a scene is in `scenes\NAME\recipe.txt`: edit it, then `python scenes.py build NAME`.

| KEY=VALUE | Meaning | Without it |
|---|---|---|
| `clock`, `date` | time of day, and day month year | `5:00`, `21 6 2026` |
| `minute` | milliseconds per minute in the game | `2400` |
| `weather` | `sunny`, `cloudy`, `overcast`, `haze`, `fog`, `rain`, `heavy-rain`, `thunderstorm`, `hurricane`, `sandstorm`, or the game's own name for one | `am_sunny` |
| `seed` | the random numbers of pedestrians and parked cars | `7` |
| `car` | the car of the player | `jugular` |
| `vehicles`, `radius` | so many vehicles, within so many metres | `80`, `220` |
| `speed`, `style` | km/h and driving style of the game's driver, for a new way | `60`, `786603` |
| `foot` | seconds measured on foot before the drive | `11` |
| `section`, `gap` | seconds of a measured part, and between two | `30`, `6` |
| `at` | `"at=SECOND COMMAND"`, several times. Allowed are `weather`, `explode`, `clock`, `clockrate`, `set`, `shot` and `trainer` | |

- Names have only a-z, 0-9 and `-`. A scene that is there is not replaced.
- A coordinate with a minus needs the `=`: `--start=-419,-358`. A value with spaces goes between quotation marks: `"date=24 12 2026"`.
- Rain and wet roads are there at once with `rain` (half), `heavy-rain`, `thunderstorm` and `hurricane` (full).
- `parts.py` puts scenes like Short together from several parts, by `parts.txt`. The recordings behind Short, Medium and Long (200 MB) are not in the repository, so these three cannot be built again without them. Their `scene.txt` is complete.

### The steps of scene.txt

`recipe.txt` and `parts.txt` are turned into `scene.txt`, which is what the game reads, a step a line. You rarely write one by hand. The full grammar is at the top of [test-spot.txt](../native/docs/scenes/test-spot.txt).

| Purpose | Steps |
|---|---|
| go somewhere | `go`, `camera`, `fly`, `zone`, `focus` |
| move | `car`, `beside`, `enter`, `drive`, `trip`, `walk`, `lookon`, `arrive`, `at` |
| the world | `clock`, `clockrate`, `date`, `weather`, `weatherstays`, `seed`, `population`, `traffic`, `empty` |
| what happens | `explode`, `gunfire`, `weapon`, `hold`, `trainer`, `set`, `key` |
| measure and see | `measure`, `shot`, `ready`, `wait`, `freeze`, `player`, `touch`, `record` |

A scene needs at least one `measure` or `zone`, and every name only once. Save it as UTF-8 without a mark at the beginning (BOM).

---

# Part C: looking things up

## Options

`python <script> -h` prints the same in short. An option that takes a value can be written `--scene short` or `--scene=short`. Options cannot be shortened, and a mistyped one is refused before anything starts.

### run.py

Plays one scene on one build and sums it up: `python run.py [NAME] [OPTIONS]`

| Option | Values | Without it | Notes |
|---|---|---|---|
| `NAME` | up to 80 characters | the scene and the time | each name once. None of `< > : " / \ \| ? *`, no dot or dash in front |
| `--scene` | `short`, `medium`, `long`, a folder of `scenes` | `short` | |
| `--build` | a build folder | `build` in `benchmark.ini`, else the newest | |
| `--profile` | `series-s`, `series-x`, `ps5-pro`, `ps5-pro-rt` | `series-s` | see [the console profiles](#8-the-console-profiles) |
| `--resolution` | `WIDTHxHEIGHT` | `2560x1440` | the output. What the game draws follows from the upscaler's mode |
| `--ini` | `KEY=VALUE` | | a setting, as in Tequila's `settings.ini`. Several times |
| `--set` | `NAME=VALUE` | | an environment variable for Tequila. Several times |
| `--overlay` | `small`, `full`, `off` | `small` | |
| `--warm-up` | | by itself when needed | not together with `--no-warm-up` |
| `--no-warm-up` | | | |
| `--compare` | names of earlier runs | | puts them beside this one |
| `--frame-generation` | `2x`, `3x`, `4x` | off | see [Frame generation](#frame-generation) |
| `--mfg-unlocker` | | off | only with `--frame-generation`, and on a GeForce RTX |
| `--record` | seconds, up to 600 | | records video of the part `--record-at` names. Needs ffmpeg. The run is not compared |
| `--record-at` | name of a part | | the part to record |
| `--menu` | | | the menu of `Start-Benchmark.cmd` |

Rarely needed, mostly for work on the benchmark itself:

| Option | Meaning |
|---|---|
| `--minutes N` | gives the run up after so many minutes. Without it: 30 |
| `--no-save` | starts without a save |
| `--saves FOLDER` | takes this folder in `save\7952987A` of the data folder instead of `saves` |
| `--burst N` | writes so many whole frames in a row from 1 s after a flight of the camera begins. `motion.py` uses it. The run is not compared |
| `--dumps` | keeps the lists and buffers the game writes beside every picture, 100 MB a part |

`play.py` is the part of `run.py` that starts the game and watches it. It takes the same options, but checks less and sums nothing up. Use `run.py`.

### series.py

Several variants in turn, unattended: `python series.py [--scene SCENE] [--times N] "base" "NAME: OPTIONS" ...`

| Option | Values | Without it |
|---|---|---|
| `--scene` | as above. Stands before the variants and holds for all of them | `short` |
| `--times` | runs of each variant | `2` |
| `"NAME: OPTIONS"` | a name of up to 60 characters, and any options of `run.py` except `--scene` | |

A path with spaces goes between single quotation marks inside the double ones: `"own: --set 'LARP_DLSS_PATH=C:\my dlss'"`.

### versions.py

Builds what is missing and measures versions in turn: `python versions.py A B [C ...] [OPTIONS]`. The first is the base.

| A version can be | Example |
|---|---|
| a build that is there | `build-c-1a2b3c4d5` |
| a release or another tag | `v2.0.0` |
| a commit, or what is checked out | `1a2b3c4d5`, `HEAD` |
| a branch, here or of a remote | `my-branch`, `origin/my-branch` |
| `main` of recompdev/tequila, as GitHub has it | `main` |
| your own `main` | `refs/heads/main` |
| a pull request. Alone, it brings its own base | `pr:450`, or its address |

| Option | Values | Without it |
|---|---|---|
| `--scene` | as above | `short` |
| `--times` | runs of each version | `2` |
| `--plan` | shows what would happen and how long it takes. Builds and starts nothing | |
| `--build-only` | builds, and does not measure. One version is enough then | |
| `--reviewed` | the commit of a pull request you have read. Once for each | |
| `--profile`, `--ini`, `--set`, `--resolution`, `--frame-generation`, `--mfg-unlocker` | as in `run.py`, for every run | |

### compare.py

`python compare.py RUN ... [-- RUN ...]`. No options. A run is its name, or its file in `run`. With one group it shows how much the runs differ, with two whether B is faster than A.

### report.py

What two versions or settings did with the hardware, as text for a pull request: `python report.py SERIES`, or `python report.py RUN ... -- RUN ...`. Every number comes from the files of the runs. Runs that do not count are refused, and those a series threw away are named.

`series.py` and `versions.py` do this by themselves at the end, with `fps` as the measure and with `--pc`: they print the first lines and save the rest. Use the command for another measure, a heading of your own, or older series.

The first lines give two answers, whichever measure decides:

- **Speed**: fps, 1 % low, and with generated frames the fps on the screen.
- **Hardware**: the game's graphics memory, its memory, its use of the card and the processor, and the power of the card. What differs has its values, the rest is named as `No clear difference`.

The rows that begin with `The game` are of the game alone, those with `Whole PC` have Windows and every other program in them, see [The game and the whole PC](#the-game-and-the-whole-pc). Where runs are too old to know the game alone, the report says so and takes the whole PC.

| Option | Values | Without it |
|---|---|---|
| `--primary` | the measure that decides, see below. One part of the scene: `fps:city-walk` | `fps` |
| `--of` | the variant to compare with the first, if the series has more than two | |
| `--title` | the heading | the names of the two sides |
| `--pc` | adds the table of `system.py` | |
| `--out` | a file to write it to as well | |
| `--check` | a finished report. Names every line with a path, a name of this PC or its user, a key, a serial number, another program, or a place nobody filled in | |

| `--primary` | Is | Better |
|---|---|---|
| `fps`, `low` | the rendered frames, and their 1 % low | more |
| `shown` | fps on the screen, only with `--frame-generation` | more |
| `vram`, `vrammean` | graphics memory of the game, at most and on average | less |
| `gameram`, `game` | memory of the game, at most: in the RAM, and reserved | less |
| `cardvram` | graphics memory of the whole card, for runs too old to know that of the game | less |
| `perwatt` | fps for 100 W of the card | more |

Choose it **before** the runs, for what the change is about. The table has about 30 lines, and by chance alone about one in 20 looks like a difference. Use of the card and the processor, clock, power, temperature, the longest frame and the memory of the whole PC are shown as well, but do not decide: they are neither good nor bad by themselves, or too much chance.

`+/-` is that of `compare.py`. For the hardware it is never less than what runs of one build differed by on the PC the benchmark was tested on, so that two runs that happen to agree do not make a difference of nothing.

### system.py

`python system.py` prints the PC as a table: graphics card, driver, VBIOS, power limit, PCI Express, Resizable BAR, processor, memory with its speed, Windows, power plan, mainboard, disk and screen. `--json` is for programs. It only looks, needs no administrator, and never prints names of the PC or its user, serial numbers or paths. What it cannot find out is `not available`. For a card that is not from NVIDIA that is everything except its name and driver.

### motion.py

`python motion.py NAME [OPTIONS] "A: OPTIONS" "B: OPTIONS" ...`, with `--windy`, `--night`, `--screen` and `--again`. See [The picture in motion](#the-picture-in-motion). The options of a variant are `--build`, `--profile`, `--resolution`, `--ini`, `--set`, `--frame-generation` and `--mfg-unlocker`.

### scenes.py

| Command | Does |
|---|---|
| `list` | all scenes and recordings |
| `map` | draws the known roads |
| `places RECORDING` | where a recording is at which second |
| `new NAME --start X,Y --points "X,Y[,KMH] ..." [KEY=VALUE ...]` | a new way, driven once in the game |
| `new NAME --from RECORDING --begin S --end S [KEY=VALUE ...]` | a stretch of a recording |
| `build NAME` | makes the scene again after a change of its recipe |

### Which option goes where

| | `run.py` | a variant of `series.py` | `versions.py` | a variant of `motion.py` |
|---|---|---|---|---|
| `--scene` | yes | no, before the variants | yes | no, it has its own |
| `--build` | yes | yes | no, name the build as a version | yes |
| `--profile`, `--ini`, `--set`, `--resolution` | yes | yes | yes | yes |
| `--frame-generation`, `--mfg-unlocker` | yes | yes | yes | yes |
| `--overlay` | yes | yes | no | no, it is off |
| `--warm-up`, `--no-warm-up` | yes | yes | no | no |
| `--times` | no | no, before the variants | yes | no |

## What is switched off, and why

The benchmark asks how fast a version *can* go. So whatever limits or delays frames is off in every run, whatever you use for your own game.

Settings (`--ini`):

| Setting | In every run | Why |
|---|---|---|
| `frame_rate` | `240` | the highest Tequila knows; there is no "off". Who reaches it gets a warning: take a higher `--resolution` |
| `frame_generation` | `off` | generated frames are none of the version's own, and take time from those |
| `reflex` | `off` | with `on` and `boost` Tequila lets every frame begin later, for a shorter delay of the input: 7 to 9 ms each on an RTX 4070 Ti |
| `frame_warp` | `off` | changes the finished picture once more, see [frame-warp.md](frame-warp.md) |

Variables (`--set`):

| Variable | In every run | What it would do otherwise |
|---|---|---|
| `LARP_VSYNC` | `0` | the screen would set the pace |
| `LARP_TEARING`, `LARP_NO_TEARING` | `1`, `0` | a picture would wait until the screen is ready for it |
| `LARP_FRAME_CAP` | `off` | a limit for all pictures shown, generated ones too |
| `LARP_PACE` | `0` | every frame would stay for the same number of refreshes of the screen |
| `LARP_SMOOTH_FRAME_PACING` | `0` | a picture behind a late one would be held back |
| `LARP_SL_REFLEX_LIMIT` | `0` | the driver would hold the frames to a rate |
| `LARP_PAUSE_IDLE_SECS` | `0` | a paused game would go at 5 fps when nobody touches it |
| `LARP_UNFOCUSED_FPS` | not set | a limit while another window is in front |

Another value for one of them is refused before the game starts, also as a variable in place of the setting (`LARP_FRAME_RATE` and so on):

```text
--ini frame_rate=60: this holds the frames back or adds generated ones, and the benchmark measures what a version can do without that. Leave it out (frame_rate is 240 in every run). Frame generation has its own test: --frame-generation 2x
```

Tools that make generated frames are refused in an ordinary run as well: `LARP_MFG_UNLOCKER`, `LARP_XEMFG`, `LARP_OPTISCALER_XEFG` and `LARP_DLSS_INT8_FG`.

**Three looks make sure of it.** The options are checked before the start, the [limits outside Tequila](#limits-outside-tequila) as well, and after the run the game's own log is read. If something held the frames back after all, the run is `NOT VALID`.

**How to measure one of them anyway?** Generated frames have [their own test](#frame-generation), with Reflex where DLSS needs it. For the others there is none: a limit measures itself. `motion.py` is the one exception. It compares pictures and not fps, so it plays at `frame_rate=60`, and the camera moves as far from frame to frame in every variant.

## What the benchmark sets itself

These belong to the benchmark. To set them by `--set` is refused, and the message says what to use instead:

| Variable | Is | Use |
|---|---|---|
| `LARP_CONSOLE` | the console | `--profile` |
| `LARP_RESOLUTION` (and `--ini resolution`) | the size | `--resolution` |
| `LARP_PERF_OVERLAY` | the display | `--overlay` |
| `LARP_SCENE`, `LARP_SCENE_END`, `LARP_SCENE_SHOTS` | the scene, its end and its pictures | `--scene` |
| `LARP_DATA_DIR` | the data of the run, never yours | `data` in `benchmark.ini` |
| `LARP_LOG_FILE` | the log that is watched | |
| `LARP_INPUT_SCRIPT`, `LARP_NO_PADS` | the input | |
| `LARP_ENGINE`, `LARP_SKIP_START` | the native engine, and the way into the world | |

`LARP_LOG` may be changed, but has to keep the level `info`, as the results are read from the log: `--set LARP_LOG=render=debug,info`.

These are the same in every run, and can be changed with `--ini` or `--set` if that is what you want to measure:

| Set to | |
|---|---|
| `upscaler` | `dlss` with an RTX card, else `fsr` |
| `upscaler_mode` | `balanced`, or what the profile says |
| `LARP_DLSS_PRESET` | `5`, which is preset E |
| `motion_blur`, `depth_of_field` | `off` |
| `skip_intro` | `on` |
| `LARP_RT` | `hardware` |
| `LARP_MIP_BIAS` | `stable` |
| `LARP_LAZY_PIPELINES` | `0` |
| `LARP_SUBRENDER_WORKERS` | `auto` |
| `LARP_WEATHER_FIX` | `1` |
| `LARP_DS_SPEAKER` | `0` |
| `LARP_MODS_DIR` | an empty folder, and mods are off. Naming a folder turns them on |

Variables of your own that begin with `LARP_`, `TEQUILA_`, `VKD3D_` or `DXVK_` do not reach the game.

## Limits outside Tequila

They are yours, so the benchmark only reads them. If one is on, it names it and does not start:

| Message | What to do |
|---|---|
| `"Max Frame Rate" is` ... `fps` | NVIDIA Control Panel, Manage 3D settings: set it to Off |
| `"Vertical sync" is forced on` | the same place: "Use the 3D application setting" |
| `RivaTuner Statistics Server limits the frame rate to` ... | close it, or set "Framerate limit" to 0 |
| `Windows is set to save power` | Settings, System, Power: plan "Balanced", power mode "Balanced" or "Best performance" |
| `The PC runs on its battery` | plug the charger in |
| `The energy saver of Windows is on` | turn it off |

**What it cannot see.** Turn these off for the game yourself:

- generated frames the driver adds by itself: NVIDIA Smooth Motion, AMD Fluid Motion Frames;
- Radeon Chill, and a frame limit in AMD's or Intel's own software.

## Files and exit codes

In the clone, `benchmark\`:

| Path | Content |
|---|---|
| `Start-Benchmark.cmd` | menu and start |
| `benchmark.ini` | settings of this PC, optional |
| `run\<name>.log` | the result of a run |
| `run\series-<time>.log` | the result of a series. `report.py` reads it |
| `run\report-<time>-<name>.md` | the same with the use of the hardware, the versions and the PC, ready for a pull request |
| `run\motion-<name>.log`, `.txt`, `-<stop>.jpg` | the result of `motion.py` |
| `bench\scenes\`, `bench\recordings\` | scenes; the known roads and your own recordings |
| `bench\settings\` | the settings every run starts with |

In the data folder:

| Path | Content | Can it go? |
|---|---|---|
| `build-*\` | builds, about 2 GB each once they were played. `origin.txt` names the commit | yes, it is built again when needed |
| `cache-*\` | converted shaders of each build, 3.5 to 7 GB | yes, the next run takes longer |
| `play\<name>\` | everything about one run, some 15 MB | yes, but then `compare.py` no longer finds it |
| `play\build-log-*.log` | the output of builds | yes |
| `save\` | the copy of your save | yes, a new copy is made. Runs with another save do not compare |

In `play\<name>\`:

| File | Content |
|---|---|
| `outer.log` | the game's log. Every number of the result comes from here, or from the next three files |
| `gpu.csv` | once a second from `nvidia-smi`: time, memory, load, clock, memory clock, temperature, power, what limits the clock, PCIe generation, index of the card |
| `hw.csv` | once a second. Whole PC: load of the processor and of its busiest thread, memory. Game: memory, processor, graphics memory, graphics card. Last, the card for all programs, counted as for the game |
| `unlocker.log` | only with `--mfg-unlocker`: the unlocker's own log. `opens=` in it counts how often its menu was opened |
| `others.csv` | once a second: what other programs took from the processor, and which one most |
| `pm.csv`, `ab.csv` | from PresentMon and MSI Afterburner, if they are there |
| `shots\` | the pictures |
| `config.json` | what was played |
| `result.json` | what came of it |
| `invalid` | an empty file: this run does not count |
| `data\` | the data folder of the game for this run, with the copied save |

`config.json`:

| Field | Content |
|---|---|
| `profile`, `scene`, `overlay`, `ini`, `set` | the options |
| `free` | `true` if nothing limits frames and none are generated |
| `mfg_unlocker` | whether it was asked for |
| `exe`, `cmd` | the first 12 digits of the SHA-256 of `tequila.exe`, and how it was called |
| `card_before` | load and clock of each card before the game started |
| `rtss` | whether RivaTuner was running |
| `start`, `save`, `tequila` | when, with which save, and the Tequila that lent its upscalers |

`result.json`:

| Field | Content |
|---|---|
| `valid` | `false`: the numbers do not count, `why` says the reason |
| `compare` | `false`: left out of comparisons, although it is valid |
| `warnings` | as in the result |
| `profile`, `upscaler` | the profile; name, mode, preset and sizes |
| `warm_up`, `waited_for_shaders` | how the run was warmed; milliseconds waited, and drawings left out |
| `crashed` | the attempts before this one |

`report.py` ends with 0 if it wrote a report, and with 1 if it refused the runs or `--check` found something.

Exit codes of the others, for scripts of your own:

| Code | `run.py` | `series.py`, `versions.py` | `compare.py` |
|---|---|---|---|
| 0 | valid, also with warnings | something was compared, or the plan or build is done | compared |
| 1 | not valid, refused or broken off | nothing to compare, a build failed, or refused | refused |
| 2 | | a wrong option | |
| 3 | the graphics driver reported a problem | | |

## Troubleshooting

Look for the words of the message. `...` stands for what differs.

### Getting ready

| Message or sign | What to do |
|---|---|
| `Python 3.10 or newer with Pillow is needed` | install Python from python.org, then `python -m pip install pillow` |
| `Pillow is missing in this Python` | run the command it prints. It is for the Python that was used, which may be another one than `python` |
| `This Python has 32 bits` | install the 64-bit Python |
| `Missing: game`, `Missing: tequila` | start it in a terminal and type the path, or write it into `benchmark.ini` |
| `benchmark.ini: ... does not exist` | the path in that line is wrong |
| `is no Tequila folder (dlss and streamline are missing)` | name the folder that has `tequila.exe`, `dlss` and `streamline` |
| `is inside the source of Tequila` | choose a data folder outside of the clone |
| `There is no save` | play the prologue once in the ordinary Tequila and save there, or name a Tequila that has one |
| `There is no build yet` | see [Build](#build) |
| `GB are free on the disk of` | make room, or move the data folder with `data` in `benchmark.ini` |

### Building

| Message or sign | What to do |
|---|---|
| `is no git clone` | a ZIP cannot be built from. Clone Tequila, and use the folder `benchmark` in it |
| `was cloned without its history` | `git fetch --unshallow` |
| `Git 2.40 or newer is needed` | update Git for Windows |
| `Rust is missing` | install it from rustup.rs |
| `dxc.exe is missing` | install the Windows SDK, or set the variable `DXC` to its path |
| `the build failed` | the end of the log is shown, all of it is in `play\build-log-*.log` in the data folder |
| `exists (left by a build that was broken off, delete it)` | delete the folder it names |
| `to measure against. Get it with` | run the command it prints |
| `changes the same places as the scenes do, needs merging by hand` | this version cannot be measured as it is. Merge the scenes into it yourself, and measure that commit |
| `has not been reviewed` | read the code with the command it prints, then name the commit with `--reviewed` |
| `conflicts with main in` | its author has to bring it up to date. Alone it may still be measured |
| `changes nothing the game is built from` | documents, or the launcher: there is nothing to measure |
| `The same version twice` | two names for one commit |
| `One version alone is no comparison` | give a base as well: `main my-branch` |
| `changed files are not committed and so not in this build` | commit them, if they should be measured |

### It does not start

| Message or sign | What to do |
|---|---|
| `is running: a tequila or its launcher` | close both |
| `Another benchmark is playing at this moment` | wait until it is done |
| `Something outside Tequila holds the frame rate back` | see [Limits outside Tequila](#limits-outside-tequila) |
| `this holds the frames back or adds generated ones` | leave the option out, see [What is switched off](#what-is-switched-off-and-why) |
| `the benchmark needs ... itself` | use the option it names |
| `want NAME=VALUE` | a `=` is missing, or the name holds a sign that is no letter, digit or `_` |
| `unrecognized arguments` | a mistyped option, or one of another script |
| `There is a run ... already` | take another name |
| `cannot be used: at most 80 characters` | take a simpler name |
| `is a scene. To play it` | the first word is the name of the run: `--scene medium` |
| `--mfg-unlocker is for generated frames` | add `--frame-generation` |
| `this card has the generated frames of FSR` | only `2x` is possible |
| `the settings of a profile are in the source of the launcher` | use the folder `benchmark` inside a clone; alone it knows only Series S |
| `The game did not start` | the last lines of its log stand below. Start the same build by hand once |

### While it runs

| Sign | Explanation |
|---|---|
| the first warm-up of a build seems to stand still | the game converts its shaders, about 4 minutes |
| the picture is covered between two places | the game loads. That time is not measured |
| black beside or around the picture | the output is 2560x1440 on a larger screen. `--resolution` measures another size |
| the game comes to the front by itself | on purpose: behind another window it would not be measured properly |
| nobody can play | on purpose: pads are off. Do not touch keys or mouse |

### A run that does not count

| Reason after `NOT VALID` | What to do |
|---|---|
| `The game hung or crashed` | it was tried three times. Play the same build by hand; if only one of two versions does it, that is a result, too |
| `the title has said nothing for 40 s` | the same |
| `the game never got into the world` | look into `outer.log` of the run. Is the save after the prologue? |
| `SCREEN BLACK for three looks` | the screen was off or locked, or something covered it |
| `The graphics driver reported a problem` | do not run again before the driver works properly: restart the PC first. A series ends here |
| `the scene was lost` | the game did not make a car, or the car left its way. It was already played once more. In a scene of your own, check the way and the car |
| `the game did not run the scene` | the reason stands behind it: a mistake in the scene with its line, or a game that is not build 1.0.2.1 |
| `parts were measured` | run it again; if it stays, look into `outer.log` |
| `vehicles of ... were missing`, `parts never appeared` | the game did not make them. Run it again |
| `the presents waited for the screen (V-Sync)` | something outside Tequila forces V-Sync |
| `Tequila let the frames begin later (tick hold)` | a limiter was on that the benchmark did not know of: please report it |
| `the MFG Unlocker was loaded although nobody asked for it` | remove the `version.dll` beside the program |
| `no generated frames were seen` | the card or its driver does not make them in this way |
| `and the profile ... is another console` | the build does not know the console of the profile |

### Warnings

| Warning | Compared? | What to do |
|---|---|---|
| `The graphics card ran at only` ... `MHz` | no | the reason stands behind it. Close overlays and recording tools; if that does not help, restart the PC |
| `Other programs used` ... `of the processor` | up to 10 % | close what it names |
| `Another program kept the graphics card` | up to 10 % | a video, a recording, a wallpaper that moves |
| `The game was behind another window` | no | do not touch the PC, and turn notifications off |
| `Something held the player up on the way` | no | run it again |
| `vehicles of ... never appeared` | up to 20 % missing | run it again |
| `The game did not take` | no | there is no such setting, or not this value. Compare with your `settings.ini` |
| `This version of the game does not know` | yes | an older version lacks settings of the profile. It played without them |
| `This run was not warm` | not with `--no-warm-up` | leave that option out |
| `Ray Reconstruction was asked for, but not at work in` | no | the memory of the card is short. Lower the size or the profile |
| `most frames are at the limit of frame_rate` | yes | a gain cannot be seen in that part. Take a higher `--resolution` for all variants |
| `pictures were shown to each frame` | no | the card may need `--mfg-unlocker` |
| `Pictures were written during this run` | no | leave `--record` and `--burst` out |
| `a visible hitch` | yes | one frame took more than 200 ms. Run it again to see whether it stays |

### Comparing

| Message or sign | What to do |
|---|---|
| `One run of a build says nothing about chance` | run each at least twice |
| `is not valid, its numbers do not count` | leave it out, or repeat it |
| `There is no run` | the name is wrong, or its folder in `play` was deleted |
| `no valid runs of both, nothing to compare` | the reasons stand above it |
| `These runs have no part in common` | they played different scenes |
| `The runs had a different` ... | a `NOTE`: they differ in more than the build. Is that what you want to compare? |
| `were not played with one and the same tequila.exe` | a `NOTE`: runs of two builds stand on one side |
| `has pictures of ... already` | `motion.py`: take another name, or `--again` |
| `the stop is not in it` | `motion.py`: the frames around the stop are missing. Play it again |

## Known problems

Seen on one PC (RTX 4070 Ti, i9-13900K, Windows 11, `main` at `156812b6`, 2027-01-01) in 59 runs, if nothing else is said.

**Medium and Long stopped after their first part on this PC. Solved.** The game did not make the car of the player after the traffic of their `city-walk`:

| `city-walk` of | Vehicles | RTX 4070 Ti, i9-13900K | RTX 2080, Ryzen 7 9800X3D |
|---|---|---|---|
| Short | 97 | came in 50 of 50 tries | always came |
| Medium | 104 | 0 of 2 | 2 of 2 |
| Long | 119 | 0 of 7 | 4 of 4 |

(Before the correction.) The cause: besides its list of all vehicles (700 places) the game has one for cars with 150, and makes a car only while 11 of them are free, its own and ten it keeps. The recorded vehicles of a part stay, out of sight, to be used again in the next one. Here those 119 and the game's own 21 or so around `sunset-drive` had taken 140. With 139 the car comes at once, with 140 it waits for good. How many of its own the game has there differs from place to place.

Now the scene reads how full the list is. If a car has to wait for a place, recorded vehicles go that the part does not need, until it has one and eight more are free, because the game's own cars want places in the same moment. `outer.log` says so: `140 of the title's 150 places for cars are taken`. In Short none has to go, and its results stay comparable: 56.0 and 56.3 fps with this, 56.0 and 56.6 without. `LARP_SCENE_ROOM=0` switches it off, to compare.

With it, Medium and Long played to the end here each time, at least three times each, with all vehicles there as each part begins. Profile Series S, 2560x1440, DLSS Balanced, driver 621.47, the newest run of each:

| Scene | Vehicles taken away | The car is there after | fps | 1 % low | Graphics card busy | Graphics memory of the game | Processor, the game | Memory of the game |
|---|---|---|---|---|---|---|---|---|
| Medium | 9 | 0.6 s | 60.7 | 47.4 | 91 % | 6.0 GB | 36 % | 15.4 GB |
| Long | 27 | 1.2 s | 62.0 | 51.1 | 93 % | 6.2 GB | 35 % | 15.4 GB |

If the list cannot be read, one vehicle after the other makes way, and the car is made again each time, up to 40 times in all.

**A traffic of more than about 130 vehicles is not complete.** There is no place for more, and `outer.log` names each that is missing (`no place for vehicle`). Of 159 vehicles 133 came. Keep scenes of your own below that.

**The game crashes now and then**, in 6 of the 59 runs, never with a problem of the driver. The run is repeated by itself. The place is in `outer.log`:

| Place | Times | What is known |
|---|---|---|
| `tequila.exe+0x510c644` | 4 | just after the traffic of `sunset-drive` appears. The fix of [pull request 552](https://github.com/recompdev/tequila/pull/552) is in these scenes now |
| `tequila.exe+0x26ea7a` | 1 | the place `engine/wheelguard.rs` is for, with the guard on |
| `tequila.exe+0x13b42cf` | 1 | nothing yet |

**Some vehicles do not appear.** Now and then the game did not make a few of them, and waiting for them took up to some minutes, which are not measured. A full list of cars was one reason, see above, and no longer is. The result says how many are missing.

**Not every version can be measured.** The scenes fit into v1.1.0-rc1, v1.1.0, v2.0.0 and what is based on them, and into v1.2.0-rc2, but not into v1.0.0, v1.0.1-rc2 and 2.0.0-rc1.

## Scenario matrix

What was tried, and how. *Real*: in the game. *Simulated*: the real scripts with a stand-in for the game. Please add your PC if you have played one that is missing.

### Hardware

| | Runs | Generated frames | `motion.py` |
|---|---|---|---|
| RTX 4070 Ti, i9-13900K, 3440x1440 | real: Short, Medium and Long | real: 2x to 4x | real |
| RTX 2080, Ryzen 7 9800X3D, 2560x1440 | real: Short, Medium and Long played to the end. No fps measured with the scripts as they are now | real: 2x, also with the MFG Unlocker | not tried |
| RTX 3080 | simulated | simulated: FSR, 2x | not tried |
| RTX 50 | not tried | only which generator it gets | not tried |
| GTX, and cards without `nvidia-smi` (AMD, Intel) | simulated | not tried | not tried |
| a laptop with two cards, or on its battery | simulated | not tried | not tried |

### Situations

| Situation | Real | Simulated |
|---|---|---|
| DLSS, FSR, XeSS | yes | yes |
| the four console profiles | yes | yes |
| a screen of another shape than 16:9 | yes | yes |
| first run of a build, with converting shaders | yes | yes |
| a crash, and the repetition | yes | yes |
| a hang, a black screen, a driver problem | no | yes |
| `main` against a pull request, from the build to the verdict | yes | yes |
| Ctrl+C, a closed window, an error in the script | no | yes |
| `--record`, `--screen` | no | only that they are refused without ffmpeg |
| a scene of your own, from a recording | no | yes |
| a new way with `--start` and `--points` | no | only up to the start of the game |
| Medium and Long | on an RTX 2080 and, with the correction in [Known problems](#known-problems), on an RTX 4070 Ti | yes |

### Scenarios by area

The simulated scenarios, 236 in all, every one passed on 2027-01-02. The list with each of them is in [the pull request they were made for](https://github.com/napfkuchen1/tequila/pull/1).

| Area | Scenarios | Among them |
|---|---|---|
| names and options | 45 | mistyped options, values that are missing, paths with backslashes, names Windows does not allow |
| limits and generated frames | 32 | limiters as a setting, as a variable, and seen only in the log afterwards; each kind of card with what it can generate |
| the PC | 34 | paths with spaces and accents, two and three cards, a full disk, other programs, the clock set back in the middle |
| versions and pull requests | 34 | conflicts, old commits, a stack of two, one that does not build, one that crashes, no network |
| the game | 27 | crashes, hangs, lost scenes, missing vehicles, Ctrl+C |
| profiles and upscalers | 25 | the four profiles, also on cards that cannot do all of them, sizes, presets, Ray Reconstruction put aside |
| comparing | 17 | equal versions, small gains, runs that do not belong together |
| the warm-up | 12 | new build, new profile, a crash in it, shaders that are always late |
| scenes and the picture in motion | 7 | names that are taken, no pictures, mistyped options |

---

# Part D: changing it

## How it works

```text
Start-Benchmark.cmd ──> run.py ──────> play.py ──────> tequila.exe  (scene.txt, copied save)
                          ^   │           │                │
versions.py ──> series.py ┘   │           └─ samples       └─ outer.log, pictures
   │   builds with            │              gpu.csv, hw.csv, others.csv
   │   build-clean.sh         └─ result: run\NAME.log, result.json
   │                                │
   └─ git: merges, no checkout      └──> compare.py

motion.py ──> play.py                 scenes.py, parts.py ──> scene.txt
```

| File | Does |
|---|---|
| `tools.py` | finds programs and folders, checks options, knows limits, profiles and cards. Everything that two scripts need |
| `run.py` | checks, warm-up, repetition, verdict, the text of the result |
| `play.py` | one start of the game: folder, settings, variables, samples, and when to end it |
| `series.py`, `versions.py` | the order of runs; what has to be built |
| `compare.py` | the statistics |
| `report.py`, `system.py` | a comparison with the use of the hardware, and the PC, as text for a pull request |
| `motion.py` | pictures of a moving camera |
| `hw.py`, `ab.py` | samples of processor, memory, other programs and Afterburner |
| `scenes.py`, `parts.py`, `make_ride.py` | make scenes from recipes and recordings |
| `sheet.py` | a page of pictures, each with an enlarged piece |
| `build-clean.sh` | one build from a fresh copy |

The game's side is in `native\crates\tequila-pc\src\scene`.

### One run, step by step

1. `run.py` checks the name, options, scene, files of the scene, limits, save and free space. What is wrong is said **before** a folder is made or a program started.
2. It decides whether a warm-up is needed: the file `warm-<scene>` in `cache-<build>` says that this build has played the scene.
3. `play.py` makes `play\<name>`, copies the save, writes `settings.ini`, removes your variables and sets its own.
4. It ties the game to itself with a job of Windows, so that the game ends with the script, however that ends.
5. The game plays `scene.txt` and writes `scene: score ...` for each part. `play.py` reads the log as it grows, and ends the game after 40 s of silence, three black looks or a problem of the driver.
6. `run.py` repeats a crash, a hang, a lost scene or a run that was not warm.
7. It reads the log and the samples of the measured seconds, judges them, and writes the result.

## Change it

Change the script, this document and a test together. `test_bench.py` fails if an option or a variable is missing here.

| To add | Do |
|---|---|
| an option of `run.py` | take it out of the command line in `main()` with `option()`; whatever `run.py` does not know goes on to `play.py`. Add it to the text at the top of the file and to [run.py](#runpy) above |
| a setting or variable that holds frames back | `FREE_INI` or `FREE_SET` in `tools.py`, with the value that lets them go. Every run then has it, and any other value is refused |
| a tool that adds generated frames | `MAKERS` in `tools.py`. If it can be seen in the game's log, `UNLOCKED` as well |
| a variable the benchmark needs itself | `KEPT` in `tools.py`, with what to use instead |
| a limit outside Tequila | `outside()` in `tools.py`. Only read it, never change it |
| a console profile | `PROFILES` and `profile()` in `tools.py`. The settings are read from `launcher\src-tauri\src\settings.rs`, so that both always agree |
| a warning | `summary()` in `run.py`: `warn` if the run may still be compared, `never` if not |
| a reason for `NOT VALID` | `held_back()` for limits, `invalid()` for the rest |
| a line of a report | `MEASURES` in `report.py`, with what is better and how much runs of one build differ. `DECIDE` if it may be the one that decides |
| a scene | [Scenes](#scenes). Short, Medium and Long stay as they are, or every older result loses its meaning |

To try a change without the game, run the [tests](#tests) and call the script with a build that does not exist, or `versions.py` with `--plan`.

## Rules to keep

1. **Nothing of the player's is changed.** Their Tequila, save, `settings.ini`, launcher settings and control panel are only read. The game runs on copies.
2. **Nothing of the game goes into the repository**: no pictures, no saves, no recordings with its data. The data folder is outside the source for that reason.
3. **Say it before, not after.** A mistake that can be seen in the command is an error before minutes are spent.
4. **No number without its doubt.** If something may have changed it, the result says so. If it did, the run does not count.
5. **Nothing stays open.** Whatever a script starts ends with it, also after Ctrl+C.
6. **Foreign code only after it was read.** A pull request is never built without `--reviewed`.
7. **The same input, the same scene.** No random numbers without a seed.
8. **Do not claim what was not seen.** Keep the [matrix](#scenario-matrix) honest.

## Tests

```powershell
cd benchmark\bench
python -m unittest
```

Takes seconds, and needs neither the game nor a graphics card. It checks names, options, limits, profiles, cards, the reading of logs, the statistics, the scenes, and that this document has every option and variable.

`report.py` and `system.py` were tried with the saved runs of an RTX 4070 Ti. AMD, Intel and PCs without `nvidia-smi` are simulated only.

For changes of the game's side, in `native`:

```powershell
cargo test --locked -p tequila-pc --lib -- scene trainer curtain
```

Only the real game shows whether shaders are warm, whether the window is in front, whether cars appear, and how much two runs differ. So after a change of `play.py`, `run.py` or a scene, play at least `python run.py` twice and compare the two.

## Questions and words

**Why does my game run slower than the benchmark?**
Your own limits and settings. The result names them under `Your own settings.ini has`, and the profile your game is nearest to.

**Why Series S, if I play with another profile?**
It is the lightest, so that every PC can play it and results compare. For your own case add `--profile`.

**Why is the fps not at 240, if there is no limit?**
Because your PC does not reach it. If it does, there is a warning.

**May I use the PC meanwhile?**
No. Another window in front, a video or a download changes the result. For a long series, start it and leave.

**Two runs differ by 3 %. Is something wrong?**
Not in a single part. In `OVERALL`, 1 to 2 % is usual. Look at `Other programs` and the temperature of the card, and run it again.

**Can I compare my result with that of a friend?**
As PCs, yes: same build, scene, profile, size and display. As a statement about a build, no.

**Does it work with the Classic engine?**
No. The scenes are steps of the native one.

**Does it send anything?**
The scripts use the network only for `git fetch` in `versions.py`, and a build downloads what Cargo and the submodules need.

| Word | Meaning |
|---|---|
| base | the first variant, which the others are compared with |
| build | a folder with a `tequila.exe` that was made by `versions.py` |
| part | a measured stretch of a scene |
| profile | the settings of a console, as the launcher has them |
| rendered, shown | frames the game made itself; with the generated ones |
| run | one play of a scene, with its result |
| variant | a name and its options in `series.py` or `motion.py` |
| warm | all shaders of the scene are there |
