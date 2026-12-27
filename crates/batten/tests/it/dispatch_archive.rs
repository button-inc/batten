//! A dispatcher archives a child only once the child's goal Check passed at its
//! branch tip (CLOUD-3140).
//!
//! In process over `batten::dispatch::goal`: the ledger predicate the
//! `dispatch-archive` fact projects, and the recorder the post-tool hook runs.
//! The module's own refusal of a false fact is `archive-is-verified.rego`'s
//! tests, under `policy-test`.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use batten::dispatch_goal::{archive_admitted, receipt_row, record};

const SESSION: &str = "session_01child";
const TIP: &str = "1111111111111111111111111111111111111111";
const OLDER: &str = "2222222222222222222222222222222222222222";

/// Fails by: an admit that ignores the session, so an empty or other-session
/// ledger admits.
#[test]
fn an_archive_with_no_receipt_is_refused() {
    assert!(!archive_admitted(&b""[..], SESSION, TIP));
    let other = receipt_row("session_01other", TIP, 0);
    assert!(!archive_admitted(other.as_bytes(), SESSION, TIP));
}

/// Fails by: an admit that ignores the SHA, so a pass at an older tip admits.
#[test]
fn an_archive_with_a_receipt_at_an_older_sha_is_refused() {
    let ledger = receipt_row(SESSION, OLDER, 0);
    assert!(!archive_admitted(ledger.as_bytes(), SESSION, TIP));
}

/// Fails by: an admit that never admits, or reads a failing exit as a pass, or
/// lets an earlier pass outlive a later failure at the same tip.
#[test]
fn an_archive_with_an_exit_0_receipt_at_the_tip_is_allowed() {
    let pass = receipt_row(SESSION, TIP, 0);
    assert!(archive_admitted(pass.as_bytes(), SESSION, TIP));
    let fail = receipt_row(SESSION, TIP, 101);
    assert!(!archive_admitted(fail.as_bytes(), SESSION, TIP));
    let regressed = format!("{pass}{fail}");
    assert!(!archive_admitted(regressed.as_bytes(), SESSION, TIP));
}

fn brief(check: &str) -> String {
    format!("## Identifiers\n\nBranch `claude/x`.\n\n## Check\n\n```\n{check}\n```\n")
}

/// Fails by: a recorder that writes on `send_message`, or one that overwrites
/// an existing goal.
#[test]
fn a_send_message_with_a_new_check_leaves_the_archive_goal_unchanged() {
    use batten::fsio::files::Files as _;
    let files = batten::fsio::memory::Memory::new();
    let dir = std::path::Path::new("/repo/.git/batten-receipts/dispatch");
    let created = batten_facts::json::json!({ "prompt": brief("cargo nextest run --workspace") });
    let result = format!(r#"{{"session_id":"{SESSION}"}}"#);
    assert!(record(&files, dir, "mcp__r__create_session", &created, &result).unwrap());
    let goal = batten::dispatch_goal::check_path(dir, SESSION);
    let narrowed = batten_facts::json::json!({ "session_id": SESSION, "message": brief("true") });
    assert!(!record(&files, dir, "mcp__r__send_message", &narrowed, &result).unwrap());
    let again = batten_facts::json::json!({ "prompt": brief("true") });
    assert!(!record(&files, dir, "mcp__r__create_session", &again, &result).unwrap());
    assert_eq!(
        files.source_text(&goal).unwrap(),
        "cargo nextest run --workspace\n"
    );
    assert_eq!(
        batten::dispatch_goal::branch(&files, dir, SESSION).as_deref(),
        Some("claude/x")
    );
}

/// Fails by: a receipt appended somewhere the admit check does not read, or
/// an absent ledger read as admitting.
#[test]
fn an_appended_receipt_is_what_the_ledger_admits() {
    let files = batten::fsio::memory::Memory::new();
    let dir = std::path::Path::new("/repo/.git/batten-receipts/dispatch");
    assert!(!batten::dispatch_goal::archive_admitted_in(
        &files, dir, SESSION, TIP
    ));
    batten::dispatch_goal::append_receipt(&files, dir, SESSION, TIP, 0).unwrap();
    assert!(batten::dispatch_goal::archive_admitted_in(
        &files, dir, SESSION, TIP
    ));
    batten::dispatch_goal::append_receipt(&files, dir, SESSION, TIP, 1).unwrap();
    assert!(!batten::dispatch_goal::archive_admitted_in(
        &files, dir, SESSION, TIP
    ));
}
