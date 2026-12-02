//! End-to-end cases for `[lap_ceiling]` (CLOUD-2993): a ceiling may be lowered
//! against the base ref and never raised, decided by `batten config lint
//! --config-from <base>`, the comparison `gate:config-lint` runs in verify.

use std::path::{Path, PathBuf};
use std::process::Output;

use crate::common::{self, Fixture, stderr, stdout};

const BASE: &str = "version = 1\n\n[lap_ceiling.c]\nsteps = 1\n";

/// A pull request: `base` committed and pinned as `origin/main`, then `working`
/// committed on top.
fn pr(name: &str, base: &str, working: &str) -> PathBuf {
    let dir = Fixture::new(name)
        .config(base)
        .git()
        .undeclared_trunk()
        .base_commit()
        .config(working)
        .build();
    common::git_in(&dir, &["add", "-A"]);
    common::git_in(
        &dir,
        &["commit", "-q", "--allow-empty", "-m", "the pull request"],
    );
    dir
}

fn lint(dir: &Path, extra: &[&str]) -> Output {
    let mut args = vec!["config", "lint"];
    args.extend_from_slice(extra);
    common::run(dir, &args)
}

/// Fails by: a raise that passes, a lowering or a new table refused, or an
/// unreadable base read as a verdict rather than as bad input.
#[test]
fn a_ceiling_cannot_be_raised() {
    let raised = pr(
        "lap-ceiling-raised",
        BASE,
        &BASE.replace("steps = 1", "steps = 2"),
    );
    let out = lint(&raised, &["--config-from", "origin/main"]);
    assert_eq!(out.status.code(), Some(2), "{}", stdout(&out));
    let text = stdout(&out);
    assert!(
        text.lines()
            .any(|line| line.contains("lap-ceiling-raised") && line.contains("lap_ceiling.c.steps")),
        "{text}"
    );

    let lowered = pr(
        "lap-ceiling-lowered",
        BASE,
        &BASE.replace("steps = 1", "steps = 0"),
    );
    let out = lint(&lowered, &["--config-from", "origin/main"]);
    assert_eq!(out.status.code(), Some(0), "{}", stdout(&out));

    let introduced = pr("lap-ceiling-introduced", "version = 1\n", BASE);
    let out = lint(&introduced, &["--config-from", "origin/main"]);
    assert_eq!(out.status.code(), Some(0), "{}", stdout(&out));

    let out = lint(&raised, &["--config-from", "origin/nonexistent"]);
    assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
}

/// Fails by: the pointer line missing, printed without a table, or the exit
/// code moved by the table's presence.
#[test]
fn no_base_prints_its_pointer_and_compares_nothing() {
    let with = Fixture::new("lap-ceiling-no-base")
        .config(BASE)
        .git()
        .build();
    let without = Fixture::new("lap-ceiling-no-base-plain")
        .config("version = 1\n")
        .git()
        .build();
    let declared = lint(&with, &[]);
    let plain = lint(&without, &[]);
    assert_eq!(stderr(&declared), "lap ceiling: no base to compare\n");
    assert!(
        !stderr(&plain).contains("lap ceiling"),
        "{}",
        stderr(&plain)
    );
    assert_eq!(declared.status.code(), plain.status.code());
}
