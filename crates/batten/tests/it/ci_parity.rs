//! `policy/ci-parity.rego` decides over the compiled engine (CLOUD-1161).
//!
//! # Why this tier
//!
//! The module's own `test_` cases hand themselves a `documents` object, so they
//! are green over a shape the engine may never build — the hazard
//! `rules/policy-modules.md` names, and the reason both of its measured
//! instances were found by adding this tier rather than by reading.
//!
//! This row reads FOUR document formats at once — YAML workflows, the TOML
//! manifest, a TOML release config and a JSON5 bot config — plus the `lines`
//! fact over two shell programs and `tracked` for a file that must be ABSENT.
//! Whether every one of those resolves, and resolves to the shape the predicates
//! expect, is exactly what a `with input as` case cannot answer, because it
//! fabricates the very structure in question.
//!
//! # The case that carries the most
//!
//! `this_repository_is_clean_today` runs the row over this checkout. Every
//! fixture below is a shape somebody wrote to fail; that one is the shape that
//! has to keep passing, and it is what says the roster still names exactly the
//! pull-request jobs, the release PR still opens as a draft, the retired second
//! bot has not come back, the surviving one still carries its five bounds, and
//! the fan-in is still wired end to end.
//!
//! # What this row does NOT decide
//!
//! What a run COSTS — the draft guard, superseding, the concurrency group, the
//! ready subscription — is the `ci-hygiene` preset's, because it is true of the
//! practice rather than of this repository. `crates/batten/tests/it/ci_hygiene.rs`
//! is that half's tier.
//!
//! Whether the foreign-runner cargo invocation still matches the task's own is
//! this row's, as `cargo spelling wrong`. It reads
//! `test:cargo`'s body out of the manifest rather than out of `mise tasks info`,
//! which no policy module can spawn for — and the two are the same bytes only
//! while that task carries no template. `task read unread` is the arm
//! that surfaces the day they stop being.

//! # RETIREMENT LEDGER, PER PATH — what `shell retire partial` reads
//!
//! CLOUD-1161. `ci-local-parity` was 54.6s and 1093 lines holding 40 predicates.
//! The generic half is the `ci-hygiene` preset, the consumer half is
//! `policy/ci-parity.rego`. The predicate that reads `test:cargo`'s own cargo
//! invocation is there too, reading the manifest directly, with the bound on
//! that reading stated above.

// carried: mise-tasks/ci-local-parity.sh policy/ci-parity.rego crates/batten/tests/it/ci_parity.rs crates/batten/tests/it/ci_hygiene.rs
// carried: tests/ci-local-parity.bats policy/ci-parity.rego crates/batten/tests/it/ci_parity.rs crates/batten/tests/it/ci_hygiene.rs

//! # RETIREMENT LEDGER — `tests/ci-local-parity.bats`, 101 cases
//!
//! CARRIED — the same assertion, in a new home.

// carried: "a draft-gated, self-superseding workflow running a verify task passes" crates/batten/tests/it/ci_hygiene.rs
// carried: "a job with no draft guard is refused, and named" crates/batten/tests/it/ci_hygiene.rs
// carried: "a workflow that does not supersede its own runs is refused" crates/batten/tests/it/ci_hygiene.rs
// carried: "a task CI runs that verify does not is refused" crates/batten/tests/it/ci_parity.rs
// carried: "a workflow not triggered by pull_request is out of scope for the landing-path properties" crates/batten/tests/it/ci_parity.rs
// carried: "a pull_request job missing from CI_REQUIRED_CHECKS is refused" crates/batten/tests/it/ci_parity.rs
// carried: "a required name matching no job is refused" crates/batten/tests/it/ci_parity.rs
// carried: "a matrix leg matches on its base name" crates/batten/tests/it/ci_parity.rs
// carried: "a manifest with no required set at all is a failure, not a pass" crates/batten/tests/it/ci_parity.rs
// carried: "a release config that does not open the release PR as a draft is refused" crates/batten/tests/it/ci_parity.rs
// carried: "a release config set to something other than true is refused" crates/batten/tests/it/ci_parity.rs
// carried: "a fan-in that enumerates only some of its needs is refused, and the omission named" crates/batten/tests/it/ci_hygiene.rs
// carried: "a fan-in asserting over needs.* passes, and stays passing when a leg is added" crates/batten/tests/it/ci_hygiene.rs
// carried: "an unquoted # that swallows an interpolation is refused, and named" crates/batten/tests/it/ci_hygiene.rs
// carried: "the same value quoted passes — the repair must not be refused" crates/batten/tests/it/ci_hygiene.rs
// carried: "a whole-line comment mentioning an interpolation passes" crates/batten/tests/it/ci_hygiene.rs
// carried: "a trailing comment with no interpolation after it passes" crates/batten/tests/it/ci_hygiene.rs
// carried: "a foreign-runner job that runs nothing is not a second spelling" crates/batten/tests/it/ci_parity.rs
// carried: "a cache-warm compile with no cache-hit guard is refused" crates/batten/tests/it/ci_hygiene.rs
// carried: "a guard naming a step id that does not exist is refused" crates/batten/tests/it/ci_hygiene.rs
// carried: "a guarded cache-warm compile passes" crates/batten/tests/it/ci_hygiene.rs
// carried: "the no-run exemption cannot be used to escape the property" crates/batten/tests/it/ci_parity.rs
// carried: "this repository's real workflows pass" crates/batten/tests/it/ci_hygiene.rs
// carried: "a job that starts without asking the landing lease is refused, and named" crates/batten/tests/it/ci_parity.rs
// carried: "the precondition must be FIRST — a job that asks after installing has already spent" crates/batten/tests/it/ci_parity.rs
// carried: "a fan-in is exempt, because it cannot start before its dependencies" crates/batten/tests/it/ci_parity.rs
// carried: "a scheduled workflow with no concurrency group is refused, and named" crates/batten/tests/it/ci_hygiene.rs
// carried: "a scheduled workflow that declares one passes, with cancel-in-progress false" crates/batten/tests/it/ci_hygiene.rs
// carried: "two workflows sharing a cron expression are refused, and both named" crates/batten/tests/it/ci_hygiene.rs
// carried: "a staggered pair passes" crates/batten/tests/it/ci_hygiene.rs
// carried: "an every-30-minutes schedule beside a weekly slot is not a collision" crates/batten/tests/it/ci_hygiene.rs
// carried: "a workflow_run job filtering on head_branch with no trigger filter is refused" crates/batten/tests/it/ci_hygiene.rs
// carried: "the same workflow with a trigger-level branches filter passes" crates/batten/tests/it/ci_hygiene.rs
// carried: "a workflow_run workflow with no branch condition at all is not asked for a filter" crates/batten/tests/it/ci_hygiene.rs
// carried: "no dependabot config is the passing state — the bot is retired (CLOUD-660)" crates/batten/tests/it/ci_parity.rs
// carried: "a dependabot config that comes back is refused, and named" crates/batten/tests/it/ci_parity.rs
// carried: "an empty dependabot config is still a config — presence is the predicate" crates/batten/tests/it/ci_parity.rs
// carried: "a renovate config carrying all five keys passes" crates/batten/tests/it/ci_parity.rs
// carried: "each of the five keys missing is refused, and named" crates/batten/tests/it/ci_parity.rs
// carried: "REVERTING rebaseWhen TO never IS REFUSED, because that is the regression (CLOUD-692)" crates/batten/tests/it/ci_parity.rs
// carried: "a key present with a value that is not the fix is the same defect" crates/batten/tests/it/ci_parity.rs
// carried: "all three ecosystems named in the one config passes" crates/batten/tests/it/ci_parity.rs
// carried: "an ecosystem missing from enabledManagers is refused, and named" crates/batten/tests/it/ci_parity.rs
// carried: "mise IS judged now — the one bot can read that file, so its absence is a drift" crates/batten/tests/it/ci_parity.rs
// carried: "a bot prefix with no workflow scoped to it is refused, and named" crates/batten/tests/it/ci_parity.rs
// carried: "a trigger-level branches filter is what satisfies it" crates/batten/tests/it/ci_parity.rs
// carried: "A JOB CONDITION IS NOT A SCOPE, which is property 10's finding reused" crates/batten/tests/it/ci_parity.rs
// carried: "the prefix is read from the config that owns it, not assumed" crates/batten/tests/it/ci_parity.rs
// carried: "a lane whose config is absent is not asked for a watcher" crates/batten/tests/it/ci_parity.rs
// carried: "a trigger no job condition admits is refused, and named" crates/batten/tests/it/ci_hygiene.rs
// carried: "the same workflow admitting both triggers passes" crates/batten/tests/it/ci_hygiene.rs
// carried: "workflow_run is admitted by reading its payload, not only by naming the event" crates/batten/tests/it/ci_hygiene.rs
// carried: "a job condition that mentions no event admits everything, so nothing is judged" crates/batten/tests/it/ci_hygiene.rs
// carried: "a workflow reading check-runs without checks-green is refused" crates/batten/tests/it/ci_parity.rs
// carried: "the same workflow deciding through checks-green passes" crates/batten/tests/it/ci_parity.rs
// carried: "a workflow that never reads check status is not asked for the predicate" crates/batten/tests/it/ci_parity.rs
// carried: "a Windows job may run a task verify does not — there is no local Windows to have caught it" crates/batten/tests/it/ci_parity.rs
// carried: "a macOS job is exempt on the same reasoning" crates/batten/tests/it/ci_parity.rs
// carried: "the identical step on a Linux runner is still refused" crates/batten/tests/it/ci_parity.rs
// carried: "a job declaring no runs-on is judged, not exempted" crates/batten/tests/it/ci_parity.rs
// carried: "an unclassified runner label is judged — the exemption is foreign labels, not non-Linux ones" crates/batten/tests/it/ci_parity.rs
// carried: "a Windows job running a task verify DOES run is still fine" crates/batten/tests/it/ci_parity.rs
// carried: "the exemption is per job, so a Linux job beside a Windows one is still judged" crates/batten/tests/it/ci_parity.rs
// carried: "a commit type inside packageRules passes" crates/batten/tests/it/ci_parity.rs
// carried: "no commit type anywhere is refused" crates/batten/tests/it/ci_parity.rs
// carried: "THE MEASURED DEFECT: a top-level commit type is refused, because a preset outranks it" crates/batten/tests/it/ci_parity.rs
// carried: "a config with no packageRules at all is refused, and says why" crates/batten/tests/it/ci_parity.rs
// carried: "a foreign-runner command matching the task passes" crates/batten/tests/it/ci_parity.rs
// carried: "a task that gained a flag the foreign runner did not is refused, and names both" crates/batten/tests/it/ci_parity.rs
// carried: "a foreign runner whose command drifted from the task is refused the same way" crates/batten/tests/it/ci_parity.rs
// carried: "a tree with no foreign-runner cargo job is refused, not passed" crates/batten/tests/it/ci_parity.rs
// carried: "a task yielding no cargo invocation is refused, not passed" crates/batten/tests/it/ci_parity.rs
// carried: "an anchored comment trigger that also reads draft state passes" crates/batten/tests/it/ci_hygiene.rs
// carried: "CLOUD-853: an UNANCHORED comment trigger is refused, because prose naming the token fires it" crates/batten/tests/it/ci_hygiene.rs
// carried: "CLOUD-853: a comment-triggered merge that never reads draft state is refused" crates/batten/tests/it/ci_hygiene.rs
// carried: "a comment-triggered workflow that does NOT merge is not asked the draft question" crates/batten/tests/it/ci_hygiene.rs
// carried: "a manifest with no CI_FANIN_CHECK is refused" crates/batten/tests/it/ci_parity.rs
// carried: "a manifest with no CI_FANIN_WORKFLOW is refused" crates/batten/tests/it/ci_parity.rs
// carried: "a fan-in that is not in the required roster is refused" crates/batten/tests/it/ci_parity.rs
// carried: "a fan-in workflow that is not a file is refused" crates/batten/tests/it/ci_parity.rs
// carried: "a fan-in workflow that declares no job of that name is refused" crates/batten/tests/it/ci_parity.rs
// carried: "an abandon task that restates the path instead of reading it is refused" crates/batten/tests/it/ci_parity.rs
// carried: "a missing abandon task is refused rather than passed" crates/batten/tests/it/ci_parity.rs
// carried: "THE ANTI-VACUITY TERM: a lander that never calls the abandon is refused" crates/batten/tests/it/ci_parity.rs
// carried: "a missing lander is refused rather than passed" crates/batten/tests/it/ci_parity.rs

//!
//! SUBSUMED — a more general property covers it now. Every one of these is
//! the PARSE doing the work: a comment does not survive into a parsed document,
//! and a parsed value is one shape whatever its source formatting, so a class the
//! shell had to exclude by hand cannot arise here at all.

// subsumed: "a task named only in a comment is not read as spend" crates/batten/tests/it/ci_parity.rs the reading is bounded to `run:` scalars and a YAML comment does not survive the parse, so prose cannot be read as spend by construction rather than by exclusion
// subsumed: "a multi-line run block is read too" crates/batten/tests/it/ci_parity.rs a parsed `run:` scalar carries its whole body whatever the block style, so the folded and literal forms are one shape rather than two
// subsumed: "a cron named only in a comment is not read as a schedule" crates/batten/tests/it/ci_hygiene.rs a YAML comment does not survive the parse at all, so the false-positive class this excluded by hand cannot arise over a parsed document
// subsumed: "a key named only in a comment does not satisfy the property" crates/batten/tests/it/ci_parity.rs a JSON5 comment does not survive the parse, so a key named in prose cannot answer for one that is set
// subsumed: "a manager list broken across lines reads the same as one on a single line" crates/batten/tests/it/ci_parity.rs a parsed array is one value whatever the source formatting, so a formatter's line choice cannot change the verdict by construction
// subsumed: "the endpoint named only in a comment does not demand the predicate" crates/batten/tests/it/ci_parity.rs comments do not survive the parse, so the endpoint named in prose cannot demand the predicate

//!
//! CHANGED — behaviour that diverges deliberately, each with its reason.

// changed: "the concurrency property judges every workflow, not only the pull_request ones" crates/batten/tests/it/ci_hygiene.rs it judges every workflow whose runs answer about ONE SUBJECT — pull_request, issue_comment, workflow_run and schedule — and no longer a push-only workflow, whose runs are each keyed to a different commit and are therefore two subjects rather than two answers. Every measured instance of the original defect is inside the narrowed set; what it gives up is a preset that refuses an ordinary minimal repository, which this tree's own shipped-config canary in tests/prebuilt-lint.bats is what surfaced
// changed: "a required check whose workflow cannot see ready_for_review is refused" crates/batten/tests/it/ci_hygiene.rs the preset scopes it to a workflow that DRAFT-GATES rather than to one producing a required check: a roster is a consumer fact and cannot live in a vendored preset (rule 1). Same condition read from the workflow itself, since a job that skips on a draft is one whose verdict can only arrive on the ready event
// changed: "a workflow producing no required check may omit ready_for_review" crates/batten/tests/it/ci_hygiene.rs the exemption is now 'does not draft-gate' rather than 'produces no required check', for the same rule-1 reason; a workflow whose jobs run on drafts has no skipped run to supersede
// changed: "finding no pull_request workflow at all is a failure, not a pass" crates/batten/tests/it/ci_parity.rs the engine distinguishes could-not-look from not-applicable through `input.tree.missing`, so an unreadable workflow raises workflow read unread while a tree that genuinely runs no such workflow is not-applicable. The shell had one channel for both and had to refuse the empty case to avoid a vacuous pass
// changed: "a missing release config is a failure, not a pass" crates/batten/tests/it/ci_parity.rs a consumer with no release automation is not-applicable rather than refused; the row's `sources` declares the file, so a declared-but-unparseable one raises the could-not-look verdict instead
// changed: "an empty workflow directory is refused rather than silently green" crates/batten/tests/it/ci_parity.rs the anti-vacuity term moved from the gate's own counter to the rule guards: each rule stands down on a tree carrying no workflow, and the compiled-binary tier's `this_repository_is_clean_today` is what proves the rules are not vacuous over the real tree
// changed: "a missing renovate config is a failure, not a pass" crates/batten/tests/it/ci_parity.rs same as the release config: absent is not-applicable and unparseable is loud, which is the distinction the shell could not draw

//!
//! WITHDRAWN — nothing replaced these, because nothing should. All three assert
//! the retired program's own success-line output. A policy module emits findings
//! and says nothing on success (house style §6), so there is no summary line for
//! a successor to carry.

// withdrawn: "the success line reports the lease gate, so a silent skip is visible" the property is about the retired program's own stdout summary line. A policy module emits findings and says nothing on success (house style §6), so there is no summary line to assert and nothing replaced it. The visibility it bought is now the rule's own `governed` guard plus the compiled-binary tier, which fail loudly rather than reporting a count
// withdrawn: "the success line reports how many workflows were judged for concurrency" same: a count in a success line is the shell gate's shape, and a module that says nothing on success has none. Anti-vacuity is carried by `this_repository_is_clean_today` over the real workflow set instead of by a printed number
// withdrawn: "the success line reports the fan-in pairing, so a silent skip is visible" same: the fan-in clauses now fail loudly per clause rather than reporting a pairing on success, and the anti-vacuity term is the lander-never-calls-abandon refusal rather than a line of output

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::fs;
use std::path::{Path, PathBuf};

use batten::config_model::Rule;
use batten::rules;

/// The row as `batten.toml` declares it, deserialized rather than
/// struct-literalled: `Rule` carries `deny_unknown_fields`, so this goes through
/// the same column census a consumer's config does.
fn row() -> Rule {
    batten_facts::json::from_value(batten_facts::json::json!({
        "id": "job check other",
        "kind": "policy",
        "scope": "tree",
        "sources": [
            ".github/workflows/*.yml",
            "mise.toml",
            "release-plz.toml",
            "renovate.json5",
            // The engine pin, read for the one pin the freeze exempts: a source
            // pin (`freeze_runnable`).
            "batten.toml",
        ],
        "line_sources": [
            ".github/workflows/*.yml",
            "crates/batten/src/lib.rs",
            "hk.pkl",
        ],
        "module": "policy/ci-parity.rego",
        "severity": "deny",
    }))
    .expect("the row batten.toml declares")
}

/// The COMMITTED module, copied in rather than restated: an inline copy would
/// drift from the shipped one and pass while the real gate was broken.
fn install_module(root: &Path) {
    let source = common::at_root("policy/ci-parity.rego")
        .canonicalize()
        .expect("the committed module is where the row says it is");
    fs::create_dir_all(root.join("policy")).expect("scratch policy dir");
    fs::copy(source, root.join("policy/ci-parity.rego")).expect("install committed module");
}

fn findings(root: &Path) -> Vec<(String, Option<usize>)> {
    findings_declared_by(root, root)
}

fn findings_declared_by(root: &Path, vocabulary_root: &Path) -> Vec<(String, Option<usize>)> {
    // A fixture holds this module and no other, so its own tree is the honest
    // vocabulary. The real checkout is not: `verdicts_in` would collect every
    // module's tokens while only this row is loaded, and registry equality runs
    // in BOTH directions — the load is refused for the tokens nothing here emits.
    let verdicts = common::verdicts_in(vocabulary_root);
    // The one `[[pattern]]` row this module reads, declared here as the config
    // declares it. An inline regex in the module is refused at LOAD, so the row
    // has to exist for the bundle to compile at all — which is the registry
    // doing its job rather than a fixture detail.
    // The COMMITTED `[[pattern]]` rows, so a fixture cannot pass over a regex
    // the real gate does not carry (`mise-run-task`, `ci-discriminator-read`).
    let patterns = common::committed_patterns();
    rules::run_static_over(
        &batten::loader::config::ParseCache::off(),
        &[row()],
        &[],
        batten::policy::Vocabulary {
            patterns: &patterns,
            verdicts: &verdicts,
            words: None,
            recorders: &[],
            registers: &[],
            traversals: &[],
            records: &[],
        },
        root,
        common::on_the_cached_program(),
    )
    .expect("the read surface runs a policy row")
    .findings
    .into_iter()
    .map(|finding| (finding.path, finding.line))
    .collect()
}

/// The VERDICT TOKENS a run raises, which `findings` above cannot carry.
///
/// `Violation` holds the token and a `Finding` does not — by the time one exists
/// it is gone (CLOUD-1120) — so the class arrives on `Scan::classes`, keyed by
/// fingerprint. Asserting on paths instead would not discriminate here: every
/// case below is a different token over the SAME file, and `--no-run` in
/// particular has to show one token firing while another does not. A test that
/// only asked "is anything refused" would pass on any unrelated finding a
/// fixture edit introduced.
fn verdicts_raised(root: &Path) -> Vec<String> {
    let verdicts = common::verdicts_in(root);
    // The COMMITTED `[[pattern]]` rows, so a fixture cannot pass over a regex
    // the real gate does not carry (`mise-run-task`, `ci-discriminator-read`).
    let patterns = common::committed_patterns();
    let mut raised: Vec<String> = rules::run_static_over(
        &batten::loader::config::ParseCache::off(),
        &[row()],
        &[],
        batten::policy::Vocabulary {
            patterns: &patterns,
            verdicts: &verdicts,
            words: None,
            recorders: &[],
            registers: &[],
            traversals: &[],
            records: &[],
        },
        root,
        common::on_the_cached_program(),
    )
    .expect("the read surface runs a policy row")
    .classes
    .into_values()
    .collect();
    raised.sort();
    raised
}

// ---------------------------------------------------------------------------
// A sound fixture tree, assembled from the shipped shapes rather than copied.
// ---------------------------------------------------------------------------

const WORKFLOW: &str = r#"
name: CI
on:
  pull_request:
    types: [opened, ready_for_review]
jobs:
  ci:
    name: ci
    runs-on: ubuntu-latest
    steps:
      - name: Landing lease precondition
        run: |
          "$RUNNER_TEMP/batten-bin/batten" lease guard \
            "$LEASE_HEAD_SHA" "$LEASE_HEAD_REF" "$LEASE_RUN_ID" || exit 0
      - run: mise run lint
      - run: mise exec -- cargo nextest run --workspace
  musl:
    name: musl
    runs-on: ubuntu-latest
    steps:
      - name: Landing lease precondition
        run: |
          "$RUNNER_TEMP/batten-bin/batten" lease guard \
            "$LEASE_HEAD_SHA" "$LEASE_HEAD_REF" "$LEASE_RUN_ID" || exit 0
      - run: mise run test:musl
  final:
    name: final
    if: ${{ always() }}
    runs-on: ubuntu-latest
    needs: [ci]
    steps:
      - run: echo done
"#;

/// The watcher every live bot lane owes, scoped at the trigger.
const LANDER: &str = r"
name: Land
on:
  workflow_run:
    workflows: [CI]
    branches: ['renovate/**', 'release-plz-**']
concurrency:
  group: land
jobs:
  land:
    runs-on: ubuntu-latest
    steps:
      - run: mise run land
";

const MANIFEST: &str = r#"
[env]
CI_REQUIRED_CHECKS = "ci,musl,final"
CI_FANIN_CHECK = "final"
CI_FANIN_WORKFLOW = ".github/workflows/ci.yml"
NEXTEST_PROFILE = "default"
LAP_ONLY_GROUPS = "lap"

# THE TWO LANES THE APPROXIMATION RELATION IS ABOUT, here for the same reason the
# covering pair below is: `approximated_lane` lets a lane verify CANNOT AFFORD to
# run go unnamed when the manifest declares one it can that still names the same
# target triple, and `task admit stale` is the sensor on that claim. A fixture
# declaring neither would report a stale admission over a tree that simply has no
# such lanes, and every case in this file would be judging that finding instead of
# its own subject.
[tasks."cross-check"]
run = "for t in x86_64-pc-windows-gnu x86_64-unknown-linux-musl; do cargo check --target \"$t\"; done"

[tasks."test:musl"]
run = "if ! cargo nextest run --workspace --target x86_64-unknown-linux-musl; then exit 1; fi"

# THE TWO LANES THE COVERING RELATION IS ABOUT, AND THEY ARE A REGRESSION TERM
# RATHER THAN SCENERY. `ci-task-parity` lets a narrowed lane go unnamed when the
# manifest declares a lane that covers it, and `task cover stale` is the sensor
# that the two bodies still stand in that relation. A fixture declaring neither
# reports a stale cover over a tree that simply has no lanes — so every case in
# this file would be judging that finding rather than its own subject. Removing
# these makes the suite answer a different question than the tree does.
[tasks.ci]
depends = ["hooks", "deny"]

[tasks.hooks]
run = "hk check --all"

[tasks."ci:quick"]
run = "hk check --all --profile '!slow'"

[tasks."test:cargo"]
run = """
if ! cargo nextest run --workspace; then exit 1; fi
"""

# `deny` BY NAME, AND IT IS THE REGRESSION TERM RATHER THAN A FILLER TASK
# (measured 2026-09-04). This module was silent over the real tree for as long as
# it bound the manifest to a top-level rule: a top-level rule whose value carries
# a `deny` key at any depth silences the whole module under the engine's
# evaluator, and `mise.toml` declares `[tasks.deny]` for cargo-deny. This fixture
# declared no such task, so every case below was green over a shape that cannot
# trigger it — the suite agreed with the module and neither agreed with the tree.
# Removing this block makes the suite blind again.
[tasks.deny]
run = "cargo deny check"
"#;

const RENOVATE: &str = r#"{
  draftPR: true,
  rebaseWhen: "behind-base-branch",
  prConcurrentLimit: 1,
  minimumReleaseAge: "3 days",
  vulnerabilityAlerts: { enabled: true },
  enabledManagers: ["cargo", "github-actions", "mise"],
  packageRules: [{ semanticCommitType: "ci" }],
}
"#;

/// THE LAP, AS `[land] groups` RUNS IT (CLOUD-3129): one lap-only group whose
/// rows run what the retired `verify` chain ran — `lint`, and its former
/// `depends`, `ci` and `cross-check`.
const LAP: &str = "[land]\ngroups = [\"lap=1\"]\n\n\
    [[step]]\nid = \"lint\"\ngroup = \"lap\"\nrun = [\"mise\", \"run\", \"lint\"]\n\n\
    [[step]]\nid = \"ci\"\ngroup = \"lap\"\nrun = [\"mise\", \"run\", \"ci\"]\n\n\
    [[step]]\nid = \"cross-check\"\ngroup = \"lap\"\nrun = [\"mise\", \"run\", \"cross-check\"]\n";

fn sound(name: &str) -> PathBuf {
    // A REPOSITORY WRITTEN IN PROCESS (CLOUD-2904): the row discovers the
    // fixture as a repository and reads nothing else of git, so the five-file
    // layout `GixRepo::init` writes stands in for a copied template.
    let root = common::scratch(&format!("ci-parity-{name}"));
    common::GixRepo::init(&root);
    common::write(&root, ".github/workflows/ci.yml", WORKFLOW);
    common::write(&root, ".github/workflows/land.yml", LANDER);
    common::write(&root, "mise.toml", MANIFEST);
    common::write(&root, "batten.toml", LAP);
    common::write(&root, "renovate.json5", RENOVATE);
    common::write(&root, "release-plz.toml", "[pr]\npr_draft = true\n");
    // THE COMPENSATION'S OWN SITE, since CLOUD-1148 retired the two shell
    // programs this used to stand in for. Both fan-in clauses read one file
    // now — the site that resolves the declaration and the site that reaches
    // `land::abandon` are the same lines — so the sound fixture carries both.
    //
    // THE DECLARATION SITS AT THE CONSTRUCTOR, which is the binding review of
    // #848 added: `abandon_reads_declaration` no longer accepts the read
    // anywhere in the file, so this fixture is written the way rustfmt renders
    // the real call rather than as one line.
    common::write(
        &root,
        "crates/batten/src/lib.rs",
        "let fanin = land::FanIn::from_workflow_path(\n\
        \x20   std::env::var(\"CI_FANIN_WORKFLOW\").ok().unwrap_or_default(),\n\
         );\n\
         let report = land::abandon(&repo, &sha, &fanin);\n",
    );
    install_module(&root);
    root
}

// ---------------------------------------------------------------------------
// The tree this row actually defends.
// ---------------------------------------------------------------------------

/// THE WHOLE REPOSITORY, JUDGED ONCE PER VERIFY (CLOUD-2904): this case
/// parses every Rust source the census reads (23B instructions, 2.9 s), which
/// no per-case 10 ms budget holds. The `tree-gates` step runs it, as it runs
/// every `over_the_tree` case, so the real tree is still judged on every
/// verify. The row's logic is held per case by the fixture cases above.
mod over_the_tree {
    use super::*;

    #[test]
    #[ignore = "whole-tree: the `tree-gates` step runs it at verify (CLOUD-2904)"]
    fn this_repository_is_clean_today() {
        let root = common::at_root(".")
            .canonicalize()
            .expect("this checkout is where the manifest says it is");
        // The vocabulary comes from a directory holding only this module, for the
        // reason `findings_declared_by` states; the scratch name is this case's own,
        // because nextest runs each case in its own process and a shared name is a
        // wipe under another process's read.
        let only = common::scratch_repo("ci-parity-vocabulary-real-tree");
        install_module(&only);
        // THE CHECKED LOAD, as before CLOUD-2904's cached-program helpers: over the
        // real tree this case also proves the committed module loads without a
        // config fault, which the cached path does not re-derive.
        let verdicts = common::verdicts_in(&only);
        let patterns = common::committed_patterns();
        let found: Vec<(String, Option<usize>)> = rules::run_static(
            &batten::loader::config::ParseCache::off(),
            &[row()],
            &[],
            batten::policy::Vocabulary {
                patterns: &patterns,
                verdicts: &verdicts,
                words: None,
                recorders: &[],
                registers: &[],
                traversals: &[],
                records: &[],
            },
            &root,
        )
        .expect("the read surface runs a policy row")
        .findings
        .into_iter()
        .map(|finding| (finding.path, finding.line))
        .collect();
        assert!(
            found.is_empty(),
            "the committed wiring should satisfy its own row: {found:?}"
        );
    }
}

#[test]
fn the_fixture_shape_is_clean_too() {
    // Without this, every refusal below could be produced by a fixture the row
    // simply cannot read — a module that fires on everything looks identical to
    // one that discriminates, until something is supposed to pass.
    let root = sound("sound");
    assert!(
        findings(&root).is_empty(),
        "the sound fixture should be clean: {:?}",
        findings(&root)
    );
}

// ---------------------------------------------------------------------------
// Bodies that are argv (CLOUD-843): a `run` ARRAY, and a body that IS the cargo
// statement. Both are how the retired shell bodies ship now, and a reader that
// asked only the scalar, guarded form would make every relation over them false.
// ---------------------------------------------------------------------------

/// The fixture manifest with `from` replaced by `to`, asserting it was there.
fn manifest_with(from: &str, to: &str) -> String {
    assert!(
        MANIFEST.contains(from),
        "the fixture carries the body this case rewrites: {from}"
    );
    MANIFEST.replace(from, to)
}

/// `#MUTANT sequence-body-unread` reddens here.
#[test]
fn a_sequence_body_is_read_entry_by_entry() {
    let root = sound("sequence-body");
    common::write(
        &root,
        "mise.toml",
        &manifest_with(
            "run = \"if ! cargo nextest run --workspace --target x86_64-unknown-linux-musl; then exit 1; fi\"",
            "run = [\"mise run target-ensure x86_64-unknown-linux-musl\", \"cargo nextest run --workspace --target x86_64-unknown-linux-musl\"]",
        ),
    );
    assert!(
        findings(&root).is_empty(),
        "an approximated lane declared as a sequence still names its triple: {:?}",
        findings(&root)
    );
}

/// `#MUTANT bare-cargo-statement-unread` reddens here.
#[test]
fn a_test_cargo_body_that_is_the_statement_is_read() {
    let root = sound("bare-statement");
    common::write(
        &root,
        "mise.toml",
        &manifest_with(
            "run = \"\"\"\nif ! cargo nextest run --workspace; then exit 1; fi\n\"\"\"",
            "run = \"cargo nextest run --workspace\"",
        ),
    );
    assert!(
        findings(&root).is_empty(),
        "a body that is the statement is read as the statement: {:?}",
        findings(&root)
    );
}

/// `#MUTANT wrapped-cargo-statement-unread` and `#MUTANT
/// wrapper-read-as-the-statement` redden here: the step cache's tail is the
/// statement a foreign leg spells, and the wrapper line read whole is not.
#[test]
fn a_test_cargo_body_the_step_cache_wraps_is_read() {
    let root = sound("wrapped-statement");
    common::write(
        &root,
        "mise.toml",
        &manifest_with(
            "run = \"\"\"\nif ! cargo nextest run --workspace; then exit 1; fi\n\"\"\"",
            "run = \"cargo run --quiet -p batten -- step run test:cargo -- cargo nextest run --workspace\"",
        ),
    );
    assert!(
        findings(&root).is_empty(),
        "a body the step cache wraps is read as its tail: {:?}",
        findings(&root)
    );
}

// ---------------------------------------------------------------------------
// The defects, each shown able to fail (CLOUD-418).
// ---------------------------------------------------------------------------

#[test]
fn a_ci_task_verify_does_not_run_is_refused() {
    let root = sound("task-parity");
    common::write(
        &root,
        ".github/workflows/ci.yml",
        &WORKFLOW.replace("- run: mise run lint", "- run: mise run smoke"),
    );
    assert!(
        !findings(&root).is_empty(),
        "a task CI runs that verify does not should be refused"
    );
}

// ---------------------------------------------------------------------------
// By group, in both directions (CLOUD-2974).
// ---------------------------------------------------------------------------

/// A sound tree whose step table has one group `g`, which the lap runs;
/// `musl` is exempt; `env` lines are added to the manifest's `[env]`, and `ci`'s
/// `mise run lint` line becomes `ci_line`.
fn grouped(name: &str, env: &str, ci_line: &str) -> PathBuf {
    let root = sound(name);
    common::write(
        &root,
        "batten.toml",
        &format!(
            "{}\n[[step]]\nid = \"x\"\ngroup = \"g\"\nrun = [\"true\"]\n",
            LAP.replace("groups = [\"lap=1\"]", "groups = [\"lap=1\", \"g\"]")
        ),
    );
    // A case declaring its own lap-only groups replaces the fixture's line.
    let lap_only = if env.contains("LAP_ONLY_GROUPS") {
        ""
    } else {
        "LAP_ONLY_GROUPS = \"lap\"\n"
    };
    let manifest = MANIFEST
        .replace("LAP_ONLY_GROUPS = \"lap\"\n", lap_only)
        .replace(
            "NEXTEST_PROFILE = \"default\"\n",
            &format!("NEXTEST_PROFILE = \"default\"\nCI_EXEMPT_CHECKS = \"musl\"\n{env}"),
        );
    common::write(&root, "mise.toml", &manifest);
    common::write(
        &root,
        ".github/workflows/ci.yml",
        &WORKFLOW.replace("      - run: mise run lint\n", ci_line),
    );
    root
}

/// Fails by: a judged job running a task of its own admitted once the table
/// declares groups.
#[test]
fn a_job_running_a_task_of_its_own_is_refused() {
    let root = grouped("own-task", "", "      - run: mise run lint\n");
    let raised = verdicts_raised(&root);
    assert!(
        raised.iter().any(|v| v == "job table missing"),
        "{raised:?}"
    );
}

/// Fails by: a job's `step graph run` of a group no row is in admitted.
#[test]
fn a_job_naming_a_group_the_table_lacks_is_refused() {
    let root = grouped(
        "absent-group",
        "",
        "      - run: mise run batten -- step graph run g nope\n",
    );
    let raised = verdicts_raised(&root);
    assert!(
        raised.iter().any(|v| v == "job table missing"),
        "{raised:?}"
    );
}

/// Fails by: a group the lap runs and no CI job runs admitted.
#[test]
fn a_lap_group_no_job_runs_is_refused() {
    let root = grouped("lap-only", "", "      - run: mise run build:debug\n");
    let raised = verdicts_raised(&root);
    assert!(raised.iter().any(|v| v == "step run unseen"), "{raised:?}");
}

/// Fails by: `LAP_ONLY_GROUPS` not read, so a declared lap-only group refused.
#[test]
fn a_declared_lap_only_group_passes() {
    let root = grouped(
        "lap-only-declared",
        "LAP_ONLY_GROUPS = \"lap,g\"\n",
        "      - run: mise run build:debug\n",
    );
    let raised = verdicts_raised(&root);
    assert!(!raised.iter().any(|v| v == "step run unseen"), "{raised:?}");
}

/// Fails by: a setup line, or the engine running a group, read as a check
/// outside the table.
#[test]
fn a_setup_line_passes() {
    let root = grouped(
        "setup",
        "",
        "      - run: mise run build:debug\n      - run: mise run batten -- step graph run g\n",
    );
    let raised = verdicts_raised(&root);
    assert!(
        !raised
            .iter()
            .any(|v| v == "job table missing" || v == "step run unseen"),
        "{raised:?}"
    );
}

/// The `manifest state unseen` verdicts `root`'s tree raises.
fn env_forks(root: &Path) -> Vec<String> {
    verdicts_raised(root)
        .into_iter()
        .filter(|verdict| verdict == "manifest state unseen")
        .collect()
}

/// `#MUTANT env-fork-unread` reddens here: a value CI renders one way and
/// `verify` another is the gap #1209 found only in CI (CLOUD-2588). Each
/// spelling mise's templates read `$CI` by is refused, not one of them.
///
/// ONE CASE PER SPELLING (CLOUD-2904): the loop over all of them ran past
/// nextest's kill in one process. The `#MUTANT` line names this case, so it
/// keeps the first spelling; [`an_env_value_spelled`] holds the rest.
#[test]
fn an_env_value_that_forks_on_ci_is_refused() {
    refuses_fork("if", "{% if env.CI %}ci{% else %}default{% endif %}");
}

/// Each further spelling mise's templates read `$CI` by, one case each.
mod an_env_value_spelled {
    use super::refuses_fork;

    macro_rules! spellings {
        ($($name:ident => $case:literal, $fork:expr;)*) => {
            $(
                #[test]
                fn $name() {
                    refuses_fork($case, $fork);
                }
            )*
        };
    }

    // ONE SPELLING PER ALTERNATIVE OF `ci-discriminator-read` (CLOUD-2904):
    // the regex is an unanchored search, so template syntax around `env.CI`
    // (`{%if`, `==`, `{{`, a filter, `and`) is one behaviour, held by
    // `an_env_value_that_forks_on_ci_is_refused`. Each line below pins an
    // accessor, a quote, a space or a name branch no other line reaches.
    spellings! {
        index => "index", "{{ env[\"CI\"] }}";
        index_single => "index-single", "{{ env['CI'] }}";
        get_env => "get-env", "{{ get_env(name=\"CI\", default=\"\") }}";
        get_env_single => "get-env-single", "{{ get_env(name='CI') }}";
        get_env_spaced => "get-env-spaced", "{{ get_env(name = \"CI\") }}";
        get_env_lopsided => "get-env-lopsided", "{{ get_env(name  =\"CI\") }}";
        github_actions => "github-actions", "{% if env.GITHUB_ACTIONS %}ci{% endif %}";
        github_actions_index => "github-actions-index", "{{ env[\"GITHUB_ACTIONS\"] }}";
        runner_os => "runner-os", "{{ env.RUNNER_OS }}";
        runner_os_get_env => "runner-os-get-env", "{{ get_env(name=\"RUNNER_OS\") }}";
        get_env_tab => "get-env-tab", "{{ get_env(name=\t\"CI\") }}";
        github_event => "github-event", "{% if env.GITHUB_EVENT_NAME %}ci{% endif %}";
        gitlab => "gitlab", "{{ env.GITLAB_CI }}";
    }
}

/// A `NEXTEST_PROFILE` spelled `fork` is refused once.
fn refuses_fork(case: &str, fork: &str) {
    let root = sound(&format!("env-fork-{case}"));
    common::write(
        &root,
        "mise.toml",
        &manifest_with(
            "NEXTEST_PROFILE = \"default\"",
            &format!("NEXTEST_PROFILE = {}", toml_string(fork)),
        ),
    );
    assert_eq!(
        env_forks(&root).len(),
        1,
        "{fork}: a value forking on CI should be refused: {:?}",
        findings(&root)
    );
}

/// `#MUTANT table-form-unread` reddens here: mise's table form of an `[env]`
/// value forks as surely as the string form. The double-quoted spelling is the
/// one a serialised read misses, because the serialiser escapes the quotes.
#[test]
fn a_table_form_env_value_that_forks_on_ci_is_refused() {
    let root = sound("env-fork-table");
    common::write(
        &root,
        "mise.toml",
        &manifest_with(
            "NEXTEST_PROFILE = \"default\"",
            "NEXTEST_PROFILE = { value = \"{{ get_env(name=\\\"CI\\\") }}\" }",
        ),
    );
    assert_eq!(
        env_forks(&root).len(),
        1,
        "a table-form fork should be refused: {:?}",
        findings(&root)
    );
}

/// `#MUTANT task-env-fork-unread` reddens here: a task's own `env` renders
/// under CI as the top-level table does.
#[test]
fn a_task_env_value_that_forks_on_ci_is_refused() {
    let root = sound("env-fork-task");
    common::write(
        &root,
        "mise.toml",
        &manifest_with(
            "[tasks.hooks]\n",
            "[tasks.hooks]\nenv = { PROFILE = \"{{env.CI}}\" }\n",
        ),
    );
    assert_eq!(
        env_forks(&root).len(),
        1,
        "a task env fork should be refused: {:?}",
        findings(&root)
    );
}

/// A variable whose name only BEGINS with `CI` is not the discriminator: this
/// repository's own `CI_REQUIRED_CHECKS` is set the same everywhere, and a gate
/// refusing a read of it would be refusing wrongly.
#[test]
fn an_env_value_reading_a_ci_prefixed_name_is_not_a_fork() {
    let root = sound("env-fork-prefixed");
    common::write(
        &root,
        "mise.toml",
        &manifest_with(
            "NEXTEST_PROFILE = \"default\"",
            "NEXTEST_PROFILE = \"default\"\nFANIN = \"{{ env.CI_FANIN_CHECK }}\"",
        ),
    );
    assert!(
        env_forks(&root).is_empty(),
        "a CI_-prefixed name is not a CI fork: {:?}",
        findings(&root)
    );
}

/// A credential passed through is not a fork: this repository's scorecard and
/// release tasks read `GITHUB_TOKEN`, and a gate refusing that would be
/// refusing wrongly.
#[test]
fn a_task_env_passing_a_token_through_is_not_a_fork() {
    let root = sound("env-fork-token");
    common::write(
        &root,
        "mise.toml",
        &manifest_with(
            "[tasks.hooks]\n",
            "[tasks.hooks]\nenv = { GIT_TOKEN = \"{{env.GITHUB_TOKEN}}\" }\n",
        ),
    );
    assert!(
        env_forks(&root).is_empty(),
        "a token pass-through is not a CI fork: {:?}",
        findings(&root)
    );
}

/// `#MUTANT vars-fork-unread` reddens here: `[vars]` renders under CI as
/// `[env]` does, and an `[env]` value can carry one through `{{vars.x}}`.
#[test]
fn a_vars_value_that_forks_on_ci_is_refused() {
    let root = sound("env-fork-vars");
    common::write(
        &root,
        "mise.toml",
        &format!("[vars]\nprofile = \"{{% if env.CI %}}ci{{% endif %}}\"\n{MANIFEST}"),
    );
    assert_eq!(
        env_forks(&root).len(),
        1,
        "a [vars] fork should be refused: {:?}",
        findings(&root)
    );
}

/// `value` as a TOML basic string.
fn toml_string(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

// ---------------------------------------------------------------------------
// The approximation relation (CLOUD-1840): a lane verify cannot AFFORD to run,
// exempted from the local gate by a declared lane it can that still covers the
// same triple. Each arm shown able to fail, and each is a declared mutation.
// ---------------------------------------------------------------------------

// The positive direction — `sound()` declares that cross-check approximates
// test:musl and is clean — is `the_fixture_shape_is_clean_too`: the same tree,
// the same assertion (CLOUD-2904).

#[test]
fn an_approximation_whose_bodies_no_longer_share_the_triple_is_refused() {
    // The claim is about a TRIPLE, not about two names. Retarget the approximator
    // and the reason the exemption was granted has stopped being true — which is
    // the silent hole a declared pair is allowed in order to avoid.
    let root = sound("approximation-stale-bodies");
    common::write(
        &root,
        "mise.toml",
        &MANIFEST.replace(
            "for t in x86_64-pc-windows-gnu x86_64-unknown-linux-musl; do",
            "for t in x86_64-pc-windows-gnu aarch64-apple-darwin; do",
        ),
    );
    // BOTH halves: the stale declaration, AND the exemption withdrawn so the
    // lane is owed to `verify` again. The anti-vacuity arm alone would hold a
    // mutant that kept the exemption green.
    let raised = verdicts_raised(&root);
    assert!(
        raised.iter().any(|v| v == "task admit stale"),
        "an approximator that stopped covering the triple should be refused: {raised:?}"
    );
    assert!(
        raised.iter().any(|v| v == "task run missing"),
        "a stale approximation exempts nothing: {raised:?}"
    );
}

#[test]
fn an_approximator_verify_never_reaches_is_still_refused() {
    // An approximation `verify` does not run buys nothing: the local gate never
    // executes the lane that is standing in, so the exemption is free.
    let root = sound("approximation-unreached");
    common::write(
        &root,
        "batten.toml",
        &LAP.replace(
            "\n[[step]]\nid = \"cross-check\"\ngroup = \"lap\"\nrun = [\"mise\", \"run\", \"cross-check\"]\n",
            "",
        ),
    );
    let raised = verdicts_raised(&root);
    assert!(
        raised.iter().any(|v| v == "task admit stale"),
        "an approximator verify never reaches should be refused: {raised:?}"
    );
    assert!(
        raised.iter().any(|v| v == "task run missing"),
        "an unreached approximation exempts nothing: {raised:?}"
    );
}

#[test]
fn a_declared_approximation_for_a_task_no_job_runs_is_refused() {
    // THE ARM THAT KEEPS THIS FROM BEING A DELETION ROUTE. Moving a lane off the
    // local gate is only sound while CI still runs it; a declaration for a task
    // no pull-request job runs exempts a lane nothing checks at all.
    let root = sound("approximation-runs-nowhere");
    common::write(
        &root,
        ".github/workflows/ci.yml",
        &WORKFLOW.replace("      - run: mise run test:musl\n", ""),
    );
    let raised = verdicts_raised(&root);
    assert!(
        raised.iter().any(|v| v == "task admit stale"),
        "an approximation for a task no job runs should be refused: {raised:?}"
    );
}

#[test]
fn a_foreign_runner_may_run_a_task_verify_does_not() {
    // There is no local Windows, so the premise "a free local run would have
    // caught it" is false there and the property becomes a prohibition on
    // cross-OS jobs rather than a parity check.
    let root = sound("foreign-runner");
    common::write(
        &root,
        ".github/workflows/ci.yml",
        &WORKFLOW
            .replace("- run: mise run lint", "- run: mise run smoke")
            .replace(
                "  ci:\n    name: ci\n    runs-on: ubuntu-latest",
                "  ci:\n    name: ci\n    runs-on: windows-latest",
            ),
    );
    assert!(
        findings(&root).is_empty(),
        "a foreign runner is exempt from task parity: {:?}",
        findings(&root)
    );
}

// ---------------------------------------------------------------------------
// The foreign runner's cargo spelling (CLOUD-662).
//
// THIS TIER IS WHAT PROVES THE ENGINE BUILDS THE INPUT. The predicate reads the
// workflow through `input.tree.lines` and the task through
// `input.tree.documents["mise.toml"]`, and a `with input as` case cannot show
// that either is populated — it fabricates the shape the engine may be unable to
// produce. `line_sources` not declaring the workflows is exactly the defect this
// catches, and it is one that leaves every deny case passing green.
// ---------------------------------------------------------------------------

#[test]
fn a_foreign_leg_running_a_different_cargo_is_refused() {
    let root = sound("foreign-cargo-drift");
    common::write(
        &root,
        ".github/workflows/ci.yml",
        &WORKFLOW.replace(
            "mise exec -- cargo nextest run --workspace",
            "mise exec -- cargo nextest run --workspace --all-features",
        ),
    );
    let found = verdicts_raised(&root);
    assert!(
        found.iter().any(|v| v == "cargo spelling other"),
        "a foreign leg running a cargo the task does not declare should be refused: {found:?}"
    );
}

#[test]
fn a_tree_with_no_foreign_cargo_leg_is_refused() {
    // The anti-vacuity term: every other clause judges a foreign leg, so a tree
    // that lost the leg entirely reports clean for the reason it should refuse.
    let root = sound("foreign-cargo-absent");
    common::write(
        &root,
        ".github/workflows/ci.yml",
        &WORKFLOW.replace(
            "      - run: mise exec -- cargo nextest run --workspace\n",
            "",
        ),
    );
    let found = verdicts_raised(&root);
    assert!(
        found.iter().any(|v| v == "cargo reach absent"),
        "a tree with no foreign cargo leg should be refused, not passed: {found:?}"
    );
}

#[test]
fn a_no_run_build_is_exempt_and_does_not_satisfy_the_term() {
    // A `--no-run` build compiles and executes nothing, so it covers nothing and
    // cannot drift onto work it no longer covers. Exempt from the comparison AND
    // outside the term, so a leg that gains `--no-run` refuses here rather than
    // silently ceasing to test.
    let root = sound("foreign-cargo-no-run");
    common::write(
        &root,
        ".github/workflows/ci.yml",
        &WORKFLOW.replace(
            "mise exec -- cargo nextest run --workspace",
            "mise exec -- cargo nextest run --no-run --workspace",
        ),
    );
    let found = verdicts_raised(&root);
    assert!(
        found.iter().any(|v| v == "cargo reach absent"),
        "a --no-run leg is not a subject and must not satisfy the term: {found:?}"
    );
    assert!(
        !found.iter().any(|v| v == "cargo spelling other"),
        "a --no-run leg is exempt from the comparison itself: {found:?}"
    );
}

#[test]
fn a_task_yielding_no_cargo_invocation_is_refused() {
    // Could-not-look, never a pass: the comparison has lost its right-hand side.
    // This is also the arm that surfaces the bound on reading the manifest rather
    // than `mise tasks info` — a body whose cargo line stops being literal.
    let root = sound("task-cargo-unreadable");
    common::write(
        &root,
        "mise.toml",
        &MANIFEST.replace(
            "if ! cargo nextest run --workspace; then exit 1; fi",
            "cargo run --quiet -p batten -- step check test:cargo",
        ),
    );
    let found = verdicts_raised(&root);
    assert!(
        found.iter().any(|v| v == "task read unread"),
        "a task yielding no cargo invocation should be refused, not passed: {found:?}"
    );
}

/// A release workflow whose dist leg provisions as the `provisioning` lines say.
///
/// Written here rather than lifted from the shipped `release-artifacts.yml`: a
/// fixture pasting the real file would re-assert the file under test, and every
/// edit to it would be a fixture edit too.
fn release_workflow(provisioning: &str) -> String {
    format!(
        "on:\n  release:\n    types: [published]\njobs:\n  dist:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: jdx/mise-action@3c2e0cf8\n        with:\n          version: 2026.9.1\n{provisioning}      - run: mise run dist x86_64-unknown-linux-gnu\n"
    )
}

#[test]
fn a_release_leg_that_installs_everything_is_refused() {
    // THE DEFECT, and it is v0.0.160's shape exactly: unset, the provisioning
    // step installs every pinned tool, so the leg's success depends on every one
    // of them resolving. That release's aarch64 Linux leg died fetching a
    // workflow linter before compilation started and shipped no binary for the
    // architecture. Asserted over the compiled binary because the arm reads a
    // step's `with:` mapping inside a job's step sequence — a depth a
    // `with input as` case fabricates and therefore cannot vouch for.
    let root = sound("dist-installs-everything");
    common::write(
        &root,
        ".github/workflows/release-artifacts.yml",
        &release_workflow(""),
    );
    assert!(
        verdicts_raised(&root).contains(&"job list loose".to_owned()),
        "a dist leg with no install_args should be refused: {:?}",
        verdicts_raised(&root)
    );
}

#[test]
fn a_release_leg_that_names_its_tools_is_clean() {
    // ANTI-VACUITY. Without this the case above is satisfied by a clause that
    // refuses every release leg, which is a gate that never passes — the shape
    // that gets switched off in a day.
    let root = sound("dist-narrowed");
    common::write(
        &root,
        ".github/workflows/release-artifacts.yml",
        &release_workflow("          install_args: rust zig\n"),
    );
    assert!(
        !verdicts_raised(&root).contains(&"job list loose".to_owned()),
        "a dist leg naming its tools should pass: {:?}",
        verdicts_raised(&root)
    );
}

#[test]
fn an_empty_provisioning_list_does_not_read_as_a_narrowed_one() {
    // `mise-action` treats an empty string as "install everything", so a
    // half-finished narrowing must not satisfy the gate. This is the arm a
    // presence-only reading of the key would get wrong, and the engine tier is
    // where it matters: whether YAML renders `install_args:` with no value as an
    // empty string or as null is the boundary's answer, not the module's.
    let root = sound("dist-empty-list");
    common::write(
        &root,
        ".github/workflows/release-artifacts.yml",
        &release_workflow("          install_args: \"\"\n"),
    );
    assert!(
        verdicts_raised(&root).contains(&"job list loose".to_owned()),
        "an empty install_args should be refused: {:?}",
        verdicts_raised(&root)
    );
}

#[test]
fn a_pull_request_job_missing_from_the_roster_is_refused() {
    // CLOUD-327's false green arriving through the roster: the job is not waited
    // on, so a commit reports green without its verdict.
    let root = sound("job-unrequired");
    common::write(
        &root,
        ".github/workflows/ci.yml",
        &WORKFLOW.replace(
            "  final:",
            "  extra:\n    name: extra\n    runs-on: ubuntu-latest\n    steps:\n      - run: mise run lint\n  final:",
        ),
    );
    // THE ROSTER'S OWN VERDICT, never any finding: the extra job also trips
    // other arms, which would hold a mutant of this one green.
    let raised = verdicts_raised(&root);
    assert!(
        raised.iter().any(|v| v == "job list missing"),
        "a pull_request job missing from the roster should be refused: {raised:?}"
    );
}

/// A workflow declaring its spend (`CI_SPEND_AUTHORISED`) is a publisher, not a
/// landing check: its jobs need no lease step and no roster entry (CLOUD-2903).
#[test]
fn a_workflow_that_declares_its_spend_is_neither_leased_nor_rostered() {
    let root = sound("spend-declared");
    common::write(
        &root,
        ".github/workflows/publish.yml",
        "name: publish\non:\n  pull_request:\n    types: [opened]\nenv:\n  \
         CI_SPEND_AUTHORISED: \"publishes each head\"\njobs:\n  publish:\n    \
         name: publish\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo publish\n",
    );
    let raised = verdicts_raised(&root);
    assert!(
        !raised
            .iter()
            .any(|v| v == "job list missing" || v == "lease guard absent"),
        "a declared spend is neither leased nor rostered: {raised:?}"
    );
}

/// CLOUD-2317: the host counts a job skipped by its own `if:` as success, and the
/// fan-in is the one check it requires. Skipped on a draft, `final` let d11b89f
/// reach `main` with no CI run; with no condition it skips whenever a need fails.
#[test]
fn a_fan_in_skipped_on_a_draft_is_refused() {
    for (name, condition) in [
        (
            "fanin-draft",
            "    if: ${{ always() && github.event.pull_request.draft == false }}\n",
        ),
        ("fanin-bare", ""),
    ] {
        let root = sound(name);
        common::write(
            &root,
            ".github/workflows/ci.yml",
            &WORKFLOW.replace("    if: ${{ always() }}\n", condition),
        );
        let raised = verdicts_raised(&root);
        assert!(
            raised.iter().any(|v| v == "job skip loose"),
            "{name}: a skippable fan-in should be refused: {raised:?}"
        );
    }
    // ANTI-VACUITY: the sound fixture's `always()` passes this arm.
    let raised = verdicts_raised(&sound("fanin-always"));
    assert!(
        !raised.iter().any(|v| v == "job skip loose"),
        "a fan-in that always runs is clean: {raised:?}"
    );
}

#[test]
fn a_retiring_job_off_the_roster_is_accepted() {
    // CLOUD-2301: step one of retiring a job is dropping it from the roster
    // while it still answers, because the fast-forward bot judges a head
    // against TRUNK's roster. The declared retiring set is what admits it.
    let root = sound("job-retiring");
    common::write(
        &root,
        ".github/workflows/ci.yml",
        &WORKFLOW.replace(
            "  final:",
            "  extra:\n    name: extra\n    runs-on: ubuntu-latest\n    steps:\n      - run: mise run lint\n  final:",
        ),
    );
    common::write(
        &root,
        "mise.toml",
        &MANIFEST.replace(
            "CI_FANIN_CHECK = ",
            "CI_RETIRING_CHECKS = \"extra\"\nCI_FANIN_CHECK = ",
        ),
    );
    let raised = verdicts_raised(&root);
    assert!(
        !raised.iter().any(|v| v == "job list missing"),
        "a job declared retiring should not be required: {raised:?}"
    );
}

#[test]
fn a_retiring_name_on_the_roster_or_naming_no_job_is_refused() {
    // THE SET MUST NOT BECOME A HOLE: a name both required and excused, and a
    // name that outlived its job, each raise their own verdict.
    for (retiring, verdict) in [
        ("final", "check list duplicate"),
        ("ghost", "check name stale"),
    ] {
        let root = sound(&format!("retiring-{retiring}"));
        common::write(
            &root,
            "mise.toml",
            &MANIFEST.replace(
                "CI_FANIN_CHECK = ",
                &format!("CI_RETIRING_CHECKS = \"{retiring}\"\nCI_FANIN_CHECK = "),
            ),
        );
        let raised = verdicts_raised(&root);
        assert!(
            raised.iter().any(|v| v == verdict),
            "retiring `{retiring}` should raise {verdict}: {raised:?}"
        );
    }
}

#[test]
fn a_roster_name_matching_no_job_is_refused() {
    let root = sound("roster-ghost");
    common::write(
        &root,
        "mise.toml",
        &MANIFEST.replace(r#""ci,musl,final""#, r#""ci,musl,final,ghost""#),
    );
    assert!(
        !findings(&root).is_empty(),
        "a required name no job creates should be refused"
    );
}

#[test]
fn a_release_config_that_does_not_open_a_draft_is_refused() {
    let root = sound("release-ready");
    common::write(&root, "release-plz.toml", "[pr]\npr_draft = false\n");
    assert!(
        !findings(&root).is_empty(),
        "a release PR that opens ready should be refused"
    );
}

#[test]
fn a_returned_dependabot_config_is_refused() {
    // The property INVERTED rather than being deleted: from the commit that
    // removed the file it asserts the file is not there, so a second updater
    // cannot quietly come back on ecosystems the survivor already owns.
    let root = sound("dependabot");
    common::write(&root, ".github/dependabot.yml", "version: 2\n");
    // `tracked` is a git fact, so the fixture has to be a repository for the
    // file to be visible to the predicate at all.
    crate::common::init_main(&root);
    common::git_in(&root, &["add", "-A"]);
    assert!(
        !findings(&root).is_empty(),
        "a returned dependabot config should be refused"
    );
}

#[test]
fn each_renovate_bound_dropped_is_refused() {
    // All five, because each is the mechanism rather than a preference and
    // dropping any one changes what the lane spends or what it covers.
    for key in [
        "draftPR: true,",
        r#"rebaseWhen: "behind-base-branch","#,
        "prConcurrentLimit: 1,",
        r#"minimumReleaseAge: "3 days","#,
        "vulnerabilityAlerts: { enabled: true },",
    ] {
        let root = sound("renovate-bound");
        common::write(&root, "renovate.json5", &RENOVATE.replace(key, ""));
        assert!(
            !findings(&root).is_empty(),
            "dropping `{key}` should be refused"
        );
    }
}

#[test]
fn a_zero_concurrent_limit_is_not_a_bound() {
    // Renovate reads 0 as UNLIMITED, so the bound and its own negation differ by
    // a single character. Matching the key without its value would pass here.
    let root = sound("renovate-zero");
    common::write(
        &root,
        "renovate.json5",
        &RENOVATE.replace("prConcurrentLimit: 1,", "prConcurrentLimit: 0,"),
    );
    assert!(
        !findings(&root).is_empty(),
        "a zero concurrency limit is unlimited, not a bound"
    );
}

#[test]
fn the_committed_lane_reserves_a_slot_a_freeze_cannot_consume() {
    // CLOUD-1881, and the subject is a COMPOSITION rather than either key alone.
    //
    // `stopUpdatingLabel` makes Renovate leave a labelled PR alone — no rebase, no
    // new head, no CI spend, which is what CLOUD-1207 bought it for against a
    // measured 372 workflow runs on one branch. But a frozen PR still OCCUPIES a
    // concurrency slot. At `prConcurrentLimit: 1` there is no second one, so a
    // single frozen head stops the lane for every ecosystem at once.
    //
    // MEASURED: #676 held the only slot for 28 days, in which Renovate opened
    // nothing and `github:nextest-rs/nextest` fell ~41 releases behind. The key
    // that wedged it was present, non-zero, and passed every check in this file —
    // which is why the bound is `> 1` and not merely "declared".
    //
    // THE COMMITTED FILE, not a fixture. Every other renovate case here drives a
    // synthetic `RENOVATE` const, and a synthetic config cannot go stale in
    // production. This one asserts the lane this repository actually runs.
    let text = batten::fsio::stream::source_text(common::at_root("renovate.json5"))
        .expect("renovate.json5 is committed at the repository root");

    // Only a composition is refused, so a lane with no freeze label keeps its
    // right to a single slot. Reading the label's presence rather than assuming it
    // is what keeps this case honest if that key is ever retired. Asserted as the
    // implication it is, on every run, rather than returned from (CLOUD-2059).
    let freezes = text.contains("stopUpdatingLabel");

    // THE KEY LINE, NEVER THE PROSE. The first draft of this case used
    // `split_once("prConcurrentLimit:")` over the whole file and read the value
    // out of the comment three lines above the key — which documents the wedge by
    // quoting `prConcurrentLimit: 1`. It failed against a file that already
    // carried the fix. A comment line is skipped explicitly rather than hoping the
    // key comes first, because this file's convention is reasoning beside keys and
    // that reasoning quotes values by design.
    let limit = text
        .lines()
        .map(str::trim_start)
        .filter(|line| !line.starts_with("//"))
        .find_map(|line| line.strip_prefix("prConcurrentLimit:"))
        .map(|rest| rest.trim_start().trim_end_matches(','))
        .and_then(|value| value.parse::<u32>().ok())
        .expect("renovate.json5 declares a numeric `prConcurrentLimit`");

    assert!(
        !freezes || limit > 1,
        "`prConcurrentLimit: {limit}` composed with `stopUpdatingLabel` lets one frozen \
         pull request hold the only slot and stop every ecosystem's updates — measured at \
         28 days on #676 (CLOUD-1881). Reserve a slot a freeze cannot consume."
    );
}

#[test]
fn a_top_level_commit_type_does_not_satisfy_the_scoped_one() {
    // THE MEASURED DEFECT: a top-level key is silently outranked by the
    // recommended preset's catch-all package rule, so the config asserts an
    // intent the tool overrode.
    let root = sound("commit-type");
    common::write(
        &root,
        "renovate.json5",
        &RENOVATE.replace(
            r#"packageRules: [{ semanticCommitType: "ci" }],"#,
            r#"semanticCommitType: "ci","#,
        ),
    );
    assert!(
        !findings(&root).is_empty(),
        "a top-level commit type should not satisfy the scoped property"
    );
}

#[test]
fn an_unserved_ecosystem_is_refused() {
    let root = sound("ecosystem");
    common::write(
        &root,
        "renovate.json5",
        &RENOVATE.replace(r#"["cargo", "github-actions", "mise"]"#, r#"["cargo"]"#),
    );
    assert!(
        !findings(&root).is_empty(),
        "an ecosystem nothing proposes updates for should be refused"
    );
}

#[test]
fn a_fanin_outside_the_required_roster_is_refused() {
    let root = sound("fanin-unrequired");
    common::write(
        &root,
        "mise.toml",
        &MANIFEST.replace(
            r#"CI_FANIN_CHECK = "final""#,
            r#"CI_FANIN_CHECK = "nowhere""#,
        ),
    );
    assert!(
        !findings(&root).is_empty(),
        "a fan-in the landing path does not wait for should be refused"
    );
}

#[test]
fn a_fanin_workflow_declaring_no_such_job_is_refused() {
    let root = sound("fanin-homeless");
    common::write(
        &root,
        ".github/workflows/ci.yml",
        &WORKFLOW.replace("    name: final", "    name: closing"),
    );
    assert!(
        !findings(&root).is_empty(),
        "a fan-in whose declared home does not carry it should be refused"
    );
}

#[test]
fn an_abandon_that_restates_the_path_is_refused() {
    let root = sound("abandon-literal");
    // A LITERAL WHERE THE DECLARATION BELONGS. This also covers the
    // sibling-variable defect CLOUD-1148 measured: reading `CI_FANIN_CHECK`
    // here compiles, runs, and cancels the fan-in's own run, because that value
    // is a check NAME and `land::worthless` compares against a workflow PATH.
    common::write(
        &root,
        "crates/batten/src/lib.rs",
        "let fanin = land::FanIn::from_workflow_path(\".github/workflows/ci.yml\");\n\
         let report = land::abandon(&repo, &sha, &fanin);\n",
    );
    assert!(
        !findings(&root).is_empty(),
        "an abandon that restates the path rather than reading the declaration \
         should be refused"
    );
}

#[test]
fn a_lander_that_never_abandons_is_refused() {
    // THE ANTI-VACUITY TERM. Every other fan-in clause makes the abandon SAFE;
    // none of them notices it is never called.
    let root = sound("abandon-uncalled");
    // The declaration is read and the abandon is never reached — which is what a
    // compensation arm deleted, renamed, or left behind a `match` that no longer
    // dispatches it looks like from here.
    common::write(
        &root,
        "crates/batten/src/lib.rs",
        "let fanin = land::FanIn::from_workflow_path(\n\
        \x20   std::env::var(\"CI_FANIN_WORKFLOW\").ok().unwrap_or_default(),\n\
         );\n",
    );
    assert!(
        !findings(&root).is_empty(),
        "a lander that never calls the abandon should be refused"
    );
}

#[test]
fn a_declaration_read_far_from_the_constructor_does_not_satisfy_the_clause() {
    // **THE CLASS REVIEW OF #848 NAMED, AND THE ONE THE ROW COULD NOT SEE.**
    // `abandon_reads_declaration` and `lander_calls_abandon` were two
    // INDEPENDENT line questions over one file, so a read of the declaration
    // anywhere — a comment, a doc block, an unrelated helper six thousand lines
    // away — plus a call handed the WRONG value satisfied both, and the module
    // reported clean.
    //
    // That is not a hypothetical shape: the row's own header records the engine
    // reading `CI_FANIN_CHECK` where it needed `CI_FANIN_WORKFLOW` for the whole
    // of the branch that wrote it, which is exactly this, so the rule could not
    // catch its own subject.
    //
    // The fixture is written to pass the OLD spelling and fail the new one:
    // `land::abandon` is reached, `CI_FANIN_WORKFLOW` appears, and the value the
    // constructor is handed is a different variable entirely.
    let root = sound("declaration-far-from-the-call");
    common::write(
        &root,
        "crates/batten/src/lib.rs",
        "// the fan-in is declared as CI_FANIN_WORKFLOW in the manifest\n\
         fn unrelated() -> String {\n\
        \x20   std::env::var(\"CI_FANIN_WORKFLOW\").ok().unwrap_or_default()\n\
         }\n\
         \n\
         let fanin = land::FanIn::from_workflow_path(\n\
        \x20   std::env::var(\"CI_FANIN_CHECK\").ok().unwrap_or_default(),\n\
         );\n\
         let report = land::abandon(&repo, &sha, &fanin);\n",
    );
    assert!(
        !findings(&root).is_empty(),
        "a declaration read that is not the constructor's own argument should \
         be refused: the call is handed a check name and the module cannot see it"
    );
}

#[test]
fn the_constructor_and_its_declaration_may_sit_on_one_line() {
    // The window is THREE lines rather than one, deliberately: pinning rustfmt's
    // current rendering would make a reflow silence the gate, which is strictly
    // worse than the duplication the binding exists to stop. So the collapsed
    // spelling has to pass too, and this is the case that says so.
    let root = sound("constructor-one-line");
    common::write(
        &root,
        "crates/batten/src/lib.rs",
        "let fanin = land::FanIn::from_workflow_path(std::env::var(\"CI_FANIN_WORKFLOW\").ok().unwrap_or_default());\n\
         let report = land::abandon(&repo, &sha, &fanin);\n",
    );
    assert!(
        findings(&root).is_empty(),
        "one line carrying both halves is still the binding: {:?}",
        findings(&root)
    );
}

/// The landing-lease precondition step exactly as [`WORKFLOW`] spells it, so the
/// cases that remove it or write it into a callee agree with the fixture.
const LEASE_STEP: &str = "      - name: Landing lease precondition\n        run: |\n          \"$RUNNER_TEMP/batten-bin/batten\" lease guard \\\n            \"$LEASE_HEAD_SHA\" \"$LEASE_HEAD_REF\" \"$LEASE_RUN_ID\" || exit 0\n";

#[test]
fn a_job_that_starts_without_asking_the_lease_is_refused() {
    // The lease serialises landing, but enforcing it only inside the lander means
    // anything else pushing to a ready pull request buys a full matrix without
    // ever touching the lock. Measured: four concurrent matrices while the lease
    // changed hands three times, every holder honouring it.
    let root = sound("lease-absent");
    common::write(
        &root,
        ".github/workflows/ci.yml",
        &WORKFLOW.replace(LEASE_STEP, ""),
    );
    assert!(
        !findings(&root).is_empty(),
        "a job that can start immediately without asking the lease should be refused"
    );
}

/// A reusable workflow `ci.yml`'s `dist` job calls, as `rust.yml` calls the
/// release legs (CLOUD-2554). `lease` decides whether its job opens with the
/// landing-lease precondition.
fn called_workflow(lease: bool) -> String {
    let first = if lease { LEASE_STEP } else { "" };
    format!(
        "name: dist\non:\n  workflow_call:\njobs:\n  dist:\n    name: dist (${{{{ matrix.target }}}})\n    runs-on: ubuntu-latest\n    steps:\n{first}      - run: build\n"
    )
}

/// The sound tree plus a pull-request job calling `called_workflow(lease)`, with
/// the callee's check on the roster when `rostered`.
fn calling(name: &str, lease: bool, rostered: bool) -> PathBuf {
    let root = sound(name);
    common::write(
        &root,
        ".github/workflows/ci.yml",
        &WORKFLOW.replace(
            "  final:",
            "  dist:\n    uses: ./.github/workflows/dist.yml\n  final:",
        ),
    );
    common::write(&root, ".github/workflows/dist.yml", &called_workflow(lease));
    if rostered {
        common::write(
            &root,
            "mise.toml",
            &manifest_with(
                "CI_REQUIRED_CHECKS = \"ci,musl,final\"",
                "CI_REQUIRED_CHECKS = \"ci,musl,final,dist / dist (x86_64-unknown-linux-gnu)\"",
            ),
        );
    }
    root
}

/// A JOB CALLING A REUSABLE WORKFLOW HAS NO STEPS OF ITS OWN (CLOUD-2554): its
/// lease is the called job's first step, and its checks are named
/// `<caller> / <callee job>`, which is what the roster carries.
#[test]
fn a_job_calling_a_workflow_that_asks_the_lease_is_clean() {
    let root = calling("calls-leased", true, true);
    let raised = verdicts_raised(&root);
    for verdict in [
        "lease guard absent",
        "job list missing",
        "check name unknown",
    ] {
        assert!(
            !raised.iter().any(|v| v == verdict),
            "{verdict} over a caller whose callee asks the lease and is rostered: {raised:?}"
        );
    }
}

#[test]
fn a_called_workflow_that_skips_the_lease_is_refused() {
    let root = calling("calls-unleased", false, true);
    let raised = verdicts_raised(&root);
    assert!(
        raised.iter().any(|v| v == "lease guard absent"),
        "a caller whose callee spends before asking the lease should be refused: {raised:?}"
    );
}

#[test]
fn a_calling_job_off_the_roster_is_refused() {
    let root = calling("calls-unrostered", true, false);
    let raised = verdicts_raised(&root);
    assert!(
        raised.iter().any(|v| v == "job list missing"),
        "the callee's check off the roster should be refused: {raised:?}"
    );
}

#[test]
fn a_precondition_invoked_without_the_tolerant_suffix_is_refused() {
    // The presence clause matches the step's NAME, so a copy that reds its own
    // job reads as present and correct. Counted rather than searched for absence,
    // because the two forms differ only by the suffix.
    let root = sound("lease-fatal");
    common::write(
        &root,
        ".github/workflows/ci.yml",
        &WORKFLOW.replace("\"$LEASE_RUN_ID\" || exit 0", "\"$LEASE_RUN_ID\""),
    );
    assert!(
        !findings(&root).is_empty(),
        "a precondition body that can red the first step of every job should be refused"
    );
}

#[test]
fn a_cached_path_carrying_an_expression_is_refused() {
    // The landed defect (CLOUD-1342). `actions/cache` identifies an entry by key
    // AND version, and version is derived from the `path` — so a path carrying an
    // expression moves the entry out of reach of the next run whatever the key
    // says. Measured before the fix: 4 runs across 2 pull requests, 0 hits,
    // ~190 MB written and discarded each time, and the job log said only
    // `Cache not found`.
    let root = sound("cache-path-varies");
    common::write(
        &root,
        ".github/workflows/ci.yml",
        &WORKFLOW.replace(
            "      - run: mise run lint\n",
            "      - uses: actions/cache@v6.1.0\n        with:\n          path: \
             target/perf/base-${{ steps.base.outputs.sha }}\n          key: perf-base\n      \
             - run: mise run lint\n",
        ),
    );
    assert!(
        !findings(&root).is_empty(),
        "a cached path that differs between runs of the same job should be refused"
    );
}

#[test]
fn an_expression_in_the_cache_key_alone_is_clean() {
    // The other direction, and it is the one that keeps the rule from refusing
    // its own fix: an expression BELONGS in a key. A key that never moves never
    // saves, because "if the provided `key` matches an existing cache, a new
    // cache is not created" — so the moved-base MISS is what buys the save, and a
    // predicate reading both halves would forbid the only shape that works.
    let root = sound("cache-key-varies");
    common::write(
        &root,
        ".github/workflows/ci.yml",
        &WORKFLOW.replace(
            "      - run: mise run lint\n",
            "      - uses: actions/cache@v6.1.0\n        with:\n          path: \
             target/perf/base-seed\n          key: perf-base-${{ steps.base.outputs.sha }}\n      \
             - run: mise run lint\n",
        ),
    );
    assert!(
        findings(&root).is_empty(),
        "an expression in the key is the working shape and must not be refused: {:?}",
        findings(&root)
    );
}

#[test]
fn a_workflow_reading_check_runs_without_the_one_predicate_is_refused() {
    // Every hand-rolled copy of the green predicate so far has counted a wholly
    // skipped set as zero outstanding, which is green — and a wholly skipped set
    // is exactly what a draft-era refresh looks like.
    let root = sound("checks-rerolled");
    common::write(
        &root,
        ".github/workflows/land.yml",
        &LANDER.replace("- run: mise run land", "- run: gh api /check-runs | jq ."),
    );
    assert!(
        !findings(&root).is_empty(),
        "a workflow deciding green from its own copy of the predicate should be refused"
    );
}

#[test]
fn a_bot_prefix_with_no_watcher_is_refused() {
    // Nothing runs on a bot's behalf unless a workflow is watching its heads, so
    // handing a lane to a bot without a lander is a complete, silent failure.
    let root = sound("prefix-unwatched");
    common::write(
        &root,
        ".github/workflows/land.yml",
        &LANDER.replace("'renovate/**', 'release-plz-**'", "'release-plz-**'"),
    );
    assert!(
        !findings(&root).is_empty(),
        "a live bot lane with no workflow watching its prefix should be refused"
    );
}

#[test]
fn a_prefix_named_only_in_a_job_condition_is_not_a_scope() {
    // The `workflow_run` finding reused rather than restated: a job condition is
    // evaluated after the run exists, so a lander scoped only there is not
    // scoped. Without this the rule would accept the exact shape that produced
    // 1131 inserted-and-skipped runs in 25 hours.
    let root = sound("prefix-in-condition");
    common::write(
        &root,
        ".github/workflows/land.yml",
        &LANDER
            .replace("    branches: ['renovate/**', 'release-plz-**']\n", "")
            .replace(
                "  land:\n    runs-on: ubuntu-latest",
                "  land:\n    runs-on: ubuntu-latest\n    if: startsWith(github.event.workflow_run.head_branch, 'renovate/')",
            ),
    );
    assert!(
        !findings(&root).is_empty(),
        "a prefix named only in a job condition is not a trigger-level scope"
    );
}

// ---------------------------------------------------------------------------
// Not-applicable, never a vacuous pass pretending to be a verdict.
// ---------------------------------------------------------------------------

#[test]
fn a_tree_with_no_verify_task_is_not_this_rows_business() {
    let root = common::scratch_repo("ci-parity-absent");
    install_module(&root);
    assert!(
        findings(&root).is_empty(),
        "absent is not-applicable, never a finding: {:?}",
        findings(&root)
    );
}

// ---------------------------------------------------------------------------
// The release path's wiring (CLOUD-2033 G3). One sound tree carrying every
// workflow the path names, and one case per clause, each breaking exactly one
// wire and asserting `release wire wrong`.
// ---------------------------------------------------------------------------

const RELEASE_CI: &str = r#"
name: CI
on:
  pull_request:
    types: [opened, ready_for_review]
jobs:
  ci:
    name: ci
    runs-on: ubuntu-latest
    steps:
      - name: Landing lease precondition
        run: |
          "$RUNNER_TEMP/batten-bin/batten" lease guard \
            "$LEASE_HEAD_SHA" "$LEASE_HEAD_REF" "$LEASE_RUN_ID" || exit 0
      - run: mise run lint
      - run: mise exec -- cargo nextest run --workspace
  musl:
    name: musl
    runs-on: ubuntu-latest
    steps:
      - name: Landing lease precondition
        run: |
          "$RUNNER_TEMP/batten-bin/batten" lease guard \
            "$LEASE_HEAD_SHA" "$LEASE_HEAD_REF" "$LEASE_RUN_ID" || exit 0
      - run: mise run test:musl
  batten-check:
    name: batten-check
    runs-on: ubuntu-latest
    steps:
      - name: Landing lease precondition
        run: |
          "$RUNNER_TEMP/batten-bin/batten" lease guard \
            "$LEASE_HEAD_SHA" "$LEASE_HEAD_REF" "$LEASE_RUN_ID" || exit 0
      - run: git worktree add trunk-predicate origin/main
      - env:
          HEAD_SHA: ${{ github.event.pull_request.head.sha }}
        run: batten ci step --arg-env HEAD_SHA -- batten --config-from origin/main release path --post --seal release-guard.yml --manifest-path trunk-predicate/Cargo.toml
  final:
    name: final
    if: ${{ always() }}
    runs-on: ubuntu-latest
    needs: [ci, batten-check]
    steps:
      - run: echo done
"#;

const RELEASE_ARTIFACTS: &str = r"
name: release-artifacts
on:
  workflow_dispatch:
    inputs:
      tag:
        required: true
        type: string
      sha:
        required: true
        type: string
jobs:
  dist:
    runs-on: ubuntu-latest
    steps:
      - run: batten ci step --arg-env SHA --arg-env TAG -- batten release guard --sha
      - run: batten ci step --arg-env TAG --arg-env ARCHIVE -- gh release upload --clobber
  cleanup:
    needs: [dist]
    if: failure()
    runs-on: ubuntu-latest
    steps:
      - run: batten ci step --arg-env TAG -- batten release discard
  bake:
    needs: dist
    runs-on: ubuntu-latest
    steps:
      - run: batten ci step --arg-env SHA --arg-env TAG -- batten release bake --sha
";

/// The land, in its own workflow since the bake (CLOUD-2287).
const RELEASE_LAND: &str = r"
name: release-land
on:
  workflow_dispatch:
    inputs:
      tag:
        required: true
        type: string
      sha:
        required: true
        type: string
jobs:
  land:
    runs-on: ubuntu-latest
    concurrency:
      group: main-writer
      cancel-in-progress: false
      queue: max
    steps:
      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7
        with:
          ref: main
      - run: batten ci step --arg-env TAG -- gh release edit --draft=false --prerelease --latest=false
      - run: batten ci step --arg-env SHA -- batten release path --post
      - env:
          GH_TOKEN: ${{ secrets.RELEASE_PLZ_TOKEN }}
          ROUTE: repos/acme/widgets/git/refs/heads/main
        run: batten ci step --arg-env ROUTE -- gh api -X PATCH -F force=false
      - run: batten ci step --arg-env TAG -- gh release edit --prerelease=false --latest
";

const RELEASE_CUT: &str = r#"
name: auto-release-land
on:
  schedule:
    - cron: "0 * * * *"
jobs:
  cut:
    runs-on: ubuntu-latest
    concurrency:
      group: main-writer
      cancel-in-progress: false
      queue: max
    steps:
      - run: batten release settings --last-run release-guard.yml
      - run: batten release in-flight --workflow release-artifacts.yml
      - env:
          BATTEN_GITHUB_TOKEN: ${{ secrets.RELEASE_PLZ_TOKEN }}
        run: batten ci step --arg-env TAG -- batten release bump-unusable --branch release --changelog CHANGELOG.md
      - run: batten ci step --arg-env SHA --arg-env TAG -- batten release cut --changelog CHANGELOG.md --workflow release-artifacts.yml --sha
"#;

const RELEASE_LANDER: &str = r"
name: fast-forward
on:
  issue_comment:
    types: [created]
jobs:
  fast-forward:
    runs-on: ubuntu-latest
    concurrency:
      group: main-writer
      cancel-in-progress: false
      queue: max
    steps:
      - run: batten release in-flight --workflow release-artifacts.yml
      - run: batten ci step --arg-env HEAD_SHA -- batten release path --strict
      - uses: sequoia-pgp/fast-forward@ea7628bedcb0b0b96e94383ada458d812fca4979 # v1.0.0
";

const RELEASE_GUARD: &str = r#"
name: release-guard
on:
  schedule:
    - cron: "17 * * * *"
jobs:
  settings:
    runs-on: ubuntu-latest
    steps:
      - run: batten ci step --arg-env GITHUB_SHA -- batten release path --post
      - run: batten release settings
  pinned:
    runs-on: ubuntu-latest
    steps:
      - run: batten ci step --arg-env PIN -- gh release edit --prerelease=false --latest
"#;

/// The sound tree, carrying the release path, with `edits` applied as
/// `(workflow file, from, to)` replacements, each asserted to apply.
fn release_tree(name: &str, edits: &[(&str, &str, &str)]) -> PathBuf {
    let root = sound(name);
    let mut files = vec![
        ("ci.yml", RELEASE_CI.to_owned()),
        ("release-artifacts.yml", RELEASE_ARTIFACTS.to_owned()),
        ("release-land.yml", RELEASE_LAND.to_owned()),
        ("auto-release-land.yml", RELEASE_CUT.to_owned()),
        ("fast-forward.yml", RELEASE_LANDER.to_owned()),
        ("release-guard.yml", RELEASE_GUARD.to_owned()),
    ];
    for (file, from, to) in edits {
        let entry = files
            .iter_mut()
            .find(|(name, _)| name == file)
            .expect("the edit names a fixture workflow");
        assert!(
            entry.1.contains(from),
            "{file} carries the text the case edits: {from}"
        );
        entry.1 = entry.1.replacen(from, to, 1);
    }
    for (file, text) in files {
        common::write(&root, &format!(".github/workflows/{file}"), &text);
    }
    common::write(
        &root,
        "mise.toml",
        &manifest_with(
            "CI_REQUIRED_CHECKS = \"ci,musl,final\"",
            "CI_REQUIRED_CHECKS = \"ci,musl,batten-check,final\"",
        ),
    );
    root
}

fn wire_wrong(name: &str, edits: &[(&str, &str, &str)]) -> bool {
    verdicts_raised(&release_tree(name, edits)).contains(&String::from("release wire wrong"))
}

#[test]
fn the_release_path_fixture_is_clean() {
    let root = release_tree("release-sound", &[]);
    let found = findings(&root);
    assert!(
        found.is_empty(),
        "the sound release tree is clean: {found:?}"
    );
}

#[test]
fn only_the_predicate_posts_release_path() {
    assert!(wire_wrong(
        "release-rogue-poster",
        &[(
            "fast-forward.yml",
            "      - run: batten release in-flight",
            "      - run: batten release path HEAD --post\n      - run: batten release in-flight",
        )],
    ));
}

#[test]
fn latest_is_set_only_after_the_fast_forward() {
    assert!(wire_wrong(
        "release-early-latest",
        &[(
            "release-land.yml",
            "      - run: batten ci step --arg-env SHA -- batten release path --post\n",
            "      - run: batten ci step --arg-env SHA -- batten release path --post\n      - run: batten ci step --arg-env TAG -- gh release edit --latest\n",
        )],
    ));
}

#[test]
fn every_main_writer_is_serialised() {
    assert!(wire_wrong(
        "release-unserialised",
        &[("fast-forward.yml", "      queue: max\n", "")],
    ));
}

#[test]
fn every_clobber_is_draft_guarded_and_every_delete_is_discard() {
    assert!(wire_wrong(
        "release-unguarded",
        &[(
            "release-artifacts.yml",
            "      - run: batten ci step --arg-env SHA --arg-env TAG -- batten release guard --sha\n",
            "",
        )],
    ));
    assert!(wire_wrong(
        "release-gh-delete",
        &[(
            "release-guard.yml",
            "      - run: batten release settings",
            "      - run: batten release settings\n      - run: gh release delete v1.0.0 --cleanup-tag",
        )],
    ));
}

#[test]
fn no_workflow_creates_a_release_tag() {
    for (name, step) in [
        ("release-git-tag", "      - run: git tag v1.0.0"),
        ("release-mise-release", "      - run: mise run release"),
        (
            "release-tag-push",
            "      - run: git push origin refs/tags/v1.0.0",
        ),
    ] {
        assert!(
            wire_wrong(
                name,
                &[(
                    "release-guard.yml",
                    "      - run: batten release settings",
                    &format!("      - run: batten release settings\n{step}"),
                )],
            ),
            "{step}"
        );
    }
}

#[test]
fn every_lander_and_the_cut_check_the_freeze() {
    assert!(wire_wrong(
        "release-lander-unfrozen",
        &[(
            "fast-forward.yml",
            "      - run: batten release in-flight --workflow release-artifacts.yml\n",
            "",
        )],
    ));
}

/// `wire_wrong` for a lander without the freeze, under the engine pin `pin`
/// (CLOUD-2515, CLOUD-2548).
fn unfrozen_lander_wire_wrong(name: &str, pin: &str) -> bool {
    let root = release_tree(
        name,
        &[(
            "fast-forward.yml",
            "      - run: batten release in-flight --workflow release-artifacts.yml\n",
            "",
        )],
    );
    common::write(&root, "batten.toml", &format!("version = 1\n{pin}\n"));
    verdicts_raised(&root).contains(&String::from("release wire wrong"))
}

/// THE FREEZE IS OWED AT EVERY RELEASE PIN (CLOUD-2548). The landers carry the
/// step since `main` pins the release that ships the verb, so the arm reads no
/// release number at all: a pin before that release (216), the one `main` holds
/// (217) and the next (218) refuse a lander without it alike.
#[test]
fn every_release_pin_arms_the_freeze() {
    assert!(unfrozen_lander_wire_wrong(
        "release-lander-pinned-216",
        "engine = { release = \"v0.0.216\" }",
    ));
    assert!(unfrozen_lander_wire_wrong(
        "release-lander-pinned-217",
        "engine = { release = \"v0.0.217\" }",
    ));
    assert!(unfrozen_lander_wire_wrong(
        "release-lander-pinned-218",
        "engine = { release = \"v0.0.218\" }",
    ));
}

/// A source pin never lands, so it arms nothing (CLOUD-2515).
#[test]
fn a_source_pin_arms_no_freeze() {
    assert!(!unfrozen_lander_wire_wrong(
        "release-lander-source-pinned",
        &format!("engine = {{ source = \"{}\" }}", "0".repeat(64)),
    ));
}

#[test]
fn the_cut_and_release_pr_are_gated_on_settings() {
    assert!(wire_wrong(
        "release-cut-ungated",
        &[(
            "auto-release-land.yml",
            "      - run: batten release settings --last-run release-guard.yml\n",
            "",
        )],
    ));
    let root = release_tree("release-pr-ungated", &[]);
    common::write(
        &root,
        ".github/workflows/release-plz.yml",
        "name: release-plz\non:\n  push:\n    branches: [main]\njobs:\n  release-plz:\n    runs-on: ubuntu-latest\n    steps:\n      - run: mise run release-pr\n",
    );
    assert!(verdicts_raised(&root).contains(&String::from("release wire wrong")));
}

#[test]
fn land_checks_out_main_and_patches_with_the_pat() {
    assert!(wire_wrong(
        "release-land-sha",
        &[(
            "release-land.yml",
            "          ref: main",
            "          ref: ${{ inputs.sha }}",
        )],
    ));
    assert!(wire_wrong(
        "release-land-token",
        &[(
            "release-land.yml",
            "          GH_TOKEN: ${{ secrets.RELEASE_PLZ_TOKEN }}",
            "          GH_TOKEN: ${{ secrets.GITHUB_TOKEN }}",
        )],
    ));
}

#[test]
fn the_cut_pushes_the_bump_with_the_pat() {
    assert!(wire_wrong(
        "release-bump-token",
        &[(
            "auto-release-land.yml",
            "          BATTEN_GITHUB_TOKEN: ${{ secrets.RELEASE_PLZ_TOKEN }}",
            "          BATTEN_GITHUB_TOKEN: ${{ github.token }}",
        )],
    ));
}

#[test]
fn only_the_cut_dispatches_release_artifacts() {
    // A SECOND COPY OF THE CUT, so the one-dispatcher arm is the only wire it
    // breaks. A dispatcher bolted onto another job also owes the freeze, the
    // cut's gates and serialisation, and those arms share the verdict: they
    // would hold a mutant of this one green.
    let root = release_tree("release-second-dispatcher", &[]);
    common::write(&root, ".github/workflows/second-cut.yml", RELEASE_CUT);
    let raised = verdicts_raised(&root);
    assert!(
        raised.iter().any(|v| v == "release wire wrong"),
        "a second dispatcher of the build should be refused: {raised:?}"
    );
}

#[test]
fn ci_grades_with_mains_predicate() {
    assert!(wire_wrong(
        "release-head-predicate",
        &[("ci.yml", " --manifest-path trunk-predicate/Cargo.toml", "")],
    ));
}

#[test]
fn ci_grades_the_pr_head_sha() {
    assert!(wire_wrong(
        "release-merge-ref",
        &[(
            "ci.yml",
            "HEAD_SHA: ${{ github.event.pull_request.head.sha }}",
            "HEAD_SHA: ${{ github.sha }}",
        )],
    ));
}

#[test]
fn cleanup_runs_only_on_build_failure() {
    assert!(wire_wrong(
        "release-cleanup-after-land",
        &[(
            "release-artifacts.yml",
            "    needs: [dist]\n",
            "    needs: [dist, bake]\n",
        )],
    ));
}

#[test]
fn final_fails_on_an_unverified_pin_before_b2() {
    assert!(wire_wrong(
        "release-unsealed",
        &[("ci.yml", " --seal release-guard.yml", "")],
    ));
}

#[test]
fn a_publish_or_draft_without_its_flag_is_refused() {
    assert!(wire_wrong(
        "release-bare-publish",
        &[(
            "release-land.yml",
            "gh release edit --draft=false --prerelease --latest=false",
            "gh release edit --draft=false",
        )],
    ));
}

/// A workflow under `.github/workflows`, parsed.
fn workflow_doc(name: &str) -> yaml_rust2::Yaml {
    let text =
        batten::fsio::stream::source_text(common::at_root(&format!(".github/workflows/{name}")))
            .expect("the workflow reads");
    yaml_rust2::YamlLoader::load_from_str(&text)
        .expect("the workflow parses")
        .remove(0)
}

/// What a job BUILDS, resolved through a local reusable workflow: the file
/// whose legs run, and each leg's target, runner, job env and build-step env.
/// A job that calls `./.github/workflows/X.yml` builds X's legs, so two callers
/// of one file are one process by construction.
fn build_legs(file: &str, job: &str) -> (String, Vec<String>) {
    let doc = workflow_doc(file);
    let node = &doc["jobs"][job];
    if let Some(called) = node["uses"].as_str() {
        let file = called
            .strip_prefix("./.github/workflows/")
            .expect("a local reusable workflow");
        let callee = workflow_doc(file);
        let (name, _) = callee["jobs"]
            .as_hash()
            .unwrap()
            .iter()
            .find(|(_, job)| !job["strategy"]["matrix"].is_badvalue())
            .expect("the called workflow has a matrix job");
        return build_legs(file, name.as_str().unwrap());
    }
    let matrix = &node["strategy"]["matrix"];
    let mut legs: Vec<String> = match matrix["include"].as_vec() {
        Some(include) => include
            .iter()
            .map(|leg| {
                format!(
                    "{} on {}",
                    leg["target"].as_str().unwrap(),
                    leg["runner"].as_str().unwrap_or("?")
                )
            })
            .collect(),
        None => matrix["target"]
            .as_vec()
            .unwrap()
            .iter()
            .map(|target| {
                format!(
                    "{} on {}",
                    target.as_str().unwrap(),
                    node["runs-on"].as_str().unwrap_or("?")
                )
            })
            .collect(),
    };
    legs.sort();
    let build = node["steps"]
        .as_vec()
        .unwrap()
        .iter()
        .find(|step| step["id"].as_str() == Some("dist"))
        .expect("a leg builds");
    let shape = format!(
        "{file} env={:?} build={:?} {:?}",
        node["env"], build["env"], build["run"]
    );
    (shape, legs)
}

/// THE DEV PRE-RELEASE IS THE RELEASE BUILD (CLOUD-2903, CLOUD-2989): the
/// dispatched dev build and the release's `dist` job resolve to the same
/// legs, runners, env, build step and flags, and those legs are exactly the
/// targets `dist-workspace.toml` releases. A target added to one process and
/// not the other, or to the plan and not the build, reddens here.
#[test]
fn the_dev_prerelease_builds_exactly_what_the_release_builds() {
    let release = build_legs("release-artifacts.yml", "dist");
    let dev = build_legs("dev-prerelease.yml", "build");
    assert_eq!(dev, release, "the dev pre-release forks the release build");
    let plan: toml::Table = toml::from_str(
        &batten::fsio::stream::source_text(common::at_root("dist-workspace.toml")).unwrap(),
    )
    .unwrap();
    let mut planned: Vec<&str> = plan["dist"]["targets"]
        .as_array()
        .unwrap()
        .iter()
        .map(|target| target.as_str().unwrap())
        .collect();
    planned.sort_unstable();
    let mut built: Vec<&str> = release
        .1
        .iter()
        .map(|leg| leg.split(' ').next().unwrap())
        .collect();
    built.sort_unstable();
    assert_eq!(built, planned, "the build is not the cargo-dist plan");
    // The callers differ only in the channel: the release's tag, the dev's pr.
    let inputs = |file: &str, job: &str| -> Vec<String> {
        workflow_doc(file)["jobs"][job]["with"]
            .as_hash()
            .map_or_default(|with| {
                with.keys()
                    .filter_map(|key| key.as_str().map(str::to_owned))
                    .collect()
            })
    };
    assert_eq!(inputs("release-artifacts.yml", "dist"), ["sha", "tag"]);
    assert_eq!(inputs("dev-prerelease.yml", "build"), ["sha", "pr"]);
}
