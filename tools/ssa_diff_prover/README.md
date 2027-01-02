# Offline DXIL differential verification

Run from the repository root on x64 Windows with Python 3.10+, stable Rust (MSVC),
D3D12 WARP and a Windows SDK containing `dxc.exe`, `dxcompiler.dll` and `dxil.dll`
in one directory. Set `DXC` or pass `--dxc` for a specific executable. The default
uses PATH and then SDK 10.0.26100.0. Cargo builds the independent, locked release
crate on first use. Cache its dependencies before working offline or pass
`--runner PATH` to use an existing release binary.

Only the offline command runs this code. It neither launches the game nor changes
the renderer. The sole device path calls `EnumWarpAdapter`, requires the software
flag and passes that adapter to `D3D12CreateDevice`. There is no hardware fallback.
`--static-only` opens no D3D12 device.

## Compare a shader change

Set `$pack`, `$drawn`, `$candidates` and `$reports` to local paths. The candidate
directory contains compiled `<16-digit-hash>.<stage>.dxil` files. The examples below
use two programs present in the v071 capture.

```powershell
$tool = 'tools/ssa_diff_prover'
$env:DXC = 'C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\dxc.exe'
New-Item -ItemType Directory -Force $candidates | Out-Null
& $env:DXC -T cs_6_6 -E main -Fo "$candidates/1284e5cc4106687f.compute.dxil" "$tool/examples/1284e5cc4106687f.compute.hlsl"
& $env:DXC -T ps_6_6 -E main -Fo "$candidates/8653e7e2dc1e88dc.pixel.dxil" "$tool/examples/8653e7e2dc1e88dc.pixel.hlsl"
python "$tool/prove.py" --pack $pack --drawn $drawn --hashes 1284e5cc4106687f 8653e7e2dc1e88dc --candidates $candidates --out "$reports/pair"
```

For a decompiler PR use its own output directory, or replace `--candidates DIR`
with `--candidate-pack FILE` to match entries by hash, stage and form. A missing
candidate fails. Run separate static and numerical checks as needed.

```powershell
python "$tool/prove.py" --pack $pack --drawn $drawn --limit 50 --candidate-pack $rebuilt --static-only --out "$reports/static"
python "$tool/prove.py" --pack $pack --drawn $drawn --hashes 1284e5cc4106687f 00d4f202d66cb20d 8653e7e2dc1e88dc 1f32b2302bce7ce4 ac0a990d1e4100f9 d6cb1d3aba5b7971 --self-check --out "$reports/smoke"
```

`--self-check` runs identical code with independent resources. It exercises the
harness and is labeled separately from candidate comparisons.

## Selection and verdict

- The baseline mapping reads the HUSTLER2 index and slices only selected programs
  after their binding records. Form 0 is literal. Select another with `--form`.
  There is no runtime replacement or fallback to another form.
- Supply `--drawn`, `--hashes` or both for their intersection. The HPCDRAW1
  reader verifies record checksums, honors quad masks and skips recency lists.
  `--limit N` ranks by number of referencing pipeline descriptions, with ties
  broken by key. These counts do not measure frame frequency. A hash list cannot
  be truncated by a limit. Default stages are pixel and compute. Repeat
  `--stage` for explicit choices including vertex, mesh and quad-mask-pixel.
- Every pair runs in a separate process with a 30-second timeout. SDK 26100
  rejects `dxc -validate`, so the runner uses `dxil.dll`'s `IDxcValidator::Validate`
  and checks the operation status. DXC reflects both containers, including
  stripped pack programs. The gate compares the serialized RTS0 digest and
  presence, stage, I/O semantics, thread dimensions, direct heap flags and
  sorted resource descriptions including class, register, space and count.
  Absent RTS0 on both sides means only the reflected interface is available.
- Reports include candidate-minus-baseline deltas for DXIL instructions,
  DXC `TempRegisterCount`, SSA definitions and barrier calls. Instructions are
  counted from DXC disassembly because pack entries can lack STAT. DXC often
  returns zero for temporaries. SSA definitions provide a separate count.
  Neither measures physical hardware registers. Deltas are informational.
- WARP dispatches 2×2×1 groups or draws a full-screen triangle into a 64×64
  float target. Two input patterns use initialized constants, buffers and
  textures, with fresh output sentinels. Every UAV and color word is compared
  bitwise, including signed zero and NaN payloads. The JSON gives changed-word
  counts, mismatch counts and the first differing word per trial. A pair with
  no observable writes across both trials fails.
- Supported fixtures include bounded CBVs, raw buffers, 32-bit typed buffers
  and 2D textures with one, two or four channels, and point-clamp samplers.
  Pixel inputs may use SV_Position and TEXCOORD0 with one float SV_Target0
  output. The fixture synthesizes a root table and static samplers. Direct
  heap indexing, arbitrary embedded root layouts, structured buffers, depth-only
  passes and multiple render targets can require application-specific fixtures.
  Unsupported execution fails the numerical run. Use a separately labeled
  static run for those programs.
- Exit 0 requires a nonempty passing selection. Invalid inputs, missing shaders,
  tool failures and differences produce exit 1 and details in `report.json`
  and `report.md` under `--out`. Each run replaces those two reports. Use
  distinct directories for different checks. A pass covers only the selected
  programs, interfaces and tested inputs. It cannot establish equivalence on
  all data, thread schedules or drivers.

## Targeted tests

```powershell
cargo test --release --locked --manifest-path "$tool/Cargo.toml" -- --test-threads=1
cargo build --release --locked --manifest-path "$tool/Cargo.toml"
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "$tool/target" }
$env:SSA_DIFF_RUNNER = "$target/release/ssa-diff-runner.exe"
python -B "$tool/test_prover.py" -v
```

Without `SSA_DIFF_RUNNER` the Python suite runs only the portable format and
report tests. The Windows cases compile temporary shaders and test validation,
binding and root drift, numerical regressions, barriers, missing candidates and
unobservable output.
