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

/// `verify:gated`'s steps in the order they run (CLOUD-2904): its one
/// `--continue-on-error` fan is expanded, a `verify:` node into its own run
/// steps (the graph call, the dist leg, `step cover`) and any other node into
/// `mise run <task>`, then the entries after the fan.
fn lap() -> Vec<String> {
    steps("verify:gated")
        .into_iter()
        .flat_map(|step| {
            if !step.starts_with("mise run --continue-on-error") {
                return vec![step];
            }
            members(&step)
                .into_iter()
                .flat_map(|node| match node.as_str() {
                    "verify:tiers" | "verify:dist" | "verify:cover" => steps(&node),
                    _ => vec![format!("mise run {node}")],
                })
                .collect()
        })
        .collect()
}

/// THE LAP IS ONE FAN THAT STOPS AT NO RED (CLOUD-2904): every node runs
/// whatever an earlier one decided, in order (`--jobs 1`), and only the
/// receipt, which attests every node, follows it as its own entry.
#[test]
fn the_lap_is_one_ordered_fan_and_the_receipt_follows_it() {
    let gated = steps("verify:gated");
    assert_eq!(gated.len(), 2, "{gated:?}");
    assert!(
        gated[0].starts_with("mise run --continue-on-error --jobs 1 "),
        "{gated:?}"
    );
    assert!(gated[1].ends_with(" receipt record verify"), "{gated:?}");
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
        .map(|entries| {
            entries
                .iter()
                .filter_map(toml::Value::as_str)
                .map(ToOwned::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

// ---------------------------------------------------------------------------
// The sequences, as committed.
// ---------------------------------------------------------------------------

/// ANTI-VACUITY: every order assertion below reads these arrays, so they must be
/// found and must be the steps this tier is about.
#[test]
fn the_verify_sequence_was_found_at_all() {
    let verify = steps("verify");
    // Toolchain, claim, linearity, gate set: the four the order case reads.
    assert!(verify.len() >= 4, "{verify:?}");
    let gated = lap();
    assert!(
        gated
            .iter()
            .any(|step| step.contains("receipt record verify")),
        "{gated:?}"
    );
}

/// NO SHELL GROWS BACK. Each step is judged by the one shell detector the
/// census and the `shell-hygiene` preset's `no-new-shell` module both read
/// (`batten::shell_logic::logic`, CLOUD-2625), so a step that needed a shell to run
/// would be counted, and this reds before the census does.
#[test]
fn every_step_is_argv() {
    for name in [
        "verify",
        "verify:gated",
        "verify:tiers",
        "verify:dist",
        "verify:cover",
        "verify:commit-lint",
        "verify:config-lint",
        "target-prune",
        "ci-wait",
        "pkl-package",
        "test:cargo",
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
            .and_then(|env| env.get("MUTANT_CHANGED_SINCE"))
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

/// CLOUD-407's structural half, unchanged: `verify` carries no `depends`, so no
/// dependency's code reaches a caller ahead of the questions `verify` asks first.
#[test]
fn verify_declares_no_depends() {
    assert!(
        depends_of("verify").is_empty(),
        "{:?}",
        depends_of("verify")
    );
}

/// The tasks one `mise run` step reaches: each `:::` member's first word, past
/// the run's own flags (`--continue-on-error`, `--jobs N`).
fn members(step: &str) -> Vec<String> {
    step.trim_start_matches("mise run ")
        .split(" ::: ")
        .filter_map(|task| {
            let mut words = task.split_whitespace();
            while let Some(word) = words.next() {
                if word == "--jobs" {
                    words.next();
                } else if !word.starts_with('-') {
                    return Some(word.to_owned());
                }
            }
            None
        })
        .collect()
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
fn verify_gated_runs_its_gates_in_tiers_cheapest_first() {
    let gated = lap();
    let graphs: Vec<&String> = gated
        .iter()
        .filter(|step| !common::graph_groups(step).is_empty())
        .collect();
    assert_eq!(
        graphs.len(),
        1,
        "every tier is a group of one call: {gated:?}"
    );
    let tiers = common::graph_groups(graphs[0]);
    let position = |task: &str| {
        tiers
            .iter()
            .position(|group| {
                common::group_rows(group)
                    .iter()
                    .any(|row| row.task.as_deref() == Some(task))
            })
            .unwrap_or_else(|| panic!("verify:gated runs {task}: {tiers:?}"))
    };
    let seconds = [
        "verify:commit-lint",
        "verify:config-lint",
        "prose-only-check",
        "engine-pin-check",
        "zizmor",
        "deny",
    ];
    let minutes = ["semver", "verify:test-replay", "cross-check", "darwin-link"];
    let tier_one = position(seconds[0]);
    let tier_two = position(minutes[0]);
    for task in seconds {
        assert_eq!(
            position(task),
            tier_one,
            "{task} is in the seconds tier: {gated:?}"
        );
    }
    for task in minutes {
        assert_eq!(
            position(task),
            tier_two,
            "{task} is in the minutes tier: {gated:?}"
        );
    }
    assert!(tier_one < tier_two, "seconds, then minutes: {gated:?}");
    // THE SUITE TIER IS A RUN ENTRY AFTER THE GRAPH (CLOUD-2789): `test:traced`
    // first, so its traced cases redden the tier in a minute rather than after
    // the suite and the mutants.
    let graph = gated
        .iter()
        .position(|step| !common::graph_groups(step).is_empty())
        .expect("one graph call");
    let suite = gated
        .iter()
        .position(|step| step.contains("verify:ci-suite"))
        .unwrap_or_else(|| panic!("verify:gated runs the suite: {gated:?}"));
    assert!(graph < suite, "the graph, then the suite: {gated:?}");
    let tier: Vec<&str> = gated[suite - 1..suite + 3]
        .iter()
        .map(|step| step.trim_start_matches("mise run "))
        .collect();
    assert_eq!(
        tier,
        [
            "test:traced",
            "verify:ci-suite",
            "verify:mutant-changed",
            "verify:ci-slow-needed"
        ],
        "the suite is its own tier, the mutant gate beside it and untraced: {gated:?}"
    );
    assert!(
        common::task_body("verify:ci-suite").contains("step run ci-suite -- mise run ci"),
        "the suite node runs `ci` through its keyed row"
    );
    assert_eq!(depends_of("verify:gated"), ["tree-clean"]);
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
            let profiles = step["profiles"]
                .as_array()
                .map(|all| {
                    all.iter()
                        .filter_map(serde_json::Value::as_str)
                        .map(ToOwned::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            let check = step["check"].as_str().unwrap_or_default().to_owned();
            (name.clone(), (profiles, check))
        })
        .collect()
}

/// The steps a `hk check` invocation names after each `--skip-step`.
fn skipped_steps(invocation: &str) -> Vec<String> {
    let mut words = invocation.split_whitespace();
    let mut skipped = Vec::new();
    while let Some(word) = words.next() {
        if word == "--skip-step" {
            skipped.push(words.next().expect("a skip names a step").to_owned());
        }
    }
    skipped
}

/// EACH `hk check` STEP RUNS ONCE PER LAP (CLOUD-2789). Measured on #1276, tier
/// 1's nine untagged steps ran again in `ci:checks`, and every step there ran a
/// third time in tier 3's `ci` before the suite started: a step a tier repeats
/// costs its whole run whenever it holds no receipt, and most hold none. So the
/// three hk spellings must partition `hk check`'s steps, and a step none of them
/// runs must be one the lap runs elsewhere: a `mise run` of it in
/// `verify:gated`, the engine command an entry there spells, or a narrow `it`
/// lane of the suite tier 3 runs whole.
///
/// Fails by: a step two tiers run; a step tagged `slow` while its name stays in
/// `ci:checks`' skips (tier 1 stops running it, and nothing else does); a skip
/// naming no step (it skips nothing, so the step runs twice); or tier 3 losing
/// `test` or `mutant:changed`.
#[test]
fn each_hk_step_runs_in_exactly_one_place_per_lap() {
    let hk = hk_check_steps();
    assert!(
        hk.contains_key("test") && hk.contains_key("mutant:changed"),
        "the case reads the committed `check` hook: {:?}",
        hk.keys()
    );
    assert_eq!(
        steps("ci:quick"),
        ["hk check --all --profile '!slow'"],
        "tier 1's hk selection is every step without a profile"
    );
    let quick: std::collections::BTreeSet<&str> = hk
        .iter()
        .filter(|(_, (profiles, _))| profiles.is_empty())
        .map(|(name, _)| name.as_str())
        .collect();
    let checks_skips = skipped_steps(&steps("ci:checks")[0]);
    let suite_skips: Vec<String> = env_of("verify:ci-suite", "HK_SKIP_STEPS")
        .split(',')
        .map(|name| name.trim().to_owned())
        .collect();
    for skipped in checks_skips.iter().chain(&suite_skips) {
        assert!(
            hk.contains_key(skipped),
            "`{skipped}` is skipped but names no `hk check` step, so it skips nothing"
        );
    }
    let gated = lap();
    let elsewhere: Vec<String> = gated
        .iter()
        .filter(|step| step.starts_with("mise run "))
        .flat_map(|step| members(step))
        .chain(gated.iter().flat_map(|step| {
            common::graph_groups(step)
                .iter()
                .flat_map(|group| common::group_rows(group))
                .filter_map(|row| row.task)
                .collect::<Vec<_>>()
        }))
        .collect();
    let engine = "cargo run --quiet -p batten -- ";
    let narrow_lane = |check: &str| {
        check.strip_prefix("mise run ").is_some_and(|task| {
            common::task_body(task)
                .contains("cargo nextest run -p batten --no-tests=fail --test it ")
        })
    };
    let suite_runs_whole = !suite_skips.iter().any(|skipped| skipped == "test");
    for (name, (_, check)) in &hk {
        let tiers: Vec<&str> = [
            ("ci:quick", quick.contains(name.as_str())),
            ("ci:checks", !checks_skips.contains(name)),
            ("verify:ci-suite", !suite_skips.contains(name)),
        ]
        .into_iter()
        .filter_map(|(tier, runs)| runs.then_some(tier))
        .collect();
        assert!(tiers.len() <= 1, "`{name}` runs in {tiers:?}: once per lap");
        if tiers.is_empty() {
            let run_by_an_entry = check
                .strip_prefix("mise run ")
                .is_some_and(|task| elsewhere.iter().any(|member| member == task))
                || check.strip_prefix(engine).is_some_and(|words| {
                    gated.iter().any(|step| {
                        step.contains(words)
                            || common::graph_groups(step).iter().any(|group| {
                                common::group_rows(group)
                                    .iter()
                                    .any(|row| row.run.join(" ").ends_with(words))
                            })
                    })
                })
                // A tier entry whose task wraps the check in its own keyed step:
                // `verify:mutant-changed` is `step run mutant-changed -- mise run
                // mutant:changed`.
                || elsewhere.iter().any(|member| {
                    common::task_body(member)
                        .lines()
                        .any(|line| line.contains(" step run ") && line.ends_with(&format!(" -- {check}")))
                });
            assert!(
                run_by_an_entry || (narrow_lane(check) && suite_runs_whole),
                "`{name}` (`{check}`) runs in no tier and nowhere else in the lap"
            );
        }
    }
    assert!(
        !suite_skips.iter().any(|skipped| skipped == "test"),
        "tier 3's suite runs `test`"
    );
    assert!(
        suite_skips
            .iter()
            .any(|skipped| skipped == "mutant:changed")
            && elsewhere
                .iter()
                .any(|member| member == "verify:mutant-changed"),
        "tier 3 runs `mutant:changed` beside the traced suite, as its own entry"
    );
}

/// NO TRACED STEP REACHES A MUTANT SWEEP (CLOUD-2789). `ci-suite` traces its
/// command with `strace -f`, and its command was `mise run ci`, whose `hk check`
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
    let table: toml::Value = toml::from_str(
        &std::fs::read_to_string(common::committed_config_file("verify_chain"))
            .expect("the committed authority"),
    )
    .expect("the committed authority parses");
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
    let rows: std::collections::BTreeMap<&str, bool> = table["step"]
        .as_array()
        .expect("a step table")
        .iter()
        .filter_map(|row| Some((row.get("id")?.as_str()?, untraced(row))))
        .collect();
    assert_eq!(
        rows.get("mutant-changed"),
        Some(&true),
        "the mutant tier's own row is declared untraced"
    );
    let manifest: toml::Value = toml::from_str(
        &std::fs::read_to_string(common::at_root("mise.toml")).expect("the task manifest"),
    )
    .expect("mise.toml parses as TOML");
    let mutant_steps: Vec<String> = hk_check_steps()
        .into_iter()
        .filter(|(_, (_, check))| check.contains("mutant:"))
        .map(|(name, _)| name)
        .collect();
    assert!(
        mutant_steps.iter().any(|name| name == "mutant:changed"),
        "the case reads the committed `check` hook: {mutant_steps:?}"
    );
    let mut traced_wrappers = 0;
    for (name, task) in manifest["tasks"].as_table().expect("a task table") {
        // A task of `depends` alone has no body to wrap a step in.
        if task.get("run").is_none() {
            continue;
        }
        for line in common::task_body(name).lines() {
            // From `step run` on: the rendered engine is itself `cargo run ... --`.
            let Some((id, command)) = line
                .split_once(" step run ")
                .and_then(|(_, rest)| rest.split_once(" -- "))
                .and_then(|(head, command)| Some((head.split_whitespace().next()?, command)))
            else {
                continue;
            };
            if rows.get(id) != Some(&false) {
                continue;
            }
            traced_wrappers += 1;
            assert!(
                !command.contains("mutant"),
                "`{name}` traces `{command}` through row `{id}`, which runs a mutant sweep"
            );
            let runs_hk = ["mise run ci", "mise run hooks", "hk check"]
                .iter()
                .any(|spelling| {
                    command.trim() == *spelling || command.contains(&format!("{spelling} "))
                });
            if runs_hk {
                let skips = env_of(name, "HK_SKIP_STEPS");
                for step in &mutant_steps {
                    assert!(
                        skips.split(',').any(|skipped| skipped.trim() == step),
                        "`{name}` traces `{command}` through row `{id}` and its `hk check` runs `{step}`: carve it out with `HK_SKIP_STEPS`"
                    );
                }
            }
        }
    }
    assert!(
        traced_wrappers > 0,
        "the case found the traced steps at all"
    );
}

/// THE RETIRED BODY'S ORDER, which the old suite pinned by behaviour and by text:
/// the toolchain first, then the claim receipt (a question cheaper than any below it),
/// then linearity (a branch that is behind laps regardless, so the gate set is
/// not paid for first), and the gate set last.
#[test]
fn the_steps_run_in_the_retired_order() {
    let verify = steps("verify");
    let toolchain = step_at(&verify, "toolchain-check");
    let claim = step_at(&verify, "receipt status claim");
    let linear = step_at(&verify, "linear-check");
    let gated = step_at(&verify, "verify:gated");
    assert!(toolchain < claim, "{verify:?}");
    assert!(claim < linear, "{verify:?}");
    assert!(linear < gated, "{verify:?}");
    assert_eq!(gated, verify.len() - 1, "the gate set is the last question");
}

/// THE CLAIM IS ANY ONE OF THE THREE KINDS, asked of the engine in one step.
#[test]
fn the_claim_step_asks_every_kind_by_branch() {
    let verify = steps("verify");
    let claim = &verify[step_at(&verify, "receipt status claim")];
    for kind in ["--or bot", "--or carry", "--key branch"] {
        assert!(claim.contains(kind), "the claim step asks {kind}: {claim}");
    }
}

/// THE RECEIPT IS WRITTEN LAST, and only past every gate — so a refused step
/// leaves none. The tree is asked clean before anything is decided about the
/// commit (CLOUD-277).
#[test]
fn the_receipt_is_the_last_step() {
    let gated = lap();
    let receipt = step_at(&gated, "receipt record verify");
    assert_eq!(receipt, gated.len() - 1, "{gated:?}");
    // THE FIRST STEP IS A GRAPH WHOSE ONE ROOT IS `tree-clean` (CLOUD-2785):
    // every other row of the group waits on it, so nothing in the group is
    // decided over a dirty tree.
    let first = common::graph_groups(&gated[0])
        .first()
        .map(|group| common::group_rows(group))
        .unwrap_or_default();
    let roots: Vec<_> = first
        .iter()
        .filter(|row| row.depends_on.is_empty())
        .map(|row| row.task.clone())
        .collect();
    assert_eq!(
        roots,
        [Some("tree-clean".to_owned())],
        "{gated:?}: {first:?}"
    );
    assert!(
        depends_of("verify:gated")
            .iter()
            .any(|entry| entry == "tree-clean"),
        "and the cheap end stays in `depends` (CLOUD-277)"
    );
}

/// THE PERF GATE MEASURES ALONE (CLOUD-2283): it is the last gate before the
/// receipt, so every other body step has exited when it starts, and it is not a
/// `depends` entry, which mise would run beside the rest of the fan. Only the
/// coverage read (CLOUD-2788) sits between it and the receipt: it reads the pass
/// records, `perf-gate`'s among them, so it must follow, and it runs nothing.
///
/// It is a run entry of its own after the graph and the suite tier (CLOUD-2789),
/// so it still starts alone.
#[test]
fn the_perf_gate_runs_alone_and_last_before_the_receipt() {
    let gated = lap();
    let graph = step_at(&gated, "step graph run");
    let perf = step_at(&gated, "mise run perf-gate");
    let cover = step_at(&gated, "step cover");
    assert!(graph < perf, "{gated:?}");
    assert_eq!(perf, gated.len() - 3, "{gated:?}");
    assert_eq!(gated[perf], "mise run perf-gate", "perf-gate runs alone");
    assert_eq!(cover, gated.len() - 2, "{gated:?}");
    assert!(
        !depends_of("verify:gated")
            .iter()
            .any(|entry| entry.contains("perf")),
        "{:?}",
        depends_of("verify:gated")
    );
}

/// AN UNCHANGED INPUT IS NOT RE-DERIVED (the CLOUD-2253 residue): each of these
/// tasks runs its statement through `step run <id>`, and `<id>` is a row in the
/// committed step table. A wrapper naming no row would key nothing and always
/// run, and a row no task names would be dead, so the case pins both halves.
#[test]
fn the_receipted_tasks_name_their_own_step_rows() {
    let table: toml::Value =
        toml::from_str(&common::committed_config()).expect("the committed authority parses");
    let rows: Vec<&str> = table
        .get("step")
        .and_then(toml::Value::as_array)
        .expect("a step table")
        .iter()
        .filter_map(|row| row.get("id").and_then(toml::Value::as_str))
        .collect();
    for (name, id) in [
        ("verify:test-replay", "test-replay"),
        ("test:reference-coverage", "test:reference-coverage"),
        ("test:skill-contract", "test:skill-contract"),
        ("test:config-schema", "test:config-schema"),
        ("hk-drift", "hk-drift"),
    ] {
        let run = steps(name);
        assert_eq!(run.len(), 1, "{name}: {run:?}");
        assert!(
            run[0].contains(&format!("step run {id} ")),
            "{name}: {run:?}"
        );
        assert!(rows.contains(&id), "{id} has a [[step]] row: {rows:?}");
    }
    // The replay keys the base it was handed, not only the default trunk's: the
    // task replays against `TEST_REPLAY_BASE`, and the row keys the merge base
    // of the same override in-process (`step base --ref-env`, CLOUD-2787).
    assert!(
        steps("verify:test-replay")[0].contains("--base {{env.TEST_REPLAY_BASE}}"),
        "{:?}",
        steps("verify:test-replay")
    );
    assert!(
        env_of("verify:test-replay", "TEST_REPLAY_BASE").contains("BATTEN_SPEC_BASE"),
        "the task's base is the override the row keys"
    );
    let replay_tools = table["step"]
        .as_array()
        .and_then(|rows| {
            rows.iter()
                .find(|row| row.get("id").and_then(toml::Value::as_str) == Some("test-replay"))
        })
        .and_then(|row| row.get("tools"))
        .map(toml::Value::to_string)
        .unwrap_or_default();
    assert!(
        replay_tools.contains(r#""step", "base""#)
            && replay_tools.contains(r#""--ref-env", "BATTEN_SPEC_BASE""#),
        "the test-replay row keys its base through `step base --ref-env`: {replay_tools}"
    );
}

/// NO RECLAIM STEP IN THE LAP (CLOUD-2198): the run-wide watcher collects while
/// the lap runs, so neither verify task opens or closes a prune lap, and the
/// lap's marker is exported to nothing.
#[test]
fn the_lap_carries_no_reclaim_step() {
    for name in ["verify", "verify:gated"] {
        let found = steps(name);
        assert!(
            !found.iter().any(|step| step.contains("target-prune")),
            "{name}: {found:?}"
        );
        assert!(
            task(name)
                .get("env")
                .and_then(|env| env.get("BATTEN_PRUNE_LAP_OPEN"))
                .is_none(),
            "{name} exports no lap marker"
        );
    }
}

/// THE LAP'S OWN RANGE AND BASE (CLOUD-1702): the speculative base when `land`
/// published one, `origin/main` otherwise — and only for the two gates that read
/// them, so no other step inherits a `BASE_SHA` it never saw before.
#[test]
fn the_commit_range_and_the_trusted_base_are_the_laps_own() {
    let base = "{{ get_env(name='BATTEN_SPEC_BASE', default='origin/main') }}";
    assert_eq!(env_of("verify:commit-lint", "BASE_SHA"), base);
    assert_eq!(env_of("verify:commit-lint", "HEAD_SHA"), "HEAD");
    assert_eq!(env_of("verify:config-lint", "CONFIG_LINT_BASE"), base);
    assert_eq!(
        steps("verify:commit-lint"),
        vec!["mise run commit-lint".to_owned()]
    );
    assert_eq!(
        steps("verify:config-lint"),
        vec!["mise run config-lint".to_owned()]
    );
    // THE GATE SET EXPORTS NO RANGE OR BASE TO EVERY STEP: its `env` is the
    // engine it built (CLOUD-2924) and nothing else, so no `BASE_SHA`,
    // `HEAD_SHA` or `CONFIG_LINT_BASE` reaches every step. The dist leg's
    // profile is `dist:lap`'s own.
    let verify_gated = task("verify:gated");
    let keys: Vec<&str> = verify_gated
        .get("env")
        .and_then(toml::Value::as_table)
        .map(|env| env.keys().map(String::as_str).collect())
        .unwrap_or_default();
    assert_eq!(
        keys,
        ["BATTEN_BIN"],
        "the gate set itself exports nothing a step did not see before but the engine"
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

/// THE GATE SET RUNS THE ENGINE IT BUILT FIRST (CLOUD-2924): `tree-clean`,
/// which opens `verify:gated`'s `depends`, itself depends on `build:debug`, so
/// the binary exists before any `{{vars.batten}}` runs; the body opens with
/// `tree-clean`'s own check through that var (CLOUD-2789), so the lap builds
/// once; `BATTEN_BIN` names that binary; and the build is pinned to that
/// directory. So every `step run` a tier reaches renders `{{vars.batten}}` to
/// this tree's engine rather than a `cargo run` per step, whatever
/// `BATTEN_BIN` the caller of `verify` set or left unset, and `tree-clean`
/// still runs the engine `land` hands its gate.
#[test]
fn the_gate_set_runs_the_engine_it_built_first() {
    assert_eq!(depends_of("verify:gated"), ["tree-clean"]);
    let first = common::graph_groups(&lap()[0])
        .first()
        .map(|group| common::group_rows(group))
        .unwrap_or_default();
    assert!(
        first
            .iter()
            .any(|row| row.depends_on.is_empty() && row.task.as_deref() == Some("tree-clean")),
        "the body opens with the graph whose root is tree-clean: {first:?}"
    );
    assert_eq!(
        depends_of("tree-clean"),
        ["build:debug"],
        "the engine is built before tree-clean, the first entry, runs it"
    );
    assert!(
        common::task_block_template("tree-clean")
            .expect("tree-clean is a declared task")
            .lines()
            .any(|line| line == r#"run = "{{vars.batten}} receipt clean""#),
        "tree-clean runs the engine through its var, so `land`'s gate engine reaches it"
    );
    let target = env_of("build:debug", "CARGO_TARGET_DIR");
    assert_eq!(
        env_of("verify:gated", "BATTEN_BIN"),
        format!("{target}/debug/batten"),
        "BATTEN_BIN names the binary build:debug writes"
    );
    assert_eq!(
        target, "{{ get_env(name='CARGO_TARGET_DIR', default=config_root ~ '/target') }}",
        "the build is pinned to the target dir BATTEN_BIN is built from"
    );
    assert_eq!(
        steps("build:debug"),
        ["cargo build --quiet -p batten --bin batten"],
        "the dev-profile build of the one batten binary"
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
