---
batten:
  governs:
    types: [rust]
    paths: ["crates/**/tests/**"]
---

# Rust cases: the shape every test takes

- Keep `main` thin: logic in the library (`lib.rs` + modules) so it is
  testable. The binary only parses args, calls `run`, and maps the result to an
  exit status.
- Library code obeys the workspace lints: no `unwrap`/`expect`/`panic` on
  reachable paths, no stray `print*!` (the binary boundary is the one place to
  write stderr), `unsafe` forbidden.
- **Every behavioural change ships with a test shown able to fail.** Where the
  environment cannot produce the failing condition — this sandbox runs as root,
  so permission bits never bite — extract the decision and test it directly
  (`markers::scannable`). A test that still depends on such a condition asserts
  its own premise first (`every_permission_drop_asserts_its_own_premise`).
- **A platform split inside a case is `cfg!`, never `#[cfg]` over it**
  (`cfg-gated-test`). An attribute deletes the case on every other target, so
  `cross-check` type-checks only the local arm. The gate is a ratchet over the
  diff: a case whose SUBJECT does not exist off the platform declares the
  `override` route, because a `cfg!` arm would not type-check there.
- **Time is an input to a case, never what it asserts** (`wall_clock.rs`). A
  bound the case imposes and a poll's deadline are inputs; a ceiling or floor
  on elapsed time asserts the scheduler, so assert the outcome it stands in for:
  the kill line, the recorded escalation, the timeout the code names.
- **A missing tool is a failure, and a missing subject is a `cfg!` arm**
  (`silent_skip.rs`): no case returns before it asserts unless an `if cfg!(…)`
  holds the `return`. A pinned tool is `common::require_tool`. A deliberate
  skip is `#[ignore]`, and `test skip refused` counts every form.
- **Flakes are fixed, never retried.** `suite retry refused`
  (`policy/nextest-slow.rego`) refuses `retries`. An override that schedules one
  case apart (`threads-required`, `test-group`) owes a tracker row directly
  above it, as a slow-timeout override does.
- Branch on the named `ExitCode` variants in `crates/batten-base/src/exit.rs`,
  never integer literals. `2` is the policy verdict everywhere; `1`/`3` are the
  only codes a Batten failure produces, so no failure path blocks a call.
- **Mutation of Rust is cargo-mutants, and only cargo-mutants.** A Rust
  change's cases are proven by `batten mutate cargo` over its diff
  (`BATTEN_LAP_BASE=<base>`): it generates the mutants, and a survivor is a
  missing case or a dead line. A defect planted by hand proves one guess and
  stands in for nothing. No `#MUTANT`
  row mutates a Rust source; `mutation_markers.rs` refuses a hand-rolled Rust
  marker at build time. Rows are the non-Rust fallback (rego, YAML, TOML). Read
  <https://mutants.rs/> before changing how it runs.
