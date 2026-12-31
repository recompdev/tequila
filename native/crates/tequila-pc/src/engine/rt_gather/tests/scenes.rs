//! Made-up scenes: every field the walk reads, mostly of ordinary values, now and then of odd ones.

use super::stands::{self, side};
use super::*;
use crate::engine::rt_gather::entry;

pub(super) struct Maker<'a> {
    pub room: &'a mut Room,
    pub n: Numbers,
    base: u64,
    classes: [u64; 3],
    models: Vec<u64>,
    shapes: Vec<u64>,
    bodies: Vec<u64>,
    merged: Vec<u64>,
    tables: Vec<u64>,
    attached: Vec<u64>,
    frame: u32,
}

impl<'a> Maker<'a> {
    /// `models`: of how many the entities' are.
    pub fn new(room: &'a mut Room, base: u64, seed: u64, models: usize) -> Self {
        room.clear();
        let mut m = Self {
            room,
            n: Numbers(mixed(seed + 1) | 1),
            base,
            classes: [0; 3],
            models: vec![],
            shapes: vec![],
            bodies: vec![],
            merged: vec![],
            tables: vec![],
            attached: vec![],
            frame: 1000 + seed as u32,
        };
        m.classes();
        m.data();
        m.models = (0..models).map(|_| m.model()).collect();
        m.shapes = (0..12).map(|_| m.shape()).collect();
        m.tables = (0..12).map(|_| m.table()).collect();
        m.attached = (0..12).map(|_| m.attached()).collect();
        m.bodies = (0..6).map(|_| m.body()).collect();
        m.merged = (0..6).map(|_| m.merged()).collect();
        m
    }

    fn v4(&mut self, at: u64, from: f32, to: f32) {
        for lane in 0..4 {
            put(at + 4 * lane, self.n.float(from, to));
        }
    }

    fn classes(&mut self) {
        let base = self.base;
        let own = |f: *const ()| f as usize as u64;
        let fades = [
            (own(stands::fade as *const ()), own(stands::fade_first as *const ())),
            (base + 0x4E6_5350, base + 0x4E6_56E0),
            (base + 0x557_9B90, base + 0x4ED_F480),
        ];
        self.classes = fades.map(|(fade, first)| {
            let class = self.room.take(0x200);
            for (slot, f) in [
                (0x58, own(stands::id as *const ())),
                (slot::MATRIX, own(stands::matrix as *const ())),
                (slot::BOUNDS, own(stands::bounds as *const ())),
                (slot::CENTRE, own(stands::centre as *const ())),
                (slot::SHAPE_SWITCH, own(stands::shape_switch as *const ())),
                (slot::SHAPE, own(stands::shape as *const ())),
                (slot::SHAPE_OTHER, own(stands::shape_other as *const ())),
                (slot::FADE, fade),
                (slot::FADE_FIRST, first),
            ] {
                put(class + slot as u64, f);
            }
            class
        });
    }

    /// The engine's variables.
    fn data(&mut self) {
        let base = self.base;
        let g = |rva: usize| base + rva as u64;
        put(g(0x77A_E494), self.frame);
        let camera = [self.n.float(-60.0, 60.0), self.n.float(-60.0, 60.0), self.n.float(-5.0, 30.0)];
        put(g(0x840_D8D0), [camera[0], camera[1], camera[2], camera[1]]);
        put(g(0x840_D8C0), camera);
        put(g(0x840_D8CC), [self.n.of(&[0i16, 0, 1, -2]), self.n.of(&[0i16, 0, -1, 3])]);
        put(g(0x6AD_B3C4), [10.0f32, 120.0, self.n.float(0.5, 1.5), self.n.float(1.0, 4.0)]);
        put(g(0x840_D8E1), [u8::from(self.n.chance(50)), self.n.of(&[0u8, 1, 1, 2]), self.n.of(&[0u8, 1, 1])]);
        (0..0x580).for_each(|i| put(g(0xAB4_A400) + 4 * i, self.n.float(0.2, 2.0)));
        (0..0x80).for_each(|i| put(g(0xA15_E080) + 4 * i, self.n.float(0.1, 3.0)));
        put(g(0x840_DC58), u8::from(self.n.chance(70)));
        put(g(0x8FD_BDB0), [0.0f32, 0.0, 1.0, 0.0]);
        // Heights: a table of four groups and what goes with it.
        let (table, halves) = (self.room.take(4 * 0x90), self.room.take(4 * 0x100));
        (0..4).for_each(|group| put(table + 0x90 * group, [0x80u8; 16]));
        put(g(0x840_6468), 4u32);
        put(g(0x840_6470), table);
        put(g(0x840_647A), self.n.of(&[0u16, 0, 3, 0x1A]));
        put(g(0x840_6460), halves);
        // Marked strands and entities' records.
        let (records, marked) = (self.room.take(0x44 * 0x100), self.room.take(2 * 0x8000));
        (0..0x100).for_each(|i| put(records + 0x44 * i + 0x3C, self.n.of(&[0xFFFF_0000u32, 0xFFFF_1234, 0x1234_0000])));
        put(g(0x840_6440), records);
        put(g(0x840_63E8), marked);
        put(g(0x840_647C), self.n.of(&[0u16, 0, 0x7FF0]));
        put(g(0x840_647E), self.n.below(4) as u16);
        put(g(0x840_D8E3), u8::from(self.n.chance(80)));
        put(g(0x840_D890), self.n.of(&[0u32, 0, 1, 2]));
        put(g(0x840_D894), 0u32);
        put(g(0x840_D898), self.room.take(0x10 * 0x10));
        SPARE_ROWS.store(self.room.take(0x10 * 0x1000), Relaxed);
        STRAND_ROOM.store(self.n.of(&[0x1800, 0x1800, 40]), Relaxed);
        POOL_ROOM.store(self.n.of(&[0xFFFF, 0xFFFF, 0xFFFF, 1]), Relaxed);
        // Build records, the head's values, the heap of kept ones.
        put(g(0x840_63D8), self.room.take(0x74 * 0x1_0000));
        put(g(0x840_D918), self.n.below(100) as u16);
        put(g(0x840_DB58), self.n.next());
        put(g(0x856_26B0), self.n.next());
        let (list, inner, heap) = (self.room.take(0x40), self.room.take(0x40), self.room.take(0x40));
        put(g(0x840_6390), list);
        put(list + 0x28, inner);
        put(inner + 0x18, self.n.next() >> 8);
        put(g(0xA94_3AA0), self.n.next() >> 12);
        put(heap + 0x20, self.room.base);
        put(g(0x840_63E0), if self.n.chance(80) { heap } else { 0 });
        // Two tables of geometries.
        for table in 0..2u64 {
            let groups = self.room.take(GROUPS * GROUP);
            (0..GROUPS).for_each(|group| put(groups + GROUP * group, [0x80u8; 16]));
            put(g(0x840_D850) + 16 * table, GROUPS as u32);
            put(g(0x840_D858) + 16 * table, groups);
        }
        put(g(0x840_D8A8), self.n.below(2) as u32);
        // Kind 9's records and models, and pictures.
        let (pool, models, pictures) = (self.room.take(4 * 0x100), self.room.take(3 * 0x100), self.room.take(5 * 0x40));
        for i in 0..4 {
            put(pool + 0x100 * i + 0x58, self.n.below(100) as u32);
            put(pool + 0x100 * i + 0x84, self.n.next() as u8);
        }
        for i in 0..3 {
            let table = self.room.take(4 * 0x110);
            for k in 0..4 {
                self.lists(table + 0x110 * k, 60);
            }
            put(models + 0x100 * i + 0x18, if self.n.chance(90) { table } else { 0 });
            put(models + 0x100 * i + 0xD8, self.n.of(&[0u16, 1, 2, 3, 0xFFFF]));
        }
        for i in 0..5 {
            put(pictures + 0x40 * i + 0x38, [self.n.of(&[256u16, 512, 1024]), self.n.of(&[256u16, 512, 2048])]);
        }
        POOL_9.store(pool, Relaxed);
        MODELS_9.store(models, Relaxed);
        PICTURES.store(pictures, Relaxed);
    }

    /// A model's lists of pieces: the first level's, and so many times of a hundred each of the others.
    fn lists(&mut self, model: u64, others: u64) {
        for level in 0..4 {
            let list = if level == 0 || self.n.chance(others) { self.list() } else { 0 };
            put(model + 0x50 + 8 * level, list);
        }
    }

    fn list(&mut self) -> u64 {
        let n = self.n.of(&[0u64, 1, 1, 2, 3, 5]);
        let (list, pieces) = (self.room.take(0x10), self.room.take(8 * n.max(1)));
        put(list, pieces);
        put(list + 8, n as u16);
        for i in 0..n.max(1) {
            let piece = self.room.take(0x40);
            put(pieces + 8 * i, piece);
            put(piece + 0x14, [self.n.of(&[0u16, 0, 1]), self.n.of(&[0u16, 0, 0, 1])]);
            put(piece + 0x30, [self.n.of(&[0u8, 1]), self.n.of(&[0u8, 0, 1]), 0, self.n.below(4) as u8]);
            put(piece + 0x34, [self.n.of(&[1u8, 1, 0x21, 0x20, 0x3F, 0]), self.n.of(&[0u8, 0, 1, 2, 3])]);
            put(piece + 0x36, self.n.below(5) as u16);
        }
        list
    }

    fn model(&mut self) -> u64 {
        let (model, tested) = (self.room.take(0x100), self.room.take(0x40));
        put(model + 0x10, tested);
        put(tested + 0x18, self.n.of(&[0u16, 1, 4]));
        self.lists(model, 75);
        model
    }

    fn shape(&mut self) -> u64 {
        let (shape, rows) = (self.room.take(0x40), self.room.take(3 * 0x30));
        (0..9).for_each(|row| self.v4(rows + 0x10 * row, -1.5, 1.5));
        if self.n.chance(95) {
            put(shape, rows);
            put(shape + 8, self.n.of(&[0u32, 1, 3, 3]));
        }
        put(shape + 0xC, self.n.of(&[5u32, 6, u32::MAX]));
        put(shape + 0x24, [self.n.of(&[0u8, 1]), self.n.of(&[0u8, 1])]);
        shape
    }

    /// The record that names an entity's table.
    fn table(&mut self) -> u64 {
        let (record, table, id) = (self.room.take(0x40), self.room.take(0x40), self.room.take(0x40));
        put(record + 0x1C, self.n.of(&[0u32, 1, 2]));
        put(record + 0x20, table);
        put(table, if self.n.chance(85) { id } else { 0 });
        put(id, self.n.of(&[7u32, 0x0100_0009, u32::MAX]));
        record
    }

    fn attached(&mut self) -> u64 {
        let (attached, levels) = (self.room.take(0x40), self.room.take(0x40));
        put(attached + 0x18, levels);
        put(levels, self.n.next());
        attached
    }

    /// Strands: three rows and a place each, two sizes and a height.
    fn strands(&mut self, n: u64) -> u64 {
        let strands = self.room.take(0x40 * n.max(1));
        let middle = [self.n.float(-150.0, 150.0), self.n.float(-150.0, 150.0), self.n.float(-5.0, 25.0)];
        for strand in (0..n).map(|i| strands + 0x40 * i) {
            for row in 0..3 {
                self.v4(strand + 0x10 * row, -1.0, 1.0);
                put(strand + 0x10 * row + 0xC, middle[row as usize] + self.n.float(-20.0, 20.0));
            }
            put(strand + 0x30, self.n.float(0.2, 2.0));
            put(strand + 0x38, self.n.float(0.2, 2.0));
            put(strand + 0x3C, self.n.of(&[0x3C00u16, 0x4000, 0x4900, 0x3800]));
        }
        strands
    }

    fn body(&mut self) -> u64 {
        let body = self.room.take(0xC0);
        put(body + 0x90, self.strands(40));
        put(body + 0x98, self.n.of(&[0u16, 3, 20, 40, 40]));
        for lane in 0..3 {
            let from = self.n.float(-120.0, 100.0);
            put(body + 0xA0 + 4 * lane, from);
            put(body + 0xB0 + 4 * lane, from + self.n.float(1.0, 60.0));
        }
        body
    }

    fn merged(&mut self) -> u64 {
        let merged = self.room.take(0x100);
        put(merged + 0x24, [self.n.below(6) as u8, self.n.below(4) as u8]);
        put(merged + 0x28, self.n.below(50) as u16);
        self.v4(merged + 0x40, -3.0, 3.0);
        put(merged + 0x50, self.n.float(0.5, 8.0));
        put(merged + 0x58, self.n.of(&[0.0f32, 30.0, 70.0, 150.0]));
        put(merged + 0x8C, self.n.of(&[1u32, 2, 3, 5, u32::MAX]));
        put(merged + 0xD1, self.n.of(&[0u8, 1]));
        merged
    }

    /// One of these of a list made before, so many times of a hundred, else none.
    fn some(&mut self, of_100: u64, these: fn(&Self) -> &Vec<u64>) -> u64 {
        let one = self.n.next() as usize;
        let these = these(self);
        let one = these[one % these.len()];
        if self.n.chance(of_100) { one } else { 0 }
    }

    /// One entity of `kind`, and what the list's `record` says of it.
    pub fn entity(&mut self, record: u64, kind: u8) {
        let e = self.room.take(side::ALL);
        put(record, e);
        let mut flags = self.n.of(&[0u64, 0, 1, 2, 3, 7]) << 3 | (self.n.next() & 0x000F_FFFF_FFFE_0000);
        for (bit, of_100) in [(0, 5), (1, 5), (14, 10), (15, 30), (52, 10), (55, 15), (56, 15), (57, 50), (58, 50), (59, 50), (60, 50), (61, 50)] {
            flags |= u64::from(self.n.chance(of_100)) << bit;
        }
        if self.n.chance(20) {
            flags |= self.n.below(0x100) << 6;
        }
        put(record + 8, flags);
        put(record + 0x10, self.n.next() as u32);
        put(record + 0x14, if self.n.chance(70) { self.n.below(0x1_0000) as u32 } else { u32::MAX });

        put(e, self.n.of(&self.classes));
        put(e + 0x08, self.some(100, |m| &m.models));
        put(e + 0x10, if self.n.chance(90) { self.frame } else { self.frame - 1 });
        put(e + 0xC0, if self.n.chance(97) { 1u32 } else { u32::MAX });
        put(e + 0xE4, if self.n.chance(30) { self.n.below(50) as u32 } else { 0 });
        put(e + 0xF0, self.n.float(0.1, 6.0));
        put(e + 0xF4, self.n.below(2) as u32);
        put(e + 0x100, self.n.below(50) as u32);
        put(e + 0x110, self.some(40, |m| &m.attached));
        put(e + 0x11C, self.n.of(&[0xFFFFu16, 0xFFFF, 4]));
        put(e + 0x122, self.n.of(&[0u8, 5]));
        put(e + 0x125, [self.n.of(&[0u8, 0x80, 0x80, 0x84, 4]), self.n.of(&[0u8, 8]), self.n.of(&[0u8, 0x10, 0x80, 0x90])]);
        put(e + 0x129, [self.n.of(&[0u8, 0x40]), self.n.of(&[0u8, 0x10, 0x40, 0x80, 0x12, 2])]);
        put(e + 0x12C, u8::from(self.n.chance(70)));
        put(e + 0x12E, self.n.of(&[1u16, 2, 0x44, 0xFF, 0xFFFF]));
        put(e + 0x138, kind);
        put(e + 0xB16, self.n.of(&[8u8, 8, 8, 0]));
        put(e + 0xB18, self.n.of(&[0u8, 0, 2]));
        put(e + 0xB1A, self.n.of(&[0u8, 1, 2, 3, 7]));
        // The rows of its class's getters, and of the built kinds themselves.
        for at in [side::MATRIX, side::BOUNDS, 0x40] {
            (0..3).for_each(|row| self.v4(e + at + 0x10 * row, -1.0, 1.0));
            (0..3).for_each(|lane| put(e + at + 0x30 + 4 * lane, self.n.float(-150.0, 150.0)));
            put(e + at + 0x3C, [self.n.of(&[0i16, 0, 0, 1, -1]), self.n.of(&[0i16, 0, 0, 2, -1])]);
        }
        self.v4(e + side::CENTRE, -150.0, 150.0);
        let near = self.n.float(5.0, 60.0);
        put(e + side::FADE, [near, near + self.n.float(0.0, 60.0), self.n.float(0.0, 2.0), self.n.float(0.0, 2.0)]);
        put(e + side::SHAPE_SWITCH, u8::from(self.n.chance(50)));
        put(e + side::SHAPE, self.some(70, |m| &m.shapes));
        put(e + side::SHAPE_OTHER, self.some(40, |m| &m.shapes));

        if entry::is_built(kind) {
            self.built(e);
        }
        for (of, own, table, pointer, count) in [(0x12, 0x1E0u64, 0x780u64, 0x4C0u64, 0x768u64), (0x13, 0x380, 0x920, 0x660, 0x908)] {
            if kind == of {
                put(e + own, self.n.next());
                put(e + table, self.some(70, |m| &m.tables));
                put(e + pointer, self.n.next());
                put(e + count, self.n.next() as u32);
            }
        }
        if kind == 9 {
            self.spots_of(e);
        }
        if matches!(kind, 6 | 0x1B) {
            self.strands_of(e);
        }
    }

    fn built(&mut self, e: u64) {
        (0..4).for_each(|row| put(e + 0x150 + 0x10 * row, get::<[u8; 16]>(e + 0x40 + 0x10 * ((row + 1) % 3).max(row / 3 * 3))));
        put(e + 0x1A0, u8::from(self.n.chance(50)));
        put(e + 0x1D5, self.n.of(&[0u8, 1]));
        if self.n.chance(40) {
            put(e + self.n.of(&[0x220u64, 0x248, 0x2A0, 0x2F8]), 1u8);
        }
        put(e + 0x320, self.some(70, |m| &m.tables));
        put(e + 0x339, self.n.of(&[0u8, 0, 0, 8]));
        put(e + 0x37C, [self.n.of(&[0u8, 0x40]), self.n.of(&[0u8, 0, 2, 4, 8, 12])]);
        let part = self.room.take(0x80);
        put(part + 0x40, self.n.of(&[0u8, 8]));
        put(e + 0x148, if self.n.chance(30) { part } else { 0 });
    }

    fn spots_of(&mut self, e: u64) {
        let n = self.n.below(5);
        let spots = self.room.take(0x80 * n.max(1));
        for spot in (0..n).map(|i| spots + 0x80 * i) {
            (0..3).for_each(|row| self.v4(spot + 0x10 * row, -60.0, 60.0));
            put(spot + 0x64, [self.n.of(&[0i16, 1]), self.n.of(&[0i16, -1])]);
        }
        put(e + 0x150, if self.n.chance(95) { spots } else { 0 });
        put(e + 0x160, self.n.below(n + 1) as u32);
        put(e + 0x164, n as u32);
        put(e + 0x168, self.n.of(&[2u8, 2, 0]));
    }

    fn strands_of(&mut self, e: u64) {
        let n = self.n.of(&[0u64, 1, 5, 16, 17, 33, 40]);
        put(e + 0x14, self.n.of(&[0u16, 0, 0x8000]));
        put(e + 0x220, self.some(100, |m| &m.bodies));
        put(e + 0x228, n as u32);
        put(e + 0x25C, self.n.float(0.2, 5.0));
        put(e + 0x298, if self.n.chance(95) { self.strands(n) } else { 0 });
        put(e + 0x2A8, self.n.of(&[2u8, 2, 2, 2, 0]));
        put(e + 0x2B4, self.n.below(200) as u32);
        put(e + 0x2C0, self.n.float(5.0, 80.0));
        put(e + 0x2D0, self.n.of(&[0u8, 2, 8, 10]));
        for (set, len) in [(0x2E0, 0x2EC), (0x2F0, 0x2FC)] {
            let bits = self.room.take(0x40);
            (0..2).for_each(|i| put(bits + 4 * i, (self.n.next() & self.n.next()) as u32));
            put(e + set, if self.n.chance(40) { bits } else { 0 });
            put(e + len, self.n.of(&[0u32, 10, 40]));
        }
        put(e + 0x320, self.some(85, |m| &m.merged));
        put(e + 0x32C, [self.n.float(1.0, 60.0), self.n.float(1.0, 60.0)]);
        put(e + 0x33C, self.n.of(&[0u8, 0x40, 0x40, 0x42, 2, 4, 6, 0x12, 0x14, 0x44]) | self.n.of(&[0u8, 0, 8, 0x10]));
        put(e + 0x33D, self.n.of(&[0u8, 0x10]) | self.n.of(&[0u8, 4]));
        if self.n.chance(40) {
            // Likely one merged body: the strands are the body's, near enough and wide.
            put(e + 0x25C, self.n.float(2.0, 5.0));
            put(e + 0x2A8, 2u8);
            put(e + 0x2D0, 8u8);
            put(e + 0x33C, 0x40u8);
            put(e + 0x33D, 0u8);
            put(e + 0x32C, [60.0f32, 60.0]);
        }
        let levels = self.room.take(n.max(1));
        (0..n).for_each(|i| put(levels + i, self.n.of(&[0xFFu8, 0xFF, 0, 1, 2])));
        put(e + 0x350, if self.n.chance(50) { levels } else { 0 });
        put(e + 0x360, self.n.of(&[0u32, 1, u32::MAX]));
    }

    /// A scene of so many records with every kind of entity, in two lists.
    pub fn scene(&mut self, records: u64) -> u64 {
        const KINDS: [u8; 32] =
            [0, 1, 1, 2, 3, 4, 5, 5, 5, 6, 6, 6, 7, 8, 9, 9, 10, 11, 12, 13, 14, 15, 16, 17, 0x12, 0x13, 0x15, 0x17, 0x19, 0x1A, 0x1B, 0x1B];
        let s = self.lists_of(records, |m, record| {
            let kind = m.n.of(&KINDS);
            m.entity(record, kind);
        });
        // Now and then the walk ends before the list does, and an entity is there twice.
        let (n, list) = (u64::from(get::<u32>(s + 0x9C)), get::<u64>(s + 0xA0));
        if n > 4 {
            put(list + 0x18, get::<u64>(list));
            if self.n.chance(10) {
                put(list + 0x18 * (n - 2), 0u64);
            }
        }
        s
    }

    /// A scene whose records `entity` makes, one after the other.
    pub fn lists_of(&mut self, records: u64, mut entity: impl FnMut(&mut Self, u64)) -> u64 {
        let (child, s) = (self.settings(), self.settings());
        put(s + 0xE0, if self.n.chance(60) { child } else { 0 });
        put(s + 0xD8, if self.n.chance(30) { child } else { 0 });
        put(s + 0x28, self.room.take(0x60 * 0x4000));
        put(s + 0x38, self.room.take(4 * 64));
        let cells = 0x1000;
        let table = self.room.take(8 * cells);
        for i in 0..cells {
            put(table + 8 * i, self.n.of(&[0.0f32, 0.0, 1.0, 4.0]));
            put(table + 8 * i + 4, self.n.of(&[u32::MAX, u32::MAX, 5, 77]));
        }
        put(s + 0xCC, cells as u32);
        put(s + 0xD0, table);
        let first = self.n.below(records + 1);
        for (at, n) in [(0xAC, first), (0x9C, records - first)] {
            let list = self.room.take(0x18 * n.max(1));
            put(s + at, n as u32);
            put(s + at + 4, list);
            (0..n).for_each(|i| entity(self, list + 0x18 * i));
        }
        s
    }

    /// A scene's own fields.
    fn settings(&mut self) -> u64 {
        let s = self.room.take(0x480);
        put(s + 0xE9, [u8::from(self.n.chance(40)), u8::from(self.n.chance(50))]);
        put(s + 0xF0, self.n.of(&[0x2100u32, 0xFF00, 0x0100]));
        [0xF4, 0xF8, 0xFC, 0x100].into_iter().for_each(|at| put(s + at, self.n.of(&[0u32, 1, 1, 3])));
        put(s + 0x10C, self.n.of(&[0u32, 8, 40, 64]));
        put(s + 0x110, self.n.below(3) as u32);
        put(s + 0x114, self.n.below(2) as u32);
        put(s + 0x118, self.n.next() as u8);
        put(s + 0x11A, self.n.next() as u8);
        put(s + 0x11C, self.n.below(2) as u8);
        put(s + 0x2D4, self.n.float(0.0, 2.0));
        put(s + 0x2D8, self.n.float(0.0, 2.0));
        put(s + 0x2EC, self.n.of(&[0.0f32, -1.0, 0.5, 1.5]));
        put(s + 0x2F0, self.n.float(20.0, 200.0));
        put(s + 0x2F4, u8::from(self.n.chance(70)));
        put(s + 0x2F8, self.n.float(5.0, 90.0));
        put(s + 0x2FC, self.n.of(&[0.0f32, 4.0, 6.0]));
        put(s + 0x310, [self.n.below(2) as u8, self.n.below(2) as u8, 0, self.n.of(&[0u8, 1, 1, 1])]);
        put(s + 0x318, self.n.float(10.0, 150.0));
        put(s + 0x330, self.n.below(8) as u32);
        put(s + 0x394, self.n.float(20.0, 200.0));
        put(s + 0x3C8, self.n.of(&[0.0f32, 1.0]));
        put(s + 0x3D4, self.n.float(0.5, 5.0));
        put(s + 0x400, self.n.of(&[1.0f32, 5.0, 29.0, 30.0, 45.0]));
        put(s + 0x404, self.n.of(&[0.0f32, 40.0, 90.0]));
        put(s + 0x409, [self.n.below(2) as u8, self.n.of(&[0u8, 1, 2, 3, 4, 6, 7])]);
        put(s + 0x40F, [self.n.below(2) as u8, self.n.below(2) as u8]);
        put(s + 0x414, self.n.of(&[0.0f32, 50.0, 120.0]));
        put(s + 0x444, [self.n.of(&[0x57Fi32, 3, 0x100]), self.n.of(&[0x57Fi32, 4, 0x57E])]);
        s
    }
}
