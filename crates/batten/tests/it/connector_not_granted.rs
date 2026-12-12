//! `connector grant loose` over the compiled binary (CLOUD-1260).
//!
//! **The question a `with input as` case cannot answer.** The module's own `test_`
//! rules pin the predicate and nothing else: they hand it a fabricated
//! `input.tree.documents[".claude/settings.json"]` and ask what it decides. What
//! they cannot establish is whether the ENGINE builds that key at all for a path
//! inside a DOTFILE DIRECTORY — and if it does not, the module is silent on every
//! tree, a dead gate and a repository that dropped the raw grants being
//! byte-identical on the decision surface. That is the class
//! `rules/policy-modules.md` records two live instances of, both found by
//! adding this tier rather than by reading.
//!
//! **The proof is structural rather than an extra assertion.** A refusal can only
//! be raised if `allows` is defined, and `allows` is defined only if the engine
//! parsed the dotfile. So the one case below exiting `2` IS the evidence that the
//! document was read; were the walker skipping `.claude/`, it would exit `0` and
//! fail. It also asserts what no `test_` rule can: the RENDERED finding never
//! restates a grant (rule 4).
//!
//! THE DECISIONS ARE THE MODULE'S OWN `test_` RULES (CLOUD-3136), judged in
//! process by the `policy:` mutation suite. The five cases that only restated
//! them moved there: the positive (`test_a_tree_granting_nothing_raw_is_clean`),
//! the write exemption (`test_a_write_grant_is_clean`), the named and globbed
//! refusals (`test_a_named_raw_tool_is_refused`,
//! `test_a_globbed_server_grant_is_refused`), and could-not-look
//! (`test_no_settings_file_answers_nothing`).
//!
//! The module under test is `include_str!`d from `policy/` rather than copied, so
//! this suite cannot drift from the predicate that ships.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::path::{Path, PathBuf};
use std::process::Output;

use common::{batten, git_in, scratch, stderr, stdout, write};

/// The shipped predicate, never a copy of it.
static MODULE: std::sync::LazyLock<String> =
    std::sync::LazyLock::new(|| common::policy_module("connector-not-granted.rego"));

/// Registers the shipped module over the dotfile, with the class it raises.
///
/// The `documents` row is the whole subject of this suite: it is what asks the
/// engine to parse a path under `.claude/`, and every case below is an
/// observation of whether that happened.
const CONFIG: &str = r#"version = 1

[[rule]]
id = "connector grant loose"
kind = "policy"
scope = "tree"
documents = [".claude/settings.json"]
module = "connector-not-granted.rego"
severity = "deny"

[[verdict]]
id = "connector grant loose"
gloss = "a reduced tool is also granted raw, so the reduction decides nothing"
class = "A fixture copy of the shipped class; the registry's own row is in batten.toml."

[[verdict.route]]
id = "task run first"
kind = "document"
target = "connector-not-granted.rego"
"#;

/// A repository fixture, optionally carrying a settings file with `permissions.allow`.
///
/// One per case: these run in parallel and `git init` races on a shared
/// directory, which is a fact about the harness rather than about the predicate.
fn fixture(name: &str, allow: Option<&str>) -> PathBuf {
    let repo = scratch(&format!("connector-not-granted-{name}"));
    write(&repo, "batten.toml", CONFIG);
    write(&repo, "connector-not-granted.rego", MODULE.as_str());
    if let Some(entries) = allow {
        write(
            &repo,
            ".claude/settings.json",
            &format!("{{\n  \"permissions\": {{\n    \"allow\": {entries}\n  }}\n}}\n"),
        );
    }
    git_in(&repo, &["init", "-q", "-b", "main", "."]);
    // Tracked, because a consumer's settings file is committed and a suite that
    // only ever judged an untracked one would not be asking this repository's
    // question.
    git_in(&repo, &["add", "-A"]);
    repo
}

fn check(repo: &Path) -> Output {
    // PROCESS-BOUNDARY: the engine's own walk of a dotfile directory and its
    // rendered finding, neither of which a `with input as` rule can reach.
    let mut command = batten();
    command.current_dir(repo).arg("check");
    command.streamed_output().expect("run batten check")
}

#[test]
fn the_finding_is_a_pointer_and_never_the_grant_it_refuses() {
    // Non-negotiable rule 4 on the one gate whose subject is a list of strings a
    // reader could be tempted to echo. The finding carries the path and a count;
    // restating the entries would be the payload-in-the-finding shape.
    let repo = fixture(
        "pointer-only",
        Some(r#"["mcp__Linear", "mcp__Linear__*", "mcp__Linear__get_issue"]"#),
    );
    let outcome = check(&repo);
    let (answer, cause) = (stdout(&outcome), stderr(&outcome));
    let rendered = format!("{answer}{cause}");
    assert_eq!(outcome.status.code(), Some(2), "{rendered}");
    assert!(
        !rendered.contains("mcp__Linear__get_issue"),
        "the offending entries must not be restated in the finding:\n{rendered}"
    );
}
