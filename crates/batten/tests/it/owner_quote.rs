//! `call answer unknown` (CLOUD-2968): a judged call quoting an owner answer
//! must cite an entry the question tool wrote to the asked ledger.
//!
//! The `#MUTANT-SUITE` of `policy/owner-quote.rego`. One deny case per judged
//! tool arm, so deleting any arm of `dispatch::judged_texts` is killed.

use std::path::PathBuf;

use crate::common;

/// The ledger entry every "found" case cites.
const AT: u64 = 1_764_000_000;
const ANSWER: &str = "Yes, override";

static MODULE: std::sync::LazyLock<String> =
    std::sync::LazyLock::new(|| common::policy_module("owner-quote.rego"));

/// This rule alone, so no other deny on the same call (a brief lint, a
/// dispatch tier, a read receipt) can mask its verdict.
const CONFIG: &str = r#"
version = 1

[[rule]]
id = "call answer unknown"
no_fix_reason = "class 3 (a call rewrite): the subject is a tool call refused before it runs"
kind = "policy"
scope = "mediated_call"
module = "policy/owner-quote.rego"
severity = "deny"

[[verdict]]
id = "call answer unknown"
gloss = "a quoted owner answer the asked ledger does not hold"
class = "A quoted owner answer must cite an asked-ledger entry."

[[verdict.route]]
id = "module read first"
kind = "document"
target = "policy/owner-quote.rego"
"#;

/// This rule's config, with one ledger entry at [`AT`] answering [`ANSWER`].
fn root() -> PathBuf {
    static ROOT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    ROOT.get_or_init(|| {
        // ONE NAME PER PROCESS: nextest runs each case in its own process, so
        // the `OnceLock` shares nothing between them, and a fixed name had
        // every case building one directory at once ("already a repository").
        let root = common::Fixture::new(&format!("owner-quote-{}", std::process::id()))
            .config(CONFIG)
            .file("policy/owner-quote.rego", MODULE.as_str())
            .git()
            .build();
        let line = batten_facts::json::json!({
            "question": "Override?",
            "options": [{ "label": ANSWER, "description": "" }],
            "answer": ANSWER,
            "at": AT,
        });
        let ledger = root.join(".batten/asked.jsonl");
        std::fs::create_dir_all(ledger.parent().expect("parent")).expect("ledger dir");
        std::fs::write(&ledger, format!("{line}\n")).expect("ledger");
        root
    })
    .clone()
}

/// The decision and reason the hook gives `tool` called with `input`.
fn verdict(tool: &str, input: &batten_facts::json::Value) -> (String, String) {
    let root = root();
    let payload = batten_facts::json::json!({
        "hook_event_name": "PreToolUse",
        "permission_mode": "default",
        "cwd": root,
        "tool_name": tool,
        "tool_input": input,
    })
    .to_string();
    let outcome = common::stdin_run(
        &mut common::batten(),
        &root,
        &["adjudicate", "--harness", "claude-code"],
        &payload,
    );
    String::from_utf8_lossy(&outcome.stdout)
        .lines()
        .filter_map(|line| batten_facts::json::from_str::<batten_facts::json::Value>(line).ok())
        .find_map(|document| {
            let inner = document.get("hookSpecificOutput")?;
            Some((
                inner.get("permissionDecision")?.as_str()?.to_owned(),
                inner
                    .get("permissionDecisionReason")
                    .and_then(batten_facts::json::Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
            ))
        })
        .unwrap_or_default()
}

fn quote(at: u64) -> String {
    format!("Go ahead.\n\n> owner (asked {at}): {ANSWER}\n")
}

fn assert_refused(tool: &str, input: &batten_facts::json::Value) {
    let (decision, reason) = verdict(tool, input);
    assert_eq!(decision, "deny", "{tool}: {reason}");
    assert!(reason.contains("call answer unknown"), "{reason}");
    assert!(!reason.contains(ANSWER), "no byte of the text: {reason}");
}

/// Fails by: the unfound count ignored (`quote-count-unread`).
#[test]
fn a_send_message_with_an_unfound_marker_is_refused() {
    assert_refused(
        "mcp__Claude_Code_Remote__send_message",
        &batten_facts::json::json!({ "session_id": "s", "message": quote(AT + 1) }),
    );
}

/// Fails by: a true citation refused.
#[test]
fn the_same_message_citing_a_real_entry_passes() {
    let (_, reason) = verdict(
        "mcp__Claude_Code_Remote__send_message",
        &batten_facts::json::json!({ "session_id": "s", "message": quote(AT) }),
    );
    assert!(!reason.contains("call answer unknown"), "{reason}");
}

/// Fails by: the `create_session` arm deleted.
#[test]
fn a_create_session_prompt_with_an_unfound_marker_is_refused() {
    assert_refused(
        "mcp__Claude_Code_Remote__create_session",
        &batten_facts::json::json!({ "prompt": quote(AT + 1) }),
    );
}

/// Fails by: the `save_comment` arm deleted.
#[test]
fn a_save_comment_body_with_an_unfound_marker_is_refused() {
    assert_refused(
        "mcp__linear__save_comment",
        &batten_facts::json::json!({ "issueId": "CLOUD-1", "body": quote(AT + 1) }),
    );
}

/// Fails by: the `save_issue` description arm deleted.
#[test]
fn a_save_issue_description_with_an_unfound_marker_is_refused() {
    assert_refused(
        "mcp__linear__save_issue",
        &batten_facts::json::json!({ "id": "CLOUD-1", "description": quote(AT + 1) }),
    );
}

/// Fails by: the `save_issue` patch texts unread.
#[test]
fn a_save_issue_patch_carrying_an_unfound_marker_is_refused() {
    assert_refused(
        "mcp__linear__save_issue",
        &batten_facts::json::json!({
            "id": "CLOUD-1",
            "patch": [{ "old_string": "x", "new_string": quote(AT + 1) }],
        }),
    );
}
