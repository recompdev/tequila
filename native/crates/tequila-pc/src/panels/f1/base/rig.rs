//! Settings picked from the PC (Darner's auto-detect, from its `rig.rs`): what the card, memory
//! and monitor are ([`detect_in_game`]), the tier that follows from the card's video memory budget
//! and the caps on it, and the F1 preset and rows that tier starts from ([`recommend`]), each
//! choice with its reason. The decisions are Darner's, made in Darner's own rows
//! (`LARP_MENU_CONSOLE`, `LARP_MENU_DLSS`, ...); [`base_picks`] puts them onto the rows this
//! build has (the console, the output size, the upscaler's mode, frame generation, texture
//! detail), and the menu (`crate::panels::f1`) writes those.
//!
//! The picks are only a base: written once ([`to_write`] with [`Fill::Unset`], at the first start)
//! with a mark of what was written ([`AUTO_KEY`]), after which every row is the player's and
//! nothing re-applies them; F1's "AUTO-DETECT: RUN AGAIN" ([`Fill::All`]) replaces them and names
//! each change ([`changes`]), with UNDO. [`origin`] tells which rows are still auto and which the
//! player changed.
//!
//! The decisions are plain functions of a [`Hardware`], so they are tested with made-up PCs.
//!
//! Tiers, by the DXGI local budget (what Windows lets the game use, about 93 % of the card's
//! own memory; an "8 GB" card shows 7.2-7.5 GB, so the cut-offs sit below the sizes cards
//! are sold by):
//!
//! | Tier | Budget | Starts from | Basis |
//! |---|---|---|---|
//! | 0 | under 5.5 GB | ULTRA PERFORMANCE rows at 640x360, DLSS Ultra Performance | player reports (4-6 GB laptops, 9-20 fps) |
//! | 1 | 5.5 to 9 GB | LOW (Series S, 960x540, DLSS Performance) | **measured**: an RTX 2070 SUPER 8 GB, ReBAR off; player reports agree (10-22 fps) |
//! | 2 | 9 to 14 GB | MEDIUM (Series S, 1280x720, DLSS Quality) | player reports: Series X crashed at boot on a 12 GB card and hung near budget on another |
//! | 3 | 14 to 20 GB | play-rig's picks: Series X, 2560x1440 native, DLSS Quality | play-rig (one RTX 4080 16 GB, two runs) and player reports |
//! | 4 | 20 GB and more | MAX rows, 4K only on a 4K monitor | a guess (four player reports) |
//!
//! Only tier 1 rests on our own measured runs. "Player reports" are fps numbers players posted
//! on the project's chat server in December 2026 (their claims; no logs read), not measurements.
//!
//! Caps on the tier (player reports, Dec 2026): 16 GB of memory or less -> at most tier 1
//! (those PCs sat near 10 fps and crashed in the city, whatever the card); RTX 20/30 and cards
//! without DLSS -> at most tier 2 (fps follows the generation more than the memory: a 24 GB
//! RTX 3090 ran like an 8 GB card); a laptop card -> at most tier 1.
//!
//! After the tier: a card without DLSS (AMD, Intel, a GTX) plays Series S at 1280x720 with a
//! 1920x1080 picture (other sizes need DLSS; Series S without DLSS above 1080p stops at boot).
//! Ray tracing is never picked (it crashed with "device removed" on nearly every card class that
//! tried it). DLSS frame generation 2x only on an RTX 40 or later with GPU scheduling on and
//! tier 2 or more (under 9 GB its room starves the textures); RTX 20/30 leave it off (FSR 3
//! and the MFG Unlocker mod stay opt-ins in F1). A 100 Hz or faster monitor: no frame cap.
//!
//! Left out of Darner's: the Resizable BAR check through the Vulkan loader (it changes no pick,
//! only a note, and loads Vulkan's layers into the process), so [`Hardware::rebar`] stays unknown.

/// Darner's F1 presets ("PRESETS" row, its `host/menu.rs`), which the tiers start from.
mod settings {
    pub const PRESET: &str = "LARP_MENU_PRESET";
    const X_RES: &str = "LARP_MENU_RES";
    const S_RES: &str = "LARP_MENU_S_RES";
    const DLSS: &str = "LARP_MENU_DLSS";
    const RT: &str = "LARP_MENU_RT";
    #[rustfmt::skip]
    const PRESETS: &[(&str, &[(&str, &str)])] = &[
        ("ultra", &[("LARP_MENU_CONSOLE", "series-s"), (S_RES, "540"), (X_RES, "1080to1440"), (DLSS, "performance"), (RT, "off"),
            ("LARP_AMBIENT", ""), ("LARP_AMBIENT_SPECULAR", ""), ("LARP_AMBIENT_AIR", ""), ("LARP_PAINTED_EVERY", ""), ("LARP_TEXTURE_QUALITY", "low")]),
        ("low", &[("LARP_MENU_CONSOLE", "series-s"), (S_RES, "540"), (X_RES, "1080to1440"), (DLSS, "performance"), (RT, "off"),
            ("LARP_AMBIENT", "0.8"), ("LARP_AMBIENT_SPECULAR", "1"), ("LARP_AMBIENT_AIR", "1"), ("LARP_PAINTED_EVERY", ""), ("LARP_TEXTURE_QUALITY", "half")]),
        ("medium", &[("LARP_MENU_CONSOLE", "series-s"), (S_RES, "720"), (X_RES, "1080to1440"), (DLSS, "quality"), (RT, "off"),
            ("LARP_AMBIENT", "0.8"), ("LARP_AMBIENT_SPECULAR", "1"), ("LARP_AMBIENT_AIR", "1"), ("LARP_PAINTED_EVERY", ""), ("LARP_TEXTURE_QUALITY", "half")]),
        ("high", &[("LARP_MENU_CONSOLE", "series-x"), (X_RES, "1080to1440"), (S_RES, "720"), (DLSS, "quality"), (RT, "off"),
            ("LARP_AMBIENT", "0.8"), ("LARP_AMBIENT_SPECULAR", "1"), ("LARP_AMBIENT_AIR", "1"), ("LARP_PAINTED_EVERY", ""), ("LARP_TEXTURE_QUALITY", "medium")]),
        ("veryhigh", &[("LARP_MENU_CONSOLE", "series-x"), (X_RES, "1440"), (S_RES, "720"), (DLSS, "dlaa"), (RT, "software"),
            ("LARP_AMBIENT", "0.8"), ("LARP_AMBIENT_SPECULAR", "1"), ("LARP_AMBIENT_AIR", "1"), ("LARP_PAINTED_EVERY", ""), ("LARP_TEXTURE_QUALITY", "")]),
        ("max", &[("LARP_MENU_CONSOLE", "series-x"), (X_RES, "4k"), (S_RES, "720"), (DLSS, "dlaa"), (RT, "hardware"),
            ("LARP_AMBIENT", "0.8"), ("LARP_AMBIENT_SPECULAR", "1"), ("LARP_AMBIENT_AIR", "1"), ("LARP_PAINTED_EVERY", "4"), ("LARP_TEXTURE_QUALITY", "")]),
    ];

    /// The rows preset `name` sets; `None` for `custom` or an unknown name.
    pub fn preset_rows(name: &str) -> Option<&'static [(&'static str, &'static str)]> {
        PRESETS.iter().find(|(n, _)| *n == name).map(|(_, rows)| *rows)
    }
}

/// An NVIDIA RTX card's generation (20, 30, 40, 50) and whether it is a workstation card, from
/// its name (Darner's `streamline::rtx_generation`).
pub fn rtx_generation(name: &str) -> Option<(u32, bool)> {
    let name = letters_and_digits(name);
    let words: Vec<&str> = name.split_whitespace().collect();
    let at = words.iter().position(|w| w.starts_with("RTX"))?;
    let has = |w: &str| words.contains(&w);
    if has("BLACKWELL") || words.get(at + 1) == Some(&"PRO") {
        return Some((50, true));
    }
    if has("ADA") {
        return Some((40, true));
    }
    if let Some(next) = words.get(at + 1)
        && let Some(digits) = next.strip_prefix('A')
        && digits.starts_with(|c: char| c.is_ascii_digit())
    {
        return Some((30, true));
    }
    let model = rtx_model(&name)?;
    if has("QUADRO") {
        return Some((20, true));
    }
    Some((model / 100, false))
}

/// A card name's ASCII letters (upper case) and digits, anything else a space.
fn letters_and_digits(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { ' ' }).collect()
}

/// The model number of a GeForce RTX card in its name: the four digits after "RTX" (4080 in
/// "NVIDIA GeForce RTX 4080 SUPER"); `None` for another name.
fn rtx_model(name: &str) -> Option<u32> {
    let name = letters_and_digits(name);
    let at = name.find("RTX")?;
    let mut rest = name[at + 3..].trim_start();
    // "RTX(TM) 5080", "RTX(R) 5080": the mark's letters come before the number.
    for mark in ["TM ", "R "] {
        if let Some(after) = rest.strip_prefix(mark) {
            rest = after.trim_start();
        }
    }
    let model: String = rest.chars().take_while(char::is_ascii_digit).collect();
    if model.len() == 4 { model.parse().ok() } else { None }
}

pub const NVIDIA: u32 = 0x10DE;
pub const AMD: u32 = 0x1002;
pub const INTEL: u32 = 0x8086;

/// The card the game runs on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Gpu {
    /// Its full name as Windows gives it ("NVIDIA GeForce RTX 2070 SUPER").
    pub name: String,
    /// The PCI vendor id ([`NVIDIA`], [`AMD`], [`INTEL`]).
    pub vendor_id: u32,
    /// The PCI device id.
    pub device_id: u32,
    /// Its own memory in MB (`DedicatedVideoMemory`).
    pub dedicated_mb: u64,
    /// Windows' budget for its own memory now, in MB (`QueryVideoMemoryInfo`, local); `None`
    /// when not asked.
    pub budget_mb: Option<u64>,
}

impl Gpu {
    /// The maker, by the vendor id.
    pub fn vendor(&self) -> &'static str {
        match self.vendor_id {
            NVIDIA => "NVIDIA",
            AMD => "AMD",
            INTEL => "Intel",
            _ => "other",
        }
    }

    /// An NVIDIA RTX card's generation (20, 30, 40, 50) and whether it is a workstation card
    /// ([`rtx_generation`], which reads workstation names too).
    pub fn rtx(&self) -> Option<(u32, bool)> {
        if self.vendor_id != NVIDIA {
            return None;
        }
        rtx_generation(&self.name)
    }

    /// A laptop's card ("... Laptop GPU"): kept lower, as 8 GB laptops capped near 6.6 GB.
    pub fn laptop(&self) -> bool {
        self.name.to_ascii_lowercase().contains("laptop")
    }

    /// The budget, or when unknown play-rig's estimate from the card's own memory (93.3 %).
    pub fn budget_or_estimate(&self) -> (u64, bool) {
        match self.budget_mb {
            Some(b) => (b, true),
            None => (self.dedicated_mb * 933 / 1000, false),
        }
    }
}

/// Whether the card's memory is mapped through a Resizable BAR: the window the CPU can write
/// into video memory through is larger than the old 256 MB ([`bar_of`], from Vulkan's memory
/// heaps; not checked in this build).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ResizableBar {
    On,
    Off,
    /// Not checked, or the check failed ([`Hardware::rebar_why`] says why).
    #[default]
    Unknown,
}

/// The old BAR's size: a window of this much or less is not a Resizable BAR.
pub const BAR_SMALL_MB: u64 = 256;

/// Vulkan's memory flags [`bar_of`] reads (`VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT`,
/// `VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT`).
pub const VK_DEVICE_LOCAL: u32 = 1;
pub const VK_HOST_VISIBLE: u32 = 2;

/// The Resizable BAR state from a card's Vulkan memory types, each as (property flags, size in
/// bytes of its heap), and its own memory `vram_mb`: on when memory that is both in video memory
/// and writable by the CPU sits in a heap larger than [`BAR_SMALL_MB`], with the window's size
/// ("full" from 90 % of the card's memory on); off when that heap is 256 MB or smaller, or there
/// is none.
pub fn bar_of(types: &[(u32, u64)], vram_mb: u64) -> (ResizableBar, String) {
    let both = VK_DEVICE_LOCAL | VK_HOST_VISIBLE;
    let window_mb = types
        .iter()
        .filter(|(flags, _)| flags & both == both)
        .map(|(_, size)| size >> 20)
        .max();
    match window_mb {
        Some(mb) if mb > BAR_SMALL_MB => {
            let full = vram_mb > 0 && mb * 10 >= vram_mb * 9;
            let size = if full { "full" } else { "partial" };
            (
                ResizableBar::On,
                format!("CPU window into video memory {mb} MB ({size}; Vulkan)"),
            )
        }
        Some(mb) => (
            ResizableBar::Off,
            format!("CPU window into video memory {mb} MB, the old size (Vulkan)"),
        ),
        None => (
            ResizableBar::Off,
            "no video memory the CPU can write to (Vulkan)".to_owned(),
        ),
    }
}

/// The first Windows build with GPU upload heaps (D3D12's write-combined video memory the CPU
/// writes into directly; Agility SDK 1.613 post,
/// <https://devblogs.microsoft.com/directx/agility-sdk-1-613-0/>).
pub const UPLOAD_HEAP_BUILD: u32 = 26080;

/// Whether the game can use GPU upload heaps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UploadHeaps {
    Yes,
    No,
    Unknown,
}

/// [`UploadHeaps`] from the Windows `build` and the Resizable BAR state, and why: a build
/// before [`UPLOAD_HEAP_BUILD`] lacks them whatever the BIOS says; on a new enough build they
/// need a Resizable BAR (and a driver that offers them, which only a D3D12 device can tell; not
/// asked here).
pub fn upload_heaps(build: Option<u32>, bar: ResizableBar) -> (UploadHeaps, String) {
    match (build, bar) {
        (None, _) => (
            UploadHeaps::Unknown,
            "the Windows build is not known".to_owned(),
        ),
        (Some(b), _) if b < UPLOAD_HEAP_BUILD => (
            UploadHeaps::No,
            format!(
                "this Windows build ({b}) is too old for GPU upload heaps (they need {UPLOAD_HEAP_BUILD})"
            ),
        ),
        (Some(b), ResizableBar::On) => (
            UploadHeaps::Yes,
            format!("Windows build {b} and a Resizable BAR (the driver decides too)"),
        ),
        (Some(b), ResizableBar::Off) => (
            UploadHeaps::No,
            format!("Windows build {b} has them, but they need a Resizable BAR"),
        ),
        (Some(b), ResizableBar::Unknown) => (
            UploadHeaps::Unknown,
            format!("Windows build {b} has them; the Resizable BAR is not known"),
        ),
    }
}

/// The main monitor's mode now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Monitor {
    pub width: u32,
    pub height: u32,
    pub refresh_hz: u32,
}

/// What [`recommend`] decides from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hardware {
    /// The card the game runs on (`LARP_ADAPTER`, else the one the monitor is on, else the
    /// the first by high-performance preference, as this build's host device takes it).
    pub gpu: Option<Gpu>,
    pub rebar: ResizableBar,
    /// How [`Hardware::rebar`] was found, or why it is not known.
    pub rebar_why: String,
    /// The Windows build (`CurrentBuildNumber`), for [`upload_heaps`].
    pub windows_build: Option<u32>,
    /// The PC's memory in MB.
    pub ram_mb: u64,
    /// The commit limit (memory and page files) and what is left of it now, in MB.
    pub commit_limit_mb: u64,
    pub commit_free_mb: u64,
    /// Hardware-accelerated GPU scheduling ([`hags`]), which DLSS frame generation needs on
    /// Windows; `None`: unknown (under Wine).
    pub hags: Option<bool>,
    pub monitor: Option<Monitor>,
}

/// A tier (see the module's table).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    T0,
    T1,
    T2,
    T3,
    T4,
}

impl Tier {
    /// The tier of a budget in MB.
    pub fn of_budget(mb: u64) -> Tier {
        match mb {
            0..5_500 => Tier::T0,
            5_500..9_000 => Tier::T1,
            9_000..14_000 => Tier::T2,
            14_000..20_000 => Tier::T3,
            _ => Tier::T4,
        }
    }

    pub fn number(self) -> u8 {
        self as u8
    }

    /// Its budgets, in words.
    pub fn range(self) -> &'static str {
        match self {
            Tier::T0 => "under 5.5 GB",
            Tier::T1 => "5.5 to 9 GB",
            Tier::T2 => "9 to 14 GB",
            Tier::T3 => "14 to 20 GB",
            Tier::T4 => "20 GB and more",
        }
    }

    /// The F1 preset it starts from.
    pub fn base_preset(self) -> &'static str {
        match self {
            Tier::T0 => "ultra",
            Tier::T1 => "low",
            Tier::T2 => "medium",
            Tier::T3 => "veryhigh",
            Tier::T4 => "max",
        }
    }

    /// Whether its pick rests on our own measured runs (only tier 1's does).
    pub fn measured(self) -> bool {
        self == Tier::T1
    }

    /// What its pick rests on.
    pub fn basis(self) -> &'static str {
        match self {
            Tier::T0 => "player reports, Dec 2026, not measured",
            Tier::T1 => "measured on an 8 GB RTX 2070 SUPER; player reports, Dec 2026, agree",
            Tier::T2 => "player reports, Dec 2026, not measured",
            Tier::T3 => {
                "play-rig's picks (two runs on an RTX 4080 16 GB) and player reports, Dec 2026"
            }
            Tier::T4 => "a guess from four player reports, Dec 2026, not measured",
        }
    }
}

/// The settings picked for a PC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recommendation {
    /// The tier the settings are for: [`Recommendation::budget_tier`] after the caps.
    pub tier: Tier,
    /// The tier the budget alone gives.
    pub budget_tier: Tier,
    /// The budget, in MB, and whether Windows gave it (else estimated).
    pub budget_mb: u64,
    pub budget_known: bool,
    /// The card's RTX generation (20, 30, 40, 50), when it is an RTX card.
    pub rtx_series: Option<u32>,
    /// The F1 preset the tier starts from.
    pub base: &'static str,
    /// What F1's PRESETS shows: `base`, or `custom` when a row of it was changed.
    pub preset: &'static str,
    /// The F1 rows to set (key, stored value), PRESETS first, then the preset's rows, then the
    /// rest. Every key is an F1 row and every value one it lists.
    pub settings: Vec<(&'static str, &'static str)>,
    /// Why, one line a choice ("7.2 GB video memory budget -> tier 1 (5.5 to 9 GB)").
    pub reasons: Vec<String>,
    /// Warnings, and what play-rig would also do that no F1 row holds (not written).
    pub notes: Vec<String>,
    /// The main monitor's width and height, if known.
    pub monitor: Option<(u32, u32)>,
}

impl Recommendation {
    /// The value picked for `key`, if any.
    pub fn get(&self, key: &str) -> Option<&'static str> {
        self.settings
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| *v)
    }
}

const CONSOLE: &str = "LARP_MENU_CONSOLE";
const X_RES: &str = "LARP_MENU_RES";
const S_RES: &str = "LARP_MENU_S_RES";
const DLSS: &str = "LARP_MENU_DLSS";
const RT: &str = "LARP_MENU_RT";
const FRAMEGEN: &str = "LARP_MENU_FRAMEGEN";
const FG_TYPE: &str = "LARP_MENU_FG_TYPE";
const FPS: &str = "LARP_MENU_FPS";
/// The commit play-rig wants free, and under which it makes the fewest pipelines at once.
const COMMIT_COMFORT_MB: u64 = 32 * 1024;
const COMMIT_TIGHT_MB: u64 = 26 * 1024;
/// Memory up to which a PC counts as a 16 GB one (Windows shows a little under the size sold).
const RAM_16_GB_MB: u64 = 16 * 1024 + 512;
/// ... and as a 32 GB one.
const RAM_32_GB_MB: u64 = 32 * 1024 + 512;
const PLAYERS: &str = "player reports, Dec 2026";

fn gb(mb: u64) -> String {
    format!("{:.1} GB", mb as f64 / 1024.0)
}

/// The settings for `hw`, with the reason for each.
pub fn recommend(hw: &Hardware) -> Recommendation {
    let mut reasons = Vec::new();
    let mut notes = Vec::new();
    let (budget_mb, budget_known) = hw.gpu.as_ref().map_or((0, false), Gpu::budget_or_estimate);
    let budget_tier = Tier::of_budget(budget_mb);
    match &hw.gpu {
        None => reasons.push(format!(
            "no card found -> tier {} ({})",
            budget_tier.number(),
            budget_tier.range()
        )),
        Some(_) if budget_known => reasons.push(format!(
            "{} video memory budget -> tier {} ({})",
            gb(budget_mb),
            budget_tier.number(),
            budget_tier.range()
        )),
        Some(g) => reasons.push(format!(
            "{} video memory budget, estimated from {} of the card's own -> tier {} ({})",
            gb(budget_mb),
            gb(g.dedicated_mb),
            budget_tier.number(),
            budget_tier.range()
        )),
    }

    // The caps.
    let rtx = hw.gpu.as_ref().and_then(Gpu::rtx);
    let mut tier = budget_tier;
    let mut cap = |most: Tier, why: String| {
        if tier > most {
            tier = most;
            reasons.push(format!("{why} -> at most tier {}", most.number()));
        }
    };
    if hw.ram_mb > 0 && hw.ram_mb <= RAM_16_GB_MB {
        cap(
            Tier::T1,
            format!(
                "{} of memory: 16 GB PCs sat near 10 fps and crashed in the city, whatever the card ({PLAYERS})",
                gb(hw.ram_mb)
            ),
        );
    }
    if hw.gpu.as_ref().is_some_and(Gpu::laptop) {
        cap(
            Tier::T1,
            format!("a laptop card: 8 GB laptops capped near 6.6 GB and stuttered ({PLAYERS})"),
        );
    }
    match (hw.gpu.as_ref(), rtx) {
        (_, Some((series, _))) if series <= 30 => cap(
            Tier::T2,
            format!(
                "RTX {series} series: fps follows the generation more than the memory, a 24 GB RTX 3090 ran like an 8 GB card ({PLAYERS})"
            ),
        ),
        (Some(g), None) if g.vendor_id != NVIDIA => cap(
            Tier::T2,
            format!(
                "an {} card: no player data on this layer yet, so the careful settings",
                g.vendor()
            ),
        ),
        (Some(_), None) => cap(Tier::T2, "an NVIDIA card without RTX: no DLSS".to_owned()),
        _ => {}
    }

    let base = tier.base_preset();
    let base_rows = settings::preset_rows(base).unwrap_or(&[]);
    let mut rows: Vec<(&'static str, &'static str)> = base_rows.to_vec();
    let set =
        |rows: &mut Vec<(&'static str, &'static str)>, key: &'static str, value: &'static str| {
            match rows.iter_mut().find(|(k, _)| *k == key) {
                Some(row) => row.1 = value,
                None => rows.push((key, value)),
            }
        };
    reasons.push(format!(
        "tier {}: preset {} ({})",
        tier.number(),
        base.to_uppercase(),
        tier.basis()
    ));

    match tier {
        Tier::T0 if rtx.is_some() => {
            // What the 4-6 GB laptops ended on: the cheapest scene with DLSS Ultra Performance.
            set(&mut rows, S_RES, "360");
            set(&mut rows, DLSS, "ultraperformance");
            reasons.push(format!(
                "tier 0: Series S at 640x360 with DLSS Ultra Performance and low textures, what 4-6 GB laptops ended on at 9-20 fps ({PLAYERS})"
            ));
        }
        Tier::T2 => reasons.push(format!(
            "tier 2: Series S. Series X (F1 CONSOLE) is an opt-in here: it crashed at boot on a 4070 SUPER 12 GB and hung at 10.4 of 10.8 GB on a 5070 12 GB ({PLAYERS})"
        )),
        Tier::T3 => {
            set(&mut rows, DLSS, "quality");
            reasons.push("tier 3: DLSS Quality, as play-rig picks".to_owned());
        }
        _ => {}
    }
    let height = hw.monitor.map(|m| m.height).filter(|h| *h > 0);
    if tier >= Tier::T3 {
        // 4K only where the monitor shows it (or is unknown); else what it has the lines for.
        let res = match height {
            Some(h) if h < 1440 => "1080to1440",
            Some(h) if h < 2160 => "1440",
            _ if tier == Tier::T4 => "4k",
            _ => "1440",
        };
        if !rows.contains(&(X_RES, res)) {
            set(&mut rows, X_RES, res);
            match height {
                Some(h) => {
                    reasons.push(format!("Series X picture {res}: the monitor has {h} lines"))
                }
                None => reasons.push(format!("Series X picture {res}")),
            }
        }
    }
    if rows.iter().any(|(k, v)| *k == RT && *v != "off") {
        set(&mut rows, RT, "off");
        reasons.push(format!(
            "ray tracing off: it crashed (device removed) on nearly every card class that tried it ({PLAYERS}); F1 RAY TRACING to try it"
        ));
    }

    match (hw.gpu.as_ref(), rtx) {
        (Some(_), Some((series, _))) => reasons.push(format!("RTX {series} series: DLSS")),
        (gpu, _) => {
            set(&mut rows, CONSOLE, "series-s");
            set(&mut rows, S_RES, "720");
            set(&mut rows, DLSS, "off");
            let what = match gpu {
                Some(g) if g.vendor_id == NVIDIA => "an NVIDIA card without RTX".to_owned(),
                Some(g) => format!("an {} card", g.vendor()),
                None => "no card found".to_owned(),
            };
            reasons.push(format!(
                "{what}: no DLSS, so Series S at 1280x720 with a 1920x1080 picture (other sizes need DLSS)"
            ));
            if gpu.is_some_and(|g| matches!(g.vendor_id, AMD | INTEL)) {
                reasons.push(format!(
                    "no player data for {} cards with numbers to tier them (AMD: four reports, Intel Arc: none; {PLAYERS})",
                    gpu.map_or("", Gpu::vendor)
                ));
            }
        }
    }

    let mut extra: Vec<(&'static str, &'static str)> = Vec::new();
    match rtx {
        Some((series, _)) if series >= 40 => {
            if hw.hags == Some(false) {
                extra.push((FRAMEGEN, "0"));
                reasons.push(format!(
                    "RTX {series} series: frame generation off, GPU scheduling is off (DLSS frame generation needs it)"
                ));
            } else if tier < Tier::T2 {
                extra.push((FRAMEGEN, "0"));
                reasons.push(format!(
                    "RTX {series} series: frame generation off at tier {}, its room starves the textures under 9 GB (measured on 8 GB; {PLAYERS})",
                    tier.number()
                ));
            } else {
                extra.push((FRAMEGEN, "2"));
                extra.push((FG_TYPE, "auto"));
                reasons.push(format!(
                    "RTX {series} series with GPU scheduling {}: DLSS frame generation 2x",
                    if hw.hags.is_some() { "on" } else { "unknown (Wine)" }
                ));
            }
        }
        Some((series, _)) => {
            extra.push((FRAMEGEN, "0"));
            reasons.push(format!(
                "RTX {series} series: frame generation off (no DLSS frame generation; FSR 3 or the MFG Unlocker mod in F1 if wanted)"
            ));
        }
        None => {
            extra.push((FRAMEGEN, "0"));
            reasons
                .push("frame generation off (FSR 3 frame generation in F1 if wanted)".to_owned());
        }
    }
    if let Some(m) = hw.monitor.filter(|m| m.refresh_hz >= 100) {
        extra.push((FPS, "1000"));
        reasons.push(format!(
            "no frame cap: a {} Hz monitor is above anything the layer renders",
            m.refresh_hz
        ));
    }
    // The Resizable BAR changes no pick (play-rig has no rule for it): a note.
    match hw.rebar {
        ResizableBar::On => notes.push(format!("Resizable BAR on: {} (changes no setting)", hw.rebar_why)),
        ResizableBar::Off if tier <= Tier::T1 => notes.push(format!(
            "Resizable BAR off ({}), as on the measured tier 1 PC; turning it on in the BIOS is not measured here (changes no setting)",
            hw.rebar_why
        )),
        ResizableBar::Off => notes.push(format!("Resizable BAR off: {} (changes no setting)", hw.rebar_why)),
        ResizableBar::Unknown => notes.push(format!(
            "Resizable BAR not known: {}; the game says so at start (changes no setting)",
            hw.rebar_why
        )),
    }

    notes.push(format!(
        "expect about 12-30 fps before frame generation on any card; a higher tier buys picture and frame generation, not base fps ({PLAYERS})"
    ));
    if hw.commit_free_mb > 0 && hw.commit_free_mb < COMMIT_TIGHT_MB {
        notes.push(format!(
            "only {} of commit free: play-rig would set LARP_PIPELINE_WORKERS=2 (no F1 row; not written)",
            gb(hw.commit_free_mb)
        ));
    } else if hw.commit_free_mb > 0 && hw.commit_free_mb < COMMIT_COMFORT_MB {
        notes.push(format!(
            "{} of commit free, under the 32 GB the game wants: play-rig would set LARP_PIPELINE_WORKERS=4 (no F1 row; not written)",
            gb(hw.commit_free_mb)
        ));
    }
    let series_x = rows.iter().any(|(k, v)| *k == CONSOLE && *v == "series-x");
    if series_x && hw.ram_mb > 0 && hw.ram_mb <= RAM_32_GB_MB {
        notes.push(format!(
            "Series X with {} of memory: 32 GB PCs ran out of memory and swapped at Series X 4K; a 40-80 GB page file is what players used ({PLAYERS})",
            gb(hw.ram_mb)
        ));
    }

    let preset = if rows.as_slice() == base_rows {
        base
    } else {
        "custom"
    };
    if preset == "custom" {
        reasons.push(format!(
            "PRESETS shows CUSTOM: rows of {} were changed above",
            base.to_uppercase()
        ));
    }
    let mut all = vec![(settings::PRESET, preset)];
    all.extend(rows);
    all.extend(extra);
    Recommendation {
        tier,
        budget_tier,
        budget_mb,
        budget_known,
        rtx_series: rtx.map(|(series, _)| series),
        base,
        preset,
        settings: all,
        reasons,
        notes,
        monitor: hw.monitor.map(|m| (m.width, m.height)),
    }
}

/// The memory play-rig keeps for DLSS frame generation (`$FrameGenVramMB`, 2300 MB).
const FRAMEGEN_VRAM_MB: u64 = 2300;

/// Switches chosen at each start from the PC and never saved: `(switch, value, reason)`.
///
/// These are not the saved picks of [`recommend`] (the F1 rows the player may change): they are
/// engine switches, worked out again at every start from what the PC has free right then, and
/// they sit below everything the player set (the settings file, `--set`). Only
/// `scripts\play-rig.ps1`'s two rules, copied with the same thresholds, and nothing else:
///
/// * `LARP_TEXTURE_ROOM_PERCENT` (play-rig.ps1 lines 450-463): with frame generation at 2x or
///   more, the card's budget (93.3 % of its own memory) less 2300 MB for frame generation, as a
///   percent of the budget, rounded down and held to 80..=90; set only when above 80 (a 12 GB card
///   gets the layer's own 80).
/// * `LARP_PIPELINE_WORKERS` (lines 473-478): `2` under 26 GB of commit free, `4` under 32 GB
///   (the figure rounded to 0.1 GB, as the script does); the layer's own choice above that. A
///   commit figure of 0 is "not known" here and sets nothing.
///
/// `framegen_x` is the frame generation factor this start runs with (0 off).
pub fn per_start(hw: &Hardware, framegen_x: u32) -> Vec<(&'static str, String, String)> {
    let mut out = Vec::new();
    if framegen_x >= 2
        && let Some(gpu) = &hw.gpu
        && gpu.dedicated_mb > 0
    {
        let budget = gpu.dedicated_mb as f64 * 0.933;
        let percent = (100.0 * (budget - FRAMEGEN_VRAM_MB as f64) / budget)
            .floor()
            .clamp(80.0, 90.0) as u32;
        if percent > 80 {
            out.push((
                "LARP_TEXTURE_ROOM_PERCENT",
                percent.to_string(),
                format!(
                    "{:.0} GB card, about {:.1} GB kept for frame generation instead of the 12 GB card's fifth (play-rig)",
                    gpu.dedicated_mb as f64 / 1024.0,
                    (100 - percent) as f64 * budget / 100.0 / 1024.0
                ),
            ));
        }
    }
    if hw.commit_free_mb > 0 {
        let free = (hw.commit_free_mb as f64 / 1024.0 * 10.0).round() / 10.0;
        let (tight, comfort) = (
            (COMMIT_TIGHT_MB / 1024) as f64,
            (COMMIT_COMFORT_MB / 1024) as f64,
        );
        if free < tight {
            out.push((
                "LARP_PIPELINE_WORKERS",
                "2".to_owned(),
                format!("only {free:.1} GB of commit free (play-rig)"),
            ));
        } else if free < comfort {
            out.push((
                "LARP_PIPELINE_WORKERS",
                "4".to_owned(),
                format!(
                    "{free:.1} GB of commit free, under the {} GB the game wants (play-rig)",
                    comfort as u32
                ),
            ));
        }
    }
    out
}


// ------------------------------------------------------------ onto this build's rows

/// This build's rows auto-detect sets, by their keys: the console (the menu's own file) and the
/// title's settings (`settings.ini`).
pub const CONSOLE_ROW: &str = "console";
pub const RESOLUTION_ROW: &str = "resolution";
pub const MODE_ROW: &str = "upscaler_mode";
pub const FRAMEGEN_ROW: &str = "frame_generation";
pub const TEXTURE_ROW: &str = "texture_detail";
/// Every row [`base_picks`] gives, in its order.
pub const ROWS: [&str; 5] = [CONSOLE_ROW, RESOLUTION_ROW, MODE_ROW, FRAMEGEN_ROW, TEXTURE_ROW];

/// The picks of `rec` on this build's rows, `(row, value)`, in [`ROWS`]' order. Darner's rows
/// without one here are left out: ray tracing (always off in the picks; this build has no ray
/// tracing row), the frame cap (`1000` on a fast monitor; this build's frame cap row has no
/// "none", and unset it already follows the title), the frame generator's type (auto, this
/// build's default), PRESETS and the lighting rows (not in this build).
///
/// - console: as picked;
/// - output size: Series S 1920x1080 (Darner's Series S picture), Series X 2560x1440, or
///   3840x2160 where Darner picks its 4K picture; on Series X and a monitor that is not 16:9
///   the size of its shape instead ([`of_the_monitors_shape`]);
/// - upscaler mode: Darner's DLSS mode (DLAA is native; DLSS off, the cards without DLSS, plays
///   1280x720 of 1920x1080, which is quality); the upscaler itself stays this build's default
///   (DLSS on NVIDIA, else FSR);
/// - frame generation: off or 2x as picked;
/// - texture detail: Darner's LOW (quarter size) is two levels down, HIGH, MEDIUM and HALF are
///   one, the full textures stay full.
pub fn base_picks(rec: &Recommendation) -> Vec<(&'static str, &'static str)> {
    let console = rec.get(CONSOLE).unwrap_or("series-x");
    let resolution = match (console, rec.get(X_RES)) {
        ("series-s", _) => "1920x1080",
        (_, Some("4k")) => of_the_monitors_shape(rec.monitor, true).unwrap_or("3840x2160"),
        _ => of_the_monitors_shape(rec.monitor, false).unwrap_or("2560x1440"),
    };
    let mode = match rec.get(DLSS) {
        Some("balanced") => "balanced",
        Some("performance") => "performance",
        Some("ultraperformance") => "ultra performance",
        Some("dlaa") => "native",
        _ => "quality",
    };
    let framegen = match rec.get(FRAMEGEN) {
        Some("2") => "2x",
        _ => "off",
    };
    let texture = match rec.get("LARP_TEXTURE_QUALITY") {
        Some("low") => "2 levels down",
        Some("half" | "medium" | "high") => "1 level down",
        _ => "full",
    };
    vec![
        (CONSOLE_ROW, console),
        (RESOLUTION_ROW, resolution),
        (MODE_ROW, mode),
        (FRAMEGEN_ROW, framegen),
        (TEXTURE_ROW, texture),
    ]
}

/// The output size for a `monitor` that is not 16:9, in the place of 2560x1440 or of 3840x2160 (`large`): 3840x1080 on a 32:9 monitor of that size, where
/// a 16:9 picture would leave half of it black. The monitor's own size where the Resolution row has it and it is not too large for what was picked, else
/// the largest of its shape that fits. `None`: the monitor is 16:9 or not known, or the row has none of its shape.
fn of_the_monitors_shape(monitor: Option<(u32, u32)>, large: bool) -> Option<&'static str> {
    use crate::panels::f1::base::game::settings::SETTINGS;
    /// The same within 3 %, as the launcher's Aspect ratio has it (3440x1440 is 21:9).
    fn alike((w, h): (u32, u32), (x, y): (u32, u32)) -> bool {
        let (a, b) = (u64::from(w) * u64::from(y), u64::from(x) * u64::from(h));
        a.max(b) * 100 <= a.min(b) * 103
    }
    let monitor @ (width, height) = monitor.filter(|&(w, h)| w > 0 && h > 0 && !alike((w, h), (16, 9)))?;
    // (As many lines as the 16:9 size has, and a little more where the monitor has no other.)
    let lines = if large { 2400 } else { 1600 };
    let sizes = SETTINGS.iter().find(|s| s.key == RESOLUTION_ROW)?.choices.iter().map(|c| (larp_game::settings::size_of(c.value), c.text));
    let fits = sizes.filter(|&((w, h), _)| h <= lines && w <= width && h <= height && alike((w, h), monitor));
    fits.max_by_key(|&((w, h), _)| u64::from(w) * u64::from(h)).map(|(_, text)| text)
}

/// How [`to_write`] treats the player's saved rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    /// Only rows the player has not saved. The picture rows (the ones a Darner preset sets: the
    /// console, the output size, the upscaler's mode, texture detail) go together: one of them
    /// saved keeps all of them as the player has them.
    Unset,
    /// Every row of the recommendation (the player asked to apply it).
    All,
}

/// Whether `key` is one of the rows a Darner preset sets.
fn picture_row(key: &str) -> bool {
    matches!(key, CONSOLE_ROW | RESOLUTION_ROW | MODE_ROW | TEXTURE_ROW)
}

/// The value saved for `key` in `lines` (its last line).
pub fn saved<'a>(lines: &'a [(String, String)], key: &str) -> Option<&'a str> {
    lines.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

/// The rows of `picks` to write over the saved `lines`, and the keys left as the player has
/// them.
pub fn to_write(
    picks: &[(&'static str, &'static str)],
    lines: &[(String, String)],
    fill: Fill,
) -> (Vec<(&'static str, &'static str)>, Vec<&'static str>) {
    if fill == Fill::All {
        return (picks.to_vec(), Vec::new());
    }
    let has = |key: &str| saved(lines, key).is_some();
    let picture_saved = lines.iter().any(|(k, _)| picture_row(k));
    let (mut write, mut kept) = (Vec::new(), Vec::new());
    for &(key, value) in picks {
        if has(key) || (picture_saved && picture_row(key)) {
            kept.push(key);
        } else {
            write.push((key, value));
        }
    }
    (write, kept)
}

/// The menu file's key that says what auto-detect last wrote:
/// `tier=1;console=series-s;upscaler_mode=performance;...`.
pub const AUTO_KEY: &str = "auto";
/// The menu file's key set once the first start's offer was made (answered or not).
pub const OFFERED_KEY: &str = "auto_offered";

/// What auto-detect last wrote, from [`AUTO_KEY`]'s value.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AutoMark {
    /// The tier it picked for.
    pub tier: Option<u8>,
    /// The rows it wrote, with the values it wrote.
    pub picks: Vec<(String, String)>,
}

impl AutoMark {
    /// The value auto-detect wrote for `key`, if it wrote one.
    pub fn pick(&self, key: &str) -> Option<&str> {
        self.picks.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }
}

/// The mark in `value` (`None`: auto-detect never wrote).
pub fn auto_mark(value: Option<&str>) -> Option<AutoMark> {
    let value = value.filter(|v| !v.is_empty())?;
    let mut mark = AutoMark::default();
    for part in value.split(';') {
        match part.split_once('=') {
            Some(("tier", t)) => mark.tier = t.trim().parse().ok(),
            Some((k, v)) if ROWS.contains(&k.trim()) => mark.picks.push((k.trim().to_owned(), v.trim().to_owned())),
            _ => {}
        }
    }
    Some(mark)
}

/// [`AUTO_KEY`]'s value for the rows `written` at `tier`.
pub fn auto_mark_value(tier: Tier, written: &[(&str, &str)]) -> String {
    let mut value = format!("tier={}", tier.number());
    for (k, v) in written {
        value.push_str(&format!(";{k}={v}"));
    }
    value
}

/// Where a row's value comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// Not saved: the build's own default.
    Unset,
    /// As auto-detect last wrote it.
    Auto,
    /// Set or changed by the player (in F1 or by hand).
    Player,
}

/// Where the value of `key` in the saved `lines` comes from, by the `mark`.
pub fn origin(key: &str, lines: &[(String, String)], mark: Option<&AutoMark>) -> Origin {
    let Some(value) = saved(lines, key) else {
        return Origin::Unset;
    };
    match mark {
        Some(mark) if mark.pick(key) == Some(value) => Origin::Auto,
        _ => Origin::Player,
    }
}

/// A row a write changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub key: &'static str,
    /// Its value before (`None`: not saved), and where that came from.
    pub old: Option<String>,
    pub was: Origin,
    pub new: &'static str,
}

/// The rows of `write` whose value differs from the saved `lines` (old -> new).
pub fn changes(lines: &[(String, String)], write: &[(&'static str, &'static str)], mark: Option<&AutoMark>) -> Vec<Change> {
    write
        .iter()
        .filter(|(k, v)| saved(lines, k) != Some(*v))
        .map(|&(key, new)| Change { key, old: saved(lines, key).map(str::to_owned), was: origin(key, lines, mark), new })
        .collect()
}

/// The line to show the player after auto-detect wrote its picks.
pub fn summary(rec: &Recommendation) -> String {
    format!(
        "Auto-detected base settings for your PC: tier {} ({} video memory), preset {} - {}. You can change any of them, or run auto-detect again (F1, Tools).",
        rec.tier.number(),
        gb(rec.budget_mb),
        rec.preset.to_uppercase(),
        rec.reasons.join("; ")
    )
}

/// The same as one short line for F1's box, without the reasons:
/// "Preset low for 7.2 GB video memory, RTX 20 series".
pub fn short_summary(rec: &Recommendation) -> String {
    let card = rec.rtx_series.map_or_else(String::new, |s| format!(", RTX {s} series"));
    format!("Preset {} for {} video memory{card}", rec.preset, gb(rec.budget_mb))
}

// ------------------------------------------------------------ the PC

/// [`detect_in_game`].
#[cfg(windows)]
pub fn detect() -> Hardware {
    detect_in_game()
}

/// The PC as the game will see it. Cheap (DXGI, the registry, a display query); no D3D12
/// device is made, and no Vulkan loader (the Resizable BAR is left unknown).
#[cfg(windows)]
pub fn detect_in_game() -> Hardware {
    let (ram_mb, commit_limit_mb, commit_free_mb) = memory();
    Hardware {
        gpu: gpu(),
        rebar: ResizableBar::Unknown,
        rebar_why: "not checked inside the game".to_owned(),
        windows_build: windows_build(),
        ram_mb,
        commit_limit_mb,
        commit_free_mb,
        hags: hags(),
        monitor: monitor(),
    }
}

/// The card the host device is made on, as this build picks it (`crate::panels::f1::base::gpu::host`): the first
/// hardware adapter by high-performance preference; with its name and own memory in bytes.
#[cfg(windows)]
fn hardware_adapter() -> Option<(windows::Win32::Graphics::Dxgi::IDXGIAdapter1, String, u64)> {
    use windows::Win32::Graphics::Dxgi::{
        CreateDXGIFactory2, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_CREATE_FACTORY_FLAGS, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, IDXGIAdapter1,
        IDXGIFactory6,
    };
    // SAFETY: plain DXGI queries.
    unsafe {
        let factory: IDXGIFactory6 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0)).ok()?;
        for i in 0.. {
            let Ok(adapter) = factory.EnumAdapterByGpuPreference::<IDXGIAdapter1>(i, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE) else { break };
            let Ok(desc) = adapter.GetDesc1() else { continue };
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let len = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
            let name = String::from_utf16_lossy(&desc.Description[..len]);
            return Some((adapter, name, desc.DedicatedVideoMemory as u64));
        }
        None
    }
}

#[cfg(windows)]
fn gpu() -> Option<Gpu> {
    use windows::Win32::Graphics::Dxgi::{DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO, IDXGIAdapter3};
    use windows::core::Interface;
    let (adapter, name, own) = hardware_adapter()?;
    // SAFETY: plain DXGI queries that fill our structures.
    unsafe {
        let desc = adapter.GetDesc1().ok()?;
        let budget_mb = adapter.cast::<IDXGIAdapter3>().ok().and_then(|a| {
            let mut info = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            a.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut info).ok()?;
            (info.Budget > 0).then_some(info.Budget >> 20)
        });
        Some(Gpu {
            name: name.trim().to_owned(),
            vendor_id: desc.VendorId,
            device_id: desc.DeviceId,
            dedicated_mb: own >> 20,
            budget_mb,
        })
    }
}

/// The PC's memory, the commit limit and what is left of it, in MB.
#[cfg(windows)]
fn memory() -> (u64, u64, u64) {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: plain data the call fills in.
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: a sized structure.
    if unsafe { GlobalMemoryStatusEx(&mut m) } == 0 {
        return (0, 0, 0);
    }
    (m.ullTotalPhys >> 20, m.ullTotalPageFile >> 20, m.ullAvailPageFile >> 20)
}

/// The Windows build (`CurrentBuildNumber`), for [`upload_heaps`].
#[cfg(windows)]
pub(crate) fn windows_build() -> Option<u32> {
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (key, value) = (wide(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"), wide("CurrentBuildNumber"));
    let mut out = [0u16; 32];
    let mut bytes = std::mem::size_of_val(&out) as u32;
    // SAFETY: NUL-terminated names and room for a short string.
    let status = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, key.as_ptr(), value.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), out.as_mut_ptr().cast(), &mut bytes)
    };
    if status != 0 {
        return None;
    }
    let len = out.iter().position(|&c| c == 0).unwrap_or(out.len());
    String::from_utf16_lossy(&out[..len]).trim().parse().ok()
}

/// Hardware-accelerated GPU scheduling on the card the game runs on, as Windows' graphics
/// kernel says it; where that cannot be asked (before Windows 10 2004, Wine), the registry.
///
/// The registry alone said "off" on a Windows 11 PC (build 26300, RTX 4070 Ti, driver 621.01)
/// that has no `HwSchMode` value and has scheduling on (the kernel: supported 1, enabled 1,
/// enabled by default 0), and the picks turned frame generation off there.
///
/// Under Wine: unknown. Proton sets no `HwSchMode`, so the registry said "off" and the picks
/// turned frame generation off on every Linux PC, while DLSS frame generation 2x runs there
/// (Proton Experimental 11.0-20261209, RTX 5080, NVIDIA 620.85.02, 2026-12-14).
#[cfg(windows)]
fn hags() -> Option<bool> {
    if on_wine() {
        return None;
    }
    kernel_hags().or_else(registry_hags)
}

/// `D3DKMT_WDDM_2_7_CAPS`: bit 0 `HwSchSupported`, bit 1 `HwSchEnabled`, bit 2
/// `HwSchEnabledByDefault`.
#[cfg(any(windows, test))]
fn hags_enabled(caps: u32) -> bool {
    caps & 2 != 0
}

/// Whether we run under Wine (ntdll exports `wine_get_version`).
#[cfg(windows)]
pub(crate) fn on_wine() -> bool {
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};
    // SAFETY: plain lookups in ntdll, always loaded.
    unsafe {
        let ntdll = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
        !ntdll.is_null() && GetProcAddress(ntdll, c"wine_get_version".as_ptr().cast()).is_some()
    }
}

#[cfg(windows)]
fn kernel_hags() -> Option<bool> {
    use windows_sys::Wdk::Graphics::Direct3D::{
        D3DKMT_CLOSEADAPTER, D3DKMT_OPENADAPTERFROMLUID, D3DKMT_QUERYADAPTERINFO, D3DKMT_WDDM_2_7_CAPS, D3DKMTCloseAdapter,
        D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo, KMTQAITYPE_WDDM_2_7_CAPS,
    };
    use windows_sys::Win32::Foundation::LUID;
    // Wine's gdi32 has no D3DKMTQueryAdapterInfo before Wine 9: a call there faults.
    if on_wine() {
        return None;
    }
    let (adapter, ..) = hardware_adapter()?;
    // SAFETY: a plain DXGI query.
    let luid = unsafe { adapter.GetDesc1() }.ok()?.AdapterLuid;
    let mut open = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: LUID { LowPart: luid.LowPart, HighPart: luid.HighPart }, hAdapter: 0 };
    // SAFETY: a structure of ours the call fills in.
    if unsafe { D3DKMTOpenAdapterFromLuid(&mut open) } != 0 {
        return None;
    }
    let mut caps = D3DKMT_WDDM_2_7_CAPS::default();
    let mut query = D3DKMT_QUERYADAPTERINFO {
        hAdapter: open.hAdapter,
        Type: KMTQAITYPE_WDDM_2_7_CAPS,
        pPrivateDriverData: (&raw mut caps).cast(),
        PrivateDriverDataSize: size_of::<D3DKMT_WDDM_2_7_CAPS>() as u32,
    };
    // SAFETY: the adapter opened above and room for the caps asked for.
    let status = unsafe { D3DKMTQueryAdapterInfo(&mut query) };
    // SAFETY: the handle opened above, closed once.
    unsafe { D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: open.hAdapter }) };
    // SAFETY: the caps are one DWORD, and every bit pattern is one.
    (status == 0).then(|| hags_enabled(unsafe { caps.Anonymous.Value }))
}

/// `HwSchMode` = 2. No value: off.
#[cfg(windows)]
fn registry_hags() -> Option<bool> {
    use windows_sys::Win32::Foundation::ERROR_FILE_NOT_FOUND;
    use windows_sys::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RegGetValueW};
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (key, value) = (wide(r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers"), wide("HwSchMode"));
    let mut out = 0u32;
    let mut bytes = 4u32;
    // SAFETY: NUL-terminated names and room for a DWORD.
    let status = unsafe {
        RegGetValueW(HKEY_LOCAL_MACHINE, key.as_ptr(), value.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), (&raw mut out).cast(), &mut bytes)
    };
    match status {
        0 => Some(out == 2),
        ERROR_FILE_NOT_FOUND => Some(false),
        _ => None,
    }
}

/// The main monitor's mode now.
#[cfg(windows)]
fn monitor() -> Option<Monitor> {
    use windows_sys::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW};
    // SAFETY: plain data the call fills in.
    let mut mode: DEVMODEW = unsafe { std::mem::zeroed() };
    mode.dmSize = size_of::<DEVMODEW>() as u16;
    // SAFETY: a sized structure the call fills in; no device name: the main monitor.
    let ok = unsafe { EnumDisplaySettingsW(std::ptr::null(), ENUM_CURRENT_SETTINGS, &mut mode) } != 0;
    (ok && mode.dmPelsHeight > 0).then_some(Monitor { width: mode.dmPelsWidth, height: mode.dmPelsHeight, refresh_hz: mode.dmDisplayFrequency })
}

#[cfg(test)]
mod monitor_tests {
    use super::*;

    fn resolution(monitor: (u32, u32), budget_mb: u64) -> &'static str {
        let card = Gpu { vendor_id: 0x10de, name: "NVIDIA GeForce RTX 4090".into(), budget_mb: Some(budget_mb), ..Gpu::default() };
        let hw = Hardware {
            gpu: Some(card),
            ram_mb: 64 * 1024,
            commit_limit_mb: 96 * 1024,
            commit_free_mb: 80 * 1024,
            monitor: Some(Monitor { width: monitor.0, height: monitor.1, refresh_hz: 60 }),
            ..Hardware::default()
        };
        base_picks(&recommend(&hw)).into_iter().find(|(k, _)| *k == RESOLUTION_ROW).unwrap().1
    }

    #[test]
    fn a_monitor_that_is_not_16_9_gets_a_picture_of_its_shape() {
        for (monitor, is) in [
            ((3840, 1080), "3840x1080"),
            ((3840, 1200), "3840x1200"),
            ((5120, 1440), "5120x1440"),
            ((3440, 1440), "3440x1440"),
            ((2560, 1080), "2560x1080"),
            ((3840, 1600), "3840x1600"),
            ((2560, 1600), "2560x1600"),
            // (One of a size the row does not have.)
            ((7680, 2160), "5120x1440"),
        ] {
            assert_eq!(resolution(monitor, 23_000), is, "{monitor:?}");
        }
        assert_eq!((resolution((5120, 2160), 23_000), resolution((5120, 2160), 16_000)), ("5120x2160", "3840x1600"));
        // 16:9 stays as it was, and so does a monitor nothing is known of.
        for (monitor, is) in [((1920, 1080), "2560x1440"), ((2560, 1440), "2560x1440"), ((3840, 2160), "3840x2160")] {
            assert_eq!(resolution(monitor, 23_000), is, "{monitor:?}");
        }
        assert_eq!(of_the_monitors_shape(None, true), None);
        // Series S has its own.
        assert_eq!(resolution((3440, 1440), 7_000), "1920x1080");
    }
}
