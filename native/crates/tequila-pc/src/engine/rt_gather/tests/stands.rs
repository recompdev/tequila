//! What stands in the place of the engine's functions the walk calls. Those that write nothing down only answer, on any thread.

use super::*;

const BUILD_RECORD: usize = 0x74;
/// Of the record of the scene's own instance, the bits of the second word the walk sets. The two above are whatever its stack held, and the instance
/// function reads neither.
const SCENES_WORD: u64 = 0x3FFF_FFFF_FFFF_FFFF;

/// Everything a stand-in writes down.
pub(super) const CALLS: [&str; 28] = [
    "body geometry",
    "body geometry, its own",
    "build record",
    "composite",
    "entity record",
    "geometry",
    "grow",
    "height",
    "instance",
    "instance, a body's",
    "instance, a strand or place",
    "instance, beside a body",
    "instance, the scene's",
    "kind 0 or 21",
    "kind 2",
    "kind 23",
    "kind 25",
    "kind 8",
    "kind record",
    "mark",
    "near",
    "simple model",
    "simple model, a strand",
    "tag row",
    "tagged",
    "tail",
    "touch",
    "touch, the second form",
];

/// Where each goes, and which.
pub(super) fn all(places: &Places) -> Vec<(usize, usize)> {
    macro_rules! stand {
        ($($name:ident)*) => { vec![$((places.$name, $name as *const () as usize)),*] };
    }
    let mut all = stand! {
        tan handle_flag model_test_a model_test_b kind9_pool kind9_second body_picture strand_room pool_room curve geometry instance kind_0 kind_25
        kind_8 kind_2 kind_23 composite simple_model near tail tagged build_record entity_record tag_row touch touch_second height_place kind_record
        body_geometry_own body_geometry_of mark grow_marked_rows
    };
    all.extend([places.part_near, places.part_far].map(|at| (at, part_holds as *const () as usize)));
    all
}

fn say(what: &'static str, with: &[u64]) {
    if !QUIET.load(Relaxed) {
        SAID.lock().unwrap().calls.push(Call(what, with.to_vec()));
    }
}

fn number() -> u64 {
    if QUIET.load(Relaxed) { 1 } else { SAID.lock().unwrap().numbers.next() }
}

/// (An import of the program's, which is not bound here.)
extern "C" fn tan(radians: f32) -> f32 {
    radians.tan()
}
/// (The engine's low byte is 0 or 1, and what stands above it is anything.)
extern "system" fn handle_flag(handle: u32) -> u32 {
    mixed(handle.into()) as u32 & 0xFFFF_FF01
}
/// (Both say no without the flag's bit 0 and for a model without entries, as the engine's do: the walk here does not ask then.)
extern "system" fn model_test_a(model: u64, flag: u8) -> u8 {
    if flag & 1 == 0 || get::<u16>(model + 0x18) == 0 { 0 } else { (!mixed(model).is_multiple_of(4)).into() }
}
extern "system" fn model_test_b(model: u64, flag: u8) -> u8 {
    if flag & 1 == 0 || get::<u16>(model + 0x18) == 0 { 0 } else { (mixed(model) >> 8) as u8 & 3 }
}
extern "system" fn kind9_pool(id: u32) -> u64 {
    POOL_9.load(Relaxed) + u64::from(id % 4) * 0x100
}
extern "system" fn kind9_second(key: u32, flags: u8) -> u64 {
    if (key + u32::from(flags)).is_multiple_of(4) { 0 } else { MODELS_9.load(Relaxed) + u64::from(key % 3) * 0x100 }
}
extern "system" fn body_picture(out: *mut [u64; 3], id: u32) -> *mut [u64; 3] {
    let picture = if id.is_multiple_of(5) { 0 } else { PICTURES.load(Relaxed) + u64::from(id % 5) * 0x40 };
    // SAFETY: the caller's room.
    unsafe { out.write_unaligned([picture, 0, 0]) };
    out
}
extern "system" fn strand_room() -> u32 {
    STRAND_ROOM.load(Relaxed)
}
extern "system" fn pool_room() -> u32 {
    POOL_ROOM.load(Relaxed)
}
extern "system" fn curve(kind: u8, size: f32, distance: f32) -> f32 {
    f32::from(kind) + size * 0.5 + distance * 0.125
}
extern "system" fn part_holds(_: u64) -> u64 {
    0
}

extern "system" fn geometry(
    scene: u64,
    entity: u64,
    piece: u64,
    level: u32,
    local: *const u16,
    v528: u64,
    v530: u64,
    flags: u32,
    a9: u32,
    which: u32,
    v318: u32,
    v5a8: u32,
    z13: u64,
    z14: u64,
    z15: u64,
    attached: u64,
    counted: u32,
    a18: u8,
    bit56: u8,
    a20: u32,
    a21: u32,
) -> u64 {
    if !QUIET.load(Relaxed) {
        // SAFETY: the walk's word.
        let local = unsafe { local.read_unaligned() };
        #[rustfmt::skip]
        say("geometry", &[
            scene, entity, piece, level.into(), local.into(), v528, v530, flags.into(), a9.into(), which.into(), v318.into(), v5a8.into(), z13, z14, z15,
            attached, counted.into(), a18.into(), bit56.into(), a20.into(), a21.into(),
        ]);
    }
    // (To measure, always the same three: what the engine's own function takes is not the walk's.)
    let of = if QUIET.load(Relaxed) { 0 } else { entity.wrapping_mul(31) ^ piece.wrapping_mul(7) };
    let key = mixed(of ^ (u64::from(which) + 1)) | 1;
    if key % 23 == 5 {
        return 0;
    }
    // The engine's table: its groups, the tags of a group, a key and its record in a place.
    let table = global(0x840_D850) + 16 * u64::from(get::<u32>(global(0x840_D8A8)));
    let (groups, base) = (u64::from(get::<u32>(table)), get::<u64>(table + 8));
    let hash = mixed(key) as u32;
    let (tag, mut at) = (hash as u8 & 0x7F, u64::from(hash >> 7));
    let word = global(0x840_D918);
    loop {
        let group = base + (at & (groups - 1)) * GROUP;
        for k in 0..16 {
            let place = group + 0x10 + PLACE * k;
            match get::<u8>(group + k) {
                t if t == tag && get::<u64>(place) == key => return place + 8,
                0x80 => {
                    put(group + k, tag);
                    put(place, key);
                    // One without a build record of its own as yet, or one that has it.
                    let own = if key.is_multiple_of(3) { 0x0123 } else { 0xFFFF };
                    put(place + 8, own << 16 | (key >> 8) as u32 & 0xFFFF);
                    put(place + 16, key);
                    put(place + 24, key | 1 << 63);
                    put(word, get::<u16>(word).wrapping_add((key >> 40) as u16 % 3));
                    return place + 8;
                }
                _ => {}
            }
        }
        at += 1;
    }
}

extern "system" fn instance(
    scene: u64,
    record: u64,
    geometry: u64,
    rows: *const [u64; 8],
    a5: u32,
    a6: u8,
    mask: u8,
    a8: u32,
    a9: u64,
    a10: u8,
    a11: u8,
    a12: u8,
    a13: u8,
) -> u32 {
    if QUIET.load(Relaxed) {
        return 1;
    }
    // SAFETY: the walk's rows, aligned as the engine wants them.
    let rows = unsafe { rows.read() };
    let mut said = SAID.lock().unwrap();
    {
        let mut with = vec![scene, geometry, a5.into(), a6.into(), mask.into(), a8.into(), a9, a10.into(), a11.into(), a12.into(), a13.into()];
        if said.memory.contains(&record) {
            with.push(record);
        } else {
            // The scene's own, on the caller's stack.
            let [a, b, c]: [u64; 3] = get(record);
            with.extend([a, b & SCENES_WORD, c]);
        }
        with.extend(rows);
        said.calls.push(Call("instance", with));
    }
    let n = said.numbers.next();
    if n % 29 == 3 {
        return u32::MAX;
    }
    // It counts in the slots of the scene.
    let counts = get::<u64>(scene + 0x38) + 4 * ((n >> 8) % 64);
    put(counts, get::<u32>(counts) + 1);
    said.instances = (said.instances + 1) % 0x4000;
    said.instances
}

/// One that does all of a record: an instance's number, or none.
fn whole(what: &'static str, with: &[u64]) -> u32 {
    say(what, with);
    let n = number();
    if n.is_multiple_of(5) { u32::MAX } else { n as u32 % 0x4000 }
}
extern "system" fn kind_0(scene: u64, record: u64) -> u32 {
    whole("kind 0 or 21", &[scene, record])
}
extern "system" fn kind_25(scene: u64, record: u64) -> u32 {
    whole("kind 25", &[scene, record])
}
extern "system" fn kind_8(scene: u64, record: u64) -> u32 {
    whole("kind 8", &[scene, record])
}
extern "system" fn kind_2(scene: u64, record: u64, third: u32) -> u32 {
    whole("kind 2", &[scene, record, third.into()])
}
extern "system" fn kind_23(scene: u64, record: u64, third: u32) -> u32 {
    whole("kind 23", &[scene, record, third.into()])
}
extern "system" fn composite(scene: u64, record: u64, third: u32, level: u32, fifth: u8) -> u32 {
    // It counts the composites it handles.
    let child = get::<u64>(scene + 0xE0);
    let of = if child != 0 && get::<u64>(record + 8) & 0x8000 != 0 { child } else { scene };
    put(of + 0x110, get::<u32>(of + 0x110) + 1);
    whole("composite", &[scene, record, third.into(), level.into(), fifth.into()])
}
extern "system" fn simple_model(scene: u64, record: u64, third: u32, level: u32, fifth: u32, a6: u8, a7: u8, eighth: u8) -> u32 {
    whole("simple model", &[scene, record, third.into(), level.into(), fifth.into(), a6.into(), a7.into(), eighth.into()])
}
extern "system" fn near(scene: u64, record: u64, a3: u32, a4: u32, a5: u16, a6: u32, out: *mut u32, a8: u8) -> u8 {
    // SAFETY: the walk's word, or none.
    let was = if out.is_null() { 1 } else { u64::from(unsafe { out.read() }) + 2 };
    say("near", &[scene, record, a3.into(), a4.into(), a5.into(), a6.into(), was, a8.into()]);
    let n = number();
    if n.is_multiple_of(3) {
        return 0;
    }
    if n & 0x100 != 0 {
        let word = global(0x840_D918);
        put(word, get::<u16>(word).wrapping_add(1));
    }
    if !out.is_null() && n & 0x200 != 0 {
        // SAFETY: as above.
        unsafe { out.write((n >> 32) as u32 % 0x4000) };
    }
    1
}
extern "system" fn tail(scene: u64) {
    say("tail", &[scene]);
}
extern "system" fn tagged(entity: u64, pointer: u64, count: u32) -> u8 {
    say("tagged", &[entity, pointer, count.into()]);
    u8::from(!number().is_multiple_of(4))
}
extern "system" fn build_record(request: u64, out: *mut [u8; BUILD_RECORD], third: u32, fourth: u32, fifth: u32, sixth: u8) {
    // (The engine leaves some of the request as its stack had it.)
    let mut with: Vec<u64> = (0..0x98 / 8).map(|i| get(request + 8 * i)).collect();
    with.extend([u64::from(get::<u16>(request + 0x98)), get::<u32>(request + 0xA0).into(), third.into(), fourth.into(), fifth.into(), sixth.into()]);
    say("build record", &with);
    let n = number();
    // SAFETY: the caller's room.
    unsafe { out.write(std::array::from_fn(|i| (n >> (i % 8 * 8)) as u8 ^ i as u8)) };
}
extern "system" fn entity_record(entity: u64) -> u64 {
    RECORDS_ASKED.fetch_add(1, Relaxed);
    // (So does the engine's: the walk here does not ask then.)
    if get::<u16>(entity + 0x11C) == 0xFFFF && get::<u8>(entity + 0x127) & 0x10 == 0 {
        return 0;
    }
    // It looks up a table and changes nothing. For these two kinds the engine asks and then takes a field of the entity's own instead: the walk here
    // does not ask.
    if !matches!(get::<u8>(entity + 0x138), 0x12 | 0x13) {
        say("entity record", &[entity]);
    }
    mixed(entity)
}
extern "system" fn tag_row(entity: u64) {
    say("tag row", &[entity]);
}
extern "system" fn touch(table: u64, second: u32) {
    say("touch", &[table, second.into()]);
}
extern "system" fn touch_second(table: u64, second: u32) {
    say("touch, the second form", &[table, second.into()]);
}
extern "system" fn height_place(table: u64, place: u64, key: *const i32) -> u64 {
    // SAFETY: the walk's key.
    let key = unsafe { key.read() } as u32;
    say("height", &[table, key.into()]);
    let (groups, base) = (u64::from(get::<u32>(table)), get::<u64>(table + 8));
    let hash = prep::mix32(key);
    let mut at = u64::from(hash >> 7);
    loop {
        let group = at & (groups - 1);
        if let Some(k) = (0..16).find(|k| get::<u8>(base + group * 0x90 + k) == 0x80) {
            put(base + group * 0x90 + k, hash as u8 & 0x7F);
            put(place, base);
            put(place + 0xC, (group << 4 | k) as u32);
            put(place + 0x10, 1u8);
            return place;
        }
        at += 1;
    }
}
extern "system" fn kind_record(record: u64, pointer: u64, count: u32, fourth: u32) {
    say("kind record", &[record, pointer, count.into(), fourth.into()]);
}
fn body(what: &'static str, entity: u64, of: u64) -> u64 {
    say(what, &[entity, of]);
    let n = number();
    if n.is_multiple_of(4) { 0 } else { global(0x840_DBC0) + 0x40 + n % 4 }
}
extern "system" fn body_geometry_own(entity: u64, of: u64) -> u64 {
    body("body geometry, its own", entity, of)
}
extern "system" fn body_geometry_of(entity: u64, of: u64) -> u64 {
    body("body geometry", entity, of)
}
extern "system" fn mark(body: u64, pair: u64) {
    say("mark", &[body, get(pair)]);
}
extern "system" fn grow_marked_rows(capacity: u32) {
    say("grow", &[capacity.into()]);
    put(global(0x840_D890), capacity);
    put(global(0x840_D898), SPARE_ROWS.load(Relaxed));
}

/// Behind an entity's own bytes: what its class's getters answer.
pub(super) mod side {
    pub const MATRIX: u64 = 0xC00;
    pub const BOUNDS: u64 = 0xC40;
    pub const CENTRE: u64 = 0xC80;
    pub const FADE: u64 = 0xC90;
    pub const SHAPE_SWITCH: u64 = 0xCA0;
    pub const SHAPE: u64 = 0xCA8;
    pub const SHAPE_OTHER: u64 = 0xCB0;
    pub const ALL: u64 = 0xCC0;
}

fn rows(entity: u64, from: u64, out: *mut [u64; 8], bytes: usize) -> *mut [u64; 8] {
    // SAFETY: the caller's room, of so many bytes.
    unsafe { std::ptr::copy_nonoverlapping((entity + from) as *const u8, out.cast(), bytes) };
    out
}
pub(super) extern "system" fn id(entity: u64, out: *mut u32) -> *mut u32 {
    // SAFETY: the caller's room.
    unsafe { out.write(get(entity + 0x100)) };
    out
}
pub(super) extern "system" fn matrix(entity: u64, out: *mut [u64; 8]) -> *mut [u64; 8] {
    rows(entity, side::MATRIX, out, 0x40)
}
pub(super) extern "system" fn bounds(entity: u64, out: *mut [u64; 8]) -> *mut [u64; 8] {
    rows(entity, side::BOUNDS, out, 0x40)
}
pub(super) extern "system" fn centre(entity: u64, out: *mut [u64; 8]) -> *mut [u64; 8] {
    rows(entity, side::CENTRE, out, 0x10)
}
pub(super) extern "system" fn fade(entity: u64, out: *mut [u64; 8]) -> *mut [u64; 8] {
    rows(entity, side::FADE, out, 0x10)
}
pub(super) extern "system" fn fade_first(_: u64) -> f32 {
    1.0
}
pub(super) extern "system" fn shape_switch(entity: u64) -> u8 {
    get(entity + side::SHAPE_SWITCH)
}
pub(super) extern "system" fn shape(entity: u64) -> u64 {
    get(entity + side::SHAPE)
}
pub(super) extern "system" fn shape_other(entity: u64) -> u64 {
    get(entity + side::SHAPE_OTHER)
}
