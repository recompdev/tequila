//! Which pipelines have the same programs, whatever those are called (`docs/PC_RENDER.md`, "Pipelines before play").
//!
//! The title has many of its programs under several hashes: of 12,067 pixel programs in a pack 7,370 differ, of 8,765 mesh programs 4,819. The driver
//! goes by what is in them. So two threads that have such twins in hand at the same time compile the same thing twice, where the second would have it in
//! no time behind the first ([`super::prepare`], `PairGate`). Here each program gets the name of the first one like it, and pipelines whose programs
//! have the same names are one family: one goes first, the others behind it. Each still is a pipeline of its own, made from its own description
//! and kept under its own name.
//!
//! Alike are programs whose code is the same to the last byte and which bind the same. So are the two forms of a pixel program, with the quad mask and
//! without, if they are: nearly none, for the one with the mask leaves pixels out, and then the card tests their depth behind it
//! (`emit::translate_quad_masked`). A pixel program that wants that test in front keeps its own family for that reason, and nothing here ever puts the
//! form with the mask in the place of the other. (That those two are different programs, and when: EngineHook, `variant/masked.rs`.)
//!
//! `LARP_PC_PREPARE_BY_CONTENT=0`: families go by the hashes alone.
use std::collections::HashMap;
use std::sync::OnceLock;

use super::ahead::Wanted;
use super::desc::{Pipeline, Stage};
use super::joined;
use super::pack::{Pack, Program};
use super::pipelines::{Missing, PairKey, pair_key};

const SWITCH: &str = "LARP_PC_PREPARE_BY_CONTENT";

fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| super::dlss_inputs::says(SWITCH))
}

/// A program by its name: the first one found that is like it.
type Named = (u64, Stage);

/// The programs looked at so far.
struct Contents<'a> {
    pack: &'a Pack,
    /// By length and the sum a container has in it. What is in one place is compared byte for byte all the same.
    like: HashMap<(Stage, usize, [u8; 16]), Vec<(Named, Program)>>,
    names: HashMap<Named, Named>,
}

impl<'a> Contents<'a> {
    fn new(pack: &'a Pack) -> Self {
        Self { pack, like: HashMap::new(), names: HashMap::new() }
    }

    fn name(&mut self, hash: u64, stage: Stage) -> Named {
        let own = (hash, stage);
        if let Some(name) = self.names.get(&own) {
            return *name;
        }
        let name = self.first_like(own).unwrap_or(own);
        self.names.insert(own, name);
        name
    }

    /// None: it has no like, or it is not known what it runs as.
    fn first_like(&mut self, own: Named) -> Option<Named> {
        let (hash, stage) = own;
        // (Of a mesh program that hands on too much another form runs, by the pixel program behind it.)
        if stage == Stage::Mesh && !joined::of(self.pack, hash).is_empty() {
            return None;
        }
        let program = self.pack.find(hash, stage)?;
        let of = if stage == Stage::Quad { Stage::Pixel } else { stage };
        let sum = program.code.get(4..20).and_then(|sum| sum.first_chunk()).copied().unwrap_or_default();
        let alike = self.like.entry((of, program.code.len(), sum)).or_default();
        let first = alike.iter().find(|(_, other)| same(other, &program)).map(|(name, _)| *name);
        if first.is_none() {
            alike.push((own, program));
        }
        first
    }

    fn family(&mut self, of: &Pipeline, quad: bool) -> PairKey {
        // (The other forms are few, and each has its own reason.)
        if of.form != 0 {
            return pair_key(of, quad);
        }
        let mut name = |hash: Option<u64>, stage| hash.map(|hash| self.name(hash, stage));
        let first = [(of.compute, Stage::Compute), (of.mesh, Stage::Mesh), (of.vertex, Stage::Vertex)].map(|(hash, stage)| name(hash, stage).map(|n| n.0));
        let pixel = name(of.pixel, if quad { Stage::Quad } else { Stage::Pixel });
        // (Without a pixel program the mask has one of ours.)
        let masked = pixel.map_or(quad, |(_, stage)| stage == Stage::Quad);
        ([first[0], first[1], first[2], pixel.map(|n| n.0)], of.form, masked)
    }
}

/// Whether the driver is given the same for both.
fn same(a: &Program, b: &Program) -> bool {
    a.bindings == b.bindings && *a.code == *b.code
}

/// The family of each pipeline of `missing` (places in `wanted`), in that order.
pub(super) fn families(pack: &Pack, wanted: &[(u8, Wanted)], missing: &[(usize, Missing)]) -> Vec<PairKey> {
    let families = families_if(on(), pack, wanted, missing);
    if on() {
        let count = |keys: &mut dyn Iterator<Item = PairKey>| keys.collect::<std::collections::HashSet<_>>().len();
        let by_hash = count(&mut missing.iter().map(|&(i, _)| pair_key(&wanted[i].1.0, wanted[i].1.1)));
        tracing::info!("preparation: {} pipelines of {by_hash} pairs of programs, {} of them with other code ({SWITCH})", missing.len(), count(&mut families.iter().copied()));
    }
    families
}

fn families_if(on: bool, pack: &Pack, wanted: &[(u8, Wanted)], missing: &[(usize, Missing)]) -> Vec<PairKey> {
    // (The files of a swap folder may change meanwhile.)
    let mut contents = (on && pack.stable()).then(|| Contents::new(pack));
    let family = |&(i, _): &(usize, Missing)| {
        let (of, quad) = &wanted[i].1;
        contents.as_mut().map_or_else(|| pair_key(of, *quad), |c| c.family(of, *quad))
    };
    missing.iter().map(family).collect()
}

#[cfg(test)]
mod tests {
    use super::super::bindings::tests::{COMPUTE, Data, MESH, PIXEL, VERTEX};
    use super::super::created;
    use super::super::pack::tests::{pack, real};
    use super::*;
    use std::collections::HashSet;

    fn draw(first: u64, mesh: bool, pixel: Option<u64>) -> Pipeline {
        Pipeline { mesh: mesh.then_some(first), vertex: (!mesh).then_some(first), compute: None, pixel, graphics: Some(created::plain()), form: 0 }
    }

    /// A container with `sum` in the place of its digest.
    fn code(sum: u8, rest: &[u8]) -> Vec<u8> {
        [&b"DXBC"[..], &[sum; 16], &[0; 12], rest].concat()
    }

    fn keys(on: bool, pack: &Pack, of: &[(Pipeline, bool)]) -> Vec<PairKey> {
        let wanted: Vec<_> = of.iter().map(|of| (0, of.clone())).collect();
        families_if(on, pack, &wanted, &(0..of.len()).map(|i| (i, Missing::Whole)).collect::<Vec<_>>())
    }

    #[test]
    fn twins_are_one_family_and_what_differs_in_a_byte_is_not() {
        let other_bindings = || Data { roots: [vec![3], vec![], vec![]], ..Data::of(PIXEL) }.written();
        let (vertex, mesh, pixel) = (Data::of(VERTEX).written(), Data::of(MESH).written(), Data::of(PIXEL).written());
        let pack = pack("content", &[
            (1, 1, 0, vertex.clone(), code(1, b"vertex")),
            (2, 1, 0, vertex, code(1, b"vertex")),
            (3, 4, 0, mesh.clone(), code(2, b"mesh")),
            (4, 4, 0, mesh, code(2, b"mesh")),
            (11, 2, 0, pixel.clone(), code(3, b"pixel")),
            (12, 2, 0, pixel.clone(), code(3, b"pixel")),
            // The same sum and length, and another byte; the same code, and other bindings; and one that nobody has.
            (13, 2, 0, pixel.clone(), code(3, b"Pixel")),
            (14, 2, 0, other_bindings(), code(3, b"pixel")),
            (21, 3, 0, Data::of(COMPUTE).written(), code(4, b"compute")),
            (22, 3, 0, Data::of(COMPUTE).written(), code(4, b"compute")),
        ]);
        let of = [
            draw(1, false, Some(11)), draw(2, false, Some(12)), draw(3, true, Some(12)), draw(4, true, Some(11)),
            draw(1, false, Some(13)), draw(1, false, Some(14)), draw(1, false, Some(15)), draw(1, false, None),
            Pipeline::compute(21, 0), Pipeline::compute(22, 0), Pipeline::compute(22, 80),
        ].map(|p| (p, false));
        let all = keys(true, &pack, &of);
        assert_eq!((all[0], all[2], all[8]), (all[1], all[3], all[9]));
        assert_eq!(all.iter().collect::<HashSet<_>>().len(), all.len() - 3);
        // A family has the name of its first, so one without a like has the key it always had.
        assert_eq!(all[0], pair_key(&of[0].0, false));
        // The rollback.
        let before: Vec<_> = of.iter().map(|(p, quad)| pair_key(p, *quad)).collect();
        assert_eq!(keys(false, &pack, &of), before);
        assert_eq!(before.iter().collect::<HashSet<_>>().len(), before.len());
        assert_eq!(keys(true, &pack.with_others(Some(std::env::temp_dir())), &of), before, "a swap folder");
    }

    #[test]
    fn the_form_with_the_mask_stays_apart_unless_it_is_the_same_program() {
        let bindings = Data::of(PIXEL).written();
        let pack = pack("content-mask", &[
            (1, 1, 0, Data::of(VERTEX).written(), code(1, b"vertex")),
            // One that tests depth in front; with the mask it does not, and nothing else of it is another.
            (11, 2, 0, bindings.clone(), code(3, b"early 1")),
            (11, 0, 0, bindings.clone(), code(3, b"early 0")),
            (12, 2, 0, bindings.clone(), code(3, b"early 1")),
            (12, 0, 0, bindings.clone(), code(3, b"early 0")),
            (13, 2, 0, bindings.clone(), code(4, b"alike")),
            (13, 0, 0, bindings, code(4, b"alike")),
        ]);
        let of = |pixel, quad| (draw(1, false, pixel), quad);
        let order = [of(Some(11), false), of(Some(11), true), of(Some(12), true), of(Some(12), false), of(Some(13), false), of(Some(13), true), of(None, false), of(None, true)];
        for backwards in [false, true] {
            let mut order = order.clone();
            if backwards {
                order.reverse();
            }
            let mut all = keys(true, &pack, &order);
            if backwards {
                all.reverse();
            }
            assert_eq!((all[0], all[1], all[4]), (all[3], all[2], all[5]));
            assert_ne!(all[0], all[1], "with the depth test in front and behind");
            assert_ne!(all[6], all[7], "the mask alone");
            assert_eq!(all.iter().collect::<HashSet<_>>().len(), 5);
        }
    }

    #[test]
    fn a_mesh_program_with_joined_forms_has_no_twin() {
        let mesh = || Data::of(MESH).written();
        let numbered = 3 ^ u64::from_le_bytes(*blake3::hash(&0u32.to_le_bytes()).as_bytes().first_chunk().unwrap());
        let pack = pack("content-joined", &[
            (3, 4, 0, mesh(), code(2, b"mesh")), (4, 4, 0, mesh(), code(2, b"mesh")), (5, 4, 0, mesh(), code(2, b"mesh")), (numbered, 4, 2, vec![], code(5, b"joined")),
        ]);
        let all = keys(true, &pack, &[3, 4, 5].map(|mesh| (draw(mesh, true, None), false)));
        assert!(all[0] != all[1] && all[1] == all[2]);
    }

    /// `TEQUILA_TEST_PACK` and `TEQUILA_TEST_LIST` (`render.pipelines`): how many families there are, and that the two forms of a pixel program never are one.
    #[test]
    #[ignore = "needs the pack of the game's programs"]
    fn the_families_of_the_game() {
        let pack = Pack::open(&real()).unwrap();
        let list = created::pipelines(std::env::var_os("TEQUILA_TEST_LIST").expect("TEQUILA_TEST_LIST").as_ref()).unwrap();
        let of: Vec<_> = list.iter().flat_map(|p| [(p.clone(), false), (p.clone(), true)]).filter(|(p, quad)| !quad || p.compute.is_none()).collect();
        let count = |keys: &[PairKey]| keys.iter().collect::<HashSet<_>>().len();
        let (before, began) = (keys(false, &pack, &of), std::time::Instant::now());
        let now = keys(true, &pack, &of);
        println!("{} pipelines, {} pairs by hash, {} by content, {:.0} ms", of.len(), count(&before), count(&now), began.elapsed().as_secs_f64() * 1000.0);
        let mut contents = Contents::new(&pack);
        let pixels: Vec<u64> = pack.programs().filter(|(_, stage)| *stage == Stage::Quad).map(|(hash, _)| hash).collect();
        let shared = pixels.iter().filter(|&&hash| contents.name(hash, Stage::Pixel) == contents.name(hash, Stage::Quad)).count();
        println!("{shared} of {} pixel programs are the same with the mask and without", pixels.len());
        assert!(count(&now) < count(&before));
        assert!(now.iter().zip(&of).all(|(key, (p, quad))| p.pixel.is_none() || shared != 0 || key.2 == *quad));
    }
}
