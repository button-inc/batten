//! Batten's fact model and what sits beneath it (CLOUD-2789, phase 2).
//!
//! The first package `batten modules cycle` let the `batten` crate shed: every
//! module here is below the crate's one large component, and nothing here
//! reaches back into `batten`. `batten` re-exports each module under its old
//! name, so `crate::facts::…` resolves there exactly as it did.
//!
//! # Effect
//!
//! What each module states; this root adds none.

pub use batten_fsio as fsio;

// FIRST, because `error` declares `Native` through it.
#[doc(hidden)]
pub mod token_enum;

pub mod cache;
pub mod coupling;
pub mod digest;
pub mod dispatch;
pub mod dispatch_goal;
pub use batten_fsio::durable;
pub mod error;
pub mod facts;
#[cfg(any(test, debug_assertions))]
pub mod forge_shape;
pub mod identity;
/// Rust call sites, parsed — where a token sits, not merely that it appears.
pub mod invocation;
pub mod json;

// `batten_facts::json` is the one spelling of JSON in every crate, this one
// included (CLOUD-3135).
extern crate self as batten_facts;
pub mod lap_probe;
pub mod minted;
pub mod pattern_table;
pub mod register;
pub mod scratch;
pub mod source;
pub mod unit_store;
pub mod units;
/// The `use` graph: which module reaches which, resolved through the root's own
/// re-export table.
pub mod uses;
