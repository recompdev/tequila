//! The game on a PC.
//!
//! The game's program was built for a console: its engine speaks to that one's graphics chip, memory, files, sound and system. Here is what stands in
//! the place of all these parts, inside the program: PC code that does what the engine asks for with Windows, Direct3D 12 and nothing else. Nothing is
//! translated on the way, and nothing here knows what the console would have done with an answer.
//!
//! * [`start`]: from Windows' first call into our library to the engine's own entry point.
//! * [`render`]: everything that is drawn (`docs/PC_RENDER.md`).
//! * [`system`]: memory, files, saves, the user, the window, threads, the network (`docs/PC_SYSTEM.md`). Input and sound are crates of their own
//!   (`tequila-input`, `tequila-sound`).
//! * [`engine`]: what is changed in the engine itself: mistakes of its own, sizes, and what the settings ask of it. [`settings`]: the player's file.
//!   [`scale`]: the size it draws in.
//! * [`panels`]: figures and the settings' menu over the picture.
//!   `achievements`: the game's, kept on this PC. `screenshot`: the key for one.
//! * [`trainer`]: options that change the play, by the title's own script functions ([`scripthook`]).
//! * [`scene`]: scripted scenes for tests. [`mods`]: libraries of others beside the program.
//!
//!
//! [`title`] names the build all addresses are of; [`d3d`] is what every caller of Direct3D shares.
mod achievements;
mod advice;
pub mod d3d;
pub mod engine;
mod impulse;
pub mod mods;
pub mod panels;
pub mod player;
pub mod reno4;
pub mod render;
pub mod rows;
pub mod scale;
pub mod scene;
mod screenshot;
mod scripthook;
mod session;
pub mod settings;
pub mod start;
pub mod system;
pub mod title;
// (Its rows are for the menu to call.)
#[allow(dead_code)]
pub(crate) mod trainer;

/// Opt in as a unit. The stock launcher and the previous Native Feed profile
/// must not pick up a single optimisation through a per-feature override.
pub(crate) fn native_next() -> bool {
    static NEXT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *NEXT.get_or_init(|| ["LARP_PC_NATIVE_FEED", "LARP_PC_NATIVE_NEXT"].iter()
        .all(|key| std::env::var(key).is_ok_and(|s| s.trim() == "1")))
}
