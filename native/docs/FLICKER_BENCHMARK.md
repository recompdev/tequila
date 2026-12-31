# The flicker and lighting benchmark

A short gameplay run for reproducing and comparing reports of flickering and lighting: the same place, time, weather,
camera and settings every time, pictures of a world standing still, and a moving part with its frame times. It is a
scene (`docs/scenes/flicker-test.txt`) run by the scene runner; `LARP_BENCHMARK`, the settings advisor's
benchmark, is something else and must not be set.

## Run it

It needs the exact build 1.0.2.1 of the game. Run it on a **copy** of the data folder: the scene moves the player and
the game may autosave meanwhile. The scene chooses no save; the game loads what it always does. In the copy, start from
the autosave (slot `SARC0015` in Tequila) rather than a manual save: `SARC0000` is the first manual slot, and a
benchmark that leans on it depends on what the player last saved there.

```powershell
$env:LARP_DATA_DIR = 'D:\bench\data'      # a copy of your data folder
$env:LARP_SCENE = 'D:\bench\flicker-test.txt'
$env:LARP_SCENE_SHOTS = 'D:\bench\run-a'  # a new folder for every run
$env:LARP_SCENE_END = 'quit'
# then start the game as usual
```

Touching a pad, key or mouse gives you the controls (see `test-spot.txt`); the stop's `player_took_over` then says so,
and the run is not one to compare.

## What comes out

In the shots folder:

- `north-a.png` to `north-c.png` and `south-a.png` to `south-c.png`: three pictures of each stop, about a second apart
  (plus the time a PNG takes to be written), with time stopped. Differences between them are what flickers.
- `sheets/`: the renderer's contact sheets for each shot, for finding the pass that goes wrong.
- `summary.json`.

`summary.json` has `outcome` (`completed`, `failed`, or `incomplete`), one entry per stop (`passed`, `failed` with
`error`, `running`, or `not_run`) with its clock, weather, wanted level, shots and measures (`frames`, `fps`, `p99_ms`,
`worst_ms`, `unfocused`), the lines of `settings.ini`, and the scene's text. **Only `completed` is a good run.** The
file is written anew at every stop, so a run that crashed or stopped answering stays `incomplete`. Settings given by
`LARP_*` variables are not in it; write them down with the report.

- A `measure` during which the window showed no frame fails its stop (`no present progress`).
- A failed stop is recorded and the next `go` runs. A failure before the first `go` ends the run.
- A `go` that does not arrive, a picture not written in 30 s, a save that holds up `freeze` for 60 s and a player gone
  for 120 s are failures; none waits for ever. A measure ends by the clock whether or not the window is in front;
  `unfocused` tells when it was not (`LARP_UNFOCUSED_FPS` would then cap the rate).
- If the game itself stops running its scripts, nothing in it can end the run; the summary stays `incomplete`.

## Compare two runs

Run A, run A again (the control), then B (the other build or setting), each into its own folder, with the same scene:

```powershell
python -B scripts/visual_compare.py --reference D:\bench\run-a --control D:\bench\run-a2 --candidate D:\bench\run-b --out D:\bench\report
```

This needs Python 3 with NumPy and Pillow. The names match, so every shot is compared with its own. `--sequence` also
compares how each picture differs from the one before it in name order; read its flags between shots of one stop only
(`north-a`, `-b`, `-c`), not across stops. The run writes no `run.json`, so `--require-metadata` does not apply.

## Put in the spot from a report

The log of a build with the view log says where a picture was taken from:

```
view: go repro -652.87 -182.82 2.39 - | camera -652.50 -186.00 4.10 -8.0 179.0 50.0 | clock 12:30 | weather 0x614a1f91
```

Copy one of the stops in `flicker-test.txt`, give it a new name, and replace its lines:

| in the `view:` line | in the stop |
| --- | --- |
| `go repro X Y Z -` | `go NAME X Y Z -` (each stop of a benchmark needs its own `NAME`) |
| `camera X Y Z PITCH HEADING FOV` | the same line |
| `clock HH:MM` | both `clock` lines |
| `weather 0x...` | `weather NAME`, see below |

For the turn, put the same camera numbers in `glide` and add 90 to the heading.

The build of this document reads a weather by its name only. **Do not paste a `0x...` weather here:** it would be taken
for a name and give another weather. Use the name (`am_sunny`, `am_rain`, ...). A build that has the view log reads the
hash, and there a whole `view:` line may also be pasted as it is; in a benchmark, rename its `repro`.

A report without a `view:` line: take the place from a run's `scene: the player ends at x=.. y=.. z=..` line, and the
camera by eye.

A night report changes only the `clock` lines, for instance `clock 22:00`. For a report that depends on settings, add
`set KEY VALUE` lines (as in `settings.ini`) after the stop's `weather`; the value stays for the rest of the run, so
every stop should say the ones it needs. The rate of a measure is only comparable between runs with the same
`frame_rate` and `frame_generation`.

## Steps of its own

| step | meaning |
| --- | --- |
| `benchmark NAME` | the first step: stops are summed up in `summary.json`, and a failed one does not end the run |
| `wanted 0..5` | the highest wanted level there may be (every scene begins with 0) |
| `invincible [on\|off]` | the player cannot be hurt; every `go` turns it on |
| `glide X Y Z PITCH HEADING [FOV]` | during the next `measure` the camera goes evenly from the last `camera` to here; degrees are not wrapped, so 0 to 360 is a full turn |

The measured turn is a camera turning on the spot with empty streets, not a drive: it repeats exactly, and it has no
route that someone would first have to drive and check. It does not show streaming at speed or flicker that needs
traffic.

## Where the design is from

Fixed time and weather, a run that says what was measured, one without frames counted as
failed, an unfinished one marked as such, and no stall on a window that lost the focus. See `ATTRIBUTION.md`.
