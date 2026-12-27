//! A report task stays off the landing path (CLOUD-582, ported from
//! `mise-tasks/report-only-check.sh` under CLOUD-843; the landing path is
//! `[land] groups` since CLOUD-3129).
//!
//! **The module's own decision, in process.** Each case loads the committed
//! `policy/report-only.rego` once and judges an in-memory tree: the module
//! takes the parsed `[land] groups`, their rows and the workflows, so no
//! repository is needed. The one case that parses the real files goes through
//! a spawned engine over the committed tree.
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

use batten_facts::json::{Value, json};

/// The committed module, loaded once as the tree surface loads it.
fn module() -> &'static batten::policy::Bundle {
    static BUNDLE: std::sync::OnceLock<batten::policy::Bundle> = std::sync::OnceLock::new();
    BUNDLE.get_or_init(|| {
        common::scratch_state_root();
        let row: batten::config_model::Rule = batten_facts::json::from_value(json!({
            "id": "gate report silent",
            "kind": "policy",
            "scope": "tree",
            "sources": ["batten.toml", ".github/workflows/*.yml"],
            "module": "policy/report-only.rego",
            "severity": "deny",
        }))
        .expect("the row the committed config declares");
        batten::policy::load(
            (
                &batten_ambient::host::HostEnv::default(),
                &std::sync::Arc::default(),
                &batten_facts::unit_store::OnDisk,
                &batten::fsio::files::Disk,
            ),
            &common::at_root("."),
            &[row],
            batten::policy::Vocabulary::EMPTY,
            batten::policy::ModuleChecks::SkipOnHotPath,
            None,
        )
        .expect("the module loads")
        .remove(0)
    })
}

/// Each finding as `(verdict, first subject's path)`, over `documents`.
fn judged(documents: &Value) -> Vec<(String, String)> {
    let input = json!({"tree": {"documents": documents}}).to_string();
    match batten::policy::deny(module(), &input) {
        batten::facts::Look::Is(violations) => violations
            .iter()
            .map(|violation| {
                let path = batten_facts::json::to_value(&violation.subjects)
                    .ok()
                    .and_then(|subjects| subjects.get(0)?.get("path")?.as_str().map(str::to_owned))
                    .unwrap_or_default();
                (violation.verdict.clone(), path)
            })
            .collect(),
        _ => panic!("the module could not judge:\n{input}"),
    }
}

/// A config whose lap runs group `g`, holding one row that runs `run`.
fn lap(run: &[&str]) -> Value {
    json!({"land": {"groups": ["g=1"]}, "step": [{"id": "r", "group": "g", "run": run}]})
}

/// `documents` with a pull-request workflow whose one step runs `run`.
fn with_workflow(config: &Value, trigger: &Value, run: &str) -> Value {
    json!({
        "batten.toml": config,
        ".github/workflows/report.yml": {"on": trigger, "jobs": {"j": {"steps": [{"run": run}]}}},
    })
}

#[test]
fn a_clean_lap_and_workflow_pass() {
    let docs = with_workflow(
        &lap(&["mise", "run", "ci"]),
        &json!({"pull_request": {}}),
        "mise run ci",
    );
    assert!(judged(&docs).is_empty(), "{:?}", judged(&docs));
}

/// `#MUTANT report-lap-unread` reddens here: a report run by a row of a lap
/// group is on the landing path, and the finding names the config.
#[test]
fn a_report_run_by_a_lap_row_is_refused() {
    let found = judged(&json!({"batten.toml": lap(&["mise", "run", "coverage"])}));
    assert_eq!(
        found,
        [(
            String::from("task judge silent"),
            String::from("batten.toml")
        )]
    );
}

/// `#MUTANT report-group-unfiltered` reddens here: the same report, one group
/// over, is not the landing path.
#[test]
fn a_report_in_a_group_the_lap_does_not_run_is_not_refused() {
    let config = json!({
        "land": {"groups": ["g"]},
        "step": [{"id": "r", "group": "other", "run": ["mise", "run", "coverage"]}],
    });
    assert!(judged(&json!({"batten.toml": config})).is_empty());
}

#[test]
fn a_report_run_by_a_pull_request_workflow_is_refused() {
    let docs = with_workflow(
        &lap(&["mise", "run", "ci"]),
        &json!({"pull_request": {}}),
        "mise run scorecard",
    );
    assert_eq!(
        judged(&docs),
        [(
            String::from("task judge silent"),
            String::from(".github/workflows/report.yml")
        )]
    );
}

/// `#MUTANT report-on-pull-request-passes` reddens here. DISCRIMINATING: a gate
/// that judged every trigger would refuse the reason the report exists at all.
#[test]
fn a_report_run_by_a_scheduled_workflow_is_the_point_not_a_violation() {
    let docs = with_workflow(
        &lap(&["mise", "run", "ci"]),
        &json!({"schedule": [{"cron": "0 0 * * 0"}]}),
        "mise run scorecard",
    );
    assert!(judged(&docs).is_empty(), "{:?}", judged(&docs));
}

#[test]
fn a_longer_identifier_merely_containing_the_name_does_not_fire() {
    let found = judged(&json!({"batten.toml": lap(&["mise", "run", "coverage-report-check"])}));
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn both_routes_are_reported_together_not_one_at_a_time() {
    let docs = with_workflow(
        &lap(&["mise", "run", "coverage"]),
        &json!({"pull_request": {}}),
        "mise run scorecard",
    );
    let paths: Vec<String> = judged(&docs).into_iter().map(|(_, path)| path).collect();
    assert!(
        paths.contains(&String::from("batten.toml"))
            && paths.contains(&String::from(".github/workflows/report.yml")),
        "a reader fixing one must see the other in the same run: {paths:?}"
    );
}

/// `#MUTANT report-no-lap-unread` reddens here. Exactly one finding, naming the
/// config: a regression that answered through a report arm would name a
/// workflow, or the config twice.
#[test]
fn a_config_with_no_lap_groups_cannot_be_judged_and_says_so() {
    let found = judged(&json!({"batten.toml": {"land": {}}}));
    assert_eq!(
        found,
        [(
            String::from("task guard missing"),
            String::from("batten.toml")
        )]
    );
}

#[test]
fn the_repos_real_manifest_and_workflows_are_clean_today() {
    // PROCESS-BOUNDARY: the one case that parses the real files, judged under
    // the scrubbed environment a spawned engine gets; in process the session's
    // own variables reach the verb and it refuses before judging.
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
