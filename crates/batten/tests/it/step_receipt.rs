//! `batten step` — per-step receipts keyed by input content (CLOUD-424), over the
//! compiled binary, with a tool and the step's commands stubbed first on `PATH`
//! so every component of the key is a lever one case pulls alone.
//!
//! # RETIREMENT LEDGER — what `shell retire partial` reads
//!
//! Twice ported. CLOUD-1752 moved `mise-tasks/step-receipt.sh` and its bats suite
//! into `[tasks.step-receipt]`; CLOUD-843 retires that body onto the `batten step`
//! verb (`crates/batten/src/step.rs`), and this tier moves with it from the task's
//! bash onto the binary. What changed for every case, stated once:
//!
//! * the step table is `[[step]]` rows in the fixture's committed `batten.toml`,
//!   where the task's `BATTEN_STEP_SPECS`/`BATTEN_STEP_TOOLS` overrides were the
//!   lever — a caller naming its own inputs could key a receipt to files the step
//!   never read, so the override did not survive, and the verb's own
//!   `--config-in`/`--config-from` do not reach the table either;
//! * the task body's key component (`mise tasks info`) is a declared TOOL argv
//!   whose stdout is keyed, and under `step run` the command's own argv is keyed;
//! * a `record` refusal is exit 2 (a statement about the tree, `EXITS_VERDICT`)
//!   where the task's was exit 1.
//!
//! The ledger below is the retired suite's cases. The cases after it that no arm
//! names are new with the verb, which reads a config the task never did: the
//! table is the keyed tree's own whatever `--config-in` names, an edited row is a
//! miss, and an authority that will not load runs the step (CLOUD-843 review).
//!
// ported: mise-tasks/step-receipt.sh subject:mise.toml crates/batten/tests/it/step_receipt.rs
// ported: tests/step-receipt.bats subject:mise.toml crates/batten/tests/it/step_receipt.rs
// carried: "[tasks.step-receipt]" crates/batten/src/step.rs batten.toml kind:verb crates/batten/tests/it/step_receipt.rs runs:batten+step
// carried: "no receipt: the step runs" crates/batten/src/step.rs kind:verb
// carried: "identical inputs, command and tools hit" crates/batten/src/step.rs kind:verb
// carried: "a changed input file misses" crates/batten/src/step.rs kind:verb
// changed: "a changed command misses" crates/batten/src/step.rs kind:verb the command is the argv `step run` is handed, keyed directly, where the task keyed the `mise tasks info` body of the task that called it
// carried: "a changed tool version misses" crates/batten/src/step.rs kind:verb
// carried: "a changed argument misses — a receipt for one target must not answer for another" crates/batten/src/step.rs kind:verb
// changed: "a file task's bytes are key material" crates/batten/src/step.rs kind:verb a task's declaration reaches the key as a declared tool argv's stdout; the case keys a file's bytes through a stub tool that prints them
// carried: "a tool that cannot answer is no key, and no key runs the step" crates/batten/src/step.rs kind:verb
// changed: "a spec that resolves to nothing runs the step" crates/batten/src/step.rs kind:verb the spec is a `[[step]]` row's `inputs`, not `BATTEN_STEP_SPECS`
// carried: "a deleted input runs the step" crates/batten/src/step.rs kind:verb
// carried: "unstaged divergence is no key — the index is what the key hashes, so the worktree must agree with it" crates/batten/src/step.rs kind:verb
// changed: "an untracked file inside the specs is no key" crates/batten/src/step.rs kind:verb the whole-tree spec is a row declaring `.`
// changed: "an unknown step with no override always runs" crates/batten/src/step.rs kind:verb there is no override to withhold; an undeclared step is the whole case
// changed: "a corrupted receipt store runs everything and records nothing — never skips" crates/batten/src/step.rs kind:verb the record's refusal is exit 2
// changed: "a record with no paired check refuses" crates/batten/src/step.rs kind:verb exit 2 rather than 1
// changed: "inputs changing while the step ran refuse the record — no receipt may attest bytes the run never judged" crates/batten/src/step.rs kind:verb exit 2 rather than 1
// carried: "under CI the cache neither hits nor records — CI's job is to confirm independently" crates/batten/src/step.rs kind:verb
// carried: "the bypass behaves like CI, so a measurement can see the uncached cost" crates/batten/src/step.rs kind:verb
// carried: "one receipt per step: a new pass prunes the old key" crates/batten/src/step.rs kind:verb
// carried: "the receipt is pointer-only: a timestamp and a key, never input content" crates/batten/src/step.rs kind:verb
// carried: "CLOUD-498: a miss is exit 1 and says so in words, with no failure-shaped line" crates/batten/src/step.rs kind:verb
// carried: "two concurrent runs of one step both record" crates/batten/src/step.rs kind:verb
// carried: "a hit beside a running twin does not strand its record" crates/batten/src/step.rs kind:verb

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::path::{Path, PathBuf};
use std::process::Output;

/// A tool whose answer the case controls or breaks.
const TOOL: &str = "#!/bin/sh\nif [ -n \"${STUB_TOOL_FAIL:-}\" ]; then exit 9; fi\necho \"${STUB_TOOL:-tool-1.0}\"\n";

/// A tool printing a declaration file's bytes, as `mise tasks info` prints a task.
const DECL: &str = "#!/bin/sh\ncat \"$1\"\n";

/// A step command that leaves a mark each time it RUNS, so a hit is observable.
const OK: &str = "#!/bin/sh\necho ran >>bin/ran.log\n";

/// A step command that fails with the code the case chooses.
const FAIL: &str = "#!/bin/sh\necho 'stub failure detail' >&2\nexit \"${STUB_CODE:-2}\"\n";

/// A step command that leaves a mark each time it RUNS and exits with the code
/// the case chooses, so a failure answered from its receipt is observable.
const RED: &str =
    "#!/bin/sh\necho ran >>bin/red.log\necho 'red detail' >&2\nexit \"${STUB_CODE:-0}\"\n";

/// A stand-in for the engine itself, named `batten` (CLOUD-3033): it leaves a
/// mark each time it runs and exits with the code the case chooses.
const ENGINE: &str = "#!/bin/sh\necho ran >>bin/engine.log\nexit \"${STUB_CODE:-0}\"\n";

/// A step command that PASSES after leaving the committed authority unloadable,
/// so the record after it cannot recompute the key.
const BREAK: &str = "#!/bin/sh\necho ran >>bin/ran.log\nprintf 'version = [\\n' >batten.toml\n";

/// A `cargo` standing in for nextest: it logs the `run` argv it was handed, so
/// a case can see whether the journal's `--config-file` was added to it. The
/// suite's archive build and its `binaries-only` list (CLOUD-2995) answer an
/// empty suite and are not logged.
/// `nextest archive` writes the file its `--archive-file` names: the archive is
/// built aside and renamed into place (CLOUD-2907).
const CARGO: &str = "#!/bin/sh\ncase \"$1 $2\" in\n'nextest archive') echo x >>bin/archive.log; while [ $# -gt 0 ]; do [ \"$1\" = --archive-file ] && : >\"$2\"; shift; done; exit 0 ;;\n'nextest list') echo '{\"rust-binaries\":{}}'; exit 0 ;;\nesac\necho \"$@\" >>bin/cargo.log\n";

/// A tool that leaves a mark each time it is SPAWNED, so a key computed is
/// observable apart from a command run (CLOUD-2972).
const COUNTED: &str = "#!/bin/sh\necho x >>bin/tool.log\necho counted-1\n";

/// A committed authority that will not parse.
const UNLOADABLE: &str = "version = [\n";

/// The declaration that passes the fixture's own variables to a unit unkeyed
/// (C6b): matched by a pattern, so the unit receives them; excluded, so no key
/// holds them. The stubs' exit code must not key (a red replays across a
/// changed code), and the marker paths are scratch, not inputs. The rows in
/// [`TABLE`] spell the same line.
const STUB_CODE_PASSED: [&str; 19] = [
    "batten",
    "step",
    "env",
    "--exclude",
    "STUB_CODE",
    "--exclude",
    "MARK",
    "--exclude",
    "TICK",
    "--exclude",
    "FIRST",
    "--exclude",
    "SEEN",
    "--",
    "STUB_CODE",
    "MARK",
    "TICK",
    "FIRST",
    "SEEN",
];

/// The fixture's committed step table.
const TABLE: &str = r#"version = 1

[[step]]
id = "mystep"
inputs = ["input.txt"]
tools = [["toolv"], ["batten", "step", "env", "--exclude", "STUB_CODE", "--exclude", "MARK", "--exclude", "TICK", "--exclude", "FIRST", "--exclude", "SEEN", "--", "STUB_CODE", "MARK", "TICK", "FIRST", "SEEN"]]

[[step]]
id = "whole"
inputs = ["."]
tools = [["toolv"]]

[[step]]
id = "empty"
inputs = ["absent-*.txt"]
tools = [["toolv"]]

[[step]]
id = "declared"
inputs = ["input.txt"]
tools = [["toolv"], ["decl", "bin/taskfile"]]

[[step]]
id = "traced"
inputs = ["input.txt"]
tools = [["toolv"], ["batten", "step", "env", "--exclude", "STUB_CODE", "--exclude", "MARK", "--exclude", "TICK", "--exclude", "FIRST", "--exclude", "SEEN", "--", "STUB_CODE", "MARK", "TICK", "FIRST", "SEEN"]]

[[step]]
id = "based"
inputs = ["input.txt"]
tools = [["toolv"], ["batten", "step", "base", "--", "src"]]

[[step]]
id = "based-by-commit"
inputs = ["input.txt"]
tools = [["toolv"], ["git", "merge-base", "HEAD", "trunk"]]

[[step]]
id = "journaled"
inputs = ["input.txt"]
tools = [["toolv"]]
journal = "nextest"

[[step]]
id = "untraced"
inputs = ["input.txt"]
tools = [["toolv"], ["batten", "step", "untraced"]]

[[step]]
id = "own"
inputs = ["input.txt"]
tools = [["toolv"], ["batten", "step", "untraced"]]
run = ["ok"]

[[step]]
id = "envd"
inputs = ["input.txt"]
tools = [["toolv"], ["batten", "step", "untraced"]]
run = ["sh", "-c", "echo \"$1\" >>bin/env.log", "sh", "pre-${STUB_VAR}-post"]

[[step]]
id = "files"
inputs = ["*.txt"]
tools = [["toolv"], ["batten", "step", "untraced"]]
run = ["sh", "-c", "echo \"$@\" >>bin/files.log", "sh", "${FILES}"]

[[step]]
id = "atcommit"
inputs = ["input.txt"]
tools = [["counted"], ["batten", "step", "untraced"], ["batten", "step", "at-commit"], ["batten", "step", "env", "--exclude", "STUB_CODE", "--exclude", "MARK", "--exclude", "TICK", "--exclude", "FIRST", "--exclude", "SEEN", "--", "STUB_CODE", "MARK", "TICK", "FIRST", "SEEN"]]

[[step]]
id = "atread"
inputs = ["."]
tools = [["counted"], ["batten", "step", "at-commit"]]

[[step]]
id = "unmarked"
inputs = ["input.txt"]
tools = [["counted"], ["batten", "step", "untraced"]]

[[step]]
id = "nofiles"
inputs = ["*.zzz"]
tools = [["toolv"], ["batten", "step", "untraced"]]
run = ["sh", "-c", "touch marker", "sh", "${FILES}"]

[[step]]
id = "replayer"
inputs = ["input.txt", "probe.rec"]
tools = [["toolv"], ["batten", "step", "untraced"]]
replays = "evaluator-io-probe"
run = ["install", "-D", "probe.rec", ".git/batten-receipts/evaluator-io-probe.${STUB_BRANCH}"]
"#;

/// Where the keyed family keeps its records.
const STORE: &str = ".git/batten-records";

pub(crate) struct Repo {
    pub(crate) dir: PathBuf,
}

impl Repo {
    pub(crate) fn new(name: &str) -> Self {
        let dir = common::scratch(&format!("step-receipt-{name}"));
        for (file, body) in [
            ("bin/toolv", TOOL),
            ("bin/decl", DECL),
            ("bin/ok", OK),
            ("bin/fail", FAIL),
            ("bin/red", RED),
            ("bin/break", BREAK),
            ("bin/cargo", CARGO),
            ("bin/counted", COUNTED),
            ("bin/batten", ENGINE),
        ] {
            common::write(&dir, file, body);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt as _;
                std::fs::set_permissions(dir.join(file), std::fs::Permissions::from_mode(0o755))
                    .expect("chmod");
            }
        }
        common::write(&dir, "bin/taskfile", "body bytes v1\n");
        common::write(&dir, "input.txt", "one\n");
        common::write(&dir, ".gitignore", "bin/\n");
        common::write(&dir, "batten.toml", TABLE);
        common::init_repo(&dir);
        crate::common::commit_all(&dir, "init");
        Self { dir }
    }

    /// `batten <args>` in the fixture, its `bin/` first on `PATH`, the cache on.
    pub(crate) fn batten(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
        let inherited =
            std::ffi::OsString::from(batten_ambient::host::var("PATH").unwrap_or_default());
        let path = std::env::join_paths(
            std::iter::once(self.dir.join("bin")).chain(std::env::split_paths(&inherited)),
        )
        .expect("a joinable PATH");
        let mut command = common::batten();
        command
            .args(args)
            .current_dir(&self.dir)
            .env("PATH", path)
            .env_remove("CI")
            .env_remove("BATTEN_STEP_RECEIPT_BYPASS")
            .env_remove("BATTEN_TASK_PID");
        for (name, value) in env {
            command.env(name, value);
        }
        command.streamed_output().expect("run batten")
    }

    /// `step check`, asserting the exit-0 contract and returning the first word.
    pub(crate) fn check_with(&self, step: &[&str], env: &[(&str, &str)]) -> String {
        let args: Vec<&str> = ["step", "check"].iter().chain(step).copied().collect();
        let out = self.batten(&args, env);
        assert_eq!(
            out.status.code(),
            Some(0),
            "a check always exits 0: {}{}",
            common::stdout(&out),
            common::stderr(&out)
        );
        common::stdout(&out)
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_owned()
    }

    pub(crate) fn check(&self, step: &[&str]) -> String {
        self.check_with(step, &[])
    }

    fn record_with(&self, step: &[&str], env: &[(&str, &str)]) -> Output {
        let args: Vec<&str> = ["step", "record"].iter().chain(step).copied().collect();
        self.batten(&args, env)
    }

    pub(crate) fn record(&self, step: &[&str]) -> Option<i32> {
        self.record_with(step, &[]).status.code()
    }

    /// `step run <step> -- <command>`.
    pub(crate) fn run_step(&self, step: &[&str], command: &[&str], env: &[(&str, &str)]) -> Output {
        let args: Vec<&str> = ["step", "run"]
            .iter()
            .chain(step)
            .chain(["--"].iter())
            .chain(command)
            .copied()
            .collect();
        self.batten(&args, env)
    }

    /// One full pass: a miss, the run's stand-in, and the record.
    pub(crate) fn pass_once(&self) {
        assert_eq!(self.check(&["mystep"]), "miss");
        assert_eq!(self.record(&["mystep"]), Some(0));
    }

    /// Every receipt body, from the unit store's `step` table (CLOUD-2979),
    /// in key order.
    pub(crate) fn receipts(&self) -> Vec<String> {
        let Ok(units) = batten_facts::unit_store::open(&self.dir.join(STORE).join("units.redb"))
        else {
            return Vec::new();
        };
        units
            .scan(batten_facts::unit_store::STEP)
            .unwrap()
            .into_iter()
            .filter(|row| crate::unit_store::is_receipt(&row.key))
            .map(|row| String::from_utf8(row.value).unwrap())
            .collect()
    }

    pub(crate) fn stage(&self, contents: &str) {
        common::write(&self.dir, "input.txt", contents);
        common::git_in(&self.dir, &["add", "input.txt"]);
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.dir.join(rel)
    }

    /// The content key of every closed step record (CLOUD-3044): a record
    /// still owing its unit names none.
    fn at_commit_entries(&self) -> Vec<String> {
        self.step_records()
            .into_iter()
            .filter(|record| record.contains("\nowed 0"))
            .filter_map(|record| {
                record
                    .lines()
                    .find_map(|line| line.strip_prefix("key "))
                    .filter(|key| *key != "-")
                    .map(str::to_owned)
            })
            .collect()
    }

    /// Every step record's body, closed or owed (CLOUD-3044).
    fn step_records(&self) -> Vec<String> {
        let Ok(units) = batten_facts::unit_store::open(&self.dir.join(STORE).join("units.redb"))
        else {
            return Vec::new();
        };
        units
            .scan(batten_facts::unit_store::STEP_AT_COMMIT)
            .unwrap()
            .into_iter()
            .map(|row| String::from_utf8(row.value).unwrap())
            .collect()
    }

    /// How many lines `bin/<log>` holds.
    fn lines(&self, log: &str) -> usize {
        read(&self.path(&format!("bin/{log}"))).lines().count()
    }

    /// How many times the `ok` stub has run.
    fn runs(&self) -> usize {
        read(&self.path("bin/ran.log")).lines().count()
    }
}

fn read(path: &Path) -> String {
    batten::fsio::stream::source_text(path).unwrap_or_default()
}

/// A SUPERVISING TASK LEARNS WHICH STEP IT IS ON (CLOUD-425). The pid it
/// exports names its registry record, and a check moves that record's phase to
/// the step — the bookkeeping `task alive` reads to say where a lap stands.
#[test]
fn a_check_under_a_supervising_task_names_its_step_as_the_phase() {
    let repo = Repo::new("announce");
    let git_dir = repo.path(".git");
    batten::task::register(
        &batten_fsio::disk::Disk,
        &git_dir,
        "verify",
        "4242",
        "boot",
        1,
    );
    assert_eq!(
        repo.check_with(&["mystep"], &[("BATTEN_TASK_PID", "4242")]),
        "miss"
    );
    assert_eq!(
        batten::task::read_field(&batten_fsio::disk::Disk, &git_dir, "4242", "phase").as_deref(),
        Some("mystep"),
        "the registered task's phase is the step being checked"
    );
}

#[test]
fn no_receipt_the_step_runs() {
    let repo = Repo::new("none");
    let out = repo.batten(&["step", "check", "mystep"], &[]);
    let said = common::stdout(&out);
    assert_eq!(out.status.code(), Some(0));
    assert!(said.starts_with("miss"), "{said}");
    assert!(said.contains("running the step"), "{said}");
}

/// Fails by: keying a step opening its repository for a question git's own
/// files answer.
#[test]
fn a_check_never_opens_its_repository() {
    let repo = Repo::new("opens");
    let opens = batten_ambient::stops::Stops::at_nth("G1", u64::MAX);
    let out = common::in_process()
        .current_dir(&repo.dir)
        .args(["step", "check", "mystep"])
        .stops(&opens)
        .streamed_output()
        .expect("run batten");
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert_eq!(opens.seen(), 0, "git's own files answer every question");
}

/// Fails by: a step answered from its receipt opening its repository again
/// for the commit it is at, the lap's base and the answer's own record.
#[test]
fn an_answered_step_opens_its_repository_once() {
    let repo = Repo::new("answered-opens");
    assert_eq!(
        repo.run_step(&["mystep"], &["ok"], &[]).status.code(),
        Some(0)
    );
    let inherited = std::ffi::OsString::from(batten_ambient::host::var("PATH").unwrap_or_default());
    let path = std::env::join_paths(
        std::iter::once(repo.dir.join("bin")).chain(std::env::split_paths(&inherited)),
    )
    .expect("a joinable PATH");
    let opens = batten_ambient::stops::Stops::at_nth("G1", u64::MAX);
    let out = common::in_process()
        .current_dir(&repo.dir)
        .args(["step", "run", "mystep", "--", "ok"])
        .env("PATH", path)
        .env_remove("CI")
        .env_remove("BATTEN_STEP_RECEIPT_BYPASS")
        .env_remove("BATTEN_TASK_PID")
        .stops(&opens)
        .streamed_output()
        .expect("run batten");
    assert_eq!(first_word(&out), "hit", "{}", common::stderr(&out));
    assert_eq!(opens.seen(), 1, "one open answers every question");
}

#[test]
fn identical_inputs_command_and_tools_hit() {
    let repo = Repo::new("hit");
    repo.pass_once();
    let said = common::stdout(&repo.batten(&["step", "check", "mystep"], &[]));
    assert!(said.starts_with("hit"), "{said}");
    assert!(said.contains("not re-deriving"), "{said}");
}

#[test]
fn a_changed_input_file_misses() {
    let repo = Repo::new("input");
    repo.pass_once();
    assert_eq!(
        repo.check(&["mystep"]),
        "hit",
        "the premise: an unchanged tree hits"
    );
    repo.stage("two\n");
    assert_eq!(repo.check(&["mystep"]), "miss");
}

#[test]
fn a_changed_command_misses() {
    let repo = Repo::new("command");
    assert_eq!(
        repo.run_step(&["mystep"], &["ok"], &[]).status.code(),
        Some(0)
    );
    let same = repo.run_step(&["mystep"], &["ok"], &[]);
    assert_eq!(first_word(&same), "hit", "{}", common::stderr(&same));
    let other = repo.run_step(&["mystep"], &["ok", "again"], &[]);
    assert_eq!(
        first_word(&other),
        "miss",
        "a receipt for one command must not answer for another: {}",
        common::stderr(&other)
    );
}

/// The answer word of `said` (`hit`, `miss`, `red`, ...): the first word of the
/// first line that is not a `step counters` line. The at-commit path prints its
/// counters before the answer, so the raw first word is `step` there.
fn answer_word(said: &str) -> Option<&str> {
    said.lines()
        .find(|line| !line.starts_with("step counters"))
        .and_then(|line| line.split_whitespace().next())
}

/// The first word of the `hit`/`miss` line `step run` writes to stderr, found by
/// its shape rather than its position, so a diagnostic some other layer printed
/// first cannot stand in for it.
fn first_word(out: &Output) -> String {
    common::stderr(out)
        .lines()
        .find(|line| line.starts_with("hit ") || line.starts_with("miss "))
        .and_then(|line| line.split_whitespace().next())
        .unwrap_or_default()
        .to_owned()
}

#[test]
fn a_changed_tool_version_misses() {
    let repo = Repo::new("tool");
    repo.pass_once();
    assert_eq!(
        repo.check(&["mystep"]),
        "hit",
        "the premise: an unchanged tool hits"
    );
    assert_eq!(
        repo.check_with(&["mystep"], &[("STUB_TOOL", "tool-2.0")]),
        "miss"
    );
}

#[test]
fn a_changed_argument_misses() {
    // A receipt for one target must not answer for another.
    let repo = Repo::new("argument");
    assert_eq!(repo.check(&["mystep", "--arg", "one"]), "miss");
    assert_eq!(repo.record(&["mystep", "--arg", "one"]), Some(0));
    assert_eq!(repo.check(&["mystep", "--arg", "one"]), "hit");
    assert_eq!(repo.check(&["mystep", "--arg", "two"]), "miss");
}

#[test]
fn a_declaration_a_tool_prints_is_key_material() {
    let repo = Repo::new("declared");
    assert_eq!(repo.check(&["declared"]), "miss");
    assert_eq!(repo.record(&["declared"]), Some(0));
    assert_eq!(repo.check(&["declared"]), "hit");
    std::fs::write(repo.path("bin/taskfile"), "body bytes v2\n").unwrap();
    assert_eq!(repo.check(&["declared"]), "miss");
}

#[test]
fn a_tool_that_cannot_answer_is_no_key_and_no_key_runs_the_step() {
    let repo = Repo::new("tool-fails");
    repo.pass_once();
    let said =
        common::stdout(&repo.batten(&["step", "check", "mystep"], &[("STUB_TOOL_FAIL", "1")]));
    assert!(said.starts_with("miss"), "{said}");
    assert!(said.contains("no key"), "{said}");
}

#[test]
fn a_spec_that_resolves_to_nothing_runs_the_step() {
    let repo = Repo::new("spec-empty");
    let said = common::stdout(&repo.batten(&["step", "check", "empty"], &[]));
    assert!(said.starts_with("miss"), "{said}");
    assert!(said.contains("no key"), "{said}");
}

#[test]
fn a_deleted_input_runs_the_step() {
    let repo = Repo::new("deleted");
    repo.pass_once();
    std::fs::remove_file(repo.path("input.txt")).unwrap();
    assert_eq!(repo.check(&["mystep"]), "miss");
}

#[test]
fn unstaged_divergence_is_no_key() {
    // The index is what the key hashes, so the worktree must agree with it.
    let repo = Repo::new("unstaged");
    repo.pass_once();
    common::write(&repo.dir, "input.txt", "one\ndrift\n");
    let said = common::stdout(&repo.batten(&["step", "check", "mystep"], &[]));
    assert!(said.starts_with("miss"), "{said}");
    assert!(said.contains("no key"), "{said}");
}

#[test]
fn an_untracked_file_inside_the_specs_is_no_key() {
    let repo = Repo::new("untracked");
    assert_eq!(repo.check(&["whole"]), "miss");
    assert_eq!(repo.record(&["whole"]), Some(0));
    assert_eq!(repo.check(&["whole"]), "hit");
    common::write(&repo.dir, "stray", "");
    assert_eq!(repo.check(&["whole"]), "miss");
}

/// ONE RUNNER PER STEP (CLOUD-2783): the step's command runs under the
/// step's lock, so the lock's file is in the git dir while it runs.
///
/// Fails by: no lock taken, so a second runner of the same step would run
/// beside this one instead of waiting for its receipt.
#[test]
fn a_step_runs_under_its_lock() {
    let repo = Repo::new("locked");
    let out = repo.run_step(
        &["never-declared"],
        &["sh", "-c", "ls .git | grep -q '^batten-step-lock-'"],
        &[],
    );
    assert_eq!(
        out.status.code(),
        Some(0),
        "the lock is held while the command runs: {}",
        common::stderr(&out)
    );
}

#[test]
fn an_undeclared_step_always_runs() {
    let repo = Repo::new("unknown");
    let out = repo.batten(&["step", "check", "never-declared"], &[]);
    let said = common::stdout(&out);
    assert_eq!(out.status.code(), Some(0));
    assert!(said.starts_with("miss"), "{said}");
    assert!(said.contains("no key"), "{said}");
}

#[test]
fn a_corrupted_receipt_store_runs_everything_and_records_nothing() {
    // Never skips.
    let repo = Repo::new("corrupt");
    repo.pass_once();
    std::fs::remove_dir_all(repo.path(STORE)).unwrap();
    std::fs::write(repo.path(STORE), "").unwrap();
    assert_eq!(repo.check(&["mystep"]), "miss");
    assert_eq!(repo.record(&["mystep"]), Some(2));
}

#[test]
fn a_record_with_no_paired_check_refuses() {
    let repo = Repo::new("unpaired");
    let out = repo.record_with(&["mystep"], &[]);
    assert_eq!(out.status.code(), Some(2));
    assert!(
        common::stderr(&out).contains("no pending key"),
        "{}",
        common::stderr(&out)
    );
}

/// TWO RUNS OF ONE STEP AT ONCE BOTH RECORD. `verify` runs some steps twice
/// concurrently — `cargo-clippy` finished twice inside `[hooks]` on #1036 — and
/// they share the one pending slot. The first `record` used to blank it, so the
/// second refused a green step with "no pending key".
#[test]
fn two_concurrent_runs_of_one_step_both_record() {
    let repo = Repo::new("twins");
    assert_eq!(repo.check(&["mystep"]), "miss");
    assert_eq!(repo.check(&["mystep"]), "miss");
    assert_eq!(repo.record(&["mystep"]), Some(0));
    assert_eq!(
        repo.record(&["mystep"]),
        Some(0),
        "the twin's record found its pending key"
    );
}

/// And a hit beside a running twin does not strand it: the hit reads the same
/// key, so it must not blank the slot the twin's `record` is about to match.
#[test]
fn a_hit_beside_a_running_twin_does_not_strand_its_record() {
    let repo = Repo::new("hit-twin");
    repo.pass_once();
    assert_eq!(repo.check(&["mystep"]), "hit");
    assert_eq!(repo.record(&["mystep"]), Some(0));
}

#[test]
fn inputs_changing_while_the_step_ran_refuse_the_record() {
    // No receipt may attest bytes the run never judged.
    let repo = Repo::new("weld");
    assert_eq!(repo.check(&["mystep"]), "miss");
    repo.stage("two\n");
    assert_eq!(repo.record(&["mystep"]), Some(2));
    assert!(repo.receipts().is_empty(), "{:?}", repo.receipts());
}

#[test]
fn under_ci_the_cache_neither_hits_nor_records() {
    // CI's job is to confirm independently.
    let repo = Repo::new("ci");
    repo.pass_once();
    assert_eq!(repo.check_with(&["mystep"], &[("CI", "true")]), "miss");
    let before = repo.receipts();
    repo.stage("two\n");
    assert_eq!(
        repo.record_with(&["mystep"], &[("CI", "true")])
            .status
            .code(),
        Some(0)
    );
    let after = repo.receipts();
    assert_eq!(before, after, "a record under CI writes nothing");
}

#[test]
fn the_bypass_behaves_like_ci() {
    // So a measurement can see the uncached cost.
    let repo = Repo::new("bypass");
    repo.pass_once();
    assert_eq!(
        repo.check_with(&["mystep"], &[("BATTEN_STEP_RECEIPT_BYPASS", "1")]),
        "miss"
    );
}

// A RETURN TO A JUDGED TREE IS A HIT (CLOUD-2784). This case used to pin the
// opposite, `one_receipt_per_step_a_new_pass_replaces_the_old_key`: one record
// per step, so passing B discarded A's receipt and a lap on A, B, A re-ran every
// step on the third. Keeping a receipt per key is the change.
#[test]
fn a_step_keeps_a_receipt_per_key_so_a_return_hits() {
    let repo = Repo::new("per-key");
    repo.pass_once();
    repo.stage("two\n");
    repo.pass_once();
    assert_eq!(repo.receipts().len(), 2, "{:?}", repo.receipts());
    repo.stage("one\n");
    assert_eq!(
        repo.check(&["mystep"]),
        "hit",
        "the first tree's receipt answers"
    );
}

// THE SUPERSEDED STORE IS EMPTIED, NOT ORPHANED (CLOUD-2784): one receipt per
// step lived at `steps/<digest(step)>`, and nothing reads it now.
#[test]
fn old_receipts_are_removed_on_the_first_new_write() {
    let repo = Repo::new("old-store");
    let old = repo.dir.join(STORE).join("steps");
    std::fs::create_dir_all(&old).unwrap();
    let digest = batten::tools::digest(b"mystep");
    std::fs::write(old.join(&digest), "2026-01-01T00:00:00Z deadbeef\n").unwrap();
    repo.pass_once();
    assert!(!old.join(&digest).exists(), "the old receipt is gone");
    assert_eq!(repo.receipts().len(), 1, "and the step recorded");
}

#[test]
fn the_receipt_is_pointer_only() {
    // A timestamp and a key, never input content.
    let repo = Repo::new("pointer");
    repo.pass_once();
    let receipts = repo.receipts();
    assert_eq!(receipts.len(), 1);
    let body = receipts[0].clone();
    assert!(!body.contains("one"), "{body}");
    assert!(!body.contains("input.txt"), "{body}");
    assert!(!body.contains("tool-1.0"), "{body}");
    // The stamp and key, then the engine that wrote it (CLOUD-3033), then what
    // the verdict read (CLOUD-3044, B15): pointers and a provenance, never
    // content. A key cost line may stand between them (A9b).
    let lines: Vec<&str> = body.lines().collect();
    assert!(lines[1].starts_with("engine "), "{body}");
    assert_eq!(
        lines.last().copied(),
        Some("reads declared"),
        "the reads line, a pointer: {body}"
    );
    assert!(
        lines[2..lines.len() - 1]
            .iter()
            .all(|line| line.starts_with("keyed ") && line.ends_with("ms")),
        "{body}"
    );
}

#[test]
fn cloud_498_a_miss_says_so_in_words_with_no_failure_shaped_line() {
    let repo = Repo::new("cloud-498");
    let out = repo.batten(&["step", "check", "some-step"], &[]);
    let (said, err) = (common::stdout(&out), common::stderr(&out));
    assert_eq!(
        out.status.code(),
        Some(0),
        "a miss is not a failure, so `mise run` prints none"
    );
    assert!(said.contains("running the step"), "{said}");
    for text in [&said, &err] {
        assert!(!text.contains("ERROR"), "{text}");
        assert!(!text.contains("::error::"), "{text}");
    }
}

// --- `step run`: the pair composed, so a caller writes no shell -----------------

#[test]
fn run_on_a_miss_runs_the_command_and_records_on_success() {
    let repo = Repo::new("run-records");
    let out = repo.run_step(&["mystep"], &["ok"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert_eq!(repo.runs(), 1, "a miss runs the command");
    assert_eq!(repo.receipts().len(), 1, "and a zero exit records");
}

#[test]
fn a_hit_does_not_run_the_command() {
    let repo = Repo::new("run-hit");
    assert_eq!(
        repo.run_step(&["mystep"], &["ok"], &[]).status.code(),
        Some(0)
    );
    assert_eq!(repo.runs(), 1);
    let again = repo.run_step(&["mystep"], &["ok"], &[]);
    assert_eq!(again.status.code(), Some(0));
    assert_eq!(
        repo.runs(),
        1,
        "a hit answers from the receipt: {}",
        common::stderr(&again)
    );
}

/// The one row the in-process failure cases run: `mystep` over `input.txt`,
/// keyed by a tool line on the inherited `PATH`, so nothing is resolved
/// through the fixture's `bin/`, which this process cannot put on its `PATH`
/// (CLOUD-2904).
const FAIL_TABLE: &str = "version = 1\n\n[[step]]\nid = \"mystep\"\ninputs = [\"input.txt\"]\ntools = [[\"echo\", \"toolv 1\"]]\n";

/// A gix-written fixture holding [`FAIL_TABLE`] and `input`, with the `fail`
/// stub beside it (ignored, as [`Repo`]'s `bin/` is).
fn failing_fixture(name: &str, input: &str) -> PathBuf {
    let dir = common::rows_repo(
        &format!("step-receipt-{name}"),
        FAIL_TABLE,
        "main",
        &[("input.txt", input), (".gitignore", "bin/\n")],
    );
    common::write(&dir, "bin/fail", FAIL);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(dir.join("bin/fail"), std::fs::Permissions::from_mode(0o755))
            .expect("chmod");
    }
    dir
}

/// Move the fixture to a new input state: a commit holding `input`, `HEAD` on it.
fn restage(dir: &Path, input: &str) {
    common::write(dir, "input.txt", input);
    let repo = common::GixRepo {
        repo: gix::open(dir).expect("open the fixture"),
    };
    let parent = repo.repo.head_id().expect("a head").detach();
    let root = repo.nested(&[
        ("batten.toml".to_owned(), FAIL_TABLE.to_owned()),
        ("input.txt".to_owned(), input.to_owned()),
        (".gitignore".to_owned(), "bin/\n".to_owned()),
    ]);
    let next = repo.commit_tree(Some(parent), root, "restage\n");
    repo.checkout("main", next);
    common::index_head(dir);
}

/// `step run mystep -- env STUB_CODE=<code> bin/fail`, in process in `dir`:
/// the exit the binary reports and what it said.
fn run_failing(dir: &Path, code: &str) -> (i32, String) {
    let command = vec![
        "env".to_owned(),
        format!("STUB_CODE={code}"),
        dir.join("bin/fail").display().to_string(),
    ];
    let mut err = Vec::new();
    let exit = match batten::step::run_step(
        &common::standing_in(dir),
        &batten::mutate::schema::RunSuite::default(),
        "mystep",
        (&[], None),
        &command,
        None,
        &mut err,
    ) {
        Ok(code) => code.code(),
        Err(error) => error
            .downcast_ref::<batten::Passthrough>()
            .map_or(3, |carried| carried.0),
    };
    (exit, String::from_utf8_lossy(&err).into_owned())
}

#[test]
fn a_failing_command_passes_its_code_through_and_records_no_pass() {
    // CLOUD-1090's property, narrowed by rule 5's one table (CLOUD-2904): a
    // child's `2` stays `2` rather than folding onto a runner's `1`, a code
    // outside 0/1/2/3 is `2` with its raw value said and kept in the failure
    // receipt, and a denied run leaves no PASS receipt the next run could
    // answer from. Each code is a different input state: over the same one the
    // second run would be answered from the first's failure receipt
    // (CLOUD-2253). In process (CLOUD-2904): the verb's decision, not a spawn.
    let dir = failing_fixture("run-fails", "one\n");
    let mut runs = String::new();
    for (input, code) in [("one\n", "2"), ("two\n", "7")] {
        if input != "one\n" {
            restage(&dir, input);
        }
        let (exit, said) = run_failing(&dir, code);
        runs.push_str(&said);
        assert_eq!(exit, 2, "{said}");
        if code == "7" {
            assert!(
                said.contains("the command exited 7"),
                "the raw code is said: {said}"
            );
        }
    }
    // THROUGH THE PROCESS'S OWN HANDLE: the run holds the store open, and a
    // second open of one redb file in one process is refused.
    let receipts: Vec<String> = batten::record::open_units(&batten_facts::unit_store::OnDisk, &dir)
        .expect("the run opened the unit store")
        .scan(batten_facts::unit_store::STEP)
        .expect("scan the step table")
        .into_iter()
        .filter(|row| crate::unit_store::is_receipt(&row.key))
        .map(|row| String::from_utf8(row.value).expect("a receipt is UTF-8"))
        .collect();
    assert_eq!(
        receipts.len(),
        2,
        "one failure receipt per key: {receipts:?}\nthe runs said:\n{runs}"
    );
    for receipt in &receipts {
        assert!(receipt.contains(" exit "), "{receipt}");
    }
    assert!(
        receipts.iter().any(|receipt| receipt.contains(" exit 7")),
        "the receipt keeps the raw code: {receipts:?}"
    );
    let mut out = Vec::new();
    batten::step::run_check(&common::standing_in(&dir), "mystep", &[], &mut out)
        .expect("a check answers");
    assert_eq!(
        String::from_utf8_lossy(&out).split_whitespace().next(),
        Some("miss")
    );
}

/// Nextest's failure code is outside the table, so the step answers `2`
/// (rule 5, CLOUD-2904) — the code the `shape-census` row met as `100`.
#[test]
fn a_nextest_failure_code_is_a_violation() {
    let dir = failing_fixture("run-fails-100", "one\n");
    let (exit, said) = run_failing(&dir, "100");
    assert_eq!(exit, 2, "{said}");
    assert!(said.contains("the command exited 100"), "{said}");
}

/// CLOUD-2091: a step is a gate whose reader is a log, so the command's own
/// failure output reaches the caller's stderr rather than only the capture store
/// — on a CI runner that store dies with the job.
#[test]
fn a_failing_step_shows_the_commands_own_output() {
    let repo = Repo::new("run-shows-output");
    let out = repo.run_step(&["mystep"], &["fail"], &[("STUB_CODE", "2")]);
    assert_eq!(out.status.code(), Some(2), "{}", common::stderr(&out));
    assert!(
        common::stderr(&out).contains("stub failure detail"),
        "the step's own failure output must reach the caller: {}",
        common::stderr(&out)
    );
}

#[test]
fn an_undeclared_step_still_runs_its_command_and_records_nothing() {
    // Fail closed: no key is "run the step", never "skip it".
    let repo = Repo::new("run-undeclared");
    let out = repo.run_step(&["never-declared"], &["ok"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert_eq!(repo.runs(), 1);
    assert!(repo.receipts().is_empty(), "{:?}", repo.receipts());
}

// --- the case journal is the row's choice, never the argv's (CLOUD-2785) ----

/// Fails by: the journal keyed off anything but the row, so a row that
/// declares `journal = "nextest"` runs its nextest argv without the journal's
/// config, and a stopped run re-runs every case it had passed.
#[test]
fn a_declared_nextest_row_journals() {
    let repo = Repo::new("journal-declared");
    let out = repo.run_step(&["journaled"], &["cargo", "nextest", "run"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    let argv = read(&repo.path("bin/cargo.log"));
    assert!(
        argv.starts_with("nextest run --config-file "),
        "the declared row runs under the journal's config: {argv:?}"
    );
}

/// Fails by: the argv sniff coming back, so a row that declares no journal is
/// journaled because its command happens to start `cargo nextest run`.
#[test]
fn an_undeclared_nextest_argv_is_not_journaled() {
    let repo = Repo::new("journal-undeclared");
    let out = repo.run_step(&["mystep"], &["cargo", "nextest", "run"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    let argv = read(&repo.path("bin/cargo.log"));
    assert!(
        argv.starts_with("nextest run") && !argv.contains("--config-file"),
        "a row with no `journal` runs its command without the journal's config: {argv:?}"
    );
}

// --- the table is the keyed tree's own, and a failure to read it runs the step -

#[test]
fn a_config_source_override_does_not_reach_the_step_table() {
    // `--config-in` moves where a POLICY is read from; this table is a claim
    // about the tree being keyed. A directory declaring `mystep` over a file the
    // step never reads must not mint a receipt that survives an input change.
    let repo = Repo::new("config-in");
    let elsewhere = common::scratch("step-receipt-config-in-elsewhere");
    common::write(
        &elsewhere,
        "batten.toml",
        "version = 1\n\n[[step]]\nid = \"mystep\"\ninputs = [\".gitignore\"]\ntools = [[\"toolv\"]]\n",
    );
    let there = elsewhere.to_str().expect("a UTF-8 scratch path");
    let env = [("BATTEN_CONFIG_IN", there)];
    assert_eq!(repo.check_with(&["mystep"], &env), "miss");
    assert_eq!(repo.record_with(&["mystep"], &env).status.code(), Some(0));
    assert_eq!(repo.check_with(&["mystep"], &env), "hit", "the premise");
    repo.stage("two\n");
    assert_eq!(
        repo.check_with(&["mystep"], &env),
        "miss",
        "the tree's own row keys `input.txt`, whatever directory the flag names"
    );
}

#[test]
fn an_edited_row_is_a_miss() {
    // A receipt earned under one declaration never answers under another, even
    // where the index entries it selects are the same bytes.
    let repo = Repo::new("row-edit");
    repo.pass_once();
    assert_eq!(repo.check(&["mystep"]), "hit", "the premise");
    let widened = TABLE.replacen(
        "inputs = [\"input.txt\"]",
        "inputs = [\"input.txt\", \"absent-*.txt\"]",
        1,
    );
    assert_ne!(widened, TABLE, "the edit landed");
    common::write(&repo.dir, "batten.toml", &widened);
    assert_eq!(repo.check(&["mystep"]), "miss");
}

#[test]
fn an_authority_that_will_not_load_still_runs_the_step() {
    // Fail closed: a config the verb cannot read is no key, and no key runs the
    // step -- never a usage error standing where the step's verdict belongs.
    let repo = Repo::new("unloadable");
    common::write(&repo.dir, "batten.toml", UNLOADABLE);
    let checked = repo.batten(&["step", "check", "mystep"], &[]);
    assert_eq!(
        checked.status.code(),
        Some(0),
        "{}",
        common::stderr(&checked)
    );
    assert!(
        common::stdout(&checked).contains("no key"),
        "{}",
        common::stdout(&checked)
    );
    let ran = repo.run_step(&["mystep"], &["ok"], &[]);
    assert_eq!(ran.status.code(), Some(0), "{}", common::stderr(&ran));
    assert_eq!(repo.runs(), 1, "the command ran");
    assert!(repo.receipts().is_empty(), "{:?}", repo.receipts());
    let failed = repo.run_step(&["mystep"], &["fail"], &[("STUB_CODE", "2")]);
    assert_eq!(
        failed.status.code(),
        Some(2),
        "the step's own code, not a config error's: {}",
        common::stderr(&failed)
    );
}

#[test]
fn a_passing_step_whose_record_refuses_stays_green() {
    // The record after a pass is an economy: here the command itself leaves the
    // authority unloadable, so the record cannot recompute the key and refuses.
    // The step passed, and exits 0.
    let repo = Repo::new("record-refuses");
    let out = repo.run_step(&["mystep"], &["break"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert_eq!(repo.runs(), 1);
    assert!(
        common::stderr(&out).contains("Not recording"),
        "{}",
        common::stderr(&out)
    );
    assert!(repo.receipts().is_empty(), "{:?}", repo.receipts());
}

// --- the consumer: this repository's own tasks --------------------------------

/// The step names `manifest`'s uncommented lines hand `batten step check`,
/// `record` or `run`, asserting none still spells the retired task.
fn step_names_in(manifest: &str) -> Vec<String> {
    let mut named = Vec::new();
    for line in manifest
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
    {
        assert!(
            !line.contains("run -q step-receipt"),
            "a caller still spells the retired task: {line}"
        );
        for verb in ["step check ", "step record ", "step run "] {
            for (at, _) in line.match_indices(verb) {
                let rest = &line[at + verb.len()..];
                let name: String = rest
                    .chars()
                    .take_while(|c| !c.is_whitespace() && *c != '|' && *c != '"')
                    .collect();
                named.push(name);
            }
        }
    }
    named
}

/// Every step name a task in the committed `mise.toml` hands `batten step` is a
/// `[[step]]` row in the committed `batten.toml`, and the retired task is gone.
///
/// An undeclared name is a miss that records nothing — the safe direction, which
/// is exactly why nothing else would notice a name drifting between the two files:
/// the step would silently stop caching. And a caller still spelling the retired
/// task would fail at the task runner rather than at a gate.
/// No integration test names the engine by its compile-time path outside
/// `common::batten_exe`.
///
/// The `env!` of `CARGO_BIN_EXE_batten` is the shared `target/debug/batten` fixed at
/// compile time; any build in the checkout rewrites it, so an archived lap
/// suite ran a later commit's binary and six engine-pin cases went red (8 Dec).
#[test]
fn only_common_names_the_engines_compile_time_path() {
    let needle = concat!("env!(\"CARGO_BIN_", "EXE_batten\")");
    let mut offenders = Vec::new();
    let mut pending = vec![common::at_root("crates/batten/tests")];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).expect("a tests directory") {
            let path = entry.expect("an entry").path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|ext| ext == "rs")
                && !path.ends_with("common/mod.rs")
                && batten::fsio::stream::source_text(&path).is_ok_and(|text| text.contains(needle))
            {
                offenders.push(path.display().to_string());
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "name the engine through common::batten_exe, not its compile-time path: {offenders:?}"
    );
}

/// BATTEN PINS BATTEN (#1276): no row runs its suites under the retired
/// `BATTEN_ENGINE=local` exemption. A case that loads this repository's
/// authority in process strips the pin, so a staged, mutated copy's digest
/// never decides a case, and no variable stands in for a stamp.
#[test]
fn no_row_runs_under_the_retired_local_exemption() {
    let mut staged = Vec::new();
    for row in common::committed_steps() {
        let id = row
            .get("id")
            .and_then(|id| id.as_str())
            .unwrap_or("?")
            .to_owned();
        let words: Vec<&str> = row
            .get("run")
            .and_then(|run| run.as_array())
            .into_iter()
            .flatten()
            .filter_map(|word| word.as_str())
            .collect();
        assert!(
            !words
                .iter()
                .any(|word| word.contains("BATTEN_ENGINE=local")),
            "row `{id}` runs under the retired `BATTEN_ENGINE=local`"
        );
        if words
            .windows(3)
            .any(|three| matches!(three, ["batten", "mutate", "sweep" | "cargo"]))
        {
            staged.push(id);
        }
    }
    assert_eq!(
        staged,
        ["mutant-sweep", "mutant-changed"],
        "the premise: both sweep rows are read"
    );
}

/// Every `mise tasks info <task>` a row's `tools` probe names is a task the
/// manifest still declares.
///
/// A probe that fails gives its row no key, and a row with no key never hits:
/// `test-replay` probed `verify:test-replay` for six days after CLOUD-2974
/// retired that wrapper, and missed on every lap (8 Dec).
#[test]
fn every_task_a_row_probes_is_declared() {
    for row in common::committed_steps() {
        let id = row.get("id").and_then(|id| id.as_str()).unwrap_or("?");
        for tool in row
            .get("tools")
            .and_then(|tools| tools.as_array())
            .into_iter()
            .flatten()
        {
            let words: Vec<&str> = tool
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|word| word.as_str())
                .collect();
            if let ["mise", "tasks", "info", task, ..] = words.as_slice() {
                let file = common::at_root("mise-tasks").join(task.replace(':', "/"));
                assert!(
                    common::task_block(task).is_some() || file.is_file(),
                    "row `{id}` probes `mise tasks info {task}`, which no task declares, so the row has no key and never hits"
                );
            }
        }
    }
}

#[test]
fn every_step_a_task_names_is_declared_and_the_retired_task_is_gone() {
    // THE CALL SITES ARE THE MANIFEST, THE HOOKS AND THE WORKFLOWS (CLOUD-2974):
    // the wrapper tasks are gone, so a row is named by `step run <id>` in any of
    // them, and a group by `step graph run` in the manifest or a CI job.
    let mut sources = vec![
        batten::fsio::stream::source_text(common::at_root("mise.toml")).expect("mise.toml"),
        batten::fsio::stream::source_text(common::at_root("hk.pkl")).expect("hk.pkl"),
    ];
    for entry in std::fs::read_dir(common::at_root(".github/workflows")).expect("workflows") {
        let path = entry.expect("a workflow entry").path();
        if path.extension().is_some_and(|ext| ext == "yml") {
            sources.push(batten::fsio::stream::source_text(&path).expect("a workflow"));
        }
    }
    let rows = common::committed_steps();
    let ids: Vec<&str> = rows.iter().filter_map(|row| row["id"].as_str()).collect();

    assert!(
        common::task_block("step-receipt").is_none(),
        "`[tasks.step-receipt]` retired onto `batten step`"
    );
    let named: Vec<String> = sources
        .iter()
        .flat_map(|text| step_names_in(text))
        .collect();
    // THE TWO SETS ARE ONE SET, which is stronger than any count: a call site
    // naming no row can never hit, and a row no call site names is an orphan
    // caching nothing.
    for name in &named {
        assert!(
            ids.contains(&name.as_str()),
            "`batten step … {name}` names no `[[step]]` row, so it can never hit"
        );
    }
    // A GRAPH NODE IS NAMED BY ITS GROUP (CLOUD-2785): a row in a group is
    // reached through `step graph run <group>`, so it is an orphan only when no
    // line runs its group.
    // And the lap's own `[land] groups` (CLOUD-3129), which the engine runs with
    // no call site spelling them, a `=jobs` suffix aside.
    let config = common::committed_config_text();
    let land: String = config
        .lines()
        .skip_while(|line| *line != "[land]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .collect::<Vec<_>>()
        .join("\n");
    let land: toml::Table = toml::from_str(&land).expect("the `[land]` block parses");
    let groups: Vec<String> = sources
        .iter()
        .flat_map(|text| text.lines())
        .filter(|line| !line.trim_start().starts_with('#'))
        .flat_map(common::graph_groups)
        .chain(
            land.get("groups")
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(toml::Value::as_str)
                .map(|group| group.split('=').next().unwrap_or(group).to_owned()),
        )
        .collect();
    let reached = |id: &str| {
        rows.iter().any(|row| {
            row["id"].as_str() == Some(id)
                && row
                    .get("group")
                    .and_then(toml::Value::as_str)
                    .is_some_and(|group| groups.iter().any(|named| named == group))
        })
    };
    // A ROW ANOTHER ROW DEPENDS ON is reached through the dependent's graph.
    let depended: Vec<&str> = rows
        .iter()
        .filter_map(|row| row.get("depends_on").and_then(toml::Value::as_array))
        .flatten()
        .filter_map(toml::Value::as_str)
        .collect();
    for id in &ids {
        assert!(
            named.iter().any(|name| name == id) || reached(id) || depended.contains(id),
            "`[[step]] {id}` is named by no call site, in no group one runs, and \
             depended on by no row, so it does nothing: {groups:?}"
        );
    }
    assert!(!named.is_empty(), "the scan must find the call sites");
    // THE LAP RUNS EVERY CI GROUP AS ONE GRAPH (CLOUD-2974, CLOUD-3129): `ci`
    // is a `[land] groups` entry, and no task stands in for the lap.
    let lap: Vec<&str> = land
        .get("groups")
        .and_then(toml::Value::as_array)
        .expect("`[land] groups`")
        .iter()
        .filter_map(toml::Value::as_str)
        .collect();
    assert!(lap.iter().any(|group| group.starts_with("ci=")), "{lap:?}");
    assert!(
        common::task_block_template("verify:tiers").is_none(),
        "the lap's groups are `[land]`'s, never a task's"
    );
}

/// The seconds a `stage <step> <how> <seconds>` line on stderr reports.
fn stage_seconds(err: &str, step: &str, how: &str) -> Option<f64> {
    let prefix = format!("stage {step} {how} ");
    err.lines()
        .find_map(|line| line.strip_prefix(&prefix)?.trim().parse().ok())
}

/// A step command held open on an EVENT rather than a clock (CLOUD-2789), and
/// the span this test itself saw it held for: a lower bound on its wall time.
///
/// The command `cat`s a FIFO this side fills. Opening the write end returns
/// only once the command has opened the read end, so the span starts with the
/// command running; it ends when the last byte is written and the end closed,
/// and the command cannot exit before the EOF that close sends. So the
/// command's own wall time is at least the span, whatever the host's speed, and
/// nothing here waits on a duration.
fn held_step(repo: &Repo) -> (Output, u64) {
    // BESIDE the repository, never in it: a read of the tree that opened a
    // FIFO would block on it, and that is no subject of this case.
    let gate = repo.dir.with_extension("gate");
    let _ = std::fs::remove_file(&gate);
    crate::common::fifo(&gate);
    let fill = gate.clone();
    let fill_gate = move || {
        use std::io::Write as _;
        let mut end = std::fs::OpenOptions::new()
            .write(true)
            .open(&fill)
            .expect("the step opens the gate's read end");
        let opened = batten_ambient::clock::real::instant();
        // Enough bytes that the span is milliseconds on any host: a pipe
        // moves them only as fast as the command drains them.
        let chunk = vec![0_u8; 1 << 20];
        for _ in 0..64 {
            end.write_all(&chunk).expect("the step drains the gate");
        }
        drop(end);
        u64::try_from(opened.elapsed().as_millis()).expect("a span in u64 millis")
    };
    let gate = gate.to_str().expect("a UTF-8 temp path");
    let script = format!("cat '{gate}' > /dev/null");
    // THE FILLER BESIDE THE STEP, both joined: the step drains what it writes.
    let (held, out) = batten_ambient::thread::both(fill_gate, || {
        repo.run_step(&["mystep"], &["sh", "-c", &script], &[])
    });
    (out, held)
}

/// The `stage` line's seconds as the whole milliseconds it renders exactly.
fn stage_millis(err: &str, step: &str, how: &str) -> Option<u64> {
    let prefix = format!("stage {step} {how} ");
    err.lines().find_map(|line| {
        let (whole, frac) = line.strip_prefix(&prefix)?.trim().split_once('.')?;
        Some(whole.parse::<u64>().ok()? * 1000 + frac.parse::<u64>().ok()?)
    })
}

/// Fails by: a run's wall time not written onto its receipt, or the `stage`
/// line reporting something other than the time the command took (CLOUD-2776).
#[test]
fn a_step_record_carries_its_wall_time() {
    // `sh`, `cat` and `mkfifo`: a unix contract, compiled everywhere.
    if !cfg!(unix) {
        return;
    }
    let repo = Repo::new("wall-time");
    let (out, held) = held_step(&repo);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert!(held > 0, "the gate held the step for a measurable span");
    let body = repo.receipts()[0].clone();
    let millis: u64 = body
        .split_whitespace()
        .find_map(|field| field.strip_suffix("ms")?.parse().ok())
        .unwrap_or_else(|| panic!("the receipt carries its run's time: {body}"));
    assert!(millis >= held, "the run was held {held}ms: {body}");
    let said = stage_millis(&common::stderr(&out), "mystep", "ran")
        .unwrap_or_else(|| panic!("a stage line: {}", common::stderr(&out)));
    assert!(said >= held, "{said}ms against a {held}ms hold");
}

/// Fails by: a hit reporting its own few milliseconds, which makes a resumed
/// lap look faster than the work it stands for, or reporting nothing.
#[test]
fn a_hit_reports_the_recorded_runs_time_not_its_own() {
    if !cfg!(unix) {
        return;
    }
    let repo = Repo::new("hit-time");
    let (first, held) = held_step(&repo);
    assert_eq!(first.status.code(), Some(0), "{}", common::stderr(&first));
    assert!(held > 0, "the gate held the step for a measurable span");
    // The same argv, so the same key: a hit, which opens no gate and runs
    // nothing, so it cannot block on the FIFO left behind.
    let gate = repo.dir.with_extension("gate");
    let script = format!("cat '{}' > /dev/null", gate.to_str().expect("UTF-8"));
    let hit = repo.run_step(&["mystep"], &["sh", "-c", &script], &[]);
    let err = common::stderr(&hit);
    assert!(
        stage_seconds(&err, "mystep", "ran").is_none(),
        "a hit runs nothing: {err}"
    );
    let said =
        stage_millis(&err, "mystep", "hit").unwrap_or_else(|| panic!("a hit's stage line: {err}"));
    assert!(said >= held, "the hit reports the recorded run: {err}");
}

// ---- the trace lint (CLOUD-2784) -------------------------------------------
//
// Each case branches on the tracer INSIDE the case and never returns early: on
// a host with `strace` the lint is what is asserted, and on one without it the
// untraced arm is, so no host passes a case by skipping it.

impl Repo {
    /// A step command at `bin/<name>`, git-ignored with the rest of `bin/`.
    fn script(&self, name: &str, body: &str) {
        common::write(&self.dir, &format!("bin/{name}"), body);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(
                self.dir.join("bin").join(name),
                std::fs::Permissions::from_mode(0o755),
            )
            .expect("chmod");
        }
    }

    /// `step run traced -- <name>`, then the first word of the same run again:
    /// `hit` iff the first recorded. The same command, because `step run`
    /// keys on it and a bare `step check` does not.
    fn traced_run(&self, name: &str) -> (Output, String) {
        let out = self.run_step(&["traced"], &[name], &[]);
        let again = self.run_step(&["traced"], &[name], &[]);
        let after = answer_word(&common::stderr(&again))
            .unwrap_or_default()
            .to_owned();
        (out, after)
    }
}

/// A repository whose `wide` row declares the whole tree and whose
/// `bin/reada` reads only `a.txt`, with `a.txt` and `b.txt` committed.
fn wide_repo(name: &str) -> Repo {
    let repo = Repo::with_config(
        name,
        "version = 1\n\n[[step]]\nid = \"wide\"\ninputs = [\".\"]\ntools = [[\"toolv\"]]\n",
    );
    repo.script("reada", "#!/bin/sh\ncat a.txt >/dev/null\n");
    repo.commit_files(&[("a.txt", "a\n"), ("b.txt", "b\n")]);
    repo
}

impl Repo {
    /// Each `(path, body)` written, staged and committed.
    fn commit_files(&self, files: &[(&str, &str)]) {
        for (path, body) in files {
            common::write(&self.dir, path, body);
            common::git_in(&self.dir, &["add", path]);
        }
        common::git_in(&self.dir, &["commit", "-qm", "files"]);
    }

    /// The first word `step run wide -- reada` answers with.
    fn wide_answer(&self) -> String {
        let out = self.run_step(&["wide"], &["reada"], &[]);
        assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
        answer_word(&common::stderr(&out))
            .unwrap_or_default()
            .to_owned()
    }
}

/// Fails by: the key taking the whole declared tree, so an edit to `b.txt`,
/// which the traced run never read, misses (CLOUD-2784). Untraced, nothing
/// was observed and the row keys on the tree as before.
#[test]
fn an_edit_to_a_file_the_run_did_not_read_is_a_hit() {
    let repo = wide_repo("observed-unread");
    assert_eq!(repo.wide_answer(), "miss");
    repo.commit_files(&[("b.txt", "b edited\n")]);
    let traced = batten::mutate::trace::Host::here().tracer().is_some();
    assert_eq!(repo.wide_answer(), if traced { "hit" } else { "miss" });
}

/// Fails by: the observed set not holding the file the run read. GUARD.
#[test]
fn an_edit_to_a_file_the_run_read_is_a_miss() {
    let repo = wide_repo("observed-read");
    assert_eq!(repo.wide_answer(), "miss");
    repo.commit_files(&[("a.txt", "a edited\n")]);
    assert_eq!(repo.wide_answer(), "miss");
}

#[test]
fn an_undeclared_read_fails_a_traced_miss() {
    let repo = Repo::new("trace-undeclared");
    common::write(&repo.dir, "other.txt", "other\n");
    common::git_in(&repo.dir, &["add", "other.txt"]);
    repo.script("readb", "#!/bin/sh\ncat input.txt other.txt >/dev/null\n");
    let (out, after) = repo.traced_run("readb");
    if batten::mutate::trace::Host::here().tracer().is_some() {
        assert_eq!(out.status.code(), Some(2), "{}", common::stderr(&out));
        let stderr = common::stderr(&out);
        assert!(
            stderr.contains("step run: traced read 1 path(s) outside its inputs; read "),
            "{stderr}"
        );
        let listing = stderr
            .lines()
            .find_map(|line| {
                line.split_once("outside its inputs; read ")
                    .map(|(_, at)| at)
            })
            .expect("the line points at the listing");
        assert_eq!(
            batten::fsio::stream::source_text(listing.trim()).unwrap(),
            "other.txt\n"
        );
        assert!(
            !std::path::Path::new(listing.trim())
                .with_extension("trace")
                .exists(),
            "the trace is removed once read; only the listing stays"
        );
        assert_eq!(after, "miss", "an undeclared read records nothing");
    } else {
        assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
        assert_eq!(after, "hit", "untraced, the step records as before");
    }
}

/// A ROW DECLARED UNTRACED RUNS ITS MISS BARE AND STILL KEYS (CLOUD-2789).
/// `test:traced` runs cases that must see no tracer attached, so a `step run`
/// miss tracing it would fail every one of them under
/// `BATTEN_TEST_TRACED_REQUIRED`. The row says so with a `batten step untraced`
/// tool line, which this engine answers in-process and an older one cannot run,
/// so it keys nothing there and the step runs rather than being misread.
///
/// Fails by: the miss traced anyway (the command's `TracerPid` differs from
/// this test's own on a host with `strace`), the line keying nothing (no hit on
/// the unchanged rerun), or the declared input no longer moving the key.
///
/// THE TEST'S OWN TRACER IS THE BASELINE, NEVER `0` (CLOUD-2789): the suite
/// itself runs under `test:cargo`'s traced step in a lap, and `strace -f` hands
/// its tracer to every descendant, this case's command among them. What the row
/// promises is that `step run` attaches none of its own, so the command sees
/// exactly the tracer this process sees: `0` alone, `strace`'s pid in a lap.
#[test]
fn a_row_declared_untraced_runs_bare_hits_unchanged_and_misses_on_its_inputs() {
    let repo = Repo::new("untraced-row");
    repo.script(
        "tracerpid",
        "#!/bin/sh\ngrep TracerPid /proc/self/status >>bin/tracer.log 2>/dev/null || echo none >>bin/tracer.log\n",
    );
    let out = repo.run_step(&["untraced"], &["tracerpid"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    let seen = read(&repo.path("bin/tracer.log"));
    assert_eq!(seen.lines().count(), 1, "the miss ran the command: {seen}");
    if cfg!(target_os = "linux") {
        let own = read(Path::new("/proc/self/status"));
        let own = own
            .lines()
            .find(|line| line.starts_with("TracerPid"))
            .and_then(|line| line.split_whitespace().nth(1));
        assert_eq!(
            seen.split_whitespace().nth(1),
            own,
            "the declared-untraced miss ran under no tracer of its own: {seen}"
        );
    }
    let again = repo.run_step(&["untraced"], &["tracerpid"], &[]);
    assert!(
        answer_word(&common::stderr(&again)) == Some("hit"),
        "an unchanged tree hits: {}",
        common::stderr(&again)
    );
    assert_eq!(
        read(&repo.path("bin/tracer.log")).lines().count(),
        1,
        "a hit does not run the command"
    );
    repo.stage("two\n");
    let moved = repo.run_step(&["untraced"], &["tracerpid"], &[]);
    assert!(
        answer_word(&common::stderr(&moved)) == Some("miss"),
        "a declared input moving misses: {}",
        common::stderr(&moved)
    );
}

/// A STEP RUN ALREADY UNDER A TRACER RUNS UNTRACED (CLOUD-2784): ptrace takes
/// one tracer, so a second `strace` cannot attach. The read is undeclared, so a
/// run that tried to trace anyway fails either way — it could not attach, or it
/// saw the read — and only the untraced arm exits 0.
#[test]
fn a_step_run_already_under_a_tracer_runs_untraced() {
    let repo = Repo::new("trace-nested");
    common::write(&repo.dir, "other.txt", "other\n");
    common::git_in(&repo.dir, &["add", "other.txt"]);
    repo.script("readb", "#!/bin/sh\ncat input.txt other.txt >/dev/null\n");
    // NO TRACER ON THIS HOST: nothing is nested, and the plain run records.
    // Both arms assert; neither returns early (`silent_skip`).
    if let Some(strace) = batten::mutate::trace::Host::here().tracer() {
        nested_run_passes(&repo, &strace);
    } else {
        let (out, after) = repo.traced_run("readb");
        assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
        assert_eq!(after, "hit");
    }
}

/// `readb` run by batten under `strace -f`: the nested run is untraced.
fn nested_run_passes(repo: &Repo, strace: &str) {
    let out = common::task_bash(
        &repo.dir,
        &format!(
            "exec {strace} -f -qq -o /dev/null {} step run traced -- readb",
            common::batten_exe()
        ),
    )
    .env_remove("CI")
    .env_remove("BATTEN_STEP_RECEIPT_BYPASS")
    .env_remove("BATTEN_TASK_PID")
    .streamed_output()
    .expect("run batten under a tracer");
    assert_eq!(
        out.status.code(),
        Some(0),
        "a nested run is untraced and passes: {}",
        common::stderr(&out)
    );
    // UNTRACED, NOT TRACED BADLY: a nested run that tried a second tracer
    // could not attach, read its trace as unfinished and minted no receipt
    // (lap 27's survivors in `tracer`/`traced_already`), so the next run must
    // be a hit.
    let again = repo.run_step(&["traced"], &["readb"], &[]);
    assert_eq!(
        answer_word(&common::stderr(&again)),
        Some("hit"),
        "the nested run recorded its receipt: {}",
        common::stderr(&out)
    );
}

#[test]
fn a_probe_for_a_missing_path_outside_the_inputs_is_undeclared() {
    let repo = Repo::new("trace-probe");
    repo.script(
        "probe",
        "#!/bin/sh\ncat input.txt >/dev/null\ntest -e c\nexit 0\n",
    );
    let (out, after) = repo.traced_run("probe");
    if batten::mutate::trace::Host::here().tracer().is_some() {
        assert_eq!(out.status.code(), Some(2), "{}", common::stderr(&out));
        assert!(
            common::stderr(&out).contains("read 1 path(s) outside its inputs"),
            "{}",
            common::stderr(&out)
        );
        assert_eq!(after, "miss");
    } else {
        assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
        assert_eq!(after, "hit");
    }
}

#[test]
fn a_declared_ignored_or_outside_read_records_under_trace() {
    // `input.txt` is declared, `bin/taskfile` is git-ignored, `/etc/passwd` is
    // outside the worktree, and `.` is the root: none is undeclared.
    let repo = Repo::new("trace-declared");
    repo.script(
        "readok",
        "#!/bin/sh\ncat input.txt bin/taskfile /etc/passwd >/dev/null\ntest -d .\n",
    );
    let (out, after) = repo.traced_run("readok");
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert!(
        !common::stderr(&out).contains("outside its inputs"),
        "{}",
        common::stderr(&out)
    );
    assert_eq!(after, "hit", "traced or not, a declared run records");
}

/// A TWO-TREE STEP KEYS ITS BASE BY CONTENT (CLOUD-2787): `based` declares its
/// base half as `step base` over `src`, so a rebase onto a trunk commit that
/// touched only `docs` hits. `based-by-commit` keys the merge base's commit id,
/// the shape this replaces, and misses on the same rebase — which is what makes
/// the first assertion discriminate.
#[test]
fn a_rebase_onto_an_unrelated_trunk_commit_hits() {
    let repo = Repo::new("rebase-unrelated");
    common::write(&repo.dir, "src/a.rs", "fn a() {}\n");
    common::write(&repo.dir, "docs/a.md", "one\n");
    crate::common::commit_all(&repo.dir, "trunk");
    let branch = common::git_in(&repo.dir, &["rev-parse", "--abbrev-ref", "HEAD"]);
    common::git_in(&repo.dir, &["branch", "trunk"]);
    common::write(&repo.dir, "feature.txt", "work\n");
    common::git_in(&repo.dir, &["add", "feature.txt"]);
    common::git_in(&repo.dir, &["commit", "-qm", "feature"]);

    // THE LAP'S BASE, AS A LAP NAMES IT (CLOUD-2973): the merge base with
    // trunk, handed to every row through `BATTEN_LAP_BASE`.
    let lap_base = |repo: &Repo| {
        common::git_in(&repo.dir, &["merge-base", "HEAD", "trunk"])
            .trim()
            .to_owned()
    };
    let before = lap_base(&repo);
    let at = [("BATTEN_LAP_BASE", before.as_str())];
    for step in ["based", "based-by-commit"] {
        let first = repo.run_step(&[step], &["ok"], &at);
        assert_eq!(first_word(&first), "miss", "{}", common::stderr(&first));
        let again = repo.run_step(&[step], &["ok"], &at);
        assert_eq!(
            first_word(&again),
            "hit",
            "the premise: {}",
            common::stderr(&again)
        );
    }

    common::git_in(&repo.dir, &["checkout", "-q", "trunk"]);
    common::write(&repo.dir, "docs/a.md", "two\n");
    common::git_in(&repo.dir, &["commit", "-qam", "docs only"]);
    common::git_in(&repo.dir, &["checkout", "-q", &branch]);
    common::git_in(&repo.dir, &["rebase", "-q", "trunk"]);

    let after = lap_base(&repo);
    assert_ne!(
        after, before,
        "the premise: the rebase moved the lap's base"
    );
    let at = [("BATTEN_LAP_BASE", after.as_str())];
    let based = repo.run_step(&["based"], &["ok"], &at);
    assert_eq!(first_word(&based), "hit", "{}", common::stderr(&based));
    let by_commit = repo.run_step(&["based-by-commit"], &["ok"], &at);
    assert_eq!(
        first_word(&by_commit),
        "miss",
        "the control: a commit-id base moves on the same rebase: {}",
        common::stderr(&by_commit)
    );
}

// ---- a commit-metadata step keys its commits (CLOUD-2897) ------------------

/// This repository's own `[[step]]` row `id`, as a fixture authority holding it
/// alone: the case judges the row as declared, never a copy of it.
fn declared_step_table(id: &str) -> String {
    let authority: toml::Table = common::committed_config()
        .parse()
        .expect("this repository's batten.toml parses");
    let row = authority["step"]
        .as_array()
        .expect("a [[step]] table")
        .iter()
        .find(|row| row.get("id").and_then(toml::Value::as_str) == Some(id))
        .unwrap_or_else(|| panic!("a [[step]] row `{id}`"))
        .clone();
    // THE STUB'S EXIT CODE IS PASSED, NEVER KEYED: a unit sees only declared
    // variables (C6b), and a red replayed across a changed code is the case.
    let mut row = row;
    if let Some(tools) = row.get_mut("tools").and_then(toml::Value::as_array_mut) {
        tools.push(toml::Value::Array(
            STUB_CODE_PASSED
                .iter()
                .map(|word| toml::Value::String((*word).to_owned()))
                .collect(),
        ));
    }
    let mut table = toml::Table::new();
    table.insert(String::from("version"), toml::Value::Integer(1));
    table.insert(String::from("step"), toml::Value::Array(vec![row]));
    toml::to_string(&table).expect("the row renders")
}

/// A COMMIT-METADATA STEP KEYS WHAT IT JUDGES (CLOUD-2897). `commit-attribution`
/// judges each commit's author and committer identity and its message;
/// `commit-check` judges each message. Both are handed refs (`origin/main..HEAD`),
/// so a row keyed on files and tool versions alone keeps its key across a rewrite
/// that leaves the tree identical, and replays the verdict of commits that no
/// longer exist: measured on #1276, a committer rewrite replayed `commit own
/// refused` for the rewritten sha while `attribution check` over the range
/// exited 0.
///
/// Fails by: either row's key unmoved by a rewrite of exactly what it judges,
/// so the second run answers from the first run's failure instead of running.
#[test]
fn a_rewrite_of_what_a_commit_step_judges_misses_though_the_tree_is_identical() {
    // (row, the rewrite of only what that row judges)
    let rewrites: [(&str, &[&str]); 2] = [
        (
            "commit-attribution",
            &[
                "-c",
                "user.name=Owner",
                "-c",
                "user.email=owner@example.com",
                "commit",
                "-q",
                "--amend",
                "--no-edit",
                "--reset-author",
            ],
        ),
        (
            "commit-check",
            &[
                "commit",
                "-q",
                "--amend",
                "-m",
                "feat: the subject, rewritten",
            ],
        ),
    ];
    for (step, rewrite) in rewrites {
        let repo = Repo::new(&format!("commit-keyed-{step}"));
        common::write(&repo.dir, "batten.toml", &declared_step_table(step));
        // A `cargo` that answers its version, as the row's tool probe asks.
        common::write(&repo.dir, "bin/cargo", "#!/bin/sh\necho 'cargo 1.0.0'\n");
        // The row's own non-config input, tracked: the config is never an
        // input (CLOUD-2960), so without it the row's set resolves to nothing.
        common::write(&repo.dir, "schema/batten.schema.json", "{}\n");
        common::git_in(&repo.dir, &["add", "schema/batten.schema.json"]);
        common::git_in(&repo.dir, &["commit", "-qam", "the row"]);
        crate::common::set_ref(&repo.dir, "refs/remotes/origin/main", "HEAD");
        // THE LAP'S BASE (CLOUD-2973): the rows key `step base --log` over
        // `BATTEN_LAP_BASE..HEAD`, so every run names it as a lap does.
        let base = crate::common::head(&repo.dir);
        let base = base.trim();
        common::write(&repo.dir, "input.txt", "two\n");
        common::git_in(
            &repo.dir,
            &[
                "-c",
                "user.name=Vendor",
                "-c",
                "user.email=vendor@example.com",
                "commit",
                "-qam",
                "feat: the subject",
            ],
        );
        let tree = common::git_in(&repo.dir, &["rev-parse", "HEAD^{tree}"]);

        let refused = repo.run_step(
            &[step],
            &["red"],
            &[("STUB_CODE", "1"), ("BATTEN_LAP_BASE", base)],
        );
        assert_eq!(
            refused.status.code(),
            Some(1),
            "{step}: {}",
            common::stderr(&refused)
        );
        let replayed = repo.run_step(
            &[step],
            &["red"],
            &[("STUB_CODE", "0"), ("BATTEN_LAP_BASE", base)],
        );
        assert_eq!(
            read(&repo.path("bin/red.log")).lines().count(),
            1,
            "{step}: the premise: an unchanged range answers from its receipt: {}",
            common::stderr(&replayed)
        );

        common::git_in(&repo.dir, rewrite);
        assert_eq!(
            common::git_in(&repo.dir, &["rev-parse", "HEAD^{tree}"]),
            tree,
            "{step}: the rewrite leaves the tree identical"
        );
        let rerun = repo.run_step(
            &[step],
            &["red"],
            &[("STUB_CODE", "0"), ("BATTEN_LAP_BASE", base)],
        );
        assert_eq!(
            (
                rerun.status.code(),
                read(&repo.path("bin/red.log")).lines().count()
            ),
            (Some(0), 2),
            "{step}: a rewrite of what the step judges runs it again: {}",
            common::stderr(&rerun)
        );
    }
}

// ---- the write hazard (CLOUD-2786) -----------------------------------------
//
// The read half was already there: `record` refuses when the key moved while
// the step ran. A step that writes a declared input and restores it before it
// exits leaves the key unmoved, so only the trace can see it.

/// Fails by: a write to a declared input that was put back minting a receipt
/// (its verdict judged bytes the tree never held), the line not pointing at a
/// listing naming the input, or an untraced host refusing a run it cannot see.
#[test]
fn a_step_that_rewrites_a_declared_input_and_restores_it_takes_no_receipt() {
    let repo = Repo::new("trace-rewrite");
    repo.script(
        "rewrite",
        "#!/bin/sh\ncp input.txt bin/saved\necho changed >input.txt\ncp bin/saved input.txt\n",
    );
    let (out, after) = repo.traced_run("rewrite");
    assert_eq!(
        read(&repo.path("input.txt")),
        "one\n",
        "the premise: restored"
    );
    if batten::mutate::trace::Host::here().tracer().is_some() {
        let stderr = common::stderr(&out);
        assert_eq!(out.status.code(), Some(2), "{stderr}");
        let listing = stderr
            .lines()
            .find_map(|line| line.split_once("step run: traced wrote 1 declared input(s); read "))
            .map_or_else(
                || panic!("the line points at the listing: {stderr}"),
                |(_, at)| at.trim().to_owned(),
            );
        assert_eq!(
            batten::fsio::stream::source_text(&listing).unwrap(),
            "input.txt\n"
        );
        assert!(
            !stderr.contains("outside its inputs"),
            "the write is reported before any read: {stderr}"
        );
        assert_eq!(after, "miss", "a written input records nothing");
    } else {
        assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
        assert_eq!(after, "hit", "untraced, the step records as before");
    }
}

/// Fails by: a write under a git-ignored path that a declared pathspec
/// selects (a build's `target/`) read as a hazard, so no whole-tree step ever
/// recorded again.
#[test]
fn a_write_under_an_ignored_path_is_not_a_hazard() {
    let repo = Repo::new("trace-ignored-write");
    repo.script(
        "build",
        // A PLAIN `mkdir`, NEVER `-p`: coreutils' `-p` changes directory to
        // make each component, and a `chdir` leaves every bare relative path
        // in the trace unresolvable — the reader's stated limit, not this case.
        // `unlink` and `rmdir`, NEVER `rm -r`, for the same reason: `rm` is
        // whatever `PATH` resolves, and a hosted session puts a shell stand-in
        // first that changes directory (measured: two `chdir`s from it turned
        // this trace unread). The writes are the same two syscalls.
        "#!/bin/sh\ncat input.txt >/dev/null\nmkdir bin/out\necho artifact >bin/out/a\nunlink bin/out/a\nrmdir bin/out\n",
    );
    let out = repo.run_step(&["whole"], &["build"], &[]);
    let again = repo.run_step(&["whole"], &["build"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert!(
        !common::stderr(&out).contains("declared input(s)"),
        "{}",
        common::stderr(&out)
    );
    assert_eq!(
        answer_word(&common::stderr(&again)),
        Some("hit"),
        "traced or not, an ignored write records: {}",
        common::stderr(&out)
    );
}

// --- a failed run is a verdict too (CLOUD-2253) --------------------------------
//
// A receipt written only on success left a failed check with no record of its
// inputs, so a lap on a known-red tree re-ran the whole fan to say red again.

/// The `step run` of the `red` stub over `mystep`, exiting `code` if it runs.
fn red_run(repo: &Repo, code: &str, env: &[(&str, &str)]) -> Output {
    let mut env = env.to_vec();
    env.push(("STUB_CODE", code));
    repo.run_step(&["mystep"], &["red"], &env)
}

/// How many times the `red` stub has run.
fn red_runs(repo: &Repo) -> usize {
    read(&repo.path("bin/red.log")).lines().count()
}

/// Fails by: a failure leaving no receipt (the command re-runs and its new
/// code wins), the recorded code not the one returned, or the answer printing
/// the log's bytes rather than a pointer to them.
#[test]
fn a_failed_run_is_not_re_run_on_unchanged_inputs_and_returns_its_code() {
    let repo = Repo::new("red-kept");
    let first = red_run(&repo, "7", &[]);
    assert_eq!(first.status.code(), Some(2), "{}", common::stderr(&first));
    let again = red_run(&repo, "0", &[]);
    let err = common::stderr(&again);
    // The recorded 7 is the answer, folded to 2 at the verb (rule 5, CLOUD-2904);
    // the raw code stays in the pointer line asserted below.
    assert_eq!(again.status.code(), Some(2), "the recorded failure: {err}");
    assert_eq!(
        red_runs(&repo),
        1,
        "answered from the failure receipt: {err}"
    );
    assert_eq!(
        answer_word(&err),
        Some("red"),
        "the answer says red first: {err}"
    );
    let pointer = err
        .lines()
        .find_map(|line| line.strip_prefix("step run: mystep failed with exit 7; read "))
        .unwrap_or_else(|| panic!("the answer points at the failed run's log: {err}"));
    assert!(pointer.contains("stderr:"), "a capture handle: {pointer}");
    assert!(
        !err.contains("red detail"),
        "a pointer, never the log: {err}"
    );
}

/// Fails by: a failure receipt answering for inputs it never judged.
#[test]
fn a_changed_input_re_runs_a_failed_step() {
    let repo = Repo::new("red-moved");
    assert_eq!(red_run(&repo, "7", &[]).status.code(), Some(2));
    repo.stage("two\n");
    let out = red_run(&repo, "0", &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert_eq!(red_runs(&repo), 2);
}

/// Fails by: a failure receipt another engine wrote replayed as this engine's
/// verdict through the key lookup (CLOUD-3050). Measured 8 Dec: the
/// `engine-pin-check` red the `a466fdb` engine wrote replayed under the
/// `2ca4ed5d` engine, which passes the same command, so its fix never ran.
#[test]
fn another_engines_red_runs_the_step_again() {
    let repo = Repo::new("red-engine");
    assert_eq!(red_run(&repo, "7", &[]).status.code(), Some(2));
    let units = batten_facts::unit_store::open(&repo.dir.join(STORE).join("units.redb"))
        .expect("open the unit store");
    let receipts: Vec<_> = units
        .scan(batten_facts::unit_store::STEP)
        .unwrap()
        .into_iter()
        .filter(|row| crate::unit_store::is_receipt(&row.key))
        .collect();
    assert_eq!(receipts.len(), 1, "one failure receipt");
    let body = String::from_utf8(receipts[0].value.clone()).unwrap();
    assert!(
        body.lines().any(|line| line.starts_with("engine ")),
        "{body}"
    );
    let foreign: String = body
        .lines()
        .map(|line| {
            if line.starts_with("engine ") {
                "engine v0.0.0-another\n".to_owned()
            } else {
                format!("{line}\n")
            }
        })
        .collect();
    units
        .delete(batten_facts::unit_store::STEP, &receipts[0].key)
        .unwrap();
    units
        .put(
            batten_facts::unit_store::STEP,
            &receipts[0].key,
            foreign.as_bytes(),
            "-",
        )
        .unwrap();
    drop(units);
    let again = red_run(&repo, "0", &[]);
    assert_eq!(again.status.code(), Some(0), "{}", common::stderr(&again));
    assert_eq!(red_runs(&repo), 2, "another engine's red is a miss");
    // THE PASS IT WROTE IS THE KEY'S VERDICT: the other engine's red beside it
    // makes no flaky unit (A7), so the next run is a green hit.
    let hit = red_run(&repo, "7", &[]);
    assert_eq!(hit.status.code(), Some(0), "{}", common::stderr(&hit));
    assert_eq!(red_runs(&repo), 2, "the pass answers; nothing runs");
}

/// Fails by: the bypass answered from a failure receipt, or a bypassed run
/// writing a receipt over the failure.
#[test]
fn the_bypass_re_runs_a_failed_step() {
    let repo = Repo::new("red-bypass");
    assert_eq!(red_run(&repo, "7", &[]).status.code(), Some(2));
    let bypassed = red_run(&repo, "0", &[("BATTEN_STEP_RECEIPT_BYPASS", "1")]);
    assert_eq!(
        bypassed.status.code(),
        Some(0),
        "{}",
        common::stderr(&bypassed)
    );
    assert_eq!(red_runs(&repo), 2, "the bypass forces a run");
    let after = red_run(&repo, "0", &[]);
    assert_eq!(
        after.status.code(),
        Some(2),
        "a bypassed pass records nothing: the failure, folded to 2 (rule 5)"
    );
    assert_eq!(red_runs(&repo), 2);
}

/// Fails by: a failure receipt the engine released before it (which reads the
/// key as the last field of the first line) would read as a PASS.
#[test]
fn a_failure_receipt_never_reads_as_a_pass_to_the_key_reader() {
    let repo = Repo::new("red-shape");
    assert_eq!(red_run(&repo, "7", &[]).status.code(), Some(2));
    let receipts = repo.receipts();
    assert_eq!(receipts.len(), 1, "{receipts:?}");
    let body = receipts[0].clone();
    let first = body.lines().next().unwrap_or_default();
    let key = first.split_whitespace().nth(2).unwrap_or_default();
    assert_eq!(key.len(), 64, "the key rides the first line: {body}");
    assert_ne!(first.split_whitespace().last(), Some(key), "{body}");
}

/// What in a `tests/it` module's source makes one of its cases reach a tracer
/// (CLOUD-2789): the case asks itself, or it spawns a `step run` (which traces
/// a miss) or a mutation sweep (whose reach traces each case).
const REACHES_A_TRACER: [&str; 6] = [
    "common::traced()",
    "trace::Host::here()",
    "\"step\", \"run\"",
    "\"mutate\"",
    "RUN_ARG",
    "__mutate-schema",
];

/// Every `tests/it` module whose source holds a [`REACHES_A_TRACER`] marker,
/// sorted.
fn modules_reaching_a_tracer() -> Vec<String> {
    let dir = common::at_root("crates/batten/tests/it");
    let mut out: Vec<String> = std::fs::read_dir(&dir)
        .expect("list tests/it")
        .map(|entry| entry.expect("a tests/it entry").path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
        .filter(|path| path.file_stem().is_some_and(|stem| stem != "main"))
        .filter(|path| {
            let source = batten::fsio::stream::source_text(path).expect("read a tests/it module");
            REACHES_A_TRACER
                .iter()
                .any(|marker| source.contains(marker))
        })
        .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
        .collect();
    out.sort();
    out
}

/// THE TRACED LANE RUNS EVERY MODULE THAT REACHES A TRACER, as CI's `ci` job
/// does (CLOUD-2789). There, under `CI=true`, the suite runs outside `step run`
/// and each such case takes its traced branch; locally the suite runs under
/// `step run`'s tracer and takes only the fallback, so `test:traced` is the
/// one local place those branches run.
///
/// THE LANE SETS NO `CI` (CLOUD-2789): cargo tracks the `CI` that
/// `ra_ap_stdx` reads at compile time, so a lane-wide `CI=true` rebuilt seven
/// crates against `test:cargo` once each way per lap. A case whose branch
/// depends on a runtime `CI` sets or clears it on what it spawns.
///
/// Fails by: a module that reaches a tracer missing from the lane (its traced
/// branch first judged on CI), a module the lane names that no longer does, the
/// lane setting `CI` for its whole build again, or the required-trace guard
/// dropped.
#[test]
fn the_traced_lane_runs_every_module_that_reaches_a_tracer() {
    // THE `test:traced` STEP ROW (CLOUD-2974): the task it replaced is gone, and
    // the env it set is the row's `env` prefix.
    let rows = common::committed_steps();
    let argv: Vec<&str> = rows
        .iter()
        .find(|row| row["id"].as_str() == Some("test:traced"))
        .expect("a `test:traced` row")["run"]
        .as_array()
        .expect("the row's `run`")
        .iter()
        .filter_map(toml::Value::as_str)
        .collect();
    // ONE FILTERSET OVER `--workspace` (CLOUD-2907): the lane shares
    // `test:cargo`'s archive, so it names the `it` binary and each module
    // inside the expression, never as `--test it` and one word per module.
    let filter = argv
        .iter()
        .find(|word| word.contains("binary_id(batten::it)"))
        .unwrap_or_else(|| panic!("a `test:traced` filterset over the `it` binary: {argv:?}"));
    let mut named: Vec<String> = filter
        .split("test(~")
        .skip(1)
        .filter_map(|rest| rest.split_once("::)").map(|(module, _)| module.to_owned()))
        .collect();
    named.sort();
    assert_eq!(named, modules_reaching_a_tracer());
    let env: Vec<&str> = match argv.first() {
        Some(&"env") => argv[1..]
            .iter()
            .take_while(|word| word.contains('='))
            .copied()
            .collect(),
        _ => Vec::new(),
    };
    assert!(
        !env.iter().any(|pair| pair.starts_with("CI=")),
        "the lane's env carries no `CI`, so its build is the suite's: {env:?}"
    );
    assert!(
        env.contains(&format!("{}=1", common::TRACED_REQUIRED).as_str()),
        "the lane requires its trace: {env:?}"
    );
}

#[cfg(unix)]
mod killed_run {
    use super::*;

    // ---- a killed run is ended by the next start (CLOUD-2955) -------------------
    //
    // Each case drives `step run` over a body that loops: it appends its pid and a
    // counter to a marker file and to a FIFO the case reads, so "two lines in" is a
    // pipe read, never a clock. The FIFO's read end is held for the case's life, so
    // the body never dies of SIGPIPE on its own; the guard kills what is left.
    // Linux only: liveness is read off `/proc`, where a zombie is not alive.

    /// The looping body: its pid and a counter to `$MARK` and to `$TICK`.
    const LOOP: &str = "#!/bin/sh\nexec 3>\"$TICK\"\ni=0\nwhile :; do\n  i=$((i+1))\n  echo \"$$ $i\" >>\"$MARK\"\n  echo \"$$ $i\" >&3\n  sleep 0.1\ndone\n";

    /// One looping run under way: the `step run` child, the FIFO's read end, the
    /// marker, and the body's pid, which leads its group where the body has one.
    struct Looping {
        child: std::process::Child,
        ticks: std::io::BufReader<std::fs::File>,
        mark: PathBuf,
        tick: PathBuf,
        body: u32,
    }

    impl Drop for Looping {
        fn drop(&mut self) {
            // Whatever the case left: the body, its group, the `step run`.
            let _ = self.child.kill();
            let _ = self.child.wait();
            for pid in group_members(self.body)
                .into_iter()
                .chain(std::iter::once(self.body))
            {
                if let Some(pid) = rustix::process::Pid::from_raw(i32::try_from(pid).unwrap_or(0)) {
                    let _ = rustix::process::kill_process(pid, rustix::process::Signal::KILL);
                }
            }
            let _ = std::fs::remove_file(&self.tick);
        }
    }

    impl Looping {
        /// The next line the body wrote to the FIFO.
        fn tick(&mut self) -> String {
            use std::io::BufRead as _;
            let mut line = String::new();
            self.ticks.read_line(&mut line).expect("read a tick");
            assert!(!line.is_empty(), "the body ended before its tick");
            line
        }

        fn signal(&self, signal: rustix::process::Signal) {
            let pid = rustix::process::Pid::from_raw(i32::try_from(self.child.id()).unwrap())
                .expect("a pid");
            rustix::process::kill_process(pid, signal).expect("signal `step run`");
        }
    }

    impl Repo {
        /// `step run <step> -- loop`, its body two ticks in.
        fn looping(&self, step: &str, name: &str) -> Looping {
            self.script("loop", LOOP);
            let mark = self.dir.with_extension(format!("{name}.mark"));
            let tick = self.dir.with_extension(format!("{name}.tick"));
            let _ = std::fs::remove_file(&mark);
            let _ = std::fs::remove_file(&tick);
            mkfifo(&tick);
            let child = self
                .live_step_command(&[step], &["loop"], &Self::loop_env(&mark, &tick))
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .expect("spawn `step run`");
            // Opening the read end waits for the body to open the write end.
            let ticks = std::io::BufReader::new(std::fs::File::open(&tick).expect("open the FIFO"));
            let mut run = Looping {
                child,
                ticks,
                mark,
                tick,
                body: 0,
            };
            let first = run.tick();
            run.body = first
                .split_whitespace()
                .next()
                .and_then(|pid| pid.parse().ok())
                .expect("the body's pid");
            let _ = run.tick();
            run
        }

        fn loop_env(mark: &Path, tick: &Path) -> Vec<(String, String)> {
            vec![
                ("MARK".to_owned(), mark.to_string_lossy().into_owned()),
                ("TICK".to_owned(), tick.to_string_lossy().into_owned()),
            ]
        }

        /// `step run <step> -- <command>` as a command not yet run, set up as
        /// [`Repo::batten`] sets it up.
        fn step_command(
            &self,
            step: &[&str],
            command: &[&str],
            env: &[(String, String)],
        ) -> common::Batten {
            self.step_command_on(common::batten(), step, command, env)
        }

        /// [`Repo::step_command`] on the built binary, for a run the case kills
        /// or races.
        fn live_step_command(
            &self,
            step: &[&str],
            command: &[&str],
            env: &[(String, String)],
        ) -> common::Batten {
            // PROCESS-BOUNDARY: a live `step run`, killed or raced
            let door = common::spawned_batten();
            self.step_command_on(door, step, command, env)
        }

        fn step_command_on(
            &self,
            mut invocation: common::Batten,
            step: &[&str],
            command: &[&str],
            env: &[(String, String)],
        ) -> common::Batten {
            let inherited =
                std::ffi::OsString::from(batten_ambient::host::var("PATH").unwrap_or_default());
            let path = std::env::join_paths(
                std::iter::once(self.dir.join("bin")).chain(std::env::split_paths(&inherited)),
            )
            .expect("a joinable PATH");
            invocation
                .args(["step", "run"])
                .args(step)
                .arg("--")
                .args(command)
                .current_dir(&self.dir)
                .env("PATH", path)
                .env_remove("CI")
                .env_remove("BATTEN_STEP_RECEIPT_BYPASS")
                .env_remove("BATTEN_TASK_PID");
            for (name, value) in env {
                invocation.env(name, value);
            }
            invocation
        }

        /// `step run <step> -- sh -c <script>` to its end, `$MARK` set.
        fn run_script(&self, step: &str, script: &str, env: &[(String, String)]) -> Output {
            self.step_command(&[step], &["sh", "-c", script], env)
                .streamed_output()
                .expect("run `step run`")
        }

        /// The step trace files under the git dir, listings aside.
        fn traces(&self) -> Vec<String> {
            let mut found: Vec<String> = std::fs::read_dir(self.path(".git"))
                .unwrap()
                .filter_map(|entry| entry.unwrap().file_name().into_string().ok())
                .filter(|name| {
                    name.starts_with("batten-step-trace-")
                        && name.rsplit('.').next() == Some("trace")
                })
                .collect();
            found.sort();
            found
        }
    }

    fn mkfifo(path: &Path) {
        crate::common::fifo(path);
    }

    /// `/proc/<pid>/stat`'s state and process group, or `None` for no process.
    fn stat(pid: u32) -> Option<(char, u32)> {
        let body = batten::fsio::stream::source_text(format!("/proc/{pid}/stat")).ok()?;
        // The command name is parenthesised and may hold spaces: read after it.
        let rest = &body[body.rfind(')')? + 1..];
        let mut fields = rest.split_whitespace();
        let state = fields.next()?.chars().next()?;
        let _ppid = fields.next()?;
        let group = fields.next()?.parse().ok()?;
        Some((state, group))
    }

    /// Whether `pid` is a process that has not exited: a zombie has.
    fn alive(pid: u32) -> bool {
        stat(pid).is_some_and(|(state, _)| state != 'Z')
    }

    /// Every live process whose group is `group`.
    fn group_members(group: u32) -> Vec<u32> {
        std::fs::read_dir("/proc")
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok())
            .filter(|pid| stat(*pid).is_some_and(|(state, of)| of == group && state != 'Z'))
            .collect()
    }

    /// Wait, on each member's exit and never a clock, until `group` has no live
    /// process. A group that never empties hangs the case, and the suite's cut
    /// reports that as the failure it is.
    fn await_group_gone(group: u32) {
        loop {
            let members = group_members(group);
            if members.is_empty() {
                return;
            }
            for pid in members {
                let Some(pid) = rustix::process::Pid::from_raw(i32::try_from(pid).unwrap()) else {
                    continue;
                };
                let Ok(fd) = rustix::process::pidfd_open(pid, rustix::process::PidfdFlags::empty())
                else {
                    continue;
                };
                let mut fds = [rustix::event::PollFd::new(
                    &fd,
                    rustix::event::PollFlags::IN,
                )];
                while rustix::event::poll(&mut fds, None).is_err() {}
            }
        }
    }

    /// Fails by: a killed run's body still alive once the next run of its step
    /// has started and ended, or the old body writing after the new one.
    #[test]
    fn a_killed_step_run_leaves_no_body_alive_once_the_next_one_starts() {
        if !cfg!(target_os = "linux") {
            return;
        }
        let repo = Repo::new("killed-run");
        let mut first = repo.looping("mystep", "killed");
        first.signal(rustix::process::Signal::KILL);
        let _ = first.child.wait();
        assert!(
            alive(first.body),
            "the defect's precondition: the body outlives a killed `step run`"
        );
        let env = Repo::loop_env(&first.mark, &first.tick);
        let out = repo.run_script("mystep", "echo \"$$ second\" >>\"$MARK\"", &env);
        assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
        assert!(
            !alive(first.body),
            "the next start ended the last run's body"
        );
        assert!(
            group_members(first.body).is_empty(),
            "and every process of its group"
        );
        let marks = read(&first.mark);
        assert!(
            marks
                .lines()
                .last()
                .is_some_and(|line| line.ends_with(" second")),
            "nothing was written after the second body's line: {marks}"
        );
        assert_eq!(repo.receipts().len(), 1, "exactly one receipt");
    }

    /// **A KILLED STEP LEAVES A RECORD AND THE RERUN RUNS ONLY WHAT IS OWED**
    /// (CLOUD-3044). The record is written when the step starts, owing its
    /// unit; a `SIGKILL` mid-run leaves it so. The rerun of the same command
    /// spawns it once and closes the record; a third run spawns nothing.
    ///
    /// Fails by: the record written only when the step ends (none left by the
    /// kill), or an owed record read as decided (the rerun skipping the work).
    #[test]
    fn a_killed_step_leaves_a_record_and_the_rerun_runs_only_what_is_owed() {
        if !cfg!(target_os = "linux") {
            return;
        }
        let repo = Repo::new("at-commit-killed");
        let mut first = repo.looping("atcommit", "atkilled");
        first.signal(rustix::process::Signal::KILL);
        let _ = first.child.wait();
        let records = repo.step_records();
        assert_eq!(records.len(), 1, "{records:?}");
        assert!(records[0].contains("\nowed 1"), "{records:?}");
        assert!(repo.at_commit_entries().is_empty(), "nothing closed");
        // The same argv, a body that ends.
        repo.script("loop", "#!/bin/sh\necho done >>\"$MARK\"\n");
        let env = Repo::loop_env(&first.mark, &first.tick);
        let done = || {
            read(&first.mark)
                .lines()
                .filter(|line| *line == "done")
                .count()
        };
        let out = repo
            .step_command(&["atcommit"], &["loop"], &env)
            .streamed_output()
            .expect("rerun");
        assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
        assert_eq!(done(), 1, "the owed unit ran once");
        assert_eq!(repo.at_commit_entries().len(), 1, "the record closed");
        let out = repo
            .step_command(&["atcommit"], &["loop"], &env)
            .streamed_output()
            .expect("third run");
        assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
        assert_eq!(done(), 1, "nothing owed, nothing spawned");
    }

    /// **A STEP KILLED WAITING ON THE STEP LOCK LEAVES THE LOCK TO ITS
    /// HOLDER** (CLOUD-2970 part 9). A second `step run` of a step whose live
    /// run holds the lock is killed with `SIGKILL` at whatever instant; the
    /// holder's body still runs and still ticks, and its run still records.
    ///
    /// Fails by: a waiter that ends the live holder's group (the dead-holder
    /// arm taken over a live one), or a killed wait that frees the lock.
    #[test]
    fn a_step_killed_waiting_on_the_step_lock_leaves_the_lock_to_its_holder() {
        if !cfg!(target_os = "linux") {
            return;
        }
        let repo = Repo::new("killed-waiter");
        let mut holder = repo.looping("mystep", "holder");
        let mut waiter = repo
            .live_step_command(&["mystep"], &["true"], &[])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn the waiting `step run`");
        let _ = holder.tick();
        let pid =
            rustix::process::Pid::from_raw(i32::try_from(waiter.id()).unwrap()).expect("a pid");
        rustix::process::kill_process(pid, rustix::process::Signal::KILL)
            .expect("SIGKILL the waiter");
        let _ = waiter.wait();
        assert!(
            alive(holder.body),
            "the holder's body outlives the killed waiter"
        );
        let _ = holder.tick();
    }

    /// Fails by: a second run of a step whose first runner was killed starting
    /// its body while the first's body still runs.
    #[test]
    fn two_runs_of_one_step_never_overlap() {
        if !cfg!(target_os = "linux") {
            return;
        }
        let repo = Repo::new("overlap");
        let mut first = repo.looping("mystep", "overlap");
        let mut env = Repo::loop_env(&first.mark, &first.tick);
        let seen = repo.dir.with_extension("overlap.seen");
        let _ = std::fs::remove_file(&seen);
        env.push(("SEEN".to_owned(), seen.to_string_lossy().into_owned()));
        env.push(("FIRST".to_owned(), first.body.to_string()));
        // The second's body says whether the first's body is alive as it starts.
        let script = "s=$(sed 's/.*) //' /proc/$FIRST/stat 2>/dev/null | cut -d' ' -f1); \
                      if [ -n \"$s\" ] && [ \"$s\" != Z ]; then echo overlap; else echo alone; fi >\"$SEEN\"";
        let second = repo
            .live_step_command(&["mystep"], &["sh", "-c", script], &env)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn the second `step run`");
        first.signal(rustix::process::Signal::KILL);
        let _ = first.child.wait();
        let mut second = second;
        let status = second.wait().expect("the second `step run` ends");
        assert!(status.success(), "{status:?}");
        assert_eq!(
            read(&seen).trim(),
            "alone",
            "the second body ran only once the first's group was gone"
        );
        assert!(group_members(first.body).is_empty());
    }

    /// Fails by: two runs sharing one trace path, a dead run's trace left behind,
    /// or the tracer outliving its killed tracee.
    #[test]
    fn a_trace_is_one_runs_and_a_dead_runs_trace_is_removed() {
        if !cfg!(target_os = "linux") {
            return;
        }
        let repo = Repo::new("trace-per-run");
        let traced = batten::mutate::trace::Host::here().tracer().is_some();
        let mut first = repo.looping("traced", "traced");
        first.signal(rustix::process::Signal::KILL);
        let _ = first.child.wait();
        let left = repo.traces();
        let mut env = Repo::loop_env(&first.mark, &first.tick);
        let seen = repo.dir.with_extension("traced.seen");
        let _ = std::fs::remove_file(&seen);
        env.push(("SEEN".to_owned(), seen.to_string_lossy().into_owned()));
        let script = "for f in .git/batten-step-trace-*.trace; do [ -e \"$f\" ] || continue; \
                      echo \"== $f\"; cat \"$f\"; done >\"$SEEN\"";
        let out = repo.run_script("traced", script, &env);
        assert!(
            repo.traces().is_empty(),
            "no trace outlives its run: {:?}",
            repo.traces()
        );
        if traced {
            assert_eq!(
                left.len(),
                1,
                "a killed traced run leaves its trace: {left:?}"
            );
            let body = read(&seen);
            let headers: Vec<&str> = body
                .lines()
                .filter(|line| line.starts_with("== "))
                .collect();
            assert_eq!(headers.len(), 1, "the run saw one trace, its own: {body}");
            assert!(
                !headers[0].ends_with(&left[0]),
                "the next run traced to a different path: {body}"
            );
            let first_pid = format!("{} ", first.body);
            assert!(
                !body.lines().any(|line| line.starts_with(&first_pid)),
                "the run's trace holds no line of the first body: {body}"
            );
            let tracer_left = std::fs::read_dir("/proc")
                .unwrap()
                .flatten()
                .filter_map(|entry| entry.file_name().to_str()?.parse::<u32>().ok())
                .filter(|pid| alive(*pid))
                .any(|pid| {
                    batten::fsio::stream::source_bytes(format!("/proc/{pid}/cmdline"))
                        .is_ok_and(|cmd| String::from_utf8_lossy(&cmd).contains(&left[0]))
                });
            assert!(!tracer_left, "the first run's tracer ended with its tracee");
        } else {
            assert!(left.is_empty(), "untraced, a run writes no trace: {left:?}");
            assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
        }
    }

    /// Fails by: a terminated `step run` leaving its body running, or exiting 0.
    #[test]
    fn a_terminated_step_run_takes_its_body_with_it() {
        if !cfg!(target_os = "linux") {
            return;
        }
        let repo = Repo::new("terminated");
        let mut run = repo.looping("mystep", "terminated");
        run.signal(rustix::process::Signal::TERM);
        let status = run.child.wait().expect("`step run` ends");
        assert!(
            !status.success(),
            "a terminated `step run` is not a pass: {status:?}"
        );
        assert!(!alive(run.body), "the body went with it");
        await_group_gone(run.body);
    }
}

/// THE CONFIG REACHES A KEY ONLY THROUGH THE PARTS A ROW READS (CLOUD-2960):
/// three rows keyed on the whole tree, one declaring no config part, one
/// declaring `rule` and one every part. Before, the config was the whole
/// file's index entry under every row's `inputs`, so any edit to it moved all
/// three.
const CONFIG_ROWS: &str = r#"version = 1

[[rule]]
id = "no-fixture-secrets"
kind = "forbid"
glob = "**/*.secret"
pattern = "hunter2"
severity = "deny"

[[step]]
id = "cfg-none"
inputs = ["."]
tools = [["toolv"]]

[[step]]
id = "cfg-rule"
inputs = ["."]
tools = [["toolv"], ["batten", "step", "config", "--", "rule"]]

[[step]]
id = "cfg-all"
inputs = ["."]
tools = [["toolv"], ["batten", "step", "config"]]

[[step]]
id = "traced-config"
inputs = ["input.txt"]
tools = [["toolv"], ["batten", "step", "config", "--", "rule"]]
"#;

const CONFIG_STEPS: [&str; 3] = ["cfg-none", "cfg-rule", "cfg-all"];

/// A row keyed on the bare config line, whose command records reading the
/// `rule` part as a batten child would (CLOUD-2784).
const READS_RULE: &str = r#"
[[step]]
id = "cfgread"
inputs = ["input.txt"]
tools = [["toolv"], ["batten", "step", "untraced"], ["batten", "step", "config"]]
"#;

/// The command [`READS_RULE`]'s row runs: it appends `rule` to the reads file.
const RECORDS_RULE: [&str; 3] = ["sh", "-c", "echo rule >>\"$BATTEN_CONFIG_READS\""];

/// Fails by: the bare config line keying every part, so an edit to a part the
/// run never read (another `[[step]]` row) misses; or the observed set
/// standing in for the parts the run did read, so an edit to `rule` hits.
#[test]
fn a_bare_config_line_keys_the_parts_its_run_read() {
    let repo = Repo::with_config("config-reads", &format!("{CONFIG_ROWS}{READS_RULE}"));
    let answer = |repo: &Repo| {
        let out = repo.run_step(&["cfgread"], &RECORDS_RULE, &[]);
        assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
        answer_word(&common::stderr(&out))
            .unwrap_or_default()
            .to_owned()
    };
    assert_eq!(answer(&repo), "miss", "no receipt yet");
    // THE FIRST NARROWED KEY differs from the every-part one it was recorded
    // under, so one more run settles it.
    answer(&repo);
    assert_eq!(answer(&repo), "hit", "the narrowed key is stable");
    repo.commit_config(&format!(
        "{CONFIG_ROWS}{READS_RULE}\n[[step]]\nid = \"unread\"\ninputs = [\"input.txt\"]\ntools = [[\"toolv\"]]\n"
    ));
    assert_eq!(answer(&repo), "hit", "a part the run never read moved");
    repo.commit_config(
        &format!("{CONFIG_ROWS}{READS_RULE}")
            .replace("pattern = \"hunter2\"", "pattern = \"hunter3\""),
    );
    assert_eq!(answer(&repo), "miss", "the part the run read moved");
}

/// A RUN THAT READ WHICH ROWS ARE UNRESOLVABLE READ THE WHOLE CONFIG: every
/// table's keys decide it, so an edit to any table misses. Fails by: the part
/// keyed alone, which kept `config-loads` on one key through an unknown
/// `[mutate]` key added and removed, replaying a stale failure
/// (`4def7541b26c`, 12 Dec).
#[test]
fn a_run_that_read_the_unresolvable_rows_keys_every_part() {
    let repo = Repo::with_config("config-reads-whole", &format!("{CONFIG_ROWS}{READS_RULE}"));
    let reads_unresolvable = ["sh", "-c", "echo unresolvable >>\"$BATTEN_CONFIG_READS\""];
    let answer = |repo: &Repo| {
        let out = repo.run_step(&["cfgread"], &reads_unresolvable, &[]);
        assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
        answer_word(&common::stderr(&out))
            .unwrap_or_default()
            .to_owned()
    };
    answer(&repo);
    answer(&repo);
    assert_eq!(answer(&repo), "hit", "the key is stable");
    repo.commit_config(&format!(
        "{CONFIG_ROWS}{READS_RULE}\n[[step]]\nid = \"unread\"\ninputs = [\"input.txt\"]\ntools = [[\"toolv\"]]\n"
    ));
    assert_eq!(answer(&repo), "miss", "any table moved");
}

impl Repo {
    /// [`Repo::new`] over `config` rather than [`TABLE`], committed.
    fn with_config(name: &str, config: &str) -> Self {
        let repo = Self::new(name);
        repo.commit_config(config);
        repo
    }

    /// `config` written as the committed authority, staged and committed.
    fn commit_config(&self, config: &str) {
        common::write(&self.dir, "batten.toml", config);
        common::git_in(&self.dir, &["add", "batten.toml"]);
        common::git_in(&self.dir, &["commit", "-qm", "config"]);
    }

    /// Each of [`CONFIG_STEPS`] checked and recorded: each must key, and miss.
    fn record_config_steps(&self) {
        for step in CONFIG_STEPS {
            assert_eq!(
                self.check(&[step]),
                "miss",
                "{step} keys and has no receipt yet"
            );
            let recorded = self.record_with(&[step], &[]);
            assert_eq!(
                recorded.status.code(),
                Some(0),
                "{step} records: {}",
                common::stderr(&recorded)
            );
            assert_eq!(self.check(&[step]), "hit", "{step} hits once recorded");
        }
    }

    /// The first word `step check` answers each of [`CONFIG_STEPS`] with.
    fn config_answers(&self) -> Vec<String> {
        CONFIG_STEPS
            .iter()
            .map(|step| self.check(&[step]))
            .collect()
    }
}

/// Fails by: the config file's own index entry keying a row through `inputs`
/// (all three miss), or the `engine` pin being part of a `step config` digest
/// (the every-part row misses).
#[test]
fn the_engine_pin_moves_no_step_key() {
    let repo = Repo::with_config("config-pin", CONFIG_ROWS);
    repo.record_config_steps();
    let pinned = CONFIG_ROWS.replacen(
        "version = 1\n",
        &format!(
            "version = 1\nengine = {{ release = \"{}\" }}\n",
            // The pin names the build under test (#1276): no variable makes a
            // dev build answer its package's release.
            batten::engine::release()
        ),
        1,
    );
    repo.commit_config(&pinned);
    assert_eq!(repo.config_answers(), ["hit", "hit", "hit"]);
}

/// Fails by: a row's `journal`, or a row that only schedules, reaching the
/// `step` part's digest or the file's index entry.
#[test]
fn a_steps_scheduling_moves_no_step_key() {
    let repo = Repo::with_config("config-schedule", CONFIG_ROWS);
    repo.record_config_steps();
    let scheduled = format!(
        "{}\n[[step]]\nid = \"only-schedules\"\ngroup = \"g\"\nrun = [\"bin/ok\"]\ndepends_on = []\n",
        CONFIG_ROWS.replacen(
            "id = \"cfg-rule\"\n",
            "id = \"cfg-rule\"\njournal = \"nextest\"\n",
            1
        )
    );
    repo.commit_config(&scheduled);
    assert_eq!(repo.config_answers(), ["hit", "hit", "hit"]);
}

/// Fails by: the digest reading the file's bytes or its order rather than the
/// parsed parts.
#[test]
fn a_comment_in_the_config_moves_no_step_key() {
    let repo = Repo::with_config("config-comment", CONFIG_ROWS);
    repo.record_config_steps();
    let (head, steps) = CONFIG_ROWS
        .split_once("\n[[step]]\n")
        .expect("the fixture has a rule before its steps");
    let (_, rule) = head
        .split_once("\n\n")
        .expect("the rule follows the version");
    let reordered = format!("# a comment\nversion = 1\n\n[[step]]\n{steps}\n{rule}\n");
    assert_ne!(reordered, CONFIG_ROWS);
    repo.commit_config(&reordered);
    assert_eq!(repo.config_answers(), ["hit", "hit", "hit"]);
}

/// Fails by: a part reaching a row that does not name it (the no-part row
/// misses), or a named part not reaching a row that does (the `rule` or the
/// every-part row hits).
#[test]
fn a_rule_edit_moves_only_the_rows_that_declare_rules() {
    let repo = Repo::with_config("config-rule", CONFIG_ROWS);
    repo.record_config_steps();
    repo.commit_config(&CONFIG_ROWS.replacen("pattern = \"hunter2\"", "pattern = \"hunter3\"", 1));
    assert_eq!(repo.config_answers(), ["hit", "miss", "miss"]);
}

/// [`CONFIG_ROWS`] plus a row keyed on the config's raw text.
fn raw_rows() -> String {
    format!(
        "{CONFIG_ROWS}\n[[step]]\nid = \"cfg-raw\"\ninputs = [\".\"]\ntools = [[\"toolv\"], [\"batten\", \"step\", \"config\", \"--raw\"]]\n"
    )
}

impl Repo {
    /// Records `cfg-raw` and `cfg-all`, each hitting once recorded.
    fn record_raw_steps(&self) {
        for step in ["cfg-raw", "cfg-all"] {
            assert_eq!(
                self.check(&[step]),
                "miss",
                "{step} keys and has no receipt yet"
            );
            let recorded = self.record_with(&[step], &[]);
            assert_eq!(
                recorded.status.code(),
                Some(0),
                "{step} records: {}",
                common::stderr(&recorded)
            );
            assert_eq!(self.check(&[step]), "hit", "{step} hits once recorded");
        }
    }
}

/// Fails by: the raw form stripping scheduling fields as the parsed parts do
/// (`cfg-raw` hits), or the parsed parts reading them (`cfg-all` misses).
#[test]
fn a_gate_rows_scheduling_edit_moves_the_raw_config_rows() {
    let rows = raw_rows();
    let repo = Repo::with_config("config-raw-schedule", &rows);
    repo.record_raw_steps();
    repo.commit_config(&format!(
        "{rows}\n[[step]]\nid = \"only-schedules\"\ngroup = \"g\"\nrun = [\"bin/ok\"]\ndepends_on = []\n"
    ));
    assert_eq!(
        [repo.check(&["cfg-raw"]), repo.check(&["cfg-all"])],
        ["miss", "hit"]
    );
}

/// Fails by: the raw form hashing the `engine` pin (`cfg-raw` misses), or
/// `--raw` not parsing as a config line (it keys nothing and never hits).
#[test]
fn a_pin_bump_moves_no_raw_config_row() {
    let rows = raw_rows();
    let repo = Repo::with_config("config-raw-pin", &rows);
    repo.record_raw_steps();
    repo.commit_config(&rows.replacen(
        "version = 1\n",
        &format!(
            "version = 1\nengine = {{ release = \"{}\" }}\n",
            // The pin names the build under test (#1276): no variable makes a
            // dev build answer its package's release.
            batten::engine::release()
        ),
        1,
    ));
    assert_eq!(repo.check(&["cfg-raw"]), "hit");
}

/// Fails by: a read of the config passing the trace lint on `inputs` alone,
/// or failing it though the row declares a `step config` line.
#[test]
fn a_row_that_reads_the_config_undeclared_fails_its_trace_lint() {
    let repo = Repo::with_config(
        "config-trace",
        &format!(
            "{CONFIG_ROWS}\n[[step]]\nid = \"traced\"\ninputs = [\"input.txt\", \"batten.toml\"]\ntools = [[\"toolv\"]]\n"
        ),
    );
    repo.script(
        "readcfg",
        "#!/bin/sh\ncat input.txt batten.toml >/dev/null\n",
    );
    let undeclared = repo.run_step(&["traced"], &["readcfg"], &[]);
    let declared = repo.run_step(&["traced-config"], &["readcfg"], &[]);
    if batten::mutate::trace::Host::here().tracer().is_some() {
        assert_eq!(
            undeclared.status.code(),
            Some(2),
            "{}",
            common::stderr(&undeclared)
        );
        let stderr = common::stderr(&undeclared);
        let listing = stderr
            .lines()
            .find_map(|line| {
                line.split_once("outside its inputs; read ")
                    .map(|(_, at)| at)
            })
            .unwrap_or_else(|| panic!("the undeclared read is reported: {stderr}"));
        assert_eq!(
            batten::fsio::stream::source_text(listing.trim()).unwrap(),
            "batten.toml\n"
        );
    } else {
        assert_eq!(
            undeclared.status.code(),
            Some(0),
            "{}",
            common::stderr(&undeclared)
        );
    }
    assert_eq!(
        declared.status.code(),
        Some(0),
        "{}",
        common::stderr(&declared)
    );
}

/// THE TESTS READ THE CONFIG AS THE KEY DOES (CLOUD-2960): a step's key holds
/// the config's parts and not its pin, comments or scheduling, so a case that
/// reads the checkout's `batten.toml` whole can see bytes no key covers and
/// pass on a stale hit. Every read goes through `common::committed_config`;
/// this scans every test source and every crate's sources for any other.
///
/// The one read kept whole is named here with its reason, so it is a decision
/// and not a gap: `pr_partition_restated.rs` holds a row's pattern to the
/// bytes as written, escapes included. The crate's unit tests read through
/// `config::committed_config_view`, whose one read is marked.
///
/// Fails by: any test or source file spelling a path to the checkout's config
/// outside the helper and the named exception.
#[test]
fn no_test_reads_the_checkout_config_but_through_the_helper() {
    const SPELLINGS: [&str; 3] = [
        "at_root(\"batten.toml\")",
        "\"../../batten.toml\"",
        "\"../../../../batten.toml\"",
    ];
    const KEPT_WHOLE: [&str; 2] = [
        "crates/batten/tests/it/common/mod.rs",
        "crates/batten/tests/it/pr_partition_restated.rs",
    ];
    let root = common::at_root(".");
    let mut offenders = Vec::new();
    let mut stack = vec![root.join("crates")];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("a crates directory is readable") {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                if path.file_name().is_some_and(|name| name != "target") {
                    stack.push(path);
                }
                continue;
            }
            if path.extension().is_none_or(|ext| ext != "rs") {
                continue;
            }
            let relative = path
                .strip_prefix(&root)
                .expect("under the root")
                .to_string_lossy()
                .replace('\\', "/");
            if KEPT_WHOLE.contains(&relative.as_str()) {
                continue;
            }
            let text = batten::fsio::stream::source_text(&path).expect("a source file is readable");
            let lines: Vec<&str> = text.lines().collect();
            for (at, line) in lines.iter().enumerate() {
                // The crate's own twin of the helper names itself on the line
                // above its read.
                let marked = at
                    .checked_sub(1)
                    .and_then(|above| lines.get(above))
                    .is_some_and(|above| above.contains("THE ONE READ OF THE CHECKOUT CONFIG"));
                if !marked && SPELLINGS.iter().any(|spelling| line.contains(spelling)) {
                    offenders.push(format!("{relative}:{}", at + 1));
                }
            }
        }
    }
    offenders.sort();
    assert!(
        offenders.is_empty(),
        "{} read(s) of the checkout's config outside common::committed_config:\n{}",
        offenders.len(),
        offenders.join("\n")
    );
}

/// `step run <step>`, with `-- <after>` only when `after` is non-empty.
fn run_own(repo: &Repo, step: &str, after: &[&str], env: &[(&str, &str)]) -> Output {
    let mut args = vec!["step", "run", step];
    if !after.is_empty() {
        args.push("--");
        args.extend_from_slice(after);
    }
    repo.batten(&args, env)
}

/// A KEYED ROW RUNS ITS OWN COMMAND (CLOUD-2974): nothing after `--` runs the
/// row's `run`, and a second run is a hit.
#[test]
fn a_keyed_row_runs_its_own_command() {
    let repo = Repo::new("own-run");
    let out = run_own(&repo, "own", &[], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert_eq!(repo.runs(), 1, "the row's `run` ran");
    let again = run_own(&repo, "own", &[], &[]);
    assert_eq!(first_word(&again), "hit", "{}", common::stderr(&again));
    assert_eq!(repo.runs(), 1, "a hit runs nothing");
}

/// A CHECK KEYS WHAT `run` KEYS (CLOUD-2904): `step check` on a row with `run`
/// answers from the receipt its `step run` minted, never from a key that
/// leaves the declared command out.
#[test]
fn a_check_finds_the_receipt_its_rows_run_minted() {
    let repo = Repo::new("own-check");
    assert_eq!(repo.check(&["own"]), "miss");
    let out = run_own(&repo, "own", &[], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert_eq!(repo.check(&["own"]), "hit");
    assert_eq!(repo.runs(), 1, "a check runs nothing");
}

/// The receipt covers the row's `run`: editing it turns a hit into a miss.
#[test]
fn the_receipt_covers_the_rows_run_argv() {
    let repo = Repo::new("own-argv");
    assert_eq!(run_own(&repo, "own", &[], &[]).status.code(), Some(0));
    let table = read(&repo.path("batten.toml")).replace(
        "id = \"own\"\ninputs = [\"input.txt\"]\ntools = [[\"toolv\"], [\"batten\", \"step\", \"untraced\"]]\nrun = [\"ok\"]",
        "id = \"own\"\ninputs = [\"input.txt\"]\ntools = [[\"toolv\"], [\"batten\", \"step\", \"untraced\"]]\nrun = [\"ok\", \"edited\"]",
    );
    common::write(&repo.dir, "batten.toml", &table);
    common::git_in(&repo.dir, &["commit", "-qam", "edit run"]);
    let out = run_own(&repo, "own", &[], &[]);
    assert_eq!(first_word(&out), "miss", "{}", common::stderr(&out));
    assert_eq!(repo.runs(), 2);
}

/// An unset `${NAME}` in `run` is a usage refusal, never an empty string.
#[test]
fn an_unset_variable_in_run_is_refused() {
    let repo = Repo::new("own-unset");
    let out = run_own(&repo, "envd", &[], &[]);
    assert_eq!(out.status.code(), Some(1), "{}", common::stderr(&out));
    assert!(
        common::stderr(&out).contains("STUB_VAR"),
        "{}",
        common::stderr(&out)
    );
    assert!(!repo.path("bin/env.log").exists(), "nothing ran");
}

/// `${NAME}` expands as a substring of an argv element.
#[test]
fn a_variable_expands_inside_an_argument() {
    let repo = Repo::new("own-var");
    let out = run_own(&repo, "envd", &[], &[("STUB_VAR", "mid")]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert_eq!(read(&repo.path("bin/env.log")), "pre-mid-post\n");
}

/// Paths after `--` are accepted only on a row whose `run` spells `${FILES}`.
#[test]
fn paths_after_the_separator_are_refused_unless_the_row_takes_files() {
    let repo = Repo::new("own-paths");
    let out = run_own(&repo, "own", &["input.txt"], &[]);
    assert_eq!(out.status.code(), Some(1), "{}", common::stderr(&out));
    assert_eq!(repo.runs(), 0, "nothing ran");
    let taken = run_own(&repo, "files", &["input.txt"], &[]);
    assert_eq!(taken.status.code(), Some(0), "{}", common::stderr(&taken));
    assert_eq!(read(&repo.path("bin/files.log")), "input.txt\n");
}

/// A `${FILES}` row with no paths runs over its tracked inputs.
#[test]
fn a_files_row_with_no_paths_runs_over_its_inputs() {
    let repo = Repo::new("own-files");
    let out = run_own(&repo, "files", &[], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert_eq!(read(&repo.path("bin/files.log")), "input.txt\n");
}

/// A tracked symlink is never one of a `${FILES}` row's files (CLOUD-2974): its
/// index bytes are a path, and prettier refuses a link it is handed outright.
///
/// Fails by: `files_of` keeping a `120000` entry (`link.txt` is logged).
///
/// The entry is written to the index directly, a blob holding the link target
/// under mode `120000`, so the case runs on every platform: what `files_of`
/// reads is the index mode, never the filesystem.
#[test]
fn a_files_row_runs_over_regular_files_and_never_a_symlink() {
    let repo = Repo::new("own-files-link");
    std::fs::write(repo.path("link-target"), "input.txt").expect("the link's target");
    let blob = common::git_in(&repo.dir, &["hash-object", "-w", "link-target"]);
    std::fs::remove_file(repo.path("link-target")).expect("the scratch target goes");
    let cacheinfo = format!("120000,{},link.txt", blob.trim());
    common::git_in(
        &repo.dir,
        &["update-index", "--add", "--cacheinfo", &cacheinfo],
    );
    common::git_in(&repo.dir, &["commit", "-qm", "link"]);
    let out = run_own(&repo, "files", &[], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert_eq!(read(&repo.path("bin/files.log")), "input.txt\n");
}

/// A `${FILES}` row whose set is empty starts nothing, records a pass at
/// `HEAD`'s tree, and takes no receipt (held question 5).
#[test]
fn a_files_row_with_no_matching_inputs_exits_zero_and_records_only_a_pass() {
    let repo = Repo::new("own-nofiles");
    let out = run_own(&repo, "nofiles", &[], &[]);
    let stderr = common::stderr(&out);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    assert!(!repo.path("marker").exists(), "the command never ran");
    assert!(stderr.contains("no files — nofiles:"), "{stderr}");
    let passes = crate::unit_store::step_passes(&repo.dir);
    assert_eq!(passes, 1, "a pass at HEAD's tree: {stderr}");
    assert!(
        repo.receipts().is_empty(),
        "no receipt for a run that never happened"
    );
}

/// A SECOND RUN AT THE SAME COMMIT RUNS NO COMMAND (CLOUD-2972), and asks the
/// row's tools once more (CLOUD-3044, conformance C12b): a tool reads outside
/// the tree, so its answer can move at an unchanged commit.
#[test]
fn a_second_run_at_the_same_commit_runs_no_command_and_asks_its_tools() {
    let repo = Repo::new("at-commit-hit");
    let out = repo.run_step(&["atcommit"], &["ok"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    let spawned = repo.lines("tool.log");
    assert!(spawned > 0, "the first run computes the key");
    let out = repo.run_step(&["atcommit"], &["ok"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert!(
        repo.lines("tool.log") > spawned,
        "the second run did not ask its tools: {}",
        common::stderr(&out)
    );
    assert_eq!(repo.runs(), 1, "the second run ran the command");
}

#[test]
fn a_red_step_is_answered_red_at_the_same_commit_without_running() {
    let repo = Repo::new("at-commit-red");
    let red = || repo.run_step(&["atcommit"], &["red"], &[("STUB_CODE", "3")]);
    let out = red();
    assert_eq!(out.status.code(), Some(3), "{}", common::stderr(&out));
    let spawned = repo.lines("tool.log");
    let out = red();
    assert_eq!(out.status.code(), Some(3), "{}", common::stderr(&out));
    assert_eq!(repo.lines("red.log"), 1);
    assert!(
        repo.lines("tool.log") > spawned,
        "the red was answered without its tools"
    );
}

/// A NEXTEST ROW ANSWERED AT ITS COMMIT BUILDS NO SUITE (CLOUD-3036): the
/// at-commit index needs no key, so it answers before the archive. A second
/// run at the same commit archives nothing.
#[test]
fn a_nextest_row_answered_at_its_commit_builds_no_archive() {
    let repo = Repo::new("at-commit-nextest");
    let run = || repo.run_step(&["atcommit"], &["cargo", "nextest", "run"], &[]);
    let out = run();
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert_eq!(
        repo.lines("archive.log"),
        1,
        "the first run archives its suite"
    );
    let out = run();
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert_eq!(
        repo.lines("archive.log"),
        1,
        "a run at a commit the index already answered archives nothing"
    );
}

/// A CHILD COMMIT THAT TOUCHES NOTHING THE STEP READS RUNS NOTHING
/// (CLOUD-3044): the record at the parent is the base, the one tree
/// comparison finds no input changed, and the step's command is not spawned.
///
/// Fails by: the base never found (each commit recomputing the whole key and
/// running on a miss), or the comparison ignoring `inputs` (any commit runs).
#[test]
fn a_child_commit_that_touches_nothing_the_step_reads_runs_nothing() {
    let repo = Repo::new("at-commit-child");
    let out = repo.run_step(&["atcommit"], &["ok"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert_eq!(repo.runs(), 1);
    repo.commit_files(&[("unread.md", "not an input\n")]);
    let out = repo.run_step(&["atcommit"], &["ok"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert_eq!(repo.runs(), 1, "the child commit spawned nothing");
    assert!(
        common::stderr(&out).contains("diff_base=record keys=0"),
        "{}",
        common::stderr(&out)
    );
    repo.commit_files(&[("input.txt", "changed\n")]);
    let out = repo.run_step(&["atcommit"], &["ok"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert_eq!(repo.runs(), 2, "a commit changing an input runs");
}

/// `repo`'s HEAD as the merge target: `origin/main` there, and `origin/HEAD`
/// naming it, as a clone of a remote reads. The remote is configured too,
/// pointing at the repository itself, since `git::remote_default_branch`
/// reads `origin/HEAD` only for a configured remote, as a clone has one.
fn target_here(repo: &Repo) {
    let url = repo.dir.display().to_string();
    common::git_in(&repo.dir, &["config", "remote.origin.url", &url]);
    crate::common::set_ref(&repo.dir, "refs/remotes/origin/main", "HEAD");
    common::git_in(
        &repo.dir,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
}

/// A MISS COMPARES TO THE MERGE TARGET (CLOUD-3044): a new branch with no
/// record of its own takes the record at its merge base, so a first commit
/// that changes no input runs nothing.
///
/// Fails by: the merge base never consulted, so every new branch runs every
/// step once before it has a record.
#[test]
fn a_miss_compares_to_the_merge_target() {
    let repo = Repo::new("at-commit-target");
    target_here(&repo);
    let out = repo.run_step(&["atcommit"], &["ok"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    crate::common::branch_here(&repo.dir, "feature");
    repo.commit_files(&[("unread.md", "not an input\n")]);
    let out = repo.run_step(&["atcommit"], &["ok"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert_eq!(repo.runs(), 1, "the new branch spawned nothing");
    assert!(
        common::stderr(&out).contains("diff_base=target keys=0"),
        "{}",
        common::stderr(&out)
    );
}

/// A HIT COMPARES TO THE RECORD AND NEVER TO THE TARGET (CLOUD-3044): on a
/// branch whose own commit changed an input, a later commit changing nothing
/// compares to the branch's record, so it does not re-run for the input the
/// branch already ran on.
///
/// Fails by: the comparison always made against the merge target, so every
/// commit after the first input change runs again.
#[test]
fn a_hit_compares_to_the_record_and_never_to_the_target() {
    let repo = Repo::new("at-commit-record");
    target_here(&repo);
    let out = repo.run_step(&["atcommit"], &["ok"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    crate::common::branch_here(&repo.dir, "feature");
    repo.commit_files(&[("input.txt", "changed on the branch\n")]);
    let out = repo.run_step(&["atcommit"], &["ok"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert_eq!(repo.runs(), 2, "the input change ran");
    repo.commit_files(&[("unread.md", "not an input\n")]);
    let out = repo.run_step(&["atcommit"], &["ok"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert_eq!(repo.runs(), 2, "the later commit spawned nothing");
    assert!(
        common::stderr(&out).contains("diff_base=record keys=0"),
        "{}",
        common::stderr(&out)
    );
}

/// A ROW DECLARING THE WHOLE TREE IS COMPARED OVER WHAT IT READ (CLOUD-2784):
/// its traced pass kept the paths it read, so a later commit touching none of
/// them answers from the record, keying nothing, and one touching them runs.
///
/// Fails by: the base diffing the declaration (`.`), so every commit is a
/// candidate and pays a key, or a commit to a read path answered stale.
#[test]
fn a_whole_tree_row_is_compared_over_what_its_pass_read() {
    let repo = Repo::new("at-commit-observed");
    let read_input = [
        "sh",
        "-c",
        "cat input.txt >/dev/null && echo ran >>bin/ran.log",
    ];
    let out = repo.run_step(&["atread"], &read_input, &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert_eq!(repo.runs(), 1, "the first run ran");
    repo.commit_files(&[("unread.md", "read by nothing\n")]);
    let out = repo.run_step(&["atread"], &read_input, &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert_eq!(repo.runs(), 1, "a commit outside the reads spawned nothing");
    assert!(
        common::stderr(&out).contains("diff_base=record keys=0"),
        "{}",
        common::stderr(&out)
    );
    repo.commit_files(&[("input.txt", "read, and changed\n")]);
    let out = repo.run_step(&["atread"], &read_input, &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert_eq!(repo.runs(), 2, "a commit to a read path ran the step");
}

/// A CHANGED NON-FILE PART MAKES ITS UNITS CANDIDATES (CLOUD-3044): a tool
/// the row declares now answers differently, so the base's non-file digest no
/// longer matches and the step runs, though no input file changed.
///
/// Fails by: the comparison reading only files, so a tool upgrade never
/// re-runs a step a commit already judged.
#[test]
fn a_changed_non_file_part_makes_its_units_candidates() {
    let repo = Repo::new("at-commit-nonfile");
    let out = repo.run_step(&["atcommit"], &["ok"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    repo.commit_files(&[("unread.md", "not an input\n")]);
    common::write(
        &repo.dir,
        "bin/counted",
        "#!/bin/sh\necho x >>bin/tool.log\necho counted-2\n",
    );
    let out = repo.run_step(&["atcommit"], &["ok"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert_eq!(repo.runs(), 2, "the changed tool ran the step");
    assert!(
        common::stderr(&out).contains("diff_base=record keys=1"),
        "{}",
        common::stderr(&out)
    );
}

/// A BASE TREE THAT CANNOT BE READ WIDENS AND NEVER SKIPS (CLOUD-3044): the
/// comparison fails, so the base answers nothing and the step's key decides.
///
/// Fails by: a failed comparison read as "nothing changed", which answers
/// from the base without its tree ever being compared.
#[test]
fn a_base_tree_that_cannot_be_read_widens_and_never_skips() {
    let repo = Repo::new("at-commit-unreadable");
    let out = repo.run_step(&["atcommit"], &["ok"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    {
        let units =
            batten_facts::unit_store::open(&repo.dir.join(STORE).join("units.redb")).unwrap();
        let table = batten_facts::unit_store::STEP_AT_COMMIT;
        for row in units.scan(table).unwrap() {
            let body = String::from_utf8(row.value).unwrap();
            let torn: String = body
                .lines()
                .map(|line| {
                    if line.starts_with("tree ") {
                        format!("tree {}\n", "0".repeat(40))
                    } else {
                        format!("{line}\n")
                    }
                })
                .collect();
            units
                .put(table, &row.key, torn.as_bytes(), &row.commit)
                .unwrap();
        }
    }
    repo.commit_files(&[("unread.md", "not an input\n")]);
    let out = repo.run_step(&["atcommit"], &["ok"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    // EVERY STEP PRINTS ITS COUNTERS (CLOUD-3043); what must be absent is a
    // comparison's base, which a failed tree read never claims.
    assert!(
        !common::stderr(&out).contains("diff_base="),
        "no comparison was claimed: {}",
        common::stderr(&out)
    );
}

/// A REBASED BRANCH STARTS FROM THE RECORD WRITTEN LAST UNDER ITS NAME
/// (CLOUD-3044): the rebase gives the branch's commit a new id, so no record
/// is on `target..HEAD`, but the branch's own last record still answers when
/// nothing the step reads changed.
///
/// Fails by: base 3 missing, so a rebase that moves no input re-runs every
/// step from the merge target.
#[test]
fn a_rebased_branch_starts_from_the_record_written_last_under_its_name() {
    let repo = Repo::new("at-commit-rebased");
    target_here(&repo);
    crate::common::branch_here(&repo.dir, "feature");
    repo.commit_files(&[("input.txt", "changed on the branch\n")]);
    let out = repo.run_step(&["atcommit"], &["ok"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    let ran = repo.runs();
    // The trunk moves by a commit the step does not read; the branch rebases
    // onto it, so its one commit takes a new id.
    common::git_in(&repo.dir, &["checkout", "-q", "main"]);
    repo.commit_files(&[("trunk.md", "trunk moved\n")]);
    target_here(&repo);
    common::git_in(&repo.dir, &["checkout", "-q", "feature"]);
    common::git_in(&repo.dir, &["rebase", "-q", "main"]);
    let out = repo.run_step(&["atcommit"], &["ok"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert_eq!(repo.runs(), ran, "the rebased branch spawned nothing");
    assert!(
        common::stderr(&out).contains("diff_base=record keys=0"),
        "{}",
        common::stderr(&out)
    );
}

/// A DIRTY TREE READS NO RECORD AND WRITES NONE (CLOUD-3044): its contents
/// are no commit's, so no commit may answer for them or be answered by them.
///
/// Fails by: `at_commit` ignoring an uncommitted change, so a record keyed to
/// HEAD is written over bytes HEAD does not hold.
#[test]
fn a_dirty_tree_reads_no_record_and_writes_none() {
    let repo = Repo::new("at-commit-dirty");
    common::write(&repo.dir, "input.txt", "uncommitted\n");
    let out = repo.run_step(&["atcommit"], &["ok"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert!(repo.step_records().is_empty(), "{:?}", repo.step_records());
}

/// A RED BASE WITH NOTHING CHANGED ANSWERS RED WITHOUT RUNNING (CLOUD-3044):
/// a failing receipt decides its unit, so a child commit that changes no
/// input reads the red and spawns nothing.
///
/// Fails by: only a passing base answering, so a red step re-runs on every
/// commit.
#[test]
fn a_red_base_with_nothing_changed_answers_red_without_running() {
    let repo = Repo::new("at-commit-red-base");
    let red = || repo.run_step(&["atcommit"], &["red"], &[("STUB_CODE", "3")]);
    let out = red();
    assert_eq!(out.status.code(), Some(3), "{}", common::stderr(&out));
    repo.commit_files(&[("unread.md", "not an input\n")]);
    let out = red();
    assert_eq!(out.status.code(), Some(3), "{}", common::stderr(&out));
    assert_eq!(repo.lines("red.log"), 1, "the red was not run again");
}

/// A CHILD COMMIT THAT CHANGES NO BUILD INPUT BUILDS NO ARCHIVE (CLOUD-3039):
/// the base answers above `archive_suite`, so neither the build nor the
/// command runs.
///
/// Fails by: the comparison waiting for an archive, so every commit pays the
/// suite build to learn nothing changed.
#[test]
fn a_child_commit_that_changes_no_build_input_builds_no_archive() {
    let repo = Repo::new("archive-child");
    let run = || repo.run_step(&["atcommit"], &["cargo", "nextest", "run"], &[]);
    let out = run();
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert_eq!(repo.lines("archive.log"), 1);
    repo.commit_files(&[("unread.md", "not an input\n")]);
    let out = run();
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert_eq!(repo.lines("archive.log"), 1, "the child built no archive");
}

/// A CHANGED BUILD INPUT BUILDS THE ARCHIVE ONCE (CLOUD-3039).
///
/// Fails by: the base answering past an input change, so a changed suite is
/// never built or run.
#[test]
fn a_changed_build_input_builds_the_archive_once() {
    let repo = Repo::new("archive-changed");
    let run = || repo.run_step(&["atcommit"], &["cargo", "nextest", "run"], &[]);
    let out = run();
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    repo.commit_files(&[("input.txt", "changed\n")]);
    let out = run();
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert_eq!(repo.lines("archive.log"), 2, "one more archive");
}

/// A SHARDED ROW WITH NO CANDIDATES BUILDS NO ARCHIVE (CLOUD-3039): the
/// comparison runs before the run branches into its shards.
///
/// Fails by: the sharded branch taken ahead of the comparison.
#[test]
fn a_sharded_row_with_no_candidates_builds_no_archive() {
    let repo = Repo::new("archive-sharded");
    let run = || {
        repo.run_step(
            &["atcommit", "--shards", "2"],
            &["cargo", "nextest", "run"],
            &[],
        )
    };
    let out = run();
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert_eq!(repo.lines("archive.log"), 1);
    repo.commit_files(&[("unread.md", "not an input\n")]);
    let out = run();
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert_eq!(repo.lines("archive.log"), 1, "no shard built an archive");
}

#[test]
fn a_clean_run_writes_one_entry() {
    let repo = Repo::new("at-commit-one");
    let out = repo.run_step(&["atcommit"], &["ok"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    let entries = repo.at_commit_entries();
    assert_eq!(entries.len(), 1, "{entries:?}");
    let receipts = repo.receipts();
    assert_eq!(receipts.len(), 1, "{receipts:?}");
    assert!(
        receipts[0].contains(entries[0].as_str()),
        "the entry is the receipt's content key: {entries:?} {receipts:?}"
    );
}

#[test]
fn a_staged_edit_writes_no_entry_and_computes_the_key() {
    let repo = Repo::new("at-commit-staged");
    repo.stage("two\n");
    let out = repo.run_step(&["atcommit"], &["ok"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert!(repo.at_commit_entries().is_empty());
    assert!(repo.lines("tool.log") > 0, "the key was computed");
}

#[test]
fn an_entry_whose_receipt_is_gone_is_a_miss() {
    let repo = Repo::new("at-commit-gone");
    assert_eq!(
        repo.run_step(&["atcommit"], &["ok"], &[]).status.code(),
        Some(0)
    );
    {
        let units = batten_facts::unit_store::open(&repo.path(STORE).join("units.redb")).unwrap();
        for row in units.scan(batten_facts::unit_store::STEP).unwrap() {
            units
                .delete(batten_facts::unit_store::STEP, &row.key)
                .unwrap();
        }
    }
    assert_eq!(
        repo.run_step(&["atcommit"], &["ok"], &[]).status.code(),
        Some(0)
    );
    assert_eq!(repo.runs(), 2, "an entry without its receipt answered");
}

/// Two runs of `first` then `second`, and whether the second spawned the tool.
/// Whether the second run RAN its command: an entry the first wrote answers
/// it without one. Tool lines are no probe of that, since a same-commit answer
/// asks the row's tools again (CLOUD-3044, conformance C12b).
fn second_spawns(repo: &Repo, first: (&[&str], &[&str]), second: (&[&str], &[&str])) -> bool {
    assert_eq!(repo.run_step(first.0, first.1, &[]).status.code(), Some(0));
    let ran = repo.runs();
    assert_eq!(
        repo.run_step(second.0, second.1, &[]).status.code(),
        Some(0)
    );
    repo.runs() > ran
}

#[test]
fn other_arguments_do_not_share_an_entry() {
    let repo = Repo::new("at-commit-args");
    assert!(second_spawns(
        &repo,
        (&["atcommit", "--arg", "one"], &["ok"]),
        (&["atcommit", "--arg", "two"], &["ok"]),
    ));
}

#[test]
fn another_argv_does_not_share_an_entry() {
    let repo = Repo::new("at-commit-argv");
    assert!(second_spawns(
        &repo,
        (&["atcommit"], &["ok"]),
        (&["atcommit"], &["ok", "extra"]),
    ));
}

/// Fails by: diff-level filtering gated behind the `at-commit` tool line
/// again, which left 56 of 70 keyed rows matching whole keys alone. Every
/// keyed row takes an entry; the line is inert.
#[test]
fn an_unmarked_keyed_row_takes_an_entry() {
    let repo = Repo::new("at-commit-unmarked");
    assert!(!second_spawns(
        &repo,
        (&["unmarked"], &["ok"]),
        (&["unmarked"], &["ok"])
    ));
    assert!(!repo.at_commit_entries().is_empty());
}

#[test]
fn a_step_that_commits_while_running_takes_no_entry() {
    let repo = Repo::new("at-commit-commits");
    let out = repo.run_step(
        &["atcommit"],
        &[
            "git",
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "x",
        ],
        &[],
    );
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert!(repo.at_commit_entries().is_empty());
}

#[test]
fn a_step_that_dirties_the_tree_takes_no_entry() {
    let repo = Repo::new("at-commit-dirties");
    let out = repo.run_step(&["atcommit"], &["sh", "-c", "touch stray"], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert!(repo.at_commit_entries().is_empty());
}

#[test]
fn under_ci_the_index_is_neither_read_nor_written() {
    let repo = Repo::new("at-commit-ci");
    for _ in 0..2 {
        assert_eq!(
            repo.run_step(&["atcommit"], &["ok"], &[("CI", "1")])
                .status
                .code(),
            Some(0)
        );
    }
    assert!(repo.at_commit_entries().is_empty());
    assert_eq!(repo.runs(), 2);
}

/// The rows allowed to key on the whole tree, each with its reason (CLOUD-2784).
const WHOLE_TREE: [(&str, &str); 24] = [
    (
        "tree-gates",
        "its `over_the_tree` sweeps read every tracked file, the vendored crate, fixtures and memories among them: the e68cef3 lap traced 974 reads outside the eleven entries it once declared (15 Dec)",
    ),
    (
        "hook-profile-check",
        "its rule reads `tree.plan`, which runs hk with `--all` over every tracked file: the lap traced 2,163 reads outside the two entries it once declared (8 Dec)",
    ),
    (
        "sbom-check",
        "the SBOM inventories the shipped tree: the lap traced 1,766 reads outside the two entries it once declared (8 Dec); `.rs`, `.rego` and `.md` are excluded, which no cataloger reads (15 Dec)",
    ),
    (
        "ntia-sbom",
        "the SBOM inventories the shipped tree: the lap traced 1,786 reads outside the seven entries it once declared (8 Dec); `.rs`, `.rego` and `.md` are excluded, which no cataloger reads (15 Dec)",
    ),
    (
        "ntia-check",
        "it judges the SBOM of the shipped tree: the 63a3d05 lap traced 1,552 reads outside the seven entries it once declared (8 Dec)",
    ),
    (
        "install-check",
        "`batten release install` checks every tracked file for executable magic, so any file can change its answer (CLOUD-2974)",
    ),
    (
        "test:cargo",
        "its suite reads the repository's own files: a trace of its run touched 1,736 tracked paths in every top-level entry; its cases are held per case instead",
    ),
    (
        "test:cargo-flagged",
        "it reads the report test:cargo writes, so it is keyed as test:cargo is: a narrower key would hold a receipt over a tree whose suite reran and flagged more (CLOUD-2904)",
    ),
    (
        "test-replay",
        "its union builds the workspace: a trace of its run touched 1,741 tracked paths, every tracked file (a bare verb touches 5)",
    ),
    (
        "perf-gate",
        "its arms run the hook over the tree: a trace of its run touched 1,741 tracked paths, every tracked file",
    ),
    (
        "hk-drift",
        "hk plans over every tracked file: a trace of its run touched 1,741 tracked paths in every top-level entry",
    ),
    (
        "merge-conflict-markers",
        "a tree rule: `batten enforce --rule` lists every tracked directory, measured",
    ),
    (
        "no-docs-tree",
        "a tree rule: `batten check --rule` listed every top-level directory, traced",
    ),
    (
        "no-armed-ripcord",
        "a tree rule: `batten check --rule` lists every tracked directory, as no-docs-tree",
    ),
    (
        "prose-only-check",
        "a tree rule: `batten check --rule` lists every tracked directory, as no-docs-tree",
    ),
    (
        "test-cover-never",
        "a tree rule: `batten check --rule` lists every tracked directory, as no-docs-tree",
    ),
    (
        "test:traced",
        "untraced by design: its cases attach their own tracer, and one reads the whole checkout",
    ),
    (
        "enforce-tree",
        "its rules judge every tracked file; a per-rule key is CLOUD-2329's",
    ),
    (
        "mutant-changed",
        "keyed per mutant only through its carry, CLOUD-2959's",
    ),
    (
        "shape-census",
        "the census reads the whole committed config and its modules, and the suite's fixtures, as enforce-tree does",
    ),
    (
        "mutant-census",
        "the census opens every tracked file in `[mutate].scope` for `#MUTANT` lines, so its inputs are that scope less the test trees it excludes (CLOUD-2789: the trace lint refused 852 reads)",
    ),
    (
        "evaluator-closure-check",
        "`check` loads the whole authority and its modules: 376 paths traced beyond the four once listed (CLOUD-2904)",
    ),
    (
        "test:select",
        "it maps every path changed against its base to the cases that reach it: traced on #1276, about 1,000 tracked paths outside `crates` and `policy`, in every top-level entry and the root files",
    ),
    (
        "mutant-sweep",
        "its sweep runs the suite over the repository: a traced shard (`MUTANT_SHARD=1/6000`) read 979 tracked paths outside `crates`, `Cargo.*` and `.cargo`, in every top-level entry; its mutants are held per record (CLOUD-2959's carry)",
    ),
];

/// Fails by: a committed `[[step]]` row declaring `inputs = ["."]`, naming
/// `HEAD^{tree}` in a tool line, or ending a `step base` line in `-- .`, other
/// than the rows [`WHOLE_TREE`] names with their reasons (CLOUD-2784).
#[test]
fn no_step_row_keys_on_the_whole_tree() {
    let table: toml::Table = common::committed_config()
        .parse()
        .expect("batten.toml is TOML");
    let mut wide = Vec::new();
    for row in table
        .get("step")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
    {
        let id = row
            .get("id")
            .and_then(toml::Value::as_str)
            .unwrap_or_default();
        let whole_inputs = row
            .get("inputs")
            .and_then(toml::Value::as_array)
            .is_some_and(|inputs| inputs.iter().any(|input| input.as_str() == Some(".")));
        let whole_tool = row
            .get("tools")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(toml::Value::as_array)
            .any(|tool| {
                let words: Vec<&str> = tool.iter().filter_map(toml::Value::as_str).collect();
                words.contains(&"HEAD^{tree}")
                    || (words.starts_with(&["batten", "step", "base"])
                        && words.ends_with(&["--", "."]))
            });
        if (whole_inputs || whole_tool) && !WHOLE_TREE.iter().any(|(named, _)| *named == id) {
            wide.push(id.to_owned());
        }
    }
    assert!(wide.is_empty(), "rows keyed on the whole tree: {wide:?}");
}

/// CLOUD-3033: every receipt names the engine that wrote it, on a line after
/// the first, so a build later found wrong can be revoked as a set.
///
/// Fails by: no `engine` line, or one written on line 1, where `stored_key`
/// reads the key.
#[test]
fn a_receipt_records_the_engine_that_wrote_it() {
    let repo = Repo::new("engine-line");
    repo.pass_once();
    let receipts = repo.receipts();
    assert_eq!(receipts.len(), 1, "{receipts:?}");
    let mut lines = receipts[0].lines();
    let first = lines.next().unwrap_or_default();
    assert!(
        !first.starts_with("engine "),
        "line 1 is the stamp and key: {first}"
    );
    assert!(
        lines.any(|line| line.starts_with("engine ")),
        "an engine line after line 1: {:?}",
        receipts[0]
    );
}

/// CLOUD-3033: an engine row's `1` (a refused config) and `3` (a run it could
/// not complete) are not verdicts, so neither is receipted and the next run
/// spawns it again; its `2` is a red, receipted like any other.
///
/// Fails by: an engine row recording every code in `1..=125`, or the
/// restriction reaching a row whose command is not the engine.
#[test]
fn a_batten_row_that_exits_one_or_three_writes_no_receipt() {
    for (code, receipted) in [("1", false), ("3", false), ("2", true)] {
        let repo = Repo::new(&format!("engine-exit-{code}"));
        let run = || repo.run_step(&["mystep"], &["bin/batten"], &[("STUB_CODE", code)]);
        let first = run();
        assert_eq!(
            first.status.code(),
            code.parse().ok(),
            "{}",
            common::stderr(&first)
        );
        assert_eq!(repo.receipts().is_empty(), !receipted, "exit {code}");
        let _ = run();
        let runs = read(&repo.path("bin/engine.log")).lines().count();
        assert_eq!(
            runs,
            if receipted { 1 } else { 2 },
            "exit {code} spawns again: {runs}"
        );
    }
}

/// Fails by: a hit that ran nothing leaving no record, so a fresh store that
/// hits has none for the reading policy (CLOUD-2789), or a pass whose receipt
/// does not carry the record its command wrote.
#[test]
fn a_hit_in_a_fresh_store_replays_the_record_its_pass_wrote() {
    let repo = Repo::new("replay-hit");
    repo.commit_files(&[("probe.rec", "probe passed\n")]);
    let branch = common::git_in(&repo.dir, &["rev-parse", "--abbrev-ref", "HEAD"]);
    let branch = branch.trim().replace('/', "-");
    let env = [("STUB_BRANCH", branch.as_str())];
    let record = repo
        .dir
        .join(".git/batten-receipts")
        .join(format!("evaluator-io-probe.{branch}"));
    let out = repo.run_step(&["replayer"], &[], &env);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert!(
        repo.receipts()
            .iter()
            .any(|body| body.lines().any(|line| line == "replay probe passed")),
        "the pass carries the record: {:?}",
        repo.receipts()
    );
    std::fs::remove_file(&record).unwrap();
    let out = repo.run_step(&["replayer"], &[], &env);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert!(
        common::stderr(&out).contains("hit "),
        "{}",
        common::stderr(&out)
    );
    assert_eq!(
        batten::fsio::stream::source_text(&record).ok().as_deref(),
        Some("probe passed\n"),
        "the hit stores the record again"
    );
}

/// Fails by: a pass whose receipt carries no `replay` line answering a row
/// that declares `replays` as a hit, which would restore nothing (CLOUD-3033:
/// `SCHEME` stays only if that receipt is a miss).
#[test]
fn a_replaying_rows_receipt_without_replay_lines_is_a_miss() {
    let repo = Repo::new("replay-missing");
    repo.commit_files(&[("probe.rec", "probe passed\n")]);
    let branch = common::git_in(&repo.dir, &["rev-parse", "--abbrev-ref", "HEAD"]);
    let branch = branch.trim().replace('/', "-");
    // The first pass writes its record under another branch's name, so the
    // receipt it takes carries no `replay` line for this branch.
    let out = repo.run_step(&["replayer"], &[], &[("STUB_BRANCH", "elsewhere")]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert!(
        repo.receipts()
            .iter()
            .all(|body| !body.lines().any(|line| line.starts_with("replay "))),
        "{:?}",
        repo.receipts()
    );
    let out = repo.run_step(&["replayer"], &[], &[("STUB_BRANCH", branch.as_str())]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    assert!(
        common::stderr(&out).contains("miss"),
        "a receipt with no replay line re-runs: {}",
        common::stderr(&out)
    );
}

/// Fails by: a row that does not declare `replays` carrying replay lines.
#[test]
fn a_row_without_replays_writes_no_replay_line() {
    let repo = Repo::new("replay-none");
    let out = repo.run_step(&["own"], &[], &[]);
    assert_eq!(out.status.code(), Some(0), "{}", common::stderr(&out));
    let receipts = repo.receipts();
    assert!(!receipts.is_empty());
    assert!(
        receipts
            .iter()
            .all(|body| !body.lines().any(|line| line.starts_with("replay "))),
        "{receipts:?}"
    );
}

/// THE PINNED TOOLCHAIN SATISFIES THE CRATES' DECLARED `rust-version`
/// (CLOUD-2904), consumer #1's own check: the core names no consumer file
/// (rule 1). The pin is `mise.toml`'s `rust` version, which mise hands
/// rustup as `RUSTUP_TOOLCHAIN`, and a step outside the pin is reached
/// through it by the spawn ladder (`rules`' outside rung, its own case). A
/// pin below the crates' `rust-version` is the refusal `lint:clippy:base`
/// met as "rustc 1.97.0 is not supported". Read in process, from the
/// manifest text and Cargo's own `CARGO_PKG_RUST_VERSION`: the one real
/// `rustc -vV` stays in the step's receipt key, which already asks it.
///
/// Fails by: a pin below the declared `rust-version` (shown red with the
/// pin planted at 1.99.0), or a manifest whose `rust` row names no version.
#[test]
fn a_stage_probes_the_pinned_rustc() {
    let manifest =
        batten::fsio::stream::source_text(common::at_root("mise.toml")).expect("mise.toml");
    let pinned = manifest
        .lines()
        .find_map(|line| {
            let rest = line.trim().strip_prefix("rust = ")?;
            let at = rest.find("version = \"")? + "version = \"".len();
            rest[at..].split('"').next().map(str::to_owned)
        })
        .expect("mise.toml pins `rust` with a version");
    let release = |text: &str| -> Vec<u32> {
        text.split('.')
            .map(|part| part.parse().expect("a numeric release part"))
            .collect()
    };
    let declared = release(env!("CARGO_PKG_RUST_VERSION"));
    let pinned_parts = release(&pinned);
    assert!(
        pinned_parts >= declared,
        "the pin {pinned} satisfies the declared rust-version {}",
        env!("CARGO_PKG_RUST_VERSION")
    );
}
