//! Programs the types refuse, each kept refused (CLOUD-2904).
//!
//! A rule a type holds has no run-time case: what would show it broken is a
//! program that compiles. Each file under `tests/compile_fail/` is one, and
//! its `.stderr` is the compiler's reason, so a type loosened until the
//! program builds, or refused for something else, is red here.
//!
//! A gate the lap's `tree-gates` step runs, never a test: `trybuild` compiles
//! this crate's dependencies in a target of its own. A red run panics, so it
//! exits non-zero. `TRYBUILD=overwrite` records a moved message.

fn main() {
    // ABSOLUTE: a pattern matching nothing is trybuild's success, and `cargo
    // run` starts in the caller's directory.
    trybuild::TestCases::new().compile_fail(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/compile_fail/*.rs"
    ));
}
