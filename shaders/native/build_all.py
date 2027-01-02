"""Check and reproduce the native renderer's DXIL from the HLSL in this repository.

  python shaders/native/build_all.py --check
      Every program of BUILTIN_NATIVE (render/pack.rs) and every .dxil under
      native/crates/tequila-pc/shaders needs a source, resolvable includes and a
      dxc command, and BUILD.md has to agree with them. No compiler is needed.
  python shaders/native/build_all.py --verify-compile NAME [NAME ...]
      Compile into a temporary directory and compare with the tracked program.
      NAME is a hash, a .dxil name without its extension, or "all". Tracked
      .dxil files are only read. --assembler PATH (native/tools/meshes/asm.cpp,
      built) also applies the documented step after dxc.
  python shaders/native/build_all.py --write-md
      Write BUILD.md again.

The command of a program in native_overrides is the "// Build: dxc" line of its
source. The commands of the other programs are in others() below.
"""

import argparse
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, field
import os
from pathlib import Path
import re
import shlex
import subprocess
import sys
import tempfile

sys.dont_write_bytecode = True

from build_ada_lighting import restore_mad
from build_gbuffer import place_texcoord9
from build_wave21 import surface_barycentrics


ROOT = Path(__file__).resolve().parents[2]
SOURCES = "shaders/native"
SHADERS = "native/crates/tequila-pc/shaders"
OVERRIDES = SHADERS + "/native_overrides"
PACK = "native/crates/tequila-pc/src/render/pack.rs"
BUILD_MD = ROOT / SOURCES / "BUILD.md"
BASE = "207a096c"
DXC = r"C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\dxc.exe"
STAGES = {"Compute": "compute", "Pixel": "pixel", "Quad": "quad-mask-pixel", "Mesh": "mesh"}
PROFILES = {"compute": "cs_6_6", "pixel": "ps_6_6", "quad-mask-pixel": "ps_6_6", "mesh": "ms_6_6"}

# Programs changed since BASE outside native_overrides and pt (all of those are new).
CHANGED = {"clean_pair", "estimate_gather", "estimate_gather_more", "estimate_keep", "estimate_place", "fog_even", "guides", "neural", "plain",
           "programs/0e90505eff274aa4", "programs/117143a278e9a631",
           "programs/34fb51b8a0312e82", "programs/34fb51b8a0312e82_leaves", "programs/34fb51b8a0312e82_short", "programs/34fb51b8a0312e82_straight", "programs/7c649c422f6208e4.pixel", "programs/rays_corners4", "raw_distance", "raw_energy", "raw_layers",
           "rays_corners_vector", "rays_instances_vector", "rays_normals", "rays_positions_vector", "rays_triangles_vector",
           "rr_objects_take", "rr_objects_ask", "rr_objects_pair", "rr_objects_reset", "rr_objects_keep",
           "screen_corner", "screen_laid_corner", "screen_pane", "screen_texel", "screen_ui_alpha", "screen_ui_pane",
           "programs/34fb51b8a0312e82_leaves", "programs/34fb51b8a0312e82_short"}
# Made by programs/build_normals.py, which changes their sources first.
NORMALS = {"08e50a381bf0a55d": "normals", "0fa0a1fcb90a8d21": "normals", "381ef16494cc782d": "normals", "41d9434155880e8a": "normals",
           "6d7fe7745ab9c6d8": "normals_147", "8e5d070d8d4793ea": "normals"}
CHANGED |= {f"programs/{key}_{to}" for key, to in NORMALS.items()} | {"programs/6d7fe7745ab9c6d8_normals"}

# Edits of the `dxc -dumpbin` listing before native/tools/meshes/asm.cpp assembles and signs it.
MAD = (restore_mad,)
POST = {
    "3e6992c064c72c10.mesh": MAD,
    "3ec62ecabb36f1d2.pixel": MAD,
    "3ec62ecabb36f1d2.quad-mask-pixel": MAD,
    "41b1fbed3ee9b8ff.mesh": MAD,
    "48e74d16cbfa45e3.quad-mask-pixel": MAD,
    "4ee6e34d8e008c63.mesh": MAD,
    "55157e536826fe12.mesh": MAD,
    "59b1ba494f18c894.pixel": (restore_mad, surface_barycentrics),
    "59b1ba494f18c894.quad-mask-pixel": (restore_mad, surface_barycentrics),
    "5b6eed17c131f881.compute": MAD,
    "6697dff15287e544.compute": MAD,
    "89a622617919c92a.mesh": MAD,
    "903776ba469c8bac.mesh": MAD,
    "910b4be059bfb28f.mesh": MAD,
    "93b71ecaee341239.mesh": MAD,
    "9b330a4c15bc3e97.mesh": MAD,
    "9b75e0fbdd13c3aa.pixel": MAD,
    "9b75e0fbdd13c3aa.quad-mask-pixel": MAD,
    "adc5c689b0552cc2.mesh": MAD,
    "b36c288fccc767b0.pixel": MAD,
    "b36c288fccc767b0.quad-mask-pixel": MAD,
    "b37565055f2f7d3b.pixel": MAD,
    "b37565055f2f7d3b.quad-mask-pixel": MAD,
    "b8ca32a6899b87fb.pixel": (restore_mad, surface_barycentrics),
    "b8ca32a6899b87fb.quad-mask-pixel": (restore_mad, surface_barycentrics),
    "cf43bdbfc75c9296.mesh": (place_texcoord9,),
    "d4f7cbbbf181e452.pixel": MAD,
    "d4f7cbbbf181e452.quad-mask-pixel": MAD,
    "ff2afa5e9a460ff0.mesh": MAD,
}


@dataclass
class Program:
    dxil: str                       # Path from the root of the repository.
    source: str
    flags: list                     # dxc's arguments without -Fo and the source.
    post: tuple = ()
    pre: tuple = ()                 # (original, replacement) lines of the source, put in before dxc.
    edit: str = ""                  # Or the program that build_normals.py is to change the source of.
    problems: list = field(default_factory=list)

    @property
    def name(self):
        return self.dxil.removeprefix(SHADERS + "/").removeprefix("native_overrides/").removesuffix(".dxil")

    def option(self, flag, default):
        return self.flags[self.flags.index(flag) + 1] if flag in self.flags else default

    @property
    def defines(self):
        return [value for flag, value in zip(self.flags, self.flags[1:]) if flag == "-D"]

    @property
    def command(self):
        return " ".join(["dxc", *self.flags, "-Fo", Path(self.dxil).name, self.source])


def stated_commands(text):
    """The dxc commands in the comments of a source: (flags, output name or None)."""
    found = []
    for line in re.findall(r"^\ufeff?//.*?\bdxc (-T .*)$", text, re.IGNORECASE | re.MULTILINE):
        words = shlex.split(line.rstrip(" ."))
        flags, output = [], None
        while words and words[0].startswith("-"):
            flag = words.pop(0)
            if flag == "-Fo":
                output = words.pop(0)
            else:
                flags.append(flag)
                if flag in ("-T", "-E", "-HV", "-D", "-I"):
                    flags.append(words.pop(0))
        if "-E" not in flags:
            flags[2:2] = ["-E", "main"]
        found.append((flags, output))
    return found


def override(path):
    key, stage = path.name.split(".")[:2]
    source = f"{SOURCES}/{key}.{'pixel' if stage == 'quad-mask-pixel' else stage}.hlsl"
    program = Program(f"{OVERRIDES}/{path.name}", source, [], POST.get(f"{key}.{stage}", ()))
    if not (ROOT / source).is_file():
        program.problems.append(f"no source {source}")
        return program
    stated = stated_commands((ROOT / source).read_text(encoding="utf-8"))
    flags = [flags for flags, output in stated if output == path.name]
    if not flags and stage != "quad-mask-pixel":
        flags = [flags for flags, output in stated if output is None]
    if len(flags) != 1:
        program.problems.append(f"{source} states {len(flags)} dxc commands for {path.name}, not one")
        return program
    program.flags = flags[0]
    if program.option("-T", None) != PROFILES.get(stage):
        program.problems.append(f"{source} states another profile than {PROFILES.get(stage)}")
    return program


def others():
    programs = []

    def add(name, flags, source=None):
        programs.append(Program(f"{SHADERS}/{name}.dxil", f"{SHADERS}/{source or name}.hlsl", flags.split()))

    for name in ("clean", "clean_pair", "fog_even", "guides", "mask", "plain", "raw_distance", "raw_energy",
                 "raw_layers", "sampler_places", "warp_edges", "warp_field"):
        add(name, "-T cs_6_0 -E main")
    for entry in ("take", "ask", "pair", "reset", "keep"):
        add(f"rr_objects_{entry}", f"-T cs_6_0 -E {entry}", "rr_objects")
    add("awake", "-T cs_6_0 -E main -Qstrip_reflect")
    add("wake", "-T cs_6_0 -E main -Qstrip_reflect")  # Its source leaves -Qstrip_reflect out.
    add("neural", "-T cs_6_6 -E main")
    add("parts", "-T cs_6_6 -E main -Qstrip_reflect")
    add("quad_mask", "-T ps_6_0 -E main")
    add("nis", "-HV 2018 -T cs_6_0 -E main -D NIS_HDR_MODE=0 -D NIS_CLAMP_OUTPUT=1")
    add("nis_hdr", "-HV 2018 -T cs_6_0 -E main -D NIS_HDR_MODE=1 -D NIS_CLAMP_OUTPUT=0", "nis")
    for entry in ("keep", "mean", "place", "gather", "gather_more", "clear_air", "reflect_light", "bound_light",
                  "raise", "neutral", "nothing", "measured", "corner", "mirror"):
        profile = {"corner": "vs_6_6", "mirror": "ps_6_6"}.get(entry, "cs_6_6")
        add(f"estimate_{entry}", f"-HV 2018 -T {profile} -E {entry}", "estimate")
    for entry in ("triangles", "corners", "positions", "instances"):
        add(f"rays_{entry}", f"-T cs_6_6 -E {entry}", "rays")
        add(f"rays_{entry}_vector", f"-T cs_6_6 -D RAYS_VECTOR -E {entry}", "rays")
    add("rectangles", "-T gs_6_0 -E main")
    for name, defines in (("c4_t2", "-D COLOUR=float4 -D FIRST=float2"), ("t2", "-D FIRST=float2"),
                          ("t4", "-D FIRST=float4"), ("t4_t4", "-D FIRST=float4 -D SECOND=float4")):
        add(f"rectangles_{name}", f"-T gs_6_0 -E main {defines}", "rectangles")
    add("screen_corner", "-T vs_6_6 -E corner -Qstrip_reflect", "screen")  # As for wake.
    add("screen_laid_corner", "-T vs_6_6 -E laid_corner -Qstrip_reflect", "screen")
    add("screen_texel", "-T ps_6_6 -E texel", "screen")
    add("screen_pane", "-T ps_6_6 -E pane -Qstrip_reflect", "screen")
    add("screen_ui_alpha", "-T ps_6_6 -E ui_alpha -O3 -WX", "screen_ui")
    add("screen_ui_pane", "-T ps_6_6 -E ui_pane -O3 -WX", "screen_ui")
    for entry in ("range", "tile"):
        add(f"sheet_{entry}", f"-T cs_6_6 -E {entry}", "sheet")
    for part in ("turn", "behind", "clear", "reach", "whose", "moved"):
        add(f"warp_own_{part}", f"-T cs_6_0 -E main -D {part.upper()}", "warp_own")
    add("programs/0e90505eff274aa4", "-T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Qstrip_debug",
        "programs/0e90505eff274aa4.compute")
    add("programs/34fb51b8a0312e82", "-T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Qstrip_debug -Gis",
        "programs/34fb51b8a0312e82.compute")
    add("programs/34fb51b8a0312e82_short", "-T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Qstrip_debug -Gis -D SHORT_HISTORY=1",
        "programs/34fb51b8a0312e82.compute")
    add("programs/34fb51b8a0312e82_leaves", "-T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Qstrip_debug -Gis -D STEADY_LEAVES=1",
        "programs/34fb51b8a0312e82.compute")
    add("programs/34fb51b8a0312e82_straight", "-T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Qstrip_debug -Gis -D GLOSS_STRAIGHT=1",
        "programs/34fb51b8a0312e82.compute")
    add("rays_normals", "-T cs_6_6 -HV 2021 -O3 -Qstrip_reflect -Qstrip_debug -E normals")
    # As programs/build_normals.py makes them, from the sources of the classic version.
    for key, to in [*NORMALS.items(), ("6d7fe7745ab9c6d8", "normals")]:
        folder = "native-replace" if (ROOT / f"shaders/native-replace/{key}.compute.hlsl").is_file() else "replace"
        programs.append(Program(f"{SHADERS}/programs/{key}_{to}.dxil", f"shaders/{folder}/{key}.compute.hlsl",
                                f"-T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Qstrip_debug -D LARP_SUN_BLOCK=1 "
                                f"-I {SHADERS}/programs -I shaders/native-replace -I shaders/replace".split(), edit=key))
    # As programs/build_bent_cones.py makes it, from the source of the classic version.
    programs.append(Program(f"{SHADERS}/programs/117143a278e9a631.dxil", "shaders/replace/117143a278e9a631.compute.hlsl",
                            "-T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Qstrip_debug".split(),
                            pre=(("float side = facing > 0 ? 1 : (facing < 0 ? -1 : 0);",
                                  "float side = float(facing > 0) - float(facing < 0);"),)))
    # As programs/build_night_shadows.py makes it, from the source of the classic version.
    night_gain = (
        "\n// Exposure is a proxy for lighting conditions. Preserve black and leave\n"
        "// post-exposure linear luma >= 0.08 alone. Fade out at either end of the range.\n"
        "float nightGain(float y, float a)\n"
        "{\n"
        "    float fade = saturate(1.0f - a / 0.60f);\n"
        "    float w = smoothstep(0.015f, 0.055f, a) * fade * fade * fade;\n"
        "    float t = saturate(1.0f - y * 12.5f);\n"
        "    float t2 = t*t;\n"
        "    return 1.0f + (3.0f * w) * t2 * t2 * t;\n"
        "}\n\n"
    )
    night_anchor = "color = finite_hdr(max(color * inp.tc0.z, 0.0f));"
    programs.append(Program(f"{SHADERS}/programs/7c649c422f6208e4.pixel.dxil", "shaders/replace/7c649c422f6208e4.pixel.hlsl",
                            "-T ps_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Qstrip_debug".split(),
                            pre=(("struct PSInput", night_gain + "struct PSInput"),
                                 (night_anchor, night_anchor + "\n        color *= nightGain(dot(color,float3(.2125f,.7154f,.0721f)),inp.tc0.z);"))))
    add("programs/rays_corners4", "-T cs_6_6 -E corners4", "programs/rays")

    # pt/compile_shaders.sh has the same list.
    pt = {name: (name, "") for name in (
        "ao_apply", "contact_ao", "gi_reservoir_reuse", "guide_fill", "hit_probe", "light_cells", "probe_step1",
        "radiance_cache_resolve", "reuse_cells", "reuse_spatial", "reuse_temporal", "standalone_ao", "sun_shadow")}
    pt |= {"ao_trace": ("standalone_ao", " -D HALF_RES_TRACE"), "gi_bounce": ("gi_contact", ""),
           "gi_real_bounce": ("gi_bounce", ""), "reuse_cache_resolve": ("reuse_cache", ""),
           "reuse_cache_clear": ("reuse_cache", " -D PT_CLEAR_CACHE"),
           "reuse_write_r": ("reuse_write", " -D PT_LIVE_MODE=1"), "reuse_write_c": ("reuse_write", " -D PT_LIVE_MODE=2"),
           "reuse_initial_r": ("reuse_initial", " -D PT_LIVE_MODE=1"),
           "reuse_initial_c": ("reuse_initial", " -D PT_LIVE_MODE=2"),
           "reuse_initial_rc": ("reuse_initial", " -D PT_LIVE_MODE=3")}
    for name, (source, define) in pt.items():
        add(f"pt/pt_{name}", f"-T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Qstrip_debug -WX{define} -I {SHADERS}/pt",
            f"pt/pt_{source}")
    return programs


def programs():
    found = [override(path) for path in sorted((ROOT / OVERRIDES).glob("*.dxil"))]
    return found + sorted(others(), key=lambda program: program.dxil)


def missing_includes(program):
    """Quoted includes that no folder dxc searches has, conditional ones among them."""
    folders = [ROOT / value for flag, value in zip(program.flags, program.flags[1:]) if flag == "-I"]
    missing, seen, todo = [], set(), [ROOT / program.source]
    while todo:
        path = todo.pop()
        if path in seen or not path.is_file():
            continue
        seen.add(path)
        for name in re.findall(r'^\s*#\s*include\s+"([^"]+)"', path.read_text(encoding="utf-8-sig"), re.MULTILINE):
            hits = [folder / name for folder in (path.parent, *folders) if (folder / name).is_file()]
            if hits:
                todo.append(hits[0].resolve())
            else:
                missing.append(f"{path.name} includes {name}, which is not in the repository")
    return missing


def changed(program):
    return program.dxil.startswith((OVERRIDES, SHADERS + "/pt/")) or program.name in CHANGED


def table(rows):
    lines = ["| DXIL | HLSL source | Profile | Entry | Defines | After dxc | Command |", "|---|---|---|---|---|---|---|"]
    for program in rows:
        folder = Path(program.dxil).parent.as_posix().removeprefix(SHADERS).strip("/")
        name = f"{folder}/{Path(program.dxil).name}".lstrip("/")
        post = ", ".join(step.__name__ for step in program.post) or "-"
        defines = ", ".join(f"`{define}`" for define in program.defines) or "-"
        lines.append(f"| `{name}` | `{program.source}` | `{program.option('-T', '?')}` | `{program.option('-E', 'main')}` "
                     f"| {defines} | {post} | `{program.command}` |")
    return "\n".join(lines)


def markdown(all_programs):
    new = [program for program in all_programs if changed(program)]
    old = [program for program in all_programs if not changed(program)]
    return HEAD.format(base=BASE, new=len(new), shaders=SHADERS) + table(new) + (
        f"\n\n## Programs unchanged since `{BASE}`\n\n") + table(old) + "\n"


HEAD = """# How the native renderer's DXIL is made

Written by `python shaders/native/build_all.py --write-md`. Do not edit the tables by hand.

Every command runs from the root of the repository. DXIL paths are relative to `{shaders}`.
`dxc` is the Windows SDK's 10.0.26100.0 (`dxcompiler.dll` 1.8.2502.11), with `dxil.dll` beside it so the result is signed.
The programs in `pt/` are the exception: `pt/compile_shaders.sh` made them with the compiler in `pt/DXC_VERSION.txt`, so
the SDK's compiler accepts the same commands but gives other bytes. `pt/SHA256SUMS` ties those programs to their sources.
With dxc and the step below, the commands give the tracked bytes of every other program but those under
"Known gaps".

```
python shaders/native/build_all.py --check
python shaders/native/build_all.py --verify-compile 0c028454b58543f0 guides
python shaders/native/build_all.py --verify-compile all --assembler PATH
```

`--check` needs no compiler. `--verify-compile` compiles into a temporary directory and never writes a tracked `.dxil`.

## The step after dxc

Where "After dxc" names a function, the command alone does not give the tracked program. The function edits the listing
of `dxc -dumpbin`, and `native/tools/meshes/asm.cpp` assembles, validates and signs the result. The functions:

- `restore_mad` (`build_ada_lighting.py`): `-Gis` also marks explicit `mad`s precise. This lets them fuse again.
- `surface_barycentrics` (`build_wave21.py`): restores the declared `SV_Barycentrics` mask.
- `place_texcoord9` (`build_gbuffer.py`): puts `TEXCOORD9` beside `TEXCOORD3`, where the pixel program has it. dxc takes
  the first free place.

## The step before dxc

`programs/117143a278e9a631.dxil` is `shaders/replace/117143a278e9a631.compute.hlsl` with the one line rewritten that
works out the side a surface faces. `programs/build_bent_cones.py` makes it; the command in the table alone gives the
program without that change. `--verify-compile` rewrites the line in a temporary copy first. The tracked program
came from `dxcompiler.dll` 1.9.2602.17: 1.8 gives the same instructions and other bytes.

`programs/7c649c422f6208e4.pixel.dxil` is `shaders/replace/7c649c422f6208e4.pixel.hlsl` with `nightGain` inserted and
applied to dark colors before the optional power curve. `programs/build_night_shadows.py` makes it; `--verify-compile`
applies the same edits in a temporary copy before running Windows SDK 10.0.26100.0 `dxc`.

`programs/*_normals.dxil` and `programs/6d7fe7745ab9c6d8_normals_147.dxil` are programs of `shaders/replace` and `shaders/native-replace` that read the direction
of a triangle in the place of its corners. `programs/build_normals.py` changes the sources; `--verify-compile` does so too.
They and `rays_normals.dxil` came from `dxcompiler.dll` 1.9.2602.17: 1.8 gives other bytes, and in two of them (`41d9434155880e8a`,
`6d7fe7745ab9c6d8`) the same `phi`s in another order.

## Single-value lamp shadows

Gamerviciado's correction in SavageCore/EngineHook `5d3fec2` (GPL-3.0-or-later) applies to five v0.7.1 compute
programs. The sources here are the traces from `shaders/replace` at `2dc215890` with only the single-value
light changed. Eighth (`96ccb14ef981fd85`) and Quarter (`0e64f14fae060d04`) sum with 23 fractional bits.
Half (`002e93a6cc2aa355`), Full (`07c93bfb77fecebb`) and FullAdaptive (`dbdbf36298727135`) sum floats.
All five pass the variance test's first moment to `lamp_tile_mean.hlsli`. Their table uses eight bits for
light. Allocation, atlas samples and the separate history word are unchanged.

Selection requires the original DXIL digest and bindings. The newer `shaders/native-replace` traces already
store the on-screen mean and use separate history textures. Raw form 81 stays in the pack.
Set `LARP_PC_LAMP_TILE_MEAN=0` to disable these overrides. Run `python shaders/native/test_lamp_shadows.py`
to check the tile values and synchronization.

## Concrete road normals

Both `d4f7cbbbf181e452` entries use `road_normals.hlsli` to compute fine gradients before the layer branches
and compensate for up to two levels of negative sampler bias on the four normal maps. Set
`LARP_PC_ROAD_NORMALS=0` before launch to use the pack's road shaders.

## Layered surfaces

`3ec62ecabb36f1d2`, `ee41ebc3eb3fbbdc` and `f95c2dcd205a0f5f` leave out work the title multiplies by zero: a second layer
that is not painted, the weather's maps where its record holds them at zero, and the room behind glass that lets nothing
through. They share `gbuffer_layers.hlsli`. Where the title's order of a sum or product is the driver's to choose, the
sources take the one NVIDIA's driver takes for the pack's programs, so the bits stay the same there. They run on NVIDIA
alone. Set `LARP_PC_LAYERED_GBUFFER=0` before launch to use the pack's shaders for the three.

## Known gaps

- `488b335d556ef168` and `b0e293b1b8fa5a77` (pixel and quad-mask-pixel): their sources include
  `d3bf7d8dc468a3d7.pixel.hlsl`, which is not in the repository. The commands below fail until it is added, and
  `--check` fails for it. The file they were made with has the git blob hash `9d79edafe5a656feddcf7ce2723af1d6d16f1057`
  (LF line ends). The version in commit `934d72a5` is another one and gives other programs.
- `64ea0f3428db6a24.quad-mask-pixel`: made with `-D QUAD_MASK=1`, but the source tests `QUAD_MASK`. The tracked program is
  therefore byte for byte the pixel program and has no coverage mask. `-D QUAD_MASK=1` compiles the masked path.
- `programs/6d7fe7745ab9c6d8_normals`: made before that shader had the better leaves in reflections, and only used with a
  source from then. The command gives `6d7fe7745ab9c6d8_normals_147`, which is the one in use now.
- `3e6992c064c72c10.mesh`: after `restore_mad`, the unreferenced `t255, space1` view and an empty primitive signature were
  added to the listing by hand. No script here does that, so the bytes are not reproduced.

## Programs new or changed since `{base}` ({new})

"""


def check():
    all_programs = programs()
    errors, warnings = [], []
    known = {program.dxil: program for program in all_programs}
    tracked = {path.relative_to(ROOT).as_posix() for path in (ROOT / SHADERS).rglob("*.dxil")}
    errors += [f"{path}: no command for it" for path in sorted(tracked - set(known))]
    errors += [f"{path}: listed, but there is no such file" for path in sorted(set(known) - tracked)]
    for program in all_programs:
        if not program.problems and not (ROOT / program.source).is_file():
            program.problems.append(f"no source {program.source}")
        errors += [f"{program.name}: {problem}" for problem in program.problems + missing_includes(program)]

    pack = (ROOT / PACK).read_text(encoding="utf-8")
    pack = pack[pack.index("const BUILTIN_NATIVE:"):]
    pack = pack[:pack.index("\n];")]
    embedded = set()
    entries = re.findall(r'BuiltinNative \{ hash: 0x([0-9a-f_]+), stage: Stage::(\w+),.*?include_bytes!\("([^"]+)"\)', pack)
    if len(entries) != pack.count("BuiltinNative {"):
        errors.append("pack.rs: an entry of BUILTIN_NATIVE does not read as expected")
    for key, stage, path in entries:
        name = f"{key.replace('_', '')}.{STAGES.get(stage, stage)}.dxil"
        embedded.add(f"{OVERRIDES}/{name}")
        if path != f"../../shaders/native_overrides/{name}":
            errors.append(f"pack.rs: {name} embeds {path}")
    overrides = {path for path in tracked if path.startswith(OVERRIDES)}
    errors += [f"{path}: in BUILTIN_NATIVE, but there is no such file" for path in sorted(embedded - overrides)]
    errors += [f"{path}: not in BUILTIN_NATIVE" for path in sorted(overrides - embedded)]

    for path in sorted(overrides):
        if path.endswith(".quad-mask-pixel.dxil"):
            pixel = ROOT / path.replace(".quad-mask-pixel.", ".pixel.")
            if pixel.is_file() and pixel.read_bytes() == (ROOT / path).read_bytes():
                warnings.append(f"{path}: the same bytes as the pixel program, so it has no coverage mask")

    # The base commit is absent from shallow clones.
    diff = subprocess.run(["git", "diff", "--name-only", "--diff-filter=d", BASE, "--", SHADERS + "/*.dxil"],
                          cwd=ROOT, capture_output=True, text=True)
    listed = {program.dxil for program in all_programs if changed(program)}
    if diff.returncode:
        warnings.append(f"commit {BASE} is not here: the list of changed programs is not checked")
    elif set(diff.stdout.split()) != listed:
        errors.append(f"changed since {BASE} and not listed so, or the reverse: {sorted(set(diff.stdout.split()) ^ listed)}")
    if not BUILD_MD.is_file() or BUILD_MD.read_text(encoding="utf-8") != markdown(all_programs):
        errors.append("BUILD.md is not up to date: run --write-md")

    for line in warnings:
        print("warning:", line)
    for line in errors:
        print("error:", line)
    print(f"{len(entries)} programs in BUILTIN_NATIVE, {len(tracked)} .dxil files, {len(listed)} changed since {BASE}: "
          f"{len(errors)} errors, {len(warnings)} warnings")
    return not errors


def compile_one(program, dxc, assembler):
    """Returns (ok, message)."""
    if program.problems:
        return False, program.problems[0]

    def run(args):
        return subprocess.run([str(arg) for arg in args], cwd=ROOT, capture_output=True, text=True)

    def listing(path):
        done = run([dxc, "-dumpbin", path])
        if done.returncode:
            raise ValueError(f"-dumpbin rc = {done.returncode}")
        return done.stdout

    with tempfile.TemporaryDirectory(prefix="native-dxil-") as work:
        made = Path(work) / "compiled.dxil"
        source = program.source
        if program.pre:
            text = (ROOT / source).read_text(encoding="utf-8")
            for original, replacement in program.pre:
                if text.count(original) != 1:
                    return False, f"{source} no longer has the line to replace: {original}"
                text = text.replace(original, replacement)
            source = Path(work) / Path(source).name
            source.write_text(text, encoding="utf-8")
        if program.edit:
            sys.path.insert(0, str(ROOT / SHADERS / "programs"))
            import build_normals
            source = Path(work) / Path(source).name
            source.write_text(build_normals.changed(program.edit), encoding="utf-8")
        done = run([dxc, "-nologo", *program.flags, "-Fo", made, source])
        if done.returncode or not made.is_file():
            return False, f"rc = {done.returncode}: {(done.stderr or done.stdout).strip()[:300]}"
        tracked = ROOT / program.dxil
        step = ""
        if program.post and not assembler:
            return True, "rc = 0, not compared: give --assembler for the step after dxc"
        try:
            if program.post:
                text = listing(made)
                for edit in program.post:
                    text = edit(text)
                edited, made = Path(work) / "edited.ll", Path(work) / "assembled.dxil"
                edited.write_bytes(text.encode("utf-8"))
                done = run([assembler, edited, made])
                if done.returncode or not made.is_file():
                    return False, f"assembler rc = {done.returncode}: {done.stdout.strip()[:300]}"
                step = " after the listed step"
            if made.read_bytes() == tracked.read_bytes():
                return True, "rc = 0, same bytes" + step
            if listing(made) == listing(tracked):
                return True, "rc = 0, same listing, other bytes" + step
        except ValueError as error:
            return False, str(error)
        return True, "rc = 0, DIFFERS from the tracked program" + step


def verify(names, dxc, assembler):
    all_programs = programs()
    chosen = {}
    for name in names:
        hits = [program for program in all_programs
                if name == "all" or name in (program.name, Path(program.dxil).stem, Path(program.dxil).name.split(".")[0])]
        if not hits:
            print(f"error: no program {name}")
            return False
        chosen.update((program.dxil, program) for program in hits)
    with ThreadPoolExecutor(min(8, os.cpu_count() or 1)) as pool:
        results = list(pool.map(lambda program: compile_one(program, dxc, assembler), chosen.values()))
    for program, (ok, message) in zip(chosen.values(), results):
        print(f"{'ok  ' if ok else 'FAIL'} {program.name} [{program.option('-T', '?')}]: {message}")
    failed = sum(not ok for ok, _ in results)
    print(f"{len(results) - failed} of {len(results)} compiled")
    return not failed


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    action = parser.add_mutually_exclusive_group(required=True)
    action.add_argument("--check", action="store_true")
    action.add_argument("--verify-compile", nargs="+", metavar="NAME")
    action.add_argument("--write-md", action="store_true")
    parser.add_argument("--dxc", default=os.environ.get("DXC") or DXC)
    parser.add_argument("--assembler", type=lambda path: Path(path).resolve())
    args = parser.parse_args()
    if args.write_md:
        BUILD_MD.write_text(markdown(programs()), encoding="utf-8")
        return 0
    return 0 if (check() if args.check else verify(args.verify_compile, args.dxc, args.assembler)) else 1


if __name__ == "__main__":
    sys.exit(main())
