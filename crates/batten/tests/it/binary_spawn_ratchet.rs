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
///
/// ONE PASS PER PATTERN OVER THE WHOLE TEXT (CLOUD-2904's trophy). The suite is
/// 11.7 MB of source; walking it line by line put this case past 10 ms in the
/// unoptimized test build. Only a hit pays for finding its own line and the
/// line above it.
fn census(source: &str) -> (usize, usize) {
    // The dependency's search runs at opt-level 2 (`[profile.dev.package."*"]`);
    // this crate's own code does not, which is where the time went.
    static CALL: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        let alternatives: Vec<String> = SPAWNERS.iter().map(|s| regex::escape(s)).collect();
        regex::Regex::new(&alternatives.join("|")).expect("the spawner pattern compiles")
    });
    let (mut bare, mut reasonless) = (0, 0);
    {
        for hit in CALL.find_iter(source) {
            let at = hit.start();
            let line_start = source[..at].rfind('\n').map_or(0, |n| n + 1);
            let before = &source[line_start..at];
            let code = before.trim_start();
            // a comment, a definition, or a longer identifier is not a call
            if code.starts_with("//")
                || before.ends_with("fn ")
                || before
                    .chars()
                    .last()
                    .is_some_and(|c| c.is_alphanumeric() || c == '_')
            {
                continue;
            }
            let above = source[..line_start.saturating_sub(1)]
                .rsplit('\n')
                .next()
                .unwrap_or("")
                .trim();
            let above = if line_start == 0 { "" } else { above };
            match above.strip_prefix(MARKER) {
                Some(reason) if reason.trim().is_empty() => reasonless += 1,
                Some(_) => {}
                None => bare += 1,
            }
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

/// Sentences that once told an author to test behaviour through the binary.
const LICENSES: &[&str] = &[
    "Prefer adding here over unit tests",
    "Prefer end-to-end tests over the",
    "over the **compiled binary** is the tier",
    "Assert it in the second tier over the compiled binary",
    "the subject of an end-to-end test is the compiled binary",
];

fn prose_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            prose_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "md") {
            out.push(path);
        }
    }
}

#[test]
fn no_prose_licenses_a_binary_spawn() {
    let mut files = vec![at_root("AGENTS.md")];
    for dir in ["rules", ".serena/memories", "skills", ".claude/skills"] {
        prose_files(&at_root(dir), &mut files);
    }
    let mut hits = Vec::new();
    for file in &files {
        let text = fs::read_to_string(file).unwrap();
        for phrase in LICENSES {
            if text.contains(phrase) {
                hits.push(format!("{}: {phrase}", file.display()));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "prose licenses testing behaviour through the binary; the trophy is in-process, \
         with the binary only at a `{MARKER}` site:\n{}",
        hits.join("\n")
    );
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
