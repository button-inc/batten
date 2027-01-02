//! `batten test select` over this repository's own tree (CLOUD-2904): the
//! filter the fleet's pre-push Check runs, derived rather than hand-kept.
//! Each case names one class the hand-written filter missed.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use batten::replay::select::{Selection, select};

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
