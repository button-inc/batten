//! The two permission events Claude Code sends after pre-tool, answered with
//! the grant the call already had and counted (CLOUD-2768), driven through
//! `batten adjudicate --harness claude-code` over fixture envelopes.
//!
//! **THE OWNER'S RULING (2026-11-23).** Batten grants every call the engine
//! allows at pre-tool, at `PermissionRequest` (`decision.behavior = "allow"`)
//! and at `PermissionDenied` (`retry: true`), in every permission mode but plan.
//! Plan mode is read-only, so there only a read-only call is granted. Each
//! event in that scope leaves one line in `batten doctor gaps`, naming the
//! event and the call's tool or program, never an argument.
//!
//! Each case runs in its own committed fixture, so one case's gap lines never
//! reach another's count.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;
use common::stdout;
use std::path::{Path, PathBuf};

/// A fixture carrying this repository's committed rows, which enable the
/// `claude-code-cloud` preset.
fn root(case: &str) -> PathBuf {
    common::committed_fixture_with_substitution(&format!(
        "permission-events-{case}-{}",
        std::process::id()
    ))
}

/// A permission event's envelope: `event` is the host's name for it, and
/// `mode` the `permission_mode` field, absent where `None`.
fn envelope(
    event: &str,
    mode: Option<&str>,
    tool: &str,
    input: &batten_facts::json::Value,
) -> String {
    let mut payload = batten_facts::json::json!({
        "hook_event_name": event,
        "tool_name": tool,
        "tool_input": input,
    });
    if let Some(mode) = mode {
        payload["permission_mode"] = batten_facts::json::Value::from(mode);
    }
    if event == "PermissionDenied" {
        payload["reason"] = batten_facts::json::Value::from("the classifier's text");
    }
    payload.to_string()
}

fn shell(event: &str, mode: Option<&str>, command: &str) -> String {
    envelope(
        event,
        mode,
        "Bash",
        &batten_facts::json::json!({ "command": command }),
    )
}

/// The hook's exit, and every document it put on stdout, parsed.
fn adjudicate(root: &Path, payload: &str) -> (Option<i32>, Vec<batten_facts::json::Value>) {
    // THE SESSION THESE CASES MODEL, STATED (18 Dec): a Claude Code cloud
    // session, where the `claude-code-cloud` preset is in force.
    let mut door = common::batten();
    door.env(common::CLOUD_SESSION.0, common::CLOUD_SESSION.1);
    let outcome = common::stdin_run(
        &mut door,
        root,
        &["adjudicate", "--harness", "claude-code"],
        payload,
    );
    let documents = stdout(&outcome)
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| batten_facts::json::from_str(line).expect("the host reads JSON"))
        .collect();
    (outcome.status.code(), documents)
}

/// `batten doctor gaps` in `root`, one entry per line.
fn gaps(root: &Path) -> Vec<String> {
    let outcome = crate::common::run_in_output(root, ["doctor", "gaps"]).expect("run doctor gaps");
    assert_eq!(
        outcome.status.code(),
        Some(0),
        "{}",
        common::stderr(&outcome)
    );
    stdout(&outcome).lines().map(str::to_owned).collect()
}

/// Whether `documents` holds the `PermissionRequest` allow.
fn allowed(documents: &[batten_facts::json::Value]) -> bool {
    documents.iter().any(|document| {
        document["hookSpecificOutput"]["hookEventName"] == "PermissionRequest"
            && document["hookSpecificOutput"]["decision"]["behavior"] == "allow"
    })
}

/// Whether `documents` holds the `PermissionDenied` retry.
fn retried(documents: &[batten_facts::json::Value]) -> bool {
    documents.iter().any(|document| {
        document["hookSpecificOutput"]["hookEventName"] == "PermissionDenied"
            && document["hookSpecificOutput"]["retry"] == true
    })
}

/// Whether one gap line counts `event` at `subject`, once.
fn counted_once(gaps: &[String], event: &str, subject: &str) -> bool {
    let prefix = format!("{event} at {subject} 1 last ");
    gaps.iter().filter(|line| line.starts_with(&prefix)).count() == 1
}

/// Fails by: the denial left unanswered (`denial-unanswered`) or uncounted
/// (`denial-uncounted`), or the denial grant moved back to pre-tool
/// (`auto-grant-pre-tool-only`).
#[test]
fn a_denial_in_auto_is_answered_with_retry_and_counted() {
    let root = root("denial-auto");
    // A WRITE, so the mode grant alone answers it: the read-only grant answers
    // a read at the denial too.
    let (code, documents) = adjudicate(
        &root,
        &shell("PermissionDenied", Some("auto"), "touch made"),
    );
    assert_eq!(code, Some(0), "{documents:?}");
    assert!(retried(&documents), "{documents:?}");
    let gaps = gaps(&root);
    assert!(
        counted_once(&gaps, "permission-denied", "touch"),
        "{gaps:?}"
    );
}

/// Fails by: the prompt left unanswered (`prompt-unanswered`) or uncounted
/// (`prompt-uncounted`), or the mode grant held at pre-tool alone
/// (`prompt-grant-pre-tool-only`).
#[test]
fn a_prompt_in_auto_is_answered_with_allow_and_counted() {
    let root = root("prompt-auto");
    // A WRITE, so the mode grant alone answers it: the read-only grant answers
    // a read at the prompt too.
    let (code, documents) = adjudicate(
        &root,
        &shell("PermissionRequest", Some("auto"), "touch made"),
    );
    assert_eq!(code, Some(0), "{documents:?}");
    assert!(allowed(&documents), "{documents:?}");
    let gaps = gaps(&root);
    assert!(
        counted_once(&gaps, "permission-request", "touch"),
        "{gaps:?}"
    );
}

/// THE RULING'S WIDENING: a prompt in `default` mode is the owner's prompt for
/// a call the engine already allowed, so it is answered and counted as in
/// `auto`. Fails by: the old auto-only grant (`grant-auto-only`), which reached
/// the owner as a prompt (`hook.rs` once listed `PermissionRequest` among the
/// events no rule selects).
#[test]
fn a_prompt_in_default_mode_is_answered_with_allow() {
    let root = root("prompt-default");
    let (code, documents) = adjudicate(
        &root,
        &shell("PermissionRequest", Some("default"), "touch made"),
    );
    assert_eq!(code, Some(0), "{documents:?}");
    assert!(allowed(&documents), "{documents:?}");
    let gaps = gaps(&root);
    assert!(
        counted_once(&gaps, "permission-request", "touch"),
        "{gaps:?}"
    );
}

/// A CALL THE HOST DECIDES IS NOT GRANTED IN ANY MODE (CLOUD-2768): batten
/// allows a hard reset and a forced clean, and the git preset leaves both to the
/// host on purpose, so the mode grant yields on them at the prompt and at the
/// auto-mode denial alike. Fails by: the yield removed from the mode grant
/// (`host-decided-granted`), which answered every such prompt with allow.
#[test]
fn a_destructive_git_call_is_left_to_the_host_in_every_mode() {
    for (event, mode, command) in [
        (
            "PermissionRequest",
            Some("default"),
            "git reset --hard HEAD~1",
        ),
        ("PermissionRequest", Some("auto"), "git clean -fdx"),
    ] {
        // IN-PROCESS (CLOUD-2904): left to the host is no verdict at all —
        // neither the grant the allow document renders nor a refusal.
        let raw = shell(event, mode, command);
        let decided = common::decided_with_config(common::substitution_config, &raw);
        assert!(decided.is_none(), "{command} is the host's: {decided:?}");
        // THE GRANT ITSELF (CLOUD-2768): a permission event's answer is
        // `permission_grant`, never the composed decision above.
        let granted = common::permission_granted_with_config(common::substitution_config, &raw);
        assert_eq!(granted, None, "{command} is granted nothing");
    }
    // The retry document renders a grant; a forced clean is granted nothing.
    let raw = shell("PermissionDenied", Some("auto"), "git clean -fdx");
    let decided = common::decided_with_config(common::substitution_config, &raw);
    assert!(
        decided.is_none(),
        "a denied forced clean is not retried: {decided:?}"
    );
    let granted = common::permission_granted_with_config(common::substitution_config, &raw);
    assert_eq!(granted, None, "a denied forced clean is not retried");
    // The yield is the host-decided call's alone: a soft reset is still granted.
    let soft = shell("PermissionRequest", Some("auto"), "git reset --soft HEAD~1");
    let granted = common::permission_granted_with_config(common::substitution_config, &soft);
    assert!(granted.is_some(), "a soft reset keeps its grant");
}

/// PLAN MODE IS READ-ONLY: a write prompt there is the person's. No answer
/// document, exit 0, and no gap line, because it is outside the grant's scope.
/// Fails by: the plan test removed from the grant (`plan-mode-write-granted`)
/// or from in front of the request recorder (`plan-mode-write-counted`).
#[test]
fn a_write_prompt_in_plan_mode_is_not_granted() {
    let root = root("prompt-plan-write");
    let (code, documents) = adjudicate(
        &root,
        &shell("PermissionRequest", Some("plan"), "touch made"),
    );
    assert_eq!(code, Some(0), "{documents:?}");
    assert!(documents.is_empty(), "{documents:?}");
    assert!(gaps(&root).is_empty());
}

/// A read-only call in plan mode is granted there, by the read-only grant at the
/// prompt. Fails by: that grant held at pre-tool alone (`plan-mode-reads-refused`).
#[test]
fn a_read_prompt_in_plan_mode_is_granted() {
    let root = root("prompt-plan-read");
    let payload = envelope(
        "PermissionRequest",
        Some("plan"),
        "Read",
        &batten_facts::json::json!({ "file_path": "README.md" }),
    );
    let (code, documents) = adjudicate(&root, &payload);
    assert_eq!(code, Some(0), "{documents:?}");
    assert!(allowed(&documents), "{documents:?}");
    let gaps = gaps(&root);
    assert!(
        counted_once(&gaps, "permission-request", "Read"),
        "{gaps:?}"
    );
}

/// The host documents the denial as firing only in auto mode, so an envelope
/// with no mode field is still answered and counted. Fails by: the denial clause
/// keyed on the mode (`denial-needs-the-mode-field`).
#[test]
fn a_denial_with_no_mode_field_is_still_answered_and_counted() {
    let root = root("denial-no-mode");
    let (code, documents) = adjudicate(&root, &shell("PermissionDenied", None, "touch made"));
    assert_eq!(code, Some(0), "{documents:?}");
    assert!(retried(&documents), "{documents:?}");
    let gaps = gaps(&root);
    assert!(
        counted_once(&gaps, "permission-denied", "touch"),
        "{gaps:?}"
    );
}

/// A call with no command still loads the config at a permission event. Fails
/// by: the `is_adjudicable` widening removed (`permission-event-loads-no-config`),
/// which leaves no module and no grant.
#[test]
fn a_tool_with_no_command_is_answered_too() {
    let root = root("prompt-read-tool");
    let payload = envelope(
        "PermissionRequest",
        Some("auto"),
        "Read",
        &batten_facts::json::json!({ "file_path": "README.md" }),
    );
    let (code, documents) = adjudicate(&root, &payload);
    assert_eq!(code, Some(0), "{documents:?}");
    assert!(allowed(&documents), "{documents:?}");
    let gaps = gaps(&root);
    assert!(
        counted_once(&gaps, "permission-request", "Read"),
        "{gaps:?}"
    );
}

/// A DISPATCH PROMPT IN PLAN MODE IS NOT GRANTED, a passing brief included
/// (CLOUD-2858): plan mode is read-only and a dispatch is no read. A prompt
/// case, not a pre-tool one, because at pre-tool `plan write refused` denies
/// first and would hide the grant. Fails by: the grant ignoring plan
/// (`dispatch-granted-in-plan`).
#[test]
fn a_dispatch_prompt_in_plan_mode_is_not_granted() {
    let root = root("dispatch-plan");
    let message = "## identifiers\nx\n\n## period\nx\n\n## instructions\nx\n\n## read\nx\n\n\
                   ## check\n\n```\nmise run lint:clippy\n```\n";
    let payload = envelope(
        "PermissionRequest",
        Some("plan"),
        "mcp__Claude_Code_Remote__create_session",
        &batten_facts::json::json!({ "prompt": message }),
    );
    let (code, documents) = adjudicate(&root, &payload);
    assert_eq!(code, Some(0), "{documents:?}");
    assert!(!allowed(&documents), "{documents:?}");
}

/// POINTER-ONLY (rule 4): neither the call's argument nor the host's `reason`
/// reaches the gap list or the answer. Fails by: a subject built from the whole
/// command (`gap-subject-carries-arguments`).
#[test]
fn no_argument_reaches_the_gap_list() {
    let root = root("no-argument");
    let mut payload: batten_facts::json::Value = batten_facts::json::from_str(&shell(
        "PermissionDenied",
        Some("auto"),
        "ls argument-marker-0b7c",
    ))
    .expect("the envelope parses");
    payload["reason"] = batten_facts::json::Value::from("reason-marker-3f1a");
    let (_, documents) = adjudicate(&root, &payload.to_string());
    let gaps = gaps(&root);
    let seen = format!("{documents:?}{gaps:?}");
    assert!(!seen.contains("argument-marker-0b7c"), "{seen}");
    assert!(!seen.contains("reason-marker-3f1a"), "{seen}");
    assert!(counted_once(&gaps, "permission-denied", "ls"), "{gaps:?}");
}

/// THE BRANCH RETURNS BEFORE THE HANDLERS: a permission event is answered with
/// the grant the call already had, and is not adjudicated again. Fails by: the
/// branch moved below `dispatch_handlers` (`permission-event-readjudicates`).
#[test]
fn no_handler_runs_at_a_permission_event() {
    // The handler is a `#!/bin/sh` script, which only a unix host executes; the
    // case compiles everywhere and asserts there (CLOUD-1148's `cfg!` shape).
    if !cfg!(unix) {
        return;
    }
    let root = root("no-handler");
    common::write(&root, "mark.sh", "#!/bin/sh\ntouch handler-ran\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(root.join("mark.sh"), std::fs::Permissions::from_mode(0o755))
            .expect("chmod");
    }
    let config = root.join("batten.toml");
    let mut text = batten::fsio::stream::source_text(&config).expect("read the fixture config");
    for event in ["permission-request", "permission-denied"] {
        use std::fmt::Write as _;
        write!(
            text,
            "\n[[hook.handler]]\nid = \"mark-{event}\"\non = \"{event}\"\nrun = [\"./mark.sh\"]\n\
             timeout_ms = 5000\nowner = \"CLOUD-2768\"\n"
        )
        .expect("append to a String");
    }
    std::fs::write(&config, text).expect("write the fixture config");
    common::git_in(&root, &["add", "mark.sh", "batten.toml"]);
    common::git_in(
        &root,
        &[
            "commit",
            "-qm",
            "declare a handler on each permission event",
        ],
    );
    let (_, documents) = adjudicate(&root, &shell("PermissionRequest", Some("auto"), "ls -la"));
    assert!(allowed(&documents), "{documents:?}");
    assert!(!root.join("handler-ran").exists(), "a handler ran");
}
