//! The way in for a host: one call, with the card it is for as plain data.
//!
//! Nothing here or below is chosen when the crate is built. Two calls of one
//! process may write for two cards.

use crate::effects::Effects;
use crate::engine::{self, Card, Driver, Form, Request, Samplers, Stopped, layout};
use crate::savings::Savings;
use crate::write::dxil::Writer;
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};

/// The shader, the samplers it holds itself and what its root signature binds.
pub use crate::engine::Answer as EmittedDxil;

/// How many lanes the waves of the target have. Take it from
/// `D3D12_FEATURE_DATA_D3D12_OPTIONS1` where there is a device.
///
/// A console program of 64 lanes is written for waves of 32 too, two lanes in
/// one where it has to be. One that counts on 32 lanes is refused where the
/// target has 64 alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WaveWidth {
    Wave32,
    Wave64,
    /// The driver picks among the sizes from `least` to `most`, and a program
    /// that depends on one of them names it.
    Range {
        least: u8,
        most: u8,
    },
}

impl WaveWidth {
    /// The least and the most lanes.
    pub const fn lanes(self) -> (u8, u8) {
        match self {
            WaveWidth::Wave32 => (32, 32),
            WaveWidth::Wave64 => (64, 64),
            WaveWidth::Range { least, most } => (least, most),
        }
    }

    /// D3D12 has waves of 4 to 128 lanes, in powers of two.
    const fn valid(self) -> bool {
        let (least, most) = self.lanes();
        least.is_power_of_two() && most.is_power_of_two() && 4 <= least && least <= most
    }
}

/// The card and the driver a program is written for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetProfile {
    pub driver: Driver,
    pub waves: WaveWidth,
    /// The driver takes `fma` for `float`. The DXIL validator does not, so only
    /// for a host that hands over unsigned programs and has tried it.
    pub fused_by_name: bool,
    /// The device says that its point samplers cut the place. NVIDIA's do,
    /// whatever is said here.
    pub points_cut: bool,
    /// The last slot, a null view, of a view heap smaller than the title's.
    pub last_view: Option<u32>,
}

impl TargetProfile {
    /// The waves the current cards of a maker have; a host with a device should
    /// put what that says in their place ([`Self::with_waves`]).
    pub const fn new(driver: Driver) -> Self {
        let waves = match driver {
            Driver::Amd | Driver::Radv => WaveWidth::Range {
                least: 32,
                most: 64,
            },
            Driver::Intel => WaveWidth::Range { least: 8, most: 32 },
            Driver::Nvidia | Driver::Other => WaveWidth::Wave32,
        };
        TargetProfile {
            driver,
            waves,
            fused_by_name: false,
            points_cut: false,
            last_view: None,
        }
    }

    /// By the PCI vendor of the adapter. `mesa`: an AMD card is driven by RADV.
    pub const fn for_vendor(vendor: u32, mesa: bool) -> Self {
        Self::new(match vendor {
            0x1002 | 0x1022 if mesa => Driver::Radv,
            0x1002 | 0x1022 => Driver::Amd,
            0x10DE => Driver::Nvidia,
            0x8086 => Driver::Intel,
            _ => Driver::Other,
        })
    }

    pub const fn with_waves(self, waves: WaveWidth) -> Self {
        TargetProfile { waves, ..self }
    }

    /// The passes that pay with this driver.
    pub const fn savings(&self) -> Savings {
        Savings::of(self.driver)
    }

    /// The same as [`engine`] has it, for its other calls.
    pub fn card(&self, savings: Savings) -> Result<Card, DecompileError> {
        if !self.waves.valid() {
            let (least, most) = self.waves.lanes();
            return Err(DecompileError::Waves { least, most });
        }
        Ok(Card {
            driver: self.driver,
            lanes: self.waves.lanes(),
            fused_by_name: self.fused_by_name,
            points_cut: self.points_cut,
            last_view: self.last_view,
            savings,
        })
    }
}

/// Why there is no DXIL. The host keeps what it had.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DecompileError {
    #[error("no card has waves of {least} to {most} lanes")]
    Waves { least: u8, most: u8 },
    /// The program is not read, or has no right form on this target.
    #[error(transparent)]
    Stopped(#[from] Stopped),
    /// A fault of this crate. It is an answer only in a build that unwinds.
    #[error("the decompiler failed: {0}")]
    Failed(String),
}

impl DecompileError {
    /// A name that stays, to search a log by.
    pub fn name(&self) -> &'static str {
        match self {
            DecompileError::Waves { .. } => "shader-target-waves",
            DecompileError::Stopped(stopped) => stopped.name,
            DecompileError::Failed(_) => "shader-decompiler-failed",
        }
    }
}

/// A book of the samplers that programs hold themselves, in the slots behind the
/// title's. Share one among the programs that share a sampler heap.
#[derive(Debug, Default)]
pub struct SamplerBook(RefCell<Vec<(crate::clean::Sampler, bool)>>);

impl Samplers for SamplerBook {
    fn slot(&self, sampler: &crate::clean::Sampler, compares: bool) -> Result<u32, &'static str> {
        let mut all = self.0.borrow_mut();
        let asked = (*sampler, compares);
        let n = all
            .iter()
            .position(|have| *have == asked)
            .unwrap_or(all.len());
        let slot = layout::TITLE_SAMPLERS + n as u32;
        if slot >= layout::SAMPLERS {
            return Err("no slot left for the programs' own samplers");
        }
        if n == all.len() {
            all.push(asked);
        }
        Ok(slot)
    }
}

/// The program of a console container as DXIL for `target`, bound as
/// [`engine::layout`] says. The same arguments give the same bytes.
///
/// The slots of its own samplers count from [`layout::TITLE_SAMPLERS`] in each
/// answer: where programs share a heap, use [`decompile_and_emit_with`].
pub fn decompile_and_emit(
    container_bytes: &[u8],
    target_profile: &TargetProfile,
    savings: Savings,
) -> Result<EmittedDxil, DecompileError> {
    let samplers = SamplerBook::default();
    let mut writer = Writer::default();
    decompile_and_emit_with(
        container_bytes,
        target_profile,
        savings,
        &samplers,
        &mut writer,
    )
}

/// The same with the host's own book of samplers, and with a writer that keeps
/// its memory from one program to the next.
pub fn decompile_and_emit_with(
    container_bytes: &[u8],
    target_profile: &TargetProfile,
    savings: Savings,
    samplers: &dyn Samplers,
    writer: &mut Writer,
) -> Result<EmittedDxil, DecompileError> {
    let request = Request {
        container: container_bytes,
        card: target_profile.card(savings)?,
        samplers,
        form: Form::Plain,
        without: Effects::NONE,
        tune: None,
    };
    let answer = catch_unwind(AssertUnwindSafe(|| engine::translate(&request, writer)));
    answer.map_or_else(
        |why| {
            // It may have stopped half way through a program.
            *writer = Writer::default();
            let text = why.downcast_ref::<String>().map(String::as_str);
            let text = text.or_else(|| why.downcast_ref::<&str>().copied());
            Err(DecompileError::Failed(
                text.unwrap_or("no reason given").into(),
            ))
        },
        |answer| answer.map_err(DecompileError::from),
    )
}

#[cfg(test)]
#[path = "target_tests.rs"]
mod tests;
