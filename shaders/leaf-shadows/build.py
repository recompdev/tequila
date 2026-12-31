#!/usr/bin/env python3
"""Builds the sun shadow programs of LARP_PRO_LEAF_SHADOWS=1 (README.md).

The programs of `shaders/replace` and `shaders/native-replace` stay as they are. Each patch here is laid over a copy of one of them, which is compiled with
`sun_leaf_alpha.hlsli` of this folder in the place of theirs, with the options the usual one is built with.

  build.py            writes classic/*.dxil and native/*.dxil
  build.py --check    compiles all of them and compares; also that no source has changed under its patch
DXC names the compiler, as for the other builds.
"""
import concurrent.futures, os, pathlib, re, subprocess, sys, tempfile

HERE = pathlib.Path(__file__).resolve().parent
SHADERS = HERE.parent
OPTIONS = ["-nologo", "-T", "cs_6_6", "-E", "main", "-HV", "2021", "-O3", "-Qstrip_reflect"]


def dxc():
    if os.environ.get("DXC"):
        return os.environ["DXC"]
    found = sorted(pathlib.Path(r"C:\Program Files (x86)\Windows Kits\10\bin").glob("*/x64/dxc.exe"))
    return str(found[-1]) if found else "dxc"


def lines(path):
    return path.read_text(encoding="utf-8").splitlines()


def patched(source, patch):
    """The source with the patch in it. Every line it takes out or stands beside has to be there, at that very place."""
    old, new, at, hunk = lines(source), [], 0, None
    for line in lines(patch):
        if line.startswith(("--- ", "+++ ")) and hunk is None:
            continue
        if m := re.match(r"@@ -(\d+)(?:,(\d+))? \+", line):
            begins = int(m[1]) - (m[2] != "0")
            new += old[at:begins]
            at, hunk = begins, m
        elif line.startswith("+"):
            new.append(line[1:])
        elif line.startswith((" ", "-")):
            if at >= len(old) or old[at] != line[1:]:
                raise SystemExit(f"{source.name}:{at + 1} is not what {patch.relative_to(HERE)} was made for")
            if line[0] == " ":
                new.append(old[at])
            at += 1
        else:
            raise SystemExit(f"{patch}: {line!r}")
    return new + old[at:]


def jobs():
    """(output, folder of the source, patch, for the native version)"""
    both = {folder: {p.stem: p for p in sorted((HERE / "patches" / folder).glob("*.patch"))} for folder in ("replace", "native-replace")}
    for name, patch in both["replace"].items():
        yield HERE / "classic" / f"{name}.compute.dxil", SHADERS / "replace", patch, False
    # (As `crates/larp-pack/build.rs`: a source of native-replace stands for the one of the same name.)
    for name, patch in (both["replace"] | both["native-replace"]).items():
        folder = SHADERS / patch.parent.name
        if folder.name == "replace" and (SHADERS / "native-replace" / f"{name}.compute.hlsl").is_file():
            raise SystemExit(f"{name}: native-replace has a source and no patch for it")
        yield HERE / "native" / f"{name}.compute.dxil", folder, patch, True


def compiled(job, compiler, scratch):
    to, folder, patch, native = job
    text = patched(folder / f"{patch.stem}.compute.hlsl", patch)
    include = [HERE, SHADERS / "native-replace", SHADERS / "replace"] if native else [HERE, SHADERS / "replace"]
    options = OPTIONS
    if native:
        # (What counts rays for the classic version's log: `crates/larp-pack/build.rs` leaves it out as well.)
        text = [l for l in text if not (l.lstrip().startswith("rt_counts.") or "rt_counts : register(u252" in l)]
        options = OPTIONS + ["-D", "LARP_SUN_BLOCK=1"]
    source = scratch / f"{to.parent.name}-{patch.stem}.hlsl"
    source.write_text("\n".join(text) + "\n", encoding="utf-8", newline="\n")
    out = source.with_suffix(".dxil")
    run = subprocess.run([compiler, *options, *(x for i in include for x in ("-I", str(i))), str(source), "-Fo", str(out)], capture_output=True, text=True)
    if run.returncode:
        raise SystemExit(f"{to.parent.name}/{to.name}:\n{run.stderr}")
    return to, out.read_bytes()


def main():
    check = sys.argv[1:] == ["--check"]
    if sys.argv[1:] and not check:
        raise SystemExit(__doc__)
    wrong = []
    with tempfile.TemporaryDirectory() as scratch, concurrent.futures.ThreadPoolExecutor(6) as pool:
        all_jobs = list(jobs())
        for to, code in pool.map(lambda j: compiled(j, dxc(), pathlib.Path(scratch)), all_jobs):
            if check:
                if not to.is_file() or to.read_bytes() != code:
                    wrong.append(f"{to.parent.name}/{to.name}")
            else:
                to.parent.mkdir(exist_ok=True)
                to.write_bytes(code)
    there = {p for folder in ("classic", "native") for p in (HERE / folder).glob("*")}
    wrong += [f"{p.parent.name}/{p.name}: no source" for p in sorted(there - {j[0] for j in all_jobs})]
    if wrong:
        raise SystemExit("not as built:\n" + "\n".join(wrong))
    print(f"{len(all_jobs)} programs {'are as built' if check else 'written'}")


if __name__ == "__main__":
    main()
