"""Compare Tequila DXIL pairs offline, using only the DXGI WARP adapter."""

import argparse
from contextlib import ExitStack
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

from capture import DXIL_STAGES, STAGES, drawn, identity, mapped, select

HERE = Path(__file__).resolve().parent
SDK = Path(r"C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64")
METRICS = ("instructions", "temp_registers", "ssa_definitions", "barriers")


def command(args, timeout=30):
    result = subprocess.run(args, stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=timeout,
                            encoding="utf-8", errors="replace")
    if result.returncode:
        raise ValueError((result.stderr or result.stdout or
                          f"{args[0]} exited {result.returncode}").strip()[:1500])
    return result.stdout


def build():
    # Read Cargo's actual binary location, including any CARGO_TARGET_DIR override.
    output = command(["cargo", "build", "--release", "--locked", "--manifest-path", HERE / "Cargo.toml",
                      "--message-format=json"], timeout=600)
    for line in output.splitlines():
        item = json.loads(line)
        if item.get("executable") and item["target"]["name"] == "ssa-diff-runner":
            return Path(item["executable"])
    raise ValueError("cargo did not produce ssa-diff-runner")


def compile_vertex(dxc, directory):
    vertex = directory / "fullscreen.bin"
    command([dxc, "-T", "vs_6_0", "-E", "main", "-Fo", vertex, HERE / "fullscreen.hlsl"])
    return vertex


def compare(row, key, left, right, runner, sdk, work, vertex):
    args = [runner, sdk]
    for label, code in (("baseline", left), ("candidate", right)):
        row[label] = identity(code)
        path = work / (label + ".bin")
        path.write_bytes(code)
        args.append(path)
    roots_equal = row["baseline"]["root_signature_sha256"] == row["candidate"]["root_signature_sha256"]
    if vertex and roots_equal:
        args.append(vertex)
    result = json.loads(command(args))
    for label in ("baseline", "candidate"):
        row[label].update(result[label])
    a, b = row["baseline"], row["candidate"]
    row["validated"] = True
    row["delta"] = {k: b["metrics"][k] - a["metrics"][k] for k in METRICS}
    differences = [k for k, v in a["interface"].items() if b["interface"][k] != v]
    if not roots_equal:
        differences.append("root signature")
    if a["interface"]["stage"] != DXIL_STAGES[key.stage]:
        differences.append("pack stage")
    if differences:
        raise ValueError("interface mismatch in " + ", ".join(differences))
    if "error" in result:
        raise ValueError("WARP failed: " + result["error"])
    if vertex:
        trials = row["warp"] = result.get("warp", [])
        if len(trials) != 2:
            raise ValueError("incomplete WARP results")
        if any(t["mismatches"] for t in trials):
            raise ValueError("WARP output differs")
        if not any(t["baseline_changed"] for t in trials):
            raise ValueError("no observable writes in either trial")
    row["status"] = "PASS"


def verify(opts, report):
    hot = drawn(opts.drawn.read_bytes()) if opts.drawn else None
    stages = {STAGES.index(s) for s in opts.stage} if opts.stage else {2, 3}
    with ExitStack() as stack:
        pack = stack.enter_context(mapped(opts.pack))
        keys = select(pack, hot, opts.hashes, stages, opts.form, opts.limit)
        other = stack.enter_context(mapped(opts.candidate_pack)) if opts.candidate_pack else None
        report["selected"] = len(keys)
        work = Path(stack.enter_context(tempfile.TemporaryDirectory(prefix="ssa-diff-")))
        runner = opts.runner.resolve() if opts.runner else build()
        dxc = opts.dxc.resolve()
        report["dxc"] = command([dxc, "--version"]).strip()
        vertex = None if opts.static_only else compile_vertex(dxc, work)
        for key in keys:
            row = {"shader": key.name, "form": key.form, "status": "FAIL",
                   "pso_records": hot[key.hash, key.stage] if hot is not None else None}
            report["results"].append(row)
            try:
                left = pack.code(key)
                if opts.candidates:
                    right = (opts.candidates / (key.name + ".dxil")).read_bytes()
                elif other:
                    right = other.code(key)
                else:
                    right = left
                compare(row, key, left, right, runner, dxc.parent, work, vertex)
            except (OSError, ValueError, subprocess.SubprocessError) as error:
                row["error"] = str(error)


def markdown(report):
    lines = [f"# DXIL differential verification — {report['status']}", "",
             f"{report['mode']} · {report['execution']} · {report['passed']}/{report['selected']} passed", "",
             "Deltas are candidate minus baseline. Temp is DXC TempRegisterCount, which can be zero for stripped DXIL.",
             "SSA counts definitions. WARP compares output words bit for bit.", "",
             "| Shader | Form | PSOs | Status | Δ instructions | Δ temp | Δ SSA | Δ barriers | WARP mismatches / words | Detail |",
             "|---|---:|---:|---|---:|---:|---:|---:|---:|---|"]
    for row in report["results"]:
        delta = [str(row.get("delta", {}).get(k, "—")) for k in METRICS]
        trials = row.get("warp")
        warp = "—"
        if trials:
            warp = f"{sum(t['mismatches'] for t in trials)} / {sum(t['words'] for t in trials)}"
        detail = " ".join(row.get("error", "").split()).replace("|", r"\|")
        lines.append("| " + " | ".join([f"\x60{row['shader']}\x60", str(row["form"]),
                     str(row["pso_records"] or "—"), row["status"], *delta, warp, detail]) + " |")
    if "error" in report:
        lines.extend(["", report["error"]])
    return "\n".join(lines) + "\n"


def main(args=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pack", required=True, type=Path)
    parser.add_argument("--drawn", type=Path)
    parser.add_argument("--hashes", nargs="+", default=[])
    parser.add_argument("--stage", action="append", choices=STAGES, help="repeatable, default pixel and compute")
    parser.add_argument("--form", type=int, default=0)
    parser.add_argument("--limit", type=int, help="most common shaders by drawn PSO record count")
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--candidates", type=Path, help="directory of <hash>.<stage>.dxil")
    source.add_argument("--candidate-pack", type=Path)
    source.add_argument("--self-check", action="store_true", help="run the same DXIL independently on both sides")
    parser.add_argument("--static-only", action="store_true", help="validate and reflect without opening any device")
    parser.add_argument("--dxc", type=Path, default=Path(os.getenv("DXC") or shutil.which("dxc") or SDK / "dxc.exe"))
    parser.add_argument("--runner", type=Path, help="prebuilt ssa-diff-runner.exe")
    parser.add_argument("--out", type=Path, required=True, help="report directory")
    opts = parser.parse_args(args)
    report = {"mode": "Self-check" if opts.self_check else "Candidate comparison",
              "execution": "Static only" if opts.static_only else "WARP",
              "selected": 0, "results": []}
    try:
        verify(opts, report)
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        report["error"] = str(error)
    count = report["passed"] = sum(row["status"] == "PASS" for row in report["results"])
    ok = count > 0 and count == report["selected"] and "error" not in report
    report["status"] = "PASS" if ok else "FAIL"
    opts.out.mkdir(parents=True, exist_ok=True)
    (opts.out / "report.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    (opts.out / "report.md").write_text(markdown(report), encoding="utf-8")
    print(f"{report['status']} {count}/{report['selected']} ({report['mode']}, {report['execution']}) {opts.out}")
    if "error" in report:
        print(report["error"], file=sys.stderr)
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
