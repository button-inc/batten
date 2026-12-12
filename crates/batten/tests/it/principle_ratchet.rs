//! The gate for `rules/rust.md` "Governing principles" (lazy evaluation
//! everywhere, async stream processing), CLOUD-2904. Each count is committed
//! under `bench/suites/` and may only fall: a new site fails the case, and a
//! removed site fails it too until the baseline is lowered to hold the gain.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common::at_root;

use std::fs;
use std::path::Path;

/// A buffer-everything read: the file or stream is held whole instead of streamed.
const WHOLE_READS: &[&str] = &["read_to_string(", "fs::read("];
/// A projection that builds every fact whether or not the module reads it.
const EAGER_FACT_LOOPS: &[&str] = &["in crate::facts::Fact::ALL", "in Fact::ALL"];
/// Concurrency on OS threads rather than async tasks.
const THREAD_SPAWNS: &[&str] = &["thread::spawn(", "thread::scope("];

/// Call sites of any of `needles` in `source`, skipping comment lines and a
/// needle that is the tail of a longer identifier or a `fn` definition.
fn census(source: &str, needles: &[&str]) -> usize {
    source
        .lines()
        .map(str::trim_start)
        .filter(|code| !code.starts_with("//"))
        .map(|code| {
            needles
                .iter()
                .map(|n| {
                    code.match_indices(n)
                        .filter(|(at, _)| {
                            let before = &code[..*at];
                            !before.ends_with("fn ")
                                && !before
                                    .chars()
                                    .last()
                                    .is_some_and(|c| c.is_alphanumeric() || c == '_')
                        })
                        .count()
                })
                .sum::<usize>()
        })
        .sum()
}

fn tree_census(dir: &Path, needles: &[&str]) -> usize {
    let mut total = 0;
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            total += tree_census(&path, needles);
        } else if path.extension().is_some_and(|e| e == "rs") {
            total += census(&fs::read_to_string(&path).unwrap(), needles);
        }
    }
    total
}

/// Every crate's engine source, never its tests.
fn engine_census(needles: &[&str]) -> usize {
    let mut total = 0;
    for krate in fs::read_dir(at_root("crates")).unwrap() {
        let src = krate.unwrap().path().join("src");
        if src.is_dir() {
            total += tree_census(&src, needles);
        }
    }
    total
}

fn holds(baseline: &str, needles: &[&str], remedy: &str) {
    let committed: usize = fs::read_to_string(at_root(baseline))
        .expect("the principle baseline is committed")
        .trim()
        .parse()
        .expect("the principle baseline is one number");
    let found = engine_census(needles);
    assert!(
        found <= committed,
        "{found} sites, {committed} allowed ({baseline}): {remedy}"
    );
    assert!(
        found >= committed,
        "{found} sites, below the committed {committed}: lower {baseline} to {found} so the \
         ratchet holds the gain"
    );
}

#[test]
fn a_site_is_counted_and_a_comment_or_definition_is_not() {
    assert_eq!(census("let s = fs::read_to_string(p)?;\n", WHOLE_READS), 1);
    assert_eq!(census("let b = std::fs::read(p)?;\n", WHOLE_READS), 1);
    assert_eq!(
        census("pub fn read_to_string(p: &Path) {\n", WHOLE_READS),
        0
    );
    assert_eq!(census("// fs::read_to_string(p)\n", WHOLE_READS), 0);
    assert_eq!(census("let n = fs::read_dir(p)?;\n", WHOLE_READS), 0);
    assert_eq!(
        census("for fact in crate::facts::Fact::ALL {\n", EAGER_FACT_LOOPS),
        1
    );
    assert_eq!(census("std::thread::scope(|s| {\n", THREAD_SPAWNS), 1);
    assert_eq!(census("let h = my_thread::spawn(f);\n", THREAD_SPAWNS), 0);
}

#[test]
fn whole_file_reads_only_ratchet_down() {
    holds(
        "bench/suites/WHOLE_READS",
        WHOLE_READS,
        "stream the input (rules/rust.md \"Governing principles\")",
    );
}

#[test]
fn eager_fact_projection_only_ratchets_down() {
    holds(
        "bench/suites/EAGER_FACT_LOOPS",
        EAGER_FACT_LOOPS,
        "project only the facts the module reads, on first read",
    );
}

#[test]
fn thread_spawns_only_ratchet_down() {
    holds(
        "bench/suites/THREAD_SPAWNS",
        THREAD_SPAWNS,
        "use an async task, not an OS thread",
    );
}
