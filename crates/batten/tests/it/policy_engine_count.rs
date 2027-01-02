//! One assertion, in its own binary: **a bundle of N modules constructs one
//! engine** (CLOUD-837).
//!
//! The count is the bundle's own (`Bundle::engines`, AU26): a process-wide
//! counter read as a delta raced every case compiling beside it, so the case
//! needed a process to itself. On the bundle it reads only what it built.
//!
//! # Why a counter and not a clock
//!
//! CLOUD-837 §7 is explicit, and the reason is measurable: engine construction
//! is cheap enough that a per-module implementation and a per-bundle one are
//! indistinguishable on a wall clock. That is how the N-linear cost went
//! unmeasured — the published `wired` figure of 8.4ms was taken at N = 1, and a
//! 79-predicate bundle had never been priced at all. A count discriminates where
//! a timing assertion cannot.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use batten::policy;

/// A trivial module in its own sub-package, so N of them compose rather than
/// conflict.
fn module(name: &str) -> (String, String) {
    (
        format!("{name}.rego"),
        format!("package batten.{name}\nimport rego.v1\nrules contains \"{name}\"\n"),
    )
}

#[test]
fn a_bundle_of_n_modules_constructs_exactly_one_engine() {
    let sources: Vec<(String, String)> = ["alpha", "beta", "gamma", "delta", "epsilon"]
        .into_iter()
        .map(module)
        .collect();

    let bundle = policy::compile("policy-many", &sources, &batten_facts::json::json!({}))
        .expect("five modules, one bundle");

    assert_eq!(
        bundle.modules().len(),
        5,
        "all five are in the bundle, so the count below is over five modules"
    );
    assert_eq!(
        bundle.engines(),
        1,
        "five modules must construct ONE engine. Restoring `Engine::new()` to \
         the per-module loop makes this five, which is the shape CLOUD-837 \
         found: N isolated engines that cannot share a helper and do not form a \
         set to analyse."
    );
}
