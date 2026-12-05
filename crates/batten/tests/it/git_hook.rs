//! Batten as every git hook (CLOUD-2339), driven from Rust.
//!
//! The authored shell body that once stood between git and the gate
//! (`.claude/hooks/git-hook.sh`, CLOUD-476) is retired (CLOUD-2701): every
//! githooks(5) name links to the batten binary, which dispatches on argv[0]
//! through `[hook.git]`. The properties its suite held are held here, on the
//! binary: the gate refuses to re-enter itself (measured as a hung `git
//! commit`, 2026-08-12), a dead marker does not disarm a commit, the link's name
//! picks the row, and the command's exit and output reach git.
//!
//! # Unix only
//!
//! The dispatch is by the name of the symlink git invokes, and the re-entry
//! guard is a pid's liveness. Neither exists on Windows.

#![cfg(unix)]
// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

// CLOUD-1268's fifth arm. The records below are history: their subject, the
// shell body, is deleted, and each property they name is held by a dispatch
// case below on the binary itself.
//
// ported: tests/git-hook.bats subject:.claude/hooks/git-hook.sh crates/batten/tests/it/git_hook.rs
// ported: "git-hook.bats::the hook body is executable and checked in" crates/batten/tests/it/git_hook.rs subject:.claude/hooks/git-hook.sh
// ported: "git-hook.bats::hk is resolved through mise, never bare — the failure that blocked installing a hook at all" crates/batten/tests/it/git_hook.rs subject:.claude/hooks/git-hook.sh
// ported: "git-hook.bats::probe mode asks the runner, and does NOT run the gate" crates/batten/tests/it/git_hook.rs subject:.claude/hooks/git-hook.sh
// ported: "git-hook.bats::a live gate marker is refused with exit 9, and spends nothing" crates/batten/tests/it/git_hook.rs subject:.claude/hooks/git-hook.sh
// ported: "git-hook.bats::a DEAD gate marker does not refuse — a stale marker must not disarm a real commit" crates/batten/tests/it/git_hook.rs subject:.claude/hooks/git-hook.sh
// ported: "git-hook.bats::the gate run exports a LIVE pid as the marker" crates/batten/tests/it/git_hook.rs subject:.claude/hooks/git-hook.sh
// ported: "git-hook.bats::the hook dispatches on the name it is invoked as" crates/batten/tests/it/git_hook.rs subject:.claude/hooks/git-hook.sh
// ported: "git-hook.bats::the hook disables the slow profile, which is what makes a commit fast" crates/batten/tests/it/git_hook.rs subject:.claude/hooks/git-hook.sh
// ported: "git-hook.bats::the gate's exit status is the hook's" crates/batten/tests/it/git_hook.rs subject:.claude/hooks/git-hook.sh

use crate::common;
use batten::capture::StreamedChild as _;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Output;

/// A pid that is certainly not live: the process that owned it has exited and
/// been reaped.
fn dead_pid() -> String {
    #[expect(
        clippy::disallowed_types,
        reason = "stays — CLOUD-843: a pid known to be dead is minted by letting a process exit, which is the retired suite's `bash -c 'echo $$'` without the shell"
    )]
    let mut child = std::process::Command::new("true")
        .spawn()
        .expect("spawn a short-lived process");
    let pid = child.id();
    child.wait().expect("reap it");
    pid.to_string()
}

// ---------------------------------------------------------------------------
// The binary as the hook (CLOUD-2339)
// ---------------------------------------------------------------------------
//
// `batten wiring gate` with no body links every githooks(5) name to the
// binary, which dispatches on argv[0] through `[hook.git]`. These cases run
// the built binary through a link named like the hook, exactly as git does,
// against a recorder the row names: what it logs is what git's hook received.

/// A repository whose `[hook.git]` rows run a recorder, which logs its
/// arguments, whether the exported marker is a live pid, and its stdin.
struct Dispatch {
    dir: PathBuf,
    log: PathBuf,
}

impl Dispatch {
    fn new(case: &str, rows: &[(&str, &str)]) -> Self {
        let dir = common::scratch(&format!("git-dispatch-{case}"));
        let log = dir.join("recorded");
        let recorder = dir.join("record");
        fs::write(
            &recorder,
            format!(
                "#!/bin/sh\n\
                 if [ -n \"${{BATTEN_GATE_PID:-}}\" ] && kill -0 \"$BATTEN_GATE_PID\" 2>/dev/null; then m=alive; else m=dead; fi\n\
                 printf '%s|%s|%s\\n' \"$*\" \"$m\" \"$(cat)\" >>'{}'\n",
                log.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&recorder, fs::Permissions::from_mode(0o755)).unwrap();
        let program = serde_json::to_string(recorder.to_str().unwrap()).unwrap();
        let mut declared = String::new();
        for (name, tag) in rows {
            use std::fmt::Write as _;
            writeln!(declared, "{name} = [{program}, \"{tag}\"]").unwrap();
        }
        common::write(
            &dir,
            "batten.toml",
            &format!("version = 1\n\n[hook.git]\n{declared}"),
        );
        common::init_repo(&dir);
        Self { dir, log }
    }

    /// Run the binary through a link named `hook`, with `args`, `stdin`, and
    /// `marker` as the inherited `BATTEN_GATE_PID`.
    fn run(&self, hook: &str, args: &[&str], stdin: &str, marker: Option<&str>) -> Output {
        use std::io::Write as _;
        let links = self.dir.join("links");
        fs::create_dir_all(&links).unwrap();
        let link = links.join(hook);
        let _ = fs::remove_file(&link);
        std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_batten"), &link).unwrap();
        #[expect(
            clippy::disallowed_types,
            reason = "stays — CLOUD-2339: git runs a hook as a program named for it, so the dispatch is only observable through a spawn of the link"
        )]
        let mut command = std::process::Command::new(&link);
        command
            .args(args)
            .current_dir(&self.dir)
            .env_remove("BATTEN_GATE_PID")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        if let Some(marker) = marker {
            command.env("BATTEN_GATE_PID", marker);
        }
        let mut child = command.spawn().expect("the link runs");
        child
            .stdin
            .take()
            .unwrap()
            .write_all(stdin.as_bytes())
            .unwrap();
        child.streamed_wait().expect("the link exits")
    }

    fn recorded(&self) -> String {
        fs::read_to_string(&self.log).unwrap_or_default()
    }
}

#[test]
fn a_live_gate_marker_is_refused_as_hook_reentry() {
    let fixture = Dispatch::new("live", &[("pre-commit", "pc")]);
    let live = std::process::id().to_string();
    let output = fixture.run("pre-commit", &[], "", Some(&live));
    assert_ne!(output.status.code(), Some(0));
    assert!(
        common::stderr(&output).contains("hook-reentry-refused"),
        "{}",
        common::stderr(&output)
    );
    assert_eq!(fixture.recorded(), "", "a refused re-entry spends nothing");
}

#[test]
fn a_dead_gate_marker_does_not_refuse_the_binary() {
    let fixture = Dispatch::new("dead", &[("pre-commit", "pc")]);
    let output = fixture.run("pre-commit", &[], "", Some(&dead_pid()));
    assert_eq!(output.status.code(), Some(0), "{}", common::stderr(&output));
    assert_eq!(
        fixture.recorded(),
        "pc|alive|\n",
        "the gate ran, exporting a LIVE marker"
    );
}

#[test]
fn the_link_invoked_as_commit_msg_runs_the_commit_msg_row() {
    let fixture = Dispatch::new("commit-msg", &[("pre-commit", "pc"), ("commit-msg", "cm")]);
    let output = fixture.run("commit-msg", &[".git/COMMIT_EDITMSG"], "", None);
    assert_eq!(output.status.code(), Some(0), "{}", common::stderr(&output));
    assert_eq!(fixture.recorded(), "cm .git/COMMIT_EDITMSG|alive|\n");
}

#[test]
fn a_declared_pre_push_receives_gits_arguments_and_stdin() {
    let fixture = Dispatch::new("pre-push", &[("pre-push", "pp")]);
    let refs = "refs/heads/main 1111 refs/heads/main 0000";
    let output = fixture.run(
        "pre-push",
        &["origin", "https://example.invalid/r"],
        refs,
        None,
    );
    assert_eq!(output.status.code(), Some(0), "{}", common::stderr(&output));
    assert_eq!(
        fixture.recorded(),
        format!("pp origin https://example.invalid/r|alive|{refs}\n")
    );
}

/// Fails by: a failing hook command's own words stored and never shown, so
/// the person committing sees only that it failed, not why (CLOUD-2284).
#[test]
fn a_failing_hook_commands_output_reaches_the_caller() {
    let fixture = Dispatch::new("failing", &[]);
    common::write(
        &fixture.dir,
        "batten.toml",
        "version = 1\n\n[hook.git]\npre-commit = [\"sh\", \"-c\", \"echo why-it-failed >&2; exit 3\"]\n",
    );
    let output = fixture.run("pre-commit", &[], "", None);
    assert_ne!(output.status.code(), Some(0));
    let said = common::stderr(&output);
    assert!(said.contains("why-it-failed"), "{said}");
    assert!(said.contains("hook-command-failed"), "{said}");
}

/// Fails by: an undeclared hook refusing because the config will not resolve.
/// Measured 5 Dec: a rebase across a pin bump checked out a tree pinning the
/// engine being replaced, and `reference-transaction` aborted every ref update.
/// A declared hook keeps the refusal.
#[test]
fn an_unloadable_config_refuses_only_a_declared_hook() {
    let fixture = Dispatch::new("unloadable", &[]);
    common::write(
        &fixture.dir,
        "batten.toml",
        "version = 1\nunknown_top_level_key = 1\n\n[hook.git]\npre-commit = [\"true\"]\n",
    );
    let undeclared = fixture.run("reference-transaction", &["prepared"], "", None);
    assert_eq!(
        undeclared.status.code(),
        Some(0),
        "{}",
        common::stderr(&undeclared)
    );
    let declared = fixture.run("pre-commit", &[], "", None);
    assert_eq!(
        declared.status.code(),
        Some(1),
        "{}",
        common::stderr(&declared)
    );
    assert!(common::stderr(&declared).contains("hook-config-unloadable"));
}

/// Fails by: the in-process run parsing the PROCESS's argv (`pre-push origin
/// x`, git's) instead of the declared one, which refused `origin` as a verb.
#[test]
fn a_declared_batten_argv_runs_in_process_and_parses_its_own_words() {
    let fixture = Dispatch::new("in-process", &[]);
    common::write(
        &fixture.dir,
        "batten.toml",
        "version = 1\n\n[hook.git]\npre-push = [\"batten\", \"--version\"]\n",
    );
    let output = fixture.run("pre-push", &["origin", "x"], "", None);
    assert_eq!(output.status.code(), Some(0), "{}", common::stderr(&output));
    assert!(
        common::stdout(&output).starts_with("batten "),
        "{}",
        common::stdout(&output)
    );
}

/// Fails by: an in-process run's refusal reaching git as the verb's own code
/// rather than the hook contract's `2` and its `hook-command-failed` line.
#[test]
fn an_in_process_batten_argv_that_refuses_is_hook_command_failed() {
    let fixture = Dispatch::new("in-process-refused", &[]);
    common::write(
        &fixture.dir,
        "batten.toml",
        "version = 1\n\n[hook.git]\npre-commit = [\"batten\", \"no-such-verb\"]\n",
    );
    let output = fixture.run("pre-commit", &[], "", None);
    assert_eq!(output.status.code(), Some(2), "{}", common::stderr(&output));
    assert!(common::stderr(&output).contains("hook-command-failed"));
}

#[test]
fn an_undeclared_hook_name_exits_zero_and_runs_nothing() {
    let fixture = Dispatch::new("undeclared", &[("pre-commit", "pc")]);
    let output = fixture.run("post-checkout", &["a", "b", "1"], "", None);
    assert_eq!(output.status.code(), Some(0), "{}", common::stderr(&output));
    assert_eq!(fixture.recorded(), "");
}

#[test]
fn an_unknown_hook_git_key_refuses_the_config() {
    let fixture = Dispatch::new("unknown-key", &[("pre-comit", "typo")]);
    let output = common::batten()
        .current_dir(&fixture.dir)
        .arg("check")
        .streamed_output()
        .expect("the binary runs");
    assert_eq!(output.status.code(), Some(1));
    assert!(
        common::stderr(&output).contains("pre-comit"),
        "{}",
        common::stderr(&output)
    );
}
