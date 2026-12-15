//! The scratch parent is collected once per run, and the collection is asserted
//! rather than declared (CLOUD-1879).
//!
//! # What went wrong
//!
//! `common::scratch` wipes its OWN path before writing, always. Nothing wiped the
//! PARENT, so every run left its fixtures behind — **3248 entries and ~300 MB per
//! run** — and the next run paid for them. Measured on this container, same
//! commit, same profile, same binary, idle box, varying only how many stale
//! directories `target/tmp` held at the start:
//!
//! | entries at start | wall | summed | `agentic_record` | `shell_retirement` |
//! | -- | -- | -- | -- | -- |
//! | 0 | 194.5s | 741.0s | 8.7s | 77.7s |
//! | ~1250 | 203.7s | 777.8s | 10.8s | 74.6s |
//! | 3750 | 220.9s | 846.3s | **93.5s** | 74.8s |
//!
//! **+13.5% wall clock, monotonic.** `shell_retirement` is flat across all three,
//! so the effect is specific rather than ambient noise. `agentic_record` swings
//! 10.7x on sibling count alone, uniformly across every case in that file —
//! including `a_tree_with_no_records_at_all_is_silent`, a synthetic empty-tree
//! fixture, at 0.20s → 4.51s. A 22x slowdown on a case with nothing to read is
//! not that case's own work.
//!
//! It also makes A/B measurement impossible: two arms run back to back are not
//! comparable, because the second starts with ~3250 more directories than the
//! first. Two arms of CLOUD-1878's experiment were voided by exactly that.
//!
//! # Why this asserts a RUN and not a CONFIG
//!
//! The obvious gate is "`.config/nextest.toml` declares a setup script". That is
//! the shape this repository has been bitten by: a gate that asserts a
//! declaration exists and is blind to whether it did anything —
//! `Builtins.shellcheck` read zero `.bats` files for its whole life and reported
//! green the entire time (`hk.pkl`).
//!
//! So the collector publishes its own reading through `$NEXTEST_ENV`, nextest's
//! sanctioned channel from a setup script to the tests, and this file asserts the
//! value arrived. A removed script, an unwired script, or one that failed before
//! its last statement all make the variable absent. **The gate fails when the
//! work did not happen, not when the declaration is missing.**

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

/// The scratch parent itself, as the harness resolves it.
fn parent() -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
}

/// THIS RUN'S SCRATCH IS ITS OWN, AND HELD FOR ITS LIFE (CLOUD-2789).
///
/// A case's fixtures live in `<parent>/run-<id>`, and while any case of the run
/// is alive no other process can take `run-<id>.lock` exclusively, which is the
/// one thing a reaper must do before removing it. Linux only: `flock(1)` is the
/// other process asking.
///
/// Fails by: the scratch root no longer per run, or the lock not held by a live
/// case, so another run's reap could take this one's fixtures mid-case.
///
/// THE PARENT AS THE RUN RESOLVES IT, never the baked `CARGO_TARGET_TMPDIR`
/// (CLOUD-2911): a mutation judge hands each run its own fixture root through
/// the runtime override, so under the judge the baked parent named a directory
/// this run never used and the case was red in the control run alone.
#[test]
fn this_runs_scratch_is_its_own_and_held_while_it_runs() {
    let own = crate::common::target_tmp();
    assert_eq!(
        own.file_name().and_then(|name| name.to_str()),
        Some(format!("{}{}", crate::common::PROCESS_PREFIX, std::process::id()).as_str()),
        "{} is not this process's directory",
        own.display()
    );
    let root = own.parent().expect("the run's directory").to_path_buf();
    let parent = crate::common::scratch_parent();
    let name = root
        .file_name()
        .and_then(|name| name.to_str())
        .expect("a named run directory")
        .to_owned();
    assert!(
        name.starts_with("run-") && root.parent() == Some(parent.as_path()),
        "{} is not one run's directory under {}",
        root.display(),
        parent.display()
    );
    if !cfg!(target_os = "linux") {
        return;
    }
    let lock = parent.join(format!("{name}{}", crate::common::RUN_LOCK));
    assert!(
        !free_elsewhere(&lock),
        "{} is free while this run is alive, so another run's reap would take it",
        lock.display()
    );
}

/// CLOUD-1976. A `--target <triple>` run's scratch parent is
/// `target/<triple>/tmp`, and the collector used to take `target/tmp` alone, so
/// the musl lane's parent grew across runs and rode the cache into the next job.
///
/// SINCE CLOUD-2789 THE REAPER IS THE RUN'S OWN, so the triple's parent is
/// collected by the triple run's first case, over the parent it writes into:
/// a run whose lock is free (here, one from before the lock) is taken, and one
/// whose lock a live case holds is left. No glob of `target/*/tmp` is needed to
/// reach it, and none reaches a parent another run owns.
///
/// Fails by: a triple's finished run left behind, or a live one taken.
#[test]
fn a_target_triples_scratch_is_collected_too() {
    let triple = crate::common::scratch("clear-scratch-triple")
        .join("target")
        .join("x86_64-unknown-linux-musl")
        .join("tmp");
    let finished = triple.join("run-finished").join("sentinel");
    let live = triple.join("run-live").join("sentinel");
    for sentinel in [&finished, &live] {
        std::fs::create_dir_all(sentinel.parent().unwrap()).unwrap();
        std::fs::write(sentinel, "").unwrap();
    }
    let holder = cfg!(target_os = "linux")
        .then(|| hold_shared(&triple.join(format!("run-live{}", crate::common::RUN_LOCK))));
    crate::common::reap_finished(&triple, "run-mine");
    assert!(
        !finished.exists(),
        "a triple's finished run was left behind"
    );
    if let Some(mut holder) = holder {
        assert!(live.exists(), "a triple's live run was taken");
        drop(holder.stdin.take());
        let _ = holder.wait();
    }
}

/// A RUN'S SCRATCH OUTLIVES ANOTHER RUN'S REAP FOR AS LONG AS ITS CASES DO, AND
/// NOT ONE MOMENT LONGER (CLOUD-2789).
///
/// A second process holds `run-other.lock` shared, as a live case of that run
/// does, and a reap from `run-mine` must leave `run-other` whole; once the
/// holder exits, the next reap takes the directory and its lock file. The
/// holder is waited on by its own line and ended by closing its stdin, never by
/// a clock. Linux only: `flock(1)` is the other process.
///
/// Fails by: the reap removing an entry whose lock it did not take (the first
/// assertion), or never removing a finished run's (the second).
#[test]
fn a_live_runs_scratch_survives_another_runs_reap() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let parent = crate::common::scratch("reap-live-run");
    let sentinel = parent.join("run-other").join("sentinel");
    std::fs::create_dir_all(sentinel.parent().unwrap()).unwrap();
    std::fs::write(&sentinel, "").unwrap();
    let lock = parent.join(format!("run-other{}", crate::common::RUN_LOCK));
    let mut holder = hold_shared(&lock);

    crate::common::reap_finished(&parent, "run-mine");
    let alive = sentinel.exists();

    drop(holder.stdin.take());
    let _ = holder.wait();
    crate::common::reap_finished(&parent, "run-mine");

    assert!(alive, "a live run's scratch was reaped under it");
    assert!(
        !sentinel.exists() && !lock.exists(),
        "a finished run's scratch and lock were left behind"
    );
}

/// An entry with no lock beside it predates the lock or is a stray, and is
/// reaped; the reaping run's own directory never is.
///
/// Fails by: a lockless entry kept forever, which is the CLOUD-1879 growth, or
/// a run reaping itself.
#[test]
fn a_lockless_entry_is_reaped_and_the_reapers_own_run_is_not() {
    let parent = crate::common::scratch("reap-lockless");
    let stray = parent.join("from-before-the-lock").join("sentinel");
    let own = parent.join("run-mine").join("sentinel");
    for path in [&stray, &own] {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "").unwrap();
    }
    crate::common::reap_finished(&parent, "run-mine");
    assert!(!stray.exists(), "a lockless entry was left behind");
    assert!(own.exists(), "the reaping run took its own scratch");
}

/// A live run's case, as another process: `flock(1)` holding `lock` shared
/// until its stdin closes. Returned once it echoes the handshake back, which `cat`
/// can only do after `flock` took the lock, so a case
/// waits on that line rather than on a clock.
#[expect(
    clippy::disallowed_types,
    reason = "stays, and test-only: the live run is a real process holding a real advisory lock"
)]
fn hold_shared(lock: &std::path::Path) -> std::process::Child {
    let mut holder = std::process::Command::new("flock")
        .arg("-s")
        .arg(lock)
        .arg("cat")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("start the live run's holder");
    std::io::Write::write_all(holder.stdin.as_mut().expect("piped"), b"held\n")
        .expect("send the handshake");
    let mut line = String::new();
    std::io::BufRead::read_line(
        &mut std::io::BufReader::new(holder.stdout.take().expect("piped")),
        &mut line,
    )
    .expect("read the holder's line");
    assert_eq!(line.trim(), "held", "the holder took its lock");
    holder
}

/// Whether another process can take `lock` exclusively right now.
#[expect(
    clippy::disallowed_types,
    reason = "stays, and test-only: the question is whether ANOTHER process can take the lock, so another process asks"
)]
fn free_elsewhere(lock: &std::path::Path) -> bool {
    std::process::Command::new("flock")
        .args(["-x", "-n"])
        .arg(lock)
        .arg("true")
        .status()
        .expect("run flock")
        .success()
}

/// Every nextest run reports every failure, whichever caller forgot the flag.
///
/// The windows, macos and musl legs call `cargo nextest run --workspace` bare,
/// and nextest's default fail-fast stopped the macos leg at 2 failures with
/// 1,814 cases never run — one defect surfaced per CI round. The setting lives
/// in the default profile so it binds every invocation at once.
///
/// MUTANT: deleting `fail-fast = false` from `[profile.default]` reds this case.
#[test]
fn the_default_profile_never_fails_fast() {
    let text = std::fs::read_to_string(crate::common::at_root(".config/nextest.toml"))
        .expect("nextest.toml");
    let config: toml::Table = text.parse().expect("nextest.toml parses");
    assert_eq!(
        config["profile"]["default"].get("fail-fast"),
        Some(&toml::Value::Boolean(false)),
        "`[profile.default] fail-fast = false` is what makes a CI leg report every failure"
    );
}

/// NO PROFILE RETRIES A FAILURE (CLOUD-2789).
///
/// A retry passes a case whose result depends on load, timing or another run's
/// files on its second draw, so the flake is never seen and the gate built on
/// the suite decides by luck. `default` must say `retries = 0` itself, since
/// nextest's own default could change under it, and every other profile must
/// say 0 or inherit `default`'s. The tasks and CI must not raise it either.
///
/// Fails by: a profile, `NEXTEST_RETRIES` or a `--retries` flag naming any
/// retry count above 0.
#[test]
fn no_profile_retries_a_failure() {
    let text = std::fs::read_to_string(crate::common::at_root(".config/nextest.toml"))
        .expect("nextest.toml");
    let config: toml::Table = text.parse().expect("nextest.toml parses");
    let profiles = config["profile"].as_table().expect("a profile table");
    assert_eq!(
        profiles["default"].get("retries"),
        Some(&toml::Value::Integer(0)),
        "`[profile.default] retries = 0` is stated, not left to nextest's default"
    );
    for (name, profile) in profiles {
        let retries = profile.get("retries");
        assert!(
            retries.is_none() || retries == Some(&toml::Value::Integer(0)),
            "[profile.{name}] retries = {retries:?}"
        );
    }
    for file in ["mise.toml", ".github/workflows/ci.yml"] {
        let text = std::fs::read_to_string(crate::common::at_root(file)).expect(file);
        assert!(
            !text.contains("NEXTEST_RETRIES") && !text.contains("--retries"),
            "{file} raises nextest's retry count"
        );
    }
}

#[test]
fn the_parent_survives_its_own_collection() {
    // The collector removes the parent and recreates it. Recreating is not
    // optional: `common::scratch` joins onto this directory, so a collector that
    // deleted without recreating would take every fixture in the run with it —
    // and would do so only on the first run after a clean checkout, which is the
    // worst possible time to discover it.
    let parent = parent();
    assert!(
        parent.is_dir(),
        "the scratch parent {} must exist after collection — `common::scratch` joins onto it",
        parent.display()
    );
}

/// EVERY FIXTURE UNDER `target/` IS IN ITS RUN'S OWN SCRATCH (CLOUD-2789).
///
/// A run's scratch is safe from every other run only because it lives in
/// `run-<id>` under a lock its live cases hold (`common::target_tmp`). A case
/// that joined onto `CARGO_TARGET_TMPDIR` itself would write beside every run,
/// where no lock guards it and a reaper takes it as a stray mid-case: the
/// flake this design removed, regrown one call site at a time. So the variable
/// is read in exactly two places: the door, and the case asserting the parent.
///
/// Fails by: any other source naming the variable as a string literal, the
/// spelling `env!`, `var` and `var_os` all need.
#[test]
fn only_the_door_reads_the_target_tmpdir() {
    let allowed = ["tests/it/common/mod.rs", "tests/it/scratch_hygiene.rs"];
    let readers: Vec<String> = crate::common::rust_sources()
        .into_iter()
        .filter(|path| !allowed.iter().any(|door| path.ends_with(door)))
        .filter(|path| {
            std::fs::read_to_string(path).is_ok_and(|text| reads_the_target_tmpdir(&text))
        })
        .map(|path| path.display().to_string())
        .collect();
    assert!(
        readers.is_empty(),
        "these read CARGO_TARGET_TMPDIR around `common::target_tmp`, so their \
         fixtures sit outside any run's lock: {readers:?}"
    );
}

/// Whether `source` reads cargo's target tmpdir variable: names it quoted.
fn reads_the_target_tmpdir(source: &str) -> bool {
    source.contains(concat!("\"CARGO_TARGET_", "TMPDIR\""))
}

/// The reader the gate above stands on: a quoted read is caught in each
/// spelling, and prose naming the variable in backticks is not.
///
/// Fails by: the reader matching nothing (every gate above passes vacuously)
/// or matching prose (every doc mention becomes a finding).
#[test]
fn the_tmpdir_reader_tells_a_read_from_a_mention() {
    for read in [
        concat!("env!(\"CARGO_TARGET_", "TMPDIR\")"),
        concat!("std::env::var(\"CARGO_TARGET_", "TMPDIR\")"),
        concat!(
            "batten_base::lap_env::host::var(\"CARGO_TARGET_",
            "TMPDIR\").map(std::ffi::OsString::from)"
        ),
    ] {
        assert!(reads_the_target_tmpdir(read), "{read}");
    }
    assert!(!reads_the_target_tmpdir(
        "/// cargo's `CARGO_TARGET_TMPDIR` is integration-only"
    ));
}

/// THE SUITE'S TMPDIR IS THIS RUN'S, AND HELD (CLOUD-2334): children get
/// `TMPDIR` = `common::outside_tmp()`, reaped by the same lock scheme as the
/// scratch root, so no setup script is needed to collect it.
///
/// Fails by: the root moving out from under the lock, or the lock not held.
#[test]
fn the_suite_tmpdir_is_this_runs_and_held() {
    let root = crate::common::outside_tmp();
    let parent = root.parent().expect("a parent");
    assert_eq!(
        parent.file_name().and_then(|n| n.to_str()),
        Some(crate::common::SUITE_TMP)
    );
    let lock = parent.join(format!(
        "{}.lock",
        root.file_name().and_then(|n| n.to_str()).expect("a name")
    ));
    assert!(lock.is_file(), "the run's lock exists");
    assert!(!free_elsewhere(&lock), "the run holds its lock");
}

/// No setup script: collection is the lock scheme's, and a script is shell.
#[test]
fn nextest_declares_no_setup_script() {
    let config = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.config/nextest.toml"),
    )
    .expect("read nextest config");
    assert!(
        !config.contains("[scripts.setup"),
        "a setup script is declared"
    );
}

/// A CHILD'S `TMPDIR` IS THIS RUN'S ROOT (CLOUD-2334): the setup script used to
/// publish it to every case process; now `common::batten_as` sets it on each
/// child's own environment, so the engine a case spawns writes its temp files
/// under the run's held root and nowhere the reap does not reach.
///
/// Fails by: `batten_as` no longer setting `TMPDIR`, or setting it to a path
/// other than `common::outside_tmp()`.
#[test]
fn a_childs_tmpdir_is_this_runs_root() {
    let out = crate::common::batten()
        .args(["step", "env", "--", "TMPDIR"])
        .current_dir(crate::common::outside_tmp())
        .output()
        .expect("run the child");
    let printed = String::from_utf8_lossy(&out.stdout);
    assert!(
        printed.contains(&*crate::common::outside_tmp().to_string_lossy()),
        "the child's TMPDIR is the run's root: {printed:?}, stderr {:?}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The variable naming the lock [`a_reaped_wait_holds`]'s child waits on.
const REAPED_LOCK: &str = "BATTEN_REAPED_LOCK";

/// A WAIT WHOSE LOCK IS REAPED UNDER ITS HELPER REOPENS AND HOLDS (CLOUD-2334).
///
/// A case waits on a run lock through a helper that opens the lock's path
/// itself. A sibling run's reaper that took the lock first, removed the run and
/// unlinked the file left the helper nothing to open: it exited 2 and
/// `held_run` panicked, one lap in N (`test:skill-contract`, 4d23097fa). This
/// case holds the helper at stop point `W1`, after it was spawned and before
/// it opens the path, unlinks the lock and releases it there, then lets the
/// helper go.
///
/// Fails by: `hold_linked` treating the helper's failure as final, so the
/// child panics instead of reopening and holding the fresh lock.
#[test]
#[expect(
    clippy::disallowed_types,
    reason = "stays, test-only: the waiter must be another process, whose helper inherits the stop point from its environment, and a FIFO is made by `mkfifo`, which no door in `common` makes"
)]
fn a_wait_whose_lock_is_reaped_under_its_helper_reopens_and_holds() {
    use batten_facts::lock_wait::{Mode, try_acquire};
    use batten_facts::stop::{GO, REPORT, STOP};
    use std::io::Write as _;
    // A FIFO and an unlink under a live holder are unix's: off it the case
    // abstains, and its body still compiles there (`cfg!`, CLOUD-1148).
    if !cfg!(unix) {
        return;
    }
    let dir = crate::common::outside_tmp().join("reaped-wait");
    std::fs::remove_dir_all(&dir).unwrap_or_default();
    std::fs::create_dir_all(&dir).expect("the case's directory");
    let lock = dir.join("run.lock");
    let (report, go) = (dir.join("report"), dir.join("go"));
    for fifo in [&report, &go] {
        let made = std::process::Command::new("mkfifo")
            .arg(fifo)
            .status()
            .expect("mkfifo runs");
        assert!(made.success(), "mkfifo {}", fifo.display());
    }
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock)
        .expect("open the lock");
    let reaper = try_acquire(file, Mode::Exclusive)
        .expect("take the lock")
        .expect("no one else holds it");
    let mut child = std::process::Command::new(std::env::current_exe().expect("this binary"))
        .args([
            "scratch_hygiene::a_reaped_wait_holds",
            "--exact",
            "--ignored",
            "--quiet",
            "--test-threads=1",
        ])
        .env(REAPED_LOCK, &lock)
        .env(STOP, "W1")
        .env(REPORT, &report)
        .env(GO, &go)
        .spawn()
        .expect("start the waiter");
    let held_at = std::fs::read_to_string(&report).expect("the helper reports at W1");
    assert!(!held_at.trim().is_empty(), "the helper named its pid");
    std::fs::remove_file(&lock).expect("the reaper unlinks the lock");
    drop(reaper);
    std::fs::OpenOptions::new()
        .write(true)
        .open(&go)
        .and_then(|mut fifo| fifo.write_all(b"g"))
        .expect("release the helper");
    let status = child.wait().expect("the waiter ends");
    assert!(status.success(), "the waiter reopened and held the lock");
}

/// The waiting half of [`a_wait_whose_lock_is_reaped_under_its_helper_reopens_and_holds`],
/// run as its own process.
#[test]
#[ignore = "run by a_wait_whose_lock_is_reaped_under_its_helper_reopens_and_holds"]
fn a_reaped_wait_holds() {
    // Spawned only by its unix caller; off unix it is never run (`cfg!`).
    if !cfg!(unix) {
        return;
    }
    let lock = std::path::PathBuf::from(
        batten_base::lap_env::host::var(REAPED_LOCK)
            .map(std::ffi::OsString::from)
            .expect("the lock"),
    );
    let _installs = crate::common::outside_tmp();
    let held = crate::common::hold_linked(&lock, batten_facts::lock_wait::Mode::Shared, true)
        .expect("the wait ends")
        .expect("a waiting hold answers once it holds");
    drop(held);
}

/// THIS PROCESS NEVER RESOLVES THE USER'S REAL DATA HOME (CLOUD-3043): a
/// library call in a test process resolved the default
/// `<home>/.local/share/batten` and left a `<fixture>-<pid>-<hash>` state dir
/// there per run, 962 of them, and any walk of that directory paid for all of
/// them. Under nextest, with no data home named in the environment, the data
/// directory is the run's `<temp>/batten-suite/run-<id>/data-home`.
///
/// Fails by: `contained_data_dir` answering nothing under nextest, so the
/// process falls back to the user's home.
#[test]
fn this_process_never_resolves_the_real_data_home() {
    // NO SILENT EXIT (`silent_skip`): a data home the environment names
    // explicitly is the one it chose, and any other must be the run's own.
    assert!(
        batten_base::lap_env::host::var("NEXTEST_RUN_ID").is_some(),
        "the suite runs under nextest, which gives each test process its own data home"
    );
    let resolved = batten::state::data_dir().expect("a data directory");
    let suite = std::env::temp_dir().join(crate::common::SUITE_TMP);
    let named = crate::common::named_data_homes();
    assert!(
        resolved.starts_with(&suite) || named.iter().any(|home| resolved.starts_with(home)),
        "the data home is the run's or the one named, never the user's: {}",
        resolved.display()
    );
}

/// Fails by: a test process's fixtures kept until the NEXT run starts, which
/// held 9.1 G in one lap (CLOUD-3018); or a live process's directory reaped.
#[test]
fn an_exited_processs_scratch_is_reaped_and_a_live_ones_is_not() {
    let run = crate::common::target_tmp().join("reap-exited");
    let prefix = crate::common::PROCESS_PREFIX;
    // A pid no process holds: above the kernel's pid ceiling.
    let gone = run.join(format!("{prefix}4194305"));
    let live = run.join(format!("{prefix}{}", std::process::id()));
    let other = run.join("not-a-process");
    let failed = run.join(format!("{prefix}4194306"));
    for dir in [&gone, &live, &other, &failed] {
        std::fs::create_dir_all(dir).expect("a scratch entry");
    }
    std::fs::write(failed.join(crate::common::FAILED_MARK), "").expect("the failure mark");
    crate::common::reap_exited(&run);
    assert!(
        failed.exists(),
        "an exited process whose case failed keeps its scratch"
    );
    assert!(!gone.exists(), "an exited process's scratch is reaped");
    assert!(live.exists(), "a live process's scratch is kept");
    assert!(
        other.exists(),
        "an entry that names no process is left alone"
    );
}

/// **A CASE CLEANS ITS OWN SCRATCH AND NOTHING ELSE** (CLOUD-2904): the
/// teardown its test thread's end runs removes that process's directory and
/// leaves every sibling's, live or exited, and a failed case keeps its own.
/// Sweeping finished runs is claimed once per run, never by every case.
///
/// Fails by: each case sweeping its siblings or other runs on its own clock,
/// which was most of a one-provision case's 282 deletes; or a case's own
/// fixtures outliving it when it passed.
#[test]
fn a_cases_teardown_touches_only_its_own_scratch() {
    let run = crate::common::target_tmp().join("teardown-own");
    let prefix = crate::common::PROCESS_PREFIX;
    let own = run.join(format!("{prefix}4194307"));
    let sibling = run.join(format!("{prefix}4194308"));
    let failed = run.join(format!("{prefix}4194309"));
    for dir in [&own, &sibling, &failed] {
        std::fs::create_dir_all(dir.join("fixture")).expect("a scratch entry");
    }
    std::fs::write(failed.join(crate::common::FAILED_MARK), "").expect("the failure mark");
    crate::common::OwnScratch::teardown(&own);
    crate::common::OwnScratch::teardown(&failed);
    assert!(!own.exists(), "a passed case's own scratch goes");
    assert!(
        sibling.exists(),
        "a sibling's scratch is not this case's to take"
    );
    assert!(failed.exists(), "a failed case keeps its scratch");
    // RETIRED BY ONE RENAME, COLLECTED OFF THE CASE'S CLOCK: the passed case's
    // directory is trash beside it, fixture and all, until `reap_trash` runs.
    let trash = |run: &std::path::Path| -> Vec<std::path::PathBuf> {
        std::fs::read_dir(run).map_or_default(|listing| {
            listing
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| {
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.starts_with(crate::common::TRASH_PREFIX))
                })
                .collect()
        })
    };
    let retired = trash(&run);
    assert_eq!(retired.len(), 1, "one retired directory: {retired:?}");
    assert!(retired[0].join("fixture").exists(), "it holds the fixtures");
    crate::common::reap_trash(&run);
    assert!(trash(&run).is_empty(), "the reap collects the trash");
    assert!(sibling.exists() && failed.exists(), "and nothing else");
    let parent = crate::common::target_tmp().join("sweep-claim");
    std::fs::create_dir_all(&parent).expect("a scratch parent");
    // AN ENDED RUN BESIDE IT, its lock free: what the sweep must remove.
    let ended = parent.join("run-ended");
    std::fs::create_dir_all(ended.join("state")).expect("an ended run");
    std::fs::write(parent.join("run-ended.lock"), "").expect("its lock");
    assert!(
        !crate::common::run_swept(&parent, "run-x"),
        "a run no sweep has finished for sweeps"
    );
    crate::common::reap_and_mark(&parent, "run-x");
    assert!(!ended.exists(), "the sweep removed the ended run");
    assert!(
        crate::common::run_swept(&parent, "run-x"),
        "once a sweep finished, every later process skips it"
    );
}

/// A HELPER THREAD'S END TAKES NO LIVE CASE'S SCRATCH (f25a56b8d): a fixture's
/// server or worker thread that asks for scratch before the case does, then
/// exits, leaves the directory the case still runs in. Fails by: the guard
/// armed on whichever thread asked first, which removed `x6b`'s and `x1`'s tls
/// dir and git `current_dir` mid-case.
#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "conversion owed (CLOUD-3135): a test thread standing in for a seam (a fake server, a blocking read, a parallel fixture); see the seam table in `rules/rust.md`"
)]
fn a_helper_threads_end_leaves_the_live_cases_scratch() {
    let made = std::thread::spawn(|| crate::common::scratch("helper-asked-first"))
        .join()
        .expect("the helper ran");
    assert!(
        made.exists(),
        "the helper's exit removed the live case's scratch: {}",
        made.display()
    );
}

/// Only a case's own thread holds the teardown: libtest names it after the
/// case, and a spawned helper is unnamed.
#[test]
fn only_a_named_case_thread_holds_the_teardown() {
    assert!(crate::common::is_case_thread(Some("module::a_case")));
    assert!(!crate::common::is_case_thread(None), "a spawned helper");
    assert!(!crate::common::is_case_thread(Some("main")));
}
