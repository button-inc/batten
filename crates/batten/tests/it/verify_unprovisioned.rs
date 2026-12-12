//! `verify` over a tree whose toolchain was never provisioned (CLOUD-1683).
//!
//! # The defect, measured rather than reasoned
//!
//! Three times in one container, `mise install` wrote `mise ERROR` as its last
//! line and exited **0** — twice on a credential failure the fetch could not
//! recover from. `session:install`'s `|| { …; exit 1; }` arm cannot fire on a
//! zero, so provisioning reported success over a tree with no toolchain. With
//! the toolchain absent, `mise run verify` ALSO returned 0 and did not run, so a
//! branch carrying no claim receipt at all was reported green and the gate that
//! would have refused it never executed.
//!
//! That is non-negotiable rule 5 defeated at the one place it cannot be
//! observed: a green that cannot be falsified.
//!
//! # What this suite proves, and what it does NOT
//!
//! The row's §7 asks for one case — "a tree with the toolchain deliberately
//! unprovisioned must make `verify` exit non-zero". What ships proves that as a
//! **composition of two halves**, and saying so here is the point rather than a
//! hedge:
//!
//! 1. the PREDICATE exits non-zero on a deliberately unprovisioned tree, driven
//!    over the compiled binary against a probe reading the case supplies; and
//! 2. `verify` ROUTES through that predicate, in a guard that stops before any
//!    receipt is written — read off the committed manifest as text.
//!
//! **CHANGED BY CLOUD-1991**: `[tasks."toolchain-check"]` no longer pipes a
//! probe into half 1's verb; it asks `mise install --dry-run-code`, the runner's
//! own form of the same question, which exits 1 where anything would still
//! install. Half 1 stays the verb's contract for a consumer holding a probe, and
//! the task's spelling is pinned by
//! `the_task_asks_the_runner_whether_anything_would_still_install`.
//!
//! What no case here runs is an end-to-end `mise run verify` on an unprovisioned
//! container. That pulls the reclaim, the fetch and the whole gate set, and is
//! environment-dependent by construction, so it does not belong in this lane.
//! **The gap that leaves**: a change to the tool runner's own task resolution, or
//! to `verify`'s shell semantics, could break the composition while both halves
//! stay green. The row's acceptance is discharged by an OBSERVED run recorded on
//! it, not by this suite — do not read these cases as proving more than the two
//! propositions above.
//!
//! # Why the failing condition is supplied rather than produced
//!
//! `rules/rust.md`: where the environment cannot produce the failing condition,
//! extract the decision and test it directly. A genuinely unprovisioned container
//! cannot be created inside a test that needs a toolchain to run at all — so the
//! probe reading is handed in, which is possible precisely BECAUSE the verb
//! decides over stdin instead of fetching. The caller-fetches-gate-decides split
//! buys the read-only allowlist row and the hermetic test with one decision. The
//! pure halves — which tools the manifest declares, which the probe reports, and
//! the difference — are unit-tested beside the code in `crates/batten/src/doctor.rs`.

#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use batten::capture::StreamedChild as _;
use std::path::Path;

use crate::common;

/// A manifest declaring two tools, in the three spellings the table really uses:
/// a plain string pin, an inline table, and a backend-prefixed quoted key.
const MANIFEST: &str = r#"[tools]
rust = { version = "1.98.0", components = "rustfmt,clippy" }
hk = "1.56.1"
"aqua:cli/cli" = "2.98.0"

[env]
UNRELATED = "1"
"#;

/// A probe reporting every tool the manifest above declares as installed.
const ALL_INSTALLED: &str = r#"{
  "rust": [{"version": "1.98.0", "installed": true}],
  "hk": [{"version": "1.56.1", "installed": true}],
  "aqua:cli/cli": [{"version": "2.98.0", "installed": true}]
}"#;

/// The same probe with one tool requested and never fetched — the state a failed
/// install leaves, and the one nothing in this tree could previously see.
const ONE_MISSING: &str = r#"{
  "rust": [{"version": "1.98.0", "installed": true}],
  "hk": [{"version": "1.56.1", "installed": false}],
  "aqua:cli/cli": [{"version": "2.98.0", "installed": true}]
}"#;

/// A scratch directory carrying `manifest`.
///
/// **No git repository, and that is a property of the verb rather than a
/// shortcut.** `doctor toolchain` opens the path it was handed and parses the
/// document on its stdin; it resolves no repository root, reads no committed
/// authority and spawns nothing, so a fixture forking one would be asserting
/// about machinery this verb does not touch. It also keeps these cases off
/// `fixture-forks`, which is right to refuse a hand-rolled `git init` — the gate
/// named this file twice while the fork was here, and the fork was the defect.
fn bench(name: &str, manifest: &str) -> std::path::PathBuf {
    let dir = common::scratch_repo(name);
    common::write(&dir, "mise.toml", manifest);
    dir
}

/// Ask the compiled binary, handing it `probe` on stdin the way the task does.
fn toolchain(dir: &Path, manifest: &str, probe: &str) -> (i32, String) {
    use std::io::Write as _;

    let mut child = common::batten()
        .args(["doctor", "toolchain", manifest])
        .current_dir(dir)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("run batten doctor toolchain");
    child
        .stdin
        .take()
        .expect("the probe channel is open")
        .write_all(probe.as_bytes())
        .expect("hand the probe over");
    let output = child.streamed_wait().expect("the verb exited");
    (
        output.status.code().expect("the verb exited"),
        common::stdout(&output),
    )
}

// ─── The engine's half: what the predicate answers ──────────────────────────

/// CLOUD-1683. THE DISCRIMINATING CASE, and the row's §7 is explicit that it has
/// to be the real one: a test asserting only that a provisioned tree passes
/// cannot tell this defect from its absence, which is precisely the sensor that
/// was missing.
#[test]
fn a_declared_tool_that_is_not_installed_makes_the_toolchain_check_exit_non_zero() {
    let dir = bench("toolchain-missing", MANIFEST);
    let (code, said) = toolchain(&dir, "mise.toml", ONE_MISSING);
    assert_ne!(
        code, 0,
        "an unprovisioned tree must not report success: {said}"
    );
    assert!(
        said.contains("toolchain-unprovisioned"),
        "the refusal names its reason: {said}"
    );
}

/// CLOUD-1683. The anti-vacuity partner. Without it the case above passes over a
/// check that refuses everything, which would be a gate that decides nothing.
#[test]
fn a_tree_whose_every_declared_tool_resolves_is_silent() {
    let dir = bench("toolchain-provisioned", MANIFEST);
    let (code, said) = toolchain(&dir, "mise.toml", ALL_INSTALLED);
    assert_eq!(code, 0, "a provisioned tree passes: {said}");
    assert!(said.contains("toolchain ok"), "and says so: {said}");
}

/// CLOUD-1683, and CLOUD-1317's rule: a diagnosis nobody can act on is a sensor,
/// not a check. A reader who learns only that something is missing has to
/// re-derive which.
#[test]
fn the_refusal_names_which_declared_tool_is_missing_and_not_merely_that_one_is() {
    let dir = bench("toolchain-names", MANIFEST);
    let (_, said) = toolchain(&dir, "mise.toml", ONE_MISSING);
    assert!(said.contains("hk"), "the missing tool is named: {said}");
    assert!(
        !said.contains("aqua:cli/cli"),
        "and an installed one is not: {said}"
    );
}

/// CLOUD-1683. FAIL CLOSED, and this is the arm that inverts every other
/// could-not-look in `doctor`. Elsewhere an unreadable answer is not evidence of
/// a defect; here the probe being unrunnable is produced BY the state being
/// checked for, so reading it as a pass would restore the property the row exists
/// to remove — the broken path and the working path answering identically.
#[test]
fn a_probe_that_answered_nothing_is_unprovisioned_rather_than_a_pass() {
    let dir = bench("toolchain-no-runner", MANIFEST);
    // What the task's pipe delivers when the runner could not run at all: the
    // probe writes nothing and its exit status is lost to the pipe. That is the
    // state being checked for, so it must not read as health.
    let (code, said) = toolchain(&dir, "mise.toml", "");
    assert_ne!(
        code, 0,
        "a container with no runner is not provisioned: {said}"
    );
    assert!(
        said.contains("toolchain-unreadable"),
        "and says which reading it took: {said}"
    );
}

/// CLOUD-1683. A manifest that cannot be read is the same reading, reached by a
/// different route — and it must not be confused with a manifest declaring
/// nothing, which is a legitimate pass.
#[test]
fn a_manifest_that_cannot_be_read_is_unprovisioned_rather_than_a_pass() {
    let dir = bench("toolchain-no-manifest", MANIFEST);
    let (code, said) = toolchain(&dir, "absent.toml", ALL_INSTALLED);
    assert_ne!(code, 0, "an unreadable manifest is not a pass: {said}");
    assert!(
        said.contains("toolchain-unreadable"),
        "and says which reading it took: {said}"
    );
}

/// CLOUD-1683. `doctor` never mints a policy verdict — a mediating harness reads
/// `2` as a deny, and "this checkout was never provisioned" is not "policy says
/// no". The sub-verb inherits the parent's promise rather than re-deciding it.
#[test]
fn an_unprovisioned_toolchain_is_never_reported_as_a_policy_verdict() {
    let dir = bench("toolchain-code", MANIFEST);
    let (code, said) = toolchain(&dir, "mise.toml", ONE_MISSING);
    assert_eq!(code, 1, "usage, never the policy verdict 2: {said}");
}

/// CLOUD-1683. The three key spellings the real table uses are read identically,
/// because the difference between them is entirely on the right-hand side. A
/// parse that handled only the plain-string form would silently ignore most of
/// this repository's own tools.
#[test]
fn a_backend_prefixed_and_an_inline_table_key_are_both_read() {
    let probe = r#"{"hk": [{"version": "1.56.1", "installed": true}]}"#;
    let dir = bench("toolchain-key-shapes", MANIFEST);
    let (code, said) = toolchain(&dir, "mise.toml", probe);
    assert_ne!(code, 0, "two of the three are missing: {said}");
    assert!(
        said.contains("rust"),
        "the inline-table key is read: {said}"
    );
    assert!(
        said.contains("aqua:cli/cli"),
        "the backend-prefixed key is read: {said}"
    );
}

/// CLOUD-1683. THE REFUSING ARM'S `-J` DOCUMENT, pinned because it was broken
/// and the healthy arm hid it. `Toolchain` is internally tagged, and an internal
/// tag cannot be written into a sequence — so the first draft, whose refusing
/// variant was a newtype holding a `Vec`, serialized fine when everything was
/// installed and failed at exactly the moment it had something to report. A
/// case that only asked the clean arm for JSON would have passed over it.
#[test]
fn the_refusing_arm_emits_a_json_document_and_not_an_internal_failure() {
    let dir = bench("toolchain-json", MANIFEST);
    let (code, said) = {
        use std::io::Write as _;
        let mut child = common::batten()
            .args(["doctor", "toolchain", "mise.toml", "-J"])
            .current_dir(&dir)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("run batten doctor toolchain -J");
        child
            .stdin
            .take()
            .expect("the probe channel is open")
            .write_all(ONE_MISSING.as_bytes())
            .expect("hand the probe over");
        let output = child.streamed_wait().expect("the verb exited");
        (
            output.status.code().expect("the verb exited"),
            common::stdout(&output),
        )
    };
    assert_eq!(code, 1, "still the usage answer: {said}");
    let parsed: serde_json::Value = serde_json::from_str(&said)
        .unwrap_or_else(|error| panic!("`-J` is parseable: {error}: {said}"));
    assert_eq!(parsed["state"], "unprovisioned", "the tag survives: {said}");
    assert_eq!(
        parsed["missing"][0], "hk",
        "and so does the subject: {said}"
    );
}

/// CLOUD-1683. Output is a pointer (rule 4): the declared keys are identifiers
/// out of the consumer's own manifest, and an install path is per-machine content
/// that would defeat §6 byte-stability besides.
#[test]
fn the_refusal_carries_no_install_path() {
    let probe = r#"{
      "hk": [{"version": "1.56.1", "installed": false,
              "install_path": "/root/.local/share/mise/installs/hk/1.56.1"}]
    }"#;
    let dir = bench("toolchain-pointer", MANIFEST);
    let (_, said) = toolchain(&dir, "mise.toml", probe);
    assert!(
        !said.contains("/root/.local"),
        "no install path reaches the report: {said}"
    );
}

// ─── The declaration's half: what the committed manifest actually says ──────

/// The table of one task in the committed manifest, header to next header.
///
/// Through `common::task_block` (CLOUD-1914), the sweep's own boundary. It
/// matches both header spellings (bare `[tasks.verify]` and quoted
/// `[tasks."session:install"]`) and anchors each to its own line. The manifest's
/// prose names `[tasks.verify]` hundreds of lines above the table, and this file's
/// earlier private copy learned both of those facts the hard way. That was caught by
/// `the_extracted_verify_body_is_the_task_and_not_the_whole_file`, which is why the
/// case exists: every other assertion in this tier is a `contains` over this string.
fn task_body(name: &str) -> String {
    common::task_block(name).unwrap_or_else(|| panic!("{name} is a declared task"))
}

/// The groups `[land] groups` runs, each `NAME=N` read as its NAME, in order
/// (CLOUD-3129): the lap's own sequence since the `verify` task chain retired.
fn lap_groups() -> Vec<String> {
    let config = common::committed_config_text();
    let block: String = config
        .lines()
        .skip_while(|line| *line != "[land]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .flat_map(|line| [line, "\n"])
        .collect();
    let land: toml::Table = toml::from_str(&block).expect("the `[land]` block parses");
    land.get("groups")
        .and_then(toml::Value::as_array)
        .expect("`[land] groups`")
        .iter()
        .filter_map(toml::Value::as_str)
        .map(|entry| entry.split('=').next().unwrap_or(entry).to_owned())
        .collect()
}

/// One committed step row by id.
fn step_row(id: &str) -> toml::Value {
    common::committed_steps()
        .into_iter()
        .find(|row| row.get("id").and_then(toml::Value::as_str) == Some(id))
        .unwrap_or_else(|| panic!("a `{id}` row"))
}

/// A row's field as words: its `run` argv or its `depends_on` ids.
fn words(row: &toml::Value, field: &str) -> Vec<String> {
    row.get(field)
        .and_then(toml::Value::as_array)
        .map_or_default(|words| {
            words
                .iter()
                .filter_map(toml::Value::as_str)
                .map(ToOwned::to_owned)
                .collect()
        })
}

/// The ids of the lap's entry rows in declaration order.
fn entry_ids() -> Vec<String> {
    common::committed_steps()
        .iter()
        .filter(|row| row.get("group").and_then(toml::Value::as_str) == Some("verify-entry"))
        .filter_map(|row| {
            row.get("id")
                .and_then(toml::Value::as_str)
                .map(str::to_owned)
        })
        .collect()
}

/// CLOUD-1683. THE ANTI-VACUITY CASE for this whole tier, and the one the
/// declared mutation must redden: every assertion below is a `contains` over an
/// extracted body, so an extraction that silently went empty would pass them all.
#[test]
fn the_extracted_verify_body_is_the_task_and_not_the_whole_file() {
    // THE EXTRACTION, OVER A TASK THAT STILL EXISTS (CLOUD-3129): `verify`
    // retired, and `session:install` is the other body this tier reads.
    let body = task_body("session:install");
    assert!(!body.is_empty(), "the body was found");
    assert!(
        body.starts_with("[tasks.\"session:install\"]"),
        "and it is the task's own table, not a neighbouring one: {body}"
    );
    assert_eq!(
        body.matches("\n[tasks.").count(),
        0,
        "and it stops at the next table rather than running on"
    );
}

/// CLOUD-1702. THE BASE A SPECULATIVE LAP IS JUDGED AGAINST.
///
/// `verify:gated` arms two gates with a base ref, and both used to name
/// `origin/main` unconditionally on a premise the body itself states: that
/// `verify` has already refused any branch not rebased on current trunk, so the
/// task is a function of (commit, current trunk). A speculative lap breaks that
/// premise — `land` replays the branch onto the lease holder's UNLANDED commits —
/// and judging that tree against trunk charges the holder's weakenings and the
/// holder's commits to the BORROWER.
///
/// It refuses rather than merely misreports, because an admission reads only the
/// asked-ledger lines added since the base (CLOUD-1078): against trunk, the
/// holder's weakenings are charged to the borrower, whose ledger answered none of
/// them.
///
/// Both halves are asserted, because arming only one leaves the other charging
/// the same borrowed commits: `commit-lint`'s instance is already in this
/// repository's cost record as CLOUD-1775's lost lap, *28 commits claim no
/// CLOUD-N issue*.
///
/// THE ARMING IS DATA NOW (CLOUD-843): each gate is reached through a wrapper
/// task whose `env` carries the base, and `verify:gated` runs the wrapper — so the
/// line asserted is the wrapper's `env`, and the gate set is asserted to reach it.
///
/// Fails by: restoring either literal, which is the state five laps over four
/// borrowed tips were measured in on 2026-09-25/26.
#[test]
fn both_base_armed_gates_read_the_base_the_lap_actually_borrowed() {
    // THE ENGINE'S BASE, SPELLED ON THE ROW (CLOUD-2974): no task arms a base
    // any more; each gate's row reads `${BATTEN_LAP_BASE}`, which `step`
    // computes from the lap's bet where the row reads it.
    // AND THE LAP RUNS BOTH (CLOUD-3129): each row's group is one `[land]
    // groups` names, so the lap reaches the row with no task between.
    let lap = lap_groups();
    for (id, spelled) in [
        ("config-lint:base", "${BATTEN_LAP_BASE}"),
        ("commit-check", "${BATTEN_LAP_BASE}..HEAD"),
    ] {
        let row = step_row(id);
        let group = row
            .get("group")
            .and_then(toml::Value::as_str)
            .unwrap_or_default();
        assert!(
            lap.iter().any(|run| run == group),
            "the lap runs `{id}`'s group: {lap:?}"
        );
        let argv = words(&row, "run");
        assert!(
            argv.iter().any(|word| word == spelled),
            "{id} must read the base the lap borrowed, or a speculative lap \
             charges the holder's diff to this branch: {argv:?}"
        );
    }
}

/// CLOUD-1702's MIRROR, and without it the case above is satisfied by dropping
/// the base entirely — which is the dead-gate class, not a fix.
///
/// An unspeculated lap and CI both leave `BATTEN_SPEC_BASE` unset, so the base
/// has to fall back to the merge base with the trunk; with a bet, it is the merge
/// base with the bet. Asked of the engine itself (`step lap-base`), since that is
/// what a row's `${BATTEN_LAP_BASE}` expands from (CLOUD-2973).
///
/// Fails by: an empty base with no bet (the gate judges nothing), or the bet
/// ignored where one is live.
#[test]
fn an_unspeculated_lap_still_falls_back_to_trunk() {
    let dir = common::scratch_repo("lap-base-fallback");
    let commit = |name: &str| {
        common::write(&dir, name, name);
        common::git_in(&dir, &["add", name]);
        common::git_in(&dir, &["commit", "-qm", name]);
        common::git_in(&dir, &["rev-parse", "HEAD"])
            .trim()
            .to_owned()
    };
    let trunk = commit("trunk.txt");
    let origin = dir.to_string_lossy().into_owned();
    common::git_in(&dir, &["remote", "add", "origin", &origin]);
    common::git_in(&dir, &["update-ref", "refs/remotes/origin/main", &trunk]);
    common::git_in(
        &dir,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    let bet = commit("bet.txt");
    common::git_in(&dir, &["branch", "bet"]);
    commit("work.txt");
    let lap_base = |spec: Option<&str>| {
        let mut command = common::batten();
        command
            .current_dir(&dir)
            .args(["step", "lap-base"])
            .env_remove("BATTEN_LAP_BASE")
            .env_remove("BATTEN_SPEC_BASE");
        if let Some(spec) = spec {
            command.env("BATTEN_SPEC_BASE", spec);
        }
        let output = command.streamed_output().expect("run step lap-base");
        assert!(output.status.success(), "{}", common::stderr(&output));
        common::stdout(&output).trim().to_owned()
    };
    assert_eq!(
        lap_base(None),
        trunk,
        "no bet: the merge base with the trunk"
    );
    assert_eq!(
        lap_base(Some("bet")),
        bet,
        "a live bet: the merge base with it"
    );
}

/// CLOUD-1683. The load-bearing ordering. An unprovisioned tree has to stop
/// BEFORE the receipt question, because that question is asked through a compile
/// entry point: on a tree with no toolchain it fails for the wrong reason and is
/// reported as "no VALID claim receipt", which is the misattribution one layer up
/// from the one this row closes.
#[test]
fn the_verify_mapper_refuses_an_unprovisioned_toolchain_before_it_reads_any_receipt() {
    // THE LAP'S ENTRY, NOT A TASK BODY (CLOUD-3129): the entry is the lap's
    // first group, so it precedes every gate, and its rows run in order.
    let entry = entry_ids();
    let at = |id: &str| {
        entry
            .iter()
            .position(|row| row == id)
            .unwrap_or_else(|| panic!("the entry asks `{id}`: {entry:?}"))
    };
    assert!(
        at("toolchain-check") < at("claim-status"),
        "the toolchain precedes the receipt"
    );
    assert_eq!(
        lap_groups().first().map(String::as_str),
        Some("verify-entry"),
        "and the entry precedes the gate groups that write one"
    );
}

/// CLOUD-2233. The launcher re-provisions its Stop hook mid-session, after the
/// session-start repair ran, so `hooks-wiring-check` refused byte-identical trees
/// lap after lap — accurately, because a live second decider existed. The repair
/// therefore runs where the gate reads the surface: before the gate set, with the
/// tree's own binary. Removing the step, or moving it after the gate set,
/// reintroduces the measured refusal.
#[test]
fn the_hook_surface_is_reclaimed_before_the_gate_set_judges_it() {
    // AN ENTRY ROW (CLOUD-3129): the entry is the lap's first group, so the
    // repair precedes every gate; `batten` as argv[0] is the lap's own engine.
    assert!(
        entry_ids().iter().any(|id| id == "wiring-reclaim"),
        "the entry repairs the hook surface: {:?}",
        entry_ids()
    );
    assert_eq!(
        words(&step_row("wiring-reclaim"), "run"),
        ["batten", "wiring", "reclaim", "-y"]
    );
    assert_eq!(
        lap_groups().first().map(String::as_str),
        Some("verify-entry")
    );
}

/// CLOUD-1683. A STOP, NEVER A LAP. The precondition is its own step of the
/// sequence, and a refused step ends `verify` with that step's code — which
/// `doctor toolchain` spells `1`, never the policy verdict `2`
/// (`an_unprovisioned_toolchain_is_never_reported_as_a_policy_verdict`). `land`
/// laps on a `2` only where its own read of the base agrees (CLOUD-843), so
/// nothing about an unprovisioned container reaches the rebase race either way.
#[test]
fn the_toolchain_precondition_is_a_stop_and_not_a_rebase_lap() {
    // ONE WHOLE ROW, AND THE REST OF THE ENTRY WAITS ON IT (CLOUD-3129): a red
    // row skips the rows that depend on it, as the task's failing step ended it.
    assert!(entry_ids().iter().any(|id| id == "toolchain-check"));
    assert_eq!(
        words(&step_row("land-placed"), "depends_on"),
        ["toolchain-check"]
    );
}

/// CLOUD-1683. THROUGH THE TASK RUNNER, so the manifest operand travels in the
/// consumer's own task body rather than in `verify`'s: the step names the task
/// and nothing reaches the verb directly.
#[test]
fn the_toolchain_precondition_is_invoked_through_the_task_runner() {
    // THE ROW CARRIES THE CONSUMER'S OWN COMMAND (CLOUD-3129): the tool's
    // lockfile probe under the project scope, and never the engine's verb.
    let run = words(&step_row("toolchain-check"), "run");
    assert!(
        run.iter().any(|word| word == "--dry-run-code"),
        "the row asks the toolchain the question: {run:?}"
    );
    assert!(
        !run.iter().any(|word| word == "doctor"),
        "the row does not reach the verb directly: {run:?}"
    );
}

/// CLOUD-1683. The install half. The check after the install is what turns the
/// lying zero into a non-zero; a genuine non-zero from the install itself still
/// stops the step.
///
/// CHANGED BY CLOUD-1991, which retired the shell guard: the run is an argv
/// sequence, and mise stops a sequence at its first failing entry with that
/// entry's exit code. So the non-zero arm is the ORDER — the install first, the
/// toolchain check after it — rather than a spelled `exit 1`.
#[test]
fn the_install_step_cannot_report_success_over_a_sub_invocation_that_failed() {
    let body = common::task_value(&task_body("session:install"), "run");
    let install = body.find("mise install").expect("the install runs");
    let check = body
        .find("mise run toolchain-check")
        .expect("and the zero-exit failure this row exists for is caught after it");
    assert!(
        install < check,
        "the check reads the outcome of the install, so it runs after it: {body}"
    );
}

/// CLOUD-1683, CHANGED BY CLOUD-1991. The task asks the runner its own
/// could-anything-still-need-installing question, whose non-zero is the refusal:
/// the pipe that handed `batten doctor toolchain` a probe was the task's whole
/// shell body, and the verb stays for a consumer holding a probe. A plain
/// `--dry-run` would report and exit 0 over a missing tool — the lying zero this
/// row exists for — so the code-bearing spelling is the assertion.
#[test]
fn the_task_asks_the_runner_whether_anything_would_still_install() {
    let body = common::task_value(&task_body("toolchain-check"), "run");
    assert!(
        body.contains("mise install --dry-run-code"),
        "the refusal is the runner's exit code, not a report: {body}"
    );
}
