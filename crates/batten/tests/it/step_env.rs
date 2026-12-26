//! `batten step env` (CLOUD-2904 AU30): the variables a step keys on are read
//! from the environment the run carries, through the public entry, so a case
//! states them on its own run and never on the process.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

/// A variable stated only on the run's environment is the line `step env`
/// prints, and a run stating nothing prints `none`. Fails by: the verb
/// reading the process's environment, where neither run's value is set.
#[test]
fn a_keyed_variable_is_read_from_the_runs_environment() {
    let dir = crate::common::scratch_repo("step-env-run-env");
    let name = "BATTEN_AU30_STEP_ENV_ONLY_ON_THE_RUN";
    let run = |env: batten_ambient::host::HostEnv| {
        let entry = batten::Entry::in_process().with_parse_cache(std::sync::Arc::new(
            batten::loader::config::ParseCache::process()
                .for_one_run()
                .with_host_env(env),
        ));
        crate::common::run_in_entry(&dir, &["step", "env", "--", name], entry)
    };
    let stated = run(batten_ambient::host::HostEnv::default().set(name, "on-the-run"));
    assert_eq!(stated.code, 0, "{}", stated.err);
    assert!(stated.out.contains("on-the-run"), "{}", stated.out);
    let unstated = run(batten_ambient::host::HostEnv::default());
    assert_eq!(unstated.code, 0, "{}", unstated.err);
    assert!(!unstated.out.contains("on-the-run"), "{}", unstated.out);
}

/// THE RUN'S OUTPUT MODE (CLOUD-2904 AU30): a `BATTEN_LOG_LEVEL` stated only on
/// the run's environment is the one the run resolves — an unknown rung is a
/// usage error there, and a run stating none answers its verb. Fails by: the
/// mode resolved from the process's environment, where neither is set.
#[test]
fn the_log_level_is_read_from_the_runs_environment() {
    let dir = crate::common::scratch_repo("log-level-run-env");
    let run = |env: batten_ambient::host::HostEnv| {
        let entry = batten::Entry::in_process().with_parse_cache(std::sync::Arc::new(
            batten::loader::config::ParseCache::process()
                .for_one_run()
                .with_host_env(env),
        ));
        crate::common::run_in_entry(&dir, &["spec"], entry)
    };
    let stated = run(batten_ambient::host::HostEnv::default().set("BATTEN_LOG_LEVEL", "chatty"));
    assert_eq!(stated.code, 1, "{}", stated.err);
    let unstated = run(batten_ambient::host::HostEnv::default().unset("BATTEN_LOG_LEVEL"));
    assert_eq!(unstated.code, 0, "{}", unstated.err);
}

/// A forge runner's `CI`, stated only on the run's environment, switches the
/// step cache off for that run: `step check` answers that the cache is off,
/// and a run stating `CI` and the bypass unset does not. Fails by: whether a
/// run is under CI being read from the process's environment, where `CI` is
/// set for neither run.
#[test]
fn ci_stated_on_the_run_alone_switches_its_step_cache_off() {
    let dir = crate::common::scratch_repo("step-check-run-ci");
    let run = |env: batten_ambient::host::HostEnv| {
        let entry = batten::Entry::in_process().with_parse_cache(std::sync::Arc::new(
            batten::loader::config::ParseCache::process()
                .for_one_run()
                .with_host_env(env.unset(batten::step::BYPASS)),
        ));
        crate::common::run_in_entry(&dir, &["step", "check", "mystep"], entry)
    };
    let under_ci = run(batten_ambient::host::HostEnv::default().set("CI", "true"));
    assert_eq!(under_ci.code, 0, "{}", under_ci.err);
    assert!(
        under_ci.out.contains("the cache is off here"),
        "{}",
        under_ci.out
    );
    let local = run(batten_ambient::host::HostEnv::default().unset("CI"));
    assert_eq!(local.code, 0, "{}", local.err);
    assert!(
        !local.out.contains("the cache is off here"),
        "{}",
        local.out
    );
}

/// The lap supervising a step is the one the run names: a count reported
/// under a task id stated only on the run's environment lands in that task's
/// record, and a run naming no task writes none. Fails by: the supervisor
/// read from the process's environment, which names no such task.
///
/// The record sits in the git directory the process's working directory
/// resolves to (task 58 moves it onto the run's root), so the task id is one
/// no lap takes and the record is cleared before and after.
#[test]
fn a_count_reaches_the_supervisor_the_run_names() {
    use batten::lap_counts::{Field, clear, read, to_supervisor};
    use batten_ambient::host::HostEnv;
    use batten_facts::lap_probe::TASK_PID;
    const TASK: u32 = 4_000_002_904;
    let git_dir = batten::git::store_git_dir(
        &batten_ambient::host::current().unwrap_or_default(),
        std::path::Path::new("."),
    )
    .expect("a checkout");
    clear(&git_dir, TASK);
    let report = |env: HostEnv| {
        let cache = batten::loader::config::ParseCache::off().with_host_env(env);
        to_supervisor(&cache, Some("probe"), Field::Ran, 1);
    };
    report(HostEnv::default().unset(TASK_PID));
    assert!(
        read(&git_dir, TASK).is_none(),
        "a run naming no task wrote one"
    );
    report(HostEnv::default().set(TASK_PID, TASK.to_string()));
    let counts = read(&git_dir, TASK);
    clear(&git_dir, TASK);
    assert_eq!(counts.map(|counts| counts.steps), Some(1));
}
