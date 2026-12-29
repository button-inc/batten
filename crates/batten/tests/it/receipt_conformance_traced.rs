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

/// THE SUITE FAKE'S CONTRACT CASE (rules/rust.md, the trophy's e2e tier):
/// the units fixture seeded once by the real suite tool (cargo-mutants,
/// cargo, nextest, the tracer) and once by [`PromiseSuite`], and both record
/// the same cases, each holding its own fixture read (`units/u/N.txt`). A real
/// trace also reads the binary and its libraries, so the contract is the reads
/// a lap keys on, not every byte. Every case on `PromiseSuite` leans on this.
///
/// Fails by: the fake recording a case the real seed does not, or the reverse,
/// or a case's fixture read missing from either side; or the two seeds'
/// formats naming different probed files. An empty fake listing left the
/// fixture's package unprobed, which folds every file of it into every
/// case's key, so one changed unit re-keyed all of them (18 Dec), while the
/// sealed cases still agreed.
// PROCESS-BOUNDARY: the real suite tool is the reference the fake is held to.
// CONTRACT: PromiseSuite
#[cfg(target_os = "linux")]
#[test]
fn the_suite_fake_records_what_the_real_suite_does() {
    use crate::receipt_publish::{ORIGIN_PATH, STATE_PATH, state_repo, wired_clone};
    let seed = |name: &str, fake: bool| {
        let host = crate::common::state_host::memory_host(
            name,
            vec![
                (ORIGIN_PATH, state_repo(&format!("{name}-origin"))),
                (STATE_PATH, state_repo(name)),
            ],
        );
        let dir = wired_clone(name, &host);
        let ledger = dir.with_file_name(format!("ledger-{name}"));
        let units = crate::receipt_conformance::PROMISE_UNITS;
        crate::receipt_conformance::journaled_into(&dir, &ledger, units);
        let state = crate::common::scratch(&format!("{name}-state")).join("state");
        let suite = if fake {
            batten::mutate::schema::RunSuite::fake(PromiseSuite {
                units,
                ledger: None,
            })
        } else {
            batten::mutate::schema::RunSuite::real()
        };
        let seeded = seed_reach(suite, &dir, name, (&host, &state));
        assert!(seeded.status.success(), "{name}: {seeded:?}");
        sealed_under(&dir, &state)
    };
    let (real, real_probed) = seed("suite-contract-real", false);
    let (fake, fake_probed) = seed("suite-contract-fake", true);
    assert!(!real.is_empty(), "the real seed sealed its cases");
    assert_eq!(fake, real, "both seeds seal the same cases");
    assert!(
        !real_probed.is_empty(),
        "the real seed probed the fixture's library"
    );
    assert_eq!(fake_probed, real_probed, "both seeds probe the same files");
}

/// The cases the reach seed sealed for the checkout at `dir` under the state
/// home `state` ([`batten::mutate::schema::sealed_cases`]), read through the
/// library: sealed records may live in the unit store, not as directories;
/// and the files their formats probed ([`batten::mutate::schema::Format`]).
fn sealed_under(
    dir: &Path,
    state: &Path,
) -> (
    std::collections::BTreeSet<(String, String)>,
    std::collections::BTreeSet<String>,
) {
    let mut scope = batten_ambient::host::HostEnv::default();
    for (name, value) in batten::testing::state_pins(state) {
        scope = scope.set(name, value.display().to_string());
    }
    let base = batten::state::repo_state_dir_in(&scope, &batten::git::state_checkout(&scope, dir))
        .expect("the checkout's state directory")
        .join("mutate")
        .join("schema")
        .join("reach");
    let sealed = batten::mutate::schema::sealed_cases(&batten_facts::unit_store::OnDisk, &base);
    let probed = sealed
        .iter()
        .filter_map(|record| {
            batten::mutate::schema::Format::load(&batten_fsio::disk::Disk, &base, &record.format)
        })
        .flat_map(|format| format.probed)
        .collect();
    (
        sealed.into_iter().map(|record| record.case).collect(),
        probed,
    )
}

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
    let provisioned =
        crate::common::run_in_output(dir, ["provision", "apply"]).expect("provision the toy");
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

/// The promise fixture's suite, faked at its boundary (CLOUD-3135, the testing
/// trophy): `units` cases `u0` … named in `units::u`, each reading its own
/// `units/u/<n>.txt` and passing. Nothing compiles, lists or traces; a run
/// writes each case's record through the recorder's own writer, so the reach
/// the engine collects and seals is a real one. Nothing to mutate, as a change
/// to the units' files alone has none.
pub(crate) struct PromiseSuite {
    /// How many cases the fixture holds.
    pub units: usize,
    /// The ledger a case appends its name to when it runs, as the fixture
    /// crate's own case does under the step's `CONFORMANCE_LEDGER`.
    pub ledger: Option<std::path::PathBuf>,
}

/// The one test binary the fixture's archive holds: `units`' target `u`, so
/// its id reads `units::u`, the binary the seed records its cases under.
const PROMISE_BINARY: &str = "u-fake";

/// The digest the fake archive gives [`PROMISE_BINARY`]: one build, so every
/// lap keys its cases on the same one.
const PROMISE_DIGEST: &str = "promise-suite-units-u";

impl PromiseSuite {
    /// Where the fake archive puts its binary under `root`.
    fn binary(root: &Path) -> std::path::PathBuf {
        root.join("target")
            .join("promise-suite")
            .join(PROMISE_BINARY)
    }

    /// Case `n` ran: its name appended to the ledger.
    fn ran(&self, n: usize) {
        use std::io::Write as _;
        if let Some(ledger) = &self.ledger {
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(ledger)
                .expect("open the ledger");
            writeln!(file, "u{n}").expect("append to the ledger");
        }
    }

    /// A run that passed, saying nothing.
    fn passed() -> batten::mutate::Ran {
        batten::mutate::Ran {
            outcome: batten::mutate::Outcome::Passed,
            output: String::new(),
            stdout: String::new(),
        }
    }
}

/// What real cargo-mutants printed listing the units fixture, recorded by
/// [`record_the_units_listing`] and replayed by [`PromiseSuite`], relative to
/// this package.
const UNITS_LISTING: &str = "tests/fixtures/suite/units-list.json";

/// Re-records [`UNITS_LISTING`]: the units fixture seeded by the real suite
/// tool, its reach wrapped by [`Recording`] so what cargo-mutants printed is
/// kept as printed. Run on purpose when cargo-mutants or the fixture moves:
/// `cargo nextest run -p batten --test it --run-ignored only -E 'test(record_the_units_listing)'`.
#[cfg(target_os = "linux")]
#[ignore = "records real cargo-mutants into the committed listing"]
#[test]
fn record_the_units_listing() {
    use crate::receipt_publish::{ORIGIN_PATH, STATE_PATH, state_repo, wired_clone};
    let name = "suite-listing-record";
    let host = crate::common::state_host::memory_host(
        name,
        vec![
            (ORIGIN_PATH, state_repo(&format!("{name}-origin"))),
            (STATE_PATH, state_repo(name)),
        ],
    );
    let dir = wired_clone(name, &host);
    let ledger = dir.with_file_name(format!("ledger-{name}"));
    crate::receipt_conformance::journaled_into(
        &dir,
        &ledger,
        crate::receipt_conformance::PROMISE_UNITS,
    );
    let state = crate::common::scratch(&format!("{name}-state")).join("state");
    let into = Path::new(env!("CARGO_MANIFEST_DIR")).join(UNITS_LISTING);
    let suite = batten::mutate::schema::RunSuite::reach_by(Recording(into.clone()));
    let seeded = seed_reach(suite, &dir, name, (&host, &state));
    assert!(seeded.status.success(), "{seeded:?}");
    assert!(into.exists(), "the real seed listed the fixture");
}

/// The production suite, keeping what cargo-mutants printed at its path: the
/// recorder's reach, never a fake.
struct Recording(std::path::PathBuf);

impl batten::mutate::schema::Suite for Recording {
    fn list(&self, runner: &Path, root: &Path, diff: Option<&Path>) -> anyhow::Result<String> {
        let printed = batten::mutate::schema::Cargo::default().list(runner, root, diff)?;
        std::fs::create_dir_all(self.0.parent().expect("a fixture directory"))?;
        std::fs::write(&self.0, &printed)?;
        Ok(printed)
    }

    fn compile(
        &self,
        work: &Path,
        args: &[String],
        env: &[(String, String)],
    ) -> anyhow::Result<batten::mutate::Ran> {
        batten::mutate::schema::Cargo::default().compile(work, args, env)
    }

    fn binaries(
        &self,
        dirs: (&Path, &Path, &Path),
        packages: &std::collections::BTreeSet<&str>,
    ) -> anyhow::Result<(std::path::PathBuf, std::path::PathBuf)> {
        batten::mutate::schema::Cargo::default().binaries(dirs, packages)
    }

    fn cases(
        &self,
        work: &Path,
        state: &Path,
        listed: (&Path, &Path),
    ) -> Option<std::collections::BTreeSet<batten::mutate::schema::Case>> {
        batten::mutate::schema::Cargo::default().cases(work, state, listed)
    }

    fn run(
        &self,
        work_and_base: (&Path, &Path),
        args: &[String],
        env: &[(String, String)],
        watching: Option<batten::capture::Watching<'_>>,
    ) -> anyhow::Result<batten::mutate::Ran> {
        batten::mutate::schema::Cargo::default().run(work_and_base, args, env, watching)
    }

    fn runner_answers(&self, root: &Path) -> bool {
        batten::mutate::schema::Cargo::default().runner_answers(root)
    }

    fn build_tests(
        &self,
        work: &Path,
        features: &[String],
        env: &[(String, String)],
    ) -> anyhow::Result<batten::mutate::Ran> {
        batten::mutate::schema::Cargo::default().build_tests(work, features, env)
    }

    fn prebuilt(
        &self,
        work: &Path,
        features: &[String],
        env: &[(String, String)],
    ) -> Option<(String, String)> {
        batten::mutate::schema::Cargo::default().prebuilt(work, features, env)
    }
}

impl batten::mutate::schema::Suite for PromiseSuite {
    fn list(&self, _: &Path, _: &Path, _: Option<&Path>) -> anyhow::Result<String> {
        Ok(batten_fsio::stream::whole_text(
            Path::new(env!("CARGO_MANIFEST_DIR")).join(UNITS_LISTING),
        )?)
    }

    fn compile(
        &self,
        _: &Path,
        _: &[String],
        _: &[(String, String)],
    ) -> anyhow::Result<batten::mutate::Ran> {
        Ok(Self::passed())
    }

    fn binaries(
        &self,
        (_, _, state): (&Path, &Path, &Path),
        _: &std::collections::BTreeSet<&str>,
    ) -> anyhow::Result<(std::path::PathBuf, std::path::PathBuf)> {
        let (binaries, metadata) = (
            state.join("reach-binaries.json"),
            state.join("reach-cargo-metadata.json"),
        );
        std::fs::write(&binaries, "{}")?;
        std::fs::write(&metadata, "{}")?;
        Ok((binaries, metadata))
    }

    fn cases(
        &self,
        _: &Path,
        _: &Path,
        _: (&Path, &Path),
    ) -> Option<std::collections::BTreeSet<batten::mutate::schema::Case>> {
        Some(
            (0..self.units)
                .map(|n| (format!("u{n}"), String::from("units::u")))
                .collect(),
        )
    }

    fn run(
        &self,
        (_, base): (&Path, &Path),
        _: &[String],
        _: &[(String, String)],
        _: Option<batten::capture::Watching<'_>>,
    ) -> anyhow::Result<batten::mutate::Ran> {
        let mut timed = Vec::new();
        for n in 0..self.units {
            let case = (format!("u{n}"), String::from("units::u"));
            batten::mutate::schema::write_case_record(
                &batten_fsio::disk::Disk,
                &batten_facts::unit_store::OnDisk,
                base,
                (&case.0, &case.1),
                &[format!("units/u/{n}.txt")],
                0,
            )?;
            timed.push((case, 0.001));
        }
        batten::mutate::schema::write_reach_report(&batten_fsio::disk::Disk, base, &timed)?;
        Ok(Self::passed())
    }

    fn runner_answers(&self, _: &Path) -> bool {
        true
    }

    fn build_tests(
        &self,
        _: &Path,
        _: &[String],
        _: &[(String, String)],
    ) -> anyhow::Result<batten::mutate::Ran> {
        Ok(Self::passed())
    }

    fn prebuilt(&self, _: &Path, _: &[String], _: &[(String, String)]) -> Option<(String, String)> {
        Some((String::from("{}"), String::from("{}")))
    }
}

impl batten::mutate::schema::LapSuite for PromiseSuite {
    fn build_archive(&self, root: &Path, _: &[String], writing: &Path) -> Result<(), String> {
        let binary = Self::binary(root);
        for (at, text) in [(binary.as_path(), "units::u"), (writing, "")] {
            if let Some(dir) = at.parent() {
                std::fs::create_dir_all(dir).map_err(|why| why.to_string())?;
            }
            std::fs::write(at, text).map_err(|why| why.to_string())?;
        }
        Ok(())
    }

    fn binaries(
        &self,
        _: &Path,
        _: &[String],
    ) -> Result<std::collections::BTreeMap<String, String>, String> {
        Ok([(PROMISE_BINARY.to_owned(), PROMISE_DIGEST.to_owned())].into())
    }

    fn run_journaled(
        &self,
        root: &Path,
        run: &batten::mutate::resume::JournaledRun,
    ) -> anyhow::Result<bool> {
        let program = Self::binary(root).to_string_lossy().into_owned();
        let mut passed = Vec::new();
        for n in 0..self.units {
            let case = (format!("u{n}"), String::from("units::u"));
            if run.skip.contains(&case) {
                continue;
            }
            if run.unwrapped.contains(&case) {
                self.ran(n);
            } else {
                // FROM THE PACKAGE'S OWN DIRECTORY, as nextest starts each
                // case: the case's binary is named from it.
                let code = batten::mutate::resume::run_case(
                    &batten_fsio::disk::Disk,
                    &batten_facts::unit_store::OnDisk,
                    &root.join("units"),
                    run,
                    &program,
                    &["--exact", &case.0, "--nocapture"],
                    &|| {
                        self.ran(n);
                        true
                    },
                )?;
                if code != 0 {
                    return Ok(false);
                }
            }
            passed.push((case, 0.001));
        }
        if let Some(report) = &run.report {
            batten::mutate::schema::write_run_report(&batten_fsio::disk::Disk, report, &passed)?;
        }
        Ok(true)
    }
}

/// The reach seed a passing journaled lap leaves for the next one, run in the
/// foreground: the command `resume::request_seed` spawns detached once the lap
/// releases the land lock.
pub(crate) fn seed_reach(
    suite: batten::mutate::schema::RunSuite,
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
    // IN THIS PROCESS (CLOUD-2904, the testing trophy): both verbs are the
    // library's, under the state home stated on the run.
    let mut home = batten_ambient::host::HostEnv::default();
    for (name, value) in batten::testing::state_pins(wiring.1) {
        home = home.set(name, value.display().to_string());
    }
    let provisioned = crate::common::run_in_entry(
        dir,
        &["provision", "apply"],
        batten::Entry::in_process().with_parse_cache(crate::common::run_under(home)),
    );
    assert_eq!(provisioned.code, 0, "{}", provisioned.err);
    crate::receipt_conformance::wired_in_process_on(
        suite,
        (dir, case),
        wiring,
        &["mutate", "cargo"],
        // AS A LAP'S STAGE STARTS IT (#1276, 10 Dec): the seed inherits the
        // journaled stage's name and the lap's task pid, so what it reports
        // to the lap is read where the stage's own row is.
        &[
            (batten::mutate::resume::SEED_ENV, "1"),
            (batten::mutate::schema::PHASE, "reach"),
            (batten::lap_counts::STEP, "fixture-unit"),
            ("BATTEN_TASK_PID", SEED_TASK_PID),
        ],
    )
}

/// The lap task pid [`seed_reach`] reports under.
pub(crate) const SEED_TASK_PID: &str = "424242";

/// A second runner of `f-b` in `dir`, marked `mark`: it reaches the step lock
/// a held lap's `f-b` holds, and waits there.
#[cfg(target_os = "linux")]
pub(crate) fn second_runner(dir: &Path, (var, mark): (&str, &str)) -> std::process::Child {
    // PROCESS-BOUNDARY: a second runner contending for the first's step lock
    // is a second process, and the contention is this case's subject.
    let mut second = crate::common::spawned_batten();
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
