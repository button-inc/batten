//! `policy/scheme-follows-judging.rego` over the COMPILED engine (CLOUD-3042):
//! an admitted change to a judging test's expectation raises the receipt
//! scheme in the same change.
//!
//! Each case builds a base commit with a ledger and a `SCHEME` line, then a
//! head that appends a ledger line and edits or leaves the literal, and runs
//! the committed row through `rules::run_static`, so the engine's own
//! `base-delta` and line projection produce what the module reads.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::fs;
use std::path::{Path, PathBuf};

use batten::config_model::Rule;
use batten::rules;

const LEDGER: &str = ".batten/asked.jsonl";
const SCHEME_FILE: &str = "crates/batten/src/step.rs";
const STALE: &str = "version key stale";

/// The scheme file's body at `n`.
fn scheme(n: u32) -> String {
    format!("//! step\npub const SCHEME: u32 = {n};\n")
}

/// One ledger line: `question` answered `answer`.
fn asked(question: &str, answer: &str) -> String {
    format!(
        "{}\n",
        batten_facts::json::json!({
            "question": question,
            "options": [{"label": "Admit"}, {"label": "Do not admit"}],
            "answer": answer,
            "at": 1,
            "head": "0".repeat(40),
        })
    )
}

const JUDGING: &str = "Admit test-expectation-changed crates/batten/tests/it/verdict.rs::a_case?";
const ELSEWHERE: &str = "Admit test-expectation-changed crates/batten/tests/it/codemod.rs::a_case?";

// needs-real-fixture: CLOUD-3042 the engine resolves `base-delta` against a
// real base ref, so `repo` builds history with real git, as fixture_forks.rs.
fn repo(name: &str, base: &[(&str, String)], head: &[(&str, String)], target: bool) -> PathBuf {
    let root = common::scratch(name);
    crate::common::init_main(&root);
    write_all(&root, base);
    fs::write(root.join("seed.txt"), "seed\n").expect("seed");
    crate::common::commit_all(&root, "base");
    if target {
        let at = crate::common::head(&root);
        common::git_in(
            &root,
            &["update-ref", "refs/remotes/origin/main", at.trim()],
        );
    }
    write_all(&root, head);
    let source = common::at_root("policy/scheme-follows-judging.rego")
        .canonicalize()
        .expect("the committed module");
    fs::create_dir_all(root.join("policy")).expect("policy dir");
    fs::copy(source, root.join("policy/scheme-follows-judging.rego")).expect("install module");
    root
}

fn write_all(root: &Path, files: &[(&str, String)]) {
    for (path, body) in files {
        let full = root.join(path);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("parent");
        }
        fs::write(full, body).expect("write");
    }
}

fn row() -> Rule {
    batten_facts::json::from_value(batten_facts::json::json!({
        "id": "version fix stale",
        "kind": "policy",
        "scope": "tree",
        "base": "origin/main",
        "delta_sources": [LEDGER, SCHEME_FILE],
        "line_sources": [LEDGER, SCHEME_FILE],
        "module": "policy/scheme-follows-judging.rego",
        "severity": "deny",
    }))
    .expect("the committed row's shape")
}

/// Each finding as `verdict path[:line]`.
fn findings(root: &Path) -> Vec<String> {
    let verdicts = common::verdicts_in(root);
    let patterns = common::committed_patterns();
    rules::run_static(
        &batten::loader::config::ParseCache::off(),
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
    .expect("the row runs")
    .findings
    .into_iter()
    .map(|finding| match finding.line {
        Some(line) => format!("{} {}:{line}", finding.rule, finding.path),
        None => format!("{} {}", finding.rule, finding.path),
    })
    .collect()
}

/// The base every case starts from: one ledger line, scheme 1.
fn base() -> Vec<(&'static str, String)> {
    vec![
        (LEDGER, asked("an earlier question?", "Admit")),
        (SCHEME_FILE, scheme(1)),
    ]
}

fn appended(line: &str) -> (&'static str, String) {
    (
        LEDGER,
        format!("{}{line}", asked("an earlier question?", "Admit")),
    )
}

#[test]
fn an_admitted_judging_change_without_a_scheme_rise_is_refused() {
    let root = repo(
        "scheme-judging-refused",
        &base(),
        &[appended(&asked(JUDGING, "Admit"))],
        true,
    );
    assert_eq!(findings(&root), vec![format!("{STALE} {LEDGER}:2")]);
}

#[test]
fn the_same_admission_with_the_scheme_raised_passes() {
    let root = repo(
        "scheme-judging-raised",
        &base(),
        &[appended(&asked(JUDGING, "Admit")), (SCHEME_FILE, scheme(2))],
        true,
    );
    assert!(findings(&root).is_empty(), "{:?}", findings(&root));
}

#[test]
fn a_scheme_left_equal_or_lowered_is_refused() {
    let root = repo(
        "scheme-judging-lowered",
        &[
            (LEDGER, asked("an earlier question?", "Admit")),
            (SCHEME_FILE, scheme(3)),
        ],
        &[appended(&asked(JUDGING, "Admit")), (SCHEME_FILE, scheme(2))],
        true,
    );
    assert_eq!(findings(&root), vec![format!("{STALE} {LEDGER}:2")]);
}

#[test]
fn an_admission_outside_the_judging_paths_passes() {
    let root = repo(
        "scheme-judging-elsewhere",
        &base(),
        &[appended(&asked(ELSEWHERE, "Admit"))],
        true,
    );
    assert!(findings(&root).is_empty(), "{:?}", findings(&root));
}

#[test]
fn a_ledger_line_already_on_the_base_is_not_read_again() {
    let on_base = asked(JUDGING, "Admit");
    let root = repo(
        "scheme-judging-on-base",
        &[(LEDGER, on_base.clone()), (SCHEME_FILE, scheme(1))],
        &[(LEDGER, format!("{on_base}{}", asked("unrelated?", "Admit")))],
        true,
    );
    assert!(findings(&root).is_empty(), "{:?}", findings(&root));
}

#[test]
fn an_unresolvable_base_is_a_finding_not_a_pass() {
    let root = repo(
        "scheme-judging-no-base",
        &base(),
        &[appended(&asked(JUDGING, "Admit"))],
        false,
    );
    let found = findings(&root);
    assert!(
        found.iter().any(|line| line.starts_with(STALE)),
        "a base that will not resolve is reported: {found:?}"
    );
}

#[test]
fn a_refused_answer_naming_a_judging_pair_passes() {
    let root = repo(
        "scheme-judging-refused-answer",
        &base(),
        &[appended(&asked(JUDGING, "Do not admit"))],
        true,
    );
    assert!(findings(&root).is_empty(), "{:?}", findings(&root));
}

#[test]
fn an_edited_scheme_file_with_no_lines_is_a_finding() {
    let root = repo(
        "scheme-judging-no-lines",
        &base(),
        &[(SCHEME_FILE, scheme(2))],
        true,
    );
    // The row reads step.rs's lines; this case drops them from the row's
    // line sources, as a narrowed run would.
    let verdicts = common::verdicts_in(&root);
    let patterns = common::committed_patterns();
    let mut narrowed = row();
    narrowed.line_sources = vec![LEDGER.to_owned()];
    let scan = rules::run_static(
        &batten::loader::config::ParseCache::off(),
        &[narrowed],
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
        &root,
    )
    .expect("the row runs");
    assert!(
        scan.findings
            .iter()
            .any(|finding| finding.path == SCHEME_FILE),
        "an edited scheme file this run could not read is reported"
    );
}
