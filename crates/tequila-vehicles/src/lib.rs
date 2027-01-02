//! Data-only standalone vehicles. All paths to stock data are read-only.
mod catalog;
mod handling;
mod keys;
mod master;
mod package;
mod register;
mod stream;

pub use catalog::{Identity, Vehicle};
pub use master::Master;
pub use package::Fleet;

mod cache;
mod menu;
mod persistence;
pub use cache::Compiled;
pub use menu::MenuIndex;
pub use persistence::Ledger;
mod lock;
mod mount;
pub use mount::Mount;

#[cfg(test)]
mod tests;
