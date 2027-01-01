"""Rebuild the program for packs made before the shared shader was put right."""
import os
import subprocess
import tempfile
from pathlib import Path


def main():
    out = Path(__file__).resolve().parent
    stem = "117143a278e9a631"
    source = out.parents[4] / "shaders" / "replace" / (stem + ".compute.hlsl")
    text = source.read_text(encoding="utf-8")
    # DXC can lower the negative arm to sitofp i1. The affected driver
    # returns +1 for true there. The source subtracts two 0/1 values instead.
    if text.count("float side = float(facing > 0) - float(facing < 0);") != 1:
        raise RuntimeError("Review the bent cone sign expression")
    dxc = os.environ.get("DXC", "dxc")
    with tempfile.TemporaryDirectory() as tmp:
        shader = Path(tmp) / source.name
        shader.write_text(text, encoding="utf-8")
        dxil = shader.with_suffix(".dxil")
        subprocess.run([dxc, "-T", "cs_6_6", "-E", "main", "-HV", "2021", "-O3",
                        "-Qstrip_reflect", "-Qstrip_debug", "-Fo", dxil, shader], check=True)
        ir = subprocess.check_output([dxc, "-dumpbin", dxil])
        if b"sitofp i1 " in ir or b"NumThreads=(8,8,1)" not in ir or b"WaveSize=32" not in ir:
            raise RuntimeError("Check sign conversion, thread group and wave size")
        (out / (stem + ".dxil")).write_bytes(dxil.read_bytes())


if __name__ == "__main__":
    main()
