//! A bare `Path::canonicalize` in the engine is held to its counted ceiling
//! (CLOUD-2059).
//!
//! On Windows `canonicalize` answers in the VERBATIM spelling, `\\?\D:\…`, while
//! every root `batten::git` resolves is spelled plain (`git::canonical`). A
//! verbatim path shares no prefix with a plain one, so comparing across the two
//! reads every path as outside the other. Measured twice:
//!
//! - `receipt::judgeable` allowed every write on Windows;
//! - `testing::falls_through` read every owned fixture as falling through and
//!   refused 2,614 cases on the Windows leg of #1089.
//!
//! Neither shows on the platform a contributor runs, so the class is refused
//! HERE, where it is free to catch. New code spells `git::canonical`, and a
//! file's bare calls may only fall. Comment lines are not code, so a doc
//! naming the call does not count.

use std::collections::BTreeMap;
use std::path::Path;

use crate::common;

/// The bare calls each engine file carried when this ratchet was set. A file
/// absent here may carry none.
const CEILINGS: &[(&str, usize)] = &[
    ("crates/batten-core/src/git.rs", 3),
    ("crates/batten-facts/src/unit_store.rs", 1),
    // Where the plain spelling is made ([`batten::fsio::files::plain`]).
    ("crates/batten-fsio/src/disk.rs", 1),
    ("crates/batten-fsio/src/durable.rs", 1),
    ("crates/batten/src/hook.rs", 2),
    ("crates/batten/src/mutate/cover.rs", 1),
    ("crates/batten/src/reclaim.rs", 1),
];

/// The call this ratchet counts, as a reader spells it.
const NEEDLE: &str = ".canonicalize()";

/// The same call by the function's path.
const FUNCTION: &str = "fs::canonicalize";

/// Bare calls per tracked engine source under `root`, read off the one lossless
/// parse: a method call named `canonicalize` with no argument. A comment, a
/// string or a doc example spelling the call is a token, not a call, so it is
/// never counted — the text scan this replaced counted all three.
///
/// Every crate of the workspace is read: the split (CLOUD-2789) moved `git.rs`
/// into `batten-core`, and a walk of `crates/batten/src` alone stopped seeing
/// the one file [`the_census_sees_the_calls_it_ratchets`] names.
fn bare_calls(root: &Path) -> BTreeMap<String, usize> {
    let tracked = batten::git::tracked_paths(&batten_ambient::host::HostEnv::default(), root)
        .expect("the tracked set");
    let sources: Vec<(String, String)> = tracked
        .iter()
        .filter(|path| {
            path.starts_with("crates/")
                && path.contains("/src/")
                && Path::new(path).extension().is_some_and(|ext| ext == "rs")
        })
        .map(|path| {
            let text =
                batten::fsio::stream::source_text(root.join(path)).expect("read a tracked source");
            (path.clone(), text)
        })
        .collect();
    calls_in(&sources)
}

/// Bare calls per file across `sources` (`(path, text)`), files with none left
/// out.
fn calls_in(sources: &[(String, String)]) -> BTreeMap<String, usize> {
    use ra_ap_syntax::{AstNode as _, ast, ast::HasArgList as _};

    let mut counts = BTreeMap::new();
    for (path, text) in sources {
        let batten_facts::facts::Look::Is(file) =
            batten_facts::source::rust_tree(text, ra_ap_syntax::Edition::Edition2024)
        else {
            panic!("{path} did not parse: an unread file is could-not-look, never zero calls");
        };
        let calls = file
            .syntax()
            .descendants()
            .filter(|node| {
                // `path.canonicalize()`, and the same call by its function:
                // `fs::canonicalize(path)` answers in the same spelling. A
                // method call taking the path is the run's filesystem, which
                // spells it plain.
                ast::MethodCallExpr::cast(node.clone()).is_some_and(|call| {
                    call.name_ref()
                        .is_some_and(|name| name.text() == "canonicalize")
                        && call
                            .arg_list()
                            .is_some_and(|args| args.args().next().is_none())
                }) || ast::CallExpr::cast(node.clone())
                    .and_then(|call| call.expr())
                    .is_some_and(|callee| callee.syntax().text().to_string().ends_with(FUNCTION))
            })
            .count();
        if calls > 0 {
            counts.insert(path.clone(), calls);
        }
    }
    counts
}

/// Every engine file is at its ceiling: above it is a new bare call, below it is
/// a ceiling to lower so the fall is kept.
/// Every file of `found` off its ceiling in `ceilings`, above (a new bare call)
/// or below (a ceiling to lower).
fn off_ceiling(found: &BTreeMap<String, usize>, ceilings: &[(&str, usize)]) -> Vec<String> {
    let ceilings: BTreeMap<&str, usize> = ceilings.iter().copied().collect();
    let mut problems = Vec::new();
    for (path, calls) in found {
        let ceiling = ceilings.get(path.as_str()).copied().unwrap_or(0);
        if *calls > ceiling {
            problems.push(format!(
                "{path} carries {calls} bare `{NEEDLE}`, above its ceiling of {ceiling}: spell \
                 `batten::git::canonical`, whose plain spelling compares with every root the \
                 engine resolves"
            ));
        }
    }
    for (path, ceiling) in &ceilings {
        let calls = found.get(*path).copied().unwrap_or(0);
        if calls < *ceiling {
            problems.push(format!(
                "{path} now carries {calls} bare `{NEEDLE}`, under its ceiling of {ceiling}: \
                 lower the ceiling in this file so the fall is kept"
            ));
        }
    }
    problems
}

#[test]
fn no_engine_file_adds_a_bare_canonicalize() {
    // THE RATCHET OVER A SYNTHETIC COUNT, THE TREE IN `tree-gates` (CLOUD-2904):
    // a file at its ceiling passes, one above it and one below it are each
    // named, and an unlisted file's ceiling is zero. The tracked tree against
    // `CEILINGS` is `canonical_over_the_tree`'s.
    let ceilings = [("a.rs", 2)];
    let count = |entries: &[(&str, usize)]| -> BTreeMap<String, usize> {
        entries
            .iter()
            .map(|(path, calls)| ((*path).to_owned(), *calls))
            .collect()
    };
    assert!(off_ceiling(&count(&[("a.rs", 2)]), &ceilings).is_empty());
    let above = off_ceiling(&count(&[("a.rs", 3)]), &ceilings);
    assert!(
        above.len() == 1 && above[0].contains("above its ceiling"),
        "{above:?}"
    );
    let below = off_ceiling(&count(&[("a.rs", 1)]), &ceilings);
    assert!(
        below.len() == 1 && below[0].contains("under its ceiling"),
        "{below:?}"
    );
    let stray = off_ceiling(&count(&[("a.rs", 2), ("b.rs", 1)]), &ceilings);
    assert!(
        stray.len() == 1 && stray[0].starts_with("b.rs"),
        "{stray:?}"
    );
}

/// THE ANTI-VACUITY ARM: the census reads what it judges. A counter that found
/// nothing would pass the case above whatever the engine spelled, so it is held
/// to count a bare call and nothing that merely spells one.
#[test]
fn the_census_sees_the_calls_it_ratchets() {
    let source = format!(
        "fn a(p: &Path) {{ p.canonicalize(); p.canonicalize(); }}\n\
         // p{NEEDLE}\n\
         fn b() {{ let _ = \"p{NEEDLE}\"; q.canonicalize(x); }}\n"
    );
    let by_path = "fn a(p: &Path, files: &dyn Files) {\n\
                   std::fs::canonicalize(p);\nfiles.canonicalize(p);\n}\n";
    let found = calls_in(&[
        ("a.rs".to_owned(), source),
        ("b.rs".to_owned(), by_path.to_owned()),
    ]);
    assert_eq!(found.get("a.rs"), Some(&2), "{found:?}");
    assert_eq!(found.get("b.rs"), Some(&1), "{found:?}");
}

#[test]
#[ignore = "the whole-tree half of this file, run by the `tree-gates` step"]
fn canonical_over_the_tree() {
    let found = bare_calls(&common::at_root("."));
    let problems = off_ceiling(&found, CEILINGS);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    // THE ANTI-VACUITY ARM over the tree: the one file known to carry calls
    // must be seen carrying them.
    assert!(
        found
            .get("crates/batten-core/src/git.rs")
            .is_some_and(|calls| *calls > 0),
        "the census read no bare `{NEEDLE}` in git.rs, so it reads nothing: {found:?}"
    );
}
