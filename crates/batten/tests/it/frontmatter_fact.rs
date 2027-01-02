//! The leading frontmatter of documents a policy row names, as a fact a module
//! decides over (task #49), through `adjudicate` in process: the subject is the
//! decision, never the process.
//!
//! Only the block is read, under a cap, so a document whose block does not
//! close inside it answers null and its body can never decide anything.

use crate::common;

use std::path::{Path, PathBuf};

/// A module refusing a write of `<x>.txt` exactly when what it states about
/// `rules/<x>.md`'s frontmatter holds, so each case reads one answer.
const MODULE: &str = r#"package batten.fixture.frontmatter

import rego.v1

rules contains "front read missing"

fm := input.facts.frontmatter

refused(name) := {
	"rule": "front read missing",
	"verdict": "front read missing",
	"subjects": [{"artifact": name}],
}

violation contains refused("a") if {
	input.call.writes == "a.txt"
	fm["rules/a.md"].batten.governs.types == ["rust"]
}

violation contains refused("b") if {
	input.call.writes == "b.txt"
	fm["rules/b.md"] == null
}

violation contains refused("c") if {
	input.call.writes == "c.txt"
	fm["rules/c.md"] == null
}

violation contains refused("d") if {
	input.call.writes == "d.txt"
	not "rules/d.md" in object.keys(fm)
}
"#;

fn fixture(name: &str) -> PathBuf {
    // A fence the cap cuts: the block runs past 16 KiB before it closes.
    let unclosed = format!(
        "---\nbatten:\n  note: {}\n---\nbody\n",
        "x".repeat(20 * 1024)
    );
    common::Fixture::new(name)
        .config(
            "version = 1\n\n\
             [[rule]]\n\
             id = \"front read missing\"\n\
             no_fix_reason = \"a fixture row\"\n\
             kind = \"policy\"\n\
             scope = \"mediated_call\"\n\
             module = \"policy/frontmatter.rego\"\n\
             severity = \"deny\"\n\
             frontmatter = [\"rules/a.md\", \"rules/b.md\", \"rules/c.md\"]\n\n\
             [[verdict]]\n\
             id = \"front read missing\"\n\
             gloss = \"a write a named document's frontmatter decided\"\n\
             class = \"\"\"\na write its document's frontmatter decided\n\"\"\"\n\n\
             [[verdict.route]]\n\
             id = \"front read first\"\n\
             kind = \"document\"\n\
             target = \"rules/a.md\"\n",
        )
        .file("policy/frontmatter.rego", MODULE)
        .file(
            "rules/a.md",
            "---\nbatten:\n  governs:\n    types: [rust]\n---\n# A\n\nbatten: not this\n",
        )
        .file("rules/b.md", "# B\n\nno fence at all\n")
        .file("rules/c.md", &unclosed)
        .file("rules/d.md", "---\nbatten: {}\n---\n")
        .base_commit()
        .build()
}

/// Whether a write of `name` is refused.
fn refused(dir: &Path, name: &str) -> bool {
    let said = common::stdout(&common::adjudicate_output(
        dir,
        &["--harness", "claude-code"],
        &batten_facts::json::json!({
            "hook_event_name": "PreToolUse",
            "session_id": common::session_id("front"),
            "cwd": dir,
            "tool_name": "Write",
            "tool_input": {"file_path": dir.join(name), "content": "y\n"},
        })
        .to_string(),
    ));
    assert!(!said.contains("engine-cannot-adjudicate"), "{said}");
    said.contains("front read missing")
}

/// Fails by: the block not parsed, or the body read in its place.
#[test]
fn a_closed_block_reaches_the_module_parsed() {
    let dir = fixture("frontmatter-closed");
    assert!(
        refused(&dir, "a.txt"),
        "the block's own keys, not the body's"
    );
}

/// Fails by: a document with no fence answered with anything but null.
#[test]
fn a_document_with_no_fence_is_null() {
    let dir = fixture("frontmatter-no-fence");
    assert!(refused(&dir, "b.txt"));
}

/// Fails by: reading past the cap to find where a block closes.
#[test]
fn a_block_the_cap_cuts_is_null() {
    let dir = fixture("frontmatter-cut");
    assert!(refused(&dir, "c.txt"));
}

/// Fails by: a document no row named being read at all.
#[test]
fn a_document_no_row_names_is_absent() {
    let dir = fixture("frontmatter-unnamed");
    assert!(refused(&dir, "d.txt"));
    assert!(
        !refused(&dir, "e.txt"),
        "a write no clause names is allowed"
    );
}
