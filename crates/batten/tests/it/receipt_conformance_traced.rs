//! The receipt conformance cases that reach a tracer (CLOUD-1544, CLOUD-2789).
//!
//! T9 holds a lap at the step lock with a second runner, and only `step run`
//! reaches that lock: `land verify` is one per clone and refuses a second
//! outright. G1 sweeps a toy crate with `mutate cargo`. Both reach a tracer,
//! so their cases live here, in a module the `test:traced` row names, and
//! `receipt_conformance` stays outside the traced lane. Each is still judged
//! by that module's table (its `@traced` rows).

use std::path::Path;
use std::process::Output;

/// G1: one function's text changes; the sweep judges that function's
/// mutants and no other's, and catches them.
#[test]
fn g1() {
    crate::receipt_conformance::judge_one("G1");
}

/// G2: a test reaching one function changes; the sweep re-judges that
/// function's mutants and reuses every other's.
#[test]
fn g2() {
    crate::receipt_conformance::judge_one("G2");
}

/// G3: the last passing run's record is one change ago; the sweep reads the
/// change from that record, not from the target.
#[test]
fn g3() {
    crate::receipt_conformance::judge_one("G3");
}

/// B17: a new test reaching a function; its mutants run, and still do when
/// the sweep is killed partway and run again.
#[test]
fn b17() {
    crate::receipt_conformance::judge_one("B17");
}

/// The `batten mutate cargo` command [`toy_sweep`] runs, not yet started.
fn toy_command(dir: &Path, base: &str) -> crate::common::Batten {
    let provisioned = crate::common::batten()
        .current_dir(dir)
        .args(["provision", "apply"])
        .output()
        .expect("provision the toy");
    assert!(
        provisioned.status.success(),
        "{}",
        crate::common::stderr(&provisioned)
    );
    let mut command = crate::common::batten();
    command
        .current_dir(dir)
        .args(["mutate", "cargo"])
        .env("NEXTEST_PROFILE", "mutants")
        .env("MUTANT_JOB_DISK_MB", "6200")
        .env("MUTANT_JOB_MEMORY_MB", "4000")
        .env("MUTANT_JUDGE_MEMORY_MB", "3500")
        .env("MUTANT_RUNNERS", "cargo-mutants=**/*.rs")
        .env("BATTEN_LAP_BASE", base);
    command
}

/// A FRESH CONTAINER REUSES CASE PASSES ANOTHER PUBLISHED (CLOUD-2959): a
/// case's pass is content, keyed with no branch, commit or container.
///
/// Fails by: passes kept only in the run's own state, so the fresh container
/// re-runs every case of the suite for one changed unit.
#[test]
fn a_fresh_container_runs_only_the_changed_case_of_a_journaled_step() {
    let (ran, notes) = crate::receipt_conformance::journaled_fresh(
        &format!("journaled-fresh-{}", std::process::id()),
        20,
    );
    assert_eq!(
        ran,
        ["u0"],
        "the fresh container ran {ran:?}; its step said: {notes}"
    );
}

/// `batten mutate cargo` over the toy crate at `dir` against `base`, as the
/// `mutant-changed` row runs it.
pub(crate) fn toy_sweep(dir: &Path, base: &str) -> Output {
    toy_command(dir, base).output().expect("sweep the toy")
}

/// T9: every other recorded external call never returns; the lap record's
/// last line names the wait, and killed there the same command proceeds.
#[test]
fn t9() {
    // The tracer is linux's; off it the case has nothing to trace, and its
    // call still compiles on every target (`cfg!`, CLOUD-1148).
    if cfg!(target_os = "linux") {
        crate::receipt_conformance::judge_one("T9");
    }
}

/// B10: a step last recorded three commits back keys from its own record.
/// It reaches a tracer: the other step runs alone through `step run`.
#[test]
fn b10() {
    crate::receipt_conformance::judge_one("B10");
}

/// One step of `dir` run on its own, as a row's task does (`batten step run
/// <id>`): it keys, runs and records that step alone (B10).
pub(crate) fn step_alone(dir: &Path, case: &str, step: &str) -> Output {
    let mut command = crate::common::batten();
    command
        .args(["step", "run", step])
        .env(crate::receipt_conformance::MARK, case)
        .env_remove("BATTEN_TASK_PID")
        .env_remove("CI")
        .current_dir(dir);
    command.streamed_output().expect("run the step")
}

/// F3: one unit of a 300-case journaled step changes, after the seed its
/// first lap leaves; the next lap runs that case alone. It reaches a tracer:
/// the seed is a `mutate cargo` reach run.
#[test]
fn f3() {
    crate::receipt_conformance::judge_one("F3");
}

/// F6: a lap killed with one unit of a 300-unit journaled step open; a fresh
/// container keys and runs that unit alone. It reaches a tracer: the lap's
/// step runs the journaled suite.
#[test]
fn f6() {
    // The tracer is linux's; off it the case has nothing to trace, and its
    // call still compiles on every target (`cfg!`, CLOUD-1148).
    if cfg!(target_os = "linux") {
        crate::receipt_conformance::judge_one("F6");
    }
}

/// F7: a reach seed killed with one case open keeps what it recorded; the
/// next lap after a one-unit change runs that unit and the open one. It
/// reaches a tracer: the seed is a `mutate cargo` reach run.
#[test]
fn f7() {
    // The tracer is linux's; off it the case has nothing to trace, and its
    // call still compiles on every target (`cfg!`, CLOUD-1148).
    if cfg!(target_os = "linux") {
        crate::receipt_conformance::judge_one("F7");
    }
}

/// G5: a change in package `a` runs `a`'s test and those of the packages
/// depending on it, and no other. It reaches a tracer: the seed is a
/// `mutate cargo` reach run.
#[test]
fn g5() {
    crate::receipt_conformance::judge_one("G5");
}

/// The reach seed a passing journaled lap leaves for the next one, run in the
/// foreground: the command `resume::request_seed` spawns detached once the lap
/// releases the land lock.
pub(crate) fn seed_reach(
    dir: &Path,
    case: &str,
    wiring: (&crate::common::state_host::Host, &Path),
) -> Output {
    // THE TOOLING FIRST, as `toy_sweep` provisions it: the seed runs
    // cargo-mutants, which the fixture declares but nothing has installed.
    // UNWIRED, as `toy_sweep` provisions: the wired environment routes the
    // network to the fixture's store host, so a download through it fails
    // to connect (`fetch … client error (Connect)`).
    // INTO THE LAP'S OWN STATE HOME: the seed reads what is provisioned there.
    let provisioned = {
        use crate::common::StateHome as _;
        let mut command = crate::common::batten();
        command.current_dir(dir).args(["provision", "apply"]);
        command
            .state_dir(wiring.1)
            .output()
            .expect("provision the fixture")
    };
    assert!(
        provisioned.status.success(),
        "{}",
        crate::common::stderr(&provisioned)
    );
    crate::receipt_conformance::lap_wired_command(
        dir,
        case,
        wiring,
        &["mutate", "cargo"],
        // AS A LAP'S STAGE STARTS IT (#1276, 10 Dec): the seed inherits the
        // journaled stage's name and the lap's task pid, so what it reports
        // to the lap is read where the stage's own row is.
        &[
            (batten::mutate::resume::SEED_ENV, "1"),
            (batten::mutate::schema::PHASE, "reach"),
            (batten::lap_counts::STEP, "f-u"),
            ("BATTEN_TASK_PID", SEED_TASK_PID),
        ],
    )
    .streamed_output()
    .expect("run the seed")
}

/// The lap task pid [`seed_reach`] reports under.
pub(crate) const SEED_TASK_PID: &str = "424242";

/// Every count the seed reported to its lap ([`SEED_TASK_PID`]) under the
/// stage `stage`'s own name, as `<field> <n>`: the stage's ledger row is read
/// from these, so a seed's mutants here pass for the stage's cases.
pub(crate) fn seed_counts_as(dir: &Path, stage: &str) -> Vec<String> {
    let counts = dir.join(".git").join("batten-records").join("step-counts");
    let prefix = format!("{stage} - ");
    std::fs::read_dir(counts)
        .into_iter()
        .flatten()
        .flatten()
        .flat_map(|group| {
            std::fs::read_dir(group.path())
                .into_iter()
                .flatten()
                .flatten()
        })
        .filter_map(|entry| std::fs::read_to_string(entry.path()).ok())
        .filter_map(|value| value.strip_prefix(&prefix).map(str::to_owned))
        .collect()
}

/// A second runner of `f-b` in `dir`, marked `mark`: it reaches the step lock
/// a held lap's `f-b` holds, and waits there.
#[cfg(target_os = "linux")]
pub(crate) fn second_runner(dir: &Path, (var, mark): (&str, &str)) -> std::process::Child {
    let mut second = crate::common::batten();
    second
        .args(["step", "run", "f-b"])
        .env(var, mark)
        .env_remove("CI")
        .current_dir(dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    second.spawn().expect("start the second runner")
}
