"""Check group synchronization in the native lamp shaders with the pack's DXC.

Run with python shaders/native/test_lamp_shadows.py. Set DXC to select a compiler.
"""

import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[2]
SOURCE = ROOT / "shaders/native-replace"
FULL = "07c93bfb77fecebb"
TRACES = {FULL: 1, "dbdbf36298727135": 1, "002e93a6cc2aa355": 1, "0e64f14fae060d04": 2, "96ccb14ef981fd85": 4}
BLURS = ("b1eb5db361c10621", "c07823591d4c66c0")
DXC = os.getenv("DXC") or shutil.which("dxc") or r"C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\dxc.exe"


def compile_shader(source, folder):
    listing = folder / "lamp.ll"
    subprocess.run([DXC, "-T", "cs_6_6", "-E", "main", "-HV", "2021", "-O3", "-Qstrip_reflect",
                    "-D", "LARP_SUN_BLOCK=1", "-I", str(SOURCE), "-I", str(ROOT / "shaders/replace"),
                    "-Fo", str(folder / "lamp.dxil"), "-Fc", str(listing), str(source)], check=True)
    return listing.read_text(encoding="utf-8")


class LampShadows(unittest.TestCase):
    def check_paths(self, listing, count):
        # Follow every branch, including both sides of tile and lane predicates.
        # A block reached with two different barrier sequences is a divergent
        # join, or a barrier inside a loop whose trip count can vary by tile.
        body = listing.split("define void @main()", 1)[1].split("\n}", 1)[0]
        pieces = re.split(r"(?m)^; <label>:(\d+)\s+; preds = .*", body)
        blocks = {"0": pieces[0], **dict(zip(pieces[1::2], pieces[2::2]))}
        seen = {}
        todo = [("0", ())]
        exits = set()
        while todo:
            label, path = todo.pop()
            if label in seen:
                self.assertEqual(seen[label], path, f"barriers before block {label}")
                continue
            seen[label] = path
            block = blocks[label]
            path += (label,) * block.count("call void @dx.op.barrier(")
            if "ret void" in block:
                exits.add(path)
            else:
                targets = re.findall(r"label %(\d+)", block)
                self.assertTrue(targets, f"no successors for block {label}")
                todo.extend((target, path) for target in targets)
        self.assertEqual(len(exits), 1)
        self.assertEqual(len(exits.pop()), count)

    def test_trace_groups(self):
        # Specialize the dispatch-wide enable bit and unroll only the fixed
        # two passes. Leave the variable ray counts and all tile votes live.
        with tempfile.TemporaryDirectory() as directory:
            folder = Path(directory)
            full = f"{FULL}.compute.hlsl"
            text = (SOURCE / full).read_text(encoding="utf-8")
            text = text.replace("uint _142 = 1u & _141;", "uint _142 = 0u;")
            # DXC can leave nested loops intact even with [unroll].
            start = "        [loop] for (uint passIndex = 0u; passIndex < 2u; ++passIndex)\n        {"
            before, loop = text.split(start)
            loop, after = loop.split("\n        }\n        _13533 = lampFirst[0];")
            passes = "".join(f"{{ const uint passIndex = {i}u;\n{loop}\n}}\n" for i in range(2))
            text = before + passes + "_13533 = lampFirst[0];" + after
            (folder / full).write_text(text, encoding="utf-8")
            for key, tiles in TRACES.items():
                with self.subTest(key=key):
                    source = folder / f"{key}.compute.hlsl"
                    if key != FULL:
                        shutil.copyfile(SOURCE / source.name, source)
                    listing = compile_shader(source, folder)
                    self.assertIn(f"NumThreads=({64 * tiles},1,1)", listing)
                    self.assertIn("WaveSize=32", listing)
                    self.check_paths(listing, 5)

    def test_blur_groups(self):
        with tempfile.TemporaryDirectory() as directory:
            for key in BLURS:
                with self.subTest(key=key):
                    listing = compile_shader(SOURCE / f"{key}.compute.hlsl", Path(directory))
                    self.check_paths(listing, 1)


if __name__ == "__main__":
    unittest.main()
