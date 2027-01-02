//! The table of everything the journal can write down.
//!
//! An entry: its number (never used again for anything else), its name, its area, the level from which on it is written, what it is in plain words, and
//! its fields with their units. [`crate::note!`] with the entry's name writes one down; there is nothing else to do for a new one.
//!
//! What only grows ([`crate::units::Total`] and the like) counts from the start of the game, so that a record that was dropped loses nothing.
use crate::Area;
use crate::units::{self, Form, Unit};

/// The most fields a kind can have.
pub const MOST: usize = 12;

/// A field as a file describes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Field {
    pub name: &'static str,
    pub unit: &'static str,
    pub form: Form,
}

/// Something that can be written down.
pub trait Kind {
    const NUMBER: u16;
    const AREA: Area;
    const LEVEL: u8;
    const FIELDS: usize;
    fn words(&self, to: &mut [u64; MOST]);
}

/// An entry of the table.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    pub number: u16,
    pub name: &'static str,
    pub area: Area,
    pub level: u8,
    pub says: &'static str,
    pub fields: &'static [Field],
}

macro_rules! kinds {
    ($($number:literal $name:ident $area:ident $level:literal $says:literal { $($field:ident: $unit:ident),* $(,)? })*) => {
        $(
            #[doc = $says]
            #[derive(Clone, Copy, Debug)]
            pub struct $name { $(pub $field: <units::$unit as Unit>::Value),* }

            impl Kind for $name {
                const NUMBER: u16 = $number;
                const AREA: Area = Area::$area;
                const LEVEL: u8 = $level;
                const FIELDS: usize = [$(stringify!($field)),*].len();
                fn words(&self, to: &mut [u64; MOST]) {
                    const { assert!(Self::FIELDS <= MOST) };
                    let all = [$(<units::$unit as Unit>::bits(self.$field)),*];
                    to[..all.len()].copy_from_slice(&all);
                }
            }
        )*

        /// All entries.
        pub static KINDS: &[Entry] = &[$(Entry {
            number: $number,
            name: stringify!($name),
            area: Area::$area,
            level: $level,
            says: $says,
            fields: &[$(Field { name: stringify!($field), unit: <units::$unit as Unit>::NAME, form: <units::$unit as Unit>::FORM }),*],
        }),*];
    };
}

#[cfg(test)]
pub(crate) use kinds;

kinds! {
    1 Itself Always 1 "What the journal costs: records written and dropped for want of room, its own thread's work, its time in the game's threads" {
        written: Total, dropped: Total, bytes: TotalBytes, thread: TotalTime, in_frames: TotalTime, longest_in_a_frame: Time, memory: Bytes
    }
    153 OwnWork Always 1 "What one part of the journal worked in the game's threads, how often, and the longest of these" { part: OwnPart, time: TotalTime, times: Total, longest: Time }
    2 Frames Always 1 "How fast it runs: the engine's own frames since the last record, and how long the slowest hundredth of the last minute's took on average" {
        frames: Count, time: Time, longest: Time, slow_hundredth: Time, with_generated: Count, frame: Number, draws: Total, in_the_world: Count
    }
    3 LongFrame Always 1 "A frame that took half as long again as usual, or longer; what is left when its longest wait is taken away is unexplained" {
        shown: Number, took: Time, usual: Time, unexplained: Time
    }
    4 HeldUp Always 1 "What may have held that frame up: the longest one of its kind, for how long there was any, how many" {
        shown: Number, what: Held, longest: Time, together: Time, times: Count
    }
    5 Place Always 1 "Where the camera is, and how fast it moves" { x: Metres, y: Metres, z: Metres, speed: MetresPerSecond }
    6 Moment Always 1 "The game's own time of day and weather (its number, the one it turns to, how far), and whether a menu or the map is open or it loads" {
        hour: Number, minute: Number, weather: Number, next_weather: Number, turned: Percent, in_a_menu: Count, loading: Count
    }
    10 CardMemory Vram 1 "The card's memory as Windows counts it for this program: its own, the PC's beside it, and what Windows moved out" {
        used: Bytes, budget: Bytes, beside: Bytes, beside_budget: Bytes, moved_out: Bytes
    }
    11 CardPools Vram 1 "What Tequila keeps in the card's memory: textures of the game's files and what is free in their heaps, textures the engine draws into, buffers, structures for rays" {
        files: Bytes, free: Bytes, targets: Bytes, buffers: Bytes, rays: Bytes
    }
    12 OwnTextures Vram 1 "The engine's own textures: made, made again, given up, given back because they were idle, and those that got no memory" {
        made: Total, again: Total, released: Total, rested: Total, rested_bytes: TotalBytes, failed: Total
    }
    13 Target Vram 3 "A texture the engine makes itself is there: its shape, the bytes behind it (with what shaders write in its place), and the frame it was last used in" {
        target: Number, width: Number, height: Number, depth: Number, mips: Number, format: Number, samples: Number, flags: Number, bytes: Bytes, used: Number
    }
    14 TargetGone Vram 3 "One of them is gone: how long it was there, and for how long nothing had used it" { target: Number, bytes: Bytes, lived: Time, idle: Time }
    15 TargetIdle Vram 3 "Dry run, nothing is freed: one of them could go now, or was needed again after all, and for how long nothing had used it until then" {
        target: Number, answer: Answer, bytes: Bytes, idle: Time, idle_frames: Count
    }
    16 Targets Vram 1 "The engine's own textures: all, those nothing has used for 300 frames (idle; unsure: a view that stays shows it, and nobody would hear of every use), and how often one was idle and how often one of those was needed again" {
        targets: Count, bytes: Bytes, idle: Count, idle_bytes: Bytes, unsure: Count, unsure_bytes: Bytes, freed: Total, freed_bytes: TotalBytes, needed: Total, needed_bytes: TotalBytes
    }
    17 TargetLook Vram 3 "One of the larger ones now and then: whether it could go, its age, how long it is unused, and in the frames that were watched where in the frame it is first and last used and what happens to it first" {
        target: Number, answer: Answer, bytes: Bytes, age: Time, idle: Time, first: Percent, last: Percent, begins: Begins, lists: Count, frames: Count, aside: Count, stays: Count
    }
    18 TargetShare Vram 1 "One frame that was watched: bytes of the engine's own textures in it, of those that begin it cleared (sure) or written (maybe), and the most of these that are needed at a time" {
        lists: Count, used: Count, used_bytes: Bytes, unused_bytes: Bytes, sure_bytes: Bytes, sure_need: Bytes, maybe_bytes: Bytes, maybe_need: Bytes, kept_bytes: Bytes, aside_bytes: Bytes, stays_bytes: Bytes
    }
    19 CardHoles Vram 1 "Memory of the card that is reserved: heaps for buffers and what of them is dealt out, those with nothing in them, and the same for rays" {
        buffer_heaps: Bytes, buffers: Bytes, empty_heaps: Bytes, ray_heaps: Bytes, rays: Bytes
    }
    101 MemoryMaker Vram 2 "Who made memory with the card's device: what each has there on the card and beside it, in how many pieces" {
        maker: Maker, card: Bytes, card_pieces: Count, beside: Bytes, beside_pieces: Count
    }
    102 Buffers Vram 1 "The engine's buffers, all and those of 4 MiB and more (several can show the same bytes)" { buffers: Count, bytes: Bytes, large: Count, large_bytes: Bytes }
    103 LargeBuffer Vram 3 "A buffer of 4 MiB or more is there, or gone: by its address in the engine's memory" { buffer: Number, bytes: Bytes, there: Count, lived: Time }
    104 WrongFree Vram 3 "A texture of the engine's was needed after nothing had used it for 300 frames, and what is done with it first: read (without it the picture would have been wrong), written or cleared (only time lost). Really: Tequila had given it back, and making it anew took so long; else it is only a thought" {
        target: Number, bytes: Bytes, idle: Time, idle_frames: Count, begins: Begins, aside: Count, really: Count, took: Time
    }
    105 WrongShare Vram 3 "On paper two textures of the engine's had the same memory, and that would have gone wrong: the texture, the other one if it is about that, and in how many watched frames it had gone well" {
        plan: Number, target: Number, other: Number, bytes: Bytes, why: Why, held: Count
    }
    106 SharePlan Vram 1 "On paper: textures of the engine's that would take turns in the same memory (plan 0: only those cleared first, 1: also those written first), what they have now and what they would need, frames it was held against, and what would have gone wrong" {
        plan: Number, textures: Count, bytes: Bytes, places: Count, need: Bytes, frames: Total, wrong: Total, wrong_bytes: TotalBytes, barred: Count, barred_bytes: Bytes
    }
    107 DepthCopies Vram 1 "What shaders write in place of a depth texture: made, made again after it went, gone because nobody wrote it, and not made for want of memory" {
        made: Total, again: Total, went: Total, went_bytes: TotalBytes, refused: Total
    }
    108 BufferKind Vram 2 "The engine's buffers by what they are for, no byte twice: all, those beside the card, those the card has alone (the processor has no memory there), those of which nobody heard a use for 10, 60 and 180 seconds (a program can use some unheard), those of which nobody ever did for a minute, and what came and went" {
        what: Group, pieces: Count, bytes: Bytes, beside: Bytes, alone: Bytes, idle_10: Bytes, idle_60: Bytes, idle_180: Bytes, never: Bytes, came_bytes: TotalBytes, went_bytes: TotalBytes
    }
    109 BufferUse Vram 2 "One frame that was watched: what bytes of buffers were used for, in how many stretches and buffers, no byte twice, and stretches too wide to say of which buffer they are" {
        what: Use, ranges: Count, pieces: Count, bytes: Bytes, wide: Count
    }
    110 BufferSize Vram 3 "The engine's buffers now and then, by what they are for and by size (from so many bytes on), and those of which nobody heard a use for a minute" {
        what: Group, least: Bytes, pieces: Count, bytes: Bytes, idle_60: Bytes
    }
    111 LargeBufferLook Vram 3 "A buffer of 4 MiB or more now and then: what the engine lets it be bound as (bound: its own bits), every use so far (a bit for each of the list use), its age, how long nobody heard of a use, how much of it was ever used, and the last program that computed with it" {
        buffer: Number, bytes: Bytes, what: Group, bound: Number, alone: Count, uses: Number, age: Time, idle: Time, touched: Percent, program_high: Number, program_low: Number
    }
    112 RayStructures Vram 1 "Structures for rays: how many, their bytes and those kept beside them, and of the first those that were made smaller, that are not built, and that lie in the engine's own stretch" {
        structures: Count, bytes: Bytes, beside: Bytes, small: Bytes, bare: Bytes, dealt: Bytes
    }
    20 PictureSize Picture 1 "How large the picture is, how large the engine draws it, and how many generated ones are wanted for each" {
        width: Number, height: Number, drawn_width: Number, drawn_height: Number, generated: Number
    }
    21 FileTextures Picture 1 "Textures of the game's files: made finer and coarser, changes that came to nothing, shown, and the time from their first bytes until then" {
        finer: Total, coarser: Total, came_to_nothing: Total, shown: Total, way: TotalTime, longest_way: Time
    }
    90 TreeChange Picture 3 "A tree in sight was drawn in another detail: how far away, where the game's rule has that border, and over how many frames it faded" {
        tree: Number, view: View, from: Detail, to: Detail, distance: Metres, border: Metres, faded: Count, missed: Count, new_rule: Count, size: Pixels, speed: MetresPerSecond, model: Number
    }
    91 Trees Picture 3 "The trees the card was given to choose the detail of, by view: how many a frame, their changes in sight and out of it, and groups that could not be read" {
        view: View, looks: Total, groups: Total, trees: Total, in_sight: Total, out_of_sight: Total, unread: Total, flags: Number
    }
    92 ObjectChange Picture 3 "An object in sight was drawn in another detail: how far away, where the game's rule has that border, and over how many frames it faded" {
        object: Number, view: View, from: Detail, to: Detail, distance: Metres, border: Metres, faded: Count, missed: Count, size: Pixels, speed: MetresPerSecond, model: Number, place: Number
    }
    93 ObjectLooks Picture 3 "The objects the game chose the detail of one by one, by view: how many a frame, their changes in sight and out of it, and those not understood" {
        view: View, looks: Total, objects: Total, in_sight: Total, out_of_sight: Total, unread: Total, off_place: Total, no_room: Total
    }
    94 LampShadow Picture 3 "What a lamp in sight lights got a shadow, lost it, or got one of another size: how far away, and over how many frames it faded in or out" {
        lamp: Number, from: ShadowSize, to: ShadowSize, distance: Metres, reach: Metres, faded: Count, with_the_lamp: Count, lamp_in_sight: Count, size: Pixels, speed: MetresPerSecond, picked: Count, place: Number
    }
    95 LampShadows Picture 3 "The lamps the engine picked for a shadow: how many there were, wanted one and got one, by its size, how many can, and those in sight that got none" {
        looks: Total, lamps: Total, wanting: Total, picked: Total, quarter: Total, half: Total, full: Total, double: Total, room: Count, without: Total, in_sight: Total, out_of_sight: Total
    }
    96 SunShadows Picture 3 "The sun's shadows: how wide their map is, where each of the four zones ends, how much ground a pixel of the map covers there, and how often one jumped" {
        looks: Total, map: Number, half_wanted: Total, jumps: Total, end_1: Metres, end_2: Metres, end_3: Metres, end_4: Metres, pixel_1: Metres, pixel_2: Metres, pixel_3: Metres, pixel_4: Metres
    }
    97 SunJump Picture 3 "A zone of the sun's shadows was quite another one from one frame to the next: where it ends, how much ground a pixel covers, how wide the map is" {
        zone: Number, from: Metres, to: Metres, pixel_from: Metres, pixel_to: Metres, map_from: Number, map_to: Number, speed: MetresPerSecond
    }
    98 Textures Picture 3 "The textures of the game's files that are wanted now: how many the budget holds back, wait to be asked for or are on their way, and what is missing for it" {
        wanted: Count, for_budget: Count, waiting: Count, on_their_way: Count, missing_for_budget: Bytes, missing_waiting: Bytes, groups: Count, groups_held_back: Count, pressed: Count, reserve: Bytes, unread: Count
    }
    99 TextureChange Picture 3 "A texture became coarser than wanted, or was so and changed: what it is wanted at, allowed and loaded, in levels (one more is twice as wide), of how many" {
        texture: Number, from: TextureState, to: TextureState, wanted: Count, allowed: Count, loaded: Count, levels: Count, width: Number, height: Number, missing: Bytes, lasted: Time
    }
    100 TextureQueue Picture 3 "How often a texture was looked at for the engine's queue, and why not taken: too many new ones, too many, too much memory at once, busy, over the budget, queue full" {
        asked: Total, first_ones: Total, entries: Total, pages: Total, busy: Total, added: Total, over_budget: Total, full: Total
    }
    30 CardWork Card 1 "How much of a frame the card works on Tequila's lists, and how warm it is" { busy: Percent, warm: Celsius }
    40 ProcessorWork Processor 1 "How busy the processor is: with the game, with everything" { game: Percent, all: Percent }
    50 Ram Ram 1 "The PC's memory: what is the game's alone, in it or put away on the SSD, and what is free" { game: Bytes, free: Bytes }
    51 Streamed Ram 1 "The engine's pool for what it streams: in use, how large it may be, and how often it had no room" { used: Bytes, budget: Bytes, refused: Total }
    60 Reads Ssd 1 "What was read for the game: how often from its files, how much there and unpacked, the time from asked to done, and what did not work" {
        files: Total, failed: Total, stored: TotalBytes, unpacked: TotalBytes, waited: TotalTime, longest: Time
    }
    70 Programs Shaders 1 "Programs for the card: compiled, taken from disk, still waiting, failed, the time their threads took, and draws left out for want of one" {
        compiled: Total, from_disk: Total, waiting: Count, failed: Total, time: TotalTime, left_out: Total
    }
    113 CardState Card 2 "How the card stands, as NVIDIA's library says: the power it takes and may take, its clocks and the highest there is, what holds them down, its fan, and how long the asking took" {
        power: Watts, limit: Watts, clock: Megahertz, most_clock: Megahertz, memory_clock: Megahertz, slowed: Slowed, fan: Percent, asked: Time
    }
    114 CardPace Card 2 "For how long the card worked on Tequila's lists, for how long it had none between two of them, how often, and the longest time without since the last record" {
        worked: TotalTime, without: TotalTime, times: Total, longest: Time
    }
    115 FrameWork Processor 2 "What the program's threads worked in a frame: the main thread, the one that draws, the busiest of those that record, all workers, those that read files, all others" {
        shown: Number, took: Time, main: Time, draws: Time, records: Time, workers: Time, reads: Time, others: Time
    }
    116 Threads Processor 2 "The program's threads by what they are for: how many, what they and the busiest one worked since the last record (100: one processor), and how many stood ready without one" {
        role: Role, threads: Count, worked: Percent, busiest: Percent, ready: Count
    }
    117 OtherPrograms Processor 2 "What the PC's other programs worked since the last record, by their kind (100: one processor)" { program: Program, programs: Count, worked: Percent }
    118 LookedAt Processor 2 "A frame that did not end, so all threads were looked at (long 0: a usual one, to compare): from when on, how often, what other programs worked, the most threads without a processor; what the looking cost, and the longest of each of its steps: asking Windows, opening new threads, their stacks" {
        shown: Number, long: Count, took: Time, first: Time, looks: Count, programs: Time, ready: Count, hard_faults: Count, cost: Time, asking: Time, meeting: Time, looking: Time
    }
    119 ThreadLook Processor 2 "What a thread did while that frame went on: how it stood and where, in how many looks, the first and the last of them, and what it worked in the whole frame" {
        shown: Number, thread: Number, role: Role, standing: Standing, reason: Number, stack: Number, looks: Count, first: Time, last: Time, worked: Time
    }
    120 ProgramLook Processor 2 "What the PC's other programs worked while that frame went on, by their kind" { shown: Number, program: Program, worked: Time }
    121 Paging Ram 2 "How often a page had to come from the SSD (hard) or only be shown again, and what of the program is in the PC's memory" {
        hard: Total, all: Total, in_memory: Bytes
    }
    122 ReadStages Ssd 2 "Where the time of the reads from the game's files went: waiting for a thread, the SSD (or Windows' copy in memory), the rest (mostly unpacking); how many of each urgency" {
        waited: TotalTime, disk: TotalTime, rest: TotalTime, urgent: Total, soon: Total, sometime: Total, longest_wait: Time, longest_disk: Time, longest_rest: Time
    }
    123 SlowRead Ssd 2 "A read somebody needs soon took a tenth of a second or longer: the same stages (urgency 0: what plays next, 1: what is about to be seen)" {
        urgency: Number, file: Number, stored: Bytes, unpacked: Bytes, waited: Time, disk: Time, rest: Time
    }
    124 ReadsAgain Ssd 3 "The same piece of a file read more than once in this session" { again: Total, again_bytes: TotalBytes, pieces: Count }
    125 ProgramWait Shaders 2 "A draw waited 20 ms or longer for a program of the card's: which (the second is the pixel program), where it came from, how much of that time its thread worked" {
        first: Number, second: Number, source: Source, took: Time, at_work: Percent
    }
    126 DriveWork Ssd 2 "What the whole PC does on the drive with the game's files, by Windows' count: bytes, how many, the time of each added up, when it had nothing to do, and what waits now" {
        read: TotalBytes, written: TotalBytes, reads: Total, writes: Total, reading: TotalTime, writing: TotalTime, idle: TotalTime, waiting: Count
    }
    127 DriveStop Ssd 2 "The drive had something to do and finished none of it for a tenth of a second or longer: how long, the most that waited, and how fast it answered meanwhile when asked how it is" {
        took: Time, waiting: Count, answered: Time, temperature: Celsius
    }
    128 DriveHealth Ssd 2 "What the drive says of itself: a warning (0: none), room to spare, how much of its life is used, errors in what it keeps, and how long the question took" {
        temperature: Celsius, warning: Number, spare: Percent, used: Percent, errors: Number, asked: Time
    }
    129 ProgramFiles Ssd 2 "What programs read and wrote since the last look, by their kind (also what never came to the drive: from Windows' copy in memory, or over the net)" {
        program: Program, read: Bytes, written: Bytes
    }
    132 LeftOut Picture 1 "What the engine asked to draw or work out and was left out, by why: no program for it yet (or none that works), its targets, its state, its arguments; and what is left out on purpose: rays that would show nothing, raw shadows, and what VIPT's light takes the place of" {
        no_program: Total, targets: Total, state: Total, arguments: Total, no_rays: Total, raw_shadows: Total, vipt: Total
    }
    133 Upscaled Picture 1 "Pictures the upscaler made, and how often it had to begin anew: the engine asked for it, the frame was one before, a few or many further than the last, a number beside it was bad; and how many Ray Reconstruction made" {
        pictures: Total, asked: Total, back: Total, short: Total, long: Total, bad_numbers: Total, by_rays: Total
    }
    134 HistoryLost Picture 2 "The upscaler had to begin anew, so for some frames the picture is coarser: why, and how many frames lay between" { why: Lost, frames: Count }
    135 WithoutRays Picture 1 "Ray Reconstruction went without something it wants, or left a picture to the upscaler: how often for each reason (the fact with that number says which)" { reason: Number, times: Total }
    136 Generated Picture 1 "Generated pictures: how many are asked for to each frame and how many are made, why, those shown of both sorts, and frames that got none: nothing to make them from, just after a cut, it went wrong" {
        asked: Count, made: Count, stands: Generates, own: Total, generated: Total, nothing: Total, cut: Total, failed: Total
    }
    130 ThingsThere World 1 "The things of the world the engine has now, by what they are, and how many it has places for" { thing: Thing, there: Count, places: Count }
    131 Streets World 1 "How full the engine wants its streets: people it wants now, and what its five functions said last (with the player's own share): the most people, people, people with something to do, cars, parked cars" {
        people_wanted: Count, most_people: Percent, people: Percent, busy_people: Percent, cars: Percent, parked: Percent
    }
    137 ThingChange World 3 "A car or a person in sight appeared, came back, vanished or was drawn in another detail: how far away and how large, for how many frames it was not drawn, and whether the engine still has it (it can be behind something)" {
        object: Number, thing: Thing, became: Became, from: Detail, to: Detail, distance: Metres, size: Pixels, missed: Count, there: Count, speed: MetresPerSecond, model: Number
    }
    138 ThingsDrawn World 3 "The cars and people in the picture now: how many in each mesh, those large on the screen in one of the two coarsest, how large the largest of these is and how far away, and those there was no room to follow" {
        thing: Thing, drawn: Count, mesh_1: Count, mesh_2: Count, mesh_3: Count, mesh_4: Count, coarse: Count, coarse_size: Pixels, coarse_distance: Metres, no_room: Total
    }
    139 InReflections World 3 "Of the cars and people in the picture now, how many are in the ray-traced reflections, are too small for them, were left out before their size was asked, or were never asked about; and the largest that is missing" {
        thing: Thing, drawn: Count, there: Count, too_small: Count, left_before: Count, never_asked: Count, largest: Pixels, its_distance: Metres
    }
    140 ReflectionTest World 3 "The engine's size test for the ray-traced scene, by its own sorts of things (1: people, 4: vehicles): asked about, already left out before, too small" { sort: Number, asked: Total, left_before: Total, too_small: Total }
    141 NotReflected World 3 "A car or a person that is large in the picture is missing from the reflections: why, how far away, how large" {
        object: Number, thing: Thing, why: Mirrored, distance: Metres, size: Pixels, model: Number
    }
    142 ThingAsked World 3 "How often things were asked for their mesh since the start, by the engine's type of them and the part of the picture (its number of a render phase); only cars, people and what is asked as people are. Followed 1: that part is the player's picture; no_mesh: so often it was not to be drawn there" {
        thing: Thing, part: Number, asked: Total, followed: Number, no_mesh: Total
    }
    143 ReflectedFrom World 3 "The cars and people in the picture now by how far away they are (from so many metres on, up to the next row's), and how each stands with the ray-traced reflections; and the engine's own marks of them (the 8 bytes from +0x94 on: distance class, views it is shown in, its sort) as bits: what all or any of those that are there have, and all or any of those never asked about" {
        thing: Thing, from: Metres, drawn: Count, there: Count, too_small: Count, left_before: Count, never_asked: Count,
        all_there: Number, any_there: Number, all_never: Number, any_never: Number
    }
    154 MirrorChange World 3 "A car or a person in the picture came into the ray-traced reflections or left them, told one or two frames later: how it stood before and stands now, how far away and how large, and whether the camera saw its place just before too" {
        object: Number, thing: Thing, from: Mirrored, to: Mirrored, distance: Metres, size: Pixels, seen: Count, speed: MetresPerSecond, model: Number
    }
    159 CarDetail World 3 "A car in the picture: the detail its model has loaded (from, to) or is to have by its distance (was_wanted, wanted) is another one. 0 is the finest; all cars of a model have the same loaded. It looks different when from and to differ; seen: whether the camera saw its place just before too" {
        object: Number, from: Number, to: Number, was_wanted: Number, wanted: Number, distance: Metres, size: Pixels, seen: Count, speed: MetresPerSecond, model: Number
    }
    160 Eye World 4 "At the beginning of a burst: where the camera is, the way it looks and its upward side (each a way of one metre), half of what it sees at a metre's distance to the side and up, and how high the picture is in pixels" {
        x: Metres, y: Metres, z: Metres, ahead_x: Metres, ahead_y: Metres, ahead_z: Metres, up_x: Metres, up_y: Metres, up_z: Metres, half_width: Metres, half_height: Metres, height: Number
    }
    161 NearTree World 4 "At a mark: a tree or plant in the picture that the card chooses the detail of. In which detail it is drawn there and in the sun's shadows (none: it is not in them), how far from the camera and how large on the screen, where it stands, and its model" {
        tree: Number, detail: Detail, in_sun: Detail, distance: Metres, size: Pixels, x: Metres, y: Metres, z: Metres, model: Number
    }
    157 Near World 4 "In the first frames of a burst: a thing the engine chose a mesh for (none: it is left out), once for each part of the picture (its number of a render phase; view: which that belongs to), also if nothing about it changes. How far from the camera and how large on the screen, the middle of its box, its model, and its place, which is the same in every run" {
        object: Number, thing: Thing, view: View, part: Number, mesh: Detail, distance: Metres, size: Pixels, x: Metres, y: Metres, z: Metres, model: Number, place: Number
    }
    158 NearRays World 4 "In the first frames of a burst: a thing the engine looked at for the ray-traced scene (object as in Near), of which of its own sorts, and what came of it: in it, too small, or left out before its size was asked. One that is not told of was never asked about" {
        object: Number, sort: Number, how: Mirrored, distance: Metres, radius: Metres
    }
    144 Mark Always 1 "The player pressed the key for a moment to look at: its number, and whether a picture was asked for (taking it holds a frame up)" {
        mark: Number, pictured: Count
    }
    145 PassFrames Card 4 "Frames the card's time was measured in, and lists it was not measured in, for want of room" { frames: Total, without: Total }
    146 PassTime Card 4 "The card's time for one part of the frame, which the fact with its number names: on the graphics queue or another, the time and how often it began" {
        pass: Number, beside: Number, time: TotalTime, times: Total
    }
    147 TextureWay Picture 3 "A texture of the game's files got other levels and is there: how many it had (0: it was not there), gets and can have, what was read for it, and how long each part took: asked for until the engine queued it (and how often it said not now), queued until its reads were handed out, waiting for a thread, read and unpacked, until the card had it. Nobody knows the first two: it was not seen in the queue" {
        texture: Number, had: Number, gets: Number, levels: Number, bytes: Bytes, reads: Count, refused: Count, asked: Time, queued: Time, waited: Time, read: Time, card: Time
    }
    148 Readers Ssd 2 "The threads that read the game's files: how many there are, how many are at work, how many reads wait for one, the most of both since the last look, and the time they were at work together" {
        threads: Count, working: Count, most_working: Count, waiting: Count, most_waiting: Count, worked: TotalTime
    }
    149 Burst Always 4 "A burst after a mark is over, in which each draw and each read was written down: frames, and how long. It slows the game down" { mark: Number, frames: Count, lasted: Time }
    150 Drawn Card 4 "In a burst: something given to the card, into which of our lists, by which programs (the fact with that number), into which targets (as well), how many of what, on which thread" {
        list: Number, work: Work, program: Number, into: Number, count: Count, instances: Count, thread: Number
    }
    155 DrawAlone Card 5 "Lab, this disturbs: what one draw or dispatch cost the card with nothing else beside it, as the card was made to wait before it and after it. Its list, work, programs and targets as in Drawn; since when, from the first of them on" {
        mark: Number, list: Number, work: Work, program: Number, into: Number, began: Time, lasted: Time
    }
    156 Lab Always 5 "The frames after a mark's burst in which each draw had the card for itself are over: how many, for how long, draws in them, and those there was no room to time" {
        mark: Number, frames: Count, lasted: Time, draws: Count, without: Count
    }
    151 CardStretch Card 4 "In a burst: the card was at one part of a list, since when (nanoseconds since the journal began) and for how long. The queue: 0 draws, the others compute. A list's number is used again when the card is through with it" {
        list: Number, queue: Number, pass: Number, began: Time, lasted: Time
    }
    152 ReadDone Ssd 4 "In a burst: a read from the game's files is over, with its stages as in SlowRead" {
        urgency: Number, file: Number, stored: Bytes, unpacked: Bytes, waited: Time, disk: Time, rest: Time
    }
    162 BufferMade Vram 3 "The engine made a buffer of 64 KiB or more: its address and object, what it is for and may be bound as, and who asked for it (the fact with that number has the way there through the game's program, the nearest place first)" {
        buffer: Number, bytes: Bytes, what: Group, bound: Number, by: Number, object: Number
    }
    163 BufferGone Vram 3 "The engine gave such a buffer back, or made its object anew: how long it was there, and who had asked for it" {
        buffer: Number, bytes: Bytes, lived: Time, by: Number, object: Number
    }
    164 TextureMade Vram 3 "The engine made an object for a texture the card writes: where its memory begins, who asked for it (as in BufferMade), and its shape" {
        object: Number, address: Number, by: Number, width: Number, height: Number, depth: Number, mips: Number, format: Number
    }
    165 TextureIs Vram 3 "Tequila made the texture behind such an object, which it does at its first use: its number (as in Target), its bytes and how long that took. Again 1: it had given the one before back" {
        target: Number, object: Number, bytes: Bytes, took: Time, again: Count
    }
    166 BytesChange Vram 3 "A buffer of 4 MiB or more of which nobody heard a use for a minute was read whole, and held against the time before: in parts of 64 KiB how many changed at any time and just now, how many are nothing but noughts, and the first and last that ever changed (their places)" {
        buffer: Number, bytes: Bytes, looks: Count, parts: Count, ever: Count, now: Count, empty: Count, first: Number, last: Number, between: Time
    }
    167 RawSaved Always 4 "A raw file was written beside the journal for a mark (which 0: the draws of the seconds before it, 1: those of its burst, 2: all that these had bound): its rows and bytes, how much time it covers, and rows there was no room for" {
        mark: Number, which: Number, rows: Count, bytes: Bytes, covers: Time, lost: Count
    }
    168 Watched Card 5 "Lab, this disturbs: a buffer was read in some places before and after each draw of a frame. The places, the draws, and how many of these changed something there" {
        mark: Number, buffer: Number, bytes: Bytes, spots: Count, draws: Count, changed: Count, without: Count
    }
    169 WroteThere Card 5 "Lab: one of those draws or dispatches, behind which other bytes were in the watched buffer: its list, work, programs and targets as in Drawn, its place in the order they were recorded, how many places changed, and the first of them with its four bytes before and after" {
        mark: Number, buffer: Number, list: Number, work: Work, program: Number, into: Number, order: Number, spots: Count, at: Number, was: Number, is: Number
    }
    170 TakenAway Vram 5 "Lab, only if it is asked for: the memory of a buffer was taken away for some frames (it reads as noughts, and what is written there is lost), and given back. Its pieces of 64 KiB, and those that came back" {
        mark: Number, buffer: Number, bytes: Bytes, pieces: Count, frames: Count, back: Count
    }
    172 ByNumber Vram 3 "A large buffer and the views of it the engine keeps by number. A program can take such a number out of the game's data and read or write there without anybody hearing it. How many views only read, how many can write, and the number of one of them, of one that can write if there is any. A view may be left over from something that is gone. None at all means that no program gets there by a number" {
        buffer: Number, bytes: Bytes, read: Count, write: Count, view: Number
    }
    171 MarkDone Always 4 "All that follows a mark is done and in its files: how long that took from the press on" { mark: Number, lasted: Time }
    80 Objects World 1 "Places for the world's objects in full detail, and for things by name: in use, and how many there are" {
        in_full: Count, places: Count, by_name: Count, places_by_name: Count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_has_a_number_and_a_name_of_its_own() {
        for (i, a) in KINDS.iter().enumerate() {
            assert!((1..=9).contains(&a.level) && !a.fields.is_empty(), "{}", a.name);
            assert!(KINDS[i + 1..].iter().all(|b| a.number != b.number && a.name != b.name), "{}", a.name);
            // (They stand in a list of the file's, and in the first line of a table.)
            let plain = |text: &str| !text.contains(['\t', '\n', ',', ':']);
            assert!(!a.says.contains(['\t', '\n']) && a.fields.iter().all(|f| plain(f.name) && plain(f.unit)), "{}", a.name);
        }
    }

    #[test]
    fn a_record_has_its_fields_in_their_order() {
        let mut words = [7; MOST];
        Place { x: 1.5, y: -2.0, z: 0.0, speed: f64::NAN }.words(&mut words);
        assert_eq!(words[..3], [1.5f64.to_bits(), (-2.0f64).to_bits(), 0]);
        assert!(f64::from_bits(words[3]).is_nan());
        assert_eq!(words[4..], [7; MOST - 4]);
    }
}
