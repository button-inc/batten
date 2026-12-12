//! A report task stays off the landing path, decided by the engine in process
//! over a fixture (CLOUD-582, ported from `mise-tasks/report-only-check.sh`
//! under CLOUD-843; the landing path is `[land] groups` since CLOUD-3129).
//!
//! **What is decidable only here.** `policy/report-only.rego` carries load-time
//! cases pinning the predicate, and each fabricates `input.tree.documents` — so
//! it is green whether or not the engine PARSES `batten.toml` and the workflows
//! at all. A fabricated document asserts that structure into existence.
//
// carried: mise-tasks/report-only-check.sh policy/report-only.rego crates/batten/tests/it/report_only.rs
// carried: tests/report-only-check.bats policy/report-only.rego crates/batten/tests/it/report_only.rs
//
// carried: "the repo's real manifest and workflows are clean today" policy/report-only.rego
// changed: "a report named in [tasks.verify] is refused" policy/report-only.rego the lap runs `[land] groups` since CLOUD-3129, so a report is refused when a row of a lap group runs it; `a_report_run_by_a_lap_row_is_refused` carries it
// carried: "a report run by a pull_request workflow is refused" policy/report-only.rego
// carried: "a report run by a SCHEDULED workflow is the point, not a violation" policy/report-only.rego
// carried: "a longer identifier merely containing the name does not fire" policy/report-only.rego
// carried: "both routes are reported together, not one at a time" policy/report-only.rego
// changed: "a manifest with no [tasks.verify] cannot be judged, and says so" policy/report-only.rego the subject is `[land] groups` since CLOUD-3129; `a_config_with_no_lap_groups_cannot_be_judged_and_says_so` carries it
//
// changed: "the report's output path in verify's body does fire" policy/report-only.rego the shell matched the bare NAME anywhere in verify's span, so `COVERAGE_OUT_DIR` in the body was a hit it had to word-bound away while a genuine mention still fired. The successor asks the invocation question instead — `mise run <task>` — because running it is what makes a report a gate, and an output path that merely names it does not. Strictly narrower and strictly more accurate; `a_longer_identifier_merely_containing_the_name_does_not_fire` is the half that survives
// changed: "a missing manifest is exit 2, never a pass" policy/report-only.rego the shell took the manifest as `$REPORT_ONLY_MANIFEST` and could be pointed at a path that does not exist. The successor's subject is a declared `sources` entry: a glob matching nothing means the rule is not evaluated, and `input.tree.missing` is never populated on the tree surface (CLOUD-1049). The neighbouring could-not-look — a config that parses with no `[land] groups` — IS reachable and is carried above

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::path::PathBuf;

use common::{Fixture, Ran, git_in};

const RULES: &str = "version = 1\n\n\
     [[verdict]]\n\
     id = \"task judge silent\"\n\
     gloss = \"a task runs somewhere its verdict is not wanted\"\n\
     class = \"A report emits a number for a human; binding it to landing makes a gate of a tool's opinion.\"\n\n\
     [[verdict.route]]\n\
     id = \"prose read first\"\n\
     kind = \"document\"\n\
     target = \"AGENTS.md\"\n\n\
     [[verdict]]\n\
     id = \"task guard missing\"\n\
     gloss = \"the task a rule judges against is not declared\"\n\
     class = \"With no lap groups there is nothing to judge a report against, and clean would be a false green.\"\n\n\
     [[verdict.route]]\n\
     id = \"prose read first\"\n\
     kind = \"document\"\n\
     target = \"AGENTS.md\"\n\n\
     [[rule]]\n\
     id = \"gate report silent\"\n\
     kind = \"policy\"\n\
     scope = \"tree\"\n\
     sources = [\"batten.toml\", \".github/workflows/*.yml\"]\n\
     module = \"policy/report-only.rego\"\n\
     severity = \"deny\"\n\n";

/// A repository whose config is [`RULES`] followed by `lap`: a `[land]` table
/// and the `[[step]]` rows it runs.
fn report_repo(name: &str, lap: &str, workflow: Option<&str>) -> PathBuf {
    let mut fixture = Fixture::new(name)
        .config(&format!("{RULES}{lap}"))
        .file("AGENTS.md", "the consumer's own authority\n");
    if let Some(body) = workflow {
        fixture = fixture.file(".github/workflows/report.yml", body);
    }
    let dir = fixture.git().build();
    common::write(
        &dir,
        "policy/report-only.rego",
        &std::fs::read_to_string(common::at_root("policy/report-only.rego")).unwrap(),
    );
    git_in(&dir, &["add", "-A"]);
    git_in(&dir, &["commit", "-q", "-m", "base"]);
    dir
}

fn check(dir: &std::path::Path) -> Ran {
    common::run_in(dir, &["check", "--rule", "gate report silent"])
}

/// A lap of one group whose one row runs `run`.
fn lap(run: &str) -> String {
    format!("[land]\ngroups = [\"g=1\"]\n\n[[step]]\nid = \"r\"\ngroup = \"g\"\nrun = {run}\n")
}

#[test]
fn a_clean_lap_and_workflow_pass() {
    let dir = report_repo(
        "report-clean",
        &lap("[\"mise\", \"run\", \"ci\"]"),
        Some("on:\n  pull_request:\njobs:\n  j:\n    steps:\n      - run: mise run ci\n"),
    );
    let ran = check(&dir);
    assert_eq!(ran.code, 0, "{}", ran.out);
}

/// `#MUTANT report-lap-unread` reddens here: a report run by a row of a lap
/// group is on the landing path, and the finding names the config.
#[test]
fn a_report_run_by_a_lap_row_is_refused() {
    let dir = report_repo(
        "report-in-lap",
        &lap("[\"mise\", \"run\", \"coverage\"]"),
        None,
    );
    let ran = check(&dir);
    assert_eq!(ran.code, 2, "{}", ran.out);
    assert!(
        ran.out.contains("batten.toml"),
        "the finding points at the config: {}",
        ran.out
    );
}

/// A row in a group the lap does not run is not the landing path: the same
/// report, one group over, is clean. Discriminates the group filter.
#[test]
fn a_report_in_a_group_the_lap_does_not_run_is_not_refused() {
    let dir = report_repo(
        "report-off-lap",
        "[land]\ngroups = [\"g\"]\n\n[[step]]\nid = \"r\"\ngroup = \"other\"\nrun = [\"mise\", \"run\", \"coverage\"]\n",
        None,
    );
    let ran = check(&dir);
    assert_eq!(ran.code, 0, "{}", ran.out);
}

#[test]
fn a_report_run_by_a_pull_request_workflow_is_refused() {
    let dir = report_repo(
        "report-on-pr",
        &lap("[\"mise\", \"run\", \"ci\"]"),
        Some("on:\n  pull_request:\njobs:\n  j:\n    steps:\n      - run: mise run scorecard\n"),
    );
    let ran = check(&dir);
    assert_eq!(ran.code, 2, "{}", ran.out);
    assert!(
        ran.out.contains(".github/workflows/report.yml"),
        "and at the workflow, not the config: {}",
        ran.out
    );
}

#[test]
fn a_report_run_by_a_scheduled_workflow_is_the_point_not_a_violation() {
    // DISCRIMINATING. A gate that judged every trigger would refuse the reason
    // the report exists at all.
    let dir = report_repo(
        "report-on-schedule",
        &lap("[\"mise\", \"run\", \"ci\"]"),
        Some(
            "on:\n  schedule:\n    - cron: \"0 0 * * 0\"\njobs:\n  j:\n    steps:\n      - run: mise run scorecard\n",
        ),
    );
    let ran = check(&dir);
    assert_eq!(ran.code, 0, "a scheduled report was refused: {}", ran.out);
}

#[test]
fn a_longer_identifier_merely_containing_the_name_does_not_fire() {
    let dir = report_repo(
        "report-longer-identifier",
        &lap("[\"mise\", \"run\", \"coverage-report-check\"]"),
        None,
    );
    let ran = check(&dir);
    assert_eq!(ran.code, 0, "{}", ran.out);
}

#[test]
fn both_routes_are_reported_together_not_one_at_a_time() {
    let dir = report_repo(
        "report-both-routes",
        &lap("[\"mise\", \"run\", \"coverage\"]"),
        Some("on:\n  pull_request:\njobs:\n  j:\n    steps:\n      - run: mise run scorecard\n"),
    );
    let ran = check(&dir);
    assert_eq!(ran.code, 2);
    assert!(
        ran.out.contains("batten.toml") && ran.out.contains(".github/workflows/report.yml"),
        "a reader fixing one must see the other in the same run: {:?}",
        ran.out
    );
}

/// `#MUTANT report-no-lap-unread` reddens here. Exactly one finding, naming the
/// config: a regression that answered through a report arm would name a
/// workflow, or the config twice. The verdict is pinned one tier down by
/// `test_no_lap_groups_is_could_not_look`.
#[test]
fn a_config_with_no_lap_groups_cannot_be_judged_and_says_so() {
    let dir = report_repo("report-no-lap", "", None);
    let ran = check(&dir);
    assert_eq!(
        ran.code, 2,
        "no lap groups is could-not-look, never a clean board: {}",
        ran.out
    );
    let lines: Vec<&str> = ran.out.lines().filter(|line| !line.is_empty()).collect();
    assert_eq!(
        lines,
        vec!["batten deny gate report silent at batten.toml"],
        "the could-not-look arm names the config, once: {lines:?}"
    );
}

#[test]
fn the_repos_real_manifest_and_workflows_are_clean_today() {
    // PROCESS-BOUNDARY: the committed repository is judged under the scrubbed
    // environment a spawned engine gets; in process the session's own
    // variables reach the verb and it refuses before judging.
    let output = common::run(
        common::committed_repo(),
        &["check", "--rule", "gate report silent"],
    );
    assert_eq!(
        output.status.code(),
        Some(0),
        "a report reached the landing path in this tree: {} {}",
        common::stdout(&output),
        String::from_utf8_lossy(&output.stderr)
    );
}
