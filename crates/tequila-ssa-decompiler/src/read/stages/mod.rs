//! What a pixel, vertex or mesh program has beside its code: the signatures its
//! author declared and the registers the console fills before it starts. The
//! container says all of it; only [`live`] looks at the code.

pub mod live;
pub mod narrow;
pub mod params;
pub mod record;
pub mod signature;
pub mod turns_seen;
pub mod unread;

pub use record::{Attribute, Begins, Exported, Fetched, Mesh, Pixel, Record, Vertex};

#[cfg(test)]
mod tests;
