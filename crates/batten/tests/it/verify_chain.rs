//! `verify` as a sequence of argv steps, and the engine decisions that let it stop
//! being a shell mapper (CLOUD-843, CLOUD-1990).
//!
//! # What moved, and where each property is held now
//!
//! `verify` and `verify:gated` were hand-guarded bash: a task body does not run
//! under `set -e`, so every step was `if ! …; then exit 1; fi`, and `verify` was a
//! MAPPER — every failure left as `1` except `linear-check`'s behind-verdict, which
//! left as `2`, because `land` read a `2` from the gate as "main moved, lap". Two
//! suites pinned that shell: `tests/verify.bats` (the exit-code contract) and
//! `tests/task-fail-closed.bats` (the guard shape). Both bodies are `run` arrays
//! now, and each property went to the one place that can hold it without a shell:
//!
//! * **fail-closed** is mise's own run-array semantics — the first failing step
//!   stops the task with its own code, so the receipt, the last step, is never
//!   written after a refusal. Asserted here as ORDER over the committed arrays.
//! * **"main moved" is read, not numbered.** `land::confirmed` keeps a gate's `2`
//!   as "lap" only when the lap's own reading of the base agrees; any other `2` is
//!   a refusal of the tree and stops, which is CLOUD-407 held in the one reader
//!   that acted on the code. Pinned in `land.rs`'s unit tier and, over the binary,
//!   in `land_verify_advice.rs`.
//! * **the claim disjunction** is `receipt status <check> --or <check>…`, each kind
//!   judged by `receipt::branch_validity` — CLOUD-516's staleness rule for all
//!   three. Pinned below over the compiled binary.
//!
//! # RETIREMENT LEDGER, PER PATH
//!
// ported: tests/verify.bats subject:mise.toml crates/batten/tests/it/verify_chain.rs
// ported: tests/task-fail-closed.bats subject:mise.toml crates/batten/tests/it/verify_chain.rs
//
// `tests/verify.bats`, case by case.
//
// carried: "the mapper body was found at all — this suite is not passing vacuously" mise.toml
// carried: "verify declares no depends, which is the escape route CLOUD-407 closed" mise.toml
// carried: "verify:gated carries the depends verify gave up" mise.toml
// changed: "the mapper mints exactly one exit 2, and it is the behind-verdict arm" crates/batten/src/land.rs kind:mechanism no body mints a code any more — every step's code leaves `verify` unchanged, so a `2` is `linear-check`'s behind-verdict OR any refusal that happens to be a policy verdict. The property the count protected — a refused tree never laps — is `land::confirmed`'s: a `2` becomes "main moved" only when the lap's own read of the base agrees. It survives as `land::tests::an_unconfirmed_move_is_a_refusal_of_the_tree` and `land_verify_advice.rs`'s `a_gate_exiting_2_over_an_unmoved_base_is_a_refusal_of_the_tree`
// changed: "verify:gated mints no exit 2 at all — a content failure is a stop" crates/batten/src/land.rs kind:mechanism a gate that refuses leaves `verify:gated` with its own code, a `2` included, and it is still a STOP: the lap confirms a `2` against the base before lapping on it. Same survivors as the arm above
// changed: "a clean run exits 0 and reaches the gate set" mise.toml the exit is mise's run-array semantics rather than a body's, so what this tier can pin is that the gate set is the LAST step and every step before it is a question that stops the task when refused — `the_steps_run_in_the_retired_order`
// changed: "linear-check's behind-verdict is the one thing that exits 2" mise.toml its `2` still leaves `verify` unchanged and still stops BEFORE the gate set is spent — the order is pinned by `the_steps_run_in_the_retired_order` — and whether that `2` laps is `land::confirmed`'s reading of the base rather than the code's
// carried: "linear-check's environment refusal is a stop, not a lap" mise.toml
// changed: "A POLICY VERDICT REACHING verify IS A STOP: gated's 2 leaves as 1" crates/batten/src/land.rs kind:mechanism it leaves as `2` now, and it is still a stop: `land::confirmed` reads a `2` the base did not move under as a refusal of the tree, which is exactly CLOUD-407's property held by the reader rather than by a re-numbering. The `this is not a rebase` prose went with the mapper; `land`'s own refusal advice is what an operator reads
// changed: "a code outside the table is flattened too, not passed through" crates/batten/src/land.rs kind:mechanism codes pass through; `land::verify` already reads `3`, `126` and `127` as a gate that did not judge and every other non-zero as a refusal of the tree, so a `101` from clippy stops the lap exactly as the flattened `1` did
// changed: "the two conditions are told apart by the code, never by parsing prose" crates/batten/src/land.rs kind:mechanism they are told apart by the lap's own read of the base, which is stronger than either — still never by prose
// carried: "a branch with no claim receipt cannot pass verify" crates/batten/src/receipt.rs kind:mechanism crates/batten/tests/it/verify_chain.rs
// changed: "the refusal names the remedy rather than only the rule" crates/batten/src/receipt.rs kind:mechanism `verify` prints no prose of its own now; the refusal is `receipt status`'s pointer lines, one per kind with its verdict word, and the remedy — `claim-check`, `batten claim bot`, `batten claim carry` — is the `claim-needs-receipt` row's in `batten.toml`, the one authority on it (CLOUD-1050: a remedy restated at a call site drifts)
// carried: "A BOT RECEIPT SATISFIES IT TOO, and it is a SECOND kind rather than a wider one" crates/batten/src/receipt.rs kind:mechanism crates/batten/tests/it/verify_chain.rs
// carried: "neither receipt is still a refusal — the pair is an OR, not an escape hatch" crates/batten/src/receipt.rs kind:mechanism crates/batten/tests/it/verify_chain.rs
// carried: "A STALE RECEIPT IS REFUSED — the row a presence test could not hold" crates/batten/src/receipt.rs kind:mechanism
// carried: "the refusal tells a re-claim apart from a first claim" crates/batten/src/receipt.rs kind:mechanism crates/batten/tests/it/verify_chain.rs
// carried: "a valid receipt that is merely present is not enough — the verdict decides" crates/batten/src/receipt.rs kind:mechanism
// carried: "a bot receipt is judged by the same predicate, not merely counted" crates/batten/src/receipt.rs kind:mechanism
// changed: "a detached HEAD is exempt, because a rebase detaches" crates/batten/src/receipt.rs kind:mechanism STRICTER: a detached HEAD is `receipt status`'s could-not-look now, so `verify` stops there instead of skipping the claim. The carve-out's stated reason was `land.sh` rebasing detached, and that program retired: `land`'s replay leaves the branch checked out, so no lap verifies detached
// carried: "RECLAIM RUNS, and runs before the claim receipt is even looked at" mise.toml
// changed: "a volume that cannot be recovered is a STOP, not a lap" crates/batten/src/land.rs kind:mechanism `target prune`'s own below-floor verdict (`2`) leaves `verify` unchanged and the lap confirms it against the base before lapping, so a full volume still stops; the "not enough disk" wording is the verb's own refusal rather than a caller's restatement of it
// carried: "the reclaim precedes the claim receipt in the mapper" mise.toml
// carried: "the receipt check precedes every other question in the mapper" mise.toml
//
// `tests/task-fail-closed.bats`, case by case.
//
// carried: "both verify bodies were found at all — this suite is not passing vacuously" mise.toml
// changed: "every command verify's verdict depends on is guarded, since the body has no set -e" mise.toml there is no body to leave a line unguarded in: a `run` array stops at its first failing step by mise's own semantics, and `every_step_is_argv` is what keeps a shell body from growing back
// changed: "a captured exit code is checked and exited on, never merely recorded" mise.toml nothing is captured — no step's code is read by anything but mise, which exits with it
// carried: "verify writes its receipt only after the guarded steps, never before" mise.toml
// carried: "the tree-clean precondition guards the receipt from both ends of the run" mise.toml
// changed: "each guard exits non-zero rather than merely warning" mise.toml a step that fails stops the sequence with its own non-zero code, so a guard that could print and carry on no longer has a spelling
// carried: "a failing step leaves no receipt — the guard's whole purpose" mise.toml

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::path::Path;

use common::{Fixture, batten, git_in, scratch};

/// One task's table from the committed manifest, parsed.
///
/// Through `common::task_block`, so under `mutate sweep` this is the STAGED
/// manifest and a declared mutation is what the case reads.
fn task(name: &str) -> toml::Value {
    let block = common::task_block(name).unwrap_or_else(|| panic!("{name} is a declared task"));
    let parsed: toml::Value = toml::from_str(&block).expect("a task block is a TOML table");
    parsed
        .get("tasks")
        .and_then(toml::Value::as_table)
        .and_then(|tasks| tasks.values().next())
        .cloned()
        .unwrap_or_else(|| panic!("{name} carries a table"))
}

/// A task's `run` as its steps: an array's entries, or a string as one step.
fn steps(name: &str) -> Vec<String> {
    match task(name).get("run") {
        Some(toml::Value::Array(entries)) => entries
            .iter()
            .map(|entry| entry.as_str().expect("every step is a string").to_owned())
            .collect(),
        Some(toml::Value::String(one)) => vec![one.clone()],
        other => panic!("{name} declares a run: {other:?}"),
    }
}

/// The committed `[land]` table, parsed from its own block only: the whole
/// config is over the trophy budget.
fn land() -> toml::Value {
    let text = common::committed_config_text();
    let mut first = true;
    let block: String = text
        .lines()
        .skip_while(|line| *line != "[land]")
        .take_while(|line| std::mem::take(&mut first) || !line.starts_with('['))
        .map(|line| format!("{line}\n"))
        .collect();
    let parsed: toml::Value = toml::from_str(&block).expect("the `[land]` block parses");
    parsed.get("land").cloned().expect("a `[land]` table")
}

/// `[land] groups`, as written.
fn land_groups() -> Vec<String> {
    land()
        .get("groups")
        .and_then(toml::Value::as_array)
        .expect("`[land] groups`")
        .iter()
        .filter_map(toml::Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// The ids of the step rows in `group`, in declaration order.
fn group_ids(group: &str) -> Vec<String> {
    step_rows()
        .iter()
        .filter(|row| row.get("group").and_then(toml::Value::as_str) == Some(group))
        .filter_map(|row| {
            row.get("id")
                .and_then(toml::Value::as_str)
                .map(str::to_owned)
        })
        .collect()
}

/// One row by id.
fn row(id: &str) -> toml::Value {
    step_rows()
        .into_iter()
        .find(|row| row.get("id").and_then(toml::Value::as_str) == Some(id))
        .unwrap_or_else(|| panic!("a `{id}` row"))
}

/// A row's `depends_on`, as ids.
fn depends_on(row: &toml::Value) -> Vec<String> {
    row.get("depends_on")
        .and_then(toml::Value::as_array)
        .map_or_default(|deps| {
            deps.iter()
                .filter_map(toml::Value::as_str)
                .map(str::to_owned)
                .collect()
        })
}

/// THE LAP IS THE DECLARED GROUPS, THEN ITS RECEIPT (CLOUD-2904, CLOUD-3129): the
/// engine runs `[land] groups` in order, every group whatever an earlier one
/// decided, and only the receipt, which attests every group, follows them. No
/// task runner stands between the lap and its steps. Fails by: a `[land] verify`
/// argv coming back, the receipt renamed or dropped, the entry or exit group
/// moved, or the engine's command putting the receipt anywhere but last.
#[test]
fn the_lap_runs_the_declared_groups_then_its_receipt() {
    let land = land();
    assert!(
        land.get("verify").is_none(),
        "the lap names no verify argv: {land}"
    );
    assert_eq!(
        land.get("receipt").and_then(toml::Value::as_str),
        Some("verify")
    );
    let groups = land_groups();
    assert_eq!(groups.first().map(String::as_str), Some("verify-entry=1"));
    assert_eq!(groups.last().map(String::as_str), Some("verify-exit"));
    let command = batten::land_groups_command(&groups, Some("verify"));
    assert_eq!(
        command[command.len() - 3..],
        ["receipt", "record", "verify"],
        "{command:?}"
    );
}

/// The position of the one step that `contains` the needle.
fn step_at(all: &[String], needle: &str) -> usize {
    let found: Vec<usize> = all
        .iter()
        .enumerate()
        .filter(|(_, step)| step.contains(needle))
        .map(|(index, _)| index)
        .collect();
    assert_eq!(found.len(), 1, "exactly one step runs `{needle}`: {all:?}");
    found[0]
}

/// A key of a task's `env`, as written.
fn env_of(name: &str, key: &str) -> String {
    task(name)
        .get("env")
        .and_then(|env| env.get(key))
        .and_then(toml::Value::as_str)
        .unwrap_or_else(|| panic!("{name} sets {key}"))
        .to_owned()
}

/// A task's `depends`, as entries.
fn depends_of(name: &str) -> Vec<String> {
    task(name)
        .get("depends")
        .and_then(toml::Value::as_array)
        .map_or_default(|entries| {
            entries
                .iter()
                .filter_map(toml::Value::as_str)
                .map(ToOwned::to_owned)
                .collect()
        })
}

// ---------------------------------------------------------------------------
// The sequences, as committed.
// ---------------------------------------------------------------------------

/// NO SHELL GROWS BACK. Each step is judged by the one shell detector the
/// census and the `shell-hygiene` preset's `no-new-shell` module both read
/// (`batten::shell_logic::logic`, CLOUD-2625), so a step that needed a shell to run
/// would be counted, and this reds before the census does.
#[test]
fn every_step_is_argv() {
    for name in [
        "target-prune",
        "ci-wait",
        "pkl-package",
        "test:musl",
        "test:filter",
    ] {
        for step in steps(name) {
            let verdict = batten::shell_logic::logic(&step);
            assert!(
                matches!(verdict, batten::shell_logic::Verdict::Argv(_)),
                "[tasks.{name}] runs a step that needs a shell ({verdict:?}): {step}"
            );
        }
    }
}

/// CLOUD-2311: the three tasks that run a pkl VALIDATOR fetch the package first.
///
/// NOT every task that resolves the package, and the narrower claim is the
/// honest one. `fmt` (`hk fix --all`), `fix`'s last step and `ci:quick` invoke
/// hk directly with no fetch ahead of them, and hk loads `hk.pkl` — the same
/// package — before any step runs. That is the hk-config-load exposure
/// CLOUD-2311 disclaims and records on the issue: a cold cache there fails as hk
/// failing to start, which reads as what it is. What this orders away is the
/// narrower defect of a cold cache reaching a VALIDATOR.
///
/// Two of the three callers run `record validate config-validator` — hk's `pkl`
/// step, reached through `hooks`, and `record-verdicts` — and for those the
/// ordering is what keeps a cold-cache failure out of the record. The third,
/// `fix-selection-check`, evaluates a module that imports `hk.pkl`; there the
/// `depends` only names the fetch as its own step, which `mise.toml` says.
///
/// Removing any of the four — the fetch step or any of the three callers —
/// fails this. It carries `mutation: none`: it asserts committed config, which
/// no source mutant reaches.
#[test]
fn the_pkl_validator_runs_only_after_its_package_is_fetched() {
    // Panics unless the task is declared: presence is half the claim. `step_at`
    // over `one`, so a second fetch step would fail here rather than pass on the
    // first match.
    step_at(&steps("pkl-package"), "pkl download-package");
    // THREE callers, not two. `hooks` and `record-verdicts` reach `record
    // validate config-validator`; `fix-selection-check` evaluates
    // `hk-fix-selection.pkl`, which imports `hk.pkl` and so resolves the same
    // package — and `gate fix missing` reads ITS non-zero as a verdict about
    // the bytes, which is the same defect one validator over.
    for caller in ["hooks", "record-verdicts", "fix-selection-check"] {
        let depends = depends_of(caller);
        assert!(
            depends.iter().any(|entry| entry == "pkl-package"),
            "[tasks.{caller}] resolves the hk package, so it depends on pkl-package: {depends:?}"
        );
    }
}

/// CLOUD-2849: the scheduled sweep judges the whole Rust tree, not only the
/// declared Rego, Pkl and manifest gates. `mutant` declares `MUTANT_WHOLE_TREE`
/// for the subtasks it starts, names `mutant:rust` beside `mutant:declared`, and
/// carries no base. Fails by: the cargo runner dropped from the schedule, the
/// whole-tree switch blanked, or a base that narrows it to one change.
#[test]
fn the_scheduled_sweep_judges_the_whole_rust_tree() {
    assert!(
        !env_of("mutant", "MUTANT_WHOLE_TREE").trim().is_empty(),
        "mutant sets MUTANT_WHOLE_TREE to a value"
    );
    let run = steps("mutant");
    step_at(&run, "mutant:rust");
    step_at(&run, "mutant:declared");
    assert!(
        task("mutant")
            .get("env")
            .and_then(|env| env.get("BATTEN_LAP_BASE"))
            .is_none(),
        "the whole-tree sweep carries no base"
    );
}

/// CLOUD-2311: the CA bundle names `vars.pkl_ca` reads must come from the
/// shell, never from `[env]`.
///
/// `[vars]` renders before `[env]` resolves, so a bundle name moved into `[env]`
/// would be invisible to the var: the selection renders empty, pkl falls back to
/// its own roots, and the handshake fails on a cold cache — the
/// could-not-look-as-verdict the `is file` guard exists to prevent,
/// reintroduced through the factoring. The invariant is stated beside the var;
/// this is the gate that makes it more than a comment.
#[test]
fn the_ca_bundle_names_are_never_set_in_env() {
    let manifest = common::at_root("mise.toml");
    let parsed: toml::Value =
        toml::from_str(&std::fs::read_to_string(&manifest).expect("read mise.toml"))
            .expect("mise.toml is TOML");

    let mut tables: Vec<(String, &toml::Value)> = Vec::new();
    if let Some(env) = parsed.get("env") {
        tables.push(("[env]".to_owned(), env));
    }
    if let Some(tasks) = parsed.get("tasks").and_then(toml::Value::as_table) {
        for (name, task) in tasks {
            if let Some(env) = task.get("env") {
                tables.push((format!("[tasks.{name}.env]"), env));
            }
        }
    }

    for (where_, env) in tables {
        for name in ["BATTEN_CA_BUNDLE", "SSL_CERT_FILE"] {
            assert!(
                env.get(name).is_none(),
                "{where_} sets {name}, which `vars.pkl_ca` cannot see: vars render before env"
            );
        }
    }
}

/// THE GATES RUN IN TIERS, CHEAPEST FIRST, AND A TIER GATES THE NEXT (owner
/// rulings, 2026-11-11). `ci`, `cross-check`, `darwin-link`, `zizmor` and
/// `semver` were `depends`, which ran before the body; one fan then started them
/// all at once, so seconds-long gates refused a head while the suite and its
/// mutants ran on for 41 minutes. A tier reports every failure it holds, and a
/// tier starts only once every earlier tier passed. Fails by: a build or the
/// suite moved into a cheaper tier, or the tiers collapsed back into one step.
///
/// THE TIERS ARE GRAPH GROUPS SINCE CLOUD-2785, AND ONE CALL'S GROUPS SINCE
/// CLOUD-2789: `batten step graph run <group>...` runs its groups in order, so
/// a task's tier is the position of the group holding a row running it. A red
/// group skips only the rows that depend on its reds (CLOUD-2904).
#[test]
fn the_lap_runs_its_gates_in_tiers_cheapest_first() {
    // ONE GROUP PER CI JOB (CLOUD-2974): past the entry, `ci` first, because its
    // record writers feed the policy reads of every later group, and `perf`
    // alone and last before the exit, so every other row has exited when it
    // starts (CLOUD-2283). Only the coverage read follows it (CLOUD-2788).
    // Fails by: a group moved, or `perf` or the exit given a sibling row.
    let groups = land_groups();
    let gates = &groups[1..groups.len() - 1];
    assert_eq!(
        gates.first().map(String::as_str),
        Some("ci=3"),
        "{groups:?}"
    );
    assert_eq!(
        gates.last().map(String::as_str),
        Some("perf=1"),
        "{groups:?}"
    );
    assert_eq!(group_ids("perf"), ["perf-gate"], "perf-gate runs alone");
    assert_eq!(
        group_ids("verify-exit"),
        ["step-cover"],
        "only the coverage read follows"
    );
}

/// `hk check`'s steps as `hk.pkl` resolves them: each step's name, its profiles
/// and its `check` text (`""` for a builtin whose check is not a string).
///
/// `BATTEN_BIN` is removed for the evaluation, so `\(batten)` resolves to its
/// own fallback and an engine-run check reads the same under `verify` as alone.
fn hk_check_steps() -> std::collections::BTreeMap<String, (Vec<String>, String)> {
    use batten::capture::Streamed as _;
    let mut command = common::pkl_command();
    command
        .args(["-f", "json", "hk.pkl"])
        .env_remove("BATTEN_BIN")
        .current_dir(common::at_root("."));
    let output = command.streamed_output().expect("pkl evaluates hk.pkl");
    assert!(
        output.status.success(),
        "pkl eval hk.pkl failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let config: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("`-f json` prints one JSON document");
    config["hooks"]["check"]["steps"]
        .as_object()
        .expect("hk.pkl declares a `check` hook with steps")
        .iter()
        .map(|(name, step)| {
            let profiles = step["profiles"].as_array().map_or_default(|all| {
                all.iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(ToOwned::to_owned)
                    .collect()
            });
            let check = step["check"].as_str().unwrap_or_default().to_owned();
            (name.clone(), (profiles, check))
        })
        .collect()
}

/// The committed step table's rows, as parsed TOML tables: the file itself,
/// since `committed_config`'s case view strips `run` and `group` (CLOUD-2960).
fn step_rows() -> Vec<toml::Value> {
    common::committed_steps()
}

/// A row's `run`, as words.
fn run_of(row: &toml::Value) -> Option<Vec<String>> {
    row.get("run").and_then(toml::Value::as_array).map(|argv| {
        argv.iter()
            .filter_map(toml::Value::as_str)
            .map(str::to_owned)
            .collect()
    })
}

/// Whether `row`'s run builds the `batten` crate: a cargo build verb, with
/// no `-p`/`--package` naming another package.
fn builds_batten(row: &toml::Value) -> bool {
    let words: Vec<String> = run_of(row)
        .unwrap_or_default()
        .iter()
        .flat_map(|word| {
            word.split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect();
    let builds = words.windows(2).any(|pair| {
        pair[0] == "cargo"
            && ["clippy", "check", "build", "nextest", "test", "run"].contains(&pair[1].as_str())
    });
    let other = words
        .windows(2)
        .any(|pair| ["-p", "--package"].contains(&pair[0].as_str()) && pair[1] != "batten");
    builds && !other
}

/// Whether `row` declares a config read: a `batten step config` tool line.
fn declares_config(row: &toml::Value) -> bool {
    row.get("tools")
        .and_then(toml::Value::as_array)
        .is_some_and(|tools| {
            tools.iter().filter_map(toml::Value::as_array).any(|tool| {
                let words: Vec<&str> = tool.iter().filter_map(toml::Value::as_str).collect();
                words.starts_with(&["batten", "step", "config"])
            })
        })
}

/// A ROW THAT BUILDS `batten` DECLARES THE CONFIG READ ITS BUILD MAKES
/// (CLOUD-2904): `crates/batten/build.rs` reads `[[pattern]]` from
/// `batten.toml`, and the trace lint refuses a config read no `step config`
/// line declares. Fails by: a building row without the line passing, or a row
/// that builds another package (or nothing) held to it.
#[test]
fn a_row_that_builds_batten_declares_its_config_read() {
    let row = |text: &str| -> toml::Value { toml::from_str(text).expect("a fixture row") };
    let bare = row(r#"run = ["cargo", "clippy", "--workspace"]
tools = [["cargo", "--version"]]"#);
    assert!(builds_batten(&bare) && !declares_config(&bare));
    let declared = row(r#"run = ["cargo", "clippy", "--workspace"]
tools = [["batten", "step", "config", "--", "pattern"]]"#);
    assert!(builds_batten(&declared) && declares_config(&declared));
    let shell = row(r#"run = ["sh", "-c", "exec env X=1 cargo nextest run --workspace"]"#);
    assert!(builds_batten(&shell), "a build reached through a shell");
    let other = row(r#"run = ["cargo", "check", "-p", "batten-base"]"#);
    assert!(
        !builds_batten(&other),
        "another package's build reads no `[[pattern]]`"
    );
    let none = row(r#"run = ["cargo", "deny", "check"]"#);
    assert!(!builds_batten(&none), "a verb that builds nothing");
}

/// Every committed row that builds `batten` declares its config read. A sweep
/// of the committed rows, run by `tree-gates`.
#[test]
#[ignore = "a sweep of the committed rows, run by the `tree-gates` step"]
fn config_reads_over_the_tree() {
    let missing: Vec<String> = step_rows()
        .iter()
        .filter(|row| builds_batten(row) && !declares_config(row))
        .map(|row| row.get("id").map_or_else(String::new, ToString::to_string))
        .collect();
    assert!(
        missing.is_empty(),
        "rows that build `batten` with no `step config` line: {missing:?}"
    );
}

/// Whether `row`'s run builds for a `--target`: a cargo build verb beside
/// `--target`, which needs that target's standard library installed.
fn builds_for_a_target(row: &toml::Value) -> bool {
    let words = run_of(row).unwrap_or_default();
    let builds = words.windows(2).any(|pair| {
        pair[0] == "cargo"
            && [
                "clippy", "check", "build", "nextest", "test", "run", "zigbuild",
            ]
            .contains(&pair[1].as_str())
    });
    builds && words.iter().any(|word| word == "--target")
}

/// Whether `row` keys its receipt on the installed targets.
fn keys_on_installed_targets(row: &toml::Value) -> bool {
    row.get("tools")
        .and_then(toml::Value::as_array)
        .is_some_and(|tools| {
            tools.iter().filter_map(toml::Value::as_array).any(|tool| {
                let words: Vec<&str> = tool.iter().filter_map(toml::Value::as_str).collect();
                words == ["rustup", "target", "list", "--installed"]
            })
        })
}

/// A ROW THAT BUILDS FOR A TARGET KEYS ON THE INSTALLED TARGETS (CLOUD-2904):
/// `cross-check` keyed on `rustc -vV` and `cargo --version` only, so a red
/// taken with a target missing (`can't find crate for core`) was replayed
/// from its receipt after `target-ensure` installed it. Fails by: a target
/// build without the key passing, or a row that builds nothing for a target
/// held to it.
#[test]
fn a_row_that_builds_for_a_target_keys_on_the_installed_targets() {
    let row = |text: &str| -> toml::Value { toml::from_str(text).expect("a fixture row") };
    let bare = row(
        r#"run = ["cargo", "check", "--target", "x86_64-pc-windows-gnu"]
tools = [["rustc", "-vV"]]"#,
    );
    assert!(builds_for_a_target(&bare) && !keys_on_installed_targets(&bare));
    let keyed = row(
        r#"run = ["cargo", "zigbuild", "--target", "aarch64-apple-darwin"]
tools = [["rustup", "target", "list", "--installed"]]"#,
    );
    assert!(builds_for_a_target(&keyed) && keys_on_installed_targets(&keyed));
    let sbom = row(r#"run = ["batten", "sbom", "--target", "x86_64-unknown-linux-gnu"]"#);
    assert!(
        !builds_for_a_target(&sbom),
        "a `--target` that builds nothing"
    );
    let host = row(r#"run = ["cargo", "check", "--workspace"]"#);
    assert!(
        !builds_for_a_target(&host),
        "a host build needs no other target"
    );
}

/// Every committed row that builds for a target keys on the installed
/// targets. A sweep of the committed rows, run by `tree-gates`.
#[test]
#[ignore = "a sweep of the committed rows, run by the `tree-gates` step"]
fn target_keys_over_the_tree() {
    let missing: Vec<String> = step_rows()
        .iter()
        .filter(|row| builds_for_a_target(row) && !keys_on_installed_targets(row))
        .map(|row| row.get("id").map_or_else(String::new, ToString::to_string))
        .collect();
    assert!(
        missing.is_empty(),
        "target builds not keyed on the installed targets: {missing:?}"
    );
}

/// EVERY KEYED ROW CARRIES ITS OWN COMMAND (CLOUD-2974 part 1). Fails by: a
/// keyed row whose command a task spells after `step run <id> --`, or any
/// `step run ` left in `mise.toml`.
#[test]
fn every_keyed_row_carries_its_own_command() {
    for row in step_rows() {
        let keyed = row.get("inputs").is_some() && row.get("tools").is_some();
        if keyed {
            assert!(run_of(&row).is_some(), "a keyed row without `run`: {row}");
        }
    }
    // AN EXACT HAND-OFF IS NO SECOND DEFINITION (CLOUD-2974, ruling (b) with
    // (i)): a task whose whole body is `{{vars.batten}} step run <id>` runs the
    // row's own command. A command spelled after the id is one.
    let mise = std::fs::read_to_string(common::at_root("mise.toml")).expect("the manifest");
    let spelled = regex::Regex::new(r"step run [a-z][a-z0-9:_-]* --").unwrap();
    let found: Vec<&str> = mise.lines().filter(|line| spelled.is_match(line)).collect();
    assert!(
        found.is_empty(),
        "`mise.toml` spells a step's command outside the table: {found:?}"
    );
}

/// EVERY VARIABLE A LAP ROW SPELLS, THE ENGINE OR THE ROW SUPPLIES (CLOUD-2974,
/// CLOUD-3129). `step graph run` refuses an unset `${NAME}`, and the lap runs
/// the groups itself with no task runner setting a variable, so each bare name
/// a grouped row's `run` spells is one the engine computes; every other name
/// carries its own `:-default`. Fails by: a grouped row spelling a name only a
/// task runner set, as `dist:lap`'s `${DIST_HOST}` did.
#[test]
fn every_variable_a_grouped_row_spells_the_lap_sets() {
    // WHILE A TASK RUNS THE LAP'S GROUPS, ITS `env` IS WHAT THE LAP SETS: the
    // pinned engine cannot read a nested default yet, so `dist:lap`'s host is
    // `verify:tiers`'s `DIST_HOST` until the lap is `[land] groups` (CLOUD-3129).
    // Read from that one task's block, never the whole manifest.
    let task_set: Vec<String> = common::task_block("verify:tiers")
        .and_then(|block| toml::from_str::<toml::Value>(&block).ok())
        .and_then(|parsed| {
            let env = parsed
                .get("tasks")?
                .as_table()?
                .values()
                .next()?
                .get("env")?;
            Some(env.as_table()?.keys().cloned().collect())
        })
        .unwrap_or_default();
    let mut grouped = 0;
    for row in step_rows() {
        if row.get("group").and_then(toml::Value::as_str).is_none() {
            continue;
        }
        grouped += 1;
        for word in run_of(&row).unwrap_or_default() {
            let mut rest = word.as_str();
            while let Some(at) = rest.find("${") {
                let tail = &rest[at + 2..];
                let end = tail.find('}').expect("a closed `${`");
                // `${NAME:-default}` cannot be unset at run time: the default
                // stands in, so only a bare `${NAME}` must be one the lap sets.
                let spelled = &tail[..end];
                let name = spelled.split(":-").next().unwrap_or(spelled);
                // `FILES`, `BATTEN_LAP_BASE` and `BATTEN_HOST` are the engine's own, computed
                // where a row reads them (`step::env_var`, CLOUD-2973).
                assert!(
                    ["FILES", "BATTEN_LAP_BASE", "BATTEN_HOST"].contains(&name)
                        || spelled.contains(":-")
                        || task_set.iter().any(|set| set == name),
                    "`${{{name}}}` in a grouped row the lap does not set: {row}"
                );
                rest = &tail[end + 1..];
            }
        }
    }
    assert!(grouped > 0, "no grouped row was read");
}

/// NO ROW HANDS ITS COMMAND TO A TASK (CLOUD-2974 part 2). Fails by: a row with
/// no `run`, or a `run` that begins `mise run`.
#[test]
fn no_row_hands_its_command_to_a_task() {
    for row in step_rows() {
        let run = run_of(&row).unwrap_or_else(|| panic!("a row without `run`: {row}"));
        assert!(
            !(run.first().map(String::as_str) == Some("mise")
                && run.get(1).map(String::as_str) == Some("run")),
            "a row whose command is a task: {row}"
        );
    }
}

/// EVERY hk CHECK STEP CALLS A ROW (CLOUD-2974 part 2). Each step of hk's
/// `check` mapping runs `batten step run <id>` for a row of the table, and each
/// row is in exactly one group. Fails by: an hk step spelling its own command,
/// or calling an id the table lacks.
#[test]
fn every_hk_check_step_calls_a_row() {
    let rows = step_rows();
    let ids: Vec<&str> = rows
        .iter()
        .filter_map(|row| row.get("id").and_then(toml::Value::as_str))
        .collect();
    let hk = hk_check_steps();
    assert!(
        hk.contains_key("test"),
        "the case reads the committed `check` hook"
    );
    for (name, (_, check)) in &hk {
        let called: Vec<&str> = check
            .split(concat!("step run", " "))
            .skip(1)
            .filter_map(|rest| rest.split_whitespace().next())
            .collect();
        assert!(!called.is_empty(), "`{name}` runs `{check}`, not a row");
        for id in called {
            assert!(
                ids.contains(&id),
                "`{name}` calls `{id}`, which no row declares"
            );
        }
    }
    for row in &rows {
        assert!(
            row.get("group").and_then(toml::Value::as_str).is_some(),
            "a row in no group: {row}"
        );
    }
}

/// NO TRACED STEP REACHES A MUTANT SWEEP (CLOUD-2789). A retired suite step
/// traced its command with `strace -f`, and its command was `mise run ci`, whose `hk check`
/// ran `mutant:changed`: the whole sweep ran under the trace, which grew past
/// 5.7 GB a lap while the sweep's mirror copied it, and the land's `mutate cargo`
/// was killed at 13.6 GB. The sweep keys itself, so it runs as its own step
/// declared `batten step untraced`, and every other step must stay clear of it.
///
/// Fails by: a traced row whose command names a mutant task; a traced row whose
/// command runs `hk check` (through `ci` or `hooks`) without carving every `hk`
/// step that runs a mutant task out with its task's `HK_SKIP_STEPS`; or the
/// mutant row losing its `untraced` declaration.
#[test]
fn no_traced_step_reaches_a_mutant_sweep() {
    // THE SWEEP KEYS ITSELF AND RUNS UNTRACED (CLOUD-2789): its row is declared
    // `batten step untraced`, and no traced row's command runs a mutant sweep.
    let untraced = |row: &toml::Value| {
        row.get("tools")
            .and_then(toml::Value::as_array)
            .is_some_and(|tools| {
                tools.iter().any(|tool| {
                    tool.as_array().is_some_and(|words| {
                        words
                            .iter()
                            .filter_map(toml::Value::as_str)
                            .eq(["batten", "step", "untraced"])
                    })
                })
            })
    };
    let rows = step_rows();
    let mutant = rows
        .iter()
        .find(|row| row.get("id").and_then(toml::Value::as_str) == Some("mutant-changed"))
        .expect("the mutant row");
    assert!(untraced(mutant), "the mutant row is declared untraced");
    for row in rows
        .iter()
        .filter(|row| row.get("inputs").is_some() && !untraced(row))
    {
        let run = run_of(row).unwrap_or_default().join(" ");
        assert!(
            !run.contains("mutate sweep") && !run.contains("mutate cargo"),
            "a traced row runs a mutant sweep: {row}"
        );
    }
}

/// THE ENTRY RUNS IN THE RETIRED BODY'S ORDER (CLOUD-3129): the tree asked clean
/// before anything is decided about the commit (CLOUD-277), then the toolchain,
/// the claim receipt (a question cheaper than any below it), linearity (a branch
/// that is behind laps regardless, so the gate set is not paid for first), and
/// the pinned engine last before the gates (CLOUD-2983). Each row waits on the
/// one before, so a red entry skips the rest as the task's first failure did.
/// Fails by: a row reordered, unchained, or dropped from the entry.
#[test]
fn the_entry_runs_in_the_retired_order() {
    let entry = [
        "tree-clean",
        "toolchain-check",
        "land-placed",
        "claim-status",
        "linear-check",
        "linear-check-record",
        "wiring-reclaim",
        "provision-apply",
        "engine-path",
    ];
    assert_eq!(group_ids("verify-entry"), entry);
    assert!(
        depends_on(&row("tree-clean")).is_empty(),
        "tree-clean is the root"
    );
    assert_eq!(
        run_of(&row("tree-clean")).unwrap_or_default(),
        ["batten", "receipt", "clean"]
    );
    for pair in entry.windows(2) {
        assert_eq!(
            depends_on(&row(pair[1])),
            [pair[0]],
            "{} waits on {}",
            pair[1],
            pair[0]
        );
    }
}

/// THE CLAIM IS ANY ONE OF THE THREE KINDS, asked of the engine in one row.
#[test]
fn the_claim_step_asks_every_kind_by_branch() {
    let claim = run_of(&row("claim-status")).unwrap_or_default().join(" ");
    for kind in ["--or bot", "--or carry", "--key branch"] {
        assert!(claim.contains(kind), "the claim row asks {kind}: {claim}");
    }
}

/// EVERY GROUPED ROW BUT THE TWO ENDS WAITS ON SOMETHING (CLOUD-2974): every
/// chain starts at `tree-clean`, so nothing is decided over a dirty tree, and
/// only `step-cover`, which runs nothing and reports over a red lap too, stands
/// alone. Fails by: a root row beside those two.
#[test]
fn every_chain_starts_at_tree_clean() {
    for row in step_rows() {
        if row.get("group").is_none() {
            continue;
        }
        let id = row
            .get("id")
            .and_then(toml::Value::as_str)
            .unwrap_or_default();
        assert!(
            ["tree-clean", "step-cover"].contains(&id) || !depends_on(&row).is_empty(),
            "`{id}` is a root beside tree-clean"
        );
    }
}

/// NO RECLAIM STEP IN THE LAP (CLOUD-2198): the run-wide watcher collects while
/// the lap runs, so no grouped row opens or closes a prune lap.
#[test]
fn the_lap_carries_no_reclaim_step() {
    for row in step_rows() {
        if row.get("group").is_none() {
            continue;
        }
        let run = run_of(&row).unwrap_or_default().join(" ");
        assert!(!run.contains("target-prune"), "{row}");
        assert!(!run.contains("BATTEN_PRUNE_LAP_OPEN"), "{row}");
    }
}

/// THE LAP'S OWN RANGE AND BASE (CLOUD-1702), now the ENGINE'S (CLOUD-2974):
/// every row that reads a base spells `${BATTEN_LAP_BASE}`, which `step`
/// computes where the row reads it. Fails by: the commit-range and replay rows
/// reading anything but the lap's base.
#[test]
fn the_commit_range_and_the_trusted_base_are_the_laps_own() {
    let spelled = |id: &str| run_of(&row(id)).unwrap_or_default().join(" ");
    for id in ["commit-check", "commit-attribution"] {
        assert!(
            spelled(id).ends_with("${BATTEN_LAP_BASE}..HEAD"),
            "{id} judges the lap's range: {}",
            spelled(id)
        );
    }
    assert!(
        spelled("test-replay").ends_with("--base ${BATTEN_LAP_BASE}"),
        "test-replay replays against the lap's base"
    );
}

/// HK'S STEPS RUN THE ENGINE `BATTEN_BIN` NAMES TOO (CLOUD-2924). Tier 2
/// reaches `hk.pkl`'s `check` strings through `ci:checks`, so a step spelling
/// `cargo run -p batten` itself queues on cargo's lock beside every sibling
/// build exactly as a `{{vars.batten}}` entry did. The engine is read ONCE,
/// in Pkl, as `local batten`: `BATTEN_BIN`, the binary `verify:gated` built,
/// with `vars.batten`'s own fallback where nothing set it. Each step then opens
/// with `\(batten)`, so its `check` stays argv: a shell expansion in hk's
/// declared shell home is refused by `no-new-shell`.
///
/// Fails by: any `check` that still spells `cargo run --quiet -p batten --`
/// bare, or reaches `BATTEN_BIN` through a shell expansion.
#[test]
fn every_hk_step_runs_the_named_engine() {
    let hk = std::fs::read_to_string(common::at_root("hk.pkl")).expect("the hook config");
    let engine = "cargo run --quiet -p batten --";
    let named = format!(r#"local batten = read?("env:BATTEN_BIN") ?? "{engine}""#);
    let mut definitions = 0;
    let mut steps = 0;
    for (index, line) in hk.lines().enumerate() {
        let code = line.trim_start();
        if code.starts_with("//") {
            continue;
        }
        assert!(
            !code.contains("${BATTEN_BIN"),
            "hk.pkl:{} reaches the engine through a shell expansion: {code}",
            index + 1
        );
        if code == named {
            definitions += 1;
        } else {
            assert!(
                !code.contains(engine),
                "hk.pkl:{} spells the engine bare, so it waits on cargo's lock: {code}",
                index + 1
            );
        }
        if code.starts_with(r#"check = "\(batten) "#) {
            steps += 1;
        }
    }
    assert_eq!(definitions, 1, "hk.pkl reads the engine once, in Pkl");
    assert!(
        steps > 0,
        "hk.pkl runs the engine somewhere, so this case has a subject"
    );
}

// ---------------------------------------------------------------------------
// `receipt status --or`, over the compiled binary.
// ---------------------------------------------------------------------------

/// A repository with one commit and an `origin/main` at it — `receipt_verified.rs`'
/// shape, for its reason: a committed config, because a receipt records the
/// policy epoch it was taken under.
fn repo(name: &str) -> std::path::PathBuf {
    let dir = Fixture::at(scratch(name).join("repo"))
        .config("version = 1\n")
        .file("src.rs", "fn main() {}\n")
        .git()
        .base_commit()
        .build();
    git_in(&dir, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    dir
}

fn record(dir: &Path, check: &str) {
    let output = batten()
        .args(["receipt", "record", check])
        .current_dir(dir)
        .streamed_output()
        .expect("run batten receipt record");
    assert!(
        output.status.success(),
        "recording {check} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn status(dir: &Path, args: &[&str]) -> (i32, String) {
    let output = batten()
        .args(["receipt", "status"])
        .args(args)
        .current_dir(dir)
        .streamed_output()
        .expect("run batten receipt status");
    (
        output.status.code().expect("exit code"),
        String::from_utf8_lossy(&output.stdout).into_owned(),
    )
}

/// A SECOND KIND SATISFIES THE DISJUNCTION, and the output names which one did.
#[test]
fn a_second_kind_satisfies_the_disjunction() {
    let dir = repo("verify-chain-or-second");
    record(&dir, "carry");
    let (code, out) = status(&dir, &["claim", "--or", "bot", "--or", "carry"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("claim ") && out.contains(" missing"), "{out}");
    assert!(out.contains("carry ") && out.contains(" valid"), "{out}");
}

/// NO KIND VALID IS THE VERDICT, and every kind's pointer line is printed — the
/// verdict words are what tell a first claim from a re-claim.
#[test]
fn no_kind_valid_is_the_verdict() {
    let dir = repo("verify-chain-or-none");
    let (code, out) = status(&dir, &["claim", "--or", "bot", "--or", "carry"]);
    assert_eq!(code, 2, "{out}");
    for kind in ["claim ", "bot ", "carry "] {
        assert!(out.contains(kind), "every kind reports its verdict: {out}");
    }
}

/// Mint the branch-keyed claim receipt the way `claim-check` does, against the
/// `origin/main` of the moment: `claim_receipt.rs`' `mint`, for its reason — a
/// receipt with no `base` line is void by design, so omitting it would test a
/// receipt no real claim resembles.
fn mint_claim(dir: &Path, branch: &str) {
    let git_dir = git_in(dir, &["rev-parse", "--absolute-git-dir"]);
    let base = git_in(dir, &["rev-parse", "origin/main"]);
    let receipts = Path::new(git_dir.trim()).join("batten-receipts");
    std::fs::create_dir_all(&receipts).expect("create the receipt store");
    std::fs::write(
        receipts.join(format!("claim.{}", branch.replace('/', "-"))),
        format!("CLOUD-843\nready-lint pass\nbase {}\n", base.trim()),
    )
    .expect("mint the receipt");
}

/// The one line of `out` that reports `check`'s verdict.
fn line_of<'a>(out: &'a str, check: &str) -> &'a str {
    let prefix = format!("{check} ");
    let found: Vec<&str> = out
        .lines()
        .filter(|line| line.starts_with(&prefix))
        .collect();
    assert_eq!(found.len(), 1, "exactly one `{check}` line: {out}");
    found[0]
}

/// THE REFUSAL TELLS A RE-CLAIM APART FROM A FIRST CLAIM, through the very step
/// `verify` runs (`tests/verify.bats`' case of that name). The restart —
/// `checkout -B <name> origin/main` after the claimed work merged — leaves a
/// receipt on disk that describes work which is gone: `claim` must answer
/// `stale-main`, never `missing`, because the two send the reader to different
/// remedies. The kinds that were never minted still answer `missing`, so the two
/// words are told apart in one run rather than across fixtures.
#[test]
fn a_restarted_branch_is_a_re_claim_and_not_a_first_claim() {
    let dir = repo("verify-chain-or-restart");
    let branch = "user/cloud-843-restart";
    git_in(&dir, &["checkout", "-q", "-b", branch]);
    mint_claim(&dir, branch);
    common::write(&dir, "src.rs", "fn main() { /* landed */ }\n");
    git_in(&dir, &["add", "-A"]);
    git_in(&dir, &["commit", "-q", "-m", "landed work"]);
    git_in(&dir, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    git_in(&dir, &["checkout", "-q", "-B", branch, "origin/main"]);

    let (code, out) = status(
        &dir,
        &["claim", "--or", "bot", "--or", "carry", "--key", "branch"],
    );
    assert_eq!(code, 2, "the restart is refused: {out}");
    let claim = line_of(&out, "claim");
    assert!(claim.ends_with(" stale-main"), "a re-claim: {claim}");
    assert!(
        !claim.contains("missing"),
        "the receipt EXISTS; `missing` would name the wrong remedy: {claim}"
    );
    for never_minted in ["bot", "carry"] {
        let line = line_of(&out, never_minted);
        assert!(line.ends_with(" missing"), "a first claim: {line}");
    }
}

/// ONE DOCUMENT OR NONE: `--json` answers one receipt, so beside `--or` it is a
/// usage error rather than several documents on one stream.
#[test]
fn json_beside_several_kinds_is_refused_as_usage() {
    let dir = repo("verify-chain-or-json");
    let (code, _) = status(&dir, &["claim", "--or", "bot", "--json"]);
    assert_eq!(code, 1);
}
