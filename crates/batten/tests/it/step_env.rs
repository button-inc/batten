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
