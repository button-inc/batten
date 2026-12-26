//! The verdict over a paired measurement, over the compiled engine
//! (CLOUD-1163 unit 10).
//!
//! # Why this tier, and why it is the whole tier
//!
//! `perf_pair.rs` next door can only exercise the SKIP, because a real
//! measurement needs two release builds and a worktree. This suite has the
//! opposite shape and is the better half of the pair for it: the decision is a
//! pure function of records on stdin, so **every verdict is reachable from a
//! fixture in milliseconds**, with no build, no hyperfine and no merge base. That
//! is what the retired `tests/perf-compare.bats` was for, and it is why the port
//! keeps a stdin channel rather than folding the comparison invisibly into
//! `gate`.
//!
//! Driven over the compiled binary rather than with `with input as`, per
//! `rules/policy-modules.md`: the exemption table reaches the predicate
//! through `[perf]` in the committed authority, and a fabricated table would
//! prove the decision works over a shape the engine may be unable to build.
//!
//! # The retirement ledger
//!
//! `mise-tasks/perf-compare.sh`, `tests/perf-compare.bats`, `mise-tasks/perf-gate.sh`
//! and `tests/perf-gate.bats` are retired here. Four file arms, because a
//! retirement owes one per deleted path.
//
// changed: mise-tasks/perf-compare.sh crates/batten/src/perf.rs kind:mechanism crates/batten/tests/it/perf_compare.rs the exit codes are Batten's rather than the shell's — see the block below
// changed: tests/perf-compare.bats crates/batten/src/perf.rs kind:mechanism crates/batten/tests/it/perf_compare.rs the cases that asserted exit 1 for a regression and 2 for could-not-look now assert 2 and 3
// carried: mise-tasks/perf-gate.sh crates/batten/src/perf.rs kind:mechanism crates/batten/tests/it/perf_compare.rs
// carried: tests/perf-gate.bats crates/batten/src/perf.rs kind:mechanism crates/batten/tests/it/perf_compare.rs
//
// `kind:mechanism` on all four, and the field is load-bearing here rather than
// ceremonial (CLOUD-1182). Neither successor is a new top-level verb: `perf` is
// an existing noun with an existing `pair`, and this adds two sub-verbs to it, so
// the command surface gains no root. Writing `kind:verb` would have counted this
// among the 77 arms that widened the core.
//
// THE EXIT CODES CHANGE, WHICH IS WHY TWO ARMS ARE `changed` AND NOT `carried`.
// `perf-compare.sh` answered 1 for a regression and 2 for could-not-look. In the
// engine `2` is the policy verdict everywhere and `1`/`3` are the only codes a
// failure produces, with no per-verb exception — so a regression is now 2 and a
// could-not-look 3. Both callers (`verify`'s body and the `perf` CI job) test for
// zero, so no caller can observe the difference; a `carried` arm would tell a
// reader the codes survived, and they did not.
//
// --- the case granularity ----------------------------------------------------
//
// `perf-compare.bats` had 20 cases and `perf-gate.bats` 6, and every title below
// is the retired suite's own — read off the deleted files rather than restated
// from the design, which is the error `bats count dropped` caught on the
// first draft of this block.
//
// carried: "a pair within the threshold passes, and names the threshold" crates/batten/tests/it/perf_compare.rs
// carried: "a path past the threshold is a regression, named with both arms and the ratio" crates/batten/tests/it/perf_compare.rs
// carried: "a slow machine moves both arms and is not a regression" crates/batten/tests/it/perf_compare.rs
// carried: "a path that got faster passes" crates/batten/tests/it/perf_compare.rs
// carried: "the threshold is a boundary, not a suggestion" crates/batten/tests/it/perf_compare.rs
// carried: "the threshold clears the measured noise floor (n=30, max 1.102x)" crates/batten/tests/it/perf_compare.rs
// carried: "the threshold is honoured from the environment" crates/batten/tests/it/perf_compare.rs
// carried: "a head arm with no base arm is could-not-look, not a pass" crates/batten/tests/it/perf_compare.rs
// carried: "base arms alone are could-not-look — there is nothing to judge" crates/batten/tests/it/perf_compare.rs
// carried: "empty stdin is could-not-look, and names the redirect" crates/batten/tests/it/perf_compare.rs
// carried: "an unpaired record shape is could-not-look and points at the line" crates/batten/tests/it/perf_compare.rs
// carried: "an arm that is neither base nor head is malformed, not ignored" crates/batten/tests/it/perf_compare.rs
// carried: "a zero base would divide, so it is malformed rather than infinite" crates/batten/tests/it/perf_compare.rs
// carried: "every regressed path is reported, not just the first" crates/batten/tests/it/perf_compare.rs
// carried: "a skip is a pass, never an empty stream handed to the comparison" crates/batten/tests/it/perf_compare.rs
// carried: "records reach the comparison, which is the whole composition" crates/batten/tests/it/perf_compare.rs
// subsumed: "a paired measurement that did not complete passes its code through" crates/batten/src/perf.rs kind:mechanism
// subsumed: "THE DEFECT: could-not-look is not flattened into a regression" crates/batten/src/perf.rs kind:mechanism
// subsumed: "a regression's code reaches the caller" crates/batten/src/perf.rs kind:mechanism
// subsumed: "the comparison's could-not-look reaches the caller too" crates/batten/src/perf.rs kind:mechanism
//
// THE FOUR `subsumed` ARMS ARE THE ENTRY WORTH READING, and they are all
// `perf-gate.bats`'s. Every one pinned SHELL PLUMBING that `perf-gate.sh` needed
// in order to be correct, by stubbing `perf-pair` on `PATH` and watching an exit
// code travel: `perf-pair | perf-compare` would hand the pipeline the gate's
// status alone, so a measurement that failed outright arrived as empty stdin and
// was reported as could-not-look — the right code for the wrong reason. The
// program answered with a temporary file, a `grep '^arm='` to tell a skip from a
// measurement, and an explicit passthrough of `$rc`. Those four cases held it to
// that.
//
// In process there is no pipeline to lose a status in, and no sibling program to
// stub. `gate` holds an `Outcome` as a VALUE and matches on it, so a skip and a
// failed measurement are different variants rather than two readings of one byte
// stream, and `?` propagates the failure. The property still holds, and it holds
// by construction — which is what makes these `subsumed` rather than `carried`:
// nothing re-asserts them because there is no longer a mechanism to assert about,
// and a `carried` arm would point at a case that cannot exist.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use common::{Fixture, run_with_stdin, stderr, stdout};

/// A pair of records for one path, at the two given p50s, each arm's
/// instruction count `p50 × 1,000,000` so the two ratios agree.
fn pair(path: &str, base: f64, head: f64) -> String {
    let ir = |p50: f64| format!("{:.0}", p50 * 1_000_000.0);
    format!(
        "arm=base path={path} p50={base} p95={base} mean={base} runs=100 ir={}\n\
         arm=head path={path} p50={head} p95={head} mean={head} runs=100 ir={}\n",
        ir(base),
        ir(head)
    )
}

/// One path's two records at equal wall time and the given instruction counts.
fn ir_pair(path: &str, base: u64, head: u64) -> String {
    format!(
        "arm=base path={path} p50=3 p95=3 mean=3 runs=100 ir={base}\n\
         arm=head path={path} p50=3 p95=3 mean=3 runs=100 ir={head}\n"
    )
}

/// A checkout whose authority declares `rows` under `[perf]`.
fn repo(name: &str, rows: &str) -> std::path::PathBuf {
    Fixture::new(name)
        // `version = 1` is load-bearing: every case here reaches the config to
        // read `[perf]`, and a fixture missing it answers `Usage` for a reason
        // that has nothing to do with the verdict under test.
        .config(&format!(
            "version = 1\n\n[[rule]]\nid = \"noop\"\nkind = \"forbid\"\nglob = \"*.nothing\"\n\
             pattern = \"x\"\nseverity = \"warn\"\nscope = \"tree\"\n{rows}"
        ))
        .git()
        .base_commit()
        .build()
}

/// The ordinary checkout: no accepted regressions.
fn plain(name: &str) -> std::path::PathBuf {
    repo(name, "")
}

// --- what counts as a record -------------------------------------------------

#[test]
fn stdin_carrying_no_records_at_all_is_could_not_look() {
    // Empty stdin means the driver was never run or its output went somewhere
    // else. Reporting green over it would be a pass bought by measuring nothing.
    let repo = plain("perf-compare-empty");
    let output = run_with_stdin(&repo, &["perf", "compare"], "");
    assert_eq!(output.status.code(), Some(3), "{}", stderr(&output));
    assert!(stderr(&output).contains("stdin is empty"));
}

#[test]
fn a_line_that_is_not_a_paired_record_is_could_not_look_never_skipped() {
    // NOISE IN A VERDICT STREAM IS NOT A PASS. A reader that skipped what it did
    // not understand would compare whatever happened to parse, and report on a
    // subset while looking like it read everything.
    let repo = plain("perf-compare-noise");
    let input = format!("{}warning: something went wrong\n", pair("noop", 3.0, 3.1));
    let output = run_with_stdin(&repo, &["perf", "compare"], &input);
    assert_eq!(output.status.code(), Some(3), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("stdin:3:"),
        "the refusal points at the line: {}",
        stderr(&output)
    );
}

#[test]
fn an_unknown_arm_name_is_not_a_record() {
    let repo = plain("perf-compare-arm");
    let input = "arm=middle path=noop p50=3.0 p95=3.0 mean=3.0 runs=100\n";
    let output = run_with_stdin(&repo, &["perf", "compare"], input);
    assert_eq!(output.status.code(), Some(3), "{}", stderr(&output));
}

#[test]
fn a_record_with_no_path_is_not_a_record() {
    let repo = plain("perf-compare-path");
    let input = "arm=head p50=3.0 p95=3.0 mean=3.0 runs=100\n";
    let output = run_with_stdin(&repo, &["perf", "compare"], input);
    assert_eq!(output.status.code(), Some(3), "{}", stderr(&output));
}

#[test]
fn a_zero_p50_is_refused_rather_than_divided_by() {
    // The denominator. Dividing by it yields an infinity that reads as a
    // catastrophic regression, so the refusal has to come before the arithmetic.
    let repo = plain("perf-compare-zero");
    let input = "arm=base path=noop p50=0 p95=0 mean=0 runs=100\n\
                 arm=head path=noop p50=3.0 p95=3.0 mean=3.0 runs=100\n";
    let output = run_with_stdin(&repo, &["perf", "compare"], input);
    assert_eq!(output.status.code(), Some(3), "{}", stderr(&output));
}

#[test]
fn a_non_numeric_p50_is_not_a_record() {
    let repo = plain("perf-compare-nan");
    let input = "arm=head path=noop p50=fast p95=3.0 mean=3.0 runs=100\n";
    let output = run_with_stdin(&repo, &["perf", "compare"], input);
    assert_eq!(output.status.code(), Some(3), "{}", stderr(&output));
}

// --- what counts as a comparison ----------------------------------------------

#[test]
fn no_head_arm_at_all_is_could_not_look() {
    let repo = plain("perf-compare-no-head");
    let input = "arm=base path=noop p50=3.0 p95=3.0 mean=3.0 runs=100 ir=3000000\n";
    let output = run_with_stdin(&repo, &["perf", "compare"], input);
    assert_eq!(output.status.code(), Some(3), "{}", stderr(&output));
    assert!(stderr(&output).contains("no `head` measurements"));
}

#[test]
fn a_head_path_the_base_never_measured_is_could_not_look_never_a_pass() {
    // THE PARTIAL-COVERAGE FALSE GREEN, which this repository keeps re-meeting: an
    // unpaired path means the base build failed to measure it, and reporting green
    // over a comparison that did not happen is worse than saying so.
    let repo = plain("perf-compare-unpaired");
    let input = format!(
        "{}arm=head path=wired p50=9.0 p95=9.0 mean=9.0 runs=100 ir=9000000\n",
        pair("noop", 3.0, 3.1)
    );
    let output = run_with_stdin(&repo, &["perf", "compare"], &input);
    assert_eq!(output.status.code(), Some(3), "{}", stderr(&output));
    assert!(stderr(&output).contains("'wired'"), "{}", stderr(&output));
}

// --- the verdict ---------------------------------------------------------------

#[test]
fn a_pair_inside_the_threshold_passes() {
    let repo = plain("perf-compare-inside");
    let output = run_with_stdin(&repo, &["perf", "compare"], &pair("noop", 3.0, 3.3));
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stdout(&output).contains("within 1.3x of the merge base"));
}

#[test]
fn a_pair_past_the_threshold_is_a_regression_naming_both_arms() {
    // The refusal is a POINTER, and here that means the two measurements and the
    // ratio between them — enough to act on without re-running anything.
    let repo = plain("perf-compare-past");
    let output = run_with_stdin(&repo, &["perf", "compare"], &pair("hook", 3.0, 6.0));
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    let said = stderr(&output);
    assert!(
        said.contains("hook: base ir=3000000 -> head ir=6000000 (2x); wall p50 3ms -> 6ms"),
        "{said}"
    );
    assert!(
        said.contains("measured noise floor 1.001x"),
        "the refusal shows the threshold is clear of the noise: {said}"
    );
}

#[test]
fn a_slow_machine_moves_both_arms_and_is_not_a_regression() {
    // THE WHOLE REASON THE VERDICT IS A RATIO. Machine noise is common-mode
    // across a pair measured back to back, so it divides out — a runner that is
    // 9x slower than the reference moves BOTH arms and changes nothing about
    // whether this commit regressed.
    let repo = plain("perf-compare-slow");
    let output = run_with_stdin(&repo, &["perf", "compare"], &pair("hook", 26.0, 26.4));
    assert!(output.status.success(), "{}", stderr(&output));
}

#[test]
fn a_path_that_got_faster_passes() {
    // A speed-up is not a regression, however large. Worth a case because the
    // comparison is a bare `>` and an author reaching for `!=` or an absolute
    // difference would refuse an improvement.
    let repo = plain("perf-compare-faster");
    let output = run_with_stdin(&repo, &["perf", "compare"], &pair("hook", 9.10, 2.60));
    assert!(output.status.success(), "{}", stderr(&output));
}

#[test]
fn the_threshold_is_a_boundary_not_a_suggestion() {
    // Exactly 1.30x is inside; a hair past it is not. The two arms are what pin
    // the comparison as `>` rather than `>=`, which no single-sided case can.
    let repo = plain("perf-compare-boundary");
    let at = run_with_stdin(&repo, &["perf", "compare"], &pair("hook", 2.00, 2.60));
    assert!(
        at.status.success(),
        "exactly 1.30x is inside: {}",
        stderr(&at)
    );

    let past = run_with_stdin(&repo, &["perf", "compare"], &pair("hook", 2.00, 2.62));
    assert_eq!(past.status.code(), Some(2), "{}", stderr(&past));
}

/// The worst identical-binary instruction-count pair per path: (path, first,
/// second), smaller count first. The first ten are 2 Dec on `bcd545c83`, hand
/// counted (row CLOUD-2975); `wired` carries its single-pass pair and its
/// same-binary ASLR-off extreme, 1.000890, the largest observed. The last eight
/// are the re-derivation through the shipped `perf pair --null` and `count`,
/// five runs, 40 pairs, all counted, worst 1.0006204 (`wired`).
const NULL_IR: [(&str, u64, u64); 18] = [
    ("noop", 9_670_244, 9_670_686),
    ("check", 8_738_785, 8_739_216),
    ("hook", 5_693_289, 5_693_924),
    ("passthrough", 5_272_235, 5_272_652),
    ("posttool", 5_878_145, 5_878_430),
    ("stop", 17_455_249, 17_456_330),
    ("wired", 53_000_382, 53_014_048),
    ("wired", 53_014_270, 53_050_831),
    ("wired", 53_013_070, 53_060_278),
    ("session-start", 5_621_663, 5_621_884),
    ("noop", 9_972_177, 9_972_261),
    ("check", 9_016_202, 9_016_995),
    ("hook", 5_999_841, 6_000_610),
    ("passthrough", 5_580_854, 5_581_197),
    ("posttool", 6_242_271, 6_242_634),
    ("stop", 17_878_935, 17_879_559),
    ("wired", 53_750_630, 53_783_977),
    ("session-start", 5_957_454, 5_957_805),
];

#[test]
fn the_threshold_clears_the_measured_noise_floor() {
    let repo = plain("perf-compare-floor");
    let refused = run_with_stdin(
        &repo,
        &["perf", "compare"],
        &ir_pair("hook", 1_000_000, 9_000_000),
    );
    assert_eq!(refused.status.code(), Some(2), "{}", stderr(&refused));
    let said = stderr(&refused);
    let number = |after: &str| -> f64 {
        let rest = said.split(after).nth(1).expect("the refusal names it");
        rest.trim_start()
            .split('x')
            .next()
            .expect("a number precedes the x")
            .parse()
            .expect("it parses")
    };
    let floor = number("measured noise floor");
    let threshold = number("threshold");

    #[expect(
        clippy::cast_precision_loss,
        reason = "instruction counts in the tens of millions are exact in an f64"
    )]
    let max = NULL_IR
        .iter()
        .map(|(_, first, second)| *second as f64 / *first as f64)
        .fold(f64::MIN, f64::max);
    // A FLOOR UNDER ITS OWN MEASURED NOISE is a gate that cannot tell a change
    // from the host; a threshold at or under the floor is a coin flip.
    assert!(
        floor >= max,
        "floor {floor} below the measured null maximum {max}: {said}"
    );
    assert!(
        threshold > floor,
        "the threshold must stay clear of the floor: {said}"
    );

    // Every measured null pair passes the gate it calibrates.
    for (path, first, second) in NULL_IR {
        let output = run_with_stdin(&repo, &["perf", "compare"], &ir_pair(path, first, second));
        assert!(
            output.status.success(),
            "null pair {path} refused: {}",
            stderr(&output)
        );
    }
}

#[test]
fn every_regressed_path_is_reported_not_just_the_first() {
    // A gate that stops at the first finding makes the second one arrive on the
    // next lap, after another full measurement.
    let repo = plain("perf-compare-all");
    let input = format!("{}{}", pair("hook", 2.0, 6.0), pair("wired", 3.0, 9.0));
    let output = run_with_stdin(&repo, &["perf", "compare"], &input);
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    let said = stderr(&output);
    assert!(said.contains("hook:"), "{said}");
    assert!(said.contains("wired:"), "{said}");
}

#[test]
fn the_ratio_is_instructions_not_wall_time() {
    // CLOUD-2975: equal wall time, a head that executes 1.4x the instructions.
    let repo = plain("perf-compare-ir");
    let output = run_with_stdin(
        &repo,
        &["perf", "compare"],
        &ir_pair("hook", 5_000_000, 7_000_000),
    );
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    let said = stderr(&output);
    assert!(said.contains("ir=5000000"), "{said}");
    assert!(said.contains("ir=7000000"), "{said}");
}

#[test]
fn a_wall_regression_with_equal_instructions_passes_and_is_reported() {
    // A shared container moves wall time by more than the threshold; that is
    // printed on every run and decides nothing.
    let repo = plain("perf-compare-wall");
    let input = "arm=base path=hook p50=3 p95=3 mean=3 runs=100 ir=5000000\n\
                 arm=head path=hook p50=6 p95=6 mean=6 runs=100 ir=5000000\n";
    let output = run_with_stdin(&repo, &["perf", "compare"], input);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let said = stderr(&output);
    assert!(
        said.contains("wall hook p50 3ms -> 6ms (2x), reported, not gated"),
        "{said}"
    );
}

#[test]
fn a_head_without_an_instruction_count_is_could_not_look() {
    let repo = plain("perf-compare-head-uncounted");
    let input = "arm=base path=hook p50=3 p95=3 mean=3 runs=100 ir=5000000\n\
                 arm=head path=hook p50=3 p95=3 mean=3 runs=100 ir=none\n";
    let output = run_with_stdin(&repo, &["perf", "compare"], input);
    assert_eq!(output.status.code(), Some(3), "{}", stderr(&output));
}

#[test]
fn an_uncountable_base_is_reported_never_refused() {
    // Every base commit before the `use-libc-auxv` fix crashes under valgrind on
    // `wired`, so its base arm has no count; that path is reported, not refused.
    let repo = plain("perf-compare-base-uncounted");
    let input = "arm=base path=wired p50=3 p95=3 mean=3 runs=100 ir=none\n\
                 arm=head path=wired p50=9 p95=9 mean=9 runs=100 ir=53000000\n";
    let output = run_with_stdin(&repo, &["perf", "compare"], input);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let said = stderr(&output);
    assert!(said.contains("wired base uncountable"), "{said}");
}

#[test]
fn the_threshold_is_overridable_for_a_re_measurement() {
    // THE FLOOR STAYS CHECKABLE RATHER THAN HISTORICAL. 1.30 is derived from a
    // measured null spread, and `BENCH_REGRESSION_RATIO` is what lets someone
    // re-derive it without editing the constant that records the derivation.
    //
    // Spawned here rather than through `run_with_stdin` because that helper takes
    // no environment, and adding one to it for a single caller would widen a
    // shared helper for this suite's convenience.

    use std::process::Stdio;

    let repo = plain("perf-compare-override");
    let records = pair("noop", 3.0, 3.3);
    let output = common::batten()
        .args(["perf", "compare"])
        .current_dir(&repo)
        .env("BENCH_REGRESSION_RATIO", "1.05")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output_with_stdin(&records)
        .expect("collect the output");
    // The same 1.1x pair that passes at 1.30 is a regression at 1.05, which is
    // what proves the override reached the comparison rather than being ignored.
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("threshold 1.05x"),
        "{}",
        stderr(&output)
    );
}

/// The override is the RUN'S (CLOUD-2904 AU30): `BENCH_REGRESSION_RATIO`
/// stated only on the run's environment, through the public entry, decides
/// the same 1.1x pair a regression at 1.05x, and a run stating nothing judges
/// it at the default and passes. Fails by: the ratio read from the process's
/// environment, where neither run states it.
#[test]
fn the_threshold_override_is_read_from_the_runs_environment() {
    let repo = plain("perf-compare-run-env");
    let records = pair("noop", 3.0, 3.3);
    let run = |env: batten_ambient::host::HostEnv| {
        let entry = batten::Entry::in_process()
            .with_stdin(&records)
            .with_parse_cache(std::sync::Arc::new(
                batten::loader::config::ParseCache::process()
                    .for_one_run()
                    .with_host_env(env),
            ));
        common::run_in_entry(&repo, &["perf", "compare"], entry)
    };
    let stated =
        run(batten_ambient::host::HostEnv::default().set("BENCH_REGRESSION_RATIO", "1.05"));
    assert_eq!(stated.code, 2, "{}", stated.err);
    assert!(stated.err.contains("threshold 1.05x"), "{}", stated.err);
    let unstated = run(batten_ambient::host::HostEnv::default().unset("BENCH_REGRESSION_RATIO"));
    assert_eq!(unstated.code, 0, "{}", unstated.err);
}

// --- the composition -------------------------------------------------------------

#[test]
fn a_skip_is_a_pass_not_an_empty_measurement() {
    // THE PROPERTY THE RETIRED PLUMBING EXISTED TO PRESERVE, asserted over the
    // composed name. HEAD is its own merge base in this fixture, so `pair` skips —
    // and `gate` must report that as a pass rather than handing `compare` an empty
    // stream and reporting its could-not-look.
    let repo = plain("perf-gate-skip");
    let output = run_with_stdin(&repo, &["perf", "gate"], "");
    assert!(
        output.status.success(),
        "a skip is a pass: {}",
        stderr(&output)
    );
    assert!(
        stdout(&output).contains("nothing to compare"),
        "{}",
        stdout(&output)
    );
}

#[test]
fn the_gate_runs_the_pair_and_decides_it_under_one_name() {
    // ONE NAME, so a caller wires in the whole gate and cannot wire in half of it.
    // `ci-local-parity` requires every task a workflow runs to be one `verify`
    // runs, and a single name is what keeps that correspondence readable.
    let repo = plain("perf-gate-one-name");
    let output = run_with_stdin(&repo, &["perf", "gate"], "");
    assert!(output.status.success(), "{}", stderr(&output));
    // It ran the pair rather than only the comparison: the skip line is `pair`'s
    // own, and a `gate` that never called it could not print one.
    assert!(
        stdout(&output).lines().count() >= 2,
        "the pair's reason and the gate's verdict: {}",
        stdout(&output)
    );
}
