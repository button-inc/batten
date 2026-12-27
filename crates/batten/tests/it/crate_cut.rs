//! `cut-crate` on a fixture built to break a splicer: a comment and a string
//! spelling the moved path, a path inside a macro's token tree, a use group
//! mixing moved and unmoved modules, a test outside `src/` and a second
//! package naming the moved module. Idempotent on its own output, and refused
//! when the set is not closed downward.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;

use batten::crate_cut::{Cut, Plan, cut_crate, respell_body};

/// The workspace these maps describe, held in a fresh in-memory store under
/// `/workspace`: each case owns its own, so nothing is shared or left on disk.
fn held(
    files: &BTreeMap<String, String>,
    manifests: &BTreeMap<String, String>,
) -> (batten::fsio::memory::Memory, std::path::PathBuf) {
    use batten::fsio::files::Files as _;
    let store = batten::fsio::memory::Memory::new();
    let root = std::path::PathBuf::from("/workspace");
    for (path, text) in files.iter().chain(manifests) {
        let target = root.join(path);
        store
            .create_dir_all(target.parent().expect("a parent"))
            .expect("mkdir in memory");
        store
            .replace(&target, text.as_bytes())
            .expect("write in memory");
    }
    (store, root)
}

fn tree() -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    let files = [
        (
            "crates/big/src/lib.rs",
            "//! Big.\n\n/// The leaf.\npub mod a;\npub mod b;\nmod c;\n",
        ),
        (
            "crates/big/src/a.rs",
            "//! A leaf; prose naming crate::b is not an edge.\npub fn x() -> anyhow::Result<u8> {\n    let s = \"crate::b::y\";\n    Ok(crate::a::one(s))\n}\nfn one(s: &str) -> u8 { s.len() as u8 }\n",
        ),
        (
            "crates/big/src/b.rs",
            "use crate::a::x;\npub fn y() -> u8 { assert!(crate::a::x().is_ok()); x().unwrap_or(0) }\nuse crate::{a, c};\n",
        ),
        ("crates/big/src/c.rs", "pub fn z() {}\n"),
        (
            "crates/big/tests/t.rs",
            "#[test]\nfn t() {\n    let _ = big::a::x();\n    let _ = big::b::y();\n}\n",
        ),
        (
            "crates/other/src/lib.rs",
            "pub fn w() -> u8 { big::a::x().unwrap_or(0) }\n",
        ),
    ];
    let manifests = [
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"crates/*\"]\n\n[workspace.package]\nversion = \"0.0.1\"\n",
        ),
        (
            "crates/big/Cargo.toml",
            "[package]\nname = \"big\"\nversion.workspace = true\n\n# Why big exists.\n[dependencies]\nanyhow = \"1\"\nserde = \"1\"\n\n[features]\nx = []\n\n[lints]\nworkspace = true\n",
        ),
        (
            "crates/other/Cargo.toml",
            "[package]\nname = \"other\"\nversion.workspace = true\n\n[dependencies]\nbig = { path = \"../big\" }\n",
        ),
    ];
    let own = |rows: &[(&str, &str)]| -> BTreeMap<String, String> {
        rows.iter()
            .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
            .collect()
    };
    (own(&files), own(&manifests))
}

const CUT: Cut<'static> = Cut {
    from: "crates/big",
    name: "small",
    modules: &["a"],
};

/// The plan's output applied: writes land in whichever map holds manifests or
/// sources, removes leave.
fn apply(
    plan: &Plan,
    files: &BTreeMap<String, String>,
    manifests: &BTreeMap<String, String>,
) -> (BTreeMap<String, String>, BTreeMap<String, String>) {
    let mut files = files.clone();
    let mut manifests = manifests.clone();
    for path in &plan.removes {
        files.remove(path);
    }
    for (path, text) in &plan.writes {
        let into = if path.ends_with("Cargo.toml") {
            &mut manifests
        } else {
            &mut files
        };
        into.insert(path.clone(), text.clone());
    }
    (files, manifests)
}

/// Fails by: a text splice (the comment and the string change), a parsed-path
/// rewrite (the `assert!` argument keeps `crate::a`), a shim left in `big`, a
/// mixed group spliced, or a dependency copied that the moved file never names.
#[test]
fn a_closed_module_set_moves_to_its_own_crate_with_every_path_respelled() {
    let (files, manifests) = tree();
    let plan = cut_crate(&CUT, &files, &manifests);
    assert!(plan.refused.is_empty(), "{:?}", plan.refused);
    assert_eq!(
        plan.removes.iter().collect::<Vec<_>>(),
        ["crates/big/src/a.rs"]
    );
    assert_eq!(
        plan.writes["crates/small/src/a.rs"],
        files["crates/big/src/a.rs"]
    );
    assert!(plan.writes["crates/small/src/lib.rs"].ends_with("\npub mod a;\n"));
    assert_eq!(
        plan.writes["crates/big/src/lib.rs"],
        "//! Big.\n\npub mod b;\nmod c;\n"
    );
    assert_eq!(
        plan.writes["crates/big/src/b.rs"],
        "use small::a::x;\npub fn y() -> u8 { assert!(small::a::x().is_ok()); x().unwrap_or(0) }\nuse crate::{a, c};\n"
    );
    assert_eq!(plan.remainder, ["crates/big/src/b.rs:3"]);
    assert_eq!(
        plan.writes["crates/big/tests/t.rs"],
        "#[test]\nfn t() {\n    let _ = small::a::x();\n    let _ = big::b::y();\n}\n"
    );
    assert_eq!(
        plan.writes["crates/other/src/lib.rs"],
        "pub fn w() -> u8 { small::a::x().unwrap_or(0) }\n"
    );
    let big = &plan.writes["crates/big/Cargo.toml"];
    assert!(
        big.contains("small = { path = \"../small\", version = \"=0.0.1\" }"),
        "{big}"
    );
    assert!(plan.writes["crates/other/Cargo.toml"].contains("small = { path = \"../small\""));
    let small = &plan.writes["crates/small/Cargo.toml"];
    assert!(small.contains("name = \"small\""), "{small}");
    assert!(small.contains("anyhow"), "{small}");
    assert!(
        !small.contains("serde") && !small.contains("[features]"),
        "{small}"
    );
    assert!(!small.contains("Why big exists"), "{small}");
}

/// Fails by: the run's walk over the held tree reading no `.rs` file or no
/// manifest, so it plans other than the fixture's maps do, or reading the
/// disk instead of the run's filesystem, where none of the tree exists.
#[test]
fn a_cut_run_over_the_held_tree_plans_what_the_fixture_plans() {
    let (files, manifests) = tree();
    let (store, root) = held(&files, &manifests);
    let plan = cut_crate(&CUT, &files, &manifests);
    let mut out = Vec::new();
    batten::crate_cut::run_cut(&store, &root, &CUT, true, &mut out).unwrap();
    let said = String::from_utf8(out).unwrap();
    for path in plan.writes.keys() {
        assert!(said.contains(&format!("write {path}\n")), "{path}: {said}");
    }
    assert!(!plan.writes.is_empty());
}

/// Fails by: the second run moving or rewriting anything.
/// Fails by: the workspace walk descending into nothing but a build output
/// directory, so a cut over a real tree finds no source to move.
#[test]
fn a_dry_run_over_a_directory_plans_from_its_sources() {
    let (files, manifests) = tree();
    let (store, root) = held(&files, &manifests);
    let mut out = Vec::new();
    let code =
        batten::crate_cut::run_cut(&store, &root, &CUT, true, &mut out).expect("the cut runs");
    assert_eq!(code, batten::exit::ExitCode::Success);
    let said = String::from_utf8(out).expect("utf-8");
    assert!(said.contains("write crates/small/src/a.rs"), "{said}");
    assert!(said.contains("remove crates/big/src/a.rs"), "{said}");
}

/// Fails by: the cut's writes or removals landing anywhere but the run's
/// filesystem — the held store still holding the moved file at its old
/// path, or not holding it at its new one.
#[test]
fn a_cut_writes_and_removes_through_the_runs_filesystem() {
    use batten::fsio::files::Files as _;
    let (files, manifests) = tree();
    let (store, root) = held(&files, &manifests);
    let mut out = Vec::new();
    let code =
        batten::crate_cut::run_cut(&store, &root, &CUT, false, &mut out).expect("the cut runs");
    assert_eq!(code, batten::exit::ExitCode::Success);
    assert!(store.exists(&root.join("crates/small/src/a.rs")));
    assert!(!store.exists(&root.join("crates/big/src/a.rs")));
}

#[test]
fn a_cut_run_on_its_own_output_plans_nothing() {
    let (files, manifests) = tree();
    let plan = cut_crate(&CUT, &files, &manifests);
    let (files, manifests) = apply(&plan, &files, &manifests);
    assert_eq!(cut_crate(&CUT, &files, &manifests), Plan::default());
}

/// Fails by: an open set planned, which leaves the new crate depending on the
/// one it was cut from.
#[test]
fn a_set_reaching_an_unmoved_module_is_refused_with_each_site() {
    let (files, manifests) = tree();
    let plan = cut_crate(
        &Cut {
            modules: &["b"],
            ..CUT
        },
        &files,
        &manifests,
    );
    assert_eq!(
        plan.refused,
        [
            "crates/big/src/b.rs:1 crate::a",
            "crates/big/src/b.rs:2 crate::a",
            "crates/big/src/b.rs:3 crate::a",
            "crates/big/src/b.rs:3 crate::c",
        ]
    );
    assert!(plan.writes.is_empty() && plan.removes.is_empty());
}

/// Fails by: a base test body spliced into HEAD in a spelling the cut no
/// longer compiles (CLOUD-2789's replay), or respelled where the cut would
/// not: a comment, a string, a module that stayed.
#[test]
fn a_body_is_respelled_as_the_cut_respells_a_file() {
    let modules = ["git"].into_iter().collect();
    let body = "{\n    // crate::git::run\n    let _ = \"crate::git\";\n    assert_eq!(crate::git::run(), 1);\n    m!(crate::git::run);\n    crate::other::run();\n}";
    assert_eq!(
        respell_body(body, "crate", &modules, "two").as_deref(),
        Some(
            "{\n    // crate::git::run\n    let _ = \"crate::git\";\n    assert_eq!(two::git::run(), 1);\n    m!(two::git::run);\n    crate::other::run();\n}"
        )
    );
    // A lone `:` in a macro's token tree is no path separator: the root after
    // it is a path's root, respelled. The tokens are placed so a separator
    // test that looked anywhere but two back would land on the first `:`.
    assert_eq!(
        respell_body(
            "{ m!(a: b c d e f g h: crate::git::run); }",
            "crate",
            &modules,
            "two"
        )
        .as_deref(),
        Some("{ m!(a: b c d e f g h: two::git::run); }")
    );
    // A use group mixing a moved and a kept module is the cut's remainder.
    assert_eq!(
        respell_body("{ use crate::{git, other}; }", "crate", &modules, "two"),
        None
    );
}

/// Fails by: an empty use group `crate::{}` read as a reach whose every child
/// moves, and spliced; a later segment `x::big::…` (parsed, or inside a
/// macro's token tree) read as a path's root; or a single `:` (a type
/// ascription in a token tree) read as a `::` separator.
#[test]
fn a_body_respells_only_a_roots_own_reach() {
    let modules = ["a"].into_iter().collect();
    let same = |body: &str, root: &str| {
        assert_eq!(
            respell_body(body, root, &modules, "two").as_deref(),
            Some(body),
            "{body}"
        );
    };
    same("{ use crate::{}; }", "crate");
    same("{ x::big::a::f(); }", "big");
    same("{ m!(x::big::a::f); }", "big");
    same("{ m!(big: x a); }", "big");
    // The real reaches still respell, so the cases above are not vacuous.
    assert_eq!(
        respell_body("{ big::a::f(); m!(big::a::f); }", "big", &modules, "two").as_deref(),
        Some("{ two::a::f(); m!(two::a::f); }")
    );
}

/// Fails by: a moved file's plain identifier, or a binding typed `name: T`,
/// read as a path root, so the new manifest keeps a dependency the moved
/// file never names as a crate.
#[test]
fn a_bare_identifier_in_a_moved_file_keeps_no_dependency() {
    let (mut files, manifests) = tree();
    files.insert(
        "crates/big/src/a.rs".to_owned(),
        "pub fn x() -> anyhow::Result<u8> {\n    let serde: u8 = 1;\n    Ok(serde)\n}\n".to_owned(),
    );
    let plan = cut_crate(&CUT, &files, &manifests);
    assert!(plan.refused.is_empty(), "{:?}", plan.refused);
    let small = &plan.writes["crates/small/Cargo.toml"];
    assert!(small.contains("anyhow"), "{small}");
    assert!(!small.contains("serde"), "{small}");
}

/// Fails by: the walk skipping every ordinary directory, or descending into
/// a hidden directory or a `fixtures` tree, whose sources a cut must never
/// respell.
#[test]
fn run_cut_reads_the_workspace_but_not_hidden_or_fixture_trees() {
    let (mut files, manifests) = tree();
    let stray = "fn f() { let _ = big::a::x(); }\n";
    files.insert(
        "crates/big/tests/fixtures/f.rs".to_owned(),
        stray.to_owned(),
    );
    files.insert("crates/big/.cache/g.rs".to_owned(), stray.to_owned());
    let (store, root) = held(&files, &manifests);
    let mut out = Vec::new();
    let code = batten::crate_cut::run_cut(&store, &root, &CUT, true, &mut out).unwrap();
    let out = String::from_utf8(out).unwrap();
    assert_eq!(code, batten::exit::ExitCode::Success, "{out}");
    assert!(out.contains("write crates/small/src/a.rs\n"), "{out}");
    assert!(out.contains("write crates/big/tests/t.rs\n"), "{out}");
    assert!(out.contains("remove crates/big/src/a.rs\n"), "{out}");
    assert!(
        !out.contains("fixtures") && !out.contains(".cache"),
        "{out}"
    );
}
