//! The text for a PC compiler names the registers that the product's DXIL of
//! the same program names, and the compiler of the Windows SDK takes it: a replacement
//! written from it fits the root signature of the program it stands for.
#![cfg(windows)]

#[allow(dead_code, reason = "shared with the unit tests")]
#[path = "common/build.rs"]
mod build;
#[allow(dead_code, reason = "shared with the tests that run it")]
#[path = "common/pictures.rs"]
mod pictures;

use tequila_ssa_decompiler::clean::{Clean, RootKind, RootSlot, Sampler};
use tequila_ssa_decompiler::engine::{self, Card, Driver, Samplers, layout};
use tequila_ssa_decompiler::savings::Savings;
use tequila_ssa_decompiler::write::dxil::{BindingClass, Writer};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;

/// A slot for each sampler a program holds, in the order it asks.
#[derive(Default)]
struct Book(RefCell<Vec<(Sampler, bool)>>);

impl Samplers for Book {
    fn slot(&self, sampler: &Sampler, compares: bool) -> Result<u32, &'static str> {
        let mut all = self.0.borrow_mut();
        let have = all.iter().position(|s| *s == (*sampler, compares));
        let n = have.unwrap_or_else(|| {
            all.push((*sampler, compares));
            all.len() - 1
        });
        Ok(layout::TITLE_SAMPLERS + n as u32)
    }
}

/// The newest `dxc.exe` of the installed SDKs.
fn compiler() -> PathBuf {
    let kits = r"C:\Program Files (x86)\Windows Kits\10\bin";
    let versions = std::fs::read_dir(kits).unwrap_or_else(|e| panic!("no Windows SDK in {kits}: {e}"));
    let found = versions.filter_map(|v| Some(v.ok()?.path().join(r"x64\dxc.exe"))).filter(|p| p.exists());
    found.max().expect("a Windows SDK with dxc.exe")
}

/// A register as a root signature names it: the class, the number, the space.
type Named = (char, u32, u32);

/// Every register the text declares.
fn declared(text: &str) -> BTreeSet<Named> {
    let one = |at: &str| {
        let (register, space) = at.split_once(')')?.0.split_once(", space")?;
        Some((register.chars().next()?, register[1..].parse().ok()?, space.parse().ok()?))
    };
    text.split("register(").skip(1).map(|at| one(at).unwrap_or_else(|| panic!("a register the test cannot read: {at:.40}"))).collect()
}

/// A few programs: constants, raw and structured buffers and root constants;
/// a texture that is loaded, stored, sampled through a sampler of the program
/// and compared through one; a view the program picks by a number.
fn programs() -> Vec<(String, Clean)> {
    let mut sums = build::sums();
    sums.root.push(RootSlot { slot: 0, kind: RootKind::Constants { words: 6 }, user_data: 0, words: 6, register: 0 });
    let plain = "Texture2D { array: false, samples: false }";
    let wanted = [
        format!("load {plain} F32 4"),
        format!("store {plain} F32 4"),
        format!("sample {plain} linear, a level: false"),
        format!("comparison {plain}"),
        "chosen by each lane".to_string(),
    ];
    let mut all = vec![("sums".to_string(), sums)];
    let mut pictures = pictures::judged();
    for name in wanted {
        let at = pictures.iter().position(|(have, _)| *have == name).unwrap_or_else(|| panic!("no program {name}"));
        all.push(pictures.swap_remove(at));
    }
    all
}

#[test]
fn the_text_names_the_registers_of_the_products_dxil_and_compiles() {
    let compiler = compiler();
    let folder = std::env::temp_dir().join(format!("tequila-pc-text-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    // AMD's driver has a register for a view at a known entry of a table,
    // Mesa's has its slot.
    for driver in [Driver::Amd, Driver::Radv] {
        let card = Card { driver, lanes: (32, 64), fused_by_name: false, last_view: None, points_cut: false, savings: Savings::ALL };
        for (name, p) in programs() {
            let (text, samplers) = engine::text(&p, card, &Book::default()).unwrap_or_else(|e| panic!("{name}: {e}"));
            let made = engine::write(&p, card, &Book::default(), &mut Writer::default()).unwrap_or_else(|e| panic!("{name}: {e}"));
            let class = |c: BindingClass| match c {
                BindingClass::Constants => 'b',
                BindingClass::Read => 't',
                BindingClass::Write => 'u',
            };
            let bound: BTreeSet<Named> = made.bindings.iter().map(|b| (class(b.class), b.register.index, b.register.space)).collect();
            let declared = declared(&text);
            assert_eq!(declared, bound, "{name}, {driver:?}:\n{text}");
            // Each of them has a view at a known entry of a table.
            let by_entry = declared.iter().any(|&(class, _, space)| class != 'b' && space >= layout::TABLE_VIEW_SPACE);
            assert_eq!(by_entry, driver == Driver::Amd, "{name}, {driver:?}:\n{text}");
            assert_eq!(samplers, made.samplers, "{name}, {driver:?}");

            let options = text.lines().next().and_then(|l| l.strip_prefix("// options: ")).unwrap_or_else(|| panic!("{name}: no options"));
            let (source, out) = (folder.join("text.hlsl"), folder.join("text.dxil"));
            std::fs::write(&source, &text).unwrap();
            let run = Command::new(&compiler).args(options.split(' ')).arg("-Fo").arg(&out).arg(&source).output().unwrap();
            assert!(run.status.success(), "{name}, {driver:?}: {}\n{text}", String::from_utf8_lossy(&run.stderr));
        }
    }
    std::fs::remove_dir_all(&folder).unwrap();
}
