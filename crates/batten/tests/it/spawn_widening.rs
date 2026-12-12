//! `spawn add other` over the compiled engine (CLOUD-1338).
//!
//! # Why this tier, and what the module's own suite structurally cannot prove
//!
//! The module's `test_` cases hand themselves a `base-delta` object, so they are
//! green over a shape the engine may never build — the hazard
//! `.claude/rules/policy-modules.md` names, and the hazard this particular rule
//! walked into four separate times while it was being written:
//!
//! 1. the two `[[pattern]]` ids were undeclared, so both lookups resolved to
//!    undefined and neither clause could hold;
//! 2. the row declared `sources` where the delta reader needs `delta_sources`,
//!    so no base side was acquired and every run reported could-not-look;
//! 3. it then declared `delta_sources` and no `line_sources`, so the WORKING
//!    side was empty and both clauses ran over nothing;
//! 4. and a comprehension over an absent `base-lines` key yields the EMPTY SET
//!    rather than undefined, which made every line of every unchanged file read
//!    as added — 81 of 81 engine modules refused on one run.
//!
//! Three of those four are byte-identical to a passing gate on the decision
//! surface. Every one was found by SEEDING a refusal and watching for it, never
//! by reading a clean exit — which is why the acceptance case below seeds rather
//! than asserts absence.
//!
//! # Where the decisions live (CLOUD-3136)
//!
//! The module's own `test_` rules, judged in process by the `policy:` mutation
//! suite, which fabricate the delta the engine builds. The one case that stays,
//! `an_added_spawn_escape_is_refused`, seeds a refusal over a real git base so
//! the engine's own `base-lines` delta and declared-path walk are what the rule
//! reads. The placement half, which is the one that failed in the field (the
//! table is deny-by-omission, so widening it is a two-word edit), is
//! `test_an_added_spawn_placement_is_refused`; the other cases that only restated
//! a rule moved to `test_an_added_escape_in_another_crates_source_is_refused`,
//! `test_an_unchanged_engine_module_is_clean`, `test_removing_a_placement_is_clean`,
//! `test_the_test_module_idiom_is_exempt_under_src_too`,
//! `test_a_spawn_lint_after_another_is_still_refused`,
//! `test_a_lint_that_spawns_nothing_is_not_an_escape`,
//! `test_a_doc_comment_naming_a_lint_is_not_an_escape` and
//! `test_an_escape_reindented_in_place_is_clean`.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::fs;
use std::path::{Path, PathBuf};

use batten::config_model::Rule;
use batten::rules;

/// The row as `batten.toml` declares it, deserialized rather than
/// struct-literalled: `Rule` carries `deny_unknown_fields`, so this goes through
/// the same column census a consumer's config does.
///
/// **BOTH SOURCE KEYS, because they fill different halves and the module
/// subtracts one from the other.** A row carrying only one of them is defect 2
/// or 3 above, and both reported clean.
///
/// **THE COMMITTED GLOBS, READ RATHER THAN RESTATED** (CLOUD-2789): the copy
/// here named `crates/batten/src/*.rs` long after the row read every crate,
/// recursively, so a row narrowed back stayed green under this suite.
fn row() -> Rule {
    let sources = |key| crate::source_scope::committed_rule_sources("spawn add other", key);
    serde_json::from_value(serde_json::json!({
        "id": "spawn add other",
        "kind": "policy",
        "scope": "tree",
        "base": "origin/main",
        "delta_sources": sources("delta_sources"),
        "line_sources": sources("line_sources"),
        "module": "policy/spawn-widening.rego",
        "severity": "deny",
    }))
    .expect("the row batten.toml declares")
}

/// What the working tree does to the base: files written, files removed.
struct Head<'a> {
    written: &'a [(&'a str, &'a str)],
    removed: &'a [&'a str],
}

/// A repository whose `origin/main` carries `base`, with `head` applied on top.
fn repo(name: &str, base: &[(&str, &str)], head: &Head<'_>) -> PathBuf {
    let root = common::scratch(&format!("spawn-widening-{name}"));
    common::git_in(&root, &["init", "--initial-branch=main"]);
    write_all(&root, base);
    install_module(&root);
    common::git_in(&root, &["add", "-A"]);
    common::git_in(&root, &["commit", "-m", "base"]);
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

fn write_all(root: &Path, files: &[(&str, &str)]) {
    for (path, body) in files {
        let full = root.join(path);
        if let Some(parent) = full.parent() {
            fs::create_dir_all(parent).expect("scratch parent");
        }
        fs::write(full, body).expect("write fixture file");
    }
}

/// The COMMITTED module, copied in rather than restated: an inline copy would
/// drift from the shipped one and pass while the real gate was broken.
fn install_module(root: &Path) {
    let source = common::at_root("policy/spawn-widening.rego")
        .canonicalize()
        .expect("the committed module is where the row says it is");
    fs::create_dir_all(root.join("policy")).expect("scratch policy dir");
    fs::copy(source, root.join("policy/spawn-widening.rego")).expect("install committed module");
}

fn verdicts(root: &Path) -> Vec<String> {
    // THE COMMITTED PATTERN TABLE, derived rather than listed — the same reason
    // `install_module` copies the module in: a hand-written copy would drift
    // from the shipped regex and let these cases pass over a broken one. An
    // empty table makes `check_pattern_refs` refuse the load outright, so the
    // whole file would go red over a module that is fine.
    //
    // A CONSUMER MODULE MAY READ THE REGISTRY, unlike a preset: the exemption
    // `.claude/rules/policy-modules.md` records is for compiled-in presets,
    // whose consumers cannot add rows on their behalf. This module ships beside
    // the `batten.toml` that declares its two, so supplying them here is the
    // shape a real consumer has rather than a harness inventing vocabulary.
    let patterns = common::committed_patterns();
    let declared = common::verdicts_in(root);
    rules::run_static(
        &[row()],
        &[],
        batten::policy::Vocabulary {
            patterns: &patterns,
            verdicts: &declared,
            words: None,
            recorders: &[],
            registers: &[],
            traversals: &[],
            records: &[],
        },
        root,
    )
    .expect("the read surface runs a policy row")
    .findings
    .into_iter()
    .map(|finding| finding.rule)
    .collect()
}

const CLEAN_MODULE: &str = "fn ordinary() {}\n";

const ADAPTERS: &str = "package batten.spawn_adapters\n\nadapters := {\n\t\"exec\",\n}\n";

/// **THE CASE THE RULE EXISTS FOR, half one — and it SEEDS.**
///
/// Asserting a clean tree stays clean would have passed over three of the four
/// defects this module shipped with. The only reading that tells a live gate
/// from a dead one is a refusal that arrives.
#[test]
fn an_added_spawn_escape_is_refused() {
    let root = repo(
        "escape-added",
        &[
            ("crates/batten/src/thing.rs", CLEAN_MODULE),
            ("policy/spawn-adapters.rego", ADAPTERS),
        ],
        &Head {
            written: &[(
                "crates/batten/src/thing.rs",
                "fn ordinary() {}\n#[expect(clippy::disallowed_types)]\nfn spawner() {}\n",
            )],
            removed: &[],
        },
    );
    assert_eq!(
        verdicts(&root),
        vec![String::from("spawn add other")],
        "an escape this change added is the whole subject of the rule"
    );
}
