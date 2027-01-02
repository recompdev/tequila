use super::*;
use super::super::gdeflate_loader::{Ask, Found, Store as _};
use super::super::handles::Content;
use crate::system::pools::tests::made;

/// The directory's words of a texture of one slice with `levels` (up to 15) of them, in 4 KiB or 64 KiB tiles.
fn words(width: u64, height: u64, levels: u64, format: u64, large: bool) -> (u64, u64) {
    let what = (width - 1) | (height - 1) << 14 | levels << 28 | format << 35 | 1 << 53;
    (what, if large { 0 } else { 0x0008_0000_0000_0000 })
}

fn entry((a, b): (u64, u64)) -> Entry {
    Entry { words: [a, b], name: 0 }
}

/// What the engine's own functions make of these (run apart from the game on the words of every texture of the game's files).
#[test]
fn a_texture_is_described_as_the_engine_describes_it() {
    let bc7 = described(&entry(words(1024, 512, 11, 98, false)));
    assert_eq!(bc7, [3, 0, 0, 0, 1024, 0, 512, 1 | 11 << 16, 98, 1, 0, 0x105, 0x30_0000, 0]);
    let large = described(&entry(words(1024, 512, 11, 98, true)));
    assert_eq!(large, [3, 0, 0, 0, 1024, 0, 512, 1 | 11 << 16, 98, 1, 0, 0x10A, 0x30_0000, 0]);
    // Sizes of blocks are whole ones, and the levels are of two numbers.
    let (a, b) = words(130, 66, 5, 71, false);
    assert_eq!(described(&entry((a | 3 << 32, b)))[4..9], [132, 0, 68, 1 | 8 << 16, 71]);
    assert_eq!(described(&entry(words(130, 66, 5, 28, false)))[4..9], [130, 0, 66, 1 | 5 << 16, 28]);
    // A format of depth is the one without a type, and nobody draws into the others either.
    assert_eq!(described(&entry(words(64, 64, 1, 40, false)))[8..13], [39, 1, 0, 0x105, 0]);
    // A cube's six sides, a volume's slices, one dimension.
    let of = |kind: u64, slices: u64| {
        let (a, b) = words(64, 64, 1, 71, false);
        described(&entry((a & !(3 << 53) | kind << 53 | (slices - 1) << 42, b)))
    };
    assert_eq!((of(2, 6)[0], of(2, 6)[7]), (3, 6 | 1 << 16));
    assert_eq!((of(3, 32)[0], of(3, 32)[7]), (4, 32 | 1 << 16));
    // (Its one row is a whole block's too.)
    assert_eq!((of(0, 1)[0], of(0, 1)[6]), (2, 4));
}

/// A game's folder with texture files, and a folder for the store.
struct Scene {
    root: PathBuf,
    options: Options,
    /// What the textures unpack to, by file and place.
    bytes: Vec<Vec<Vec<u8>>>,
}

const TEXTURES: [(u64, u64, u64, u64, bool); 4] = [(256, 256, 9, 98, true), (128, 64, 8, 71, false), (512, 256, 10, 98, true), (60, 36, 1, 28, false)];

impl Scene {
    fn new(tag: &str) -> Scene {
        let root = std::env::temp_dir().join(format!("tequila-prebuild-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let game = root.join("game");
        let mut all = Vec::new();
        for (file, path) in ["data/ttdb/ui/a.ttpf", "pack/story000/data/ttdb/b.ttpf"].into_iter().enumerate() {
            let bytes: Vec<Vec<u8>> = TEXTURES.iter().enumerate().map(|(n, &t)| {
                let image = tiles::layout(&described(&entry(words(t.0, t.1, t.2, t.3, t.4)))).unwrap();
                (0..image.size as usize).map(|i| (i.wrapping_mul(37 + n + 9 * file) ^ i >> 6) as u8).collect()
            }).collect();
            let listed: Vec<_> = TEXTURES.iter().zip(&bytes).enumerate().map(|(n, (&t, bytes))| {
                let (a, b) = words(t.0, t.1, t.2, t.3, t.4);
                (a, b, 100 * (file as u64 + 1) + n as u64, &bytes[..])
            }).collect();
            let path = game.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, made(&listed)).unwrap();
            all.push(bytes);
        }
        let options = Options { game, cache: root.join("cache"), only: None, most: None };
        Scene { root, options, bytes: all }
    }

    fn store(&self) -> PathBuf {
        self.root.join("store")
    }

    fn fill(&self, options: &Options, free: fn(&Path) -> Option<u64>, stop: impl Fn() -> bool) -> (Result<Ended, String>, Progress) {
        self.fill_to(Mode::Full, options, free, stop)
    }

    fn fill_to(&self, mode: Mode, options: &Options, free: fn(&Path) -> Option<u64>, stop: impl Fn() -> bool) -> (Result<Ended, String>, Progress) {
        let mut last = Progress::default();
        let packer = || Some(|raw: &[u8]| -> Result<Vec<u8>, String> { Ok(raw.to_vec()) });
        let ended = fill(options, mode, Format::default(), &self.store(), 2, free, stop, |p| last = *p, packer);
        (ended, last)
    }
}

impl Drop for Scene {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

const LEVELS: u64 = 2 * (9 + 8 + 10 + 1);
const PLENTY: fn(&Path) -> Option<u64> = |_| Some(1 << 40);

/// The point of it all: what is made before play is what play looks for, by the names the engine has for it.
#[test]
fn play_finds_every_level_that_was_made_before_it() {
    let scene = Scene::new("found");
    let (ended, last) = scene.fill(&scene.options, PLENTY, || false);
    assert_eq!(ended, Ok(Ended::Finished));
    assert_eq!((last.files, last.files_done, last.textures, last.textures_done), (2, 2, 8, 8));
    assert_eq!((last.made, last.there, last.failed, last.bytes_done), (LEVELS, 0, 0, last.bytes));

    for (file, path) in pools::files(&scene.options.game).iter().enumerate() {
        // The engine opens the file, and has a hash of its own for it that nobody else knows.
        let hash = 0xE000_0000 ^ std::process::id() << 4 ^ file as u32;
        bridge::note_pool(hash, pools::tests::opened_by_the_engine(path));
        for (index, &t) in TEXTURES.iter().enumerate() {
            let key = described(&entry(words(t.0, t.1, t.2, t.3, t.4)));
            let image = tiles::layout(&key).unwrap();
            let play = bridge::tests::play(Format::default(), &scene.store());
            let ask = Ask { content: Content { path: hash, index: index as u32 }, key, first: 0 };
            let Found::Here(found) = play.find(&ask) else { panic!("texture {index} of {} is not there", path.display()) };
            let read = Read { bytes: &scene.bytes[file][index], offset: 0, image: &image, shift: 0 };
            for (level, region) in found.levels.iter().enumerate() {
                let (region, mut laid) = (region.unwrap(), Vec::new());
                let raw = bridge::lay_mip(&read, level as u32, &mut laid).unwrap();
                assert_eq!(raw, Some(region.raw));
                assert_eq!(play.stored(&found, &region).unwrap(), laid, "level {level} of texture {index}");
            }
            // And another texture is not taken for it.
            let other = Ask { content: Content { index: index as u32 + 1, ..ask.content }, ..ask };
            assert!(matches!(play.find(&other), Found::Missing));
        }
    }
}

#[test]
fn a_run_that_was_stopped_goes_on_where_it_was() {
    let scene = Scene::new("stopped");
    let asked = AtomicUsize::new(0);
    // One thread's worth of work is over before this is asked often: what counts is that nothing made is made again.
    let (ended, first) = scene.fill(&scene.options, PLENTY, || asked.fetch_add(1, Relaxed) == 0);
    assert!(matches!(ended, Ok(Ended::Stopped | Ended::Finished)));
    let (ended, second) = scene.fill(&scene.options, PLENTY, || false);
    assert_eq!(ended, Ok(Ended::Finished));
    assert_eq!((second.there, second.made + second.there), (first.made, LEVELS));
    let (_, third) = scene.fill(&scene.options, PLENTY, || false);
    assert_eq!((third.made, third.there, third.bytes_done), (0, LEVELS, third.bytes));
}

#[test]
fn only_the_files_that_are_asked_for_are_made() {
    let scene = Scene::new("asked");
    let of = |only: Option<&str>, most| Options { game: scene.options.game.clone(), cache: scene.options.cache.clone(), only: only.map(str::to_owned), most };
    let (ended, last) = scene.fill(&of(Some("STORY000/data"), None), PLENTY, || false);
    assert_eq!((ended, last.files, last.made), (Ok(Ended::Finished), 1, LEVELS / 2));
    let (ended, last) = scene.fill(&of(None, Some(1)), PLENTY, || false);
    assert_eq!((ended, last.files, last.made), (Ok(Ended::Finished), 1, LEVELS / 2));
    assert!(scene.fill(&of(Some("nothing"), None), PLENTY, || false).0.unwrap_err().contains("no texture files named `nothing`"));
}

#[test]
fn what_is_seen_everywhere_comes_first() {
    let of = |path: &str| rank(Path::new(path));
    let order = [
        r"C:\g\data\ttdb\graphics\ttdb_graphics.ttpf", r"C:\g\data\ttdb\lighting\lighting.ttpf", r"C:\g\pack\story000\data\TTDB\VFX\ttdb_vfx.ttpf",
        r"C:\g\data\ttdb\ui\platform.ttpf", r"C:\g\data\ttdb\vehicles\a.ttpf", r"C:\g\data\ttdb\weapons\a.ttpf", r"C:\g\data\ttdb\peds\a.ttpf",
        r"C:\g\data\ttdb\props\a.ttpf", r"C:\g\data\ttdb\interiors\a.ttpf", r"C:\g\pack\x\data\ttdb\maps\a.ttpf", r"C:\g\data\ttdb\terrain\a.ttpf",
        r"C:\g\pack\x\data\ttdb\textures_loose.ttpf",
    ];
    assert_eq!(order.map(of), std::array::from_fn(|n| n));
}

/// A store with a cap takes the files in their order until nothing more fits, drops nothing, and keeps the first of them longest in play.
#[test]
fn a_store_with_a_cap_is_filled_up_to_it_and_no_further() {
    let scene = Scene::new("cap");
    // Five files of eight textures, about 3 MiB each. (By name `maps` would come before `ui`. A store this small takes no level of 512 KiB.)
    std::fs::remove_dir_all(&scene.options.game).unwrap();
    let shape = (512, 512, 10, 98, true);
    let (a, b) = words(shape.0, shape.1, shape.2, shape.3, shape.4);
    let key = described(&entry((a, b)));
    let image = tiles::layout(&key).unwrap();
    let mut paths = Vec::new();
    for (n, folder) in ["ui", "vehicles", "peds", "maps", "terrain"].into_iter().enumerate() {
        let bytes: Vec<u8> = (0..image.size as usize).map(|i| (i.wrapping_mul(31 + n) ^ i >> 7) as u8).collect();
        let path = scene.options.game.join(format!("data/ttdb/{folder}/x.ttpf"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let listed: Vec<_> = (0..8).map(|t| (a, b, 500 + 8 * n as u64 + t, &bytes[..])).collect();
        std::fs::write(&path, made(&listed)).unwrap();
        paths.push(path);
    }
    let mode = Mode::Bounded(10 << 20);
    let (ended, last) = scene.fill_to(mode, &scene.options, PLENTY, || false);
    assert_eq!((ended, percent(&last), last.failed), (Ok(Ended::Full), 100, 0), "{last:?}");
    let open = |mode| {
        let store = Store::open(&scene.store(), mode).unwrap().unwrap();
        store.flush().unwrap();
        store
    };
    let has = |store: &Store, path: &PathBuf, index: u32| {
        let (pool, mut reader) = (Pool::open(&scene.options.game, path).unwrap(), store.reader());
        (0..10).filter(|&level| reader.find(&bridge::pool_key(Format::default(), &pool.id, index, &key, level)).is_some()).count()
    };
    let store = open(mode);
    assert_eq!((store.stats().evicted, store.stats().entries), (0, last.made));
    assert!((8 << 20..=10 << 20).contains(&store.stats().on_disk), "{:?}", store.stats());
    assert_eq!([has(&store, &paths[0], 0), has(&store, &paths[0], 1), has(&store, &paths[1], 0)], [10; 3]);
    assert_eq!(has(&store, &paths[4], 7), 0);
    drop(store);

    // Once more: what is there stays. (A small level or two may still have fitted.)
    let (ended, again) = scene.fill_to(mode, &scene.options, PLENTY, || false);
    assert_eq!((ended, again.there >= last.made, again.there >= 160), (Ok(Ended::Full), true, true));

    // Play goes on in it: what it needs takes the room of what was made last.
    let store = open(mode);
    for n in 0..3u64 {
        let new = super::super::gdeflate_store::Key { archive_hash: n, entry_id: 1, mip_mask: 0, layout_version: 1 };
        store.put(new, 1 << 20, vec![n as u8; 250 << 10]).unwrap();
        store.flush().unwrap();
    }
    assert!(store.stats().evicted > 0);
    drop(store);
    let store = open(mode);
    assert_eq!(has(&store, &paths[0], 0), 10, "the first ones made are the last to go");
    drop(store);

    // A cap that everything fits under ends as no cap does.
    let roomy = Mode::Bounded(64 << 20);
    assert_eq!(scene.fill_to(roomy, &scene.options, PLENTY, || false).0, Ok(Ended::Finished));
    assert_eq!(open(roomy).stats().evicted, 0);
}

#[test]
fn a_drive_without_room_and_a_store_in_use_are_told_before_anything_is_made() {
    let scene = Scene::new("room");
    let (ended, last) = scene.fill(&scene.options, |_| Some(KEPT_FREE), || false);
    assert!(ended.unwrap_err().contains("not enough room"));
    assert_eq!(last, Progress::default());
    let open = Store::open(&scene.store(), Mode::Full).unwrap();
    assert!(scene.fill(&scene.options, PLENTY, || false).0.unwrap_err().contains("in use"));
    drop(open);
    // What is there needs no room.
    scene.fill(&scene.options, PLENTY, || false).0.unwrap();
    assert_eq!(scene.fill(&scene.options, |_| Some(1 << 20), || false).0, Ok(Ended::Finished));
}

/// A texture whose bytes make no sense is left out, and the others are made.
#[test]
fn a_damaged_texture_does_not_end_the_run() {
    let scene = Scene::new("damaged");
    let path = pools::files(&scene.options.game).remove(0);
    let mut bytes = std::fs::read(&path).unwrap();
    // The second texture's block is said to be packed, which it is not.
    let at = 16 + 8 * 2;
    let word = u64::from_le_bytes(bytes[at..at + 8].try_into().unwrap());
    bytes[at..at + 8].copy_from_slice(&(word | 8 << 26).to_le_bytes());
    std::fs::write(&path, bytes).unwrap();
    let (ended, last) = scene.fill(&scene.options, PLENTY, || false);
    assert_eq!((ended, last.failed, last.made), (Ok(Ended::Finished), 1, LEVELS - 8));
}

#[test]
fn the_launcher_is_told_how_far_it_is_and_can_stop_it() {
    let dir = std::env::temp_dir().join(format!("tequila-prebuild-embed-{}", std::process::id()));
    let p = Progress { files: 57, files_done: 3, bytes: 200 << 30, bytes_done: 50 << 30, packed: 40_200_000_000, made: 12, there: 5, textures: 9, textures_done: 2, left: Some(Duration::from_secs(1490)), ..Progress::default() };
    assert_eq!(line(&p), "PROGRESS 250/1000 Pre-building the Fast-Stream Cache, 25 %, 40.2 GB written, about 25 min left");
    // With a cap it goes by what fits, where that is over sooner.
    assert_eq!(percent(&Progress { room: Some((6 << 30, 8 << 30)), ..p }), 75);
    assert_eq!(percent(&Progress { room: Some((1 << 30, 32 << 30)), ..p }), 25);
    let shown = Shown::new(Some(dir.clone()));
    shown.show(&p);
    let state: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("state.json")).unwrap()).unwrap();
    assert_eq!((state["percent"].as_u64(), state["stepLine"].as_str()), (Some(25), Some("Texture files: 3 of 57")));
    assert!(!shown.cancelled());
    std::fs::write(dir.join("action.txt"), "quit").unwrap();
    assert!(shown.cancelled());
    shown.clear();
    assert!(!shown.cancelled() && !dir.join("state.json").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// The game's own files, if they are here (`LARP_GAME_DIR`, or where they are on the PC this was written on): they are only read.
fn game() -> Option<PathBuf> {
    let named = std::env::var_os("LARP_GAME_DIR").map(PathBuf::from);
    let game = named.unwrap_or_else(|| PathBuf::from(r"C:\Games\Grand Theft Auto VI\game"));
    game.join(r"data\ttdb\graphics\ttdb_graphics.ttpf").is_file().then_some(game)
}

/// One real file with each codec (`LARP_PC_DSTORAGE_DIR`; LZ4 needs no library): made, found by play, unpacked to the same bytes, and passed over the next time.
#[test]
fn a_file_of_the_games_is_made_found_and_passed_over() {
    let Some(game) = game() else {
        eprintln!("passed over: the game's files are not here");
        return;
    };
    let codecs = dstorage_dir().unwrap_or_default();
    for format in [Format::GDeflate, Format::Lz4] {
        if Encoder::open(format, &codecs).is_none() {
            eprintln!("passed over: {} without DirectStorage 1.4", format.name());
            continue;
        }
        one_file(&game, &codecs, format);
    }
}

fn one_file(game: &Path, codecs: &Path, format: Format) {
    let root = std::env::temp_dir().join(format!("tequila-prebuild-real-{}-{}", format.name(), std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let options = Options { game: game.to_owned(), cache: root.clone(), only: Some("ttdb_graphics.ttpf".into()), most: Some(1) };
    let run = || {
        let mut last = Progress::default();
        let packer = || {
            let mut codec = Encoder::open(format, codecs)?;
            Some(move |raw: &[u8]| codec.compress(raw, -1).map_err(|e| e.to_string()))
        };
        assert_eq!(fill(&options, Mode::Full, format, &root, 4, PLENTY, || false, |p| last = *p, packer), Ok(Ended::Finished));
        last
    };
    let first = run();
    assert!(first.made > 1000 && first.there == 0 && first.failed == 0, "{first:?}");
    let second = run();
    assert_eq!((second.made, second.there, second.failed), (0, first.made, 0));

    let path = game.join(r"data\ttdb\graphics\ttdb_graphics.ttpf");
    let pool = Pool::open(game, &path).unwrap();
    assert!(pool.entries.is_sorted_by_key(|e| e.name), "the engine would number its textures otherwise");
    let hash = 0xD000_0000 ^ std::process::id();
    bridge::note_pool(hash, pools::tests::opened_by_the_engine(&path));
    let (play, mut by, mut tiled) = (bridge::tests::play(format, &root), Unpacker::new().unwrap(), Vec::new());
    let (all, _) = textures(std::slice::from_ref(&pool));
    assert!(all.len() > 200);
    for t in all.iter().step_by(all.len() / 40) {
        let Found::Here(found) = play.find(&Ask { content: Content { path: hash, index: t.index }, key: t.key, first: 0 }) else {
            panic!("texture {} is not there", t.index)
        };
        pool.read(t.at, t.image.size, &mut tiled, &mut by).unwrap();
        let read = Read { bytes: &tiled, offset: 0, image: &t.image, shift: 0 };
        for (level, region) in found.levels.iter().enumerate() {
            let (region, mut laid) = (region.unwrap(), Vec::new());
            bridge::lay_mip(&read, level as u32, &mut laid).unwrap();
            let stored = play.stored(&found, &region).unwrap();
            let unpacked = match format {
                Format::GDeflate => super::super::gdeflate_encode::unpacked(codecs, &stored, region.raw as usize),
                Format::Lz4 => {
                    let mut out = vec![0; region.raw as usize];
                    super::super::lz4::unpack(&stored, &mut out).unwrap();
                    out
                }
            };
            assert_eq!(unpacked, laid, "level {level} of texture {}", t.index);
        }
    }
    drop(play);
    let _ = std::fs::remove_dir_all(&root);
}

/// `TEQUILA_PREBUILD_DUMP=<file>`: every texture's two words and what is made of them, to hold against the engine's own functions.
#[test]
#[ignore = "writes a list for a comparison by hand"]
fn what_is_made_of_every_texture() {
    let (Some(game), Some(to)) = (game(), std::env::var_os("TEQUILA_PREBUILD_DUMP")) else { return };
    let pools: Vec<Pool> = pools::files(&game).iter().map(|path| Pool::open(&game, path).unwrap()).collect();
    let mut all: Vec<[u64; 2]> = pools.iter().flat_map(|p| &p.entries).map(|e| [e.words[0], e.words[1] & !0x1F_FFFF]).collect();
    all.sort_unstable();
    all.dedup();
    let text: String = all.iter().map(|&words| {
        let key = console(&compact(words)).map(|word| format!("{word:x}")).join(" ");
        format!("{:x} {:x} {key}\n", words[0], words[1])
    }).collect();
    std::fs::write(to, text).unwrap();
    let (textures, counts) = textures(&pools);
    let (raw, levels) = textures.iter().fold((0, 0), |(raw, levels), t| (raw + t.bytes, levels + t.image.desc.mips as usize));
    let entries: usize = pools.iter().map(|p| p.entries.len()).sum();
    eprintln!("{} files, {entries} textures, {} kept with {levels} levels of {:.1} GB; files with none: {}", pools.len(), textures.len(), raw as f64 / GB, counts.iter().filter(|&&n| n == 0).count());
}
