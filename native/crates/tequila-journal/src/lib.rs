//! The journal of a session: what the engine did and when, for whoever looks for the reason of a stutter, a full card or a blurry wall.
//!
//! It only watches. This crate knows nothing of the game or the renderer: it has the table of what can be written down ([`kinds`]), a store the
//! game's threads put records into without ever waiting ([`store`]), the thread that writes them to a file ([`journal`], [`file`]), the reader and
//! a summary in plain words ([`summary`], [`csv`], [`trace`]). What is measured, and where, is the business of whoever uses it.
//!
//! * A new measurement: one entry in [`kinds`] and one [`note!`] where it happens. File, summary's list and CSV have it by themselves.
//! * A new area: one entry in [`areas`].
//! * Numbers of kinds and areas are never used for anything else later on. A file carries its own table, so old and new readers get on with it.
//!
//! While nothing is asked for, a [`note!`] is one look at a number in memory, and what it would write is not worked out.
pub mod areas;
pub mod changes;
pub mod compare;
pub mod csv;
pub mod file;
pub mod journal;
pub mod kinds;
pub mod options;
pub mod pictures;
pub mod point;
pub mod pops;
pub mod raw;
pub mod store;
pub mod summary;
pub mod trace;
pub mod units;

pub use areas::Area;
pub use journal::{Start, ends, fact, frame, is_on, put, since_it_began, start, wants, was_on};
pub use kinds::Kind;
pub use options::{Every, Options};
pub use units::{UNKNOWN, known, known_part};

/// Writes a record down if its area is wanted in this much detail: `note!(CardMemory { used, budget, .. })`. Else nothing in it is worked out.
#[macro_export]
macro_rules! note {
    ($kind:ident { $($fields:tt)* }) => {
        if $crate::wants::<$crate::kinds::$kind>() {
            $crate::put(&$crate::kinds::$kind { $($fields)* });
        }
    };
}
