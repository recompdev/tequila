# Tequila Benchmark

A repeatable benchmark for the native version of Tequila. Every run plays the same scenes with the same traffic, weather and time of day, so two builds, settings or PCs can be compared.

This is the quick start. **Everything else is in the [complete guide](../docs/benchmark.md):** [use cases](../docs/benchmark.md#use-cases), [all options](../docs/benchmark.md#options), [what is switched off and why](../docs/benchmark.md#what-is-switched-off-and-why), [troubleshooting](../docs/benchmark.md#troubleshooting), [known problems](../docs/benchmark.md#known-problems) and [how to change it](../docs/benchmark.md#part-d-changing-it).

## What you need

- Windows 10 or 11, 64 bit, and the game, title build 1.0.2.1
- an ordinary Tequila, installed or unpacked, and a save after the prologue. Both are only read
- [Python](https://python.org) 3.10 or newer, with Pillow: `python -m pip install pillow`
- to build: this source as a git clone, [Git for Windows](https://git-scm.com), [Rust](https://rustup.rs), and Visual Studio Build Tools with "Desktop development with C++" and the Windows SDK
- about 16 GB of free space for a first build and its first run

In the folder `bench`, `python tools.py` shows what was found. What is missing can be named in `benchmark.ini` in this folder, one `key = value` a line ([all keys](../docs/benchmark.md#benchmarkini)).

## Build

Once, in the folder `bench`:

    python versions.py HEAD --build-only

It takes about 5 to 10 minutes. Releases up to v2.0.0 do not have the scenes, so a build of your own is needed.

## Run it

Close Tequila, then double-click `Start-Benchmark.cmd` and choose a scene. Or in the folder `bench`:

    python run.py my-run

Do not touch the PC until the result appears. Ctrl+C breaks a run off.

| Scene | Measured | Takes about | Content |
|---|---|---|---|
| `short` | 1 min | 2 min | on foot at night past a police scene and the bars, then a highway drive at sunset |
| `medium` | 3 min | 6 min | Short, and heavy rain, fog, a camera flight and explosions |
| `long` | 7 min | 11 min | Medium, and a sandstorm and changing weather in city and country |

You can make [scenes of your own](../docs/benchmark.md#scenes), also from a recorded way in other weather.

The first time a build plays a scene it plays it twice: a warm-up that does not count, then the run that does. The very first one of a build takes some minutes longer, with v2.0.0 about a quarter of an hour, because the game converts its shaders and makes its pipelines.

Nothing holds the frames back: V-Sync, frame limits, Reflex and frame generation are off in every run, whatever you use for your own game. Generated frames have [a test of their own](../docs/benchmark.md#frame-generation).

## Read the result

It appears on the screen and is saved to `run\<name>.log`.

- **FPS**: frames the game renders each second.
- **1% LOW**: fps during the slowest 1 % of frames. The closer to FPS, the smoother.
- **CARD BUSY**: near 100 % the graphics card sets the pace, well below the processor does.
- **Game alone** and **Whole PC**: what the game itself used, and what everything that ran used together. Compare the first.
- **RESULT**: `VALID`, `VALID, WITH WARNINGS` (read them) or `NOT VALID` (the reason stands behind it).

[Every line explained](../docs/benchmark.md#read-the-result)

## Compare

In the folder `bench`:

    python series.py "base:" "quality: --ini upscaler_mode=quality"
    python versions.py main my-branch
    python versions.py pr:450

The first compares settings, the second a branch with `main`, the third a pull request with `main`. A pull request is foreign code that runs on your PC: it is built only after you have read it and named exactly that commit with `--reviewed`.

Each variant is played twice, in turn. Behind a difference stands what chance alone may make (`+/-`); only what is larger is called `a real difference`. For differences below 2 %, add `--times 4`. [How to compare fairly](../docs/benchmark.md#compare-fairly)

## Files

Results are in `run`. Everything else (builds, pictures, shaders, the copy of your save) is in the data folder beside the clone, `tequila-benchmark` if the clone is called `tequila`. [All files](../docs/benchmark.md#files-and-exit-codes)

Git ignores `run` and `benchmark.ini`. They and the data folder hold paths, the names of your hardware and your save: leave them out when you pass the benchmark on.
