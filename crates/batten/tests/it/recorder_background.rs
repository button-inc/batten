//! A backgrounded fetch is recorded from its output once the task exits
//! (CLOUD-2214), over the compiled binary and the committed authority's own
//! `pr-body-closes` row.
//!
//! Measured on PR #1132: a backgrounded `gh pr view --json body --jq .body`
//! returns `stdout: ""` and a `backgroundTaskId`, and the row recorded `closes 0`
//! over a body carrying 24 closing keys. These cases drive the hook with that
//! measured shape and read the record back through the engine's own path.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::path::{Path, PathBuf};

const FETCH: &str = "gh pr view 1 --json body --jq .body";

fn repo(name: &str) -> PathBuf {
    let root = common::scratch(name);
    common::init_repo(&root);
    common::git_in(&root, &["symbolic-ref", "HEAD", "refs/heads/work"]);
    std::fs::write(root.join("seed.txt"), "seed\n").expect("seed");
    crate::common::commit_all(&root, "base");
    std::fs::write(root.join("batten.toml"), authority())
        .expect("install the recorder's authority");
    root
}

/// The committed authority's own `pr-body-closes` row and the patterns it reads,
/// cut from `batten.toml` rather than restated, so a change to the real row
/// reddens here. The whole file is not copied: it registers policy modules a
/// scratch repository does not hold, and the hook refuses to adjudicate without
/// them.
fn authority() -> String {
    let committed = common::committed_config();
    let mut sections: Vec<Vec<&str>> = Vec::new();
    for line in committed.lines() {
        if line.starts_with('[') || sections.is_empty() {
            sections.push(Vec::new());
        }
        sections.last_mut().expect("a section").push(line);
    }
    let wanted_pattern = |body: &[&str]| {
        // Every row `Grammar::from_compiled` assembles (`ready-*` and
        // `clause-label`), because it answers could-not-look (`-`) when one is
        // missing.
        body.iter().any(|line| {
            line.starts_with("id = \"ready-")
                || ["id = \"clause-label\"", "id = \"gh-pr-body-fetch\""].contains(line)
        })
    };
    let mut kept = String::from("version = 1\n");
    let mut in_recorder = false;
    for section in &sections {
        let keep = match section[0] {
            "[[pattern]]" => wanted_pattern(section),
            "[[recorder]]" => {
                in_recorder = section.contains(&"name = \"pr-body-closes\"");
                in_recorder
            }
            "[[recorder.columns]]" => in_recorder,
            _ => {
                in_recorder = false;
                false
            }
        };
        if keep {
            for line in section.iter().filter(|line| !line.starts_with('#')) {
                kept.push_str(line);
                kept.push('\n');
            }
        }
    }
    kept
}

fn recorded(root: &Path) -> Option<String> {
    let git_dir = common::git_in(root, &["rev-parse", "--absolute-git-dir"]);
    let path = batten::recorder::record_path(Path::new(git_dir.trim()), "pr-closes", "work", None);
    batten::fsio::stream::source_text(path).ok()
}

/// One hook call, with `transcript` named the way the host names it.
fn hook(root: &Path, event: &str, response: &batten_facts::json::Value, transcript: &Path) {
    hook_running(root, event, FETCH, response, transcript);
}

/// [`hook`], for a call running `command` (CLOUD-2677).
fn hook_running(
    root: &Path,
    event: &str,
    command: &str,
    response: &batten_facts::json::Value,
    transcript: &Path,
) {
    let payload = batten_facts::json::json!({
        "hook_event_name": event,
        "tool_name": "Bash",
        "tool_input": {"command": command},
        "tool_response": response,
        "transcript_path": transcript,
    });
    let out = common::run_with_stdin(
        root,
        &["adjudicate", "--harness", "exit-code"],
        &payload.to_string(),
    );
    assert_eq!(out.status.code(), Some(0), "{out:?}");
}

/// The measured backgrounded result.
fn backgrounded(id: &str) -> batten_facts::json::Value {
    batten_facts::json::json!({
        "stdout": "", "stderr": "", "interrupted": false, "isImage": false,
        "noOutputExpected": false, "backgroundTaskId": id,
    })
}

/// The measured notification line the host appends when task `id` exits.
fn notification(id: &str, output: &Path, status: &str) -> String {
    batten_facts::json::json!({
        "type": "user",
        "origin": {"kind": "task-notification"},
        "message": {"role": "user", "content": format!(
            "<task-notification>\n<task-id>{id}</task-id>\n<output-file>{}</output-file>\n<status>{status}</status>\n</task-notification>",
            output.display()
        )},
    })
    .to_string()
}

#[test]
fn a_backgrounded_fetch_records_its_output_when_the_task_exits() {
    let root = repo("background-follow");
    let transcript = root.join("transcript.jsonl");
    std::fs::write(&transcript, "").expect("transcript");
    hook(&root, "PostToolUse", &backgrounded("b1"), &transcript);
    assert_eq!(
        recorded(&root),
        None,
        "the placeholder is not a body, so nothing is recorded yet"
    );

    let output = root.join("b1.output");
    std::fs::write(&output, "Consolidated.\n\nCloses CLOUD-1295\n").expect("output");
    std::fs::write(&transcript, notification("b1", &output, "completed") + "\n").expect("notify");
    hook(
        &root,
        "PreToolUse",
        &batten_facts::json::Value::Null,
        &transcript,
    );
    assert_eq!(recorded(&root).as_deref(), Some("closes 1:CLOUD-1295\n"));
}

#[test]
fn a_task_that_did_not_complete_records_nothing() {
    let root = repo("background-failed");
    let transcript = root.join("transcript.jsonl");
    std::fs::write(&transcript, "").expect("transcript");
    hook(&root, "PostToolUse", &backgrounded("b2"), &transcript);
    let output = root.join("b2.output");
    std::fs::write(&output, "Closes CLOUD-1295\n").expect("output");
    std::fs::write(&transcript, notification("b2", &output, "failed") + "\n").expect("notify");
    hook(
        &root,
        "PreToolUse",
        &batten_facts::json::Value::Null,
        &transcript,
    );
    assert_eq!(recorded(&root), None);
}

#[test]
fn an_unreadable_output_records_nothing() {
    let root = repo("background-absent");
    let transcript = root.join("transcript.jsonl");
    std::fs::write(&transcript, "").expect("transcript");
    hook(&root, "PostToolUse", &backgrounded("b3"), &transcript);
    std::fs::write(
        &transcript,
        notification("b3", &root.join("gone.output"), "completed") + "\n",
    )
    .expect("notify");
    hook(
        &root,
        "PreToolUse",
        &batten_facts::json::Value::Null,
        &transcript,
    );
    assert_eq!(recorded(&root), None);
}

// --- CLOUD-2677: a mint over a backgrounded call waits for its task ---------

/// [`repo`], plus a mint over a Bash call running exactly `selects`.
fn mint_repo(name: &str, selects: &str) -> PathBuf {
    let root = repo(name);
    let config = batten::fsio::stream::source_text(root.join("batten.toml")).expect("authority");
    let config = format!(
        "{config}\n[[mint]]\nname = \"gates-passed\"\ntool = \"Bash\"\nkey = \"branch\"\n\
         selects_at = \"command\"\nselects = \"{selects}\"\nmode = \"replace\"\n\
         body = \"{{git:HEAD}} {{now}}\"\n"
    );
    std::fs::write(root.join("batten.toml"), config).expect("add the mint");
    root
}

/// The mint's receipt, keyed on the branch so a commit does not move it.
fn minted(root: &Path) -> Option<String> {
    let git_dir = common::git_in(root, &["rev-parse", "--absolute-git-dir"]);
    batten::fsio::stream::source_text(
        Path::new(git_dir.trim()).join("batten-receipts/gates-passed.work"),
    )
    .ok()
}

/// A launch, then the task's exit as the transcript reports it, then the next
/// hook call that reads the transcript.
fn launch(root: &Path, command: &str, id: &str, transcript: &Path) {
    std::fs::write(transcript, "").expect("transcript");
    hook_running(root, "PostToolUse", command, &backgrounded(id), transcript);
}

fn exit(root: &Path, command: &str, id: &str, status: &str, out: &str, transcript: &Path) {
    let output = root.join(format!("{id}.output"));
    std::fs::write(&output, out).expect("output");
    std::fs::write(transcript, notification(id, &output, status) + "\n").expect("notify");
    hook_running(
        root,
        "PreToolUse",
        command,
        &batten_facts::json::Value::Null,
        transcript,
    );
}

const STATUS: &str = "batten receipt status";

#[test]
fn a_backgrounded_mint_waits_for_its_task() {
    let root = mint_repo("mint-waits", STATUS);
    let transcript = root.join("transcript.jsonl");
    launch(&root, STATUS, "m1", &transcript);
    assert_eq!(
        minted(&root),
        None,
        "nothing has run yet, so nothing is minted"
    );
    exit(&root, STATUS, "m1", "completed", "ok\n", &transcript);
    assert!(minted(&root).is_some(), "the task completed over its HEAD");
}

#[test]
fn a_commit_before_the_task_exits_mints_nothing() {
    let root = mint_repo("mint-head-moved", STATUS);
    let transcript = root.join("transcript.jsonl");
    launch(&root, STATUS, "m2", &transcript);
    common::git_in(
        &root,
        &["commit", "--quiet", "--allow-empty", "-m", "moved"],
    );
    exit(&root, STATUS, "m2", "completed", "ok\n", &transcript);
    assert_eq!(minted(&root), None, "the task checked a HEAD that moved");
}

#[test]
fn a_failed_backgrounded_check_mints_nothing() {
    let root = mint_repo("mint-failed", STATUS);
    let transcript = root.join("transcript.jsonl");
    launch(&root, STATUS, "m3", &transcript);
    exit(&root, STATUS, "m3", "failed", "ok\n", &transcript);
    assert_eq!(minted(&root), None);
}

#[test]
fn a_call_a_recorder_and_a_mint_both_select_replays_both() {
    let root = mint_repo("mint-and-record", FETCH);
    let transcript = root.join("transcript.jsonl");
    launch(&root, FETCH, "m4", &transcript);
    assert_eq!(recorded(&root), None);
    assert_eq!(minted(&root), None);
    exit(
        &root,
        FETCH,
        "m4",
        "completed",
        "Consolidated.\n\nCloses CLOUD-1295\n",
        &transcript,
    );
    assert_eq!(recorded(&root).as_deref(), Some("closes 1:CLOUD-1295\n"));
    assert!(
        minted(&root).is_some(),
        "the shared entry carried the launch HEAD"
    );
}

/// Fails by: a backgrounded call whose tool a row names, but whose command the
/// row does not select, kept for a replay that can record nothing (`&&` read
/// as `||` in `defer_backgrounded`): a call no row is about leaves nothing
/// behind.
#[test]
fn a_backgrounded_call_no_row_selects_is_not_kept() {
    let root = repo("background-unselected");
    let transcript = root.join("transcript.jsonl");
    std::fs::write(&transcript, "").expect("transcript");
    let git_dir = common::git_in(&root, &["rev-parse", "--absolute-git-dir"]);
    let pending = Path::new(git_dir.trim()).join("batten-pending");
    hook_running(
        &root,
        "PostToolUse",
        "echo unrelated",
        &backgrounded("b9"),
        &transcript,
    );
    assert!(
        !pending.join("b9.json").exists(),
        "no row selects `echo`, so nothing is kept"
    );
    hook(&root, "PostToolUse", &backgrounded("b10"), &transcript);
    assert!(
        pending.join("b10.json").exists(),
        "anti-vacuity: the fetch the row selects is kept"
    );
}
