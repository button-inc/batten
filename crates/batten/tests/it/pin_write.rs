//! A dispatched session is refused a pin move (CLOUD-3000), over the compiled
//! binary. Each case writes this session's parent record with
//! `session_setup::record_parent`, from a payload naming a parent or naming
//! none, inside the scratch repository the hook then runs in, so the reader's
//! `git_dir_of(hook_authority_root())` resolves to that repository.

#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;
use std::path::{Path, PathBuf};

const SESSION: &str = "c";
/// The deny line THIS rule writes: its verdict in the verdict position. Another
/// rule may name `pin write refused` as its subject, which is not this rule
/// refusing.
const VERDICT: &str = "batten deny pin write refused";

/// A bench registering ONLY `pin write refused`, from its committed bytes.
fn bench(name: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let module = batten::fsio::stream::source_text(root.join("policy/pin-is-the-dispatchers.rego"))
        .expect("the module is readable");
    common::Fixture::new(name)
        .config(
            "version = 1\n\n\
             [[rule]]\nid = \"pin write refused\"\nkind = \"policy\"\n\
             scope = \"mediated_call\"\nmodule = \"policy/pin-is-the-dispatchers.rego\"\n\
             severity = \"deny\"\n\n\
             [[verdict]]\nid = \"pin write refused\"\n\
             gloss = \"a dispatched session tried to move the engine pin\"\n\
             class = \"the pin is the dispatching session's\"\n\n\
             [[verdict.route]]\nid = \"pin write first\"\nkind = \"issue\"\n\
             target = \"message your dispatching session\"\n",
        )
        .file("policy/pin-is-the-dispatchers.rego", &module)
        .git()
        .base_commit()
        .build()
}

/// Write this session's parent record: naming parent `p`, or naming none.
fn record(dir: &Path, parent: bool) {
    let git_dir = batten::git::git_dir(&batten_ambient::host::current().unwrap_or_default(), dir)
        .expect("the bench has a git dir");
    let payload = if parent {
        batten_facts::json::json!({"ccr": {"id": SESSION, "parent_session_id": "p"}})
    } else {
        batten_facts::json::json!({"ccr": {"id": SESSION}})
    };
    assert!(batten::session_setup::record_parent(
        &common::case_env(),
        &batten::fsio::files::Disk,
        &git_dir,
        SESSION,
        &payload
    ));
}

/// A `PreToolUse` call to `tool` with `input` from this session: what the door
/// said.
fn tool_call(dir: &Path, tool: &str, input: &batten_facts::json::Value) -> String {
    let payload = batten_facts::json::json!({
        "hook_event_name": "PreToolUse",
        "session_id": SESSION,
        "cwd": dir,
        "tool_name": tool,
        "tool_input": input,
    })
    .to_string();
    let answer = common::stdin_run(
        &mut common::batten(),
        dir,
        &["adjudicate", "--harness", "claude-code"],
        &payload,
    );
    format!("{}{}", common::stdout(&answer), common::stderr(&answer))
}

fn bash(dir: &Path, command: &str) -> String {
    tool_call(
        dir,
        "Bash",
        &batten_facts::json::json!({"command": command}),
    )
}

fn config_path(dir: &Path) -> String {
    std::fs::canonicalize(dir)
        .expect("the bench resolves")
        .join("batten.toml")
        .display()
        .to_string()
}

/// The five calls the rule refuses a dispatched session.
fn refused_calls(dir: &Path) -> Vec<(&'static str, String)> {
    let path = config_path(dir);
    vec![
        ("engine pin", bash(dir, "batten engine pin")),
        ("engine pin tag", bash(dir, "batten engine pin v0.0.1")),
        ("engine update", bash(dir, "batten engine update")),
        (
            "edit engine line",
            tool_call(
                dir,
                "Edit",
                &batten_facts::json::json!({
                    "file_path": path,
                    "old_string": "engine = { release = \"v0.0.1\" }",
                    "new_string": "engine = { release = \"v0.0.2\" }",
                }),
            ),
        ),
        (
            "write config",
            tool_call(
                dir,
                "Write",
                // The config as it stands: no row changes, so no other rule
                // has a reason to refuse the write.
                &batten_facts::json::json!({
                    "file_path": path,
                    "content": batten::fsio::stream::source_text(dir.join("batten.toml"))
                        .expect("the bench config"),
                }),
            ),
        ),
    ]
}

#[test]
fn a_dispatched_session_is_refused_a_pin_move() {
    let dir = bench("pin-write-dispatched");
    record(&dir, true);
    for (label, said) in refused_calls(&dir) {
        assert!(said.contains(VERDICT), "{label}: {said}");
    }
}

#[test]
fn a_dispatched_session_still_reads_the_pin_and_edits_elsewhere() {
    let dir = bench("pin-write-admitted");
    record(&dir, true);
    let elsewhere = crate::common::outside_tmp().join("batten-pin-write-elsewhere/batten.toml");
    let admitted = [
        ("pin check", bash(&dir, "batten engine pin --check")),
        (
            "edit other key",
            tool_call(
                &dir,
                "Edit",
                &batten_facts::json::json!({
                    "file_path": config_path(&dir),
                    "old_string": "version = 1",
                    "new_string": "version = 1 ",
                }),
            ),
        ),
        (
            "edit outside the checkout",
            tool_call(
                &dir,
                "Edit",
                &batten_facts::json::json!({
                    "file_path": elsewhere,
                    "old_string": "engine = { release = \"v0.0.1\" }",
                    "new_string": "engine = { release = \"v0.0.2\" }",
                }),
            ),
        ),
    ];
    for (label, said) in admitted {
        assert!(!said.contains(VERDICT), "{label}: {said}");
    }
}

#[test]
fn a_session_with_no_parent_moves_the_pin() {
    let dir = bench("pin-write-orphan");
    record(&dir, false);
    for (label, said) in refused_calls(&dir) {
        assert!(!said.contains(VERDICT), "{label}: {said}");
    }
}

#[test]
fn a_session_with_no_record_is_not_judged() {
    let dir = bench("pin-write-unrecorded");
    for (label, said) in refused_calls(&dir) {
        assert!(!said.contains(VERDICT), "{label}: {said}");
    }
}
