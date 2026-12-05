//! A runner transports the engine's verdict; it does not replace one (CLOUD-1090).
//!
//! `[tasks.batten-check]` is consumer #1's gate — the task that evaluates the
//! committed `batten.toml` with batten's own engine. For its whole life it ended
//! `if ! cargo run … enforce; then exit 1; fi`, which collapsed a policy denial
//! (`2`), a config error (`1`) and an internal error (`3`) into one code. `2` is
//! what the entire contract is numbered around (house style §7), so the one place
//! it should be observable was the one place that erased it.
//!
//! **WHY THIS ASSERTS THE BODY'S SHAPE RATHER THAN OBSERVING AN EXIT CODE**, stated
//! rather than discovered. An end-to-end assertion needs a ruleset that DENIES, and
//! this repository's committed ruleset passes by construction — that is the point of
//! it. Producing a denial would mean running the task against a fixture config,
//! which `batten-check` has no flag for: it is hard-wired to `cargo run … enforce`
//! over the working tree. So the honest cheap predicate is the one
//! `tests/task-fail-closed.bats` used for `verify`'s body until both retired into
//! `verify_chain.rs` (CLOUD-843) — read the
//! committed task body and assert the property over it. That suite's own case, *"a
//! captured exit code is checked and exited on, never merely recorded"*, is this
//! predicate one task over.
//!
//! **WHY IT IS NOT IN THAT BATS SUITE**, which is where it belongs on subject. The
//! `shell retire partial` row (`severity = "deny"`) refuses an EDITED `tests/**/*.bats`
//! as `shell edit refused` and an ADDED one as `shell add refused`, and the one
//! admitted edit is a line whose removal names a path the same change deletes. So
//! the bats corpus is closed to an addition like this one. That is CLOUD-1088 —
//! *"the campaign's own door-tier suites have no landable spelling"* — and this file
//! is that gap being routed around rather than argued with. When 1088 lands, this
//! belongs beside the `verify` cases and should move.
//!
//! The bound, so nothing is read as stronger than it is: this proves the body
//! propagates rather than replaces. It does not prove the engine returns `2` for a
//! denial — `crates/batten-base/src/exit.rs`'s own table test owns that — and it cannot
//! prove the two compose without a denying ruleset to run.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

/// The `run` body of one task, through the shared extractor (CLOUD-1914).
///
/// This file used to carry its own scan, keyed on the header and ended at the
/// closing `'''`. It was a second definition of where a task starts and ends, one
/// of four such copies. `common::task_block` is the sweep's own boundary, so a
/// mutation staged under `mutate sweep` is what these cases read.
fn task_body(name: &str) -> String {
    let block = common::task_block(name).unwrap_or_else(|| panic!("{name} is a declared task"));
    let body = common::task_value(&block, "run");
    assert!(!body.is_empty(), "[tasks.{name}] carries a `run` body");
    body
}

/// The `[[step]]` rows of the `batten-check` group in the committed config
/// (CLOUD-2974): the wrapper task retired and its body became these rows, one
/// argv each, which the lap runs as the group.
fn batten_check_rows() -> Vec<toml::Table> {
    common::committed_steps()
        .iter()
        .filter_map(toml::Value::as_table)
        .filter(|row| row.get("group").and_then(toml::Value::as_str) == Some("batten-check"))
        .cloned()
        .collect()
}

/// One `batten-check` row, by id.
fn batten_check_row(id: &str) -> toml::Table {
    batten_check_rows()
        .into_iter()
        .find(|row| row.get("id").and_then(toml::Value::as_str) == Some(id))
        .unwrap_or_else(|| panic!("`{id}` is a batten-check row"))
}

/// One `batten-check` row's `run` argv, by id.
fn run_of(id: &str) -> Vec<String> {
    batten_check_row(id)["run"]
        .as_array()
        .expect("a row's `run` is an argv")
        .iter()
        .map(|word| word.as_str().expect("each word is a string").to_owned())
        .collect()
}

/// ANTI-VACUITY, and it is not ceremony: every assertion below is over rows
/// this file located by reading the table, so a renamed group would leave them
/// all passing over nothing.
#[test]
fn the_batten_check_body_was_found_at_all() {
    let rows = batten_check_rows();
    assert!(
        rows.iter().any(|row| row["run"]
            .as_array()
            .is_some_and(|run| run.iter().any(|word| word.as_str() == Some("enforce")))),
        "the batten-check group invokes the engine: {rows:?}"
    );
}

/// NOT RECEIPT-GATED, and the reason is what `enforce` reads (CLOUD-843 review).
///
/// CHANGED WITH CLOUD-843: the retired body skipped `enforce` on a
/// `step-receipt` hit keyed to the tracked tree. But `enforce` also reads state
/// no pathspec names: the record stores under the git directory
/// (`input.tree.records`), captures, the forge's recorded answers. A record
/// flipping to a deny value with no tracked change hit the receipt and skipped
/// the gate. A `[[step]]` row can key only index entries, tool answers and
/// arguments, so the honest cache for this step is none: the live half
/// declares no `inputs`, a set that resolves to nothing keys nothing, and the
/// row runs every lap (CLOUD-2974).
#[test]
fn the_engine_is_never_answered_from_a_step_receipt() {
    let live = batten_check_row("enforce-live");
    assert!(
        live.get("inputs").is_none(),
        "enforce-live must not be receipt-gated: `enforce` reads record and capture \
         stores outside the tracked tree, which no `[[step]]` row can key: {live:?}"
    );
}

/// The defect itself. `if ! <engine>; then exit 1; fi` is the shape that discards
/// the verdict, and it is refused by name rather than by a general pattern: this is
/// the exact spelling the task carried, so a reader meeting a failure here sees what
/// regressed.
///
/// A row's `run` is an argv the runner spawns (CLOUD-2974), so the guard can
/// only come back inside a shell the row runs: each half must run the engine
/// itself.
#[test]
fn the_engine_invocation_is_not_wrapped_in_a_replacing_guard() {
    for id in ["enforce-tree", "enforce-live"] {
        let run = run_of(id);
        assert_eq!(
            run.first().map(String::as_str),
            Some("batten"),
            "`{id}` runs a wrapper around `enforce`, which can replace every \
             non-zero code the engine emits with 1 — a policy denial (2) and an \
             internal error (3) become indistinguishable. Run the engine itself \
             (CLOUD-1090): {run:?}"
        );
    }
}

/// The positive half, and it is what stops the assertion above being satisfiable by
/// deleting the invocation.
///
/// CHANGED WITH CLOUD-843: the capture-and-re-exit (`verdict=$?` / `exit
/// "$verdict"`) existed only so a receipt could be written after a zero exit.
/// With no receipt, the engine is the chain's TERMINATING entry, so its code is
/// the task's with nothing after it to replace one.
///
/// CHANGED WITH 0c026130: the tree half is receipted behind `step run
/// enforce-tree` and the live half is unreceipted, so the terminating entry is
/// `enforce --half live` — still the bare engine, still last. The assertion is
/// that the LAST entry is an unwrapped `enforce`, which is the property; the
/// exact argv was incidental and is what moved.
///
/// CHANGED WITH CLOUD-2974: the task is gone and each half is its own row, so
/// the live half's argv is the bare engine, with nothing after it to replace
/// its code.
#[test]
fn the_engine_status_is_the_chains_last_entry_so_it_passes_through_unchanged() {
    assert_eq!(
        run_of("enforce-live"),
        [
            "batten",
            "enforce",
            "--half",
            "live",
            "--keyed-base",
            "origin/main"
        ],
        "`enforce` must run bare, so its code is the step's"
    );
}

/// CLOUD-407 must stay fixed, and this file is where a reader would look for it.
///
/// `verify` used to MAP a content failure to `1` so its own `2` could mean "main
/// moved under this branch". That mapper retired with its shell (CLOUD-843): the
/// task is a sequence of steps, each step's code leaves it unchanged — this
/// file's own principle, a runner transports a verdict rather than replacing it —
/// and the lap reads "main moved" off the base itself (`land::confirmed`), so a
/// policy verdict arriving as `2` still stops. What this case pins is the half a
/// reader could undo here: no step re-numbers a code on its way out.
#[test]
fn verify_transports_every_step_s_code_rather_than_re_numbering_it() {
    let body = task_body("verify");
    assert!(
        body.contains("verify:gated") && body.contains("linear-check"),
        "the body read is verify's own sequence: {body}"
    );
    assert!(
        !body.contains("exit "),
        "no step of verify chooses an exit code of its own: {body}"
    );
}
