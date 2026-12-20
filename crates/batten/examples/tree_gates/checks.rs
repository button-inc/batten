//! The whole-tree gates as functions over a root (CLOUD-3129 H12).
//!
//! ONE COPY, TWO CALLERS. `examples/tree_gates/main.rs` runs every check over
//! this repository's own tree and is the `tree-gates` step; the `it` suite
//! includes this file by `#[path]` and runs each check over a small fixture,
//! clean and planted, inside the trophy's 10 ms. Before the split each test read
//! the whole workspace (1–5 s a case), so the fast suite could not hold them and
//! a fixture could not show that a plant turns them red.
//!
//! Every check returns its findings, each a message naming the site; an empty
//! list is clean. A check that cannot read its input panics: could-not-look is
//! never an empty list.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use batten::facts::Look;
use batten::uses::{Origin, RootExports, UseEdge, resolve, root_exports, use_edges};

// ---------------------------------------------------------------------------
// Module closure (was `tests/it/module_closure.rs`, CLOUD-2789).
// ---------------------------------------------------------------------------

/// One crate's module graph: each module and the modules it reaches.
pub(crate) type ModuleGraph = BTreeMap<String, BTreeSet<String>>;

/// The bounds a crate's closure distribution is held to.
pub(crate) struct Closure<'a> {
    /// A module reaching at most this many is plumbing.
    pub(crate) plumbing_ceiling: usize,
    /// A module reaching at least this many is core.
    pub(crate) core_floor: usize,
    /// The plumbing modules recorded; one leaving the plumbing is the regression.
    pub(crate) plumbing: &'a [&'a str],
    /// The deepest closure of any module but the root.
    pub(crate) deepest: usize,
    /// The root's closure.
    pub(crate) root: usize,
    /// The modules recorded between plumbing and core.
    pub(crate) middle: &'a [&'a str],
}

/// The module graph of the source root `src`, as `module_graph::read` reads it.
#[must_use]
pub(crate) fn module_graph(src: &Path) -> ModuleGraph {
    batten::module_graph::read(&batten::fsio::files::Disk, src)
        .expect("the library parses")
        .edges
}

/// Transitive closure of one module, including itself.
#[must_use]
pub(crate) fn closure(graph: &ModuleGraph, start: &str) -> BTreeSet<String> {
    let mut seen = BTreeSet::new();
    let mut queue = vec![start.to_owned()];
    while let Some(module) = queue.pop() {
        if !seen.insert(module.clone()) {
            continue;
        }
        if let Some(reached) = graph.get(&module) {
            queue.extend(reached.iter().cloned());
        }
    }
    seen
}

/// Every module's closure size, smallest first.
#[must_use]
pub(crate) fn distribution(graph: &ModuleGraph) -> Vec<(usize, String)> {
    let mut sizes: Vec<(usize, String)> = graph
        .keys()
        .map(|module| (closure(graph, module).len(), module.clone()))
        .collect();
    sizes.sort();
    sizes
}

/// The shortest path from `start` back to `start`, breadth first, or `None`
/// when `start` is on no cycle.
#[must_use]
pub(crate) fn cycle_witness(graph: &ModuleGraph, start: &str) -> Option<Vec<String>> {
    let mut parent: BTreeMap<String, String> = BTreeMap::new();
    let mut queue = std::collections::VecDeque::new();
    for next in graph.get(start).into_iter().flatten() {
        if next == start {
            return Some(vec![start.to_owned(), start.to_owned()]);
        }
        if !parent.contains_key(next) {
            parent.insert(next.clone(), start.to_owned());
            queue.push_back(next.clone());
        }
    }
    while let Some(module) = queue.pop_front() {
        for next in graph.get(&module).into_iter().flatten() {
            if next == start {
                let mut back = vec![module.clone()];
                let mut at = module.clone();
                while let Some(up) = parent.get(&at) {
                    if up == start {
                        break;
                    }
                    back.push(up.clone());
                    at = up.clone();
                }
                back.reverse();
                let mut path = vec![start.to_owned()];
                path.extend(back);
                path.push(start.to_owned());
                return Some(path);
            }
            if !parent.contains_key(next) && next != start {
                parent.insert(next.clone(), module.clone());
                queue.push_back(next.clone());
            }
        }
    }
    None
}

/// A recorded plumbing module that is in no crate (`vanished`) or reaches past
/// the ceiling (`left`). `elsewhere` says whether another crate carries a
/// module this graph no longer has: one that moved down is not a departure.
#[must_use]
pub(crate) fn plumbing_departures(
    graph: &ModuleGraph,
    bounds: &Closure,
    elsewhere: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    let plumbing: BTreeSet<String> = distribution(graph)
        .into_iter()
        .filter(|(size, _)| *size <= bounds.plumbing_ceiling)
        .map(|(_, module)| module)
        .collect();
    let mut findings = Vec::new();
    for module in bounds.plumbing {
        if !graph.contains_key(*module) {
            if !elsewhere(module) {
                findings.push(format!(
                    "plumbing module `{module}` is in no workspace crate: a deleted \
                     module leaves PLUMBING by an edit, never silently"
                ));
            }
        } else if !plumbing.contains(*module) {
            findings.push(format!(
                "`{module}` was plumbing and is not any more: it grew an edge that \
                 pulled its closure past {}",
                bounds.plumbing_ceiling
            ));
        }
    }
    findings
}

/// The deepest non-root module, when it reaches past the recorded worst.
#[must_use]
pub(crate) fn deepest_over(graph: &ModuleGraph, bounds: &Closure) -> Vec<String> {
    let sizes = distribution(graph);
    sizes
        .iter()
        .rfind(|(_, module)| module.as_str() != batten::module_graph::LIB)
        .filter(|(size, _)| *size > bounds.deepest)
        .map(|(size, module)| {
            format!(
                "`{module}` now reaches {size} modules, past the recorded worst of {}: {:?}",
                bounds.deepest,
                closure(graph, module)
            )
        })
        .into_iter()
        .collect()
}

/// The root, when it reaches past its recorded worst.
#[must_use]
pub(crate) fn root_over(graph: &ModuleGraph, bounds: &Closure) -> Vec<String> {
    distribution(graph)
        .iter()
        .find(|(_, module)| module.as_str() == batten::module_graph::LIB)
        .filter(|(size, _)| *size > bounds.root)
        .map(|(size, _)| {
            format!(
                "the crate root now reaches {size} modules, past its recorded worst of {}",
                bounds.root
            )
        })
        .into_iter()
        .collect()
}

/// A recorded middle module that climbed back to the core, or an unrecorded one
/// arriving between plumbing and core.
#[must_use]
pub(crate) fn gap_findings(graph: &ModuleGraph, bounds: &Closure) -> Vec<String> {
    let sizes = distribution(graph);
    let middle: BTreeSet<&str> = bounds.middle.iter().copied().collect();
    let mut findings = Vec::new();
    for (size, module) in &sizes {
        if *size >= bounds.core_floor && middle.contains(module.as_str()) {
            let witness = cycle_witness(graph, module).map_or_default(|path| path.join(" -> "));
            findings.push(format!(
                "`{module}` was below the core and reaches it again ({size}); cycle: {witness}"
            ));
        }
        if *size > bounds.plumbing_ceiling
            && *size < bounds.core_floor
            && !middle.contains(module.as_str())
        {
            findings.push(format!(
                "`{module}` ({size}) now sits between plumbing and core and MIDDLE does not record it"
            ));
        }
    }
    findings
}

/// The distribution as report lines: not a gate, the split plan's numbers.
#[must_use]
pub(crate) fn distribution_lines(graph: &ModuleGraph) -> Vec<String> {
    let sizes = distribution(graph);
    let mut by_size: BTreeMap<usize, Vec<&str>> = BTreeMap::new();
    for (size, module) in &sizes {
        by_size.entry(*size).or_default().push(module.as_str());
    }
    let mut lines = vec![format!("total modules: {}", sizes.len())];
    for (size, modules) in &by_size {
        lines.push(format!(
            "  closure {size:3}: {:3} modules  {modules:?}",
            modules.len()
        ));
    }
    lines
}

// ---------------------------------------------------------------------------
// The resolved use graph (was `tests/it/use_graph.rs`, CLOUD-762).
// ---------------------------------------------------------------------------

/// The crate root's export table, read from `src/lib.rs` under `krate`.
#[must_use]
pub(crate) fn root_table(krate: &Path) -> RootExports {
    let source = batten::fsio::stream::source_text(krate.join("src/lib.rs"))
        .expect("the crate root is readable");
    match root_exports(&source) {
        Look::Is(table) => table,
        other => panic!("the crate root must parse, got {}", other.as_str()),
    }
}

/// Every root name the crate root re-exports from one of `members`.
#[must_use]
pub(crate) fn workspace_shims(krate: &Path, members: &BTreeSet<String>) -> BTreeSet<String> {
    let source = batten::fsio::stream::source_text(krate.join("src/lib.rs"))
        .expect("the crate root is readable");
    let Look::Is(edges) = use_edges(&source) else {
        panic!("the crate root must parse");
    };
    edges
        .into_iter()
        .filter(|edge| edge.origin == Origin::External && members.contains(&edge.to))
        .map(|edge| edge.item)
        .collect()
}

/// The workspace members beside `krate`, as crate names.
#[must_use]
pub(crate) fn workspace_members(krate: &Path) -> BTreeSet<String> {
    fs::read_dir(krate.parent().expect("a member sits under `crates/`"))
        .expect("the workspace's crates directory")
        .flatten()
        .filter(|entry| entry.path().join("Cargo.toml").is_file())
        .filter_map(|entry| {
            entry
                .file_name()
                .to_str()
                .map(|name| name.replace('-', "_"))
        })
        .collect()
}

/// Every top-level file's resolved edges under `krate/src`, keyed by file name.
#[must_use]
pub(crate) fn resolved_tree(krate: &Path) -> BTreeMap<String, Vec<UseEdge>> {
    let root = root_table(krate);
    let mut out = BTreeMap::new();
    for entry in fs::read_dir(krate.join("src")).expect("the source directory is readable") {
        let path = entry.expect("a readable entry").path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("rs") {
            continue;
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .expect("utf-8")
            .to_owned();
        let source = batten::fsio::stream::source_text(&path).expect("a readable source file");
        let Look::Is(mut edges) = use_edges(&source) else {
            panic!("{name} must parse");
        };
        resolve(&mut edges, &root);
        out.insert(name, edges);
    }
    out
}

/// The syntactic tier's divergence from the resolved one: `hidden` internal
/// edges must number `hidden_expected`, the phantom class must be non-empty and
/// hold only `Result` and `shims`, and every root name must resolve.
#[must_use]
pub(crate) fn tier_divergence(
    tree: &BTreeMap<String, Vec<UseEdge>>,
    shims: &BTreeSet<String>,
    hidden_expected: usize,
) -> Vec<String> {
    let (mut hidden, mut phantom, mut unresolved) = (Vec::new(), Vec::new(), Vec::new());
    for (file, edges) in tree {
        for edge in edges.iter().filter(|edge| !edge.qualified) {
            match edge.origin {
                Origin::Internal if edge.via_root => {
                    hidden.push(format!("{file}:{} -> {}", edge.line, edge.to));
                }
                Origin::External if edge.via_root => {
                    phantom.push((format!("{file}:{}", edge.line), edge.item.clone()));
                }
                Origin::RootItem => unresolved.push(format!("{file}:{}", edge.line)),
                _ => {}
            }
        }
    }
    let mut findings = Vec::new();
    if hidden.len() != hidden_expected {
        findings.push(format!(
            "{} hidden internal edges, expected {hidden_expected}: {hidden:?}",
            hidden.len()
        ));
    }
    if phantom.is_empty() {
        findings.push("the phantom class is empty: the root table stopped resolving it".to_owned());
    }
    for (site, name) in &phantom {
        if name != "Result" && !shims.contains(name) {
            findings.push(format!("{site} {name}: a phantom edge on a new root name"));
        }
    }
    for site in unresolved {
        findings.push(format!("{site}: a crate-root name did not resolve"));
    }
    findings
}

/// Each of `files` reaching `target` through the root's re-export.
#[must_use]
pub(crate) fn hidden_edges_missing(
    tree: &BTreeMap<String, Vec<UseEdge>>,
    files: &[&str],
    target: &str,
) -> Vec<String> {
    files
        .iter()
        .filter(|file| {
            !tree.get(**file).is_some_and(|edges| {
                edges.iter().any(|edge| {
                    edge.origin == Origin::Internal && edge.via_root && edge.to == target
                })
            })
        })
        .map(|file| format!("{file} does not reach `{target}` through the root's re-export"))
        .collect()
}

/// No glob reaching a top-level module, and at least one glob in the tree.
#[must_use]
pub(crate) fn glob_findings(tree: &BTreeMap<String, Vec<UseEdge>>) -> Vec<String> {
    let mut findings = Vec::new();
    let locals = tree
        .values()
        .flatten()
        .filter(|edge| edge.origin == Origin::Local && edge.item == "*")
        .count();
    if locals == 0 {
        findings.push("the tree holds no glob: a run finding none measures nothing".to_owned());
    }
    for (file, edges) in tree {
        for edge in edges {
            if edge.origin == Origin::Internal && edge.item == "*" {
                findings.push(format!(
                    "{file}:{} a glob resolved to a top-level module edge",
                    edge.line
                ));
            }
        }
    }
    findings
}

/// Every edge a `forbidden` layering refuses: `(from, [to…])`.
#[must_use]
pub(crate) fn layering_breaks(
    tree: &BTreeMap<String, Vec<UseEdge>>,
    forbidden: &[(&str, &[&str])],
) -> Vec<String> {
    let mut broken = Vec::new();
    for (file, edges) in tree {
        let from = file.trim_end_matches(".rs");
        let Some((_, banned)) = forbidden.iter().find(|(module, _)| *module == from) else {
            continue;
        };
        for edge in edges {
            if edge.origin == Origin::Internal && banned.contains(&edge.to.as_str()) {
                broken.push(format!("{file}:{} {from} -> {}", edge.line, edge.to));
            }
        }
    }
    broken
}

/// The layer table CLOUD-359 gates (`policy/module-layering.rego`), enumerated
/// so a violation names itself.
pub(crate) const LAYERINGS: &[(&str, &[&str])] = &[
    ("rules", &["hook"]),
    ("surface", &["cli", "lib"]),
    ("cli", &["lib", "journal"]),
    ("config", &["resolve", "trust", "lint", "epoch"]),
    ("resolve", &["trust", "lint", "epoch"]),
    ("trust", &["lint", "epoch"]),
    ("lint", &["epoch"]),
    ("store", &["findings", "journal"]),
];

// ---------------------------------------------------------------------------
// gix confinement (was `batten-core`'s `git::tests`, CLOUD-718/1274).
// ---------------------------------------------------------------------------

/// The modules that may reach the git backend: a closed list.
pub(crate) const GIT_MODULES: [&str; 3] = ["git.rs", "gitwrite.rs", "lease.rs"];

/// Every `.rs` file under `dir` of each workspace member under `crates`.
#[must_use]
pub(crate) fn workspace_sources(crates: &Path, dir: &str) -> Vec<(PathBuf, String)> {
    let mut pending: Vec<PathBuf> = fs::read_dir(crates)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|member| member.join("Cargo.toml").is_file())
        .map(|member| member.join(dir))
        .filter(|root| root.is_dir())
        .collect();
    let mut sources = Vec::new();
    while let Some(at) = pending.pop() {
        for entry in fs::read_dir(&at).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                sources.push((
                    path.clone(),
                    batten::fsio::stream::source_text(&path).unwrap(),
                ));
            }
        }
    }
    sources.sort();
    sources
}

/// ANTI-VACUITY, both directions: a listed git module `home` does not carry
/// exempts nothing while reading as coverage, and one that never reaches gix is
/// an exemption nobody needs.
#[must_use]
pub(crate) fn git_modules_vacuous(home: &Path) -> Vec<String> {
    GIT_MODULES
        .iter()
        .filter_map(|name| match batten::fsio::stream::source_text(home.join(name)) {
            Err(_) => Some(format!("{name} is declared a git module and does not exist")),
            Ok(source) if !source.contains("gix::") => Some(format!(
                "{name} is declared a git module and reaches gix nowhere, so its entry exempts nothing"
            )),
            Ok(_) => None,
        })
        .collect()
}

/// Every source outside `home`'s own git modules that names `gix::`. A module is
/// a git module by its PATH in `home`, never by its file name, so a `git.rs` in
/// another crate is a fourth module like any other.
#[must_use]
pub(crate) fn gix_outside(sources: &[(PathBuf, String)], home: &Path) -> Vec<String> {
    sources
        .iter()
        .filter(|(path, _)| !GIT_MODULES.iter().any(|name| *path == home.join(name)))
        .filter(|(_, source)| source.contains("gix::"))
        .map(|(path, _)| {
            format!(
                "{}: reaches gix directly; the git backend belongs to {GIT_MODULES:?}",
                path.display()
            )
        })
        .collect()
}
