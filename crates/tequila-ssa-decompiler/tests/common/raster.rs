//! A rasteriser on the processor: the picture a clean vertex or mesh program
//! and a clean pixel program make together. One sample, no clipping; a
//! triangle covers a pixel whose centre is inside it.

use crate::run::{Memory, Shaded, shade};
use tequila_ssa_decompiler::clean::*;

/// The picture is this many pixels wide and high.
pub const SIZE: usize = 16;

/// What a draw leaves: each target by pixel, then the depth.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub targets: Vec<Vec<[u32; 4]>>,
    pub depth: Vec<f32>,
}

/// The triangles that come to the rasteriser.
struct Triangle {
    /// By parameter of the program in front, the values of the three vertices.
    outputs: Vec<[[u32; 4]; 3]>,
    primitives: Vec<[u32; 4]>,
}

/// The targets start as `clear`, the depth as 1; it is tested for less.
pub fn draw(front: &Clean, pixel: &Clean, vertices: usize, clear: [f32; 4], memory: &mut [Memory; 2]) -> Picture {
    let targets = pixel.interface.outputs.iter().filter(|a| a.semantic == Semantic::Target);
    let targets = targets.map(|a| vec![clear.map(|c| if a.ty.scalar.is_float() { c.to_bits() } else { c as u32 }); SIZE * SIZE]);
    let mut picture = Picture { targets: targets.collect(), depth: vec![1.0; SIZE * SIZE] };
    for (n, t) in triangles(front, vertices, &mut memory[0]).iter().enumerate() {
        one(front, pixel, t, n as u32, &mut memory[1], &mut picture);
    }
    picture
}

fn triangles(front: &Clean, vertices: usize, memory: &mut Memory) -> Vec<Triangle> {
    if let Stage::Mesh { threads, .. } = front.stage {
        let made = shade(front, threads.iter().product::<u32>() as usize, Shaded::default(), memory).unwrap();
        let [_, count] = made.counts;
        return (0..count as usize)
            .map(|n| Triangle {
                outputs: made.outputs.iter().map(|o| made.triangles[n].map(|v| o[v as usize])).collect(),
                primitives: made.primitives.iter().map(|p| p[n]).collect(),
            })
            .collect();
    }
    let ids: Vec<[u32; 4]> = (0..vertices as u32).map(|n| [n, 0, 0, 0]).collect();
    let inputs = front.interface.inputs.iter().map(|a| match a.semantic {
        Semantic::VertexId => ids.clone(),
        Semantic::InstanceId => vec![[0; 4]; vertices],
        _ => panic!("a vertex buffer"),
    });
    let made = shade(front, vertices, Shaded { inputs: inputs.collect(), ..Shaded::default() }, memory).unwrap();
    (0..vertices / 3)
        .map(|n| Triangle {
            outputs: made.outputs.iter().map(|o| [0, 1, 2].map(|k| o[3 * n + k])).collect(),
            primitives: vec![],
        })
        .collect()
}

fn one(front: &Clean, pixel: &Clean, t: &Triangle, number: u32, memory: &mut Memory, picture: &mut Picture) {
    let position = front.interface.outputs.iter().position(|a| a.semantic == Semantic::Position).unwrap();
    let at = t.outputs[position].map(|v| v.map(f32::from_bits).map(f64::from));
    let half = SIZE as f64 / 2.0;
    let place = at.map(|[x, y, _, w]| [(x / w + 1.0) * half, (1.0 - y / w) * half]);
    let cross = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    let area = cross(place[0], place[1], place[2]);
    if area == 0.0 {
        return;
    }
    // On the screen, where y goes down, clockwise is a positive area.
    let front_face = area > 0.0;
    let weights = |x: f64, y: f64| {
        let c = [x, y];
        [cross(place[1], place[2], c), cross(place[2], place[0], c), cross(place[0], place[1], c)].map(|e| e / area)
    };
    for quad in 0..SIZE * SIZE / 4 {
        let (left, top) = (2 * (quad % (SIZE / 2)), 2 * (quad / (SIZE / 2)));
        let pixels = [(left, top), (left + 1, top), (left, top + 1), (left + 1, top + 1)];
        let weight = pixels.map(|(x, y)| weights(x as f64 + 0.5, y as f64 + 0.5));
        let live: Vec<bool> = weight.iter().map(|w| w.iter().all(|&w| w > 0.0)).collect();
        if !live.contains(&true) {
            continue;
        }
        let mut given = Shaded { live, ..Shaded::default() };
        for a in &pixel.interface.inputs {
            let same = |b: &Parameter| b.semantic == a.semantic && b.index == a.index;
            let corners = front.interface.outputs.iter().position(same).map(|n| t.outputs[n]);
            let corners = corners.or_else(|| front.interface.primitives.iter().position(same).map(|n| [t.primitives[n]; 3]));
            let lanes = (0..4).map(|lane| {
                let (w, (x, y)) = (weight[lane], pixels[lane]);
                let over: f64 = (0..3).map(|k| w[k] / at[k][3]).sum();
                let real = [0, 1, 2].map(|k| w[k] / at[k][3] / over);
                match (&a.semantic, corners) {
                    (Semantic::Position, _) => {
                        let z: f64 = (0..3).map(|k| w[k] * at[k][2] / at[k][3]).sum();
                        [x as f64 + 0.5, y as f64 + 0.5, z, 1.0 / over].map(|v| (v as f32).to_bits())
                    }
                    (Semantic::FrontFace, _) => [front_face.into(), 0, 0, 0],
                    (Semantic::SampleIndex, _) => [0; 4],
                    (Semantic::Coverage, _) => [given.live[lane].into(), 0, 0, 0],
                    (Semantic::PrimitiveId, None) => [number, 0, 0, 0],
                    (Semantic::Barycentrics, _) => {
                        let w = if matches!(a.interpolation, Interpolation::Smooth { perspective: false, .. }) { w } else { real };
                        [w[0], w[1], w[2], 0.0].map(|v| (v as f32).to_bits())
                    }
                    (_, Some(corners)) => match a.interpolation {
                        Interpolation::Smooth { perspective, .. } => std::array::from_fn(|n| {
                            let w = if perspective { real } else { w };
                            // Halves of a parameter are interpolated as such.
                            let of = |v: u32| {
                                if a.ty.scalar == Scalar::F16 { crate::compute::from_half(v) } else { f32::from_bits(v).into() }
                            };
                            let sum: f64 = (0..3).map(|k| w[k] * of(corners[k][n])).sum();
                            if a.ty.scalar == Scalar::F16 { crate::compute::to_half(sum) } else { (sum as f32).to_bits() }
                        }),
                        _ => corners[0],
                    },
                    _ => panic!("nobody writes {a:?}"),
                }
            });
            given.inputs.push(lanes.collect());
            given.corners.push(vec![corners.unwrap_or_default(); 4]);
        }
        let depth_in: Vec<f32> = weight.iter().map(|w| (0..3).map(|k| w[k] * at[k][2] / at[k][3]).sum::<f64>() as f32).collect();
        let made = shade(pixel, 4, given, memory).unwrap();
        let output = |what: &dyn Fn(&Semantic) -> bool, lane: usize| {
            pixel.interface.outputs.iter().position(|a| what(&a.semantic)).map(|n| made.outputs[n][lane][0])
        };
        for lane in (0..4).filter(|&lane| made.live[lane]) {
            let (x, y) = pixels[lane];
            let to = y * SIZE + x;
            let (own, writes) = (depth_in[lane], |what| output(&|s| *s == what, lane).map(f32::from_bits));
            // A bound that a program breaks holds all the same.
            let farther = writes(Semantic::DepthGreaterEqual).map(|d| d.max(own));
            let nearer = writes(Semantic::DepthLessEqual).map(|d| d.min(own));
            let depth = writes(Semantic::Depth).or(farther).or(nearer).unwrap_or(own);
            let covered = output(&|s| *s == Semantic::Coverage, lane).is_none_or(|mask| mask & 1 != 0);
            if !covered || depth >= picture.depth[to] {
                continue;
            }
            picture.depth[to] = depth;
            for (n, a) in pixel.interface.outputs.iter().enumerate().filter(|(_, a)| a.semantic == Semantic::Target) {
                // A target of four floats: what the program leaves out is not
                // compared.
                let value = made.outputs[n][lane];
                let of = |v: u32| if a.ty.scalar == Scalar::F16 { (crate::compute::from_half(v) as f32).to_bits() } else { v };
                picture.targets[a.index as usize][to] = value.map(of);
            }
        }
    }
}
