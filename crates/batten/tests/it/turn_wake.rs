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
    let home = dir.join("hook-home");
    fs::create_dir_all(&home).expect("home dir");
    let payload = serde_json::json!({
        "session_id": "wake-continued",
        "transcript_path": dir.join("transcript.jsonl"),
        "cwd": dir,
        "hook_event_name": "Stop",
        "stop_hook_active": active,
    });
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
    fs::write(dir.join("batten.toml"), "version = 1\n").expect("write config");
    fs::write(dir.join("transcript.jsonl"), "").expect("write transcript");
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
