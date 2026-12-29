//! `tree-gates`: every whole-tree gate over this repository (CLOUD-3129 H12).
//!
//! The checks live in [`checks`], which the `it` suite also includes to run
//! each over a fixture inside the trophy's 10 ms. This program is the half
//! that reads the real tree: the `tree-gates` step in `batten.toml` runs it, so
//! a regression these gates catch still fails a lap.
//!
//! Exit 0 when every check is clean, 2 (the verdict) on any finding, each
//! printed as one line on stderr.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod checks;

use std::collections::BTreeSet;
use std::path::Path;

use checks::Closure;

/// The plumbing modules recorded on the corrected graph (CLOUD-2789).
const PLUMBING: &[&str] = &[
    "asked",
    "budget",
    "census",
    "config_model",
    "design",
    "emission",
    "error",
    "findings",
    "history",
    "init",
    "input",
    "item_index",
    "journal",
    "mutation_markers",
    "o200k",
    "output",
    "preset_catalog",
    "prune",
    "redirect",
    "rego_units",
    "render",
    "session",
    "spec",
    "store",
    "surface",
    "surface_table",
    "token_estimate",
    "waiver",
];

/// This crate's closure bounds. Re-record `deepest` or `root` only for a module
/// added on purpose; `middle` is empty on the corrected graph.
///
/// Every closure reaching an added module counts it once. Added on purpose
/// (CLOUD-2904): the leaves `token_estimate` and `input`, and under the root
/// `build_lease`, `codemod_recipe`, `directive_journal`, `file_types`,
/// `forge_catalog`, `frontmatter`, `hook_work`, `own_image`, `rule_loaders` and
/// `session_reads`, each one concern split out of a larger file. No other
/// module's depth moved for them, which is what `deepest` holds.
const BOUNDS: Closure<'static> = Closure {
    plumbing_ceiling: 10,
    core_floor: 24,
    plumbing: PLUMBING,
    deepest: 96,
    root: 140,
    middle: &[],
};

fn main() -> std::process::ExitCode {
    let krate = Path::new(env!("CARGO_MANIFEST_DIR"));
    let crates = krate.parent().expect("a member sits under `crates/`");
    let mut findings: Vec<(&str, String)> = Vec::new();
    let mut add = |gate: &'static str, found: Vec<String>| {
        findings.extend(found.into_iter().map(|line| (gate, line)));
    };

    let disk = &batten::fsio::disk::Disk;
    let graph = checks::module_graph(disk, &krate.join("src"));
    let elsewhere = |module: &str| {
        checks::workspace_members(krate).iter().any(|member| {
            let src = crates.join(member.replace('_', "-")).join("src");
            src.join(format!("{module}.rs")).is_file() || src.join(module).is_dir()
        })
    };
    add(
        "module-closure plumbing",
        checks::plumbing_departures(&graph, &BOUNDS, &elsewhere),
    );
    add(
        "module-closure deepest",
        checks::deepest_over(&graph, &BOUNDS),
    );
    add("module-closure root", checks::root_over(&graph, &BOUNDS));
    add("module-closure gap", checks::gap_findings(&graph, &BOUNDS));

    let tree = checks::resolved_tree(disk, krate);
    let shims = checks::workspace_shims(disk, krate, &checks::workspace_members(krate));
    add("use-graph tier", checks::tier_divergence(&tree, &shims, 2));
    add(
        "use-graph hidden",
        checks::hidden_edges_missing(&tree, &["trust_pin.rs", "output.rs"], "error"),
    );
    add("use-graph globs", checks::glob_findings(&tree));
    if tree != checks::resolved_tree(disk, krate) {
        add(
            "use-graph stable",
            vec!["two reads of identical bytes differ".to_owned()],
        );
    }
    add(
        "use-graph layering",
        checks::layering_breaks(&tree, checks::LAYERINGS),
    );

    let core = crates.join("batten-core/src");
    add(
        "gix confined",
        checks::gix_outside(&checks::workspace_sources(crates, "src"), &core),
    );
    add("gix modules", checks::git_modules_vacuous(&core));

    let mut err = batten::exec::stderr().lock();
    for line in checks::distribution_lines(&graph) {
        drop(writeln!(err, "{line}"));
    }
    let gates: BTreeSet<&str> = findings.iter().map(|(gate, _)| *gate).collect();
    for (gate, line) in &findings {
        drop(writeln!(err, "tree-gates {gate}: {line}"));
    }
    if findings.is_empty() {
        drop(writeln!(err, "tree-gates: clean"));
        std::process::ExitCode::SUCCESS
    } else {
        drop(writeln!(
            err,
            "tree-gates: {} findings in {gates:?}",
            findings.len()
        ));
        std::process::ExitCode::from(2)
    }
}
