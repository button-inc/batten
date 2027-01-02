//! CLOUD-762's measurement, pinned against this tree.
//!
//! §2 makes the syntactic-versus-resolved error count deliverable one and says
//! the count chooses the tier, so the count lives here as an assertion rather
//! than in a comment: a number in prose goes stale silently, and this one is the
//! whole argument for the fact being `Read x Check`.
//!
//! The workspace lints forbid `unwrap`/`expect` on reachable paths, and every
//! integration suite here lifts that the same way: a test's panic IS its failure
//! report, so a `Result` it cannot proceed without is not a reachable error path.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::{BTreeMap, BTreeSet};

use batten::facts::Look;
use batten::uses::{Origin, UseEdge, root_exports, use_edges};

use crate::common;
use crate::common::held::Root as _;

use crate::tree_checks as checks;

/// A fixture crate shaped like the measured tree: `output` and `trust_pin`
/// reach `error` only through the root's re-export (the hidden class),
/// `output` names the root's foreign `Result` (the phantom class) and the
/// workspace shim `git`, and a `#[cfg(test)]` glob sits in `output`. The same
/// checks over this repository's tree are the `tree-gates` step (CLOUD-3129 H12).
fn krate(name: &str) -> common::Held {
    let dir = common::held::scratch(&format!("use-graph-{name}"));
    for (path, body) in [
        (
            "src/lib.rs",
            "mod error;\nmod hook;\nmod output;\nmod rules;\nmod trust_pin;\n\
             pub use error::UsageError;\npub use anyhow::Result;\npub use batten_core::git;\n",
        ),
        ("src/error.rs", "pub struct UsageError;\n"),
        ("src/hook.rs", "pub fn f() {}\n"),
        (
            "src/output.rs",
            "use crate::UsageError;\nuse crate::Result;\nuse crate::git;\n\
             #[cfg(test)]\nmod tests {\n    use super::*;\n}\n",
        ),
        ("src/rules.rs", "pub fn f() {}\n"),
        ("src/trust_pin.rs", "use crate::UsageError;\n"),
    ] {
        common::held::put(&dir, path, body);
    }
    dir
}

/// The fixture crate's resolved edges, read through its own filesystem.
fn resolved(dir: &common::Held) -> BTreeMap<String, Vec<UseEdge>> {
    let (run, krate) = dir.read();
    crate::tree_checks::resolved_tree(run.files(), krate)
}

/// The fixture's one workspace member below it.
fn members() -> BTreeSet<String> {
    BTreeSet::from(["batten_core".to_owned()])
}

/// THE MEASUREMENT (CLOUD-762), over the fixture: two hidden internal edges, a
/// non-empty phantom class holding only `Result` and the workspace shims, and
/// every root name resolved.
///
/// Fails by: dropping the root table from `resolve`, which returns every one of
/// these edges to `RootItem`; or a second foreign root name passing.
#[test]
fn the_syntactic_tier_diverges_in_two_classes() {
    let dir = krate("tier");
    let (run, krate) = dir.read();
    let shims = checks::workspace_shims(run.files(), krate, &members());
    assert_eq!(shims, BTreeSet::from(["git".to_owned()]));
    assert_eq!(
        checks::tier_divergence(&resolved(&dir), &shims, 2),
        Vec::<String>::new()
    );

    // A second foreign root name is a new divergence class.
    common::held::put(
        &dir,
        "src/lib.rs",
        "mod error;\nmod hook;\nmod output;\nmod rules;\nmod trust_pin;\n\
         pub use error::UsageError;\npub use anyhow::Result;\npub use batten_core::git;\n\
         pub use serde_json::Value;\n",
    );
    common::held::put(&dir, "src/rules.rs", "use crate::Value;\n");
    let found = checks::tier_divergence(&resolved(&dir), &shims, 2);
    assert!(
        found.iter().any(|line| line.contains("rules.rs:1 Value")),
        "{found:?}"
    );
}

/// Both hidden edges land on `error`, the module the text never names.
///
/// Fails by: an edge through the root's re-export resolved to anything but the
/// module the re-export names.
#[test]
fn the_hidden_edges_resolve_to_the_module_the_text_never_names() {
    let dir = krate("hidden");
    let files = ["trust_pin.rs", "output.rs"];
    assert_eq!(
        checks::hidden_edges_missing(&resolved(&dir), &files, "error"),
        Vec::<String>::new()
    );
    common::held::put(&dir, "src/trust_pin.rs", "pub fn f() {}\n");
    let found = checks::hidden_edges_missing(&resolved(&dir), &files, "error");
    assert!(
        found.iter().any(|line| line.starts_with("trust_pin.rs")),
        "{found:?}"
    );
}

/// Aliases and globs contribute ZERO divergence: a `use super::*` is `Local`.
///
/// Fails by: a glob resolved to a top-level module edge, or a tree with no glob
/// read as clean rather than as measuring nothing.
#[test]
fn aliases_and_globs_move_no_top_level_edge() {
    let dir = krate("globs");
    assert_eq!(checks::glob_findings(&resolved(&dir)), Vec::<String>::new());
    common::held::put(
        &dir,
        "src/output.rs",
        "use crate::UsageError;\nuse crate::Result;\n",
    );
    let found = checks::glob_findings(&resolved(&dir));
    assert!(
        found.iter().any(|line| line.contains("measures nothing")),
        "{found:?}"
    );
}

/// COULD-NOT-LOOK IS NOT AN EMPTY EDGE SET, asserted against each other.
///
/// Fails by: returning `Look::Is(vec![])` from the parse-failure arm, which is
/// CLOUD-251's vacuous pass — a layering gate over a corpus that failed to parse
/// reports clean.
#[test]
fn an_unparseable_file_could_not_look_rather_than_having_no_edges() {
    let refused = use_edges("mod m { fn f( {{{");
    assert!(refused.could_not_look(), "got {}", refused.as_str());

    let parsed_and_empty = use_edges("pub struct S;");
    assert_eq!(parsed_and_empty, Look::Is(Vec::new()));
    assert!(!parsed_and_empty.could_not_look());
    assert_ne!(refused.as_str(), parsed_and_empty.as_str());

    // The root table carries the same contract, and it is the one a consumer
    // reaches for first — an unparseable root that answered with an empty table
    // would silently un-resolve every edge in the crate.
    assert!(root_exports("fn f( {{{").could_not_look());
}

/// A qualified path in code is an edge, exactly as a `use` is. Before the
/// `qualified` field the fact read `use` items alone, so `config.rs` reached
/// about thirty modules by `crate::m::f()` while its edges named seven, and every
/// closure over the fact judged a graph missing most of its edges.
#[test]
fn a_qualified_path_in_code_is_an_edge() {
    let source = "fn f() -> crate::model::Config {\n\
                  crate::check::validate();\n\
                  crate::check::validate();\n\
                  let _ = \"crate::string::not_an_edge\";\n\
                  // crate::comment::not_an_edge\n\
                  crate::model::Config::default()\n}\n";
    let Look::Is(edges) = use_edges(source) else {
        panic!("the fixture parses");
    };
    let mut reached: Vec<(&str, &str)> = edges
        .iter()
        .filter(|edge| edge.qualified && edge.origin == Origin::Internal)
        .map(|edge| (edge.to.as_str(), edge.item.as_str()))
        .collect();
    reached.sort_unstable();
    // `validate` written twice is one dependency; the string and the comment are
    // no edge at all.
    assert_eq!(
        reached,
        [
            ("check", "validate"),
            ("model", "Config"),
            ("model", "default")
        ]
    );
    // A `use` edge is never marked qualified.
    let Look::Is(used) = use_edges("use crate::model::Config;") else {
        panic!("the fixture parses");
    };
    assert!(used.iter().all(|edge| !edge.qualified));
}

/// A grouped `use crate::{a::B}` steps into `a` and names `B`, exactly as the
/// ungrouped spelling does. Fails by: the group's first segment read past the
/// path's end, so the edge names the module where it should name the item.
#[test]
fn a_grouped_crate_import_names_its_leaf() {
    let Look::Is(edges) = use_edges("use crate::{a::B};") else {
        panic!("the fixture parses");
    };
    let shape: Vec<(&str, &str, Origin)> = edges
        .iter()
        .map(|edge| (edge.to.as_str(), edge.item.as_str(), edge.origin))
        .collect();
    assert_eq!(shape, [("a", "B", Origin::Internal)]);
}

/// Module identity is stable across two runs over identical bytes, so a
/// consumer's set lookup is deterministic (§7c).
#[test]
fn the_edge_set_is_stable_across_runs() {
    let dir = krate("stable");
    assert_eq!(resolved(&dir), resolved(&dir));
}

/// The layer table CLOUD-359 gates (`policy/module-layering.rego`), as the same
/// predicate in Rust so a violation names itself.
///
/// Fails by: a forbidden edge (`rules -> hook`) passing.
#[test]
fn the_documented_layerings_hold_over_this_tree() {
    let dir = krate("layering");
    assert_eq!(
        checks::layering_breaks(&resolved(&dir), checks::LAYERINGS),
        Vec::<String>::new()
    );
    common::held::put(&dir, "src/rules.rs", "use crate::hook::f;\n");
    let found = checks::layering_breaks(&resolved(&dir), checks::LAYERINGS);
    assert_eq!(found, ["rules.rs:1 rules -> hook"]);
}

/// Fails by: a two-segment `crate::Item` path outside a `use` left uncounted,
/// which drops every root item an expression names directly.
#[test]
fn a_two_segment_crate_path_is_a_root_item_edge() {
    let Look::Is(edges) = use_edges("fn f() { crate::helper(); }\n") else {
        panic!("the fixture parses");
    };
    assert!(
        edges.iter().any(|edge| edge.item == "helper"
            && matches!(edge.origin, Origin::RootItem)
            && edge.to.is_empty()),
        "{edges:?}"
    );
}

/// A grouped `use crate::{…}` is one edge per leaf, each onto the module its
/// own path names and carrying its own item.
///
/// Fails by: a leaf under a group read as naming its module rather than its
/// item, the step index miscounted inside the group.
#[test]
fn a_grouped_crate_use_names_each_leafs_module_and_item() {
    let Look::Is(edges) = use_edges("use crate::{model::Config, check::validate};") else {
        panic!("the fixture parses");
    };
    let reached: Vec<(&str, &str, Origin)> = edges
        .iter()
        .map(|edge| (edge.to.as_str(), edge.item.as_str(), edge.origin))
        .collect();
    assert_eq!(
        reached,
        [
            ("model", "Config", Origin::Internal),
            ("check", "validate", Origin::Internal)
        ]
    );
}
