//! The ACTIVATED dependency graph, read from a `cargo metadata` document
//! (CLOUD-1717).
//!
//! # One walk, two gates, and that is the whole reason this module exists
//!
//! `evaluator-closure` asks whether an IO-bearing crate is reachable from one
//! package's node; `macos-link` asks whether anything in the built graph needs a
//! real platform SDK to link. The questions differ only in their ROOTS and in
//! what they look for once there — the reachability underneath is the same, down
//! to the weak-dependency rule.
//!
//! Both programs carried their own copy, and both said so in prose: *"the
//! activation reading is deliberately IDENTICAL … if one is corrected, correct
//! both."* That is a rule with no mechanism, which is half a change. This module
//! is the mechanism: there is one walk to correct, so the two cannot disagree.
//!
//! # Why the activation filter rather than the whole resolve
//!
//! `cargo metadata` lists every package the resolver CONSIDERED, including
//! optional dependencies nothing turned on. Scanning that asks "could some
//! configuration of this tree reach X" where both callers mean "does this one".
//!
//! Reverting to the whole resolve is the defect this exists to prevent, and it
//! was measured: an embedded-logging crate, an unactivated optional dependency
//! reaching no platform framework and never compiled, made the link gate refuse
//! a link that then completed on the same tree.
//!
//! # No crate name reaches this module
//!
//! Non-negotiable rule 1: the core stays repo-agnostic. Which package is the
//! evaluator, which crates bear IO, which need an SDK and which are vendored are
//! all CONSUMER facts, and they live in that consumer's `[[pattern]]` rows. What
//! is here is the graph reading, which is true of any Cargo workspace.

// THE THREE ROWS THAT USED TO BE STATED TWICE, now stated once over the code
// they actually mutate (CLOUD-1369's route, CLOUD-1717's use of it). Each names
// a unit case below, because a fabricated graph is what exercises the walk and
// no real resolve can be made to have these topologies on demand.
//
// Reverting the activation filter to the whole resolve is the defect the first
// row guards: an optional dependency nobody enabled reads as linked, and the
// gate refuses a link that succeeds.

use std::collections::{BTreeMap, BTreeSet};

use batten_facts::json::Value;

/// A resolved `cargo metadata` document, walked along ACTIVATED edges only.
#[derive(Debug, Default)]
pub struct Graph {
    packages: BTreeMap<String, Value>,
    nodes: BTreeMap<String, Value>,
    members: BTreeSet<String>,
    built: Built,
}

/// Which of a workspace member's targets a walk asks about.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Built {
    /// Every target, the test binaries with their dev-dependencies included.
    #[default]
    Everything,
    /// What a release links: no dev-dependency at all.
    Shipped,
}

/// The dependency names this package's enabled features actually turn on.
///
/// THREE SPELLINGS REACH A DEPENDENCY and all three must be read, or an
/// activated dep looks dormant: the implicit feature (a bare `foo`), the
/// namespaced form (`dep:foo`), and enabling one of the dep's own features
/// (`foo/bar`).
///
/// THE WEAK FORM (`foo?/bar`) IS DELIBERATELY NOT ONE — it applies only if
/// something else already activated the dep, and reading it as an activation
/// drifts back toward the whole-resolve scan this replaces.
#[must_use]
pub fn activated_keys(package: &Value, enabled: &BTreeSet<String>) -> BTreeSet<String> {
    let mut keys = enabled.clone();
    let declared = package.get("features").and_then(Value::as_object);
    for feature in enabled {
        let Some(tokens) = declared
            .and_then(|features| features.get(feature))
            .and_then(Value::as_array)
        else {
            continue;
        };
        for token in tokens.iter().filter_map(Value::as_str) {
            if let Some(name) = token.strip_prefix("dep:") {
                keys.insert(name.to_owned());
            } else if let Some((head, _)) = token.split_once('/')
                && !head.ends_with('?')
            {
                keys.insert(head.to_owned());
            }
        }
    }
    keys
}

impl Graph {
    /// Index a `cargo metadata` document by package id.
    ///
    /// A document with no `packages` array is not a resolve, and yields an empty
    /// graph rather than an error: the caller's own could-not-look arm decides
    /// what an unreadable document means, and a graph that answered "nothing is
    /// reachable" while claiming to have looked would be the vacuous pass.
    #[must_use]
    pub fn from_metadata(meta: &Value) -> Graph {
        let packages = meta
            .get("packages")
            .and_then(Value::as_array)
            .map_or_default(|found| {
                found
                    .iter()
                    .filter_map(|package| {
                        let id = package.get("id")?.as_str()?;
                        Some((id.to_owned(), package.clone()))
                    })
                    .collect()
            });
        let nodes = meta
            .get("resolve")
            .and_then(|resolve| resolve.get("nodes"))
            .and_then(Value::as_array)
            .map_or_default(|found| {
                found
                    .iter()
                    .filter_map(|node| {
                        let id = node.get("id")?.as_str()?;
                        Some((id.to_owned(), node.clone()))
                    })
                    .collect()
            });
        let members = meta
            .get("workspace_members")
            .and_then(Value::as_array)
            .map_or_default(|found| {
                found
                    .iter()
                    .filter_map(Value::as_str)
                    .map(ToOwned::to_owned)
                    .collect()
            });
        Graph {
            packages,
            nodes,
            members,
            built: Built::Everything,
        }
    }

    /// This graph as a release links it: a member's dev-dependencies are not
    /// followed, because its test binaries never ship.
    #[must_use]
    pub fn shipped(self) -> Graph {
        Graph {
            built: Built::Shipped,
            ..self
        }
    }

    /// How many packages the resolve holds nodes for.
    #[must_use]
    pub fn scanned(&self) -> usize {
        self.nodes.len()
    }

    /// The package name behind an id.
    #[must_use]
    pub fn name_of(&self, id: &str) -> Option<&str> {
        self.packages.get(id)?.get("name")?.as_str()
    }

    /// The features the resolve ACTIVATED on one node, as `cargo metadata`
    /// reports them after unification: what the final build compiles with.
    #[must_use]
    pub fn features_of(&self, id: &str) -> Vec<&str> {
        self.nodes
            .get(id)
            .and_then(|node| node.get("features"))
            .and_then(Value::as_array)
            .map_or_default(|found| found.iter().filter_map(Value::as_str).collect())
    }

    /// The native library a package declares it links against, if any.
    #[must_use]
    pub fn links_of(&self, id: &str) -> Option<&str> {
        self.packages.get(id)?.get("links")?.as_str()
    }

    /// The activated dependency ids of one node.
    #[must_use]
    pub fn edges(&self, node_id: &str) -> Vec<String> {
        let (Some(node), Some(package)) = (self.nodes.get(node_id), self.packages.get(node_id))
        else {
            return Vec::new();
        };
        let features: BTreeSet<String> = node
            .get("features")
            .and_then(Value::as_array)
            .map_or_default(|found| {
                found
                    .iter()
                    .filter_map(Value::as_str)
                    .map(ToOwned::to_owned)
                    .collect()
            });
        let enabled = activated_keys(package, &features);
        // Whether this package's dev-dependencies are part of what is built.
        let tests_built = match self.built {
            Built::Everything => self.members.contains(node_id),
            Built::Shipped => false,
        };

        let mut reached = Vec::new();
        let Some(deps) = node.get("deps").and_then(Value::as_array) else {
            return reached;
        };
        for dep in deps {
            let Some(pkg) = dep.get("pkg").and_then(Value::as_str) else {
                continue;
            };
            let Some(target_name) = self.name_of(pkg) else {
                continue;
            };
            // A DEV-DEPENDENCY OF A *DEPENDENCY* IS NEVER BUILT. One of a
            // workspace member is: the test binaries link too.
            if dev_only(dep) && !tests_built {
                continue;
            }
            let matching: Vec<&Value> = package
                .get("dependencies")
                .and_then(Value::as_array)
                .map_or_default(|declared| {
                    declared
                        .iter()
                        .filter(|entry| {
                            entry.get("name").and_then(Value::as_str) == Some(target_name)
                        })
                        // A DEPENDENCY'S OWN DEV ENTRY EXPLAINS NO EDGE: it is
                        // never built, so its `optional = false` must not stand
                        // in for an optional normal twin nothing activated —
                        // measured, `faster-hex` 2 declares `defmt` both ways
                        // and read as linking it (CLOUD-2980).
                        .filter(|entry| {
                            tests_built || entry.get("kind").and_then(Value::as_str) != Some("dev")
                        })
                        .collect()
                });
            if matching.is_empty() {
                // AN EDGE THE MANIFEST DOES NOT EXPLAIN: keep it rather than
                // drop it. Unexplained means unmeasured, and unmeasured fails
                // closed.
                reached.push(pkg.to_owned());
                continue;
            }
            for entry in matching {
                if entry.get("optional").and_then(Value::as_bool) != Some(true) {
                    reached.push(pkg.to_owned());
                    break;
                }
                let key = entry
                    .get("rename")
                    .and_then(Value::as_str)
                    .or_else(|| entry.get("name").and_then(Value::as_str));
                if key.is_some_and(|key| enabled.contains(key)) {
                    reached.push(pkg.to_owned());
                    break;
                }
            }
        }
        reached
    }

    /// Every package id reachable from `roots` along activated edges.
    #[must_use]
    pub fn reachable<I, S>(&self, roots: I) -> BTreeSet<String>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut seen = BTreeSet::new();
        let mut frontier: Vec<String> = roots.into_iter().map(Into::into).collect();
        while let Some(current) = frontier.pop() {
            if !seen.insert(current.clone()) {
                continue;
            }
            frontier.extend(self.edges(&current));
        }
        seen
    }

    /// Every package id reachable from `roots` along activated edges whose code
    /// is LINKED into the target artifact.
    ///
    /// [`Graph::reachable`] minus the host-only subgraphs: a proc-macro package
    /// runs inside the compiler and a build-only edge feeds a build script, so
    /// neither — nor anything only they reach — is linked into what the target
    /// ships. What a build script compiles INTO its package is declared by that
    /// package's own `links` key, and the package is still walked, so nothing a
    /// target links escapes this. The measured case: regorus 0.15 reaches
    /// `verus_prettyplease`, whose `links` is a version-uniqueness marker, only
    /// through the proc-macro `verus_builtin_macros`.
    #[must_use]
    pub fn linked<I, S>(&self, roots: I) -> BTreeSet<String>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let mut seen = BTreeSet::new();
        let mut frontier: Vec<String> = roots.into_iter().map(Into::into).collect();
        while let Some(current) = frontier.pop() {
            if !seen.insert(current.clone()) {
                continue;
            }
            frontier.extend(
                self.edges(&current)
                    .into_iter()
                    .filter(|next| !self.proc_macro(next) && !self.build_only(&current, next)),
            );
        }
        seen
    }

    /// Whether `id` is a proc-macro package: one whose targets include a
    /// `proc-macro` kind.
    fn proc_macro(&self, id: &str) -> bool {
        self.packages
            .get(id)
            .and_then(|package| package.get("targets"))
            .and_then(Value::as_array)
            .is_some_and(|targets| {
                targets.iter().any(|target| {
                    target
                        .get("kind")
                        .and_then(Value::as_array)
                        .is_some_and(|kinds| kinds.iter().any(|kind| kind == "proc-macro"))
                })
            })
    }

    /// Whether every kind on the edge `from` → `to` is `build`.
    fn build_only(&self, from: &str, to: &str) -> bool {
        self.nodes
            .get(from)
            .and_then(|node| node.get("deps"))
            .and_then(Value::as_array)
            .and_then(|deps| {
                deps.iter()
                    .find(|dep| dep.get("pkg").and_then(Value::as_str) == Some(to))
            })
            .and_then(|dep| dep.get("dep_kinds"))
            .and_then(Value::as_array)
            .is_some_and(|kinds| {
                !kinds.is_empty()
                    && kinds
                        .iter()
                        .all(|kind| kind.get("kind").and_then(Value::as_str) == Some("build"))
            })
    }

    /// The workspace members the resolve holds nodes for.
    ///
    /// The starting set for a question about everything this tree builds.
    #[must_use]
    pub fn member_roots(&self) -> Vec<String> {
        self.members
            .iter()
            .filter(|id| self.nodes.contains_key(*id))
            .cloned()
            .collect()
    }

    /// Every node whose package name satisfies `wanted`.
    ///
    /// The starting set for a question about ONE package's sub-closure. A
    /// PREDICATE rather than a name, because WHICH package a consumer means is
    /// that consumer's fact and belongs in its `[[pattern]]` rows — non-
    /// negotiable rule 1 keeps the name out of this crate entirely.
    #[must_use]
    pub fn roots_matching(&self, wanted: impl Fn(&str) -> bool) -> Vec<String> {
        self.packages
            .iter()
            .filter(|(id, package)| {
                package
                    .get("name")
                    .and_then(Value::as_str)
                    .is_some_and(&wanted)
                    && self.nodes.contains_key(*id)
            })
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Every node for a package of this exact name.
    #[must_use]
    pub fn named_roots(&self, name: &str) -> Vec<String> {
        self.roots_matching(|found| found == name)
    }

    /// The reachable set, rendered as `(name, id)` pairs sorted by name.
    ///
    /// Sorted for byte-stability (house style §6): the same document yields the
    /// same order however the resolver happened to list its packages.
    #[must_use]
    pub fn named_in_order(&self, ids: &BTreeSet<String>) -> Vec<(&str, &str)> {
        // BOTH HALVES BORROW FROM `self`, never from `ids`: the caller's set is
        // a working value and the returned pairs outlive it.
        let mut named: Vec<(&str, &str)> = ids
            .iter()
            .filter_map(|id| {
                let (owned, package) = self.packages.get_key_value(id)?;
                Some((package.get("name")?.as_str()?, owned.as_str()))
            })
            .collect();
        named.sort_unstable();
        named
    }
}

/// Whether every kind on this edge is `dev`.
fn dev_only(dep: &Value) -> bool {
    let Some(kinds) = dep.get("dep_kinds").and_then(Value::as_array) else {
        // No `dep_kinds` at all is the normal-dependency shape, not a dev one.
        return false;
    };
    if kinds.is_empty() {
        return false;
    }
    kinds
        .iter()
        .all(|kind| kind.get("kind").and_then(Value::as_str) == Some("dev"))
}

#[cfg(test)]
// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::{Graph, activated_keys};

    use batten_facts::json::{Value, json};

    /// A three-package resolve: `root` -> `middle` -> `leaf`.
    ///
    /// `optional` and `features` are what the activation rules turn on, and
    /// `kind` is the edge's dependency kind. Fabricated rather than read from a
    /// real resolve, because no real tree can be made to have these topologies
    /// on demand — which is the whole reason the walk is a pure function.
    fn chain(kind: Option<&str>, optional: bool, features: &[&str]) -> Value {
        let dep_kinds = match kind {
            Some(kind) => json!([{ "kind": kind }]),
            None => json!([{}]),
        };
        json!({
            "packages": [
                {
                    "id": "root 1.0.0",
                    "name": "root",
                    "features": { "tls": ["leaf/std"], "std": [] },
                    "dependencies": [
                        { "name": "leaf", "optional": optional }
                    ],
                },
                { "id": "leaf 1.0.0", "name": "leaf", "dependencies": [] },
            ],
            "resolve": {
                "nodes": [
                    {
                        "id": "root 1.0.0",
                        "features": features,
                        "deps": [ { "pkg": "leaf 1.0.0", "dep_kinds": dep_kinds } ],
                    },
                    { "id": "leaf 1.0.0", "features": [], "deps": [] },
                ]
            },
            "workspace_members": ["root 1.0.0"],
        })
    }

    fn reaches_leaf(meta: &Value) -> bool {
        let graph = Graph::from_metadata(meta);
        graph.reachable(graph.member_roots()).contains("leaf 1.0.0")
    }

    // --- the three rules that live here and nowhere else --------------------

    #[test]
    fn a_required_dependency_is_always_reached() {
        assert!(reaches_leaf(&chain(None, false, &[])));
    }

    fn links_leaf(meta: &Value) -> bool {
        let graph = Graph::from_metadata(meta);
        graph.linked(graph.member_roots()).contains("leaf 1.0.0")
    }

    /// A proc-macro and a build-only edge run on the host, so neither is
    /// linked into the target; a normal edge to a library is. Fails by: the
    /// proc-macro or build-only test dropped, or either applied to a normal
    /// library edge.
    #[test]
    fn only_a_target_linked_edge_is_in_the_linked_closure() {
        assert!(
            links_leaf(&chain(None, false, &[])),
            "a normal library edge"
        );
        let build = chain(Some("build"), false, &[]);
        assert!(reaches_leaf(&build), "built, for the host");
        assert!(!links_leaf(&build), "and never linked into the target");
        let mut macro_leaf = chain(None, false, &[]);
        macro_leaf["packages"][1]["targets"] = json!([{ "kind": ["proc-macro"] }]);
        assert!(reaches_leaf(&macro_leaf), "built, for the host");
        assert!(
            !links_leaf(&macro_leaf),
            "a proc-macro runs in the compiler"
        );
        let mut library_leaf = chain(None, false, &[]);
        library_leaf["packages"][1]["targets"] = json!([{ "kind": ["lib"] }]);
        assert!(links_leaf(&library_leaf), "a library target is linked");
        let both = {
            let mut meta = chain(None, false, &[]);
            meta["resolve"]["nodes"][0]["deps"][0]["dep_kinds"] = json!([{ "kind": "build" }, {}]);
            meta
        };
        assert!(links_leaf(&both), "an edge that is also normal is linked");
    }

    /// THE MEASURED DEFECT: an optional dependency nobody enabled reads as
    /// linked under a whole-resolve scan, and the gate then refuses a link that
    /// succeeds.
    #[test]
    fn an_unactivated_optional_dependency_is_not_reached() {
        assert!(!reaches_leaf(&chain(None, true, &["std"])));
    }

    #[test]
    fn the_same_optional_dependency_once_activated_is_reached() {
        // The implicit feature: a bare `leaf` in the enabled set.
        assert!(reaches_leaf(&chain(None, true, &["leaf"])));
    }

    /// A WEAK REFERENCE IS NOT AN ACTIVATION. `leaf?/std` applies only if
    /// something else already activated `leaf`, and reading it as an activation
    /// drifts back toward the whole-resolve scan.
    #[test]
    fn a_weak_reference_is_not_an_activation() {
        let mut meta = chain(None, true, &["weak"]);
        meta["packages"][0]["features"] = json!({ "weak": ["leaf?/std"], "strong": ["leaf/std"] });
        assert!(!reaches_leaf(&meta), "a weak token activates nothing");

        let mut strong = chain(None, true, &["strong"]);
        strong["packages"][0]["features"] =
            json!({ "weak": ["leaf?/std"], "strong": ["leaf/std"] });
        assert!(reaches_leaf(&strong), "and the non-weak one does");
    }

    /// A dependency declaring the same crate as an OPTIONAL normal dependency and
    /// a REQUIRED dev-dependency links it only when a feature activates it: the
    /// dev twin is never built for a non-member (`faster-hex` 2 and `defmt`).
    #[test]
    fn a_dev_twin_does_not_activate_an_optional_dependency() {
        let meta = |features: &[&str]| {
            json!({
                "packages": [
                    {
                        "id": "root 1.0.0",
                        "name": "root",
                        "dependencies": [ { "name": "middle", "optional": false } ],
                    },
                    {
                        "id": "middle 1.0.0",
                        "name": "middle",
                        "features": { "log": ["dep:leaf"], "alloc": ["leaf?/alloc"] },
                        "dependencies": [
                            { "name": "leaf", "optional": true, "kind": null },
                            { "name": "leaf", "optional": false, "kind": "dev" },
                        ],
                    },
                    { "id": "leaf 1.0.0", "name": "leaf", "dependencies": [] },
                ],
                "resolve": {
                    "nodes": [
                        {
                            "id": "root 1.0.0",
                            "features": [],
                            "deps": [ { "pkg": "middle 1.0.0", "dep_kinds": [{}] } ],
                        },
                        {
                            "id": "middle 1.0.0",
                            "features": features,
                            "deps": [ { "pkg": "leaf 1.0.0", "dep_kinds": [{}] } ],
                        },
                        { "id": "leaf 1.0.0", "features": [], "deps": [] },
                    ]
                },
                "workspace_members": ["root 1.0.0"],
            })
        };
        assert!(
            !reaches_leaf(&meta(&["alloc"])),
            "the dev twin activates nothing"
        );
        assert!(
            reaches_leaf(&meta(&["log"])),
            "and the feature that names it does"
        );
    }

    /// A dev-dependency of a *dependency* is never built. One of a workspace
    /// member is: the test binaries link too.
    #[test]
    fn a_dev_dependency_of_a_dependency_is_not_in_the_built_closure() {
        let mut meta = chain(Some("dev"), false, &[]);
        // Make `root` a non-member, so its dev edge is the not-built case.
        meta["workspace_members"] = json!([]);
        let graph = Graph::from_metadata(&meta);
        assert!(
            !graph
                .reachable(graph.named_roots("root"))
                .contains("leaf 1.0.0"),
            "a dev edge out of a dependency is not built"
        );
    }

    /// Only an edge EVERY kind of which is `dev` is dropped: a normal edge out of
    /// a dependency, or one that is dev and normal at once, is built.
    #[test]
    fn a_normal_or_mixed_edge_out_of_a_dependency_is_in_the_built_closure() {
        for kinds in [json!([{}]), json!([]), json!([{ "kind": "dev" }, {}])] {
            let mut meta = chain(None, false, &[]);
            meta["workspace_members"] = json!([]);
            meta["resolve"]["nodes"][0]["deps"][0]["dep_kinds"] = kinds.clone();
            let graph = Graph::from_metadata(&meta);
            assert!(
                graph
                    .reachable(graph.named_roots("root"))
                    .contains("leaf 1.0.0"),
                "an edge of kinds {kinds} out of a dependency is built"
            );
        }
    }

    #[test]
    fn the_reachable_set_is_named_in_name_order_and_unknown_ids_drop() {
        let graph = Graph::from_metadata(&chain(None, false, &[]));
        assert_eq!(graph.scanned(), 2);
        let ids = ["root 1.0.0", "leaf 1.0.0", "nobody 1.0.0"]
            .into_iter()
            .map(ToOwned::to_owned)
            .collect();
        assert_eq!(
            graph.named_in_order(&ids),
            vec![("leaf", "leaf 1.0.0"), ("root", "root 1.0.0")]
        );
    }

    #[test]
    fn a_dev_dependency_of_a_workspace_member_is_built() {
        assert!(
            reaches_leaf(&chain(Some("dev"), false, &[])),
            "the member's test binaries link it"
        );
    }

    #[test]
    fn a_member_ships_its_dependencies_and_never_its_dev_dependencies() {
        let reached = |meta: &Value| {
            Graph::from_metadata(meta)
                .shipped()
                .reachable(["root 1.0.0".to_owned()])
                .contains("leaf 1.0.0")
        };
        assert!(!reached(&chain(Some("dev"), false, &[])));
        assert!(reached(&chain(None, false, &[])), "a normal edge ships");
    }

    /// AN EDGE THE MANIFEST DOES NOT EXPLAIN IS KEPT. Unexplained means
    /// unmeasured, and unmeasured fails closed.
    #[test]
    fn an_edge_the_manifest_does_not_explain_is_kept() {
        let mut meta = chain(None, true, &[]);
        meta["packages"][0]["dependencies"] = json!([]);
        assert!(reaches_leaf(&meta), "fail closed, not open");
    }

    // --- the three spellings that reach a dependency -------------------------

    #[test]
    fn every_spelling_that_reaches_a_dependency_is_read() {
        let package = json!({
            "features": {
                "implicit": [],
                "namespaced": ["dep:alpha"],
                "through": ["beta/std"],
                "weakly": ["gamma?/std"],
            }
        });
        let enabled = ["namespaced", "through", "weakly"]
            .into_iter()
            .map(ToOwned::to_owned)
            .collect();
        let keys = activated_keys(&package, &enabled);
        assert!(keys.contains("alpha"), "the namespaced form: {keys:?}");
        assert!(keys.contains("beta"), "the feature form: {keys:?}");
        assert!(
            !keys.contains("gamma"),
            "and the WEAK form is not one: {keys:?}"
        );
    }

    #[test]
    fn an_enabled_feature_name_is_itself_a_key() {
        let enabled = ["leaf".to_owned()].into_iter().collect();
        assert!(activated_keys(&json!({}), &enabled).contains("leaf"));
    }

    // --- the roots, and reading the document at all --------------------------

    #[test]
    fn member_roots_are_the_members_the_resolve_holds_nodes_for() {
        let graph = Graph::from_metadata(&chain(None, false, &[]));
        assert_eq!(graph.member_roots(), vec!["root 1.0.0".to_owned()]);
    }

    #[test]
    fn named_roots_select_one_packages_nodes() {
        let graph = Graph::from_metadata(&chain(None, false, &[]));
        assert_eq!(graph.named_roots("leaf"), vec!["leaf 1.0.0".to_owned()]);
        assert!(graph.named_roots("nobody").is_empty());
    }

    /// A document that is not a resolve yields an EMPTY graph rather than an
    /// error, and the caller's own could-not-look arm decides what that means. A
    /// graph that answered "nothing is reachable" while claiming to have looked
    /// would be the vacuous pass.
    #[test]
    fn a_document_that_is_not_a_resolve_is_an_empty_graph() {
        let graph = Graph::from_metadata(&json!({}));
        assert_eq!(graph.scanned(), 0);
        assert!(graph.member_roots().is_empty());
        assert!(graph.reachable(Vec::<String>::new()).is_empty());
    }

    #[test]
    fn a_cycle_terminates() {
        let meta = json!({
            "packages": [
                { "id": "a 1.0.0", "name": "a", "dependencies": [{ "name": "b" }] },
                { "id": "b 1.0.0", "name": "b", "dependencies": [{ "name": "a" }] },
            ],
            "resolve": { "nodes": [
                { "id": "a 1.0.0", "features": [], "deps": [{ "pkg": "b 1.0.0" }] },
                { "id": "b 1.0.0", "features": [], "deps": [{ "pkg": "a 1.0.0" }] },
            ]},
            "workspace_members": ["a 1.0.0"],
        });
        let graph = Graph::from_metadata(&meta);
        assert_eq!(graph.reachable(graph.member_roots()).len(), 2);
    }

    #[test]
    fn the_links_key_is_read_without_being_walked_for() {
        let meta = json!({
            "packages": [{ "id": "s 1.0.0", "name": "s", "links": "ssl" }],
            "resolve": { "nodes": [{ "id": "s 1.0.0", "features": [], "deps": [] }] },
            "workspace_members": [],
        });
        let graph = Graph::from_metadata(&meta);
        assert_eq!(graph.links_of("s 1.0.0"), Some("ssl"));
        assert_eq!(graph.links_of("nobody"), None);
        assert_eq!(graph.name_of("s 1.0.0"), Some("s"));
    }
}
