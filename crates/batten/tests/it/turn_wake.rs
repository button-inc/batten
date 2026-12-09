//! The wake gate on a CONTINUED Stop (8 Dec): the Stop that follows another
//! rung's refusal carries `stop_hook_active: true`, and it is where a turn
//! actually ends. Inside the ladder the gate never ran there, so a session
//! stopped with no wake and no refusal. This drives the real hook.

use crate::common;
use batten::capture::StreamedChild as _;
use std::fs;
use std::io::Write as _;
use std::path::Path;
use std::process::{Output, Stdio};

fn stop(dir: &Path, active: bool) -> Output {
    hook(
        dir,
        &serde_json::json!({
            "session_id": session(dir),
            "transcript_path": dir.join("transcript.jsonl"),
            "cwd": dir,
            "hook_event_name": "Stop",
            "stop_hook_active": active,
        }),
    )
}

/// A backgrounded `batten task wake` finishing, which writes the session's
/// wake record and so arms the gate.
fn wake(dir: &Path) -> Output {
    hook(
        dir,
        &serde_json::json!({
            "session_id": session(dir),
            "transcript_path": dir.join("transcript.jsonl"),
            "cwd": dir,
            "hook_event_name": "PostToolUse",
            "tool_name": "Bash",
            "tool_input": {"command": "batten task wake", "run_in_background": true},
            "tool_response": {},
        }),
    )
}

/// The session these helpers speak for: derived from the fixture, so no two
/// cases of the suite share it (`session_ids.rs`).
fn session(dir: &Path) -> String {
    format!("wake-continued@{}", dir.display())
}

fn hook(dir: &Path, payload: &serde_json::Value) -> Output {
    let home = dir.join("hook-home");
    fs::create_dir_all(&home).expect("home dir");
    let mut command = common::batten();
    common::state_home(&mut command, &home);
    command
        .current_dir(dir)
        .args(["adjudicate", "--harness", "claude-code"])
        .env("GIT_CEILING_DIRECTORIES", common::target_tmp())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().expect("spawn batten");
    child
        .stdin
        .take()
        .expect("piped stdin")
        .write_all(payload.to_string().as_bytes())
        .expect("write stdin");
    child.streamed_wait().expect("run batten")
}

#[test]
fn a_continued_stop_with_no_wake_is_refused_once() {
    let dir = common::scratch_repo("turn-wake-continued");
    fs::write(
        dir.join("batten.toml"),
        "version = 1\n\n[hook.stop]\nwake = true\n",
    )
    .expect("write config");
    fs::write(dir.join("transcript.jsonl"), "").expect("write transcript");
    // A SESSION THAT NEVER WOKE IS NOT HELD TO WAKES: no consumer's Stop is
    // refused for a verb it does not use.
    let never = stop(&dir, true);
    assert_eq!(
        never.status.code(),
        Some(0),
        "an unarmed session ends: {}",
        String::from_utf8_lossy(&never.stderr)
    );
    // Armed by a wake that one Stop uses, the next Stop with none is refused.
    wake(&dir);
    let used = stop(&dir, true);
    assert_eq!(
        used.status.code(),
        Some(0),
        "a pending wake ends the turn: {}",
        String::from_utf8_lossy(&used.stderr)
    );
    let refused = stop(&dir, true);
    let said = String::from_utf8_lossy(&refused.stderr).into_owned();
    assert_eq!(refused.status.code(), Some(2), "refused: {said}");
    assert!(said.contains("wake call missing"), "names the wake: {said}");
    let again = stop(&dir, true);
    assert_eq!(
        again.status.code(),
        Some(0),
        "one refusal per state of the record: {}",
        String::from_utf8_lossy(&again.stderr)
    );
}
