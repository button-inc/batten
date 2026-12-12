//! `shell retire partial`'s cost case, in its own test binary (CLOUD-2904).
//!
//! The case asserts over an allocation COUNT, never a clock (CLOUD-2022):
//! `stats_alloc::Region` over an in-process scan is the same number on every
//! runner, where a wall-clock ratio failed green trees at 8.1x on Windows and
//! 10.4x on macOS. The counter has to be the process's global allocator, and in
//! `it` that taxed every one of its cases for this one; here it taxes only this.
//! nextest runs each case in its own process, so the counter belongs to one case.
//!
//! `#[path]` for the reason `policy_modules.rs` gives: ONE copy of the fixture
//! materializer and of the row's fixture, shared with `it`.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

/// Every allocation this binary makes, counted.
#[global_allocator]
pub(crate) static ALLOCATOR: &stats_alloc::StatsAlloc<std::alloc::System> =
    &stats_alloc::INSTRUMENTED_SYSTEM;

#[path = "it/common/mod.rs"]
mod common;

#[path = "it/shell_retirement_fixture.rs"]
mod shell_retirement_fixture;

#[path = "it/shell_retirement_cost.rs"]
mod shell_retirement_cost;
