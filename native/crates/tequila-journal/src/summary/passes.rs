//! What each part of a frame costs the card (level 4), by what is done in it.
//!
//! The game's programs carry a name (`CS_BatchCullMeshlets_445ed429`: what was called, and a sum of the file it came from), which the journal writes beside
//! their number. What each is for goes by the words in it ([`WORDS`]), and those were checked against the part of the game's sources each program of that
//! name belongs to, which its files have as well. Journals from before that have only the number: those below are known from the work on them
//! (`native/docs/MAKING_THE_PACK.md`, "Second forms" and what is said there of the sun; `render/estimate.rs`, `ROLES`).
use std::collections::HashMap;

use super::{Part, Row, Summary, Witness};
use std::fmt::Write as _;

/// So many parts are told one by one.
const TOLD: usize = 25;

const REFLECTIONS: &str = "reflections by rays";
const SUN: &str = "shadows of the sun by rays";
const LAMPS: &str = "shadows of lamps by rays";
const LIGHT: &str = "light that comes from other surfaces";
const AIR: &str = "light in the air: fog, clouds, sky";
const HITS: &str = "the surfaces that rays hit, by their material";
const LAMPLIGHT: &str = "light of lamps on what is seen";
const CULLING: &str = "choosing what has to be drawn";
const BODIES: &str = "bodies and what else bends";
const HAIR: &str = "hair";
const WIND: &str = "wind";
const WATER: &str = "water";
const PARTICLES: &str = "smoke, sparks, rain and marks on surfaces";
const PICTURE: &str = "finishing the picture: blur, glow, brightness, colours";
const NETWORK: &str = "a small neural network of the game's";
const TEXTURES: &str = "textures made in play";
const NAMED: &str = "other work of the game's (see its names)";
const UNKNOWN: &str = "computing whose purpose is not known yet";

/// What is in the names of the game's programs that compute. The first that fits counts; `=` stands before a whole name.
const WORDS: [(&str, &[&str]); 16] = [
    (
        HITS,
        &[
            "CS_RaytracingResolve", "CS_DummyResolve", "ShaderBinOffsets", "CS_GenerateShaderBins", "CS_ClearShaderBin",
        ],
    ),
    (
        LAMPS,
        &[
            "CS_TraceShadowRays", "DenoiseShadowMask", "DenoiseInfo", "CS_GenerateShadowMask", "ShadowMaskIndirect", "RTShadowsIndirect",
            "ClearShadowMask", "ShadowMaskScreen", "ShadowMaskVTable", "ShadowMaskPrune", "LaserLightShadow", "CS_RTConstantCost",
        ],
    ),
    (
        SUN,
        &[
            "CS_RTShadowTrace", "CS_RTDistant", "CS_ShadowTile", "CS_ShadowUnified", "CS_ShadowRender", "CS_ShadowReveal", "CS_DenoiseSpatial",
            "CS_DepthProcessing", "CS_MinMaxDilate", "CS_MinMaxGenerate", "CS_MinMaxCopy", "=CS_ComputeMinMax", "=CS_DepthCopy",
            "ClassificationListCounts", "CS_WriteRasterClass", "CS_WriteRTClass", "CS_CopyShadowTile", "CS_SetDirectionalVisible", "AlphaShadowMap",
            "LODLightShadow",
        ],
    ),
    (
        HAIR,
        &[
            "Hair", "Strand", "Constraint", "SimNodes", "SimGuides", "PosePosition", "CS_InitSimBuffer", "CS_EstimateStartPosition", "CS_CachePrev",
            "CS_LodBlend", "CS_RestoreSimVelocity", "CS_GenerateAccessories", "CS_ResolveToGBufferTiled", "=CS_GenBlurArgs", "=CS_ResetBlurArgs",
            "=CS_SoftwareClear", "CS_CullMaskPass", "CS_ResolveToMirror",
        ],
    ),
    (
        LIGHT,
        &[
            "CS_ScreenProbe", "CS_FinalGather", "CS_IrradianceCache", "CS_Primary_", "CS_Alpha_", "GatherAlphaV", "CS_ShadeAlpha",
            "CS_SpatialFilterAlpha", "CS_VarianceFilterAlpha", "CS_AmbientMap", "CS_LightMap", "CS_LightMixer", "CS_PrefilterEnvMap", "AmbientCube",
            "CS_ScreenSpaceBent", "CS_VirtualTable", "CS_CacheScreenSpace", "CS_SVGF", "CS_DeferredGather",
        ],
    ),
    (
        REFLECTIONS,
        &[
            "CS_RayPrePass", "CS_RayBudgeting", "CS_RayMiss", "CS_RaytraceVBuffer", "CS_RaytraceShadows", "CS_DeferredFallback", "CS_TemporalResolve",
            "CS_SpatialFilter", "CS_VarianceFilter", "CS_UpscaleOpaque", "CS_UpscaleWater", "CS_UpscaleAlpha", "CS_PPR", "RayBin", "CS_ClearRay",
            "ScreenTilesArgs", "CS_ResolveScreenSpace", "CS_ResolveGBuffer", "CS_ResolveVBuffer", "CS_Tiling_", "CombinedReflections",
        ],
    ),
    (
        PARTICLES,
        &[
            "ptfx_", "article", "CS_Emit", "CS_DrawBatch", "CS_GpuSorting", "CS_Collision", "ProjDecal", "CS_DefragHeap", "CS_InitFrameCompute",
            "PtFx", "CS_CollectTri", "CS_Relocate", "HitDetection", "EntityFire", "Voxelization", "Decoration", "CS_UpdateDecal", "ClearDecal",
            "InitializeDecal", "LiquidTrail", "CS_Lightning", "lassification_Scalar", "lassification_Vector", "=CS_Visibility", "DecalTrail",
            "DecalSet", "DecalRaycast",
        ],
    ),
    (
        WATER,
        &[
            "Water", "Ocean", "FFT", "PowerSpectrum", "Disturb", "CS_ApplyDisplacement", "Timestep", "CS_TransmissionVol", "=CS_Transmission",
            "CS_Refraction", "SurfaceWave", "NearPlane", "TileSingleRender", "CS_ClassifyTiles", "CS_MinMax_", "CS_CompositeSim", "Foam", "VelXYZ",
            "CS_HighDetailDeltas", "CS_Subdivision", "CS_PostSubdivision", "CS_SurfacePrim", "FlowMap", "WorkingTexture", "CS_IntegrateVelocity",
            "CS_IntegrateHeight", "ComputeList", "OverlappingPair", "CS_PreSim", "CS_CopyRenderTarget", "=CS_InitStateRT", "CS_ClearVelocity",
            "CS_SparseTexture", "PatchErrorHints", "UnderwaterMask", "=CS_ComputeAdditionalData", "ConvexHulls", "QuadMask", "CS_Sweep",
            "CalcSubdivision", "CalcGradients", "ForRendering", "CS_UavMemMove", "MaxDisplacement", "HeightLookUps",
        ],
    ),
    (
        CULLING,
        &[
            "Cull", "CS_DepthPyramid", "CS_InitDepthPyramid", "CS_BatchReadback", "NoCull", "VisibleMeshlets", "CS_InitVisibleCount",
            "CS_PackInstances", "CS_CalcChunkOffsets",
        ],
    ),
    (
        BODIES,
        &[
            "Skinning", "Blendshape", "StickyLips", "CS_InstanceRotation", "CS_Deform", "CrossCardTree", "TreeAnim", "CSComputeCable", "CSComputeRope",
            "CSUnpack", "SunTan", "CS_Morphable", "Imposter", "Stretch",
        ],
    ),
    (
        PICTURE,
        &[
            "CS_TAA", "TemporalAA", "SceneColor", "CS_Bloom", "LUT", "CS_DOF", "CS_MainBlur", "CS_SimpleMainBlur", "MotionBlur",
            "CS_TileClassification", "CS_Prefilter", "Autofocus", "LensParameters", "Luminance", "Histogram", "Lux", "ColorDownsample",
            "CS_AlphaTrans", "CS_AlphTrans", "CS_SSS", "Disocclusion", "CS_ReconstructSurfaces", "CS_DepthUpscale", "CS_ScanMip", "CellGrid",
            "CS_MergeQuads", "PowerOfTwo", "Sharpen", "CS_EntityMask", "MaterialTileCounter", "CS_SetMaterialTile", "CS_CreateMasks", "PrefilterColor",
        ],
    ),
    (
        NETWORK,
        &[
            "Operation", "Technique",
        ],
    ),
    (
        WIND,
        &[
            "Wind", "CS_Advect", "Projection", "CS_InjectGlobal", "CS_FeedbackToParent", "Boundar",
        ],
    ),
    (
        AIR,
        &[
            "cattering", "Fog", "Cloud", "Transmittance", "Sky", "Diffusion", "=CS_Gather", "CS_GatherCube", "CS_Gather_", "CS_GatherRaymarched",
            "CS_ReconstructRaymarch", "Density", "PrecisionVolume", "CS_Aerial", "HeatHaze", "CS_ApplyCombinedDeferred", "CS_ClassifyRayTiles",
            "CS_SortRayTiles", "CS_GenerateRayCoords", "RayTileArgs", "CS_DownsampleFar", "CS_DownsampleTarget", "CopyTile2D", "CopyTile3D",
            "=CS_RainMap", "WorldSpaceFog", "VelocityTexture", "LightImportanceSample",
        ],
    ),
    (
        LAMPLIGHT,
        &[
            "LightMixOutput", "CS_Cluster", "LightCluster", "LightLoop", "CS_GenerateMaterialMasks", "CS_MaterialTiles", "MaterialTile",
            "material_tiles", "CS_2GBuf", "InfiniteRR", "NormalCones", "=CS_ResetTilesMask", "EyeCap",
        ],
    ),
    (
        TEXTURES,
        &[
            "CS_Texture2D", "CS_CompressBC", "CS_TrailMap", "Feedback", "Puddle", "Weather", "Indirection", "=CS_Accumulate", "=CS_ResetTiles",
            "CS_CopyDepth", "CS_DepthCopy",
        ],
    ),
];

/// Programs of the game that compute, by the sums of their code.
const KNOWN: [(&str, &[&str]); 5] = [
    (REFLECTIONS, &["fd8393c7f4e0e3da", "049459e0c78e0d50", "11276d0c8bbe180a", "03e3e26783a5799b", "f0c91b4d2578f5bf", "06bb6e728c7c99bf"]),
    (
        SUN,
        &[
            "ffd9788ba9fec033", "693d1d787d4a22eb", "7ec122fc9eedf367", "c256ba4a5ae07ebe", "58eaf4a171102e0a", "2f03a2df10503cef", "9991e29feaa26e3e", "1250dc0656b3c091", "43ce3255529b200a",
            "534b3645dd344ab2", "813783478ebb80e6", "881646f629ed5b13", "b1e1f8b58b12a8bb", "e9c39e7efe3c508d", "fb515ca95d694c18",
        ],
    ),
    (LAMPS, &["96ccb14ef981fd85", "0e64f14fae060d04", "002e93a6cc2aa355", "dbdbf36298727135", "b1eb5db361c10621", "c07823591d4c66c0"]),
    (LIGHT, &["2fc5d11ece80c884", "34fb51b8a0312e82", "5053352ac4370ca1", "2bed88a03a2f5558", "cf76630573822d04", "3b4f6eb5edb79848", "e6d8226a6870f577", "b957ea3d24638c72"]),
    (AIR, &["b7de1a805fbbac3c", "0b922bb75dab88ed", "d9978c76c746d809", "db967f7b25eba39a", "e1a4af1d3785a7ab", "982f3cccd5c04294"]),
];

/// Without the sum at its end.
pub(super) fn bare(called: &str) -> &str {
    called.rsplit_once('_').filter(|(_, sum)| sum.len() == 8 && sum.bytes().all(|b| b.is_ascii_hexdigit())).map_or(called, |(name, _)| name)
}

fn by_words(called: &str) -> Option<&'static str> {
    let name = bare(called);
    let fits = |word: &&str| word.strip_prefix('=').map_or_else(|| name.contains(*word), |whole| name == whole);
    WORDS.iter().find(|w| w.1.iter().any(&fits)).map(|w| w.0)
}

/// What a part of the frame is for, by the name the engine's side gave it.
pub(crate) fn purpose(name: &str) -> &'static str {
    if let Some(program) = name.strip_prefix("cs=") {
        let (number, called) = program.split_once(' ').unwrap_or((program, ""));
        let known = KNOWN.iter().find(|k| k.1.contains(&number)).map(|k| k.0);
        return known.or_else(|| by_words(called)).unwrap_or(if called.is_empty() { UNKNOWN } else { NAMED });
    }
    // (In a burst each draw is told by its programs too.)
    if let Some(to) = name.strip_prefix("draws to ").or_else(|| Some(name.strip_prefix("draws ")?.split_once(" to ")?.1)) {
        // (Whether shadows, the depth before the picture or a mirror: the shape alone does not say.)
        return if to.contains(":Target") { "draws with colours" } else { "draws of depth only (shadow maps and the like)" };
    }
    if let Some(file) = name.strip_prefix("ours ") {
        return match file.split(':').next().unwrap_or("") {
            "dlss.rs" | "raw.rs" | "rr_hit.rs" | "rr_reflections.rs" => "the upscaler or Ray Reconstruction",
            _ => "Tequila's own passes",
        };
    }
    match name {
        n if n.starts_with("structures for rays") => "structures for rays",
        "copies" | "clears" | "rows for the title's processor" | "back to the layouts between lists" => "copies, clears and layouts",
        _ => "other",
    }
}

/// By how much two sums that only grow have grown in the world. `world`: when each look was, and whether the world was there; the records of a look come
/// right behind it. (A menu has quick frames without most parts: with them each part would look cheaper than it is.) What has no record from before counts
/// from nought, for it had not run.
fn grown_in(world: &[(u64, bool)], rows: impl Iterator<Item = (u64, [f64; 2])>) -> [f64; 2] {
    let (mut last, mut sums) = ([0.0; 2], [0.0; 2]);
    for (time, now) in rows {
        if world[..world.partition_point(|w| w.0 <= time)].last().is_some_and(|w| w.1) {
            sums = std::array::from_fn(|i| sums[i] + (now[i] - last[i]).max(0.0));
        }
        last = now;
    }
    sums
}

impl Summary<'_> {
    /// The number of a part and its name.
    fn pass_names(&self) -> HashMap<u64, &str> {
        self.j.later.iter().filter_map(|(_, what, said)| Some((what.strip_prefix("pass ")?.parse().ok()?, &**said))).collect()
    }

    pub(super) fn passes(&mut self) {
        let frames = self.rows("PassFrames", ["frames", "without"]);
        let rows = self.rows("PassTime", ["pass", "beside", "time", "times"]);
        let world: Vec<(u64, bool)> = self.j.rows("Frames", ["in_the_world"]).iter().map(|r| (r.time, r.is[0] == Some(1.0))).collect();
        let two = |a: Option<f64>, b: Option<f64>| [a, b].map(|n| n.unwrap_or(0.0));
        let [counted, without] = grown_in(&world, frames.iter().map(|r| (r.time, two(r.is[0], r.is[1]))));
        if counted <= 0.0 {
            return;
        }
        let mut each: HashMap<(u64, bool), Vec<Row<4>>> = HashMap::new();
        for r in rows {
            if let [Some(pass), Some(beside), ..] = r.is {
                each.entry((pass as u64, beside > 0.0)).or_default().push(r);
            }
        }
        let names = self.pass_names();
        let mut parts: Vec<(f64, f64, bool, String)> = Vec::new();
        for ((pass, beside), rows) in &each {
            let [time, times] = grown_in(&world, rows.iter().map(|r| (r.time, two(r.is[2], r.is[3])))).map(|n| n / counted);
            if time > 0.0 {
                parts.push((time / 1e6, times, *beside, names.get(pass).map_or_else(|| format!("part {pass}"), |&name| name.to_owned())));
            }
        }
        parts.sort_by(|a, b| b.0.total_cmp(&a.0));
        self.title("What a frame costs the card, by part");
        if parts.is_empty() {
            says!(self, "Nothing was measured.");
            return;
        }
        for beside in [false, true] {
            let own: Vec<_> = parts.iter().filter(|p| p.2 == beside).collect();
            if own.is_empty() {
                continue;
            }
            let all: f64 = own.iter().map(|p| p.0).sum();
            let place = if beside { "Beside it, on the other queues" } else { "On the queue that draws" };
            says!(self, "{place}: {all:.2} ms a frame.");
            let mut sorts: Vec<(&'static str, f64)> = Vec::new();
            for p in &own {
                let what = purpose(&p.3);
                match sorts.iter_mut().find(|s| s.0 == what) {
                    Some(s) => s.1 += p.0,
                    None => sorts.push((what, p.0)),
                }
            }
            sorts.sort_by(|a, b| b.1.total_cmp(&a.1));
            for (what, time) in sorts {
                says!(self, "  {time:6.2} ms  {:3.0} %  {what}", 100.0 * time / all);
                let name = format!("a frame's {what}{}", if beside { ", beside" } else { "" });
                self.one_of(Part::Card, name, time, "ms", Witness::Has("PassFrames"));
            }
        }
        says!(self, "The {} dearest, one by one (time a frame, how often):", TOLD.min(parts.len()));
        for (time, times, beside, name) in parts.iter().take(TOLD) {
            says!(self, "  {time:6.2} ms {times:6.1} x  {name}{}", if *beside { "  (beside)" } else { "" });
        }
        let rest: f64 = parts.iter().skip(TOLD).map(|p| p.0).sum();
        if rest > 0.0 {
            says!(self, "  {rest:6.2} ms in {} others", parts.len() - TOLD);
        }
        says!(self, "Work of two parts that overlaps counts for the later one, and the two queues take time from each other. Showing and generating pictures is not in it.");
        if without > 0.0 {
            says!(self, "{:.1} lists a frame could not be measured.", without / counted);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::session;
    use super::*;
    use crate::file::tests::raw;
    use crate::kinds::{PassFrames, PassTime};

    const S: u64 = 1_000_000_000;

    #[test]
    fn parts_have_a_purpose_or_say_that_nobody_knows() {
        assert_eq!(purpose("cs=fd8393c7f4e0e3da"), REFLECTIONS);
        assert_eq!(purpose("cs=0000000000000001"), UNKNOWN);
        // (Its number first, and else the words in its name.)
        assert_eq!(purpose("cs=2f03a2df10503cef CS_DepthProcessingHBO_59d77dff"), SUN);
        for (name, what) in [
            ("CS_BatchCullBatchCSMeshlets_6ab091a7", CULLING),
            ("CS_GatherRaymarchedLocalLightsClassified28_0f05597d", AIR),
            ("CS_IrradianceCache_Shade_823aad37", LIGHT),
            ("CS_GenerateShadowMasks_Checkerboard_NoHair_5e982407", LAMPS),
            ("CS_Visibility_00000000", PARTICLES),
            ("CS_VisibilityOfSomething_00000000", NAMED),
        ] {
            assert_eq!(purpose(&format!("cs=0000000000000001 {name}")), what, "{name}");
        }
        assert_eq!([bare("CS_DepthPyramid4_01234567"), bare("CS_DepthPyramid4"), bare("PuddleDetectCS")], ["CS_DepthPyramid4", "CS_DepthPyramid4", "PuddleDetectCS"]);
        assert_eq!(purpose("draws ms=1 ps=2 MS_VS_A_01234567 to 1024x1024:f20:Depth"), "draws of depth only (shadow maps and the like)");
        assert_eq!(purpose("draws to 1488x832:f10:Target 1488x832:f20:Depth"), "draws with colours");
        assert_eq!(purpose("draws to 1024x1024:f20:Depth"), "draws of depth only (shadow maps and the like)");
        assert_eq!([purpose("ours dlss.rs:1472"), purpose("ours sheet.rs:444")], ["the upscaler or Ray Reconstruction", "Tequila's own passes"]);
        for (i, a) in KNOWN.iter().enumerate() {
            assert!(a.1.iter().all(|p| p.len() == 16 && KNOWN[i + 1..].iter().all(|b| !b.1.contains(p))), "{}", a.0);
        }
    }

    #[test]
    fn a_menu_in_between_does_not_count() {
        let world = [(10, true), (20, true), (30, false), (40, true)];
        let rows = [(11, [100.0, 10.0]), (21, [150.0, 20.0]), (31, [150.0, 80.0]), (41, [200.0, 90.0])];
        assert_eq!(grown_in(&world, rows.into_iter()), [200.0, 30.0]);
        assert_eq!(grown_in(&world[2..3], rows.into_iter()), [0.0; 2]);
    }

    #[test]
    fn a_frame_by_its_parts() {
        // (100 frames of the world; what was before it does not count.)
        let time = |at, pass, ms: u64, times| raw(at * S, 1, &PassTime { pass, beside: u64::from(pass == 3), time: ms * 1_000_000, times });
        let more = [
            raw(9 * S, 1, &PassFrames { frames: 50, without: 0 }),
            time(9, 1, 9000, 50),
            raw(180 * S, 1, &PassFrames { frames: 150, without: 200 }),
            time(180, 1, 9300, 150),
            time(180, 2, 100, 400),
            time(180, 3, 50, 100),
        ];
        let mut journal = session(&more, true);
        journal.records.sort_by_key(|r| r.time);
        journal.later = [(1, "pass 1", "cs=fd8393c7f4e0e3da"), (2, "pass 2", "copies"), (2, "pass 3", "cs=1")].map(|(t, a, b)| (t, a.to_owned(), b.to_owned())).to_vec();
        let text = super::super::of(&journal);
        for said in [
            "On the queue that draws: 4.00 ms a frame.",
            "    3.00 ms   75 %  reflections by rays",
            "Beside it, on the other queues: 0.50 ms a frame.",
            "    1.00 ms    4.0 x  copies",
            "2.0 lists a frame could not be measured.",
        ] {
            assert!(text.contains(said), "{said}\n\n{text}");
        }
        assert!(!text.contains("pass 1:"), "{text}");
    }
}
