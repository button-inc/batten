//! The `shell retire partial` fixture both its suites build (CLOUD-2904):
//! `shell_retirement`'s cases in `it`, and `shell_retirement_cost`'s count in
//! its own binary, where an allocator that counts every allocation is that
//! binary's alone. Helpers only — a `#[test]` here would run in both.

use std::fs;
use std::path::{Path, PathBuf};

use batten::config_model::Rule;
use batten::rules;

use crate::common;

/// The row as `batten.toml` declares it, deserialized rather than
/// struct-literalled: `Rule` carries `deny_unknown_fields`, so this goes through
/// the same column census a consumer's config does and a row the loader would
/// refuse cannot be smuggled in by hand.
pub(crate) fn row() -> Rule {
    serde_json::from_value(serde_json::json!({
        "id": "shell retire partial",
        "kind": "policy",
        "scope": "tree",
        "base": "origin/main",
        // `**` because the committed row carries it (CLOUD-1080): a withdrawal's
        // declared subject is routinely under neither governed prefix, and a
        // narrow delta hides its death rather than reporting it.
        "delta_sources": ["**"],
        // MIRRORS THE COMMITTED ROW, and `tests/**/*.bats` is load-bearing
        // rather than tidiness, for two independent reasons that both landed.
        // CLOUD-1294: without the entry a suite's lines are never read, so
        // `base-lines` has no entry for it and every case below would pass or
        // fail for the wrong reason. CLOUD-1088: the added arm's admission
        // clause reads `input.tree.lines[path]`, so a fixture whose
        // `line_sources` did not reach a bats path would evaluate that clause
        // over a key nothing fills and report the declaration ignored — on
        // exactly the surface the row is about.
        "line_sources": ["mise-tasks/*.sh", "crates/batten/tests/**/*.rs", "tests/**/*.bats"],
        "module": "policy/shell-retirement.rego",
        "severity": "deny",
    }))
    .expect("the row batten.toml declares")
}

/// A repository whose `origin/main` carries `base`, with `head` applied on top.
///
/// `origin/main` is a real remote-tracking ref rather than a local branch,
/// because that is the name the committed row declares and a fixture that
/// resolved a different one would be testing a different question.
pub(crate) fn repo(name: &str, base: &[(&str, &str)], head: &Head<'_>) -> PathBuf {
    let root = common::scratch(&format!("shell-retirement-{name}"));
    common::git_in(&root, &["init", "--initial-branch=main"]);
    write_all(&root, base);
    install_module(&root);
    common::git_in(&root, &["add", "-A"]);
    common::git_in(&root, &["commit", "-m", "base"]);
    // The remote-tracking ref the row names, pointed at the base commit. No
    // remote is configured: `base_delta` resolves a rev, and a fetch would make
    // the fixture depend on the network for a question that is local.
    let base_sha = common::git_in(&root, &["rev-parse", "HEAD"]);
    common::git_in(
        &root,
        &["update-ref", "refs/remotes/origin/main", &base_sha],
    );

    for path in head.removed {
        fs::remove_file(root.join(path)).expect("remove at head");
    }
    write_all(&root, head.written);
    root
}

/// What the working tree does to the base: files written, files removed.
pub(crate) struct Head<'a> {
    pub(crate) written: &'a [(&'a str, &'a str)],
    pub(crate) removed: &'a [&'a str],
}

pub(crate) fn write_all(root: &Path, files: &[(&str, &str)]) {
    for (path, body) in files {
        let full = root.join(path);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("scratch parent");
        }
        fs::write(full, body).expect("write fixture file");
    }
}

pub(crate) fn install_module(root: &Path) {
    let source = common::at_root("policy/shell-retirement.rego")
        .canonicalize()
        .expect("the committed module is where the row says it is");
    fs::create_dir_all(root.join("policy")).expect("scratch policy dir");
    fs::copy(source, root.join("policy/shell-retirement.rego")).expect("install committed module");
}

/// The vocabulary the installed module needs, read off the module itself
/// (CLOUD-1050). Derived rather than listed: this fixture copies the COMMITTED
/// module in so it cannot drift, and a hand-written table beside it would.
pub(crate) fn scan(root: &Path) -> rules::Scan {
    let verdicts = common::verdicts_in(root);
    // THE COMMITTED PATTERN TABLE, and it stopped being optional the moment the
    // module started resolving `data.batten.patterns[…]` (CLOUD-1219). An empty
    // table makes `check_pattern_refs` refuse the load — every case in this file
    // goes red at once, over a module that is fine. Derived from the committed
    // config for `install_module`'s reason: a hand-written copy would drift and
    // pass here while the real gate was broken.
    let patterns = common::committed_patterns();
    rules::run_static(
        &[row()],
        &[],
        batten::policy::Vocabulary {
            patterns: &patterns,
            verdicts: &verdicts,
            words: None,
            recorders: &[],
            registers: &[],
            traversals: &[],
            records: &[],
        },
        root,
    )
    .expect("the read surface runs a policy row")
}
