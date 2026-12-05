//! `batten startup` over the compiled binary (CLOUD-1324).
//!
//! # What this tier reaches that the unit cases cannot
//!
//! `src/startup.rs`'s own cases pin the decision — what a passing check, a
//! failing one, an unspawnable one and a repair that does not satisfy its own
//! check each produce. What they structurally cannot reach is everything
//! between the config file and that decision: that `[[startup]]` parses at all,
//! that `resolve` carries the rows to the verb, that the verb renders them in
//! §6's pointer shape, that its exit code stays inside the `0`/`1` pair, and
//! that a malformed row is refused at LOAD rather than at the first run.
//!
//! Each of those is a place the feature can be completely dead while every unit
//! case passes — the class `rules/policy-modules.md` records for a Rego
//! predicate reading a key the engine never builds.
//!
//! # Why the fixtures use `true`, `false` and `test -f`
//!
//! A row's check is a command, so a fixture that ran a REAL precondition would
//! be testing the container. These are the smallest commands whose exit code is
//! known, which leaves exactly the plumbing above under test.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::path::Path;
use std::process::Output;

use common::{batten, git_in, scratch, stdout, write};

/// A repository whose `batten.toml` carries `rows`.
fn fixture(name: &str, rows: &str) -> std::path::PathBuf {
    let dir = scratch(name);
    write(&dir, "batten.toml", &format!("version = 1\n\n{rows}"));
    write(&dir, "a.txt", "x\n");
    git_in(&dir, &["init", "-q", "-b", "main", "."]);
    registered(&dir);
    dir
}

/// Register batten on `dir`'s committed surfaces and commit them, so the
/// built-in `harness-registration` step (CLOUD-2953) passes and the row under
/// test is the only thing that moves.
fn registered(dir: &Path) {
    let out = batten()
        .current_dir(dir)
        .args(["wiring", "register", "--all"])
        .streamed_output()
        .expect("the binary runs");
    assert_eq!(out.status.code(), Some(0), "wiring register: {out:?}");
    git_in(dir, &["add", "-A"]);
    git_in(dir, &["commit", "-q", "-m", "registered"]);
}

fn startup(dir: &Path, args: &[&str]) -> Output {
    batten()
        .current_dir(dir)
        .arg("startup")
        .args(args)
        .streamed_output()
        .expect("the binary runs")
}

/// A row spelling `check` and optionally `repair`, as TOML.
fn row(id: &str, check: &str, repair: Option<&str>) -> String {
    let repair = repair.map_or_else(String::new, |argv| format!("repair = {argv}\n"));
    format!("[[startup]]\nid = \"{id}\"\ngloss = \"a fixture row\"\ncheck = {check}\n{repair}\n")
}

#[test]
fn a_provisioned_container_reports_every_row_and_exits_zero() {
    let dir = fixture("startup-clean", &row("clean", "[\"true\"]", None));
    let out = startup(&dir, &[]);
    assert_eq!(out.status.code(), Some(0));
    // EVERY row, not only the failing ones, and deliberately unlike `provision
    // status`: a reader running this is asking whether the container is right,
    // and silence cannot distinguish a row that passed from one never declared.
    assert_eq!(
        stdout(&out),
        "harness-registration ok\nclean ok\nstartup: 2 row(s), 0 failed\n"
    );
}

#[test]
fn a_row_with_no_repair_reports_the_class_a_reader_can_act_on() {
    let dir = fixture("startup-bare", &row("bare", "[\"false\"]", None));
    let out = startup(&dir, &[]);
    // `1`, never `2`: a container that does not match what the repository
    // declares is the config-or-usage class, and a mediating harness reads `2`
    // as a policy denial (§7). `doctor`'s reasoning, inherited.
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        stdout(&out),
        "harness-registration ok\nbare failed not-provisioned\nstartup: 2 row(s), 1 failed\n"
    );
}

/// THE VERB'S WHOLE POINT, in one pair: the same tree, the same row, and the
/// flag is the only difference.
///
/// The check is a file test and the repair creates the file, so the two runs
/// genuinely differ rather than rendering one answer twice.
#[test]
fn repair_fixes_and_says_so_while_the_bare_verb_changes_nothing() {
    let dir = scratch("startup-repair");
    let target = dir.join("marker");
    let path = target.to_str().unwrap().to_owned();
    let rows = row(
        "makes-it",
        &format!("[\"test\", \"-f\", {}]", json(&path)),
        Some(&format!("[\"touch\", {}]", json(&path))),
    );
    write(&dir, "batten.toml", &format!("version = 1\n\n{rows}"));
    git_in(&dir, &["init", "-q", "-b", "main", "."]);

    let bare = startup(&dir, &[]);
    assert_eq!(out_code(&bare), 1);
    assert!(
        !target.exists(),
        "the read path must not mutate — that is the whole of --repair"
    );

    let repaired = startup(&dir, &["--repair"]);
    assert_eq!(out_code(&repaired), 0);
    assert_eq!(
        stdout(&repaired),
        "harness-registration ok repaired\nmakes-it ok repaired\nstartup: 2 row(s), 0 failed\n",
        "a reader who ran --repair should see which rows it moved"
    );
    assert!(target.exists());

    // Idempotent, and reported as ordinary rather than as repaired again: a
    // repair that runs every time is a repair whose check is wrong, and the two
    // renderings are what let a reader tell those apart.
    let again = startup(&dir, &["--repair"]);
    assert_eq!(
        stdout(&again),
        "harness-registration ok\nmakes-it ok\nstartup: 2 row(s), 0 failed\n"
    );
}

/// The commit gate as a declared precondition, end to end (CLOUD-1398).
///
/// **The one case in this file whose check is a REAL precondition**, which the
/// module header says the others deliberately avoid — and the exception is the
/// point rather than a lapse. Every other fixture uses `true`/`false`/`test -f`
/// because a real check would be testing the container; this row exists because
/// nothing was testing the container, and a fixture that stubbed the predicate
/// out would reproduce exactly the defect it is here to catch. `doctor
/// commit-gate` is batten's own verb over a scratch repository, so what is under
/// test is still this tree and not the host.
///
/// The repair sets `core.hooksPath`, which is argv-only — no shell between the
/// declaration and what runs (`batten.toml`'s own bound on `check`/`repair`) —
/// and it exercises the branch of [`doctor::hooks_dir`] that a repository
/// redirecting its hooks takes. A `git init` leaves `.git/hooks` carrying only
/// `*.sample` files, so the fixture starts genuinely bypassed rather than being
/// made so.
///
/// The third run is what the row's §7 asks for and is not decoration: `ok`
/// WITHOUT `repaired` is the only thing separating a repair that worked from one
/// that exits zero having fixed nothing.
#[test]
fn a_clone_with_no_commit_hooks_fails_the_row_and_repair_installs_them() {
    let dir = scratch("startup-commit-gate");
    write(&dir, "batten.toml", "version = 1\n\n");
    common::init_repo(&dir);
    registered(&dir);

    // The hooks the repair will point git at. Written before the row, so the
    // repair is a redirection and never a creation — it is `session:git-hooks`'s
    // shape (an existing body, linked into place) rather than a second author of
    // the hook.
    let hooks = dir.join("committed-hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    for name in ["pre-commit", "commit-msg", "pre-push"] {
        let at = hooks.join(name);
        std::fs::write(&at, "#!/bin/sh\nexit 0\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    // THE BUILT BINARY BY ABSOLUTE PATH, never bare `batten` — and this is the
    // one thing this case got wrong first. `startup` spawns a row's `check` by
    // resolving it the way any spawn does, so a bare name reaches whatever
    // `batten` is INSTALLED on PATH. That made this case grade the container's
    // install currency rather than this tree: it passed while the installed copy
    // happened to carry the verb, and went red the moment the verb was renamed
    // here. Which is CLOUD-1650's own subject, arriving inside CLOUD-1398's suite.
    let bin = json(env!("CARGO_BIN_EXE_batten"));
    let rows = row(
        "commit-gate-installed",
        &format!("[{bin}, \"doctor\", \"gate\"]"),
        Some(&format!(
            "[\"git\", \"config\", \"core.hooksPath\", {}]",
            json(hooks.to_str().unwrap())
        )),
    );
    write(&dir, "batten.toml", &format!("version = 1\n\n{rows}"));

    // A fresh clone: `.git/hooks` holds samples and nothing git will run, so a
    // commit here bypasses the gate. This is the state the row was filed over.
    let bare = startup(&dir, &[]);
    assert_eq!(out_code(&bare), 1);
    assert_eq!(
        stdout(&bare),
        "harness-registration ok\ncommit-gate-installed failed not-provisioned\nstartup: 2 row(s), 1 failed\n",
        "a clone whose commit path does not run the gate must say so"
    );

    let repaired = startup(&dir, &["--repair"]);
    assert_eq!(out_code(&repaired), 0);
    assert_eq!(
        stdout(&repaired),
        "harness-registration ok\ncommit-gate-installed ok repaired\nstartup: 2 row(s), 0 failed\n"
    );

    let again = startup(&dir, &["--repair"]);
    assert_eq!(
        stdout(&again),
        "harness-registration ok\ncommit-gate-installed ok\nstartup: 2 row(s), 0 failed\n",
        "a repair that runs every time is a repair whose check is wrong"
    );
}

/// The sub-verb answers alone, and answers the same thing the row does.
///
/// **This is the property the `[[startup]]` row depends on and nothing else
/// asserts.** A row decides on an exit status, so `doctor commit-gate` has to
/// carry the commit-gate verdict and NO other check's — if it ever started
/// folding in a sibling row, the committed row would fail for an unrelated
/// unreachable program and fire a git-hook repair that cannot fix it.
#[test]
fn the_commit_gate_sub_verb_answers_only_its_own_question() {
    let dir = scratch("startup-commit-gate-verb");
    write(&dir, "batten.toml", "version = 1\n\n");
    common::init_repo(&dir);

    let bare = batten()
        .current_dir(&dir)
        .args(["doctor", "gate"])
        .streamed_output()
        .expect("the binary runs");
    assert_eq!(out_code(&bare), 1, "doctor never renders a policy verdict");
    assert_eq!(
        stdout(&bare),
        "commit-gate failed commit-hook-missing commit-msg pre-commit pre-push\n",
        "the hook NAMES are the actionable subjects; the directory is a path and never emitted"
    );

    let hooks = dir.join(".git").join("hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    for name in ["pre-commit", "commit-msg", "pre-push"] {
        let at = hooks.join(name);
        std::fs::write(&at, "#!/bin/sh\nexit 0\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(&at, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    let healthy = batten()
        .current_dir(&dir)
        .args(["doctor", "gate"])
        .streamed_output()
        .expect("the binary runs");
    assert_eq!(out_code(&healthy), 0);
    assert_eq!(stdout(&healthy), "commit-gate ok\n");
}

/// A non-executable hook is not a hook — which is git's reading on unix, and
/// deliberately not its reading everywhere.
///
/// The arm that separates this check from a file-existence one: "present but git
/// will not run it" is indistinguishable from healthy to a probe that only stats.
///
/// **`cfg!` IN THE BODY RATHER THAN `#[cfg(unix)]` ON THE CASE**, which is
/// `test cover unseen`'s own remedy and the reason it exists. Narrowing
/// the case to unix would turn a red leg green while leaving the Windows
/// contract unstated and one arm never compiled on the host that authors it.
/// Both arms compile on every target here, and the Windows expectation is
/// written down rather than skipped.
///
/// The two readings are both correct, which is the substance: git on Windows has
/// no executable bit to consult and runs any hook file it finds, so a present
/// file IS a live hook there. `is_runnable_hook` tracks what git will actually do
/// on each platform. Measured on the `windows` job at 9891539c, where asserting
/// the unix reading everywhere gave `left: "commit-gate ok"` against
/// `right: "… failed commit-hook-missing pre-commit"`.
///
/// The sibling cases need no such split: a `git init` leaves no `pre-commit` at
/// all, so they turn on existence, which reads the same on both platforms.
#[test]
fn a_present_but_unrunnable_hook_reads_as_missing() {
    let dir = scratch("startup-commit-gate-mode");
    write(&dir, "batten.toml", "version = 1\n\n");
    common::init_repo(&dir);
    let hooks = dir.join(".git").join("hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    for runnable in ["commit-msg", "pre-push"] {
        std::fs::write(hooks.join(runnable), "#!/bin/sh\nexit 0\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(hooks.join(runnable), std::fs::Permissions::from_mode(0o755))
                .unwrap();
        }
    }
    // Present, and mode 0644: git skips it silently.
    std::fs::write(hooks.join("pre-commit"), "#!/bin/sh\nexit 0\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(
            hooks.join("pre-commit"),
            std::fs::Permissions::from_mode(0o644),
        )
        .unwrap();
    }

    let out = batten()
        .current_dir(&dir)
        .args(["doctor", "gate"])
        .streamed_output()
        .expect("the binary runs");
    let expected = if cfg!(unix) {
        // The mode bit is real here, so a 0644 hook is one git will skip.
        "commit-gate failed commit-hook-missing pre-commit\n"
    } else {
        // No executable bit exists for git to consult, so a present file is a
        // live hook and the row is honestly satisfied.
        "commit-gate ok\n"
    };
    assert_eq!(
        stdout(&out),
        expected,
        "only the unrunnable one is named — a subject list is what a reader acts on"
    );
}

/// The row's own remedy names a path that exists.
///
/// **The assertion that stops CLOUD-1398 recurring, and it is the whole reason
/// the row exists at all.** `doctor.sh` told an agent to run
/// `.claude/hooks/session-start.sh` for its entire life after `7d188580` deleted
/// that program: the refusal was correct and its instruction could not be
/// followed. Prose cannot hold that; a case over the tracked file can.
///
/// It asserts the SUCCESSOR resolves rather than that the old name is absent,
/// because those are different claims — a remedy could name a second dead path
/// and pass the weaker one.
#[test]
fn every_remedy_the_hook_check_prints_names_something_that_resolves() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("the workspace root is two levels above the crate");
    // THE COMMITTED AUTHORITY IS THE SUBJECT, not `mise-tasks/doctor.sh`, and
    // that narrowing is measured rather than chosen. The shell task's two
    // `::error::` remedies still name `.claude/hooks/session-start.sh`, which
    // `7d188580` deleted — the defect this row was filed on. It is NOT repaired
    // here because `policy/shell-retirement.rego` refuses the edit: its one
    // admitted arm, `only_drops_a_retired_reference`, requires every removed line
    // to name a path THIS SAME DELTA deleted, and this delta deletes nothing. So
    // the task has two landable shapes — retire it whole, or leave it alone — and
    // this change leaves it alone.
    //
    // What the row CAN hold is its own remedy, and that is what this asserts: the
    // `[[startup]]` row's `repair` argv must name a task the manifest declares and
    // a hook body present in the tree. A remedy naming a retired file is what
    // CLOUD-1398 is about; this makes the successor's remedy unable to become one.
    let config =
        std::fs::read_to_string(root.join("batten.toml")).expect("the authority is tracked");
    assert!(
        config.contains(r#"repair = ["mise", "run", "session:git-hooks"]"#),
        "the commit-gate row must repair through the installer that exists"
    );
    let manifest =
        std::fs::read_to_string(root.join("mise.toml")).expect("the manifest is tracked");
    assert!(
        manifest.contains("[tasks.\"session:git-hooks\"]"),
        "the remedy names a task the manifest must declare"
    );
    // THE TASK INSTALLS THROUGH THE ENGINE (9a767922c): the authored hook
    // launcher is retired and batten dispatches every git hook, so the remedy
    // names an engine verb rather than a hook body in the tree.
    let task = manifest
        .split("[tasks.\"session:git-hooks\"]")
        .nth(1)
        .and_then(|rest| rest.split("\n[").next())
        .unwrap_or_default();
    assert!(
        task.contains("run = \"batten wiring gate\""),
        "the remedy's task installs the hooks through the engine: {task}"
    );
}

/// THE ENGINE ROWS REPAIR WITH THE PINNED RELEASE, NEVER A BUILD (CLOUD-2840).
/// This repository pins a release, so a session runs the engine that pin names,
/// as CI does: a mediator or config mismatch is fixed by installing it, and a
/// local build is reachable only through a source pin. Fails by: either row
/// repairing with `install:local`, a cold `cargo build --release` that ran on
/// every session start over an empty `target/`.
#[test]
fn the_engine_rows_repair_with_the_pinned_release() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("the workspace root is two levels above the crate");
    let text = std::fs::read_to_string(root.join("batten.toml")).expect("the authority is tracked");
    let config: toml::Table = text.parse().expect("the authority parses");
    let rows = config["startup"].as_array().expect("[[startup]] rows");
    let repair_of = |id: &str| -> Vec<String> {
        rows.iter()
            .find(|row| row["id"].as_str() == Some(id))
            .unwrap_or_else(|| panic!("the `{id}` row is declared"))
            .get("repair")
            .and_then(toml::Value::as_array)
            .unwrap_or_else(|| panic!("the `{id}` row repairs"))
            .iter()
            .map(|word| word.as_str().unwrap_or_default().to_owned())
            .collect()
    };
    // `mediator-matches-the-tree` is withheld until step 14 (`batten.toml`).
    let id = "engine-resolves-every-row";
    assert_eq!(repair_of(id), ["batten", "engine", "install"], "{id}");
    let compiling: Vec<&str> = rows
        .iter()
        .filter(|row| {
            row.get("repair")
                .and_then(toml::Value::as_array)
                .is_some_and(|argv| {
                    argv.iter()
                        .any(|word| word.as_str() == Some("install:local"))
                })
        })
        .filter_map(|row| row["id"].as_str())
        .collect();
    assert!(
        compiling.is_empty(),
        "rows repairing with a build: {compiling:?}"
    );
}

/// A repository declaring nothing says so, rather than saying nothing.
///
/// The count line is what makes silence legible: without it, "no rows" and
/// "every row passed" are the same empty output.
#[test]
fn a_repository_with_no_rows_reports_the_count_rather_than_nothing() {
    let dir = fixture("startup-none", "");
    let out = startup(&dir, &[]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        stdout(&out),
        "harness-registration ok\nstartup: 1 row(s), 0 failed\n"
    );
}

#[test]
fn the_data_channel_carries_every_row_with_its_verdict() {
    let dir = fixture(
        "startup-json",
        &(row("good", "[\"true\"]", None) + &row("bad", "[\"false\"]", None)),
    );
    let out = startup(&dir, &["-J"]);
    let rows: serde_json::Value = serde_json::from_str(&stdout(&out)).expect("one JSON document");
    let rows = rows.as_array().expect("an array of outcomes");
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0]["id"], "harness-registration");
    assert_eq!(rows[1]["id"], "good");
    assert_eq!(rows[1]["ok"], true);
    // Omitted rather than nulled on a pass — a key whose only value is null is
    // a field every reader has to learn to ignore.
    assert!(rows[1].get("reason").is_none(), "{:?}", rows[1]);
    assert_eq!(rows[2]["reason"], "not-provisioned");
}

/// A ROW THAT COULD NEVER DECIDE IS REFUSED AT LOAD, not once per session.
///
/// The direction is what matters: an empty check answers could-not-look
/// forever, so the row would report a failure nobody can fix and its repair
/// would never run — a dead gate that reads as a broken container.
#[test]
fn a_malformed_row_is_refused_when_the_config_loads() {
    let dir = fixture("startup-malformed", &row("empty", "[]", None));
    let out = startup(&dir, &[]);
    assert_eq!(out.status.code(), Some(1));
    let text = common::stderr(&out);
    assert!(text.contains("startup"), "{text}");

    // The same refusal reaches every verb, because it is the CONFIG that is
    // refused rather than this one command — which is what makes it a load-time
    // rule instead of a check inside `startup`.
    let elsewhere = batten()
        .current_dir(&dir)
        .arg("check")
        .streamed_output()
        .expect("the binary runs");
    assert_eq!(elsewhere.status.code(), Some(1));
}

#[test]
fn two_rows_may_not_share_an_id() {
    let dir = fixture(
        "startup-duplicate",
        &(row("same", "[\"true\"]", None) + &row("same", "[\"false\"]", None)),
    );
    assert_eq!(startup(&dir, &[]).status.code(), Some(1));
}

fn json(value: &str) -> String {
    serde_json::to_string(value).expect("a path is encodable")
}

fn out_code(output: &Output) -> i32 {
    output.status.code().unwrap_or(-1)
}

/// Run `batten wiring gate` in `dir` with `args`.
fn wiring_gate(dir: &Path, args: &[&str]) -> Output {
    batten()
        .current_dir(dir)
        .args(["wiring", "gate"])
        .args(args)
        .streamed_output()
        .expect("the binary runs")
}

/// The hooks in `dir` that are symlinks to the built binary, by name.
fn linked_to_batten(dir: &Path) -> Vec<String> {
    let exe = Path::new(env!("CARGO_BIN_EXE_batten"))
        .canonicalize()
        .unwrap();
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .filter(|entry| {
            std::fs::read_link(entry.path())
                .is_ok_and(|target| target.canonicalize().is_ok_and(|target| target == exe))
        })
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// `batten wiring gate` — the repair the committed row runs, through
/// `session:git-hooks` — links EVERY githooks(5) name to the running binary,
/// answered by the diagnosis it repairs (CLOUD-1991, CLOUD-2339).
///
/// The binary dispatches on argv[0] through `[hook.git]`, so there is no body
/// in the tree to point at: the link IS the registration. A second run is the
/// idempotent arm, and `--check` after it owes nothing.
#[test]
fn wiring_gate_links_every_git_hook_to_the_running_batten() {
    let dir = scratch("wiring-gate-binary");
    write(&dir, "batten.toml", "version = 1\n\n");
    common::init_repo(&dir);

    let gate = |dir: &Path| {
        batten()
            .current_dir(dir)
            .args(["doctor", "gate"])
            .streamed_output()
            .expect("the binary runs")
    };
    assert_eq!(out_code(&gate(&dir)), 1, "a fresh clone bypasses the gate");
    assert_eq!(
        out_code(&wiring_gate(&dir, &["--check"])),
        2,
        "a fresh clone owes the links"
    );

    for pass in ["first", "again"] {
        let linked = wiring_gate(&dir, &[]);
        assert_eq!(out_code(&linked), 0, "{pass}: {}", common::stderr(&linked));
        assert_eq!(
            stdout(&gate(&dir)),
            "commit-gate ok\n",
            "{pass}: the commit path runs batten"
        );
    }
    let linked = linked_to_batten(&dir.join(".git").join("hooks"));
    assert_eq!(linked.len(), 28, "every githooks(5) name: {linked:?}");
    for name in [
        "pre-commit",
        "commit-msg",
        "pre-push",
        "post-checkout",
        "reference-transaction",
    ] {
        assert!(
            linked.iter().any(|linked| linked == name),
            "`{name}` is linked: {linked:?}"
        );
    }
    let checked = wiring_gate(&dir, &["--check"]);
    assert_eq!(out_code(&checked), 0, "{}", common::stderr(&checked));
}

/// A hook that is not batten's and that `[hook.git]` does not declare is KEPT,
/// and `--check` names it: replacing a teammate's pre-push to install batten
/// would be the tool destroying work it was never told about.
#[test]
fn a_foreign_pre_push_survives_wiring_gate_and_check_names_it() {
    let dir = scratch("wiring-gate-foreign");
    write(&dir, "batten.toml", "version = 1\n\n");
    common::init_repo(&dir);
    let body = "#!/bin/sh\necho theirs\n";
    write(&dir, ".git/hooks/pre-push", body);

    let linked = wiring_gate(&dir, &[]);
    assert_eq!(out_code(&linked), 0, "{}", common::stderr(&linked));
    assert_eq!(
        std::fs::read_to_string(dir.join(".git/hooks/pre-push")).unwrap(),
        body
    );
    let linked = linked_to_batten(&dir.join(".git").join("hooks"));
    assert_eq!(linked.len(), 27, "every other name is linked: {linked:?}");

    let checked = wiring_gate(&dir, &["--check"]);
    assert_eq!(out_code(&checked), 2, "a violation exits 2");
    assert_eq!(
        common::stderr(&checked),
        "batten: wiring gate: pre-push git-hook-foreign\n"
    );
}

/// A foreign hook in a SHARED hooks directory is never taken over, even when
/// `[hook.git]` declares its name — other repositories run that file too. The
/// same file in the clone's own directory IS taken over by a declared row.
#[test]
fn a_foreign_hook_in_a_shared_hooks_dir_is_never_taken_over() {
    let dir = scratch("wiring-gate-shared");
    write(
        &dir,
        "batten.toml",
        "version = 1\n\n[hook.git]\npre-commit = [\"true\"]\n",
    );
    common::init_repo(&dir);
    let body = "#!/bin/sh\necho shared\n";

    let shared = scratch("wiring-gate-shared-hooks");
    write(&shared, "pre-commit", body);
    git_in(
        &dir,
        &["config", "core.hooksPath", shared.to_str().unwrap()],
    );
    let kept = wiring_gate(&dir, &[]);
    assert_eq!(out_code(&kept), 0, "{}", common::stderr(&kept));
    assert_eq!(
        std::fs::read_to_string(shared.join("pre-commit")).unwrap(),
        body
    );

    git_in(&dir, &["config", "--unset", "core.hooksPath"]);
    write(&dir, ".git/hooks/pre-commit", body);
    let taken = wiring_gate(&dir, &[]);
    assert_eq!(out_code(&taken), 0, "{}", common::stderr(&taken));
    let linked = linked_to_batten(&dir.join(".git").join("hooks"));
    assert!(linked.iter().any(|name| name == "pre-commit"), "{linked:?}");
}

/// A declared `[hook.git]` row whose program does not resolve is named by
/// `--check`: git gives a hook a near-empty `PATH`, and a row that cannot run
/// is a hook that silently does nothing.
#[test]
fn wiring_gate_check_names_a_declared_hook_whose_program_does_not_resolve() {
    let dir = scratch("wiring-gate-unresolved");
    write(
        &dir,
        "batten.toml",
        "version = 1\n\n[hook.git]\npre-push = [\"no-such-program-cloud-2339\"]\n",
    );
    common::init_repo(&dir);
    assert_eq!(out_code(&wiring_gate(&dir, &[])), 0);

    let checked = wiring_gate(&dir, &["--check"]);
    assert_eq!(out_code(&checked), 2, "a violation exits 2");
    assert_eq!(
        common::stderr(&checked),
        "batten: wiring gate: pre-push git-hook-runner-unresolved\n"
    );
}

/// `batten wiring gate` — the repair the committed row runs, through
/// `session:git-hooks` — linking both hooks, answered by the diagnosis it
/// repairs (CLOUD-1991).
///
/// The task body it retires was `mkdir -p` and two `ln -sfn` against
/// `git rev-parse --git-path hooks`; the verb resolves the same directory the
/// way `doctor gate` does, so the case asks `doctor gate` before and after
/// rather than restating where the hooks live. A second run is the `-f` arm: a
/// clone already carrying hooks is repaired, not refused.
#[test]
fn wiring_gate_links_both_commit_hooks_to_the_checked_in_body() {
    let dir = scratch("wiring-gate-links");
    write(&dir, "batten.toml", "version = 1\n\n");
    write(&dir, "hooks/gate.sh", "#!/bin/sh\nexit 0\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(
            dir.join("hooks/gate.sh"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
    }
    common::init_repo(&dir);

    let gate = |dir: &Path| {
        batten()
            .current_dir(dir)
            .args(["doctor", "gate"])
            .streamed_output()
            .expect("the binary runs")
    };
    assert_eq!(out_code(&gate(&dir)), 1, "a fresh clone bypasses the gate");

    for pass in ["first", "again"] {
        let linked = batten()
            .current_dir(&dir)
            .args(["wiring", "gate", "hooks/gate.sh"])
            .streamed_output()
            .expect("the binary runs");
        assert_eq!(
            out_code(&linked),
            0,
            "{pass}: {}",
            String::from_utf8_lossy(&linked.stderr)
        );
        assert_eq!(
            stdout(&gate(&dir)),
            "commit-gate ok\n",
            "{pass}: both hooks run the body"
        );
    }

    #[cfg(unix)]
    for name in ["pre-commit", "commit-msg", "pre-push"] {
        let target = std::fs::read_link(dir.join(".git").join("hooks").join(name))
            .expect("a symlink, never a copy");
        assert_eq!(
            target.canonicalize().unwrap(),
            dir.join("hooks/gate.sh").canonicalize().unwrap(),
            "`{name}` points at the checked-in body"
        );
    }
}

/// A body the repository does not carry is refused, and nothing is linked: a
/// dangling hook reads to `doctor gate` as missing and to git as absent, so a
/// repair that wrote one would report success over a bypassed gate.
#[test]
fn wiring_gate_refuses_a_body_the_repository_does_not_carry() {
    let dir = scratch("wiring-gate-absent");
    write(&dir, "batten.toml", "version = 1\n\n");
    common::init_repo(&dir);

    let refused = batten()
        .current_dir(&dir)
        .args(["wiring", "gate", "hooks/absent.sh"])
        .streamed_output()
        .expect("the binary runs");
    assert_eq!(
        out_code(&refused),
        1,
        "{}",
        String::from_utf8_lossy(&refused.stderr)
    );
    for name in ["pre-commit", "commit-msg", "pre-push"] {
        assert!(
            std::fs::symlink_metadata(dir.join(".git").join("hooks").join(name)).is_err(),
            "`{name}` was not written"
        );
    }
}
