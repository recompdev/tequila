"""Rebuild the programs of src/render/renewed/normals.rs from Tequila's unchanged shared shaders, and the one that writes what they read.

`build_normals.py --147 <file>` makes only the second one of 6d7fe7745ab9c6d8, from that shader as #147 has it. Once #147 is in, run this without
anything: the first one then has the change, and the second with its `normals_from_147.txt` is of no more use.
"""
import os
import re
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
SHADERS = HERE.parents[4] / "shaders"
# Hash, and how many triangles each looks up.
PROGRAMS = {"08e50a381bf0a55d": 2, "0fa0a1fcb90a8d21": 2, "381ef16494cc782d": 4,
            "41d9434155880e8a": 2, "6d7fe7745ab9c6d8": 4, "8e5d070d8d4793ea": 4}
DXC = os.environ.get("DXC", "dxc")
STRIP = ["-HV", "2021", "-O3", "-Qstrip_reflect", "-Qstrip_debug"]


def source(name, at=None):
    """As crates/larp-pack/build.rs takes them: native-replace first, without what counts for the classic version's log."""
    at = at or next(p for d in ("native-replace", "replace") if (p := SHADERS / d / (name + ".compute.hlsl")).is_file())
    lines = at.read_text(encoding="utf-8").splitlines()
    return "\n".join(l for l in lines if not l.lstrip().startswith("rt_counts.") and "rt_counts : register(u252" not in l) + "\n"


def changed(name, at=None):
    text = source(name, at)

    def once(pattern, by, count):
        nonlocal text
        text, n = re.subn(pattern, by, text, flags=re.S)
        if n != count:
            raise RuntimeError(f"{name}: {pattern} stands there {n} times, not {count}: review the shared shader")

    sites = PROGRAMS[name]
    once(r"\nuint rt_triangle\(uint copy, uint geometry, uint primitive\)\n\{.*?\n\}\n", '\n#include "kept_normals.hlsli"\n', 1)
    text = text.replace("rt_triangle(", "kept_triangle(")
    # A whole corner at once.
    text = re.sub(r"asfloat\(rt_pool\.Load3\((rq\d+_tri)(?: \+ (\d+)u)?\)\)", lambda m: f"kept_corner({m[1]}, {int(m[2] or 0) // 12}u)", text)

    # Or one number of it.
    def number(m):
        at = int(m[2]) + int(m[3] or 0)
        return f"asuint(kept_corner({m[1]}, {at // 12}u).{'xyz'[at % 12 // 4]})"
    text = re.sub(r"rt_pool\.Load\((rq\d+_tri) \+ (\d+)u(?: \+ (\d+)u)?\)", number, text)
    if re.search(r"rt_pool\.", text) or len(set(re.findall(r"kept_corner\((rq\d+_tri), [012]u\)", text))) != sites:
        raise RuntimeError(f"{name}: a read of the pool was not understood")
    return text


def compile(name, tmp, at=None, to="normals"):
    shader = Path(tmp) / (name + ".hlsl")
    shader.write_text(changed(name, at), encoding="utf-8")
    made = shader.with_suffix(".dxil")
    subprocess.run([DXC, "-nologo", "-T", "cs_6_6", "-E", "main", *STRIP, "-D", "LARP_SUN_BLOCK=1", "-I", HERE,
                    "-I", SHADERS / "native-replace", "-I", SHADERS / "replace", "-Fo", made, shader], check=True)
    (HERE / f"{name}_{to}.dxil").write_bytes(made.read_bytes())


def listed():
    """Everything they are made from, for build_normals.rs of the crate: where one of it changes, they are not used until this has run again."""
    crate, found = HERE.parents[1], [HERE.parent / "rays_normals.hlsl", HERE.parent / "rays.hlsl", HERE / "kept_normals.hlsli"]
    found += [next(p for d in ("native-replace", "replace") if (p := SHADERS / d / (name + ".compute.hlsl")).is_file()) for name in PROGRAMS]
    for path in found:
        for name in re.findall(r'^\s*#include\s+"([^"]+)"', path.read_text(encoding="utf-8"), re.M):
            new = next(p for d in (path.parent, SHADERS / "native-replace", SHADERS / "replace") if (p := d / name).is_file())
            if new not in found:
                found.append(new)
    lines = [f"{fnv(path)} {Path(os.path.relpath(path, crate)).as_posix()}\n" for path in found]
    (HERE / "normals_from.txt").write_text("".join(lines), encoding="utf-8", newline="\n")


def fnv(path):
    h = 0xcbf29ce484222325
    for b in path.read_bytes().replace(b"\r", b""):
        h = (h ^ b) * 0x100000001b3 & 0xffffffffffffffff
    return f"{h:016x}"


def with_147(at):
    name = "6d7fe7745ab9c6d8"
    with tempfile.TemporaryDirectory() as tmp:
        compile(name, tmp, at, "normals_147")
    (HERE / "normals_from_147.txt").write_text(f"{fnv(at)} ../../../shaders/replace/{name}.compute.hlsl\n", encoding="utf-8", newline="\n")


def main():
    if sys.argv[1:2] == ["--147"]:
        return with_147(Path(sys.argv[2]))
    subprocess.run([DXC, "-nologo", "-T", "cs_6_6", "-E", "normals", *STRIP, "-Fo", HERE.parent / "rays_normals.dxil",
                    HERE.parent / "rays_normals.hlsl"], check=True)
    with tempfile.TemporaryDirectory() as tmp, ThreadPoolExecutor(3) as pool:
        list(pool.map(lambda name: compile(name, tmp), PROGRAMS))
    listed()


if __name__ == "__main__":
    main()
