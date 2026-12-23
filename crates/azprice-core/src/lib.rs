//! Azure price cache and cost engine.
//!
//! Money math lives here and only here. It is sensitive code: Claude Code or
//! Antigravity writes it, never the local model (see CLAUDE.md).

pub mod alternatives;
pub mod arm;
pub mod armexpr;
pub mod compare;
pub mod cost;
pub mod engine;
pub mod intake;
pub mod model;
pub mod price;
pub mod rules;
pub mod select;
pub mod store;
pub mod unit;

/// Hours in a billing month, as used by the Azure Pricing Calculator.
pub const HOURS_PER_MONTH: u32 = 730;

/// The crate version, for the app's About screen and the smoke test.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}
