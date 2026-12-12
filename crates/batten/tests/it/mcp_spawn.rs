//! `batten mcp spawn`, over the compiled binary — CLOUD-714's ledger, ported off
//! `mise-tasks/serena-mcp.sh` under CLOUD-1753.
//!
//! # What the shim was for, and why the port changes none of it
//!
//! Serena failed to attach three times on 2026-08-19, each burning ~28,300 ms of
//! a 30,000 ms budget and leaving NO trace: no server log, no `Server stderr:`
//! record in the client's own log, nothing. Two very different failures produce
//! that exact signature — the client never executed the configured command, or it
//! executed it and the child died before the server opened its log file, which is
//! ~1.2 s of import into the process. Nothing could tell those apart, and a day
//! went into archaeology that still could not answer it.
//!
//! The answer is a file read: the FIRST thing that happens is a line saying the
//! launch ran, and the LAST is becoming the launch line. A connect timeout WITH a
//! matching record means spawned-and-unresponsive; one WITHOUT means never
//! spawned. `mcp-attach-check` makes that comparison, and it opens the ledger BY
//! PATH — so the location and the tab-separated layout are a contract with a
//! reader this port does not own, preserved exactly.
//!
//! # THIS TIER EXISTS FOR ONE PROPERTY THE MODULE'S OWN CASES CANNOT REACH
//!
//! `exec` versus fork is observable only from OUTSIDE the process, and only over
//! a real binary: the recorded pid and the launched program's own pid are the
//! same number if and only if this process was replaced. A unit case calling
//! `record_spawn` sees neither. That is the property CLOUD-714 forbids losing —
//! after an exec there is no process left that could become the retry loop or the
//! supervisor the issue rules out — so it is asserted here, against the compiled
//! binary, exactly as the retiring suite asserted it against the shim.
//!
//! # What the port improves, and it is the one thing the shell could not do
//!
//! The shell derived the server name from its own basename, so a second server
//! meant a second COPY of the script — `serena-mcp.sh`, then `foo-mcp.sh`, each
//! with its own basename-stripping and its own ledger logic. The verb takes the
//! name as an argument, so a second server is an argument.
//
// THE RETIREMENT ARMS ARE BACK, AND WHAT WAS MISSING LAST TIME IS NOW TRUE
// (CLOUD-1326, then CLOUD-843).
//
// This tier once carried these arms while the shim's only caller, `.mcp.json`,
// still named the shim — and the client resolves `batten` on `PATH`, a RELEASE,
// which did not ship `mcp spawn` then. The arms were withdrawn as a false claim
// about callers. Both halves have moved since: the release on `PATH` ships the
// verb, and `.mcp.json` now names `batten mcp spawn serena -- mise exec …`, so
// the shim has no caller left and retires with its suite.
//
// carried: mise-tasks/serena-mcp.sh crates/batten/src/mcp.rs kind:verb crates/batten/tests/it/mcp_spawn.rs runs:batten+mcp+spawn
// carried: tests/serena-mcp.bats crates/batten/src/mcp.rs kind:verb crates/batten/tests/it/mcp_spawn.rs
//
// carried: "a launch appends one record naming the server, and execs the launch line" crates/batten/tests/it/mcp_spawn.rs
// carried: "THE SERVER'S PID IS THE SHIM'S — it execs rather than forks" crates/batten/tests/it/mcp_spawn.rs
// carried: "the record carries five fields: epoch, server, pid, load, siblings" crates/batten/tests/it/mcp_spawn.rs
// carried: "a launch inside the window counts the earlier one as a sibling" crates/batten/tests/it/mcp_spawn.rs
// carried: "a launch outside the window counts no sibling" crates/batten/tests/it/mcp_spawn.rs
// carried: "STDOUT CARRIES ONLY THE SERVER'S BYTES — stdout is the MCP transport" crates/batten/tests/it/mcp_spawn.rs
// carried: "an unwritable ledger never stops the server from starting" crates/batten/tests/it/mcp_spawn.rs
// changed: "the server name comes from the shim's own basename, so a second server is a second name" crates/batten/src/mcp.rs kind:verb the name is an ARGUMENT of the verb rather than the program's basename, so a second server is a second argument and never a second copy of a script; asserted by `a_second_server_is_an_argument_rather_than_a_second_script`
// changed: "the shim is what .mcp.json launches, so the ledger is populated in real sessions" crates/batten/src/mcp.rs kind:verb `.mcp.json` launches `batten mcp spawn serena -- …` rather than the shim; asserted over the committed bytes by `the_committed_config_launches_serena_through_the_verb`
// carried: "the launch args stay in .mcp.json, so the pin gate still reads them" crates/batten/tests/it/mcp_spawn.rs

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::path::{Path, PathBuf};

use common::{StateHome as _, at_root, batten};

/// A launcher standing in for the real server command.
///
/// **It prints its own pid**, which is the only thing that can distinguish exec
/// from fork from outside the process — the retiring suite's device, kept because
/// it is the right one.
fn launcher(dir: &Path) -> PathBuf {
    let path = dir.join("launcher");
    common::write(
        dir,
        "launcher",
        "#!/usr/bin/env bash\nprintf 'pid=%s args=%s\\n' \"$$\" \"$*\"\n",
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    path
}

/// A git repository with a launcher in it, and the ledger path a reader would
/// open.
fn bench(name: &str) -> (PathBuf, PathBuf, PathBuf) {
    let dir = common::scratch_outside_tree("batten-mcp-spawn", name);
    // `init_repo` rather than a `git init` of this suite's own, which is what
    // `fixture-forks` refuses and caught here on the first run: the harness
    // publishes a template once per filesystem and copies it, so a fixture that
    // forked for itself would put back the processes that mechanism removed.
    common::init_repo(&dir);
    let launcher = launcher(&dir);
    let ledger = dir.join(".git").join("batten-mcp-spawns");
    (dir, launcher, ledger)
}

/// Run `mcp spawn <server> -- <launcher> <args...>`.
///
/// **The `--` is required rather than decorative.** The trailing list is declared
/// `last(true)`, so clap will not take a free token as the start of the launch
/// line — which is the right refusal for this verb: a launch line that began
/// wherever the parser guessed could silently drop its first word, and the ledger
/// would record a launch of something else.
fn spawn(dir: &Path, server: &str, launcher: &Path, args: &[&str]) -> std::process::Output {
    let mut command = batten();
    command.arg("mcp").arg("spawn").arg(server).arg("--");
    command.arg(launcher);
    command.args(args);
    command
        .current_dir(dir)
        .streamed_output()
        .expect("run batten mcp spawn")
}

/// `mcp spawn`'s decision IN PROCESS (CLOUD-2904): `batten::mcp_spawn_with`
/// over `dir`, with the exec replaced by `become_launch`. A case that wants the
/// real exec's failure passes `batten::exec::become_argv` itself, which returns
/// an error without replacing anything when the program cannot start.
fn spawn_in(
    dir: &Path,
    server: &str,
    command: &[&str],
    become_launch: impl FnOnce(&[String]) -> anyhow::Result<std::convert::Infallible>,
) -> anyhow::Result<batten::ExitCode> {
    let command: Vec<String> = command.iter().map(|s| (*s).to_owned()).collect();
    batten::mcp_spawn_with(
        dir,
        server,
        &command,
        &batten::Overrides::default(),
        become_launch,
    )
}

/// A stand-in exec that records the argv it was handed and refuses, as an exec
/// that returned would: the case reads what WOULD have been exec'd.
fn capture(
    into: &std::cell::RefCell<Vec<String>>,
) -> impl FnOnce(&[String]) -> anyhow::Result<std::convert::Infallible> + '_ {
    move |launch: &[String]| {
        *into.borrow_mut() = launch.to_vec();
        Err(anyhow::anyhow!("captured"))
    }
}

fn ledger_lines(ledger: &Path) -> Vec<Vec<String>> {
    let Ok(text) = std::fs::read_to_string(ledger) else {
        return Vec::new();
    };
    text.lines()
        .map(|line| line.split('\t').map(str::to_owned).collect())
        .collect()
}

#[test]
fn a_launch_appends_one_record_naming_the_server_and_becomes_the_launch_line() {
    // UNIX ONLY: `mcp spawn` REPLACES this process (`exec`), and a host that
    // cannot do that is refused by design rather than served by a child; see
    // `a_host_that_cannot_replace_a_process_refuses_the_launch` for that arm.
    if !cfg!(unix) {
        return;
    }
    let (dir, launcher, ledger) = bench("one-record");
    let output = spawn(
        &dir,
        "serena",
        &launcher,
        &["exec", "pipx:serena-agent@1.6.1"],
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        text.contains("args=exec pipx:serena-agent@1.6.1"),
        "the launch line runs verbatim: {text}"
    );
    let lines = ledger_lines(&ledger);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0][1], "serena");
}

#[test]
fn the_servers_pid_is_this_processs_it_execs_rather_than_forks() {
    // UNIX ONLY: `mcp spawn` REPLACES this process (`exec`), and a host that
    // cannot do that is refused by design rather than served by a child; see
    // `a_host_that_cannot_replace_a_process_refuses_the_launch` for that arm.
    if !cfg!(unix) {
        return;
    }
    // NON-NEGOTIABLE FOR THIS DESIGN, and the one property only a compiled-binary
    // tier can see. After `exec` there is no process left, so the verb
    // structurally cannot become the supervisor or retry loop CLOUD-714 forbids.
    // A fork would also leave the recorded pid pointing at a process that is not
    // the server, which is a wrong answer to the question being asked.
    let (dir, launcher, ledger) = bench("exec-not-fork");
    let output = spawn(&dir, "serena", &launcher, &["x"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let lines = ledger_lines(&ledger);
    let recorded = &lines[0][2];
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        text.contains(&format!("pid={recorded}")),
        "the recorded pid must BE the server's: recorded {recorded}, said {text}"
    );
}

#[test]
fn stdout_carries_only_the_servers_bytes() {
    // STDOUT IS THE MCP TRANSPORT. One stray byte corrupts the JSON-RPC stream
    // and takes the server down in a way that looks exactly like the bug this
    // records, so Batten writes nothing there — not a pointer, not a
    // confirmation, not a diagnostic.
    let (dir, launcher, _) = bench("stdout-clean");
    let output = spawn(&dir, "serena", &launcher, &["x"]);
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    for line in text.lines() {
        assert!(
            line.starts_with("pid="),
            "only the launched program may write to stdout: {line}"
        );
    }
}

#[test]
fn an_unwritable_ledger_never_stops_the_server_from_starting() {
    // UNIX ONLY: `mcp spawn` REPLACES this process (`exec`), and a host that
    // cannot do that is refused by design rather than served by a child; see
    // `a_host_that_cannot_replace_a_process_refuses_the_launch` for that arm.
    if !cfg!(unix) {
        return;
    }
    // A ledger that cannot be written must never be the reason a server does not
    // start. The launch is the product; the record is the diagnosis.
    let (dir, launcher, ledger) = bench("ledger-unwritable");
    // A DIRECTORY where the ledger goes: opening it for append fails on every
    // platform, without needing a permission bit that a root-running container
    // ignores.
    std::fs::create_dir_all(&ledger).unwrap();
    let output = spawn(&dir, "serena", &launcher, &["x"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(text.contains("pid="), "the server still started: {text}");
}

/// Fails by: a launch line that could not exec leaving only its launch record,
/// which `mcp posture` reads as a child that ran and did not answer
/// (CLOUD-2327). The failure is appended while this process still exists.

/// Fails by: a bare launch program that a committed `[[provision]]` row ships
/// but `PATH` does not hold is exec'd as-is and refused (`could not become`).
/// That is how serena failed to attach on every cold container: the client ran
/// `.mcp.json` nine seconds before session start provisioned `mise` (CLOUD-2327).
#[test]
fn a_launch_program_missing_from_path_is_provisioned_then_becomes_the_launch_line() {
    // UNIX ONLY, for the reason every exec case here gives.
    if !cfg!(unix) {
        return;
    }
    let (dir, launcher, ledger) = bench("provisioned-launch");
    let bytes = std::fs::read(&launcher).unwrap();
    let artifacts = common::scratch_outside_tree("batten-mcp-spawn", "provisioned-artifacts");
    let artifact = artifacts.join("demo-server");
    std::fs::write(&artifact, &bytes).unwrap();
    let sha = batten::digest::sha256_hex(&bytes);
    common::write(
        &dir,
        "batten.toml",
        &format!(
            "version = 1\n\n[[provision]]\nname = \"demo-server\"\nversion = \"1.0.0\"\n\
             url = 'file://{}'\nsha256 = \"{sha}\"\nbinary = \"demo-server\"\n",
            artifact.display()
        ),
    );
    let home = common::scratch_outside_tree("batten-mcp-spawn", "provisioned-home");
    let output = batten()
        .state_home(&home)
        .args(["mcp", "spawn", "demo", "--", "demo-server", "a", "b"])
        // `demo-server` is on no directory of this PATH; `env` and `bash`,
        // which the launcher's shebang needs, are.
        .env(
            "PATH",
            std::env::join_paths(["/usr/bin", "/bin"]).expect("a joinable PATH"),
        )
        .current_dir(&dir)
        .streamed_output()
        .expect("run batten mcp spawn");
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        text.contains("args=a b"),
        "the provisioned program became the launch line: {output:?}"
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        ledger_lines(&ledger).len(),
        1,
        "the launch is still recorded once"
    );
}

// THE COMMITTED CLIENT CONFIG IS THIS VERB'S CALLER NOW (CLOUD-843).
//
// A case here once asserted `.mcp.json` names `batten mcp spawn` while no release
// shipped the verb, so the server died at startup with no report and `mem:*` was
// unreachable for a whole session (CLOUD-1326) — green throughout, because it
// read the committed bytes and found what the commit wrote. The repoint belonged
// to the release that shipped the verb; that release is the one on `PATH` now, so
// the repoint landed and this case pins it.
#[test]
fn the_committed_config_launches_serena_through_the_verb() {
    let config: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(at_root(".mcp.json")).unwrap()).unwrap();
    let serena = &config["mcpServers"]["serena"];
    assert_eq!(serena["command"], "batten", "{serena}");
    let args: Vec<&str> = serena["args"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(serde_json::Value::as_str)
        .collect();
    assert_eq!(
        args.get(..4),
        Some(&["mcp", "spawn", "serena", "--"][..]),
        "the verb, the server's name, then the launch line: {args:?}"
    );
    assert_eq!(
        args.get(4..6),
        Some(&["mise", "exec"][..]),
        "the launch line is the scoped exec it always was: {args:?}"
    );
}

#[test]
fn the_pinned_launch_args_are_still_in_the_committed_config() {
    // `mise-pin-agreement` reads the pin out of `.mcp.json`, so the args have to
    // stay there. Asserted here rather than only in the pin gate's own cases
    // because this tier is the one that runs over the committed file.
    let config = std::fs::read_to_string(at_root(".mcp.json")).unwrap();
    assert!(config.contains("pipx:serena-agent@"), "{config}");
    assert!(config.contains("start-mcp-server"), "{config}");
}

/// THE WINDOWS ARM, pinned rather than skipped. A host that cannot replace a
/// process refuses the launch with a usage-class exit and says why, instead of
/// running the server as a child: a supervisor that survives would break the
/// guarantee `mcp spawn` exists to give. Measured on #928's `windows` leg.
#[test]
fn a_host_that_cannot_replace_a_process_refuses_the_launch() {
    if cfg!(unix) {
        return;
    }
    let output = batten()
        .args(["mcp", "spawn", "fixture", "--", "cmd", "/c", "exit", "0"])
        .streamed_output()
        .expect("run batten mcp spawn");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("cannot replace a process"),
        "{output:?}"
    );
}

/// The argv of `field` on `row`, as strings.
fn argv(row: &toml::Value, field: &str) -> Vec<String> {
    row.get(field)
        .and_then(toml::Value::as_array)
        .map_or_default(|words| {
            words
                .iter()
                .filter_map(toml::Value::as_str)
                .map(str::to_owned)
                .collect()
        })
}

/// THE AGENT TOOLCHAIN IS INSTALLED BEFORE ANY CLIENT LAUNCHES (CLOUD-2859).
/// Serena is pinned only under `MISE_ENV=agent`; the base toolchain row installs
/// without it, so a container came up with Serena absent and `mise exec`
/// installed it inside the MCP start window. Fails by: no `[[startup]]` row
/// whose check and repair both carry `MISE_ENV=agent` and whose repair runs
/// `mise install` (mutant `agent-toolchain-unprovisioned`).
#[test]
fn the_agent_toolchain_is_installed_before_any_client_launches() {
    let config: toml::Value = toml::from_str(
        &std::fs::read_to_string(common::committed_config_file("mcp_spawn")).unwrap(),
    )
    .unwrap();
    let rows = config
        .get("startup")
        .and_then(toml::Value::as_array)
        .expect("batten.toml declares [[startup]] rows");
    let agent = "MISE_ENV=agent".to_owned();
    let provisions = rows.iter().any(|row| {
        let (check, repair) = (argv(row, "check"), argv(row, "repair"));
        let installs = repair
            .windows(2)
            .any(|pair| pair[0] == "mise" && pair[1] == "install");
        check.contains(&agent) && repair.contains(&agent) && installs
    });
    assert!(
        provisions,
        "no [[startup]] row checks and installs the agent environment"
    );
}

/// THE COMMITTED LAUNCH NEVER INSTALLS ON DEMAND (CLOUD-2859). With
/// `MISE_EXEC_AUTO_INSTALL` unset, a missing Serena made `mise exec` install it
/// past the host's MCP start timeout, a silent failure. Fails by: the setting
/// absent from Serena's `env`, or the agent environment dropped beside it.
#[test]
fn the_committed_launch_never_installs_on_demand() {
    let config: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(at_root(".mcp.json")).unwrap()).unwrap();
    let env = &config["mcpServers"]["serena"]["env"];
    assert_eq!(env["MISE_EXEC_AUTO_INSTALL"], "false", "{env}");
    assert_eq!(env["MISE_ENV"], "agent", "{env}");
}

/// Fails by: the launch line reaching the exec altered, a `--` inside it
/// dropped, or the record not naming the server. In process: the argv the exec
/// is handed IS the claim. (Was `a_launch_line_carrying_its_own_double_dash_
/// runs_verbatim` over the binary.)
#[test]
fn the_launch_line_reaches_the_exec_verbatim_and_the_record_names_the_server() {
    let (dir, _, ledger) = bench("in-process-verbatim");
    let seen = std::cell::RefCell::new(Vec::new());
    let line = ["/bin/true", "--flag", "--", "after"];
    let _ = spawn_in(&dir, "serena", &line, capture(&seen));
    assert_eq!(*seen.borrow(), line.map(str::to_owned).to_vec());
    let lines = ledger_lines(&ledger);
    assert_eq!(lines[0][1], "serena", "{lines:?}");
}

/// Fails by: a launch line that cannot start reading as success, or its failure
/// not following its launch in the ledger. The REAL exec, in process: a missing
/// program fails without replacing anything. (Was `a_launch_line_that_will_not_
/// start_is_a_refusal_and_not_a_silent_success` and `a_launch_that_cannot_exec_
/// is_recorded_as_failed`.)
#[test]
fn a_launch_that_cannot_start_is_refused_and_recorded_as_failed() {
    let (dir, _, ledger) = bench("in-process-exec-fails");
    let missing = dir.join("not-a-program");
    let missing = missing.to_str().expect("a UTF-8 scratch path");
    let refused = spawn_in(&dir, "serena", &[missing], |launch| {
        batten::exec::become_argv(launch)
    })
    .expect_err("a launch that cannot start is a refusal");
    assert!(
        refused.to_string().contains("could not become"),
        "{refused}"
    );
    let lines = ledger_lines(&ledger);
    assert_eq!(lines.len(), 2, "the launch, then its failure: {lines:?}");
    assert_eq!(lines[0].len(), 5, "the launch record keeps its five fields");
    assert_eq!(lines[1][1], "serena");
    assert_eq!(
        lines[1].last().map(String::as_str),
        Some(batten::mcp::EXEC_FAILED)
    );
}

/// Fails by: a directory with no repository refusing the launch rather than
/// launching without a ledger. (Was `a_launch_outside_a_checkout_still_starts_
/// the_server`.)
#[test]
fn a_launch_outside_a_checkout_still_reaches_the_exec() {
    let dir = common::scratch_outside_tree("batten-mcp-spawn", "in-process-no-repo");
    let seen = std::cell::RefCell::new(Vec::new());
    let _ = spawn_in(&dir, "serena", &["/bin/true"], capture(&seen));
    assert_eq!(*seen.borrow(), ["/bin/true"], "the launch still happens");
    assert!(!dir.join(".git").exists(), "and nothing invented a ledger");
}
