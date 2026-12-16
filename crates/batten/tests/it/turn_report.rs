//! CLOUD-2967's native Stop refusal over the compiled engine: a final message
//! that names a session by id is refused unless this turn read that session.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::path::{Path, PathBuf};

use common::{StateHome as _, batten, init_repo, scratch, write};

const TOKEN: &str = "turn report unread";

/// A session id in the host's tool-call spelling.
const OTHER: &str = "session_01AbCdEfGhIjKlMnOpQrStUv";

/// This session's suffix, as the remote session variable carries it.
const OWN_SUFFIX: &str = "01ZyXwVuTsRqPoNmLkJiHgFe";

fn config() -> String {
    r#"version = 1

[[pattern]]
id = "session-id"
regex = '\bsession_[0-9A-Za-z]{20,}\b'
"#
    .to_owned()
}

fn prompt() -> batten_facts::json::Value {
    batten_facts::json::json!({
        "type": "user", "sessionId": common::session_id("s-1"),
        "message": {"role": "user", "content": "how are the workers doing"},
    })
}

fn said() -> batten_facts::json::Value {
    batten_facts::json::json!({
        "type": "assistant", "sessionId": common::session_id("s-1"),
        "message": {"role": "assistant", "content": [{"type": "text", "text": "checking"}]},
    })
}

/// A `list_events` call on `session`.
fn read(index: usize, session: &str) -> batten_facts::json::Value {
    batten_facts::json::json!({
        "type": "assistant", "sessionId": common::session_id("s-1"),
        "message": {"role": "assistant", "content": [
            {"type": "tool_use", "id": format!("t{index}"),
             "name": "mcp__claude-code-remote__list_events",
             "input": {"session_id": session}}
        ]},
    })
}

fn result(index: usize) -> batten_facts::json::Value {
    batten_facts::json::json!({
        "type": "user", "sessionId": common::session_id("s-1"),
        "message": {"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": format!("t{index}"), "content": "events"}
        ]},
    })
}

fn fixture(name: &str, records: &[batten_facts::json::Value]) -> (PathBuf, PathBuf, PathBuf) {
    let dir = scratch(&format!("turn-report-{name}"));
    let home = scratch(&format!("turn-report-home-{name}"));
    write(&dir, "batten.toml", &config());
    init_repo(&dir);
    let jsonl = records
        .iter()
        .map(batten_facts::json::Value::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    write(&dir, "session.jsonl", &jsonl);
    let path = dir.join("session.jsonl");
    (dir, home, path)
}

/// A Claude Code Stop whose final message is `message`.
fn stopped(dir: &Path, home: &Path, transcript: &Path, message: &str) -> (Option<i32>, String) {
    let envelope = batten_facts::json::json!({
        "hook_event_name": "Stop",
        "session_id": common::session_id("s-1"),
        "stop_hook_active": false,
        "transcript_path": transcript.display().to_string(),
        "last_assistant_message": message,
    })
    .to_string();
    let mut invocation = batten();
    invocation
        .current_dir(dir)
        .state_home(home)
        .env("CLAUDE_CODE_REMOTE_SESSION_ID", format!("cse_{OWN_SUFFIX}"))
        .args(["adjudicate", "--harness", "claude-code"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = invocation.spawn().expect("spawn batten hook");
    {
        use std::io::Write as _;
        child
            .stdin
            .take()
            .expect("the child's stdin")
            .write_all(envelope.as_bytes())
            .expect("write the envelope");
    }
    let outcome = crate::common::finished(child).expect("run batten hook");
    (
        outcome.status.code(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&outcome.stdout),
            String::from_utf8_lossy(&outcome.stderr)
        ),
    )
}

fn naming(id: &str) -> String {
    format!("{id} is still working")
}

#[test]
fn a_final_message_naming_an_unread_session_is_refused() {
    let (dir, home, transcript) = fixture("unread", &[prompt(), said()]);
    let (code, out) = stopped(&dir, &home, &transcript, &naming(OTHER));
    assert_eq!(code, Some(2), "{out}");
    assert!(out.contains(TOKEN), "{out}");
    assert!(out.contains(OTHER), "the id is the subject\n{out}");
}

#[test]
fn a_read_before_the_last_operator_turn_does_not_count() {
    let records = [
        prompt(),
        read(0, OTHER),
        result(0),
        said(),
        prompt(),
        said(),
    ];
    let (dir, home, transcript) = fixture("stale-read", &records);
    let (code, out) = stopped(&dir, &home, &transcript, &naming(OTHER));
    assert_eq!(code, Some(2), "{out}");
    assert!(out.contains(TOKEN), "{out}");
}

#[test]
fn a_second_stop_over_the_same_id_passes() {
    let (dir, home, transcript) = fixture("twice", &[prompt(), said()]);
    let (first, out) = stopped(&dir, &home, &transcript, &naming(OTHER));
    assert_eq!(first, Some(2), "the first Stop is refused\n{out}");
    let (second, out) = stopped(&dir, &home, &transcript, &naming(OTHER));
    assert_eq!(second, Some(0), "the second Stop passes\n{out}");
}

#[test]
fn one_naming_a_session_read_this_turn_is_not() {
    let records = [prompt(), said(), read(0, OTHER), result(0), said()];
    let (dir, home, transcript) = fixture("read", &records);
    let (code, out) = stopped(&dir, &home, &transcript, &naming(OTHER));
    assert_eq!(code, Some(0), "{out}");
    assert!(!out.contains(TOKEN), "{out}");
}

#[test]
fn one_naming_only_this_session_is_not() {
    let (dir, home, transcript) = fixture("own", &[prompt(), said()]);
    let own = format!("session_{OWN_SUFFIX}");
    let (code, out) = stopped(&dir, &home, &transcript, &naming(&own));
    assert_eq!(code, Some(0), "{out}");
    assert!(!out.contains(TOKEN), "{out}");
}

#[test]
fn one_naming_no_session_is_not() {
    let (dir, home, transcript) = fixture("none", &[prompt(), said()]);
    let (code, out) = stopped(&dir, &home, &transcript, "the work is done");
    assert_eq!(code, Some(0), "{out}");
    assert!(!out.contains(TOKEN), "{out}");
}
