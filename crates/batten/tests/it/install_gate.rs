//! The install gate (CLOUD-2840), over the compiled binary. Before the agent
//! dispatches the session's install task, every call but a read and the
//! dispatch is held, and the refusal names the dispatch. While the task runs, a
//! call naming a program it may still be installing is held as could-not-look,
//! pointing at the task; it runs once the task says `ok`; and a failed or dead
//! task is refused naming what happened.
//!
//! The setup task is a record in the fixture's registry, written the way
//! `batten task register` writes one. A RUNNING task is this test process itself,
//! keyed on its own pid and start tick, which is what makes the registry read it
//! live; a FINISHED one is a pid the kernel never assigns, carrying its last
//! phase.

#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;
use std::path::{Path, PathBuf};

/// A program no `PATH` on any machine resolves.
const ABSENT: &str = "batten-install-gate-no-such-tool";

/// A pid above every assignable number (`/proc/sys/kernel/pid_max` <= 2^22).
const NO_SUCH_PID: &str = "4194305";

/// A bench registering ONLY `tool install pending`, from its committed bytes.
fn bench(name: &str) -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let module = batten::fsio::stream::source_text(root.join("policy/install-gate.rego"))
        .expect("the module is readable");
    common::Fixture::new(name)
        .config(
            "version = 1\n\n\
             [[rule]]\nid = \"tool install pending\"\nkind = \"policy\"\n\
             scope = \"mediated_call\"\nmodule = \"policy/install-gate.rego\"\n\
             severity = \"deny\"\n\n\
             [[verdict]]\nid = \"tool install pending\"\n\
             gloss = \"a program this call runs may still be installing\"\n\
             class = \"held while the session's setup task installs\"\n\n\
             [[verdict.route]]\nid = \"tool install first\"\nkind = \"command\"\n\
             target = \"batten startup --repair\"\n\n\
             [[hook.handler]]\nid = \"setup\"\non = \"session-start\"\nrun = [\"true\"]\n\
             timeout_ms = 5000\n",
        )
        .file("policy/install-gate.rego", &module)
        .git()
        .base_commit()
        .build()
}

/// Record the setup task under `pid` in `phase`, keyed as the registry keys it.
fn setup(dir: &Path, pid: &str, phase: &str) {
    let git_dir = batten::git::git_dir(&batten_ambient::host::current().unwrap_or_default(), dir)
        .expect("the bench has a git dir");
    // THE SETUP DIRECTORY `SessionStart` PREPARES, with what a task leaves in
    // it for the session it ran for: its start, and its finish once its phase
    // is terminal. The gate reads no registry where no setup was prepared.
    let setup = batten::session_setup::dir_of(&common::case_env(), &git_dir);
    std::fs::create_dir_all(&setup).expect("the setup dir");
    std::fs::write(setup.join("session"), "").expect("the session");
    std::fs::write(setup.join("began"), format!("\t{pid}")).expect("the start");
    let _ = std::fs::remove_file(setup.join("done"));
    if phase == "ok" || phase == "failed" {
        std::fs::write(setup.join("done"), format!("\t{phase}\t{pid}")).expect("the finish");
    }
    let registry = git_dir.join("batten-tasks");
    std::fs::create_dir_all(&registry).expect("a registry");
    for stale in std::fs::read_dir(&registry).expect("the registry lists") {
        std::fs::remove_file(stale.expect("an entry").path()).expect("cleared");
    }
    let tick = batten::task::process_start(pid).unwrap_or_default();
    std::fs::write(
        registry.join(pid),
        format!(
            "task: session-setup\npid: {pid}\npgid: {pid}\nphase: {phase}\n\
             started_at: 1000\nphase_since: 1000\ntick: \ntick_at: \nsig: \nsig_at: \n\
             cmdline_sha256: \nproc_start: {tick}\n"
        ),
    )
    .expect("a record");
}

/// A `PreToolUse` Bash call running `command` in `dir`: what the door said.
fn call(dir: &Path, command: &str) -> String {
    call_with(dir, command, &[])
}

/// [`call`], backgrounded as the dispatch instruction asks, with `envs` set.
fn call_with(dir: &Path, command: &str, envs: &[(&str, &std::ffi::OsStr)]) -> String {
    tool_call(
        dir,
        "Bash",
        &batten_facts::json::json!({"command": command, "run_in_background": true}),
        envs,
    )
}

/// A `PreToolUse` call to `tool` with `input`: what the door said.
fn tool_call(
    dir: &Path,
    tool: &str,
    input: &batten_facts::json::Value,
    envs: &[(&str, &std::ffi::OsStr)],
) -> String {
    let payload = batten_facts::json::json!({
        "hook_event_name": "PreToolUse",
        "cwd": dir,
        "tool_name": tool,
        "tool_input": input,
    })
    .to_string();
    let mut command = common::batten();
    for (key, value) in envs {
        command.env(key, value);
    }
    let answer = common::stdin_run(
        &mut command,
        dir,
        &["adjudicate", "--harness", "claude-code"],
        &payload,
    );
    format!("{}{}", common::stdout(&answer), common::stderr(&answer))
}

/// The session's `SessionStart` through the door: what it said.
fn session_start(dir: &Path) -> String {
    session_start_with(dir, &[])
}

/// [`session_start`], with `envs` set.
fn session_start_with(dir: &Path, envs: &[(&str, &std::ffi::OsStr)]) -> String {
    let payload = batten_facts::json::json!({
        "hook_event_name": "SessionStart",
        "source": "startup",
        "cwd": dir,
    })
    .to_string();
    let mut command = common::batten();
    for (key, value) in envs {
        command.env(key, value);
    }
    let answer = common::stdin_run(
        &mut command,
        dir,
        &["adjudicate", "--harness", "claude-code"],
        &payload,
    );
    format!("{}{}", common::stdout(&answer), common::stderr(&answer))
}

/// A `cargo` under a fixture environment manager's install root, first on
/// `PATH`: the shim an install may not have filled yet. Answers the
/// environment a call needs to see it so.
fn shimmed(dir: &Path) -> Vec<(&'static str, std::ffi::OsString)> {
    use std::os::unix::fs::PermissionsExt as _;
    let data = dir.join("mise-data");
    let bin = data.join("installs/rust/1.0/bin");
    std::fs::create_dir_all(&bin).expect("the install root");
    let cargo = bin.join("cargo");
    std::fs::write(&cargo, "#!/bin/sh\n").expect("the shim");
    std::fs::set_permissions(&cargo, std::fs::Permissions::from_mode(0o755))
        .expect("the shim is runnable");
    let path = std::env::join_paths(
        std::iter::once(bin).chain(std::env::split_paths(&common::ambient_path())),
    )
    .expect("a joinable PATH");
    vec![("MISE_DATA_DIR", data.into_os_string()), ("PATH", path)]
}

/// The policy input `adjudicate --show-input` stored for this Bash call at
/// `event`: the view its pointer names, one `## /path` heading per field.
fn input_at(dir: &Path, event: &str, command: &str) -> String {
    let payload = batten_facts::json::json!({
        "hook_event_name": event,
        "cwd": dir,
        "tool_name": "Bash",
        "tool_input": {"command": command},
        "tool_response": {"stdout": "", "stderr": "", "interrupted": false},
    })
    .to_string();
    let answer = common::stdin_run(
        &mut common::batten(),
        dir,
        &["adjudicate", "--harness", "claude-code", "--show-input"],
        &payload,
    );
    let said = common::stderr(&answer);
    let view = said
        .split("; read ")
        .nth(1)
        .and_then(|rest| rest.split_whitespace().next())
        .unwrap_or_else(|| panic!("no pointer: {said}"));
    batten::fsio::stream::source_text(view).expect("the view reads")
}

fn held(said: &str) -> bool {
    said.contains("tool install pending")
}

/// Fails by: the gate left open while the setup task runs — mutant
/// `install-gate-open` — so a program it has not installed yet runs and fails
/// as if the work were wrong.
#[test]
fn a_pending_program_is_held_while_the_setup_task_runs() {
    let dir = bench("install-gate-running");
    assert!(
        !held(&call(&dir, &format!("{ABSENT} --version"))),
        "no setup task is recorded, so nothing is held"
    );
    setup(&dir, &std::process::id().to_string(), "repair");
    let said = call(&dir, &format!("{ABSENT} --version"));
    assert!(held(&said), "a program nothing resolves is held: {said}");
    assert!(
        said.contains("session-setup running") && said.contains("batten startup --repair"),
        "the hold names the task, says it is still running, and names the dispatch: {said}"
    );
    let env = shimmed(&dir);
    let env: Vec<(&str, &std::ffi::OsStr)> = env
        .iter()
        .map(|(key, value)| (*key, value.as_os_str()))
        .collect();
    let said = call_with(&dir, "cargo build", &env);
    assert!(
        held(&said) && said.contains("session-setup running"),
        "a program under the install root is held: {said}"
    );
    let said = call_with(&dir, "mise run x", &env);
    assert!(
        held(&said) && said.contains("mise"),
        "the manager itself is held, wherever it resolves: {said}"
    );
    assert!(
        !held(&call_with(&dir, "git status", &env)),
        "git is admitted"
    );
}

/// Fails by: a call made before the install task is dispatched admitted —
/// mutant `dispatch-gate-open` — so the session runs on a container nothing
/// set up; a read refused, so the session cannot even look; the dispatch
/// itself refused, so the hold can never end; or a refusal that does not say
/// what to dispatch.
#[test]
fn a_call_before_the_dispatch_is_held_and_a_read_is_not() {
    let dir = bench("install-gate-undispatched");
    let said = call(&dir, "cargo build");
    assert!(!held(&said), "no session prepared setup yet: {said}");
    let started = session_start(&dir);
    assert!(
        started.contains("batten startup --repair"),
        "the door names the dispatch: {started}"
    );
    let said = call(&dir, "cargo build");
    assert!(
        held(&said)
            && said.contains("session-setup undispatched")
            && said.contains("batten startup --repair"),
        "a mutating call is held with the dispatch as its remedy: {said}"
    );
    let target = dir.join("x").display().to_string();
    let said = tool_call(
        &dir,
        "Write",
        &batten_facts::json::json!({"file_path": target, "content": "x"}),
        &[],
    );
    assert!(held(&said), "a write tool is held: {said}");
    let source = dir.join("README").display().to_string();
    let said = tool_call(
        &dir,
        "Read",
        &batten_facts::json::json!({"file_path": source}),
        &[],
    );
    assert!(!held(&said), "a read is admitted: {said}");
    // GIT IS NO READ BEFORE THE DISPATCH (r5): its options and `GIT_*`
    // variables can make it run a program, and the reading that tells them
    // apart is the library's, which the pinned release may not carry.
    for command in [
        "git status",
        "git -c core.fsmonitor=./x status",
        "GIT_EXTERNAL_DIFF=./x git status",
    ] {
        assert!(held(&call(&dir, command)), "`{command}` is held");
    }
    assert!(!held(&call(&dir, "cat README")), "a reader is a read");
    assert!(
        held(&call(&dir, "cat README > copy")),
        "a reader that writes a file is not"
    );
    assert!(
        !held(&call(&dir, "batten startup --repair")),
        "the dispatch is admitted"
    );
    let foreground = tool_call(
        &dir,
        "Bash",
        &batten_facts::json::json!({"command": "batten startup --repair", "run_in_background": false}),
        &[],
    );
    assert!(
        held(&foreground),
        "but never in the foreground: {foreground}"
    );
    // AN INLINE CALL AS CLAUDE CODE SENDS IT: `run_in_background` omitted
    // (review of 076a19082). Refused, naming the dispatch to run instead.
    let inline = tool_call(
        &dir,
        "Bash",
        &batten_facts::json::json!({"command": "batten startup --repair"}),
        &[],
    );
    assert!(
        held(&inline) && inline.contains("batten startup --repair"),
        "an inline dispatch is refused with the instruction: {inline}"
    );
}

/// A SESSION PREPARED UNDER ANOTHER STATE ROOT HOLDS NOTHING HERE (CLOUD-2789).
///
/// Land lap 10 failed 25 cases (`gh_guard`, `git_preset`, `forced_push`,
/// `preset_segments`, ...) on `tool install pending at session-setup
/// undispatched`: they adjudicate the committed policy at the checkout itself,
/// and the setup record lived under that checkout's git dir, so each read
/// whatever the HOST's session had left there, green where the host dispatched
/// setup and red where it only prepared it. The record is the session's, and a
/// session's state lives under the state root every harness spawn contains, so
/// a case reads the record of its own state root and never the host's.
///
/// The host here is a second state root over the SAME repository: a session
/// prepared there and never dispatched holds its own calls (anti-vacuity), and
/// a call under this case's own root is not held.
///
/// Fails by: the record kept beside the repository rather than under the
/// state root, so the host's undispatched setup holds this call.
#[test]
fn a_session_prepared_under_another_state_root_holds_nothing_here() {
    let dir = bench("install-gate-host-setup");
    let host = common::scratch("install-gate-host-state");
    let pins: Vec<(&str, &std::ffi::OsStr)> = batten::testing::state_pins(&host)
        .into_iter()
        .map(|(key, value)| (key, value.as_os_str()))
        .collect();
    let started = session_start_with(&dir, &pins);
    assert!(
        started.contains("batten startup --repair"),
        "the host prepared setup and was told to dispatch it: {started}"
    );
    assert!(
        held(&call_with(&dir, "cargo build", &pins)),
        "the host's own call is held until it dispatches"
    );
    let said = call(&dir, "cargo build");
    assert!(
        !held(&said),
        "a call under another state root read the host's setup: {said}"
    );
}

/// Fails by: an inline `batten startup --repair` admitted in any state —
/// mutant `inline-dispatch-open` — so a dispatch holds the turn for minutes.
/// `batten` lives outside every install root, so phase (b) alone never named
/// it, and an `ok` setup judges nothing else.
#[test]
fn an_inline_dispatch_is_held_in_every_state() {
    let dir = bench("install-gate-inline");
    let _ = session_start(&dir);
    let inline = |dir: &Path| {
        tool_call(
            dir,
            "Bash",
            &batten_facts::json::json!({"command": "batten startup --repair"}),
            &[],
        )
    };
    let said = inline(&dir);
    assert!(held(&said), "undispatched: {said}");
    let alive = std::process::id().to_string();
    for (pid, phase) in [
        (alive.as_str(), "handlers"),
        (NO_SUCH_PID, "failed"),
        (NO_SUCH_PID, "ok"),
    ] {
        setup(&dir, pid, phase);
        let said = inline(&dir);
        assert!(
            held(&said) && said.contains("batten startup --repair inline"),
            "{phase}: an inline dispatch is held: {said}"
        );
        assert!(
            !held(&call(&dir, "batten startup --repair")),
            "{phase}: the background dispatch is admitted"
        );
    }
}

/// A shell call through `harness`'s `PreToolUse`-moment `event`, its command
/// nested under `tool_input` as every host but Cursor's specialized events
/// nests it: what the door said.
fn host_call(dir: &Path, harness: &str, event: &str, command: &str) -> String {
    let payload = batten_facts::json::json!({
        "hook_event_name": event,
        "cwd": dir,
        "tool_name": "Bash",
        "tool_input": {"command": command},
    })
    .to_string();
    let answer = common::stdin_run(
        &mut common::batten(),
        dir,
        &["adjudicate", "--harness", harness],
        &payload,
    );
    format!("{}{}", common::stdout(&answer), common::stderr(&answer))
}

/// Fails by: the dispatch admitted only with a background flag — mutant
/// `host-dispatch-unread` — so a host whose shell tool sends none (Cursor,
/// Codex, Gemini, Copilot) can never dispatch, and phase (a) holds that
/// session for good. On such a host the inline dispatch is the one it can
/// make. Each host's ordinary mutating call is still held, so the case reads
/// the gate rather than a host it never reached; Claude Code, which has the
/// facility, still holds its inline dispatch.
#[test]
fn a_host_without_a_background_facility_dispatches_inline() {
    let dir = bench("install-gate-hosts");
    let _ = session_start(&dir);
    for (harness, event) in [
        ("codex-cli", "PreToolUse"),
        ("gemini-cli", "BeforeTool"),
        ("copilot-cli", "PreToolUse"),
    ] {
        let said = host_call(&dir, harness, event, "cargo build");
        assert!(held(&said), "{harness}: a mutating call is held: {said}");
        let said = host_call(&dir, harness, event, "batten startup --repair");
        assert!(
            !held(&said),
            "{harness}: the inline dispatch is admitted: {said}"
        );
    }
    assert!(
        held(&cursor_shell(&dir, "cargo build")),
        "cursor: a mutating call is held"
    );
    let said = cursor_shell(&dir, "batten startup --repair");
    assert!(
        !held(&said),
        "cursor: the inline dispatch is admitted: {said}"
    );
    let said = host_call(&dir, "claude-code", "PreToolUse", "batten startup --repair");
    assert!(
        held(&said) && said.contains("batten startup --repair inline"),
        "claude-code: the inline dispatch is still held: {said}"
    );
}

/// Fails by: a reader the install may own admitted before the dispatch —
/// mutant `pending-read-open` — so a shim under the manager's root runs the
/// manager, whose auto-install runs before setup.
#[test]
fn a_reader_the_install_may_own_is_held_before_the_dispatch() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = bench("install-gate-pending-reader");
    let _ = session_start(&dir);
    let data = dir.join("mise-data");
    let bin = data.join("installs/cat/1.0/bin");
    std::fs::create_dir_all(&bin).expect("the install root");
    let cat = bin.join("cat");
    std::fs::write(&cat, "#!/bin/sh\n").expect("the shim");
    std::fs::set_permissions(&cat, std::fs::Permissions::from_mode(0o755))
        .expect("the shim is runnable");
    let path = std::env::join_paths(
        std::iter::once(bin).chain(std::env::split_paths(&common::ambient_path())),
    )
    .expect("a joinable PATH");
    let env = [
        ("MISE_DATA_DIR", data.as_os_str()),
        ("PATH", path.as_os_str()),
    ];
    let said = call_with(&dir, "cat README", &env);
    assert!(
        held(&said),
        "a reader under the install root is held: {said}"
    );
    assert!(
        !held(&call(&dir, "cat README")),
        "the same reader resolved outside it is a read"
    );
}

/// A call through Cursor's shell hook, which names its tool `Shell`.
fn cursor_shell(dir: &Path, command: &str) -> String {
    let payload = batten_facts::json::json!({
        "hook_event_name": "beforeShellExecution",
        "cwd": dir,
        "command": command,
    })
    .to_string();
    let answer = common::stdin_run(
        &mut common::batten(),
        dir,
        &["adjudicate", "--harness", "cursor"],
        &payload,
    );
    format!("{}{}", common::stdout(&answer), common::stderr(&answer))
}

/// Fails by: phase (a) reading a read only by Claude Code's tool names —
/// mutant `neutral-read-unread` — so a host the library does not know
/// (Cursor's `Shell`) cannot look before it dispatches.
#[test]
fn a_host_neutral_read_is_admitted_before_the_dispatch() {
    let dir = bench("install-gate-neutral");
    let _ = session_start(&dir);
    for command in ["ls", "cat README"] {
        let said = cursor_shell(&dir, command);
        assert!(!held(&said), "`{command}` is a read on any host: {said}");
    }
    let said = cursor_shell(&dir, "touch a");
    assert!(held(&said), "a write is held on any host: {said}");
}

/// Each state the gate judges, recorded as [`setup`] records it: `None` is the
/// session `SessionStart` prepared and nothing dispatched.
fn states() -> Vec<(&'static str, Option<(String, &'static str)>)> {
    let alive = std::process::id().to_string();
    vec![
        ("undispatched", None),
        ("running", Some((alive, "handlers"))),
        ("failed", Some((NO_SUCH_PID.to_owned(), "failed"))),
        ("crashed", Some((NO_SUCH_PID.to_owned(), "repair"))),
        ("ok", Some((NO_SUCH_PID.to_owned(), "ok"))),
    ]
}

/// A tool call with no arguments: the shape of a notification read or of an
/// MCP method called bare.
fn bare(dir: &Path, tool: &str) -> String {
    tool_call(dir, tool, &batten_facts::json::json!({}), &[])
}

/// THE CALLS THAT DELIVER INSTRUCTIONS ARE NEVER HELD (CLOUD-2840 r6). A held
/// child whose parent had answered could not read the answer: the host's
/// notification read was itself held, so the child asked the same question
/// from 17:48Z to 21:33Z and was archived. A gate that holds the channel its
/// remedy may arrive on deadlocks every session waiting on another.
///
/// Fails by: the notification read held before the dispatch — mutant
/// `notification-read-held`; an MCP read held — mutant `mcp-read-held`; or
/// every MCP method admitted, writes included — mutant `mcp-read-unjudged`.
#[test]
fn a_held_session_reads_its_instructions_in_every_state() {
    let dir = bench("install-gate-instructions");
    let _ = session_start(&dir);
    let reads = [
        "ReadNotifications",
        "mcp__claude-code-remote__list_events",
        "mcp__4db58e41-cd4e-4818-8922-46cf616593f4__list_comments",
    ];
    for (state, record) in states() {
        if let Some((pid, phase)) = &record {
            setup(&dir, pid, phase);
        }
        for tool in reads {
            let said = bare(&dir, tool);
            assert!(!held(&said), "{state}: `{tool}` is admitted: {said}");
        }
    }
    // WHAT IT HELD BEFORE, IT STILL HOLDS: a fresh bench, undispatched.
    let dir = bench("install-gate-instructions-held");
    let _ = session_start(&dir);
    for tool in ["mcp__claude-code-remote__send_message", "Grep"] {
        let said = bare(&dir, tool);
        assert!(
            held(&said) && said.contains("session-setup undispatched"),
            "`{tool}` is still held before the dispatch: {said}"
        );
    }
}

/// THE REPOSITORY ATTACH IS NEVER HELD BEFORE THE DISPATCH. Measured
/// 2026-12-01 on five dispatched sessions: `lease carry blocked` held every
/// shell call, the dispatch included, until the state repository was attached,
/// and named the host's `add_repo` as its remedy; this gate held `add_repo`
/// until the dispatch. Neither remedy could be run and no session started.
///
/// Fails by: the attach held before the dispatch — mutant `attach-held`.
#[test]
fn a_held_session_attaches_a_repository_before_the_dispatch() {
    let dir = bench("install-gate-attach");
    let _ = session_start(&dir);
    // ANTI-VACUITY: this bench holds another write on the same connector.
    let said = bare(&dir, "mcp__claude-code-remote__send_message");
    assert!(
        held(&said) && said.contains("session-setup undispatched"),
        "a write on the connector is held before the dispatch: {said}"
    );
    for tool in [
        "mcp__claude-code-remote__add_repo",
        "mcp__Claude_Code_Remote__add_repo",
    ] {
        let said = bare(&dir, tool);
        assert!(!held(&said), "`{tool}` is admitted: {said}");
    }
}

/// Every runnable remedy a refusal prints: each `run <argv>` clause, up to the
/// clause's end, unescaped from the host's JSON envelope.
fn remedies(said: &str) -> Vec<String> {
    let said = said.replace("\\n", "\n").replace("\\\"", "\"");
    said.split("; run ")
        .skip(1)
        .map(|rest| {
            rest.split(['\n', ';'])
                .next()
                .unwrap_or_default()
                .split(" — ")
                .next()
                .unwrap_or_default()
                .trim()
                .to_owned()
        })
        .collect()
}

/// NO REMEDY THE GATE PRINTS IS ONE IT REFUSES (CLOUD-2840 r6). A refusal whose
/// remedy the gate itself refuses is a remedy cycle: the session does what it
/// is told and is held again, and only a human can break it. In every state,
/// each call the gate refuses there names at least one remedy, and each
/// remedy, run the way the session's instruction asks (in the background, on a
/// host that has one), is admitted in that same state.
///
/// Fails by: the dispatch held in a state whose refusal names it, or a refusal
/// printing any other remedy this gate holds.
#[test]
fn every_remedy_the_gate_prints_is_admitted_in_its_state() {
    let dir = bench("install-gate-remedies");
    let _ = session_start(&dir);
    let inline = batten_facts::json::json!({"command": "batten startup --repair"});
    let mut judged = 0;
    for (state, record) in states() {
        if let Some((pid, phase)) = &record {
            setup(&dir, pid, phase);
        }
        let mut refusals = vec![tool_call(&dir, "Bash", &inline, &[])];
        if state != "ok" {
            refusals.push(call(&dir, &format!("{ABSENT} --version")));
        }
        if state == "undispatched" {
            refusals.push(bare(&dir, "Grep"));
            refusals.push(bare(&dir, "mcp__claude-code-remote__send_message"));
        }
        for said in refusals {
            assert!(held(&said), "{state}: the probe is refused: {said}");
            let printed = remedies(&said);
            assert!(
                !printed.is_empty(),
                "{state}: a refusal names its remedy: {said}"
            );
            for remedy in printed {
                let answer = call(&dir, &remedy);
                assert!(
                    !held(&answer),
                    "{state}: the remedy `{remedy}` the gate printed is admitted: {answer}"
                );
                judged += 1;
            }
        }
    }
    assert!(judged >= 10, "every state was judged: {judged}");
}

/// Fails by: the committed `batten.toml` not loading with this verdict's
/// route, or its `command` route carrying anything but the dispatch's argv. A
/// command route's target is the refusal's runnable fix, split on whitespace,
/// so prose there (r4's) is an argv nobody can run (r5). The wait and the
/// per-host spelling are the class's. The bench above builds its own config,
/// so only this case reads the shipped one.
///
/// Fails too by: the class naming a command to wait with. While setup runs,
/// this gate holds the environment manager, and `task run loose` refuses a
/// bare spelling of any task it wraps: `batten task alive`, the wait r3 named,
/// was refused toward `mise run alive`, which this gate held, a remedy cycle.
#[test]
fn the_committed_config_names_the_dispatch_and_the_wait() {
    let said = common::run(
        common::committed_repo(),
        &["policy", "explain", "tool install pending"],
    );
    let text = format!("{}{}", common::stdout(&said), common::stderr(&said));
    assert!(said.status.success(), "the committed config loads: {text}");
    let route = text
        .lines()
        .find(|line| line.starts_with("tool install first"))
        .unwrap_or_else(|| panic!("the dispatch route is declared: {text}"));
    let target = route
        .split_whitespace()
        .skip_while(|word| *word != "command")
        .skip(1);
    assert!(
        target.eq(["batten", "startup", "--repair"]),
        "the route's target is the dispatch's argv and nothing else: {route}"
    );
    assert!(
        text.contains("Run nothing to wait") && !text.contains("task alive"),
        "the class says to wait without naming a command: {text}"
    );
}

/// Only a call about to run can be held, so only one is asked about the
/// install: a call reported after it ran (`PostToolUse`) carries no
/// `install-pending` fact, which is what `--show-input` stores for it.
///
/// Fails by: `install_pending_for`'s event guard joined with `&&`, so a
/// post-tool call whose row reads pinned facts resolves the setup task's
/// state and every program on `PATH` for nothing (CLOUD-2789).
#[test]
fn a_call_reported_after_it_ran_is_never_asked_about_the_install() {
    let dir = bench("install-gate-post-tool");
    setup(&dir, &std::process::id().to_string(), "repair");
    let command = format!("{ABSENT} --version");
    // ANTI-VACUITY: the same call, about to run, carries the running task.
    let before = input_at(&dir, "PreToolUse", &command);
    assert!(
        before.contains("## /facts/install-pending/state\nrunning"),
        "{before}"
    );
    let after = input_at(&dir, "PostToolUse", &command);
    assert!(
        !after.contains("## /facts/install-pending/"),
        "a post-tool call resolves no install state: {after}"
    );
}

/// Fails by: a program that resolves outside every install root held as
/// though the install owned it.
#[test]
fn a_resolved_program_runs_while_the_setup_task_runs() {
    let dir = bench("install-gate-resolved");
    setup(&dir, &std::process::id().to_string(), "handlers");
    let said = call(&dir, "sh -c true");
    assert!(
        !held(&said),
        "`sh` resolves on PATH, outside the install root: {said}"
    );
}

/// Fails by: a shell builtin held because no file on `PATH` carries its name,
/// so `cd <dir> && <anything>` is refused for as long as the task is unsettled
/// — measured, on a session whose setup task had failed. Mutation: drop the
/// builtin filter in `install_pending_for`, and `cd` becomes pending.
#[test]
fn a_shell_builtin_is_never_pending() {
    let dir = bench("install-gate-builtin");
    setup(&dir, NO_SUCH_PID, "failed");
    let said = call(&dir, "cd /tmp && sh -c true");
    assert!(!held(&said), "`cd` is the shell's own: {said}");
    let said = call(&dir, "T=/bin/sh; $T -c true");
    assert!(
        !held(&said),
        "an expanded word is the shell's to resolve: {said}"
    );
    let said = call(&dir, &format!("cd /tmp && {ABSENT} --version"));
    assert!(
        held(&said) && said.contains(ABSENT),
        "held on the absent program alone: {said}"
    );
}

/// Fails by: `git status` held, the one read a session takes to learn where it
/// is.
#[test]
fn git_status_runs_throughout() {
    let dir = bench("install-gate-git-status");
    setup(&dir, &std::process::id().to_string(), "handlers");
    let said = call(&dir, "git status");
    assert!(!held(&said), "{said}");
}

/// Fails by: a finished install still holding, so the session waits on a task
/// that already answered.
#[test]
fn an_ok_task_admits_the_program() {
    let dir = bench("install-gate-ok");
    setup(&dir, NO_SUCH_PID, "ok");
    let said = call(&dir, &format!("{ABSENT} --version"));
    assert!(!held(&said), "{said}");
}

/// Fails by: a finished setup read from the registry alone, so `land`'s reap
/// of its dead record reads as never dispatched and holds every call again
/// after `ok` (review of 076a19082); or the manager held after `ok`.
#[test]
fn a_finished_setup_survives_the_reap() {
    let dir = bench("install-gate-reaped");
    setup(&dir, NO_SUCH_PID, "ok");
    // WHAT THE REAP LEAVES: no registry record at all.
    let git_dir = batten::git::git_dir(&batten_ambient::host::current().unwrap_or_default(), &dir)
        .expect("the bench has a git dir");
    std::fs::remove_dir_all(git_dir.join("batten-tasks")).expect("reaped");
    let env = shimmed(&dir);
    let env: Vec<(&str, &std::ffi::OsStr)> = env
        .iter()
        .map(|(key, value)| (*key, value.as_os_str()))
        .collect();
    let said = call_with(&dir, "cargo build", &env);
    assert!(
        !held(&said),
        "an `ok` install admits after the reap: {said}"
    );
    let said = call_with(&dir, "mise run x", &env);
    assert!(!held(&said), "and the manager with it: {said}");
}

/// Record how the install phase ended for the session `setup` left (#1276).
fn installed(dir: &Path, outcome: &str) {
    let git_dir = batten::git::git_dir(&batten_ambient::host::current().unwrap_or_default(), dir)
        .expect("the bench has a git dir");
    let setup = batten::session_setup::dir_of(&common::case_env(), &git_dir);
    std::fs::write(setup.join("installed"), format!("\t{outcome}")).expect("the install outcome");
}

/// Fails by: a failure AFTER a clean install — the container preflight's
/// `doctor egress`, measured on #1276 — holding `mise` and `cargo` for the
/// whole session with every tool installed, or its finding said on every call
/// or never; or a failed install admitted.
#[test]
fn a_handler_failure_after_a_clean_install_holds_nothing() {
    let dir = bench("install-gate-handler-failed");
    setup(&dir, NO_SUCH_PID, "failed");
    installed(&dir, "ok");
    let git_dir = batten::git::git_dir(&batten_ambient::host::current().unwrap_or_default(), &dir)
        .expect("the bench has a git dir");
    std::fs::write(
        batten::session_setup::dir_of(&common::case_env(), &git_dir).join("outcome"),
        "{\"report\":{\"id\":\"session-container-preflight\",\"text\":\"egress failed\"}}\n",
    )
    .expect("the outcome");
    let env = shimmed(&dir);
    let env: Vec<(&str, &std::ffi::OsStr)> = env
        .iter()
        .map(|(key, value)| (*key, value.as_os_str()))
        .collect();
    let said = call_with(&dir, "cargo build", &env);
    assert!(!held(&said), "cargo is installed: {said}");
    assert!(
        said.contains("session-container-preflight"),
        "the handler's failure is said: {said}"
    );
    let said = call_with(&dir, "mise run x", &env);
    assert!(!held(&said), "and the manager with it: {said}");
    assert!(
        !said.contains("session-container-preflight"),
        "once: {said}"
    );
    installed(&dir, "failed");
    let said = call(&dir, &format!("{ABSENT} --version"));
    assert!(held(&said), "a failed install still holds: {said}");
}

/// Fails by: a failed or dead install admitted, so its absent program runs and
/// fails as if the work were wrong; or refused without saying which.
#[test]
fn a_failed_or_dead_task_is_refused_naming_it() {
    let dir = bench("install-gate-failed");
    setup(&dir, NO_SUCH_PID, "failed");
    let said = call(&dir, &format!("{ABSENT} --version"));
    assert!(
        held(&said) && said.contains("session-setup failed"),
        "a failed install is named: {said}"
    );
    setup(&dir, NO_SUCH_PID, "repair");
    let said = call(&dir, &format!("{ABSENT} --version"));
    assert!(
        held(&said) && said.contains("session-setup crashed"),
        "a task gone without a last word is a crash: {said}"
    );
}

/// A `PreToolUse` Bash call for session `session`, standing in `cwd`.
fn session_call(cwd: &Path, session: &str, command: &str) -> String {
    let payload = batten_facts::json::json!({
        "hook_event_name": "PreToolUse",
        "session_id": session,
        "cwd": cwd,
        "tool_name": "Bash",
        "tool_input": {"command": command, "run_in_background": true},
    })
    .to_string();
    let answer = common::stdin_run(
        &mut common::batten(),
        cwd,
        &["adjudicate", "--harness", "claude-code"],
        &payload,
    );
    format!("{}{}", common::stdout(&answer), common::stderr(&answer))
}

/// SETUP RUNS FROM A DIRECTORY THAT IS NOT A REPOSITORY (CLOUD-2953): a harness
/// restart moved a held session to the checkout's parent, where the one
/// command the hold admits failed `not a git repository`.
///
/// Fails by: `startup --repair` resolving only the working directory, so it
/// exits non-zero there and records no finished setup.
#[test]
fn setup_from_outside_the_checkout_sets_up_the_prepared_one() {
    let dir = bench("install-gate-setup-outside");
    let session = "cloud-2953-setup-outside";
    start_as(&dir, session);
    let outside = common::scratch_outside_tree("install-gate", "setup-outside");
    let ran = crate::common::in_process()
        .env("CLAUDE_CODE_SESSION_ID", session)
        .current_dir(&outside)
        .args(["startup", "--session"])
        .output()
        .expect("setup runs");
    assert!(
        ran.status.success(),
        "setup succeeds from outside the checkout: {}",
        common::stderr(&ran)
    );
    let git_dir = batten::git::git_dir(&batten_ambient::host::current().unwrap_or_default(), &dir)
        .expect("the bench has a git dir");
    let done = batten::fsio::stream::source_text(
        batten::session_setup::dir_of(&common::case_env(), &git_dir).join("done"),
    )
    .unwrap_or_default();
    assert!(
        done.contains("\tok\t"),
        "the checkout's setup finished ok: {done:?}"
    );
}

/// A PENDING HOLD FROM OUTSIDE THE CHECKOUT IS CLEARED BY WHAT IT ADMITS
/// (CLOUD-2953). The session's home is the checkout, so the hold still judges
/// a call made from its parent, and the move back into it is admitted with the
/// dispatch behind it.
///
/// Fails by: the hold admitting only the bare dispatch, so `cd <checkout> &&`
/// in front of it is held; or admitting a `cd` elsewhere, or a second command.
#[test]
fn a_hold_from_outside_the_checkout_admits_the_move_back_with_the_dispatch() {
    let dir = bench("install-gate-hold-outside");
    let session = "cloud-2953-outside";
    let payload = batten_facts::json::json!({
        "hook_event_name": "SessionStart",
        "source": "startup",
        "session_id": session,
        "cwd": dir,
    })
    .to_string();
    let _ = common::stdin_run(
        &mut common::batten(),
        &dir,
        &["adjudicate", "--harness", "claude-code"],
        &payload,
    );
    let outside = common::scratch_outside_tree("install-gate", "hold-outside");
    let root = batten::git::canonical(&dir);
    let said = session_call(&outside, session, "touch made");
    assert!(
        held(&said) && said.contains("session-setup undispatched"),
        "the hold judges a call from outside the checkout: {said}"
    );
    let back = format!("cd {} && batten startup --repair", root.display());
    let said = session_call(&outside, session, &back);
    assert!(
        !held(&said),
        "the move back with the dispatch is admitted: {said}"
    );
    for refused in [
        format!("cd {} && batten startup --repair", outside.display()),
        format!(
            "cd {} && batten startup --repair && touch made",
            root.display()
        ),
        format!("cd {} && touch made", root.display()),
    ] {
        let said = session_call(&outside, session, &refused);
        assert!(held(&said), "`{refused}` is still held: {said}");
    }
}

/// A HOLD AT THE CHECKOUT'S PARENT IS CLEARED BY THE COMMAND IT ADMITS
/// (CLOUD-2953, "A session that cannot leave the hold"). The harness put a
/// held session at the parent of its checkout; the one admitted command then
/// failed there, and the session could never leave the hold.
///
/// Fails by: the admitted dispatch failing from the parent, so the next call
/// is still held `session-setup undispatched`.
#[test]
fn a_hold_at_the_checkouts_parent_is_cleared_by_the_admitted_dispatch() {
    let parent = common::scratch_outside_tree("install-gate", "hold-parent");
    let dir = parent.join("checkout");
    common::copy_tree(&bench("install-gate-hold-parent"), &dir);
    let session = "cloud-2953-parent";
    let payload = batten_facts::json::json!({
        "hook_event_name": "SessionStart",
        "source": "startup",
        "session_id": session,
        "cwd": dir,
    })
    .to_string();
    let _ = common::stdin_run(
        &mut common::batten(),
        &dir,
        &["adjudicate", "--harness", "claude-code"],
        &payload,
    );
    let said = session_call(&parent, session, "batten startup --repair");
    assert!(!held(&said), "the hold admits its dispatch: {said}");
    let ran = crate::common::in_process()
        .env("CLAUDE_CODE_SESSION_ID", session)
        .current_dir(&parent)
        .args(["startup", "--session"])
        .output()
        .expect("setup runs");
    assert!(
        ran.status.success(),
        "the admitted dispatch succeeds from the parent: {}",
        common::stderr(&ran)
    );
    let said = session_call(&parent, session, "touch made");
    assert!(
        !said.contains("session-setup undispatched"),
        "the hold is cleared once its dispatch ran: {said}"
    );
}

/// A `SessionStart` at `dir` carrying `session`, so the session's home is
/// recorded under its id.
fn start_as(dir: &Path, session: &str) {
    let payload = batten_facts::json::json!({
        "hook_event_name": "SessionStart",
        "source": "startup",
        "session_id": session,
        "cwd": dir,
    })
    .to_string();
    let _ = common::stdin_run(
        &mut common::batten(),
        dir,
        &["adjudicate", "--harness", "claude-code"],
        &payload,
    );
}
