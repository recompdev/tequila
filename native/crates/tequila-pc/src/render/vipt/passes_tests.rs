//! The passes of the picture's light, run on the card without a game: a street of boxes under lamps, lit for some frames until what the passes keep has
//! settled. Then each pass runs on the very same memory twice, as it is made from the sources of another commit and from those here, and both what it
//! leaves there and how long it takes are held beside each other.
//!
//! `cargo test -p tequila-pc --lib vipt::passes_tests -- --ignored --nocapture`, and if wanted:
//! `TEQUILA_VIPT_BEFORE` a commit or a folder of sources ([`BASE`]), `TEQUILA_VIPT_AFTER` a folder in the place of this crate's, `TEQUILA_VIPT_SIZE`
//! (1707x960), `TEQUILA_VIPT_PROFILE` 0 to 3, `TEQUILA_VIPT_PASSES` a few names, `TEQUILA_VIPT_TURNS` how often each is timed.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use super::super::testgpu::{Gpu, committed};
use super::settings::{self, PROFILES};
use super::tracer::{self, root};
use super::world;

/// The last commit before the passes were worked over.
const BASE: &str = "3418bdefa";
/// What the memory is compared by: places of `shared.hlsli`, in their order there.
const PLACES: [&str; 23] = [
    "0", "OFF_FG", "OFF_LIGHT", "OFF_GLOW", "OFF_THRU", "OFF_SUN", "OFF_LEAF", "OFF_FOG", "OFF_GRID", "OFF_PATHS", "OFF_ENDS", "OFF_HELD", "OFF_CACHE", "OFF_RAYS",
    "OFF_STUFF", "OFF_HINT", "OFF_HINT_NEW", "OFF_HINTED", "OFF_HINT_CUT", "OFF_SEEN", "OFF_EVEN", "OFF_READY", "OFF_FIT",
];

#[derive(Clone, Copy)]
enum Groups {
    Of([u32; 3]),
    Picture,
    /// It counts the groups of the next ones.
    Counts,
    /// As many as were counted there.
    Counted(u64),
}
use Groups::{Counted, Counts, Of, Picture};

/// The rays' own passes, for those of the cells and then for those of the picture.
const RAYS: [(&str, Groups); 8] = [
    ("tally", Counts),
    ("shoot", Counted(0)),
    ("shade", Counted(48)),
    ("tallyMore", Counts),
    ("shadeHeavy", Counted(64)),
    ("tallyMore", Counts),
    ("leafSun", Counted(16)),
    ("goOn", Counted(32)),
];

/// Every pass, in the order of `Steps::paths`.
fn passes() -> Vec<(&'static str, &'static str, Groups)> {
    let mut all = Vec::new();
    let mut put = |whose, some: &[(&'static str, Groups)]| all.extend(some.iter().map(|&(name, groups)| (whose, name, groups)));
    let cells = Of([64, 32, 1]);
    put("", &[("settings", Of([1; 3])), ("ready", Of([1; 3])), ("hints", Of([256, 64, 1])), ("grid", Of([6, 72, 1]))]);
    put("cells", &[("cellsFind", Of([8192, 1, 1])), ("cellsAim", cells)]);
    put("cells", &RAYS);
    put("cells", &[("cellsSettle", cells), ("tallyNone", Of([1; 3]))]);
    put("picture", &[("aim", Picture)]);
    let mut picture_rays = RAYS;
    picture_rays[1].0 = "shootPic";
    put("picture", &picture_rays);
    put("picture", &[("settle", Picture), ("choose", Picture), ("look", Picture), ("mix", Picture), ("evenFind", Picture), ("even", Picture), ("skin", Picture)]);
    put("haze", &[("fog", Of([16, 9, 6]))]);
    all
}

/// These hand over what only they read, each version where it likes: they are run one after the other and compared behind the last.
const TOGETHER: [&str; 4] = ["mix", "evenFind", "even", "skin"];

// ---- Programs from sources -------------------------------------------------------------------------------------------------------------------

fn dxc() -> Option<PathBuf> {
    if let Some(named) = std::env::var_os("DXC").filter(|v| !v.is_empty()) {
        return Some(named.into());
    }
    let kits = PathBuf::from(std::env::var_os("ProgramFiles(x86)")?).join(r"Windows Kits\10\bin");
    std::fs::read_dir(kits).ok()?.flatten().map(|kit| kit.path().join(r"x64\dxc.exe")).filter(|p| p.is_file()).max()
}

/// The sources of a folder, or as they were in a commit.
fn sources(of: &str, to: &Path) -> PathBuf {
    if Path::new(of).is_dir() {
        return of.into();
    }
    let git = |args: &[&str]| {
        let said = Command::new("git").current_dir(env!("CARGO_MANIFEST_DIR")).args(args).output().expect("git");
        assert!(said.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&said.stderr));
        said.stdout
    };
    std::fs::create_dir_all(to).unwrap();
    for name in String::from_utf8(git(&["ls-tree", "--name-only", of, "shaders/vipt/"])).unwrap().lines() {
        std::fs::write(to.join(Path::new(name).file_name().unwrap()), git(&["show", &format!("{of}:./{name}")])).unwrap();
    }
    to.into()
}

/// (The options are those of `build_vipt.rs`.)
fn compile(from: &Path, file: &Path, entry: &str, more: &[&str], level: usize, to: &Path) -> Vec<u8> {
    let size: &[&str] = [&[][..], &["-DWIDE"], &["-DLARGE"], &["-DUHD"]][level];
    let mut call = Command::new(dxc().expect("a compiler"));
    call.args(["-T", "cs_6_6", "-O3", "-Ges", "-HV", "2021", "-E", entry, "-I"]).arg(from).args(more).args(size).arg("-Fo").arg(to).arg(file);
    let said = call.output().unwrap();
    assert!(said.status.success(), "{entry}: {}", String::from_utf8_lossy(&said.stderr));
    std::fs::read(to).unwrap()
}

fn programs(from: &Path, level: usize, to: &Path) -> HashMap<&'static str, Vec<u8>> {
    std::fs::create_dir_all(to).unwrap();
    let mut names: Vec<_> = passes().iter().map(|p| p.1).collect();
    names.sort_unstable();
    names.dedup();
    let specialized = std::fs::read_to_string(from.join("stages.hlsl")).unwrap().contains("#ifndef NO_CELL");
    let one = |name: &'static str| {
        let file = match name {
            "settings" | "ready" | "grid" => "trace.hlsl",
            "cellsFind" | "skin" | "fog" => "path.hlsl",
            _ => "stages.hlsl",
        };
        let more: &[&str] = match name {
            "shoot" => &["-DSHOOT"],
            "shootPic" if specialized => &["-DSHOOT", "-DNO_CELL", "-DONE_WALK"],
            "shade" => &["-DLIGHT_ONES"],
            "shadeHeavy" => &["-DHEAVY"],
            "goOn" => &["-DGOING"],
            _ => &[],
        };
        let entry = if name == "shootPic" { "shoot" } else { name };
        (name, compile(from, &from.join(file), entry, more, level, &to.join(format!("{name}.dxil"))))
    };
    std::thread::scope(|s| {
        let all: Vec<_> = names.iter().map(|&name| s.spawn(move || one(name))).collect();
        all.into_iter().map(|t| t.join().unwrap()).collect()
    })
}

// ---- What the picture shows ------------------------------------------------------------------------------------------------------------------

type V3 = [f32; 3];
fn add(a: V3, b: V3, k: f32) -> V3 {
    [a[0] + b[0] * k, a[1] + b[1] * k, a[2] + b[2] * k]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn unit(a: V3) -> V3 {
    add([0.0; 3], a, 1.0 / dot(a, a).sqrt())
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
/// Numbers that are the same each time.
struct Dice(u32);
impl Dice {
    fn roll(&mut self, from: f32, to: f32) -> f32 {
        self.0 = (self.0 ^ (self.0 >> 15)).wrapping_mul(0x9e37_79b1).wrapping_add(0x7feb_352d);
        from + (to - from) * ((self.0 >> 8) as f32 / 16_777_216.0)
    }
}
fn half(v: f32) -> u32 {
    let b = v.to_bits();
    let (sign, e, m) = ((b >> 16) & 0x8000, ((b >> 23) & 255) as i32 - 112, (b >> 13) & 1023);
    if e <= 0 { sign } else { sign | (e as u32) << 10 | m }
}
fn halves(a: f32, b: f32) -> u32 {
    half(a) | half(b) << 16
}
fn pack_normal(n: V3) -> u32 {
    let n = add([0.0; 3], n, 1.0 / (n[0].abs() + n[1].abs() + n[2].abs()));
    let s = |v: f32| if v >= 0.0 { 1.0 } else { -1.0 };
    let e = if n[2] < 0.0 { [(1.0 - n[1].abs()) * s(n[0]), (1.0 - n[0].abs()) * s(n[1])] } else { [n[0], n[1]] };
    let q = e.map(|v| ((v * 0.5 + 0.5).clamp(0.0, 1.0) * 65535.0).round() as u32);
    q[0] | q[1] << 16
}

/// The camera's place in the world. (Far from its middle, as the game's is.)
const EYE: V3 = [-1410.5, 620.25, 21.7];
/// What it looks along: to the right, up, ahead.
fn view([w, h]: [u32; 2]) -> [V3; 3] {
    const TALL: f32 = 0.62;
    let ahead = unit([0.25, 1.0, -0.06]);
    let right = unit(cross(ahead, [0.0, 0.0, 1.0]));
    [add([0.0; 3], right, TALL * w as f32 / h as f32), add([0.0; 3], cross(right, ahead), TALL), ahead]
}

/// Boxes, from the camera: the ground, two rows of houses with things before them, a roof over a part of the street.
fn boxes() -> Vec<[V3; 2]> {
    let mut dice = Dice(7);
    let mut all = vec![[[-300.0, -40.0, -3.0], [300.0, 500.0, -1.7]], [[-6.0, 14.0, 3.2], [7.0, 24.0, 3.5]], [[-6.2, 14.0, -1.7], [-5.8, 14.4, 3.2]]];
    for row in 0..22 {
        let y = -20.0 + 18.0 * row as f32;
        for side in [-1.0f32, 1.0] {
            let (near, deep, tall, long) = (dice.roll(8.0, 12.0), dice.roll(8.0, 15.0), dice.roll(5.0, 40.0), dice.roll(12.0, 17.5));
            let x = [side * near, side * (near + deep)];
            all.push([[x[0].min(x[1]), y, -1.7], [x[0].max(x[1]), y + long, tall]]);
            for _ in 0..12 {
                let at = [side * dice.roll(1.0, near), y + dice.roll(0.0, 18.0), dice.roll(-1.7, 2.5)];
                let size = [dice.roll(0.05, 0.8), dice.roll(0.05, 0.8), dice.roll(0.05, 1.2)];
                let low = if at[2] < 0.8 { -1.7 } else { at[2] };
                all.push([[at[0], at[1], low], [at[0] + size[0], at[1] + size[1], low + size[2]]]);
            }
        }
    }
    all
}

/// Their triangles, each with its face outwards.
fn triangles(boxes: &[[V3; 2]]) -> Vec<V3> {
    let mut all = Vec::new();
    for b in boxes {
        for (axis, side) in [(0, 0), (0, 1), (1, 0), (1, 1), (2, 0), (2, 1)] {
            let (along, beside) = ((axis + 1) % 3, (axis + 2) % 3);
            let corner = |u: usize, v: usize| {
                let mut p = [0.0; 3];
                (p[axis], p[along], p[beside]) = (b[side][axis], b[u][along], b[v][beside]);
                p
            };
            let [a, b, c, d] = [corner(0, 0), corner(1, 0), corner(1, 1), corner(0, 1)];
            all.extend(if side == 1 { [a, b, c, a, c, d] } else { [a, c, b, a, d, c] });
        }
    }
    all
}

/// What the engine's passes say of one pixel: its surface (`OFF_FG`), what of it is woven or thin (`OFF_STUFF`, without the frame), what the sun's pass
/// knows of it (`OFF_SUN`).
type Shown = ([u32; 4], u32, u32);
fn shown(boxes: &[[V3; 2]], d: V3) -> Shown {
    let (mut z, mut met, mut n) = (f32::MAX, 0, [0.0; 3]);
    for (k, b) in boxes.iter().enumerate() {
        let (mut from, mut to, mut axis) = (0.0f32, z, 0);
        for a in 0..3 {
            let t = [b[0][a] / d[a], b[1][a] / d[a]];
            let first = t[0].min(t[1]);
            if first > from {
                (from, axis) = (first, a);
            }
            to = to.min(t[0].max(t[1]));
        }
        if from > 0.0 && from < to {
            (z, met, n) = (from, k, [0.0; 3]);
            n[axis] = -d[axis].signum();
        }
    }
    if z == f32::MAX {
        return ([0; 4], 0, 0);
    }
    // A little relief, and of each sort of surface some: dull ones, ones that shine, paint under varnish, thin and leafy ones, woven ones, people.
    let p = add([0.0; 3], d, z);
    let relief = [(p[0] * 9.0).sin() * 0.06, (p[1] * 11.0).sin() * 0.06, (p[2] * 13.0).sin() * 0.06];
    let n = pack_normal(unit(add(n, relief, 1.0)));
    let sort = (met * 7 + 3) % 16;
    let coat = if sort == 1 { 1 << 31 | 15 << 24 } else { 0 };
    let stuff = match sort {
        2 => 40 << 26 | 32 << 16,
        3 => 30 << 26 | 32 << 16 | 9,
        4 => 48 << 16 | 0x80c0,
        _ => 0,
    };
    let sun = match sort {
        5 if z < 40.0 => 0xe000_0000,
        6 => 0x8000_0000,
        _ => 0xa000_0000,
    };
    ([z.to_bits(), n, [90, 60, 20, 110, 70, 35, 100, 120][met % 8] | 0x80_0800 << 8, 0x00e0_8080 | coat], stuff, sun | u32::from(met % 3 == 0))
}
fn picture(boxes: &[[V3; 2]], size @ [w, h]: [u32; 2]) -> Vec<Shown> {
    let [x, y, f] = view(size);
    let pixel = |i: u32| {
        let at = [((i % w) as f32 + 0.5) / w as f32 * 2.0 - 1.0, 1.0 - ((i / w) as f32 + 0.5) / h as f32 * 2.0];
        shown(boxes, add(add(f, x, at[0]), y, at[1]))
    };
    const THREADS: u32 = 8;
    std::thread::scope(|s| {
        let part = |t| h * t / THREADS * w..h * (t + 1) / THREADS * w;
        let all: Vec<_> = (0..THREADS).map(|t| s.spawn(move || part(t).map(pixel).collect::<Vec<_>>())).collect();
        all.into_iter().flat_map(|t| t.join().unwrap()).collect()
    })
}

/// The lamps of the street as "lampKeep" writes them: bulbs, spots that shine against their axis, tubes.
fn lamps() -> Vec<[u32; 24]> {
    let mut dice = Dice(99);
    let f = f32::to_bits;
    let mut one = |i: u32| {
        let side = if i & 1 == 0 { -1.0 } else { 1.0 };
        let at = [side * dice.roll(2.0, 7.5), 2.0 + 1.3 * i as f32 + dice.roll(0.0, 2.0), dice.roll(1.0, 5.0)];
        let (reach, strong, kind) = (dice.roll(6.0, 25.0), dice.roll(2.0, 30.0), i % 3);
        let rgb = [strong, strong * dice.roll(0.5, 1.0), strong * dice.roll(0.2, 1.0)];
        let axis = if kind == 2 { [0.0, 1.0, 0.0] } else { [0.0, 0.0, 1.0] };
        let bright = rgb[0] * 0.2126 + rgb[1] * 0.7152 + rgb[2] * 0.0722;
        let mut l = [0u32; 24];
        l[..4].copy_from_slice(&[f(at[0]), f(at[1]), f(at[2]), f(1.0 / (reach * reach))]);
        l[4..8].copy_from_slice(&[f(rgb[0]), f(rgb[1]), f(rgb[2]), kind]);
        l[8..12].copy_from_slice(&[f(axis[0]), f(axis[1]), f(axis[2]), f(1.0)]);
        l[12..16].copy_from_slice(&[f(1.0), 0, halves(2.0, -1.0), 0]);
        l[16..20].copy_from_slice(&[halves(0.05, if kind == 2 { 1.2 } else { 0.05 }), 0, i, 0]);
        l[20..24].copy_from_slice(&[f(1.0), 0, 0, f(bright)]);
        l
    };
    (0..120).map(&mut one).collect()
}

// ---- The card --------------------------------------------------------------------------------------------------------------------------------

fn bytes<T: Copy>(v: &[T]) -> &[u8] {
    // SAFETY: words and floats without gaps, looked at as bytes.
    unsafe { std::slice::from_raw_parts(v.as_ptr().cast(), size_of_val(v)) }
}
fn of_words(b: &[u8]) -> Vec<u32> {
    b.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect()
}

fn built(gpu: &Gpu, inputs: D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS) -> ID3D12Resource {
    let device: ID3D12Device5 = gpu.device.cast().unwrap();
    let mut sizes = D3D12_RAYTRACING_ACCELERATION_STRUCTURE_PREBUILD_INFO::default();
    // SAFETY: descriptions of the caller's, whose memory lives until the card is through with them.
    unsafe {
        device.GetRaytracingAccelerationStructurePrebuildInfo(&inputs, &mut sizes);
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: sizes.ResultDataMaxSizeInBytes,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
            ..Default::default()
        };
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let mut out: Option<ID3D12Resource> = None;
        gpu.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_RAYTRACING_ACCELERATION_STRUCTURE, None, &mut out).unwrap();
        let out = out.unwrap();
        let scratch = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, sizes.ScratchDataSizeInBytes.max(256), D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
        let desc = D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_DESC {
            DestAccelerationStructureData: out.GetGPUVirtualAddress(),
            Inputs: inputs,
            ScratchAccelerationStructureData: scratch.GetGPUVirtualAddress(),
            ..Default::default()
        };
        gpu.run(|list| list.BuildRaytracingAccelerationStructure(&desc, None));
        out
    }
}

/// The scene of the rays, from the camera, and what it stands on.
fn structures(gpu: &Gpu, corners: &[V3]) -> [ID3D12Resource; 2] {
    let upload = |data: &[u8]| {
        let to = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, data.len() as u64, D3D12_RESOURCE_FLAG_NONE);
        gpu.write_buffer(&to, 0, data);
        // SAFETY: a live buffer.
        let at = unsafe { to.GetGPUVirtualAddress() };
        (to, at)
    };
    let (_corners, at) = upload(bytes(corners));
    let geometry = D3D12_RAYTRACING_GEOMETRY_DESC {
        Type: D3D12_RAYTRACING_GEOMETRY_TYPE_TRIANGLES,
        Flags: D3D12_RAYTRACING_GEOMETRY_FLAG_OPAQUE,
        Anonymous: D3D12_RAYTRACING_GEOMETRY_DESC_0 {
            Triangles: D3D12_RAYTRACING_GEOMETRY_TRIANGLES_DESC {
                VertexFormat: DXGI_FORMAT_R32G32B32_FLOAT,
                VertexCount: corners.len() as u32,
                VertexBuffer: D3D12_GPU_VIRTUAL_ADDRESS_AND_STRIDE { StartAddress: at, StrideInBytes: 12 },
                ..Default::default()
            },
        },
    };
    let of = |kind, what| D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS {
        Type: kind,
        Flags: D3D12_RAYTRACING_ACCELERATION_STRUCTURE_BUILD_FLAG_PREFER_FAST_TRACE,
        NumDescs: 1,
        Anonymous: what,
        ..Default::default()
    };
    let low = built(gpu, of(D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_BOTTOM_LEVEL, D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { pGeometryDescs: &geometry }));
    let instance = D3D12_RAYTRACING_INSTANCE_DESC {
        Transform: [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.],
        // (All kinds but plain shapes that stand for others, 0x40.)
        _bitfield1: 0xbf00_0000,
        _bitfield2: 0,
        // SAFETY: a live buffer.
        AccelerationStructure: unsafe { low.GetGPUVirtualAddress() },
    };
    let (_instances, at) = upload(bytes(&[instance]));
    let top = built(gpu, of(D3D12_RAYTRACING_ACCELERATION_STRUCTURE_TYPE_TOP_LEVEL, D3D12_BUILD_RAYTRACING_ACCELERATION_STRUCTURE_INPUTS_0 { InstanceDescs: at }));
    [top, low]
}

/// "places" writes where those of `shared.hlsli` are; "differ" counts by place how many words of two memories differ, and where the first is;
/// "differAfter" the same of what anybody reads behind [`TOGETHER`]: no rays, and what a pixel holds only where it is marked as somebody's; "rays"
/// compares what "aim" gave each pixel, wherever in the row its rays lie, and how many there are in all.
const HELPER: &str = r#"
#include "shared.hlsli"
#define RS "UAV(u0), UAV(u1), UAV(u2)"
RWByteAddressBuffer a : register(u0);
RWByteAddressBuffer b : register(u1);
RWByteAddressBuffer o : register(u2);
static const uint P[23] = { PLACES };
[RootSignature(RS)] [numthreads(1, 1, 1)] void places()
{
    [unroll] for (uint i = 0; i < 23u; i++) o.Store(i * 4u, P[i]);
    o.Store4(92, uint4(OFF_END, OFF_LAMP, OFF_SLOT, OFF_FINE));
}
bool marked(uint i, uint side) { return (a.Load(pathAt(i, side) + 12u) & 0xfc7f0000u) == peopleMark(a.Load(0) - (side ^ (a.Load(0) & 1u))); }
void compare(uint at, bool after, bool shot = false)
{
    if (at >= OFF_END) return;
    uint4 v = a.Load4(at), w = b.Load4(at);
    // Misses have no barycentrics or instance. Compare the path words as
    // usual, but ignore unused held bytes only for misses on the written side.
    if (shot && at >= OFF_HELD && at < OFF_CACHE)
    {
        uint i = (at - OFF_HELD) / 8u, side = i / PIXELS;
        if (side == (a.Load(0) & 1u))
        {
            if (!a.Load(pathAt(i % PIXELS, side))) v.xy = w.xy;
            if (!a.Load(pathAt(i % PIXELS + 1u, side))) v.zw = w.zw;
        }
    }
    if (after && at >= OFF_RAYS + 64u && at < OFF_STUFF - 15u) return;
    if (after && at >= OFF_HELD && at < OFF_CACHE)
    {
        uint i = (at - OFF_HELD) / 8u, side = i / PIXELS;
        if (!marked(i % PIXELS, side)) v.xy = w.xy;
        if (!marked(i % PIXELS + 1u, side)) v.zw = w.zw;
    }
    uint n = (v.x != w.x ? 1u : 0u) + (v.y != w.y ? 1u : 0u) + (v.z != w.z ? 1u : 0u) + (v.w != w.w ? 1u : 0u), k = 0u;
    if (n == 0u) return;
    [unroll] for (uint i = 1; i < 23u; i++) if (at >= P[i]) k = i;
    o.InterlockedAdd(k * 4u, n);
    o.InterlockedMin(128u + k * 4u, at);
}
[RootSignature(RS)] [numthreads(64, 1, 1)] void differShot(uint3 g : SV_GroupID, uint l : SV_GroupIndex) { compare(((g.y * 32768u + g.x) * 64u + l) * 16u, false, true); }
[RootSignature(RS)] [numthreads(64, 1, 1)] void differ(uint3 g : SV_GroupID, uint l : SV_GroupIndex) { compare(((g.y * 32768u + g.x) * 64u + l) * 16u, false); }
[RootSignature(RS)] [numthreads(64, 1, 1)] void differAfter(uint3 g : SV_GroupID, uint l : SV_GroupIndex) { compare(((g.y * 32768u + g.x) * 64u + l) * 16u, true); }
[RootSignature(RS)] [numthreads(8, 8, 1)] void rays(uint3 id : SV_DispatchThreadID)
{
    uint2 full = a.Load2(16);
    if (any(id.xy >= full)) return;
    uint i = id.y * full.x + id.x, r = a.Load(OFF_THRU + i * 4u), s = b.Load(OFF_THRU + i * 4u), n = (r >> 24) & 15u;
    if (i == 0u && (a.Load(OFF_RAYS) != b.Load(OFF_RAYS) || any(a.Load4(OFF_RAYS + 24u) != b.Load4(OFF_RAYS + 24u)))) o.InterlockedAdd(0, 1u);
    if (!(asfloat(a.Load(OFF_FG + i * 16u)) > 0.0)) return;
    if (r >> 24 != s >> 24) { o.InterlockedAdd(4, 1u); return; }
    if (r == 0xff000000u) return;
    o.InterlockedAdd(8, n);
    [loop] for (uint k = 0; k < n; k++) if (any(a.Load2(rayAt((r & 0xffffffu) + k)) != b.Load2(rayAt((s & 0xffffffu) + k)))) o.InterlockedAdd(4, 1u);
}
"#;

struct Bench<'a> {
    gpu: &'a Gpu,
    signature: ID3D12RootSignature,
    heap: ID3D12DescriptorHeap,
    own_signature: ID3D12RootSignature,
    own: [ID3D12PipelineState; 5],
    world: ID3D12Resource,
    /// The memory as it was before a pass, and as one version of it left it.
    before: ID3D12Resource,
    left: ID3D12Resource,
    orders: ID3D12Resource,
    counts: ID3D12Resource,
    scenes: [ID3D12Resource; 2],
    pool: ID3D12Resource,
    instances: ID3D12Resource,
    shifts: ID3D12Resource,
    _records: ID3D12Resource,
    indirect: ID3D12CommandSignature,
    queries: ID3D12QueryHeap,
    times: ID3D12Resource,
    words: [u32; 16],
    groups: [u32; 2],
    bytes: u64,
}

impl Bench<'_> {
    fn copy(&self, l: &ID3D12GraphicsCommandList7, to: &ID3D12Resource, from: &ID3D12Resource) {
        tracer::all_is_seen(l);
        // SAFETY: both are as long.
        unsafe { l.CopyBufferRegion(to, 0, from, 0, self.bytes) };
        tracer::all_is_seen(l);
    }

    /// Runs one pass, on the memory as it was before if asked. How long it took, in microseconds.
    fn pass(&self, name: &str, groups: Groups, state: &ID3D12PipelineState, again: bool) -> f64 {
        let mut words = self.words;
        if name == "fog" {
            (words[0], words[11]) = (words[0].min(2), settings::HAZE.to_bits());
        }
        // SAFETY: everything named here lives as long as the bench, and the list is waited for.
        self.gpu.run(|l| unsafe {
            if again {
                self.copy(l, &self.world, &self.before);
            }
            tracer::all_is_seen(l);
            l.SetDescriptorHeaps(&[Some(self.heap.clone())]);
            l.SetComputeRootSignature(&self.signature);
            l.SetComputeRoot32BitConstants(root::WORDS, 16, words.as_ptr().cast(), 0);
            l.SetComputeRootUnorderedAccessView(root::WORLD, self.world.GetGPUVirtualAddress());
            l.SetComputeRootUnorderedAccessView(root::ORDERS, self.orders.GetGPUVirtualAddress());
            l.SetComputeRootUnorderedAccessView(root::POOL, self.pool.GetGPUVirtualAddress());
            l.SetComputeRootShaderResourceView(root::SHIFTS, self.shifts.GetGPUVirtualAddress());
            for i in 0..2 {
                l.SetComputeRootShaderResourceView(root::SCENES[i], self.scenes[0].GetGPUVirtualAddress());
                l.SetComputeRootUnorderedAccessView(root::INSTANCES[i], self.instances.GetGPUVirtualAddress());
            }
            l.SetPipelineState(state);
            l.EndQuery(&self.queries, D3D12_QUERY_TYPE_TIMESTAMP, 0);
            match groups {
                Of([x, y, z]) => l.Dispatch(x, y, z),
                Picture => l.Dispatch(self.groups[0], self.groups[1], 1),
                Counts => l.Dispatch(1, 1, 1),
                Counted(at) => l.ExecuteIndirect(&self.indirect, 1, &self.orders, at, None, 0),
            }
            tracer::all_is_seen(l);
            l.EndQuery(&self.queries, D3D12_QUERY_TYPE_TIMESTAMP, 1);
            l.ResolveQueryData(&self.queries, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &self.times, 0);
        });
        // SAFETY: two times the card wrote, which are there for the read.
        unsafe {
            let mut p = std::ptr::null_mut();
            self.times.Map(0, None, Some(&mut p)).unwrap();
            let [from, to] = p.cast::<[u64; 2]>().read();
            self.times.Unmap(0, None);
            to.wrapping_sub(from) as f64 / self.gpu.queue.GetTimestampFrequency().unwrap() as f64 * 1e6
        }
    }

    /// One of the helpers, on what was left and the memory as it is.
    fn helper(&self, which: usize, [x, y]: [u32; 2]) -> Vec<u32> {
        self.gpu.write_buffer(&self.counts, 0, bytes(&[[0u32; 32], [u32::MAX; 32]]));
        // SAFETY: as above.
        self.gpu.run(|l| unsafe {
            tracer::all_is_seen(l);
            l.SetComputeRootSignature(&self.own_signature);
            l.SetPipelineState(&self.own[which]);
            for (i, b) in [&self.left, &self.world, &self.counts].into_iter().enumerate() {
                l.SetComputeRootUnorderedAccessView(i as u32, b.GetGPUVirtualAddress());
            }
            l.Dispatch(x, y, 1);
            tracer::all_is_seen(l);
        });
        of_words(&self.gpu.read_buffer(&self.counts, 0, 256))
    }
}

fn pipeline(device: &ID3D12Device, signature: &ID3D12RootSignature, code: &[u8]) -> ID3D12PipelineState {
    let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
        pRootSignature: std::mem::ManuallyDrop::new(Some(signature.clone())),
        CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
        ..Default::default()
    };
    // SAFETY: a program and its signature, which live for the call. (The reference stays taken: this is a test.)
    unsafe { device.CreateComputePipelineState(&desc) }.expect("a pipeline")
}

fn bench<'a>(gpu: &'a Gpu, street: &[[V3; 2]], signed: [&[u8]; 2], helpers: &[Vec<u8>; 5], words: [u32; 16], groups: [u32; 2], length: u64) -> Bench<'a> {
    let device = &gpu.device;
    let buffer = |bytes: u64| committed(device, D3D12_HEAP_TYPE_DEFAULT, bytes, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
    let corners = triangles(street);
    let count = corners.len() as u32 / 3;
    // (One thing of one part: how many parts, where the triangles of each begin, then those.)
    let pool = buffer(12 + u64::from(count) * 36);
    gpu.write_buffer(&pool, 0, &[bytes(&[1u32, 0, count]), bytes(&corners)].concat());
    // (Records of materials that say nothing: all is of one grey.)
    let records = buffer(1 << 20);
    // SAFETY: plain creations, of things that live as long as the bench.
    unsafe {
        let desc = D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, NumDescriptors: 4, Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE, NodeMask: 0 };
        let heap: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&desc).unwrap();
        let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
        for i in 0..4 {
            let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: DXGI_FORMAT_R32_TYPELESS,
                ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Buffer: D3D12_BUFFER_SRV { NumElements: 1 << 18, Flags: D3D12_BUFFER_SRV_FLAG_RAW, ..Default::default() } },
            };
            device.CreateShaderResourceView(&records, Some(&desc), D3D12_CPU_DESCRIPTOR_HANDLE { ptr: heap.GetCPUDescriptorHandleForHeapStart().ptr + i * step });
        }
        let signature: ID3D12RootSignature = device.CreateRootSignature(0, signed[0]).unwrap();
        let own_signature: ID3D12RootSignature = device.CreateRootSignature(0, signed[1]).unwrap();
        let argument = D3D12_INDIRECT_ARGUMENT_DESC { Type: D3D12_INDIRECT_ARGUMENT_TYPE_DISPATCH, ..Default::default() };
        let (mut indirect, mut queries) = (None, None);
        device.CreateCommandSignature(&D3D12_COMMAND_SIGNATURE_DESC { ByteStride: 12, NumArgumentDescs: 1, pArgumentDescs: &argument, NodeMask: 0 }, None, &mut indirect).unwrap();
        device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut queries).unwrap();
        Bench {
            gpu,
            own: helpers.each_ref().map(|code| pipeline(device, &own_signature, code)),
            own_signature,
            signature,
            heap,
            world: buffer(length),
            before: buffer(length),
            left: buffer(length),
            orders: buffer(256),
            counts: buffer(256),
            scenes: structures(gpu, &corners),
            pool,
            instances: buffer(256),
            shifts: buffer(606_784 * 4),
            _records: records,
            indirect: indirect.unwrap(),
            queries: queries.unwrap(),
            times: committed(device, D3D12_HEAP_TYPE_READBACK, 16, D3D12_RESOURCE_FLAG_NONE),
            words,
            groups,
            bytes: length,
        }
    }
}

#[test]
#[ignore = "compiles the passes twice and wants a card that traces rays: minutes"]
fn the_passes_leave_what_they_left_before() {
    let Some(gpu) = Gpu::get() else { return };
    let set = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    let size = set("TEQUILA_VIPT_SIZE").map_or([1707, 960], |v| {
        let (w, h) = v.split_once('x').unwrap();
        [w.parse().unwrap(), h.parse().unwrap()]
    });
    let level = world::SIZES.iter().position(|most| world::pixels(size) <= *most).expect("a picture there is room for");
    let profile = &PROFILES[set("TEQUILA_VIPT_PROFILE").map_or(1, |v| v.parse().unwrap())];
    let only: Option<Vec<String>> = set("TEQUILA_VIPT_PASSES").map(|v| v.split(',').map(str::to_owned).collect());
    let turns: usize = set("TEQUILA_VIPT_TURNS").map_or(3, |v| v.parse().unwrap());

    let folder = std::env::temp_dir().join(format!("tequila-vipt-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let old = sources(&set("TEQUILA_VIPT_BEFORE").unwrap_or(BASE.into()), &folder.join("before"));
    let new = set("TEQUILA_VIPT_AFTER").map_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("shaders/vipt"), PathBuf::from);
    let codes = [programs(&old, level, &folder.join("0")), programs(&new, level, &folder.join("1"))];
    std::fs::write(folder.join("helper.hlsl"), HELPER).unwrap();
    let places = format!("-DPLACES={}", PLACES.join(","));
    let helpers = ["places", "differ", "rays", "differAfter", "differShot"].map(|entry| compile(&new, &folder.join("helper.hlsl"), entry, &[&places], level, &folder.join(format!("{entry}.dxil"))));

    let (street, lamps) = (boxes(), lamps());
    // (Without what is put right on top of them since: that is to change the light.)
    let words = settings::words(profile, false, false, 0);
    let bench = bench(&gpu, &street, [&codes[0]["settings"], &helpers[0]], &helpers, words, world::cover(size), world::size_for(world::SIZES[level]));
    let states = codes.each_ref().map(|all| all.iter().map(|(name, code)| (*name, pipeline(&gpu.device, &bench.signature, code))).collect::<HashMap<_, _>>());

    let at = bench.helper(0, [1, 1]);
    let place = |name: &str| u64::from(at[PLACES.iter().position(|p| *p == name).unwrap()]);
    let [end, lamp, slot, fine] = [at[23], at[24], at[25], at[26]].map(u64::from);
    assert_eq!(end, bench.bytes);
    let seen = picture(&street, size);
    println!("{} boxes, {} of {} pixels show one; profile {}", street.len(), seen.iter().filter(|s| s.0[0] != 0).count(), seen.len(), profile.name);
    let put = |to: u64, data: &[u8]| gpu.write_buffer(&bench.world, to, data);
    put(place("OFF_FG"), bytes(&seen.iter().map(|s| s.0).collect::<Vec<_>>()));
    put(place("OFF_SUN"), bytes(&seen.iter().map(|s| s.2).collect::<Vec<_>>()));
    put(lamp, bytes(&lamps));
    // (The sky: as bright all around, a little blue.)
    let sky = [halves(0.25, 0.35), halves(0.6, 1.0)];
    put(1024, bytes(&vec![sky; 32 * 32]));
    put(fine, bytes(&vec![sky; 256 * 256]));

    // What the engine's side writes before each frame.
    let f = f32::to_bits;
    let (eyes, sun) = (view(size), unit([0.5, 0.3, 0.8]));
    let begin = |tick: u32| {
        put(0, bytes(&[tick, 0x5054_3237]));
        put(16, bytes(&size));
        put(28, bytes(&[f(1.0), 1, 0]));
        put(48, bytes(&[f(sun[0]), f(sun[1]), f(sun[2]), 1, f(6.0), f(5.5), f(4.5), lamps.len() as u32, f(EYE[0]), f(EYE[1]), f(EYE[2]), tick]));
        let row = |v: V3, w: f32| [f(v[0]), f(v[1]), f(v[2]), f(w)];
        for to in [128, 224] {
            put(to, bytes(&[row(eyes[0], 1.0), row(eyes[1], 0.0), row(eyes[2], 0.0), row(EYE, 0.0)]));
        }
        put(896, bytes(&[1, size[0], size[1]]));
        // (The sun's pass came before the frame was counted.)
        put(slot + 1040, bytes(&[tick - 1]));
        put(place("OFF_STUFF"), bytes(&seen.iter().map(|s| if s.1 != 0 { s.1 | (tick & 7) << 23 } else { 0 }).collect::<Vec<_>>()));
    };
    const FIRST: u32 = 100;
    const WARM: u32 = 40;
    for tick in FIRST..FIRST + WARM {
        begin(tick);
        for (_, name, groups) in passes() {
            bench.pass(name, groups, &states[0][name], false);
        }
    }
    println!("rays, leaves, ways that go on, heavy ones of the last frame: {:?}", of_words(&gpu.read_buffer(&bench.world, place("OFF_RAYS"), 48)));
    begin(FIRST + WARM);

    let (mut sums, mut wrong) = ([0.0; 2], Vec::new());
    let mut rest = &passes()[..];
    while let Some(&(whose, name, groups)) = rest.first() {
        let many = if name == TOGETHER[0] { TOGETHER.len() } else { 1 };
        let (step, more) = rest.split_at(many);
        rest = more;
        // (All of a step, on the memory as it was: how long each took.)
        let run = |which: usize| step.iter().enumerate().map(|(i, (_, name, groups))| bench.pass(name, *groups, &states[which][name], i == 0)).collect::<Vec<_>>();
        gpu.run(|l| bench.copy(l, &bench.before, &bench.world));
        if !matches!(groups, Counts) && only.as_ref().is_none_or(|o| step.iter().any(|s| o.iter().any(|n| n == s.1))) {
            let mut times = [Vec::new(), Vec::new()];
            for turn in 0..turns {
                for which in [turn & 1, turn & 1 ^ 1] {
                    times[which].push(run(which));
                }
            }
            for (i, s) in step.iter().enumerate() {
                let [was, is] = times.each_ref().map(|all| {
                    let mut t: Vec<_> = all.iter().map(|t| t[i]).collect();
                    t.sort_by(f64::total_cmp);
                    t[t.len() / 2]
                });
                sums = [sums[0] + was, sums[1] + is];
                println!("{whose:7} {:11} {was:8.1} -> {is:8.1} us {:+6.1} %", s.1, (is / was - 1.0) * 100.0);
            }
            let differ = |other: usize| {
                run(0);
                gpu.run(|l| bench.copy(l, &bench.left, &bench.world));
                run(other);
                let helper = if many > 1 { 3 } else if matches!(name, "shoot" | "shootPic") { 4 } else { 1 };
                let n = bench.helper(helper, [32768, (bench.bytes / 1024 / 32768 + 1) as u32]);
                let all = PLACES.iter().enumerate().filter(|(i, _)| n[*i] != 0).map(|(i, p)| format!("{p}+{:#x} {}", n[32 + i] - at[i], n[i]));
                let rays = (name == "aim").then(|| bench.helper(2, bench.groups)[..3].to_vec());
                (all.collect::<Vec<_>>().join(", "), rays, n[..PLACES.len()].iter().sum::<u32>())
            };
            // (Some hand out places in a list, or cells of the cache, to whoever comes first: twice the same is not the same there, and another
            // version may be no further from it than that.)
            let (same, now) = (differ(0), differ(1));
            if !same.0.is_empty() || !now.0.is_empty() {
                println!("            the same twice: {} {:?}\n            before and now: {} {:?}", same.0, same.1, now.0, now.1);
            }
            if same.2 == 0 && now.2 != 0 || now.2 > 2 * same.2 + 1000 || now.1.is_some_and(|r| r[0] + r[1] != 0) {
                wrong.push(format!("{whose} {name}: {}", now.0));
            }
        }
        run(0);
    }
    println!("all {:.1} -> {:.1} us", sums[0], sums[1]);
    _ = std::fs::remove_dir_all(&folder);
    assert!(wrong.is_empty(), "{wrong:#?}");
}
