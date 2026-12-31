//! Results of the translator that `crate::shader_cache` has no entries for, kept on disk beside
//! those it has. Each was worked out again at every start:
//!
//! - The stages of a mesh pipeline translated to fit each other (`larp_shader::emit::link_mesh`
//!   and `link_pixel`), two translations for each such pipeline that a start describes: 24 with a
//!   warm manifest (`crate::pipeline::manifest`), 696 without (the first start of a build or of
//!   another set of switches), 165 to 210 s of the workers' time.
//! - That a program does not translate, where its replacement brings an interface of its own for
//!   that reason (`crate::shader_replace::has_interface`): 6 programs, 1.2 to 2.5 s of a worker.
//!
//! An entry's key holds the translator (its sources and settings), the program with its rules by
//! hash and all else the translator was given, so a changed translator works each out again. Not
//! in `shader_cache.rs`, whose text is part of the key of every translation: a change here must
//! not have all of them made again.
//!
//! `LARP_LINK_CACHE=0` turns it off.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Once, OnceLock};

use larp_pipeline::{Cache, CacheKey};
use larp_shader::emit::{self, HostShader, TranslatorFacts};
use larp_shader::{Container, FourCC, ShaderError};

/// To be raised with a change to what an entry holds.
const VERSION: u32 = 1;
/// An entry is the BLAKE3 of its key and its body, then the body: a stage's DXIL, or why a
/// program does not translate.
const DIGEST: usize = 32;

static CACHE: OnceLock<Cache> = OnceLock::new();
/// Since the start: linked stages found on disk, linked stages translated, refusals found.
static COUNTS: [AtomicU64; 3] = [const { AtomicU64::new(0) }; 3];

/// Keeps them in `dir`, the shader cache's folder, from now on.
pub fn use_link_cache(dir: PathBuf) {
    if !crate::renderopt::enabled_by_default("LARP_LINK_CACHE") {
        return;
    }
    match Cache::open(dir) {
        Ok(cache) => _ = CACHE.set(cache),
        Err(error) => tracing::warn!(%error, "linked stages: no cache, they are translated at every start"),
    }
}

pub(crate) fn report(checkpoint: &'static str) {
    let [found, translated, refusals] = COUNTS.each_ref().map(|n| n.load(Relaxed));
    tracing::info!(checkpoint, found, translated, refusals, "linked stages: on disk, translated, and programs known not to translate");
}

fn digest(parts: &[&[u8]]) -> [u8; 32] {
    let mut hash = blake3::Hasher::new();
    for part in parts {
        hash.update(&(part.len() as u64).to_le_bytes());
        hash.update(part);
    }
    *hash.finalize().as_bytes()
}

/// What the translator knows of the host, and whether offline WARP translates: it can move until
/// the host device is made.
type HostFacts = (TranslatorFacts, bool);

fn host_facts() -> HostFacts {
    (emit::translator_facts(), crate::shader_cache::offline_warp())
}

/// The translator: its sources as they are (after a changed comment these few results are worked
/// out once more) and its settings; with the host facts among them.
fn translator() -> ([u8; 32], HostFacts) {
    static SOURCES: OnceLock<[u8; 32]> = OnceLock::new();
    // The view heap's limits are among the facts.
    crate::descriptor::host::probe_view_limit();
    let warp = crate::shader_cache::offline_warp();
    let settings = emit::effective_settings();
    let sources = SOURCES.get_or_init(|| {
        digest(&larp_shader::sources().iter().map(|s| s.as_bytes()).collect::<Vec<_>>())
    });
    (digest(&[sources, &emit::settings_hash(&settings), &[u8::from(warp)]]), (settings.facts, warp))
}

/// The key of the result `kind` that `translator` works out for the program of `container` from
/// `given`.
fn key(kind: &str, translator: &[u8; 32], container: &[u8], given: &[&[u8]]) -> CacheKey {
    let diagnostics = [u8::from(emit::differs_by_diagnostics(container))];
    let program = digest(&[&emit::rules_for(container), &diagnostics, container]);
    CacheKey::for_version_parts(kind, VERSION, &[translator, &program, &digest(given)])
}

/// A result's place on disk.
struct Entry<'a> {
    cache: &'a Cache,
    key: CacheKey,
    /// The host facts the key was made with.
    facts: HostFacts,
}

impl Entry<'static> {
    /// `None` without a cache.
    fn of(kind: &str, container: &[u8], given: &[&[u8]]) -> Option<Self> {
        let cache = CACHE.get()?;
        let (translator, facts) = translator();
        Some(Self { cache, key: key(kind, &translator, container, given), facts })
    }
}

impl Entry<'_> {
    /// Whether the host facts are still the key's: what saw them move is neither kept nor used.
    fn current(&self) -> bool {
        host_facts() == self.facts
    }

    fn digest(&self, body: &[u8]) -> [u8; DIGEST] {
        digest(&[self.key.as_bytes(), body])
    }

    fn read(&self) -> Option<Vec<u8>> {
        let mut bytes = std::fs::read(self.cache.path_for(&self.key)).ok()?;
        let whole = bytes[..].starts_with(&self.digest(bytes.get(DIGEST..)?));
        (whole && self.current()).then(|| bytes.split_off(DIGEST))
    }

    fn write(&self, body: &[u8]) {
        if !self.current() {
            return;
        }
        if let Err(error) = self.cache.store(&self.key, &[&self.digest(body), body].concat()) {
            static SAID: Once = Once::new();
            SAID.call_once(|| tracing::warn!(%error, "linked stages: not kept, the next start translates them again"));
        }
    }

    /// The linked stage kept here, whose bindings are `host`'s.
    fn stage(&self, host: &HostShader) -> Option<HostShader> {
        let dxil = self.read()?;
        COUNTS[0].fetch_add(1, Relaxed);
        Some(HostShader { dxil, ..host.clone() })
    }

    /// Keeps the linked stage `made`. One whose bindings are not `host`'s is left out: the caller
    /// refuses its pipeline, and does so again at the next start.
    fn keep(&self, made: &HostShader, host: &HostShader) {
        COUNTS[1].fetch_add(1, Relaxed);
        if (HostShader { dxil: Vec::new(), ..made.clone() }) == *host {
            self.write(&made.dxil);
        }
    }

    /// The packed form of a stage whose bindings are `host`'s: the one kept here or, if `make`, the
    /// one `translate` works out. That there is none is kept too, as an entry with nothing in it.
    fn packed(&self, host: &HostShader, make: bool, translate: impl FnOnce() -> Option<HostShader>) -> Option<Vec<u8>> {
        if let Some(dxil) = self.read() {
            return Some(dxil).filter(|d| !d.is_empty());
        }
        let dxil = make.then(|| packed_of(host, translate()))?;
        self.write(dxil.as_deref().unwrap_or_default());
        dxil
    }

    fn refusal<T>(&self, translate: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        if let Some(why) = self.read().and_then(|body| String::from_utf8(body).ok()) {
            COUNTS[2].fetch_add(1, Relaxed);
            return Err(why);
        }
        translate().inspect_err(|why| self.write(why.as_bytes()))
    }
}

/// The code of `made`, if it binds what `host` does: the pipeline binds that for either form.
fn packed_of(host: &HostShader, made: Option<HostShader>) -> Option<Vec<u8>> {
    let mut made = made?;
    let dxil = std::mem::take(&mut made.dxil);
    (made == HostShader { dxil: Vec::new(), ..host.clone() }).then_some(dxil)
}

/// `larp_shader::emit::translate_packed` for a mesh or pixel program whose translation has the
/// bindings `host`. Without `make` (during play, where a draw waits for it) only what is on disk.
pub(crate) fn packed(original: &[u8], quad: bool, lean: bool, host: &HostShader, make: bool) -> Option<Vec<u8>> {
    let translate = || emit::translate_packed(original, quad, lean).ok().flatten();
    let bindings = format!("{:?}", HostShader { dxil: Vec::new(), ..host.clone() });
    match Entry::of("packed.dxil", original, &[&[u8::from(quad), u8::from(lean)], bindings.as_bytes()]) {
        Some(entry) => entry.packed(host, make, translate),
        None => make.then(|| packed_of(host, translate()))?,
    }
}

/// How many outputs a container's signature lists, as `emit::link_mesh` counts them.
fn outputs(container: &[u8]) -> Option<u32> {
    let count = Container::parse(container).ok()?.part(FourCC::OSG1)?.data.get(..4)?;
    Some(u32::from_le_bytes(count.try_into().ok()?))
}

/// `larp_shader::emit::link_mesh` for a mesh program whose translation, `cached`, has the
/// bindings `host`.
pub(crate) fn link_mesh(
    original: &[u8],
    cached: &[u8],
    pixel: &[u8],
    lean: bool,
    host: &HostShader,
) -> Result<Option<HostShader>, ShaderError> {
    let link = || emit::link_mesh(original, cached, pixel, lean);
    // Few mesh stages are linked: no key is made and no file looked for with the others.
    if outputs(original) <= outputs(cached) {
        return link();
    }
    let bindings = format!("{host:?}");
    let given: [&[u8]; 4] = [&[u8::from(lean)], cached, pixel, bindings.as_bytes()];
    let Some(entry) = Entry::of("linked-mesh.dxil", original, &given) else { return link() };
    if let Some(stage) = entry.stage(host) {
        return Ok(Some(stage));
    }
    let made = link()?;
    if let Some(made) = &made {
        entry.keep(made, host);
    }
    Ok(made)
}

/// `larp_shader::emit::link_pixel` for a pixel program whose translation has the bindings `host`.
pub(crate) fn link_pixel(original: &[u8], quad: bool, lean: bool, host: &HostShader) -> Result<HostShader, ShaderError> {
    let bindings = format!("{host:?}");
    let given: [&[u8]; 2] = [&[u8::from(quad), u8::from(lean)], bindings.as_bytes()];
    let entry = Entry::of("linked-pixel.dxil", original, &given);
    if let Some(stage) = entry.as_ref().and_then(|e| e.stage(host)) {
        return Ok(stage);
    }
    let made = emit::link_pixel(original, quad, lean)?;
    if let Some(entry) = &entry {
        entry.keep(&made, host);
    }
    Ok(made)
}

/// `translate`'s result for the program of `container`, one expected not to translate: that it
/// does not is kept, and the next start does not try it again.
pub(crate) fn refusal<T>(
    container: &[u8],
    unpromoted: bool,
    translate: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let strips = format!("{:?}", crate::shader_cache::postfx_strips(container));
    match Entry::of("refusal.txt", container, &[&[u8::from(unpromoted)], strips.as_bytes()]) {
        Some(entry) => entry.refusal(translate),
        None => translate(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf, Cache);

    impl Folder {
        fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!("larp-shader-links-{name}-{}", std::process::id()));
            let cache = Cache::open(&root).unwrap();
            Self(root, cache)
        }

        fn entry(&self, given: &[&[u8]]) -> Entry<'_> {
            Entry { cache: &self.1, key: key("a", &[1; 32], b"program", given), facts: host_facts() }
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn shader(dxil: &[u8], root_cbvs: &[u8]) -> HostShader {
        HostShader { dxil: dxil.to_vec(), root_cbvs: root_cbvs.to_vec(), ..emit::host::stub_ps() }
    }

    /// A container with one part.
    fn container(part: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut out = b"DXBC".to_vec();
        out.extend([0; 16]);
        for n in [1, 44 + data.len() as u32, 1, 36] {
            out.extend(n.to_le_bytes());
        }
        out.extend(part);
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(data);
        out
    }

    #[test]
    fn an_entry_is_read_whole_and_under_its_own_key_only() {
        let folder = Folder::new("whole");
        let entry = folder.entry(&[b"x"]);
        assert_eq!(entry.read(), None);
        entry.write(b"body");
        assert_eq!(entry.read().as_deref(), Some(&b"body"[..]));
        let path = folder.1.path_for(&entry.key);
        let whole = std::fs::read(&path).unwrap();
        // Another key's file, a changed byte, a short file, an empty one.
        let other = folder.entry(&[b"y"]);
        other.write(b"");
        assert_eq!(other.read().as_deref(), Some(&b""[..]));
        std::fs::write(folder.1.path_for(&other.key), &whole).unwrap();
        assert_eq!(other.read(), None);
        let mut damaged = whole.clone();
        *damaged.last_mut().unwrap() ^= 1;
        for bytes in [&damaged[..], &whole[..whole.len() - 1], &whole[..DIGEST - 1], b""] {
            std::fs::write(&path, bytes).unwrap();
            assert_eq!(entry.read(), None);
        }
        entry.write(b"again");
        assert_eq!(entry.read().as_deref(), Some(&b"again"[..]));
    }

    #[test]
    fn everything_given_is_in_the_key() {
        let base = key("a", &[1; 32], b"program", &[b"ab", b"c"]);
        assert_eq!(base, key("a", &[1; 32], b"program", &[b"ab", b"c"]));
        for other in [
            key("b", &[1; 32], b"program", &[b"ab", b"c"]),
            key("a", &[2; 32], b"program", &[b"ab", b"c"]),
            key("a", &[1; 32], b"programs", &[b"ab", b"c"]),
            key("a", &[1; 32], b"program", &[b"ab", b"d"]),
            key("a", &[1; 32], b"program", &[b"a", b"bc"]),
            key("a", &[1; 32], b"program", &[b"ab", b"c", b""]),
        ] {
            assert_ne!(base, other);
        }
    }

    #[test]
    fn a_linked_stage_comes_back_with_its_programs_bindings() {
        let folder = Folder::new("stage");
        let host = shader(b"", &[1, 2]);
        let entry = folder.entry(&[b"stage"]);
        assert!(entry.stage(&host).is_none());
        entry.keep(&shader(b"code", &[1, 2]), &host);
        assert_eq!(entry.stage(&host), Some(shader(b"code", &[1, 2])));
        // Its pipeline is refused: nothing is kept.
        let changed = folder.entry(&[b"changed"]);
        changed.keep(&shader(b"code", &[1]), &host);
        assert!(changed.stage(&host).is_none());
    }

    #[test]
    fn a_packed_stage_is_made_once_and_never_during_play() {
        let folder = Folder::new("packed");
        let host = shader(b"", &[1, 2]);
        let entry = folder.entry(&[b"stage"]);
        // In play nobody waits for a translation.
        assert_eq!(entry.packed(&host, false, || panic!("in play")), None);
        assert_eq!(entry.packed(&host, true, || Some(shader(b"code", &[1, 2]))).as_deref(), Some(&b"code"[..]));
        // From disk from now on, in play too.
        for make in [false, true] {
            assert_eq!(entry.packed(&host, make, || panic!("it is kept")).as_deref(), Some(&b"code"[..]));
        }
        // One that binds something else, and one there is not: known from then on.
        for (name, made) in [(&b"other"[..], Some(shader(b"code", &[1]))), (b"none", None)] {
            let entry = folder.entry(&[name]);
            assert_eq!(entry.packed(&host, true, || made), None);
            assert_eq!(entry.read().as_deref(), Some(&b""[..]));
            assert_eq!(entry.packed(&host, true, || panic!("it is known")), None);
        }
    }

    #[test]
    fn a_refusal_is_worked_out_once_and_a_translation_never_kept() {
        let folder = Folder::new("refusal");
        let entry = folder.entry(&[b"refused"]);
        assert_eq!(entry.refusal(|| Err::<(), _>("why".to_owned())), Err("why".to_owned()));
        assert_eq!(entry.refusal(|| -> Result<(), String> { panic!("known") }), Err("why".to_owned()));
        let entry = folder.entry(&[b"translated"]);
        assert_eq!(entry.refusal(|| Ok(1)), Ok(1));
        assert_eq!(entry.refusal(|| Ok(2)), Ok(2));
    }

    #[test]
    fn nothing_is_kept_or_used_once_the_host_facts_moved() {
        let folder = Folder::new("moved");
        let entry = folder.entry(&[b"x"]);
        entry.write(b"body");
        let (now, warp) = entry.facts;
        for facts in [(TranslatorFacts { view_heap: now.view_heap ^ 1, ..now }, warp), (now, !warp)] {
            let moved = Entry { facts, ..folder.entry(&[b"x"]) };
            assert_eq!(moved.read(), None);
            let moved = Entry { facts, ..folder.entry(&[b"y"]) };
            moved.write(b"body");
            assert_eq!(folder.entry(&[b"y"]).read(), None);
        }
        assert_eq!(entry.read().as_deref(), Some(&b"body"[..]));
    }

    #[test]
    fn outputs_are_the_signatures_count() {
        assert_eq!(outputs(&container(b"OSG1", &7u32.to_le_bytes())), Some(7));
        assert_eq!(outputs(&container(b"ISG1", &7u32.to_le_bytes())), None);
        assert_eq!(outputs(&container(b"OSG1", b"")), None);
        assert_eq!(outputs(b"not a container"), None);
    }
}
