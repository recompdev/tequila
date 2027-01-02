#!/usr/bin/env python3
"""compare.py RUN.. [-- RUN..]: the frames a second of every part of a scene, one column per run.

RUN is the name of a run (a folder in play/) or a path to a log. Runs of the same build go together; after `--` those of
another build: then also how far build B is from build A, and whether that is more than runs of one build differ anyway."""
import json
import re
import sys
from pathlib import Path
import tools

SCORE = re.compile(r"scene: score ([\w.-]+): (\d+) frames in ([\d.]+) s, ([\d.]+) fps, 1% low ([\d.]+)")

# How many times its own uncertainty a difference has to be, so that chance makes it in one of 20 comparisons only; by the number of runs minus 2.
STUDENT = (0, 12.71, 4.30, 3.18, 2.78, 2.57, 2.45, 2.36, 2.31, 2.26, 2.23, 2.20, 2.18, 2.16, 2.14, 2.13, 2.12, 2.11, 2.10, 2.09, 2.09)
ROUNDED = 0.03  # the fps are written with one decimal: two equal numbers may be this far apart


def find(path):
    """The log of a run by its name, by its result file in benchmark/run, or the path as it is"""
    if Path(path).is_file() and Path(path).resolve().parent == tools.ROOT / "run":
        path = Path(path).stem
    elif Path(path).is_file():
        return Path(path)
    log = tools.DATA / "play" / path / "outer.log"
    return log if log.is_file() else sys.exit(f"There is no run {path} ({tools.short(log)} is missing)")


def limiter(config, log=""):
    """What held the frames back in a run, by its config.json and its log. Runs from before frame limits were off do not have `free`."""
    library = " with the MFG Unlocker" if config.get("mfg_unlocker") or tools.UNLOCKED.search(log) else ""
    if config.get("free"): return "none" + library
    made = [x.split("=")[1] for x in config.get("ini", []) if x.startswith("frame_generation=") and not x.endswith("=off")]
    return ("frame generation " + made[-1] if made else "frame limit or Reflex") + library


def about(path):
    """What a run was played with, as far as it has to be the same in all of them, and what was wrong with it"""
    log = find(path)
    def file(name):
        try:
            return json.loads((log.parent / name).read_text(encoding="utf-8"))
        except (OSError, ValueError):
            return {}
    config, result = file("config.json"), file("result.json")
    if (log.parent / "invalid").exists() or result.get("valid") is False:
        sys.exit(f"{path} is not valid, its numbers do not count: {result.get('why', 'the game hung or crashed')}")
    text = log.read_text(encoding="utf-8", errors="replace")
    driver = re.search(r"(?m)^native +(.+?), driver ([0-9.]+)", text)
    scene = Path(config["scene"]) if config.get("scene") else None
    options = sorted({kv for what in ("ini", "set") for kv in config.get(what, []) if not kv.startswith("LARP_CACHE_DIR=")})
    return {"exe": config.get("exe"), "options": options, "display": config.get("overlay"), "scene": scene and (scene.parent.name or scene.name), "driver": driver and tools.driver_number(*driver.groups()), "upscaler": tools.upscaler(text)["line"], "profile": config.get("profile", "series-s") if config else None, "limiter": limiter(config, text), "warnings": [] if result.get("compare", True) else result.get("warnings", [])}


def read(path):
    """part -> (fps, 1 % low), and `overall`: all frames by all seconds, the 1 % low averaged by time"""
    path = find(path)
    out, frames, seconds, low = {}, 0, 0, 0
    with open(path, encoding="utf-8", errors="replace") as log:
        for line in log:
            m = SCORE.search(re.sub(r"\x1b\[[0-9;]*m", "", line))
            if m and m[1] != "all":
                out[m[1]] = (float(m[4]), float(m[5]))
                frames += int(m[2]); seconds += float(m[3]); low += float(m[5]) * float(m[3])
    if not out:
        sys.exit(f"{path}: no score in it, did the scene run to its end?")
    out["overall"] = (frames / seconds, low / seconds)
    return out


def mean(values):
    return sum(values) / len(values)


def margin(a, b):
    """By how much the means of two groups of runs may differ by chance"""
    of = sum((v - mean(g)) ** 2 for g in (a, b) for v in g)
    left = len(a) + len(b) - 2
    spread = max((of / left) ** 0.5, ROUNDED)
    return (STUDENT[left] if left < len(STUDENT) else 2.0) * spread * (1 / len(a) + 1 / len(b)) ** 0.5


def differ(values):
    return 100 * (max(values) - min(values)) / mean(values)


def main():
    args = sys.argv[1:]
    if not args or args[0] in ("-h", "--help"):
        sys.exit(__doc__)
    at = args.index("--") if "--" in args else len(args)
    groups = [args[:at], args[at + 1 :]] if "--" in args else [args]
    if not all(groups):
        sys.exit("Runs are missing beside the `--`: compare.py A-1 A-2 -- B-1 B-2")
    if twice := sorted({p for p in sum(groups, []) if sum(groups, []).count(p) > 1}):
        sys.exit(f"The same run twice: {', '.join(twice)}")
    facts = {p: about(p) for p in sum(groups, [])}
    builds = [[read(p) for p in part] for part in groups]
    runs = [run for build in builds for run in build]
    notes = []
    for what in ("profile", "upscaler", "display", "scene", "driver", "limiter"):
        if len(has := sorted({str(f[what]) for f in facts.values() if f.get(what)})) > 1:
            notes.append(f"The runs had a different {what} ({', '.join(has)}): a difference may come from that alone.")
    for letter, part in zip("AB", groups):
        if len({facts[p]["exe"] for p in part if facts[p].get("exe")}) > 1:
            notes.append(f"The runs of {letter} were not played with one and the same tequila.exe: the folder of the build got a new one in between, or these are different builds. Their mean says nothing about either.")
        if odd := sorted({o for p in part for o in facts[p].get("options", ()) if any(o not in facts[q].get("options", ()) for q in part)}):
            notes.append(f"The runs of {letter} had different options ({', '.join(odd[:6])}{' ...' if len(odd) > 6 else ''}): a difference may come from that alone.")
    notes += [f"{p} should not be compared: {w}" for p, f in facts.items() for w in f.get("warnings", [])[:1]]
    names = [n for n in runs[0] if all(n in run for run in runs)]
    if any(set(run) != set(runs[0]) for run in runs):
        names.remove("overall")
        notes.append("The runs measured different parts: only those they share are shown, and nothing is said about the whole.")
        if not names:
            sys.exit("These runs have no part in common")
    for note in notes:
        print(f"NOTE: {note}")
    wide = max(map(len, names)) + 2
    for i, title in enumerate(("FPS", "1 % LOW")):
        head = " |".join(f"{f'build {letter}':>{8 * len(build)}}" for letter, build in zip("AB", builds)) if len(builds) == 2 else ""
        print(f"\n{title:{wide}}{head}")
        for name in names:
            of = [[run[name][i] for run in build] for build in builds]
            line = f"{name:{wide}}" + " |".join("".join(f"{v:8.1f}" for v in values) for values in of)
            spread = max(differ(values) for values in of)
            if len(of) == 2:
                by = 100 * (mean(of[1]) / mean(of[0]) - 1)
                line += f"   B is {by:+5.1f} %"
                if min(map(len, of)) > 1:
                    line += f" +/-{100 * margin(*of) / mean(of[0]):.1f}   {'a real difference' if abs(mean(of[1]) - mean(of[0])) > margin(*of) else 'no clear difference'} (runs of one build differ by {spread:.1f} %)"
            elif len(runs) > 1:
                line += f"   the runs differ by {spread:.1f} %"
            print(line)
    if len(builds) == 2:
        if min(map(len, builds)) < 2:
            print("\nOne run of a build says nothing about chance: two of each at least, four for differences below 2 %.")
        else:
            print("\n+/- is what chance alone may make. `no clear difference` does not mean equal: more runs make +/- smaller. In one line of 20 chance looks like a difference, so `overall` counts more than a single part.")


if __name__ == "__main__":
    main()
