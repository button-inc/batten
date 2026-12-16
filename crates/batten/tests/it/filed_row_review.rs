//! CLOUD-3003's validated subagent report: the receipts a filed-row review
//! writes, through the hook on a Native host and through `batten review
//! submit` on a Shim host.
//!
//! Every case runs the binary against a scratch repository whose branch holds a
//! claim, so the receipts land where `recorder::record_path` puts them and the
//! cases read them back by the same path.

use crate::common;
use batten::subagent_report::{ASKED, REVIEW};
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};

use common::{batten, scratch_repo};

const ONE: &str = "2026-12-01T00:00:00Z";
const TWO: &str = "2026-12-02T00:00:00Z";

/// A claimed scratch repository with an empty config.
fn repo(name: &str) -> PathBuf {
    let dir = scratch_repo(name);
    fs::write(dir.join("batten.toml"), "version = 1\n").expect("write config");
    let branch = branch(&dir);
    let receipts = dir.join(".git/batten-receipts");
    fs::create_dir_all(&receipts).expect("receipts dir");
    fs::write(
        receipts.join(batten::claim::receipt_name(&branch)),
        "CLOUD-3003\n",
    )
    .expect("write claim");
    dir
}

fn branch(dir: &Path) -> String {
    batten::git::current_branch(dir)
        .expect("read branch")
        .expect("the fixture is on a branch")
}

fn record(dir: &Path, family: &str) -> PathBuf {
    let branch = branch(dir);
    let git_dir = dir.join(".git");
    let claim = batten::claim::claimed_token(&git_dir.join("batten-receipts"), &branch)
        .expect("the fixture is claimed");
    batten::recorder::record_path(&git_dir, family, &branch, Some(&claim))
}

fn write_asked(dir: &Path, lines: &[&str]) {
    let path = record(dir, ASKED);
    fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    fs::write(path, format!("{}\n", lines.join("\n"))).expect("write asked");
}

fn lines_of(dir: &Path, family: &str) -> Vec<String> {
    fs::read_to_string(record(dir, family))
        .unwrap_or_default()
        .lines()
        .map(ToOwned::to_owned)
        .collect()
}

fn spawn(dir: &Path, args: &[&str], stdin: &str) -> Output {
    let home = dir.join("hook-home");
    fs::create_dir_all(&home).expect("home dir");
    let mut command = batten();
    common::state_home(&mut command, &home);
    command
        .current_dir(dir)
        .args(args)
        .env("GIT_CEILING_DIRECTORIES", common::target_tmp())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().expect("spawn batten");
    child
        .stdin
        .take()
        .expect("piped stdin")
        .write_all(stdin.as_bytes())
        .expect("write stdin");
    crate::common::finished(child).expect("run batten")
}

fn hook(dir: &Path, harness: &str, payload: &batten_facts::json::Value) -> Output {
    spawn(
        dir,
        &["adjudicate", "--harness", harness],
        &payload.to_string(),
    )
}

fn submit(dir: &Path, document: &str) -> Output {
    spawn(dir, &["review", "submit"], document)
}

/// Claude Code's hand-back: the subagent's pre-tool call carrying its report.
fn handback(agent: &str, message: &str) -> batten_facts::json::Value {
    batten_facts::json::json!({
        "hook_event_name": "PreToolUse",
        "session_id": common::session_id("s-1"),
        "agent_id": agent,
        "tool_name": "SubagentHandback",
        "tool_input": {"message": message},
    })
}

fn subagent_stop(agent: &str, message: &str, active: bool) -> batten_facts::json::Value {
    batten_facts::json::json!({
        "hook_event_name": "SubagentStop",
        "session_id": common::session_id("s-1"),
        "agent_id": agent,
        "stop_hook_active": active,
        "last_assistant_message": message,
    })
}

fn report(token: &str, rows: &[(&str, &str)]) -> String {
    batten_facts::json::json!({
        "filed_row_review": token,
        "rows": rows
            .iter()
            .map(|(key, label)| batten_facts::json::json!({"key": key, "label": label}))
            .collect::<Vec<_>>(),
    })
    .to_string()
}

fn native_asks(dir: &Path) {
    write_asked(
        dir,
        &[
            &format!("ask t1 CLOUD-1 {ONE} native"),
            &format!("ask t1 CLOUD-2 {TWO} native"),
        ],
    );
}

fn stderr_of(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn a_valid_handback_records_one_line_per_asked_row() {
    let dir = repo("frr-valid");
    native_asks(&dir);
    let output = hook(
        &dir,
        "claude-code",
        &handback(
            "a1",
            &report("t1", &[("CLOUD-1", "punt"), ("CLOUD-2", "independent")]),
        ),
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr_of(&output));
    assert_eq!(
        lines_of(&dir, REVIEW),
        vec![
            format!("CLOUD-1 {ONE} punt native"),
            format!("CLOUD-2 {TWO} independent native"),
        ]
    );
}

#[test]
fn the_updated_comes_from_the_asked_line() {
    let dir = repo("frr-updated");
    native_asks(&dir);
    let forged = r#"{"filed_row_review":"t1","rows":[{"key":"CLOUD-2","label":"punt"}]}"#;
    hook(&dir, "claude-code", &handback("a1", forged));
    assert_eq!(
        lines_of(&dir, REVIEW),
        vec![format!("CLOUD-2 {TWO} punt native")]
    );
}

#[test]
fn an_unparseable_report_is_refused_with_its_path() {
    let dir = repo("frr-unparseable");
    native_asks(&dir);
    let output = hook(
        &dir,
        "claude-code",
        &handback("a1", &report("t1", &[("CLOUD-1", "maybe")])),
    );
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr_of(&output).contains("report parse $.rows[0].label"));
    assert!(lines_of(&dir, REVIEW).is_empty());
}

#[test]
fn a_report_with_an_unasked_token_is_refused() {
    let dir = repo("frr-token");
    native_asks(&dir);
    let output = hook(
        &dir,
        "claude-code",
        &handback("a1", &report("t9", &[("CLOUD-1", "punt")])),
    );
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr_of(&output).contains("report token unasked"));
}

#[test]
fn a_row_outside_its_token_is_refused_by_key() {
    let dir = repo("frr-row");
    native_asks(&dir);
    let output = hook(
        &dir,
        "claude-code",
        &handback("a1", &report("t1", &[("CLOUD-9", "punt")])),
    );
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr_of(&output).contains("report row unasked CLOUD-9"));
}

#[test]
fn a_fourth_invalid_report_is_allowed_and_records_punt() {
    let dir = repo("frr-bound");
    native_asks(&dir);
    let bad = report("t1", &[("CLOUD-1", "maybe")]);
    for _ in 0..3 {
        let output = hook(&dir, "claude-code", &handback("a1", &bad));
        assert_eq!(output.status.code(), Some(2));
    }
    let output = hook(&dir, "claude-code", &handback("a1", &bad));
    assert_eq!(output.status.code(), Some(0), "{}", stderr_of(&output));
    assert_eq!(
        lines_of(&dir, REVIEW),
        vec![
            format!("CLOUD-1 {ONE} punt native"),
            format!("CLOUD-2 {TWO} punt native"),
        ]
    );
}

#[test]
fn a_marker_document_with_no_readable_token_is_bounded_too() {
    let dir = repo("frr-tokenless");
    native_asks(&dir);
    let bad = r#"{"filed_row_review":7,"rows":[]}"#;
    for _ in 0..3 {
        assert_eq!(
            hook(&dir, "claude-code", &handback("a1", bad))
                .status
                .code(),
            Some(2)
        );
    }
    assert_eq!(
        hook(&dir, "claude-code", &handback("a1", bad))
            .status
            .code(),
        Some(0)
    );
    assert!(
        lines_of(&dir, REVIEW).is_empty(),
        "no readable token, no punt"
    );
}

#[test]
fn a_handback_and_a_subagent_stop_share_one_bound() {
    let dir = repo("frr-shared-bound");
    native_asks(&dir);
    let bad = report("t1", &[("CLOUD-1", "maybe")]);
    for _ in 0..2 {
        assert_eq!(
            hook(&dir, "claude-code", &handback("a1", &bad))
                .status
                .code(),
            Some(2)
        );
    }
    assert_eq!(
        hook(&dir, "claude-code", &subagent_stop("a1", &bad, false))
            .status
            .code(),
        Some(2)
    );
    assert_eq!(
        hook(&dir, "claude-code", &subagent_stop("a1", &bad, false))
            .status
            .code(),
        Some(0)
    );
}

/// The `refused` line cannot be appended, so the refusal is withheld. A
/// directory stands where the record would be: an append fails whatever the
/// process's privileges, where a read-only mode does not bind root.
#[test]
fn an_unwritable_receipt_refuses_no_report() {
    let dir = repo("frr-unwritable");
    let asked = record(&dir, ASKED);
    fs::create_dir_all(&asked).expect("a directory where the record goes");
    let output = hook(
        &dir,
        "claude-code",
        &handback("a1", &report("t1", &[("CLOUD-1", "maybe")])),
    );
    assert_eq!(output.status.code(), Some(0), "{}", stderr_of(&output));
    assert!(lines_of(&dir, REVIEW).is_empty());
}

#[test]
fn a_continued_event_is_never_refused_and_records_punt() {
    let dir = repo("frr-continued");
    native_asks(&dir);
    let output = hook(
        &dir,
        "claude-code",
        &subagent_stop("a1", &report("t1", &[("CLOUD-1", "maybe")]), true),
    );
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(lines_of(&dir, REVIEW).len(), 2);
    assert!(
        lines_of(&dir, REVIEW)
            .iter()
            .all(|line| line.contains(" punt "))
    );
}

#[test]
fn a_subagent_stop_final_message_records_the_same_lines() {
    let dir = repo("frr-subagent-stop");
    native_asks(&dir);
    hook(
        &dir,
        "codex-cli",
        &subagent_stop("a1", &report("t1", &[("CLOUD-1", "independent")]), false),
    );
    assert_eq!(
        lines_of(&dir, REVIEW),
        vec![format!("CLOUD-1 {ONE} independent native")]
    );
}

#[test]
fn text_without_the_marker_is_ignored() {
    let dir = repo("frr-no-marker");
    native_asks(&dir);
    let output = hook(&dir, "claude-code", &subagent_stop("a1", "all done", false));
    assert_eq!(output.status.code(), Some(0));
    assert!(lines_of(&dir, REVIEW).is_empty());
    assert!(
        lines_of(&dir, ASKED)
            .iter()
            .all(|line| !line.starts_with("refused"))
    );
}

#[test]
fn the_main_threads_own_message_records_nothing() {
    let dir = repo("frr-main-thread");
    native_asks(&dir);
    let payload = batten_facts::json::json!({
        "hook_event_name": "Stop",
        "session_id": common::session_id("s-1"),
        "stop_hook_active": false,
        "last_assistant_message": report("t1", &[("CLOUD-1", "independent")]),
    });
    hook(&dir, "claude-code", &payload);
    assert!(lines_of(&dir, REVIEW).is_empty());
}

#[test]
fn a_second_delivery_appends_nothing() {
    let dir = repo("frr-second");
    native_asks(&dir);
    let good = report("t1", &[("CLOUD-1", "punt")]);
    hook(&dir, "claude-code", &handback("a1", &good));
    hook(&dir, "claude-code", &subagent_stop("a1", &good, false));
    assert_eq!(lines_of(&dir, REVIEW).len(), 1);
}

#[test]
fn a_conflicting_second_delivery_does_not_change_the_label() {
    let dir = repo("frr-conflict");
    native_asks(&dir);
    hook(
        &dir,
        "claude-code",
        &handback("a1", &report("t1", &[("CLOUD-1", "punt")])),
    );
    hook(
        &dir,
        "claude-code",
        &handback("a2", &report("t1", &[("CLOUD-1", "independent")])),
    );
    assert_eq!(
        lines_of(&dir, REVIEW),
        vec![format!("CLOUD-1 {ONE} punt native")]
    );
}

#[test]
fn a_spawn_naming_the_token_records_the_dispatch_once() {
    let dir = repo("frr-spawn");
    native_asks(&dir);
    let spawn = batten_facts::json::json!({
        "hook_event_name": "PreToolUse",
        "session_id": common::session_id("s-1"),
        "tool_name": "Agent",
        "tool_input": {"prompt": "review token t1 against the brief", "run_in_background": true},
    });
    hook(&dir, "claude-code", &spawn);
    hook(&dir, "claude-code", &spawn);
    let dispatched: Vec<String> = lines_of(&dir, ASKED)
        .into_iter()
        .filter(|line| line.starts_with("dispatched"))
        .collect();
    assert_eq!(dispatched, vec!["dispatched t1".to_owned()]);
}

#[test]
fn a_submitted_report_records_the_same_lines_marked_shim() {
    let dir = repo("frr-shim");
    write_asked(&dir, &[&format!("ask t1 CLOUD-1 {ONE} shim")]);
    let output = submit(&dir, &report("t1", &[("CLOUD-1", "independent")]));
    assert_eq!(output.status.code(), Some(0), "{}", stderr_of(&output));
    assert_eq!(
        lines_of(&dir, REVIEW),
        vec![format!("CLOUD-1 {ONE} independent shim")]
    );
}

#[test]
fn an_invalid_submission_exits_two_with_the_pointer() {
    let dir = repo("frr-shim-invalid");
    write_asked(&dir, &[&format!("ask t1 CLOUD-1 {ONE} shim")]);
    let output = submit(&dir, &report("t1", &[("CLOUD-9", "punt")]));
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr_of(&output).contains("report row unasked CLOUD-9"));
}

#[test]
fn a_submission_for_a_natively_asked_row_is_refused_and_writes_nothing() {
    let dir = repo("frr-shim-native");
    write_asked(
        &dir,
        &[
            &format!("ask t1 CLOUD-1 {ONE} shim"),
            &format!("ask t1 CLOUD-2 {TWO} native"),
        ],
    );
    let output = submit(
        &dir,
        &report("t1", &[("CLOUD-1", "punt"), ("CLOUD-2", "independent")]),
    );
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr_of(&output).contains("report delivery other CLOUD-2"));
    assert!(lines_of(&dir, REVIEW).is_empty());
}

#[test]
fn a_bounded_punt_carries_the_asks_delivery() {
    let dir = repo("frr-bounded-delivery");
    write_asked(&dir, &[&format!("ask t1 CLOUD-1 {ONE} shim")]);
    hook(
        &dir,
        "claude-code",
        &subagent_stop("a1", &report("t1", &[("CLOUD-1", "maybe")]), true),
    );
    assert_eq!(
        lines_of(&dir, REVIEW),
        vec![format!("CLOUD-1 {ONE} punt shim")]
    );
}

#[test]
fn a_submission_with_no_claim_exits_one() {
    let dir = scratch_repo("frr-no-claim");
    fs::write(dir.join("batten.toml"), "version = 1\n").expect("write config");
    let output = submit(&dir, &report("t1", &[]));
    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn copilot_refuses_a_subagent_stop_in_band_and_other_events_as_before() {
    let dir = repo("frr-copilot");
    native_asks(&dir);
    let output = hook(
        &dir,
        "copilot-cli",
        &subagent_stop("a1", &report("t1", &[("CLOUD-1", "maybe")]), false),
    );
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let document: batten_facts::json::Value =
        batten_facts::json::from_str(stdout.trim()).expect("an in-band refusal document");
    assert_eq!(document["decision"], "block");
    assert_eq!(document["reason"], "report parse $.rows[0].label");
    // A pre-tool call with no report is untouched by the subagent path.
    let other = hook(
        &dir,
        "copilot-cli",
        &batten_facts::json::json!({
            "hook_event_name": "PreToolUse",
            "session_id": common::session_id("s-1"),
            "tool_name": "Bash",
            "tool_input": {"command": "true"},
        }),
    );
    assert!(!String::from_utf8_lossy(&other.stdout).contains("report parse"));
}
