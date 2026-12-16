//! `batten engine tools-outdated` (CLOUD-2980): `[tools]` against each tool's
//! latest release, read from `mise outdated --bump --local --json`.
//!
//! Every case drives the compiled binary with a `mise` stand-in on `PATH` whose
//! stdout, stderr and exit code the case controls, because what is under test is
//! the reading of mise's answer, never mise's own lookup.
//!
//! The cases sit outside the repository (`scratch_outside_tree`): the verb reads
//! no repository, and a fixture under `target/` would fall through to this one.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]
// REQUIRED RATHER THAN CHOSEN, for `engine_update.rs`'s reason: every case
// stands a `#!/bin/sh` program and marks it executable through
// `std::os::unix::fs::PermissionsExt`, a symbol the Windows target lacks.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use crate::common;

/// A case's directory with a `bin/` holding a `mise` that prints `stdout`, then
/// `stderr` on its own stream, and exits `code`.
fn with_mise(case: &str, stdout: &str, stderr: &str, code: i32) -> PathBuf {
    let dir = common::scratch_outside_tree("tools-outdated", case);
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let script =
        format!("#!/bin/sh\nprintf '%s' '{stdout}'\nprintf '%s\\n' '{stderr}' >&2\nexit {code}\n");
    let mise = bin.join("mise");
    std::fs::write(&mise, script).unwrap();
    std::fs::set_permissions(&mise, std::fs::Permissions::from_mode(0o755)).unwrap();
    dir
}

/// A case's directory whose `bin/` holds no `mise` at all.
fn without_mise(case: &str) -> PathBuf {
    let dir = common::scratch_outside_tree("tools-outdated", case);
    std::fs::create_dir_all(dir.join("bin")).unwrap();
    dir
}

/// Run the verb in `dir` with `dir/bin` and the system's directories as `PATH`,
/// never the caller's: a real mise there would answer instead of the stand-in.
fn tools_outdated(dir: &Path, held: Option<&str>) -> (i32, String) {
    let path = std::env::join_paths([
        dir.join("bin"),
        PathBuf::from("/usr/bin"),
        PathBuf::from("/bin"),
    ])
    .unwrap();
    let mut args = vec!["engine", "tools-outdated"];
    if let Some(held) = held {
        args.extend(["--held", held]);
    }
    let output = crate::common::in_process()
        .args(&args)
        .current_dir(dir)
        .env("PATH", path)
        .streamed_output()
        .expect("run the binary");
    (
        output.status.code().expect("an exit code"),
        String::from_utf8_lossy(&output.stdout)
            .trim_end()
            .to_owned(),
    )
}

const HK_BEHIND: &str = r#"{"hk":{"name":"hk","current":"1.56.1","bump":"2.15.0"}}"#;

#[test]
fn a_tool_behind_and_not_held_exits_two() {
    let dir = with_mise("behind", HK_BEHIND, "", 0);
    let (code, out) = tools_outdated(&dir, None);
    assert_eq!(code, 2, "{out}");
    assert_eq!(out, "behind=1 hk unlooked=0");
}

#[test]
fn the_same_tool_held_exits_zero() {
    let dir = with_mise("held", HK_BEHIND, "", 0);
    let (code, out) = tools_outdated(&dir, Some(" hk "));
    assert_eq!(code, 0, "{out}");
    assert_eq!(out, "behind=0 unlooked=0");
}

#[test]
fn an_empty_held_list_holds_nothing() {
    let dir = with_mise("empty-held", HK_BEHIND, "", 0);
    let (code, out) = tools_outdated(&dir, Some(""));
    assert_eq!(code, 2, "{out}");
}

#[test]
fn a_failed_lookup_exits_three() {
    let dir = with_mise(
        "unlooked",
        "{}",
        "mise ERROR Error getting latest version for aqua:x/y: HTTP 403",
        0,
    );
    let (code, out) = tools_outdated(&dir, None);
    assert_eq!(code, 3, "{out}");
    assert_eq!(out, "behind=0 unlooked=1 aqua:x/y");
}

#[test]
fn output_that_is_not_json_exits_three() {
    let dir = with_mise("not-json", "not json", "", 0);
    let (code, out) = tools_outdated(&dir, None);
    assert_eq!(code, 3, "{out}");
}

#[test]
fn mise_exiting_non_zero_exits_three() {
    let dir = with_mise("non-zero", HK_BEHIND, "", 1);
    let (code, out) = tools_outdated(&dir, None);
    assert_eq!(code, 3, "{out}");
}

#[test]
fn mise_failing_to_spawn_exits_three() {
    let dir = without_mise("no-mise");
    let (code, out) = tools_outdated(&dir, None);
    assert_eq!(code, 3, "{out}");
}

#[test]
fn behind_outranks_unlooked() {
    let dir = with_mise(
        "both",
        HK_BEHIND,
        "mise ERROR Error getting latest version for aqua:x/y: HTTP 403",
        0,
    );
    let (code, out) = tools_outdated(&dir, None);
    assert_eq!(code, 2, "{out}");
    assert_eq!(out, "behind=1 hk unlooked=1 aqua:x/y");
}

#[test]
fn a_held_name_is_dropped_from_the_unlooked_set() {
    let dir = with_mise(
        "held-unlooked",
        "{}",
        "mise ERROR Error getting latest version for http:samply: no versions",
        0,
    );
    let (code, out) = tools_outdated(&dir, Some("http:samply"));
    assert_eq!(code, 0, "{out}");
}
