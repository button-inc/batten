//! `batten test select` over this repository's own tree (CLOUD-2904): the
//! filter the fleet's pre-push Check runs, derived rather than hand-kept.
//! Each case names one class the hand-written filter missed.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use batten::replay::select::{Selection, select, within};

fn chosen(paths: &[&str]) -> Selection {
    let paths: Vec<String> = paths.iter().map(|p| (*p).to_owned()).collect();
    select(&common::at_root(""), &paths)
}

fn has(selection: &Selection, module: &str) -> bool {
    matches!(selection, Selection::Modules(set) if set.contains(module))
}

#[test]
fn select_rego_change_selects_its_module_and_policy_rows() {
    let s = chosen(&["policy/module-map.rego"]);
    assert!(has(&s, "module_map"), "{s:?}");
    assert!(has(&s, "policy_rows"), "{s:?}");
}

#[test]
fn select_config_change_selects_the_config_cases() {
    let s = chosen(&["batten.toml"]);
    assert!(matches!(s, Selection::Modules(_)), "{s:?}");
    assert!(has(&s, "config_lint") || has(&s, "config_schema"), "{s:?}");
}

#[test]
fn select_module_change_selects_its_dependents() {
    // `uses` is reached by `rules`, so a change to it runs `rules`' cases.
    let s = chosen(&["crates/batten-facts/src/uses.rs"]);
    assert!(has(&s, "uses"), "{s:?}");
    assert!(has(&s, "rules"), "{s:?}");
    assert!(has(&s, "use_graph"), "{s:?}");
}

#[test]
fn select_src_change_selects_its_own_module() {
    let s = chosen(&["crates/batten/src/replay.rs"]);
    assert!(has(&s, "replay"), "{s:?}");
}

#[test]
fn select_whole_tree_gates_ride_every_change() {
    let s = chosen(&["policy/module-map.rego"]);
    assert!(has(&s, "document_facts"), "{s:?}");
}

#[test]
fn select_unmappable_path_selects_all() {
    assert_eq!(chosen(&["Cargo.lock"]), Selection::All);
    assert_eq!(chosen(&["crates/batten/src/lib.rs"]), Selection::All);
    assert_eq!(Selection::All.filter(), "all()");
}

/// The `test:select` step row, from the committed config.
fn select_row() -> toml::Table {
    // The raw text: the view drops each row's `run`, the half compared.
    let table: toml::Table = common::committed_config_text()
        .parse()
        .expect("batten.toml is TOML");
    table["step"]
        .as_array()
        .expect("a step table")
        .iter()
        .filter_map(toml::Value::as_table)
        .find(|row| row.get("id").and_then(toml::Value::as_str) == Some("test:select"))
        .expect("a test:select row")
        .clone()
}

fn strings(value: &toml::Value) -> Vec<String> {
    value
        .as_array()
        .expect("an array")
        .iter()
        .filter_map(toml::Value::as_str)
        .map(str::to_owned)
        .collect()
}

#[test]
fn select_step_reads_exactly_what_it_keys() {
    let row = select_row();
    let run = strings(&row["run"]);
    let read: Vec<String> = run
        .windows(2)
        .filter(|pair| pair[0] == "--within")
        .map(|pair| pair[1].clone())
        .collect();
    assert!(
        !read.is_empty(),
        "the row reads every changed path: {run:?}"
    );
    assert_eq!(read, strings(&row["inputs"]));
}

#[test]
fn select_readme_change_outside_the_key_never_narrows() {
    let specs = strings(&select_row()["inputs"]);
    let readme = within(vec!["README.md".to_owned()], &specs);
    assert!(readme.is_empty(), "{readme:?}");
    // Read under the key, a README-only change is no change: `all()`, the
    // widest answer, never a stored narrower one.
    assert_eq!(select(&common::at_root(""), &readme), Selection::All);
    let mixed = within(
        vec!["README.md".to_owned(), "policy/module-map.rego".to_owned()],
        &specs,
    );
    assert_eq!(mixed, vec!["policy/module-map.rego".to_owned()]);
    assert_eq!(
        within(vec!["crates2/x".to_owned()], &["crates".to_owned()]),
        Vec::<String>::new()
    );
    assert_eq!(within(vec!["a".to_owned()], &[]), vec!["a".to_owned()]);
}
