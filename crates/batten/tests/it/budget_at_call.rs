//! A `[budget.*]` set judged at the write that would breach it (CLOUD-2661).
//!
//! `batten check` reported a set over its ceiling only after the edit landed;
//! the mediated path had no budget arm at all. These cases drive the compiled
//! binary's `adjudicate` over a fixture repository, the way
//! `prospective_facts.rs` does. Each refusal case was allowed at its parent.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};

use common::{batten, scratch};

/// A repository with `config` and `files`, committed.
fn fixture(name: &str, config: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = scratch(name);
    std::fs::write(dir.join("batten.toml"), config).unwrap();
    for (path, text) in files {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    common::init_repo(&dir);
    crate::common::commit_all(&dir, "seed");
    dir
}

fn hook(dir: &Path, tool: &str, input: &batten_facts::json::Value) -> Output {
    let payload = batten_facts::json::json!({
        "hook_event_name": "PreToolUse",
        "tool_name": tool,
        "tool_input": input,
    })
    .to_string();
    let mut command = batten();
    command
        .current_dir(dir)
        .args(["adjudicate", "--harness", "claude-code"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().unwrap();
    {
        use std::io::Write as _;
        child
            .stdin
            .as_mut()
            .unwrap()
            .write_all(payload.as_bytes())
            .unwrap();
    }
    crate::common::finished(child).unwrap()
}

/// The deny reason, or `None` when the call is not refused.
fn denied(output: &Output) -> Option<String> {
    let raw = common::stdout(output);
    let document: batten_facts::json::Value = batten_facts::json::from_str(raw.trim()).ok()?;
    let inner = &document["hookSpecificOutput"];
    (inner["permissionDecision"] == "deny").then(|| {
        inner["permissionDecisionReason"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    })
}

fn edit(dir: &Path, path: &str, old: &str, new: &str) -> Output {
    hook(
        dir,
        "Edit",
        &batten_facts::json::json!({"file_path": dir.join(path), "old_string": old, "new_string": new}),
    )
}

/// `[budget.always]` over `CLAUDE.md`, at exactly its current token count.
fn always(name: &str, text: &str) -> PathBuf {
    let tokens = batten::budget::tokens(&batten::budget::loaded(text));
    fixture(
        name,
        &format!(
            "version = 1\n\n[budget.always]\nfiles = [\"CLAUDE.md\"]\nmax_tokens = {tokens}\n"
        ),
        &[("CLAUDE.md", text)],
    )
}

const CONTRACT: &str = "# The contract\n\nOne line of rules.\n";

#[test]
fn an_edit_that_pushes_a_literal_set_over_its_ceiling_is_refused_at_the_call() {
    let dir = always("budget-call-refused", CONTRACT);
    let grown = format!("One line of rules.{}", " more words".repeat(4));
    let reason = denied(&edit(&dir, "CLAUDE.md", "One line of rules.", &grown))
        .expect("the edit is refused at the call");
    assert!(reason.contains("budget.always"), "{reason}");
    assert!(!reason.contains("more words"), "pointer-only: {reason}");
}

#[test]
fn the_projection_not_the_disk_is_what_is_counted() {
    let dir = always("budget-projection", CONTRACT);
    let batch = batten_facts::json::json!({
        "file_path": dir.join("CLAUDE.md"),
        "edits": [
            {"old_string": "# The contract", "new_string": "# The contract"},
            {"old_string": "One line of rules.", "new_string": format!("One line of rules.{}", " more words".repeat(4))},
        ],
    });
    assert!(
        denied(&hook(&dir, "MultiEdit", &batch)).is_some(),
        "the second span grows it"
    );
    assert!(
        denied(&edit(&dir, "CLAUDE.md", "One line", "One")).is_none(),
        "a shrink stays under"
    );
}

#[test]
fn an_edit_that_shrinks_an_over_budget_set_is_admitted() {
    let dir = fixture(
        "budget-repair",
        "version = 1\n\n[budget.always]\nfiles = [\"CLAUDE.md\"]\nmax_tokens = 1\n",
        &[("CLAUDE.md", CONTRACT)],
    );
    assert!(
        denied(&edit(&dir, "CLAUDE.md", "One line of rules.", "Rules.")).is_none(),
        "the repair of a standing breach is admitted"
    );
}

/// The `doctrine` preset enabled, its documents being `docs/*.md`.
const DOCTRINE: &str = "version = 1\n\n\
    [[pattern]]\nid = \"doctrine-documents\"\nregex = '^docs/[^/]+\\.md$'\n\n\
    [[rule]]\nid = \"document spill exceeded\"\n\
    no_fix_reason = \"class 3 (a call rewrite)\"\n\
    kind = \"policy\"\nscope = \"mediated_call\"\npreset = \"doctrine\"\nseverity = \"deny\"\n";

/// A governing document arrives whole or not at all, so a write that leaves
/// one past the spill threshold — the `o200k` count past which a read is
/// replaced by a capture pointer — is refused; one at or under it, or any
/// file the pattern does not name, is not. Judged in tokens by the spill's
/// own counter and bound, never in lines or bytes.
#[test]
fn a_document_written_past_the_spill_threshold_is_refused() {
    let dir = fixture("doctrine-spill", DOCTRINE, &[("README.md", "seed\n")]);
    let write = |path: &str, words: usize| {
        hook(
            &dir,
            "Write",
            &batten_facts::json::json!({"file_path": dir.join(path), "content": "word ".repeat(words)}),
        )
    };
    let reason = denied(&write("docs/rules.md", 5_000)).expect("past the threshold");
    assert!(reason.contains("document spill exceeded"), "{reason}");
    assert!(!reason.contains("word word"), "pointer-only: {reason}");
    assert!(denied(&write("docs/rules.md", 100)).is_none(), "under it");
    assert!(
        denied(&write("notes.md", 5_000)).is_none(),
        "a file the pattern does not name"
    );
}

/// A set with an `embedded` entry does not judge `max_tokens` at the call: the
/// key's string is a parsed document (`Surface::Check`), so `check` judges it.
#[test]
fn a_set_with_an_embedded_entry_does_not_judge_max_tokens_at_the_call() {
    let dir = fixture(
        "budget-embedded",
        "version = 1\n\n[budget.always]\nfiles = [\"CLAUDE.md\"]\nmax_tokens = 1\n\n[[budget.always.embedded]]\npath = \"host.toml\"\nkey = \"prompt\"\n",
        &[("CLAUDE.md", CONTRACT), ("host.toml", "prompt = \"hi\"\n")],
    );
    let grown = format!("One line of rules.{}", " more words".repeat(4));
    assert!(
        denied(&edit(&dir, "CLAUDE.md", "One line of rules.", &grown)).is_none(),
        "an embedded set's totals are not judged at the call"
    );
}

#[test]
fn a_missing_literal_member_leaves_the_totals_unjudged() {
    let dir = fixture(
        "budget-missing-member",
        "version = 1\n\n[budget.pair]\nfiles = [\"CLAUDE.md\", \"AGENTS.md\"]\nmax_tokens = 1\n",
        &[("CLAUDE.md", CONTRACT)],
    );
    let grown = format!("One line of rules.{}", " more words".repeat(4));
    assert!(denied(&edit(&dir, "CLAUDE.md", "One line of rules.", &grown)).is_none());
}

#[test]
fn a_repository_with_no_budget_reads_no_file_and_allows() {
    let dir = fixture("budget-none", "version = 1\n", &[("CLAUDE.md", CONTRACT)]);
    let grown = format!("One line of rules.{}", " more words".repeat(40));
    assert!(denied(&edit(&dir, "CLAUDE.md", "One line of rules.", &grown)).is_none());
}

#[test]
fn literal_entry_reads_glob_syntax() {
    for entry in ["a*", "a?", "a[b]", "{a,b}", "a\\b"] {
        assert!(!batten::budget::literal_entry(entry), "{entry}");
    }
    assert!(batten::budget::literal_entry(".claude/CLAUDE.md"));
}
