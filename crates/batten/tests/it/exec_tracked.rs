//! `batten exec --tracked` over the compiled binary (CLOUD-1991): the
//! `git ls-files -z <spec> | xargs -0 -r <tool>` five task bodies carried in
//! shell, as a flag on the verb that already runs a caller's command.
//!
//! `lint_deno.rs` drives the selection and the `--except` exclusions through a
//! real task's argv; these cases pin the arms that argv never reaches.
//!
// carried: "xargs -r: an empty selection runs nothing and passes" crates/batten/src/lib.rs kind:mechanism crates/batten/tests/it/exec_tracked.rs
// carried: "git ls-files: only TRACKED paths reach the tool, never an untracked one" crates/batten/src/lib.rs kind:mechanism crates/batten/tests/it/exec_tracked.rs

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;
use common::StateHome as _;

use std::path::{Path, PathBuf};
use std::process::Output;

fn repo(name: &str) -> PathBuf {
    let dir = common::scratch(&format!("exec-tracked-{name}"));
    common::init_repo(&dir);
    dir
}

fn exec(dir: &Path, args: &[&str]) -> Output {
    crate::common::in_process()
        .arg("exec")
        .args(args)
        .current_dir(dir)
        .streamed_output()
        .expect("run batten exec")
}

/// The processes whose command line carries `marker`, read from `/proc`.
fn carrying(marker: &str) -> Vec<String> {
    std::fs::read_dir("/proc")
        .expect("read /proc")
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .bytes()
                .all(|b| b.is_ascii_digit())
        })
        .filter(|entry| {
            batten::fsio::stream::source_bytes(entry.path().join("cmdline"))
                .is_ok_and(|line| String::from_utf8_lossy(&line).contains(marker))
        })
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect()
}

/// A CHILD IS NEVER ABANDONED BY AN ERROR (CLOUD-2238).
///
/// The live spool's directory is a regular file here, so opening the spool —
/// after the spawn, before the wait — fails. `exec` used to return that error
/// past a child it never signalled; measured, a supervisor left that way held
/// the landing lock and kept building on a full disk for 1h47m.
///
/// Linux only, decided by `cfg!` so both arms compile everywhere: the survivor
/// census reads `/proc`.
#[test]
fn a_teed_child_is_reaped_when_its_output_cannot_be_written() {
    if cfg!(not(target_os = "linux")) {
        return;
    }
    let dir = repo("reap-on-error");
    let data = common::scratch("exec-reap-on-error-data");
    let captures = data
        .join(env!("CARGO_PKG_NAME"))
        .join(batten::state::derive_repo_name(&dir).expect("derive the repo state segment"))
        .join("captures");
    std::fs::create_dir_all(&captures).expect("create the capture store");
    std::fs::write(captures.join("live"), "not a directory").expect("block the spool");
    // A `$0` no other process carries, so the child's own argv is the marker.
    // It spins on a builtin WHILE THIS TEST PROCESS LIVES (`kill -0` sends
    // nothing), so it needs no clock to run long and cannot outlive the case
    // however the case ends (CLOUD-2789).
    let marker = format!("exec-reap-marker.{}", std::process::id());
    let spin = format!(
        "while kill -0 {} 2>/dev/null; do :; done",
        std::process::id()
    );
    let output = common::batten()
        .args(["exec", "--", "sh", "-c", &spin, &marker])
        .current_dir(&dir)
        .state_dir(&data)
        .streamed_output()
        .expect("run batten exec");
    let survivors = carrying(&marker);
    for pid in &survivors {
        let _ = crate::common::kill(["-9", pid]).status();
    }
    assert_ne!(
        output.status.code(),
        Some(0),
        "the spool could not open, so exec failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        survivors.is_empty(),
        "exec returned its error and left {survivors:?} running"
    );
}

/// A CHILD'S OUTPUT IS KEPT ON THE RUN'S FILESYSTEM (CLOUD-2904 AU31), end to
/// end through `exec` and `capture show`: read back from the filesystem the run
/// carried, and unknown to a run on the host's disk.
#[test]
fn a_childs_output_is_spooled_and_sealed_on_the_runs_filesystem() {
    use batten::fsio::files::FilesAt as _;

    let dir = repo("output-in-memory");
    let files = batten::fsio::memory::Memory::new();
    files
        .create_dir_all_at(&dir)
        .expect("the fixture directory is in the store");
    // The run reads its authority at the relative `./batten.toml` (task 58).
    for at in [dir.join("batten.toml"), PathBuf::from("batten.toml")] {
        files
            .replace_at(at, "version = 1\n")
            .expect("the config is in the store");
    }
    let run = |args: &[&str]| {
        common::run_in_entry(
            &dir,
            args,
            batten::Entry::in_process().with_files(std::sync::Arc::new(files.clone())),
        )
    };
    let ran = run(&["exec", "--", "sh", "-c", "echo spooled in memory"]);
    assert_eq!(Some(ran.code), Some(0), "{}", ran.err);

    // The handle the content has, asked of a store of its own.
    let handle = batten::capture::store(
        &batten::run_cache::ParseCache::off(),
        &batten::fsio::memory::Memory::new(),
        &dir,
        batten::capture::Stream::Stdout,
        b"spooled in memory\n",
    )
    .expect("name the content")
    .handle();
    let shown = run(&["capture", "show", &handle, "--raw"]);
    assert_eq!(Some(shown.code), Some(0), "{}", shown.err);
    assert_eq!(shown.out, "spooled in memory\n");

    let on_disk = common::run_in(&dir, &["capture", "show", &handle, "--raw"]);
    assert_ne!(
        Some(on_disk.code),
        Some(0),
        "the host's disk holds the capture: {}",
        on_disk.out
    );
}

/// `false` as the child: if the verb ran it, the exit is `1`, so a `0` proves
/// the child never started.
#[test]
fn an_empty_selection_runs_nothing_and_passes() {
    let dir = repo("empty");
    let output = exec(&dir, &["--tracked", "*.no-such-extension", "--", "false"]);
    assert_eq!(
        output.status.code(),
        Some(0),
        "nothing tracked matched, so nothing ran: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// The child sees the tracked path and never the untracked one — the property
/// that kept a formatter off a corrupt fixture a suite wrote under `target/`.
#[test]
fn only_tracked_paths_are_appended() {
    let dir = repo("selection");
    common::write(&dir, "kept.toml", "a = 1\n");
    common::write(&dir, "loose.toml", "a = 1\n");
    common::git_in(&dir, &["add", "kept.toml"]);
    let output = exec(&dir, &["--tee", "--tracked", "*.toml", "--", "echo"]);
    assert_eq!(output.status.code(), Some(0));
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(
        said.contains("kept.toml"),
        "the tracked path reached the child: {said}"
    );
    assert!(
        !said.contains("loose.toml"),
        "an untracked path never does: {said}"
    );
}

#[test]
fn an_except_glob_removes_a_tracked_path() {
    let dir = repo("except");
    common::write(&dir, "keep.json", "{}\n");
    common::write(&dir, "fixtures/drop.json", "{}\n");
    common::git_in(&dir, &["add", "-A"]);
    let output = exec(
        &dir,
        &[
            "--tee",
            "--tracked",
            "*.json",
            "--except",
            "fixtures/*",
            "--",
            "echo",
        ],
    );
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(said.contains("keep.json"), "{said}");
    assert!(
        !said.contains("drop.json"),
        "the excluded path is dropped: {said}"
    );
}

#[test]
fn a_magic_pathspec_is_refused_rather_than_read_as_a_literal() {
    let dir = repo("magic");
    let output = exec(&dir, &["--tracked", ":(exclude)src", "--", "true"]);
    assert_eq!(
        output.status.code(),
        Some(batten::exit::ExitCode::Usage.code()),
        "a magic pathspec read as a literal selects nothing and reports clean"
    );
}

#[test]
fn except_without_tracked_is_a_usage_error() {
    let dir = repo("except-alone");
    let output = exec(&dir, &["--except", "*.json", "--", "true"]);
    assert_eq!(
        output.status.code(),
        Some(batten::exit::ExitCode::Usage.code())
    );
}
