"""Targeted parser, report, and optional Windows SDK/WARP tests."""

from contextlib import redirect_stdout, redirect_stderr
import io
import json
import os
from pathlib import Path
import struct
import tempfile
import unittest

import capture
import prove


def make_pack(rows):
    offset = 16 + len(rows) * 56
    index = bytearray(struct.pack("<8sII", b"HUSTLER2", len(rows), 0))
    payload = bytearray()
    for h, stage, form, code in rows:
        index.extend(capture.ENTRY.pack(h, stage, form, 0, len(code), offset + len(payload), 3, 0))
        payload.extend(b"abc" + code)
    return bytes(index + payload)


def record(kind, data):
    return capture.RECORD.pack(len(data), kind, capture.checksum(data)) + data


def container(parts):
    pos = 32 + 4 * len(parts)
    offsets = bytearray()
    data = bytearray()
    for name, part in parts:
        offsets.extend(struct.pack("<I", pos + len(data)))
        data.extend(struct.pack("<4sI", name, len(part)) + part)
    return b"DXBC" + bytes(20) + struct.pack("<II", pos + len(data), len(parts)) + offsets + data


class Formats(unittest.TestCase):
    def test_index_accounts_for_bindings_and_forms(self):
        pack = capture.Pack(make_pack([(10, 2, 0, b"abc"), (10, 2, 83, b"xyz")]))
        key, = capture.select(pack, None, ["0xA"], {2}, 83, None)
        self.assertEqual(pack.code(key), b"xyz")
        with self.assertRaises(ValueError):
            capture.select(pack, None, ["a", "b"], {2}, 0, None)

    def test_bad_pack(self):
        data = make_pack([(1, 2, 0, b"abcd")])
        for bad in (b"", data[:-1], data[:32] + bytes(8) + data[40:],
                    make_pack([(1, 2, 0, b"a"), (1, 2, 0, b"b")])):
            with self.assertRaises(ValueError):
                capture.Pack(bad)

    def test_drawn_stages_quad_and_lists(self):
        graphics = struct.pack("<BBQBQB", 2, 7, 48, 1, 50, 0)
        compute = struct.pack("<BBQB", 1, 5, 51, 0)
        data = (b"HPCDRAW1" + record(0, graphics) + record(2, b"\xff" * 32)
                + record(1, graphics) + record(0, compute) * 2)
        hot = capture.drawn(data)
        self.assertEqual(hot, {(48, 4): 2, (50, 0): 1, (50, 2): 1, (51, 3): 2})
        keys = capture.select(None, hot, [], {2, 3}, 0, 1)
        self.assertEqual(keys, [capture.Key(51, 3, 0)])
        with self.assertRaises(ValueError):
            capture.select(None, hot, ["dead"], {2, 3}, 0, None)
        for bad in (data[:-1], data[:-1] + b"z", b"HPCDRAW1" + record(0, b"\x01"),
                    b"HPCDRAW1" + record(2, bytes(16)), b"HPCDRAW1" + record(0, graphics + b"x")):
            with self.assertRaises(ValueError):
                capture.drawn(bad)

    def test_root_presence_and_bad_chunks(self):
        program = (b"DXIL", b"code")
        root = (b"RTS0", b"root")
        data = container([program, root])
        self.assertEqual(capture.root_signature(data), b"root")
        self.assertIsNone(capture.root_signature(container([program])))
        for bad in (data[:-1], container([root]), container([program, root, root]),
                    data[:36] + data[32:36] + data[40:]):
            with self.assertRaises(ValueError):
                capture.root_signature(bad)

    def test_empty_selection_reports_failure(self):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            pack = base / "pack"
            pack.write_bytes(make_pack([]))
            with redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()):
                self.assertEqual(prove.main(["--pack", str(pack), "--hashes", "1",
                                             "--self-check", "--out", tmp]), 1)
            self.assertIn("FAIL", (base / "report.md").read_text(encoding="utf-8"))
            self.assertEqual(json.loads((base / "report.json").read_text())["selected"], 0)


CS = """
Texture2D<float4> src : register(t1, space2);
RWTexture2D<float4> dst : register(u2, space3);
SamplerState pointSampler : register(s0, space1);
cbuffer Params : register(b4, space4) { float bias; };
[numthreads(4,4,1)]
void main(uint3 id : SV_DispatchThreadID) {
    float4 x = src.SampleLevel(pointSampler, (id.xy+0.5)/64.0, 0);
    dst[id.xy] = x + bias;
}
"""
PS = """
float4 main(float4 pos:SV_Position, float2 uv:TEXCOORD0) : SV_Target {
    return float4(uv, pos.z, 1);
}
"""


@unittest.skipUnless(os.environ.get("SSA_DIFF_RUNNER"), "set SSA_DIFF_RUNNER for DXC and WARP tests")
class Windows(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        tmp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(tmp.cleanup)
        cls.directory = Path(tmp.name)
        cls.runner = Path(os.environ["SSA_DIFF_RUNNER"]).resolve()
        cls.dxc = Path(os.getenv("DXC") or prove.SDK / "dxc.exe").resolve()
        cls.vertex = prove.compile_vertex(cls.dxc, cls.directory)

    def compile(self, source, stage=3):
        path = self.directory / "test.hlsl"
        dest = self.directory / "test.bin"
        target = "cs_6_6" if stage == 3 else "ps_6_6"
        path.write_text(f"// Build: dxc -T {target} -Fo test.bin test.hlsl\n" + source)
        prove.command([self.dxc, "-T", target, "-Fo", dest, path])
        return dest.read_bytes()

    def compare(self, a, b, stage=3):
        self.row = {}
        prove.compare(self.row, capture.Key(1, stage, 0), a, b, self.runner,
                      self.dxc.parent, self.directory, self.vertex)
        return self.row

    def test_binding_drift(self):
        a = self.compile(CS)
        for old, new in [("t1", "t0"), ("u2", "u3"), ("s0", "s2"), ("b4", "b3"), ("space3", "space5")]:
            with self.subTest(change=new), self.assertRaisesRegex(ValueError, "bindings"):
                self.compare(a, self.compile(CS.replace(old, new)))
            self.assertNotIn("warp", self.row)

    def test_compute_and_barrier_delta(self):
        a = self.compile(CS)
        b = self.compile(CS.replace("dst[id.xy]", "GroupMemoryBarrierWithGroupSync(); dst[id.xy]"))
        row = self.compare(a, b)
        self.assertEqual(row["delta"]["barriers"], 1)
        self.assertGreater(row["delta"]["instructions"], 0)
        self.assertEqual(row["status"], "PASS")
        self.assertTrue(all(t["baseline_changed"] for t in row["warp"]))

    def test_compute_and_pixel_regressions(self):
        for stage, src, changed in [(3, CS, CS.replace("x + bias", "x + bias + 1")),
                                    (2, PS, PS.replace("pos.z", "pos.z + 1"))]:
            a = self.compile(src, stage)
            self.assertEqual(self.compare(a, a, stage)["status"], "PASS")
            with self.assertRaisesRegex(ValueError, "output differs"):
                self.compare(a, self.compile(changed, stage), stage)
            self.assertGreater(self.row["warp"][0]["mismatches"], 0)
            self.assertIsNotNone(self.row["warp"][0]["first"])

    def test_root_drift(self):
        a = self.compile(PS, 2)
        b = self.compile('[RootSignature("RootFlags(ALLOW_INPUT_ASSEMBLER_INPUT_LAYOUT)")]\n' + PS, 2)
        with self.assertRaisesRegex(ValueError, "root signature"):
            self.compare(a, b, 2)
        self.assertNotIn("warp", self.row)

    def test_invalid_dxil_rejected(self):
        a = self.compile(CS)
        bad = bytearray(a)
        # STAT can itself contain LLVM bitcode. Corrupt only the executable.
        count, = struct.unpack_from("<I", bad, 28)
        offsets = struct.unpack_from(f"<{count}I", bad, 32)
        start = next(o for o in offsets if bad[o:o+4] == b"DXIL")
        pos = bad.index(b"BC\xc0\xde", start + 8)
        bad[pos] = 0
        with self.assertRaisesRegex(ValueError, "validation failed"):
            self.compare(a, bad)

    def test_no_writes_fail(self):
        a = self.compile(PS.replace("return", "if (pos.x > 0) discard; return"), 2)
        with self.assertRaisesRegex(ValueError, "no observable writes"):
            self.compare(a, a, 2)

    def test_candidate_pack_and_missing_entry(self):
        left = self.directory / "render.pack"
        right = self.directory / "other.pack"
        a = self.compile(PS, 2)
        left.write_bytes(make_pack([(1, 2, 0, a), (2, 2, 0, a)]))
        right.write_bytes(make_pack([(1, 2, 0, a)]))
        args = ["--pack", str(left), "--candidate-pack", str(right), "--out", str(self.directory),
                "--runner", str(self.runner), "--dxc", str(self.dxc), "--static-only", "--hashes", "1"]
        with redirect_stdout(io.StringIO()):
            self.assertEqual(prove.main(args), 0)
            self.assertEqual(prove.main(args + ["2"]), 1)
        report = json.loads((self.directory / "report.json").read_text())
        self.assertEqual(report["passed"], 1)
        self.assertIn("missing", report["results"][1]["error"])
        self.assertNotIn("warp", report["results"][0])

    def test_direct_heap_is_never_a_numerical_pass(self):
        src = """
        [numthreads(1,1,1)] void main() {
            RWBuffer<uint> output = ResourceDescriptorHeap[0];
            output[0] = 1;
        }
        """
        a = self.compile(src)
        with self.assertRaisesRegex(ValueError, "direct heap indexing"):
            self.compare(a, a)


if __name__ == "__main__":
    unittest.main()
