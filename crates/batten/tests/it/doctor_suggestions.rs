//! `doctor` offers a language preset, never switches one on (task #49): a
//! preset whose `suggest_for` names a file type the tracked tree holds, and
//! that no `batten.toml` row enables, is named as a suggestion that never
//! fails the report.

use std::collections::BTreeSet;

use crate::common;

fn table() -> batten::file_types::Table {
    batten::file_types::Table::defaults().expect("ripgrep's table compiles")
}

#[test]
fn a_rust_file_suggests_the_rust_preset() {
    let none = BTreeSet::new();
    let offered = batten::doctor::preset_suggestions(["README.md", "src/lib.rs"], &none, &table());
    assert_eq!(offered, ["rust-quality"]);
}

#[test]
fn an_enabled_preset_is_not_suggested_again() {
    let enabled = BTreeSet::from(["rust-quality"]);
    let offered = batten::doctor::preset_suggestions(["src/lib.rs"], &enabled, &table());
    assert!(offered.is_empty(), "{offered:?}");
}

#[test]
fn a_tree_without_the_type_is_offered_nothing() {
    let none = BTreeSet::new();
    let offered = batten::doctor::preset_suggestions(["README.md", "main.py"], &none, &table());
    assert!(offered.is_empty(), "{offered:?}");
}

/// The report carries the suggestion and stays healthy: a suggestion is advice.
#[test]
fn the_report_names_the_suggestion_without_failing() {
    let repo = common::Fixture::new("doctor-suggests-rust")
        .config("version = 1\n")
        .file("src/lib.rs", "pub fn f() {}\n")
        .git()
        .base_commit()
        .build();
    let report = batten::doctor::diagnose(&batten::loader::config::ParseCache::off(), &repo);
    assert_eq!(report.suggestions, ["rust-quality"]);
    assert_eq!(
        report.ok,
        report.checks.iter().all(|check| check.ok),
        "`ok` follows the checks alone; a suggestion never moves it"
    );
}
