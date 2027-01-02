//! What this session has read, as a fact a module decides over (task #49),
//! through `adjudicate` in process: the subject is the decision, never the
//! process.
//!
//! A read is recorded from what the read tool's response says it returned,
//! so a partial read leaves lines owed, a changed file owes all of them again,
//! and a compaction forgets every read.

use crate::common;

use std::path::{Path, PathBuf};

/// A module refusing a write of `notes.txt` until `rules/guide.md` has been
/// read whole at its current text — the shape the Rust preset's gate takes,
/// over a file this fixture names.
const MODULE: &str = r#"package batten.fixture.read_first

import rego.v1

rules contains "guide read missing"

violation contains {
	"rule": "guide read missing",
	"verdict": "guide read missing",
	"subjects": [{"artifact": "rules/guide.md"}],
} if {
	input.call.writes == "notes.txt"
	not read_whole("rules/guide.md")
}

read_whole(path) if {
	account := input.facts["session-reads"][path]
	account.unread == 0
	account.changed == false
}
"#;

fn fixture(name: &str) -> PathBuf {
    fixture_with(name, "")
}

/// [`fixture`] with `extra` appended to its config.
fn fixture_with(name: &str, extra: &str) -> PathBuf {
    common::Fixture::new(name)
        .config(
            "version = 1\n\n\
             [[rule]]\n\
             id = \"guide read missing\"\n\
             no_fix_reason = \"a fixture row\"\n\
             kind = \"policy\"\n\
             scope = \"mediated_call\"\n\
             module = \"policy/read-first.rego\"\n\
             severity = \"deny\"\n\n\
             [[verdict]]\n\
             id = \"guide read missing\"\n\
             gloss = \"a write its governing document was not read whole for\"\n\
             class = \"\"\"\na write before its document was read\n\"\"\"\n\n\
             [[verdict.route]]\n\
             id = \"guide read first\"\n\
             kind = \"document\"\n\
             target = \"rules/guide.md\"\n",
        )
        .config_append(extra)
        .file("policy/read-first.rego", MODULE)
        .file("rules/guide.md", "one\ntwo\nthree\n")
        .file("notes.txt", "x\n")
        .base_commit()
        .build()
}

fn send(dir: &Path, payload: &batten_facts::json::Value) -> String {
    common::stdout(&common::adjudicate_output(
        dir,
        &["--harness", "claude-code"],
        &payload.to_string(),
    ))
}

/// Whether a write of `notes.txt` is refused by the module.
fn write_refused(dir: &Path, session: &str) -> bool {
    let said = send(
        dir,
        &batten_facts::json::json!({
            "hook_event_name": "PreToolUse",
            "session_id": session,
            "cwd": dir,
            "tool_name": "Write",
            "tool_input": {"file_path": dir.join("notes.txt"), "content": "y\n"},
        }),
    );
    assert!(!said.contains("engine-cannot-adjudicate"), "{said}");
    said.contains("guide read missing")
}

/// A `Read` of `rules/guide.md` whose response returned lines
/// `first ..= first + count - 1` of `total`.
fn read(dir: &Path, session: &str, first: u64, count: u64, total: u64) {
    let path = dir.join("rules/guide.md");
    send(
        dir,
        &batten_facts::json::json!({
            "hook_event_name": "PostToolUse",
            "session_id": session,
            "cwd": dir,
            "tool_name": "Read",
            "tool_input": {"file_path": path, "offset": first, "limit": count},
            "tool_response": {"type": "text", "file": {
                "filePath": path,
                "content": "x",
                "numLines": count,
                "startLine": first,
                "totalLines": total,
            }},
        }),
    );
}

/// Fails by: a read credited before it happened, a partial read credited as
/// whole, or the lines of two reads not added together.
#[test]
fn a_write_waits_until_its_document_is_read_whole() {
    let dir = fixture("session-reads-whole");
    let session = common::session_id("whole");
    assert!(write_refused(&dir, &session), "nothing read yet");
    read(&dir, &session, 1, 2, 3);
    assert!(write_refused(&dir, &session), "line 3 is unread");
    read(&dir, &session, 3, 1, 3);
    assert!(!write_refused(&dir, &session), "every line read");
}

/// Fails by: a read the host replaced with a capture pointer credited as
/// read; or the saved copy, once read, not credited to the file it holds.
#[test]
fn a_spilled_read_counts_once_its_saved_copy_is_read() {
    let dir = fixture_with(
        "session-reads-spilled",
        "\n[capture]\nresult_max_tokens = 8\n",
    );
    // OVER 1 KiB: a result no longer than `DEFAULT_INLINE_MAX_BYTES` is never
    // bounded, whatever the token bound, since an `o200k` token is a byte or
    // more.
    let text = "a line of the guide, long enough that forty of them spill\n".repeat(40);
    let text = text.as_str();
    std::fs::write(dir.join("rules/guide.md"), text).unwrap();
    let session = common::session_id("spilled");
    let path = dir.join("rules/guide.md");
    let said = send(
        &dir,
        &batten_facts::json::json!({
            "hook_event_name": "PostToolUse",
            "session_id": session,
            "cwd": dir,
            "tool_name": "Read",
            "tool_input": {"file_path": path},
            "tool_response": {"type": "text", "file": {
                "filePath": path,
                "content": text,
                "numLines": 40,
                "startLine": 1,
                "totalLines": 40,
            }},
        }),
    );
    assert!(
        write_refused(&dir, &session),
        "the model saw a pointer, not the lines"
    );
    let view = said
        .split("; read ")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap_or_else(|| panic!("the response names its saved copy: {said}"));
    send(
        &dir,
        &batten_facts::json::json!({
            "hook_event_name": "PostToolUse",
            "session_id": session,
            "cwd": dir,
            "tool_name": "Read",
            "tool_input": {"file_path": view},
            "tool_response": {"type": "text", "file": {
                "filePath": view,
                "content": "x",
                "numLines": 60,
                "startLine": 1,
                "totalLines": 60,
            }},
        }),
    );
    assert!(
        !write_refused(&dir, &session),
        "the saved copy held every line"
    );
}

/// Fails by: a read of an older text credited after the file changed.
#[test]
fn a_document_changed_since_it_was_read_is_owed_again() {
    let dir = fixture("session-reads-changed");
    let session = common::session_id("changed");
    read(&dir, &session, 1, 3, 3);
    assert!(!write_refused(&dir, &session));
    std::fs::write(dir.join("rules/guide.md"), "one\ntwo\nthree, revised\n").unwrap();
    assert!(
        write_refused(&dir, &session),
        "the text read is not the text now"
    );
}

/// Fails by: a read kept past a compaction, which the model no longer holds;
/// or one session's read credited to another.
#[test]
fn a_compaction_forgets_what_was_read_and_sessions_do_not_share() {
    let dir = fixture("session-reads-compact");
    let session = common::session_id("compact");
    read(&dir, &session, 1, 3, 3);
    assert!(!write_refused(&dir, &session));
    assert!(
        write_refused(&dir, &common::session_id("other")),
        "another session read nothing"
    );
    send(
        &dir,
        &batten_facts::json::json!({
            "hook_event_name": "SessionStart",
            "session_id": session,
            "cwd": dir,
            "source": "compact",
        }),
    );
    assert!(
        write_refused(&dir, &session),
        "the compaction forgot the read"
    );
}
