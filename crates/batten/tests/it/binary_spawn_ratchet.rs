//! The binary-spawn ratchet (CLOUD-2904).
//!
//! The testing trophy here is integration IN-PROCESS: a case calls the
//! library's public interface over a fixture tree. Spawning the compiled
//! `batten` is legitimate only where the subject IS the process boundary —
//! argv parsing, exit codes, signal handling, stdout framing. Every other spawn
//! is a defect waiting to be moved in-process.
//!
//! So every call to a spawning helper (`common::batten`, `common::batten_as`)
//! is counted. A call whose subject is the boundary carries the marker
//! [`MARKER`] on the line directly above it, with a reason after it; every
//! other call counts against [`BASELINE`], a committed number that may only go
//! DOWN. Adding an unannotated spawn turns this red; moving one in-process and
//! lowering the number keeps it green; lowering the number without moving one
//! turns it red too, so the count cannot be wrong in either direction.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common::at_root;

use std::fs;
use std::path::Path;

/// The committed ceiling on unannotated spawning call sites.
const BASELINE: &str = "bench/suites/SPAWNS";

/// The annotation a process-boundary spawn carries on the line above it.
const MARKER: &str = "// PROCESS-BOUNDARY:";

/// The helpers that start the compiled binary.
const SPAWNERS: &[&str] = &["batten(", "batten_as("];

/// `(unannotated, annotated-without-reason)` call sites in `source`.
fn census(source: &str) -> (usize, usize) {
    let lines: Vec<&str> = source.lines().collect();
    let (mut bare, mut reasonless) = (0, 0);
    for (i, line) in lines.iter().enumerate() {
        let code = line.trim_start();
        if code.starts_with("//") {
            continue;
        }
        let calls = SPAWNERS
            .iter()
            .map(|s| {
                code.match_indices(s)
                    .filter(|(at, _)| {
                        // a call, not a definition and not a longer identifier
                        let before = &code[..*at];
                        !before.ends_with("fn ")
                            && !before
                                .chars()
                                .last()
                                .is_some_and(|c| c.is_alphanumeric() || c == '_')
                    })
                    .count()
            })
            .sum::<usize>();
        if calls == 0 {
            continue;
        }
        let above = i.checked_sub(1).map_or("", |j| lines[j].trim());
        match above.strip_prefix(MARKER) {
            Some(reason) if reason.trim().is_empty() => reasonless += calls,
            Some(_) => {}
            None => bare += calls,
        }
    }
    (bare, reasonless)
}

fn tree_census(dir: &Path) -> (usize, usize) {
    let mut total = (0, 0);
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let (b, r) = if path.is_dir() {
            tree_census(&path)
        } else if path.extension().is_some_and(|e| e == "rs") {
            census(&fs::read_to_string(&path).unwrap())
        } else {
            continue;
        };
        total = (total.0 + b, total.1 + r);
    }
    total
}

#[test]
fn an_unannotated_binary_spawn_is_counted_and_a_boundary_one_is_not() {
    let (bare, _) = census("let out = common::batten().arg(\"x\");\n");
    assert_eq!(bare, 1, "an unannotated spawn counts");
    let (bare, reasonless) =
        census("// PROCESS-BOUNDARY: exit code contract\nlet out = batten_as(p);\n");
    assert_eq!(
        (bare, reasonless),
        (0, 0),
        "a reasoned boundary spawn is exempt"
    );
    let (_, reasonless) = census("// PROCESS-BOUNDARY:\nlet out = batten();\n");
    assert_eq!(reasonless, 1, "a marker with no reason exempts nothing");
    let (bare, _) = census("pub(crate) fn batten() -> Batten {\n// common::batten()\n");
    assert_eq!(bare, 0, "definitions and comments are not call sites");
}

#[test]
fn binary_spawn_count_only_ratchets_down() {
    let committed: usize = fs::read_to_string(at_root(BASELINE))
        .expect("the spawn baseline is committed")
        .trim()
        .parse()
        .expect("the spawn baseline is one number");
    let (bare, reasonless) = tree_census(&at_root("crates/batten/tests"));
    assert_eq!(
        reasonless, 0,
        "{reasonless} spawn(s) carry `{MARKER}` with no reason; name the boundary under test"
    );
    assert!(
        bare <= committed,
        "{bare} unannotated binary spawns, {committed} allowed ({BASELINE}): move the new case \
         in-process, or mark a true process-boundary case with `{MARKER} <reason>`"
    );
    assert!(
        bare >= committed,
        "{bare} unannotated binary spawns, below the committed {committed}: lower {BASELINE} \
         to {bare} so the ratchet holds the gain"
    );
}
