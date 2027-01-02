//! The module-closure gates (CLOUD-2789), each over a fixture crate.
//!
//! The checks are `examples/tree_gates/checks.rs`'s, included here; the same
//! checks over this repository's own tree are the `tree-gates` step
//! (CLOUD-3129 H12), so a real regression still fails a lap while every case
//! here reads six files and stays inside the trophy's 10 ms.
//!
//! The fixture: `p` reaches nothing (plumbing, closure 1); `a -> b -> c -> a` is
//! a cycle (3 each); `d -> a` (4); the root calls `d` (5).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use crate::common::held::Root as _;
use crate::tree_checks as checks;

use checks::Closure;

const BOUNDS: Closure<'static> = Closure {
    plumbing_ceiling: 1,
    core_floor: 3,
    plumbing: &["p"],
    deepest: 4,
    root: 5,
    middle: &[],
};

/// The fixture crate, with `extra` modules declared at the root and written.
fn krate(name: &str, extra: &[(&str, &str)]) -> common::Held {
    let dir = common::held::scratch(&format!("module-closure-{name}"));
    let mut lib = String::from("mod a;\nmod b;\nmod c;\nmod d;\nmod p;\n");
    for (module, _) in extra {
        lib.push_str("mod ");
        lib.push_str(module);
        lib.push_str(";\n");
    }
    lib.push_str("pub fn f() { crate::d::f(); }\n");
    common::held::put(&dir, "src/lib.rs", &lib);
    for (module, body) in [
        ("a", "pub fn f() { crate::b::f(); }\n"),
        ("b", "pub fn f() { crate::c::f(); }\n"),
        ("c", "pub fn f() { crate::a::f(); }\n"),
        ("d", "pub fn f() { crate::a::f(); }\n"),
        ("p", "pub fn f() {}\n"),
    ] {
        common::held::put(&dir, &format!("src/{module}.rs"), body);
    }
    for (module, body) in extra {
        common::held::put(&dir, &format!("src/{module}.rs"), body);
    }
    dir
}

fn graph(dir: &common::Held) -> checks::ModuleGraph {
    let (run, dir) = dir.read();
    checks::module_graph(run.files(), &dir.join("src"))
}

fn nowhere(_: &str) -> bool {
    false
}

/// Fails by: a recorded plumbing module growing an edge past the ceiling and
/// passing — the half a population count cannot see.
#[test]
fn no_module_leaves_the_plumbing() {
    let clean = krate("plumbing-clean", &[]);
    assert_eq!(
        checks::plumbing_departures(&graph(&clean), &BOUNDS, &nowhere),
        Vec::<String>::new()
    );

    let planted = krate("plumbing-planted", &[]);
    common::held::put(&planted, "src/p.rs", "pub fn f() { crate::a::f(); }\n");
    let found = checks::plumbing_departures(&graph(&planted), &BOUNDS, &nowhere);
    assert!(
        found.iter().any(|line| line.contains("`p` was plumbing")),
        "{found:?}"
    );
}

/// Fails by: a recorded plumbing module deleted from every crate passing, or
/// one that moved to a lower crate refused.
#[test]
fn a_vanished_plumbing_module_is_refused_and_a_moved_one_is_not() {
    let dir = krate("plumbing-moved", &[]);
    common::held::put(
        &dir,
        "src/lib.rs",
        "mod a;\nmod b;\nmod c;\nmod d;\npub fn f() { crate::d::f(); }\n",
    );
    common::held::remove_file(dir.join("src/p.rs")).unwrap();
    let found = checks::plumbing_departures(&graph(&dir), &BOUNDS, &nowhere);
    assert!(
        found
            .iter()
            .any(|line| line.contains("in no workspace crate")),
        "{found:?}"
    );
    let moved = checks::plumbing_departures(&graph(&dir), &BOUNDS, &|module| module == "p");
    assert_eq!(moved, Vec::<String>::new());
}

/// Fails by: a module reaching past the recorded deepest closure passing.
#[test]
fn no_module_reaches_deeper_than_the_recorded_worst() {
    assert_eq!(
        checks::deepest_over(&graph(&krate("deepest-clean", &[])), &BOUNDS),
        Vec::<String>::new()
    );
    let planted = krate(
        "deepest-planted",
        &[("e", "pub fn f() { crate::d::f(); }\n")],
    );
    let found = checks::deepest_over(&graph(&planted), &BOUNDS);
    assert!(
        found.iter().any(|line| line.contains("`e` now reaches 5")),
        "{found:?}"
    );
}

/// Fails by: the crate root left out of every ratchet, so a root that grew its
/// reach passed unseen — the deepest module's bound excludes `lib` by design.
#[test]
fn the_crate_root_reaches_no_further_than_its_recorded_worst() {
    assert_eq!(
        checks::root_over(&graph(&krate("root-clean", &[])), &BOUNDS),
        Vec::<String>::new()
    );
    let planted = krate("root-planted", &[("q", "pub fn f() {}\n")]);
    common::held::put(
        &planted,
        "src/lib.rs",
        "mod a;\nmod b;\nmod c;\nmod d;\nmod p;\nmod q;\npub fn f() { crate::d::f(); crate::q::f(); }\n",
    );
    let found = checks::root_over(&graph(&planted), &BOUNDS);
    assert!(
        found.iter().any(|line| line.contains("root now reaches 6")),
        "{found:?}"
    );
}

/// Fails by: a module arriving between plumbing and core unrecorded, or a
/// recorded middle module climbing back into the core, passing.
#[test]
fn the_gap_holds_only_the_recorded_middle() {
    assert_eq!(
        checks::gap_findings(&graph(&krate("gap-clean", &[])), &BOUNDS),
        Vec::<String>::new()
    );

    let arrived = krate("gap-arrived", &[("g", "pub fn f() { crate::p::f(); }\n")]);
    let found = checks::gap_findings(&graph(&arrived), &BOUNDS);
    assert!(
        found
            .iter()
            .any(|line| line.contains("`g` (2) now sits between")),
        "{found:?}"
    );
    let recorded = Closure {
        middle: &["g"],
        ..BOUNDS
    };
    assert_eq!(
        checks::gap_findings(&graph(&arrived), &recorded),
        Vec::<String>::new()
    );

    let climbed = Closure {
        middle: &["d"],
        ..BOUNDS
    };
    let found = checks::gap_findings(&graph(&krate("gap-climbed", &[])), &climbed);
    assert!(
        found
            .iter()
            .any(|line| line.contains("`d` was below the core")),
        "{found:?}"
    );
}

/// Not a gate: the distribution's report lines count every module once.
#[test]
fn print_the_distribution() {
    let lines = checks::distribution_lines(&graph(&krate("distribution", &[])));
    assert_eq!(lines[0], "total modules: 6", "{lines:?}");
    assert!(
        lines
            .iter()
            .any(|line| line.contains("closure   3:   3 modules")),
        "{lines:?}"
    );
}
