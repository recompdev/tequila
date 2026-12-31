"""Check that native class zero still differs from the shared march only in read order."""

import os
from pathlib import Path
import subprocess
import tempfile
import unittest

from build_all import DXC, OVERRIDES, ROOT, override


class FogStepReads(unittest.TestCase):
    def test_class_zero_schedule(self):
        # Recreate the expected shader from the shared source, including its
        # cloud-shadow guard. Wave broadcasts were already elided in class zero.
        program = override(ROOT / OVERRIDES / "c7feccae4e01e454.compute.dxil")
        self.assertFalse(program.problems)
        lines = (ROOT / "shaders/replace/gather_classified.hlsli").read_text(encoding="utf-8").splitlines()
        reads = []
        for texture in ("skyLightHigh", "skyLightLow", "sunTint", "fogColour"):
            matches = [line for line in lines if f"= {texture}.SampleLevel(" in line]
            self.assertEqual(len(matches), 1, texture)
            reads.append(matches[0])
            lines.remove(matches[0])
        ambient = lines.index("            [branch] if (1.0f > ambientAt)")
        lines[ambient:ambient] = reads
        reference = "#define GATHER_CLASS 0\n#define WaveReadLaneFirst(value) (value)\n" + "\n".join(lines) + "\n"

        with tempfile.TemporaryDirectory(prefix="fog-c7feccae-") as folder:
            source = Path(folder) / "reference.hlsl"
            source.write_text(reference, encoding="utf-8")
            dxc = os.environ.get("DXC") or DXC

            def compile_shader(path):
                output = Path(folder) / "class0.dxil"
                subprocess.run([dxc, "-nologo", *program.flags, "-Fo", output, path], cwd=ROOT, check=True)
                return output.read_bytes()

            self.assertEqual(compile_shader(source), compile_shader(program.source))


if __name__ == "__main__":
    unittest.main()
