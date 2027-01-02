//! The session's setup: ONE install task the agent dispatches, never the hook
//! (CLOUD-2840).
//!
//! **The hook budget is 10 ms with a 100 ms ceiling, and setup is minutes.** So
//! `SessionStart` does in-process work only: it spools the host's payload where
//! the task can read it and says, on the advisory channel every hook's advice
//! uses, exactly what to dispatch ([`instruction`]). It SPAWNS NOTHING. The
//! owner's ruling (2026-11-25): "implement install as a 10/100ms hook just like
//! every other hook with instructions to agent on how to install as background
//! task and gating until agent dispatches the damn install task".
//!
//! **The task is [`DISPATCH`], run by the agent with its harness's own
//! background facility.** It takes the singleton, registers itself (pid plus
//! process start tick), then runs the environment manager's install (a
//! `[[startup]]` row naming a `preset`), the declared handlers (each under its
//! own `timeout_ms`), the pin record, the other `[[startup]]` repairs, and the
//! health report re-decided after them. What any of them would have said is
//! RECORDED here as JSON lines, and the next `PreToolUse` or `UserPromptSubmit`
//! surfaces it once ([`surface`]), through the same constructors the inline
//! path used, so a finding reads the same whichever call carries it.
//!
//! **The task's last phase is its verdict** ([`crate::task::OK`] or
//! [`crate::task::FAILED`]): the install gate reads the registry, never this
//! record, so it can answer without parsing findings. Before any record exists
//! the gate holds every call but a read and the dispatch itself.

use std::path::{Path, PathBuf};

use crate::task;

/// Whether `event`'s declared rows run in the setup task rather than inline:
/// `SessionStart`'s, and no other event's. The hook asks this ONE predicate,
/// and `session_start::a_blocking_handler_holds_nothing_and_is_said_once` is
/// the case that reddens when it answers `false` (CLOUD-2840).
#[must_use]
pub fn detaches(event: crate::config_model::Event) -> bool {
    event == crate::config_model::Event::SessionStart
}

/// The registry name the task registers under and holds its singleton by.
pub const TASK: &str = "session-setup";

/// Where the task's inputs and outputs live, under the repository's state
/// directory ([`dir_of`]).
const DIR: &str = "batten-session-setup";

/// The host's `SessionStart` payload, as the handlers read it on stdin.
const PAYLOAD: &str = "payload";

/// What the task found, one JSON object per finding.
const OUTCOME: &str = "outcome";

/// The outcome once a call has carried it: renamed, so it is said once.
const SURFACED: &str = "outcome.surfaced";

/// This session's parent, as the `parent` phase read it (CLOUD-2888).
const PARENT: &str = "parent";

/// The phase the task reads this session's parent in, ahead of `install`.
const PARENT_PHASE: &str = "parent";

/// The session `SessionStart` last prepared setup for: the one that owes a
/// dispatch until a task records it is done.
const SESSION: &str = "session";

/// `<session>\t<pid>`: the session a task began for, and its pid.
const BEGAN: &str = "began";

/// `<session>\t<ok|failed>\t<pid>`: the session a task finished for.
///
/// OUTSIDE THE REGISTRY ON PURPOSE (CLOUD-2840): `land`'s reap unregisters
/// every record whose pid is gone, the finished setup's included, and a gate
/// that read only the registry then read a finished install as never
/// dispatched and held the session again. The registry answers only "is it
/// running"; these files answer "did it finish, for this session".
const DONE: &str = "done";

/// `<session>\t<ok|failed>`: how the INSTALL phase ended for a session, apart
/// from the task's overall outcome.
///
/// THE GATE HOLDS ON THIS, NEVER ON `DONE` (CLOUD-2840, #1276): the install
/// gate's phase (b) holds a program that may still be installing, and once the
/// preset's install has ended `ok` nothing is. A handler, repair or health row
/// failing AFTER it (the container preflight's `doctor egress`, measured) is a
/// finding said once, and read through `DONE` it held `mise`, `cargo` and every
/// installed tool for the rest of the session.
const INSTALLED: &str = "installed";

/// The one install task, as the agent dispatches it (CLOUD-2840).
///
/// A SPELLING EVERY RELEASE PARSES. The agent's shell runs the `batten` on
/// `PATH`, which on a fresh container is the last release, and a release parses
/// its arguments before it follows the checkout's pin. The dispatch was
/// `batten startup --session`, a flag only the pinned engine knew: the release
/// refused it at the parse and the install gate, which admits only the
/// dispatch, held the session for good (measured 2026-12-02). `startup
/// --repair` is in every release, so the release parses it, follows the pin,
/// and the pinned engine is what receives it. [`owes_task`] is how that engine
/// tells the session's task from a plain repair.
pub const DISPATCH: &str = "batten startup --repair";

/// The spelling the dispatch had before: still read as the dispatch, so a
/// session already told it is not held. Nothing renders it.
const DISPATCH_WAS: &str = "batten startup --session";

/// What the agent is told to do at `SessionStart`: THE ONE SPELLING of the
/// instruction for each kind of host, so it never drifts from what the install
/// gate admits (CLOUD-2840).
///
/// `backgrounds` is the host's answer to `HarnessExt::backgrounds`, asked by
/// the caller so this module stays harness-blind. A host with a background
/// facility is told to use it and never to run the dispatch inline, which the
/// gate holds there. A host without one is told to run it inline: that is the
/// dispatch it can make, and the gate admits it there. Neither is told to
/// detach it with `&`, `nohup` or a redirect, whose end the host cannot see.
#[must_use]
pub fn instruction(backgrounds: bool) -> String {
    let how = if backgrounds {
        "as a background task with your harness's own facility (Claude Code: the \
         Bash tool with run_in_background and an explicit timeout of 3600000 ms), \
         never inline"
    } else {
        "inline: this harness has no background facility, so the call holds the \
         turn until setup ends"
    };
    format!(
        "session setup not dispatched: run `{DISPATCH}` once, {how}, never with `&`, \
         `nohup` or a redirect; until it is dispatched every call but a read is held, \
         and until it records `ok` a program it installs is held"
    )
}

fn dir(host_env: &batten_ambient::host::HostEnv, git_dir: &Path) -> PathBuf {
    dir_of(host_env, git_dir)
}

/// The setup record for the repository whose git dir is `git_dir`: under the
/// STATE ROOT, in that repository's state directory, never beside the
/// repository itself (CLOUD-2789).
///
/// THE RECORD IS THE SESSION'S, AND A SESSION'S STATE IS THE STATE ROOT'S. It
/// lived under the git dir, so every process judging a checkout read one
/// record whatever state root it ran under: a test case adjudicating the
/// committed policy at the checkout read the HOST's session, held on
/// `session-setup undispatched` wherever the host had only prepared setup and
/// admitted wherever it had dispatched it. Land lap 10 failed 25 cases so. The
/// state root is what a harness contains per process, so under it a case reads
/// its own record and the host its own, for the same repository.
///
/// Keyed on the WORKING TREE where `git_dir` is its `.git`, so the record sits
/// beside the repository's other state; a linked worktree's git dir keys its
/// own. Where no state root resolves, the git dir is the one place left.
#[must_use]
pub fn dir_of(host_env: &batten_ambient::host::HostEnv, git_dir: &Path) -> PathBuf {
    let anchor = match git_dir.parent() {
        Some(tree) if git_dir.file_name() == Some(std::ffi::OsStr::new(".git")) => tree,
        _ => git_dir,
    };
    crate::state::repo_state_dir_in(host_env, &crate::git::state_checkout(host_env, anchor))
        .map_or_else(|_| git_dir.join(DIR), |state| state.join(DIR))
}

/// The git dir the setup task lives under for the authority at `root`, or
/// `None` where `root` holds no repository of its own.
///
/// ONE STAT ON THE HOT PATH (CLOUD-2840's perf-gate). Every mediated call asks
/// this, and `git::git_dir` opens the repository: from a directory that is not a
/// repository root it walks up and opens the enclosing one, on every call of the
/// `hook` and `passthrough` arms. Setup is prepared only where the
/// authority is a repository root, so a `.git` directory answers here, a `.git`
/// file (a linked worktree) is the one case that opens, and no `.git` at all is
/// no setup to read.
#[must_use]
pub fn git_dir_of(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    root: &Path,
) -> Option<PathBuf> {
    let dot = root.join(".git");
    if files.is_dir(&dot) {
        return Some(dot);
    }
    if files.is_file(&dot) {
        return crate::git::store_git_dir(env, root).ok();
    }
    None
}

/// Whether `SessionStart` ever prepared setup for `git_dir`: one stat, so a
/// reader with nothing to read opens no registry. Prepared is not dispatched:
/// [`state`] answers that.
#[must_use]
pub fn started(
    host_env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
) -> bool {
    files.exists(&dir(host_env, git_dir))
}

/// Whether [`DISPATCH`], run now for the repository at `git_dir`, is this
/// session's setup task and not a plain repair: setup was prepared here and
/// this session's task has not finished `ok`.
///
/// WHILE ONE RUNS IT IS STILL THE TASK, and [`run`] over a live task returns at
/// once: a second dispatch stacks nothing, and a handler's own child
/// `startup --repair` does not repair what the task repairs at its end. Outside
/// a session nothing was prepared, so the environment's own
/// `startup --repair` is the plain repair it always was, and so is every one
/// after the task says `ok`.
#[must_use]
pub fn owes_task(
    host_env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
) -> bool {
    started(host_env, files, git_dir)
        && !matches!(
            state(host_env, files, git_dir),
            State::Ok(_) | State::Running(_)
        )
}

/// The spooled payload the task's handlers read.
#[must_use]
pub fn payload_path(host_env: &batten_ambient::host::HostEnv, git_dir: &Path) -> PathBuf {
    dir(host_env, git_dir).join(PAYLOAD)
}

/// Whether `command` is the dispatch itself: [`DISPATCH`], its program reached
/// by any path, and nothing else on the line. The install gate admits it in
/// every phase, so the one call that ends the hold is never held.
///
/// THE PROGRAM WORD IS A PATH AND NOTHING ELSE (CLOUD-2840 review of r3): its
/// last `/`-separated part was the whole test, so a shell prefix glued to it,
/// `{touch,PWN};/usr/bin/batten startup --session`, read as the dispatch and
/// ran `touch PWN` past the gate. A word made only of path characters cannot
/// carry a separator, an expansion or a quote, so what the shell runs is the
/// one program this names.
#[must_use]
pub fn is_dispatch(command: &str) -> bool {
    spells(command, DISPATCH) || spells(command, DISPATCH_WAS)
}

/// Whether `command` is `dispatch`: its program reached by any path, then its
/// arguments, and nothing else on the line.
fn spells(command: &str, dispatch: &str) -> bool {
    let mut words = command.split_whitespace();
    let mut wanted = dispatch.split_whitespace();
    words
        .next()
        .zip(wanted.next())
        .is_some_and(|(program, name)| {
            program
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | '+'))
                && program.rsplit('/').next() == Some(name)
        })
        && words.eq(wanted)
}

/// Whether `command` is the dispatch, bare or behind one change of directory
/// into `root`, the checkout setup is held for: `cd <root> && <dispatch>`.
///
/// A HOLD WHOSE ONLY ADMITTED COMMAND CANNOT SUCCEED IS A DEFECT (CLOUD-2953):
/// a session the harness moved to the checkout's parent was refused the `cd`
/// that would have put it back, and the bare dispatch alone was all it had.
/// The directory word is a plain absolute path naming `root` itself, so the
/// prefix can carry nothing but that move.
#[must_use]
pub fn is_dispatch_at(command: &str, root: &Path) -> bool {
    if is_dispatch(command) {
        return true;
    }
    let Some((head, tail)) = command.split_once("&&") else {
        return false;
    };
    let mut words = head.split_whitespace();
    let (Some("cd"), Some(dir), None) = (words.next(), words.next(), words.next()) else {
        return false;
    };
    dir.starts_with('/')
        && dir
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | '+'))
        && crate::git::canonical(Path::new(dir)) == crate::git::canonical(root)
        && is_dispatch(tail)
}

/// Spool the host's `SessionStart` payload for the task and name the session
/// it is for, in process, and answer whether a dispatch is owed: this session
/// has no running, finished or failed task.
///
/// SPAWNS NOTHING (CLOUD-2840): file writes and one registry read, inside the
/// hook budget. KEYED PER SESSION: a new session in the same clone owes its own
/// dispatch (its handlers, repairs, pin record and health report), while a
/// resume or a compaction of a session whose task finished owes nothing. A
/// crashed task owes a re-dispatch. Silent on failure, as every side effect at
/// this boundary is.
#[must_use]
pub fn prepare(
    host_env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
    raw: &str,
    session: &str,
) -> bool {
    let here = dir(host_env, git_dir);
    if files.create_dir_all(&here).is_err() {
        return false;
    }
    let _ = files.replace(&here.join(PAYLOAD), raw.as_bytes());
    let _ = files.replace(&here.join(SESSION), session.as_bytes());
    matches!(
        state(host_env, files, git_dir),
        State::Undispatched | State::Crashed(_)
    )
}

/// Where this session's setup stands, as the install gate reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// Prepared, and no task ran for this session.
    Undispatched,
    /// A task is running, under this pid.
    Running(String),
    /// This session's task finished `ok`.
    Ok(String),
    /// This session's task finished `failed`.
    Failed(String),
    /// This session's task began and is gone without finishing.
    Crashed(String),
}

impl State {
    /// The token a policy module reads.
    #[must_use]
    pub const fn token(&self) -> &'static str {
        match self {
            State::Undispatched => "undispatched",
            State::Running(_) => "running",
            State::Ok(_) => "ok",
            State::Failed(_) => "failed",
            State::Crashed(_) => "crashed",
        }
    }

    /// The task's pid, or `None` before any task ran.
    #[must_use]
    pub fn pid(&self) -> Option<&str> {
        match self {
            State::Undispatched => None,
            State::Running(pid) | State::Ok(pid) | State::Failed(pid) | State::Crashed(pid) => {
                Some(pid)
            }
        }
    }
}

/// One tab-separated record file under the setup directory, split.
fn fields(
    host_env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
    name: &str,
) -> Option<Vec<String>> {
    let body = files.source_text(&dir(host_env, git_dir).join(name)).ok()?;
    Some(
        body.trim_end_matches('\n')
            .split('\t')
            .map(str::to_owned)
            .collect(),
    )
}

/// This session's setup state: a running task first (whichever session
/// dispatched it), then this session's finished or begun task, else none.
#[must_use]
pub fn state(
    host_env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
) -> State {
    let session = files
        .source_text(&dir(host_env, git_dir).join(SESSION))
        .unwrap_or_default();
    let (running, _) = task::partition(files, git_dir);
    if let Some(live) = running
        .into_iter()
        .find(|entry| entry.task == TASK && task::state(entry) == task::State::Running)
    {
        return State::Running(live.pid);
    }
    if let Some([ran_for, phase, pid]) = fields(host_env, files, git_dir, DONE).as_deref()
        && *ran_for == session
    {
        return if phase == task::OK {
            State::Ok(pid.clone())
        } else {
            State::Failed(pid.clone())
        };
    }
    if let Some([ran_for, pid]) = fields(host_env, files, git_dir, BEGAN).as_deref()
        && *ran_for == session
    {
        return State::Crashed(pid.clone());
    }
    State::Undispatched
}

/// Whether this session's setup task finished its INSTALL phase `ok`, whatever
/// came after it: the one reading the install gate's hold keys on.
#[must_use]
pub fn installed(
    host_env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
) -> bool {
    let session = files
        .source_text(&dir(host_env, git_dir).join(SESSION))
        .unwrap_or_default();
    matches!(
        fields(host_env, files, git_dir, INSTALLED).as_deref(),
        Some([ran_for, outcome]) if *ran_for == session && outcome == task::OK
    )
}

/// The steps of a setup run that reach the rest of the crate: the hook
/// handlers, the `[[startup]]` repairs and checks, `doctor`, the session
/// server. THE CALLER RUNS THEM, NOT THIS MODULE (the `module_closure`
/// ratchet): `lib` already reaches all of them, and a reach from here made
/// this module the deepest in the crate (97 modules). This module keeps the
/// order, the records and the task's phases.
pub trait Steps {
    /// `get_session` through the declared `[mcp] session_server`: its
    /// payload, or `None` on every failure (CLOUD-2888).
    fn read_parent(&mut self) -> Option<batten_facts::json::Value>;
    /// Run the install rows; whether every one passed.
    fn install(&mut self, rows: &[crate::config_model::Startup]) -> bool;
    /// Dispatch the `SessionStart` handlers over the spooled `payload`: what
    /// they said, and whether none FAILED (advice is not failure).
    fn handlers(&mut self, payload: &Path) -> (Vec<Finding>, bool);
    /// Fire the session-start actions for `session`.
    fn fire_actions(&mut self, session: &str);
    /// The repair phase: the pinned tools, the built-in registration, then
    /// the non-install rows.
    fn repair(&mut self, rows: &[crate::config_model::Startup]);
    /// The health report after the repairs, pushed onto `findings`; whether
    /// every `[[startup]]` row passed.
    fn health(
        &mut self,
        rows: &[crate::config_model::Startup],
        findings: &mut Vec<Finding>,
    ) -> bool;
}

/// Read this session's parent ([`Steps::read_parent`]) and record it
/// (CLOUD-2888). Silent on every failure: no record is the `unverified`
/// verdict, the safe direction. [`record_parent`] is the part a case drives.
fn read_parent(
    host_env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
    steps: &mut dyn Steps,
) {
    let Some(session) = spooled_session(host_env, files, git_dir) else {
        return;
    };
    if let Some(payload) = steps.read_parent() {
        let _ = record_parent(host_env, files, git_dir, &session, &payload);
    }
}

/// The `session_id` of the `SessionStart` payload the hook spooled.
fn spooled_session(
    host_env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
) -> Option<String> {
    let raw = files.open(&payload_path(host_env, git_dir)).ok()?;
    let payload: batten_facts::json::Value =
        batten_facts::json::from_reader(std::io::BufReader::new(raw)).ok()?;
    payload
        .get("session_id")
        .and_then(batten_facts::json::Value::as_str)
        .map(str::to_owned)
}

/// Record the parent a `get_session` `payload` names, for `session` only
/// (CLOUD-2888): `{"session", "ccr": {"parent_session_id"}}`, or `"ccr": {}`
/// for a session with no parent. A payload that is no session record writes
/// nothing, and that is the return: whether a record was written.
#[must_use]
pub fn record_parent(
    host_env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
    session: &str,
    payload: &batten_facts::json::Value,
) -> bool {
    let ccr = match batten_facts::dispatch::parent_of(payload) {
        batten_facts::dispatch::Parent::Unread => return false,
        batten_facts::dispatch::Parent::Orphan => batten_facts::json::json!({}),
        batten_facts::dispatch::Parent::Is(id) => {
            batten_facts::json::json!({ "parent_session_id": id })
        }
    };
    let record = batten_facts::json::json!({ "session": session, "ccr": ccr });
    let here = dir(host_env, git_dir);
    files.create_dir_all(&here).is_ok()
        && files
            .replace(&here.join(PARENT), record.to_string().as_bytes())
            .is_ok()
}

/// The parent record, only when `session` wrote it (CLOUD-2888): a record
/// another session left in the same checkout never answers, so a stale record
/// can never yield a `parent` verdict.
#[must_use]
pub fn parent_record(
    host_env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
    session: &str,
) -> Option<batten_facts::json::Value> {
    let raw = files.open(&dir(host_env, git_dir).join(PARENT)).ok()?;
    let record: batten_facts::json::Value =
        batten_facts::json::from_reader(std::io::BufReader::new(raw)).ok()?;
    (record
        .get("session")
        .and_then(batten_facts::json::Value::as_str)
        == Some(session))
    .then_some(record)
}

/// What one finding is, recorded as the inputs its refusal is built from.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Finding {
    /// A handler spoke: `hook report now` over its row and its words.
    Report { id: String, text: String },
    /// A handler broke the contract: `hook answer broken` over its token.
    Broken { id: String, token: String },
    /// A doctor check or `[[startup]]` row failed: `workspace state broken`.
    Workspace {
        name: String,
        reason: String,
        subjects: Vec<String>,
    },
}

/// Run the session's setup: what `SessionStart` used to run inline.
///
/// `steps` runs each phase's work ([`Steps`]). THE CALLER RUNS THEM, NOT THIS
/// MODULE (CLOUD-2789): the caller already reaches `action`, the handlers and
/// `doctor`, and a reach from here was an edge that put `crates/batten/src`'s
/// propagation over its `modules.lock` record.
///
/// Returns whether every step passed — the phase the task leaves behind.
#[must_use]
pub fn run(
    host_env: &batten_ambient::host::HostEnv,
    clock: &batten_ambient::clock::Clock,
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
    rows: &[crate::config_model::Startup],
    steps: &mut dyn Steps,
) -> bool {
    let pid = std::process::id().to_string();
    // THE SINGLETON BEFORE THE RECORD: a second dispatch while one runs leaves
    // no record of its own, so the gate reads the one task that is installing.
    if !matches!(
        task::singleton_acquire(files, clock, git_dir, TASK, &pid, std::time::Duration::ZERO),
        task::Claim::Taken | task::Claim::Reclaimed(_)
    ) {
        return true;
    }
    let here = dir(host_env, git_dir);
    let _ = files.create_dir_all(&here);
    // A NEW RUN'S OUTCOME REPLACES THE LAST ONE'S, surfaced or not.
    let _ = files.remove_file(&here.join(OUTCOME));
    let _ = files.remove_file(&here.join(SURFACED));
    task::register(files, git_dir, TASK, &pid, "start", clock.unix_seconds());
    // THE SESSION THIS TASK RUNS FOR: the one `SessionStart` last prepared.
    let session = files.source_text(&here.join(SESSION)).unwrap_or_default();
    let _ = files.remove_file(&here.join(DONE));
    let _ = files.remove_file(&here.join(INSTALLED));
    let _ = files.replace(&here.join(BEGAN), format!("{session}\t{pid}").as_bytes());
    let mut findings = Vec::new();

    // THIS SESSION'S PARENT FIRST (CLOUD-2888): one `get_session` read, off
    // the hook path whose budget a network round trip would break, so each
    // cross-session message the child later reads is judged by a file read.
    // A failed read records nothing, and every verdict is then `unverified`.
    task::push(
        files,
        git_dir,
        &pid,
        task::Signal::Phase,
        PARENT_PHASE,
        clock.unix_seconds(),
    );
    read_parent(host_env, files, git_dir, steps);

    // THE ENVIRONMENT MANAGER'S INSTALL FIRST (CLOUD-2840). A `[[startup]]` row
    // naming a `preset` runs that preset's declared install, and every later
    // step — a handler running a pinned tool, a repair needing one — runs on
    // what it installed, so it goes before them, whatever line declares it.
    let (installs, rest): (Vec<_>, Vec<_>) =
        rows.iter().cloned().partition(|row| row.preset.is_some());
    task::push(
        files,
        git_dir,
        &pid,
        task::Signal::Phase,
        "install",
        clock.unix_seconds(),
    );
    install(host_env, files, git_dir, &installs, &session, steps);

    task::push(
        files,
        git_dir,
        &pid,
        task::Signal::Phase,
        "handlers",
        clock.unix_seconds(),
    );
    let (said, handlers_passed) = steps.handlers(&payload_path(host_env, git_dir));
    findings.extend(said);
    // THE SESSION-START ACTIONS, which the hook used to fire inline: fire and
    // forget, as they always were, but from this task (CLOUD-2840).
    steps.fire_actions(&session);

    task::push(
        files,
        git_dir,
        &pid,
        task::Signal::Phase,
        "repair",
        clock.unix_seconds(),
    );
    steps.repair(&rest);

    task::push(
        files,
        git_dir,
        &pid,
        task::Signal::Phase,
        "health",
        clock.unix_seconds(),
    );
    let rows_passed = steps.health(rows, &mut findings);

    let body: String = findings
        .iter()
        .filter_map(|finding| batten_facts::json::to_string(finding).ok())
        .map(|line| line + "\n")
        .collect();
    let _ = files.replace(&here.join(OUTCOME), body.as_bytes());
    let passed = handlers_passed && rows_passed;
    let last = if passed { task::OK } else { task::FAILED };
    let _ = files.replace(
        &here.join(DONE),
        format!("{session}\t{last}\t{pid}").as_bytes(),
    );
    task::push(
        files,
        git_dir,
        &pid,
        task::Signal::Phase,
        last,
        clock.unix_seconds(),
    );
    task::singleton_release(files, git_dir, TASK);
    passed
}

/// Run the install rows and record how the install phase ended for `session`
/// ([`INSTALLED`]): the one outcome the install gate's hold keys on.
fn install(
    host_env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
    installs: &[crate::config_model::Startup],
    session: &str,
    steps: &mut dyn Steps,
) {
    let outcome = if steps.install(installs) {
        task::OK
    } else {
        task::FAILED
    };
    let _ = files.replace(
        &dir(host_env, git_dir).join(INSTALLED),
        format!("{session}\t{outcome}").as_bytes(),
    );
}

/// The task's findings, ONCE, for the call that carries them; the caller
/// builds each one's refusal.
///
/// Empty while the task runs (its findings are not yet a state), once they have
/// been surfaced, and where nothing was recorded. A task that died without
/// recording is itself a finding, said once too.
#[must_use]
pub fn surface(
    host_env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
) -> Vec<Finding> {
    let here = dir(host_env, git_dir);
    let outcome = here.join(OUTCOME);
    let surfaced = here.join(SURFACED);
    // THE STEADY STATE, AND IT IS EVERY CALL OF A SESSION BUT ONE: already said,
    // or never started. Two stats, before the registry is read at all.
    if !files.exists(&outcome) && (files.exists(&surfaced) || !files.exists(&here)) {
        return Vec::new();
    }
    // THIS SESSION'S STATE, the gate's own reading: a record `land`'s reap
    // removed cannot hide an outcome nobody has said yet.
    let crashed = match state(host_env, files, git_dir) {
        State::Ok(_) | State::Failed(_) => false,
        State::Crashed(_) => true,
        // Running, or never dispatched: nothing is a state yet.
        State::Undispatched | State::Running(_) => return Vec::new(),
    };
    if crashed && !files.exists(&outcome) {
        // A CRASH IS A STATE (task.rs's header): a task gone with no outcome and
        // no terminal phase is said once, keyed by the surfaced marker.
        if !files.exists(&surfaced) && files.replace(&surfaced, b"").is_ok() {
            return vec![Finding::Workspace {
                name: TASK.to_owned(),
                reason: "crashed".to_owned(),
                subjects: Vec::new(),
            }];
        }
        return Vec::new();
    }
    // THE RENAME IS THE ONCE: two calls racing here, one wins it.
    if files.rename(&outcome, &surfaced).is_err() {
        return Vec::new();
    }
    files
        .open(&surfaced)
        .map(crate::fsio::stream::lines_of)
        .into_iter()
        .flatten()
        .map_while(Result::ok)
        .filter_map(|line| batten_facts::json::from_str::<Finding>(&line).ok())
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::fsio::files::FilesAt as _;

    /// A SESSION SETUP'S GIT DIRECTORY IS FOUND UNDER THE RUN'S CEILING (26
    /// Dec, CLOUD-2904).
    ///
    /// Fails by: `git_dir_of` handing git the process slot instead of the
    /// environment it is handed — the fenced run then records its setup in a
    /// repository its run cannot see. A lap tree's `.git` file is followed to
    /// the owner its marker names; that owner, nested under a ceiling, is
    /// where the run's environment decides.
    #[test]
    fn a_setups_git_dir_is_found_under_the_runs_ceiling() {
        let open = batten_ambient::host::HostEnv::default().sealed();
        let top = crate::scratch::scratch("session-setup-git-dir-ceiling");
        let lap_tree = || -> anyhow::Result<PathBuf> {
            crate::gitwrite::init_on_main(&top)?;
            std::fs::write(top.join("seed"), "seed\n")?;
            crate::gitwrite::commit_paths(&top, &["seed".to_owned()], "seed")?;
            let head = crate::git::head_commit(&open, &top)?;
            let common = crate::git::git_dir(&open, &top)?;
            let lap = top.with_extension("lap");
            crate::gitwrite::link_detached(&open, &common, &lap, &head, "batten-lap-0")?;
            let owner = top.join("a").join("b");
            std::fs::create_dir_all(&owner)?;
            let marker = crate::git::Marker {
                state: "running".to_owned(),
                commit: head,
                owner,
            };
            crate::durable::replace(
                common
                    .join("worktrees/batten-lap-0")
                    .join(crate::git::MARKER),
                marker.line(),
            )?;
            Ok(lap)
        };
        let Ok(lap) = lap_tree() else {
            panic!("premise: a lap tree whose marker names a nested owner is made");
        };
        let fenced = open.clone().set(
            "GIT_CEILING_DIRECTORIES",
            top.join("a").display().to_string(),
        );
        let git_dir_under =
            |env: &batten_ambient::host::HostEnv| git_dir_of(&batten_fsio::disk::Disk, env, &lap);
        assert!(
            git_dir_under(&open).is_some(),
            "the premise: an unfenced run finds the repository"
        );
        assert!(
            git_dir_under(&fenced).is_none(),
            "the run's own ceiling fences the repository"
        );
    }

    /// Fails by: any git dir anchored on its parent (`dir_of`'s `.git` guard
    /// answering `true`, a mutant missed at 34c6e4d1f, CLOUD-2789), so two
    /// linked worktrees' git dirs, both under `.git/worktrees`, read one
    /// record between them. A `.git` keys its working tree; a worktree's git
    /// dir keys itself.
    #[test]
    fn a_linked_worktrees_git_dir_keys_its_own_record() {
        let base = crate::scratch::scratch("session-setup-dir-of");
        let one = base.join(".git/worktrees/one");
        let two = base.join(".git/worktrees/two");
        for dir in [&one, &two] {
            assert!(
                std::fs::create_dir_all(dir).is_ok(),
                "premise: the worktree git dir is made"
            );
        }
        let Ok(tree_state) = crate::state::repo_state_dir(&base) else {
            panic!("premise: a state root resolves for the case's tree");
        };
        assert_eq!(
            dir_of(
                &batten_ambient::host::HostEnv::default().sealed(),
                &base.join(".git")
            ),
            tree_state.join(DIR),
            "a .git keys its tree"
        );
        assert_ne!(
            dir_of(&batten_ambient::host::HostEnv::default().sealed(), &one),
            dir_of(&batten_ambient::host::HostEnv::default().sealed(), &two),
            "each worktree's git dir keys its own"
        );
    }

    /// A setup task that exited and was never reaped reads as crashed, not
    /// running (CLOUD-2789). `detached_in` never waits, so its child stays a
    /// zombie of this test process until the process ends, on any Linux.
    ///
    /// Fails by: `task_alive`'s exit test dropped, so a zombie's empty cmdline
    /// reads as unevaluable and the task as running forever, which is how
    /// `session_start`'s `settle` waited out its bound on `run -> true`.
    #[test]
    fn an_unreaped_setup_task_reads_as_crashed() {
        if !cfg!(target_os = "linux") {
            return;
        }
        let git_dir = crate::scratch::scratch("session-setup-zombie");
        let Some(pid) = crate::exec::detached_in(
            &batten_ambient::host::HostEnv::default(),
            Path::new("true"),
            &[],
            &[],
            &git_dir,
        ) else {
            panic!("premise: `true` spawns");
        };
        let pid = pid.to_string();
        let exited = || {
            crate::fsio::stream::source_text(format!("/proc/{pid}/stat")).is_ok_and(|stat| {
                stat.rsplit_once(')')
                    .and_then(|(_, rest)| rest.split_whitespace().next())
                    == Some("Z")
            })
        };
        // BOUNDED BY A PASS COUNT, never the clock: `true` exits at once.
        let mut zombie = false;
        for _ in 0..1_000_000 {
            if exited() {
                zombie = true;
                break;
            }
            std::thread::yield_now();
        }
        assert!(zombie, "premise: the child exited unreaped");
        task::register(&batten_fsio::disk::Disk, &git_dir, TASK, &pid, "start", 100);
        let task::Reading::Lines(lines) =
            task::alive(&batten_fsio::disk::Disk, &git_dir, task::Alive { now: 160 })
        else {
            panic!("one whole record");
        };
        assert!(
            lines
                .iter()
                .any(|line| line.starts_with(&format!("{TASK} crashed(start) "))),
            "{lines:?}"
        );
    }

    /// Fails by: the spooled payload's path answered as an empty path, so the
    /// handlers read nothing where `start` wrote the host's payload; or the
    /// record kept under the git dir again (CLOUD-2789), where every process
    /// judging the checkout reads one session's setup whatever state root it
    /// runs under.
    #[test]
    fn the_spooled_payload_is_the_file_start_writes() {
        let git_dir = Path::new("/repo/.git");
        let Ok(state) = crate::state::repo_state_dir(Path::new("/repo")) else {
            panic!("a state root resolves here");
        };
        assert_eq!(
            payload_path(&batten_ambient::host::HostEnv::default().sealed(), git_dir),
            state.join("batten-session-setup").join("payload")
        );
        assert_eq!(
            payload_path(&batten_ambient::host::HostEnv::default().sealed(), git_dir),
            dir(&batten_ambient::host::HostEnv::default().sealed(), git_dir).join(PAYLOAD)
        );
        assert!(
            !payload_path(&batten_ambient::host::HostEnv::default().sealed(), git_dir)
                .starts_with(git_dir),
            "the record is the state root's, never the repository's"
        );
    }

    /// Fails by: a recorded finding that does not come back as the refusal the
    /// inline path built from the same inputs.
    #[test]
    fn a_recorded_finding_rebuilds_the_inline_refusal() {
        let report = Finding::Report {
            id: "step".to_owned(),
            text: "said".to_owned(),
        };
        let line = batten_facts::json::to_string(&report).unwrap_or_default();
        let back: Option<Finding> = batten_facts::json::from_str(&line).ok();
        assert_eq!(back.as_ref(), Some(&report));
        assert_eq!(
            crate::session_refusal(&report),
            crate::handler::report_refusal("step", "said")
        );
        let broken = Finding::Broken {
            id: "step".to_owned(),
            token: crate::handler::Violation::Signalled.token(),
        };
        assert_eq!(
            crate::session_refusal(&broken),
            crate::handler::violation_refusal("step", &crate::handler::Violation::Signalled)
        );
        let workspace = Finding::Workspace {
            name: "row".to_owned(),
            reason: "repair-failed".to_owned(),
            subjects: Vec::new(),
        };
        let inline = crate::startup::Outcome {
            id: "row".to_owned(),
            ok: false,
            reason: Some(crate::startup::REPAIR_FAILED),
        };
        assert_eq!(Some(crate::session_refusal(&workspace)), inline.finding());
    }

    /// Write what a task leaves for `session` under `git_dir`: the session
    /// prepared, the task's start, and its finish when `phase` is given.
    fn left(
        host_env: &batten_ambient::host::HostEnv,
        files: &dyn crate::fsio::files::Files,
        git_dir: &Path,
        session: &str,
        pid: &str,
        phase: Option<&str>,
    ) {
        files
            .create_dir_all_at(dir(host_env, git_dir))
            .unwrap_or_default();
        files
            .replace_at(dir(host_env, git_dir).join(SESSION), session)
            .unwrap_or_default();
        files
            .replace_at(
                dir(host_env, git_dir).join(BEGAN),
                format!("{session}\t{pid}"),
            )
            .unwrap_or_default();
        let _ = files.remove_file_at(dir(host_env, git_dir).join(DONE));
        if let Some(phase) = phase {
            files
                .replace_at(
                    dir(host_env, git_dir).join(DONE),
                    format!("{session}\t{phase}\t{pid}"),
                )
                .unwrap_or_default();
        }
    }

    /// Fails by: the install outcome read from another session's record, a
    /// `failed` install read as installed, or its absence read as installed —
    /// each makes the gate admit a program the install has not provided.
    #[test]
    fn the_install_outcome_is_this_sessions() {
        let files = crate::fsio::memory::Memory::new();
        let git_dir = files.scratch("session-setup-installed");
        left(
            &batten_ambient::host::HostEnv::default().sealed(),
            &files,
            &git_dir,
            "s1",
            "1",
            Some("failed"),
        );
        assert!(
            !installed(
                &batten_ambient::host::HostEnv::default().sealed(),
                &files,
                &git_dir
            ),
            "no install recorded"
        );
        files
            .replace_at(
                dir(&batten_ambient::host::HostEnv::default().sealed(), &git_dir).join(INSTALLED),
                "s1\tok",
            )
            .unwrap_or_default();
        assert!(
            installed(
                &batten_ambient::host::HostEnv::default().sealed(),
                &files,
                &git_dir
            ),
            "this session's install ended ok"
        );
        files
            .replace_at(
                dir(&batten_ambient::host::HostEnv::default().sealed(), &git_dir).join(SESSION),
                "s2",
            )
            .unwrap_or_default();
        assert!(
            !installed(
                &batten_ambient::host::HostEnv::default().sealed(),
                &files,
                &git_dir
            ),
            "another session's install"
        );
        files
            .replace_at(
                dir(&batten_ambient::host::HostEnv::default().sealed(), &git_dir).join(INSTALLED),
                "s2\tfailed",
            )
            .unwrap_or_default();
        assert!(
            !installed(
                &batten_ambient::host::HostEnv::default().sealed(),
                &files,
                &git_dir
            ),
            "a failed install"
        );
    }

    /// Fails by: a finished task read from the registry alone, so `land`'s reap
    /// of its dead record reads as "never dispatched" and the gate holds the
    /// session after `ok` (review of 076a19082); or a task for ANOTHER session
    /// read as this one's, so a new session is never told to install; or a task
    /// that began and vanished read as anything but a crash.
    #[test]
    fn the_state_is_this_sessions_and_survives_the_reap() {
        let files = crate::fsio::memory::Memory::new();
        let git_dir = files.scratch("session-setup-state");
        assert_eq!(
            state(
                &batten_ambient::host::HostEnv::default().sealed(),
                &files,
                &git_dir
            ),
            State::Undispatched
        );
        // FINISHED, AND NO REGISTRY RECORD AT ALL: what a reap leaves.
        left(
            &batten_ambient::host::HostEnv::default().sealed(),
            &files,
            &git_dir,
            "s1",
            "4194305",
            Some(task::OK),
        );
        assert_eq!(
            state(
                &batten_ambient::host::HostEnv::default().sealed(),
                &files,
                &git_dir
            ),
            State::Ok("4194305".to_owned())
        );
        left(
            &batten_ambient::host::HostEnv::default().sealed(),
            &files,
            &git_dir,
            "s1",
            "4194305",
            Some(task::FAILED),
        );
        assert_eq!(
            state(
                &batten_ambient::host::HostEnv::default().sealed(),
                &files,
                &git_dir
            ),
            State::Failed("4194305".to_owned())
        );
        left(
            &batten_ambient::host::HostEnv::default().sealed(),
            &files,
            &git_dir,
            "s1",
            "4194305",
            None,
        );
        assert_eq!(
            state(
                &batten_ambient::host::HostEnv::default().sealed(),
                &files,
                &git_dir
            ),
            State::Crashed("4194305".to_owned())
        );
        // A NEW SESSION IN THE SAME CLONE owes its own dispatch.
        left(
            &batten_ambient::host::HostEnv::default().sealed(),
            &files,
            &git_dir,
            "s1",
            "4194305",
            Some(task::OK),
        );
        files
            .replace_at(
                dir(&batten_ambient::host::HostEnv::default().sealed(), &git_dir).join(SESSION),
                "s2",
            )
            .unwrap_or_default();
        assert_eq!(
            state(
                &batten_ambient::host::HostEnv::default().sealed(),
                &files,
                &git_dir
            ),
            State::Undispatched
        );
        assert_eq!(State::Undispatched.pid(), None);
        assert_eq!(State::Ok("7".to_owned()).pid(), Some("7"));
    }

    /// `startup --repair` is the session's task exactly where one is owed.
    ///
    /// Fails by: a checkout no session prepared read as owing one, so the
    /// environment's own `startup --repair` runs a session task; a finished
    /// task read as owed, so every later repair re-runs setup; or a prepared,
    /// running, crashed or failed one read as not owed, so the dispatch runs a
    /// plain repair and the gate holds the session for good.
    #[test]
    fn the_repair_is_the_task_only_where_one_is_owed() {
        let files = crate::fsio::memory::Memory::new();
        let git_dir = files.scratch("session-setup-owes");
        assert!(
            !owes_task(
                &batten_ambient::host::HostEnv::default().sealed(),
                &files,
                &git_dir
            ),
            "nothing was prepared here"
        );
        assert!(prepare(
            &batten_ambient::host::HostEnv::default().sealed(),
            &files,
            &git_dir,
            "{}",
            "s1"
        ));
        assert!(
            owes_task(
                &batten_ambient::host::HostEnv::default().sealed(),
                &files,
                &git_dir
            ),
            "prepared and undispatched"
        );
        left(
            &batten_ambient::host::HostEnv::default().sealed(),
            &files,
            &git_dir,
            "s1",
            "4194305",
            None,
        );
        assert!(
            owes_task(
                &batten_ambient::host::HostEnv::default().sealed(),
                &files,
                &git_dir
            ),
            "a crashed task owes a re-dispatch"
        );
        left(
            &batten_ambient::host::HostEnv::default().sealed(),
            &files,
            &git_dir,
            "s1",
            "4194305",
            Some(task::FAILED),
        );
        assert!(
            owes_task(
                &batten_ambient::host::HostEnv::default().sealed(),
                &files,
                &git_dir
            ),
            "a failed task owes a re-dispatch"
        );
        left(
            &batten_ambient::host::HostEnv::default().sealed(),
            &files,
            &git_dir,
            "s1",
            "4194305",
            Some(task::OK),
        );
        assert!(
            !owes_task(
                &batten_ambient::host::HostEnv::default().sealed(),
                &files,
                &git_dir
            ),
            "a finished task owes nothing"
        );
        if cfg!(unix) {
            let live = files.scratch("session-setup-owes-live");
            assert!(prepare(
                &batten_ambient::host::HostEnv::default().sealed(),
                &files,
                &live,
                "{}",
                "s1"
            ));
            task::register(
                &files,
                &live,
                TASK,
                &std::process::id().to_string(),
                "handlers",
                100,
            );
            assert!(
                !owes_task(
                    &batten_ambient::host::HostEnv::default().sealed(),
                    &files,
                    &live
                ),
                "a running task is not owed again"
            );
        }
    }

    /// Fails by: a running task read as anything but running, whichever
    /// session dispatched it, so a second dispatch is asked for over it.
    #[test]
    fn a_live_task_is_running() {
        let files = crate::fsio::memory::Memory::new();
        let git_dir = files.scratch("session-setup-live");
        let own = std::process::id().to_string();
        task::register(&files, &git_dir, TASK, &own, "handlers", 100);
        if cfg!(unix) {
            assert_eq!(
                state(
                    &batten_ambient::host::HostEnv::default().sealed(),
                    &files,
                    &git_dir
                ),
                State::Running(own)
            );
        }
        let other = files.scratch("session-setup-live-other");
        task::register(
            &files,
            &other,
            "another-task",
            &std::process::id().to_string(),
            "x",
            100,
        );
        assert_eq!(
            state(
                &batten_ambient::host::HostEnv::default().sealed(),
                &files,
                &other
            ),
            State::Undispatched,
            "another task is not setup"
        );
    }

    /// Fails by: a dispatch read as any other call, so the gate holds the one
    /// call that ends the hold; or a longer line read as the dispatch, so a
    /// mutating call rides past the gate behind it.
    #[test]
    fn the_dispatch_is_exactly_the_one_command() {
        // THE SPELLING EVERY RELEASE PARSES is the one rendered, and the one
        // before it is still read, so a session already told it is not held.
        assert_eq!(DISPATCH, "batten startup --repair");
        assert!(instruction(true).contains("`batten startup --repair`"));
        assert!(is_dispatch(DISPATCH));
        assert!(is_dispatch("  /root/.local/bin/batten  startup --repair "));
        assert!(!is_dispatch("batten startup --repair --json"));
        assert!(!is_dispatch("batten startup --repair && cargo build"));
        assert!(is_dispatch("batten startup --session"));
        assert!(is_dispatch("  /root/.local/bin/batten  startup --session "));
        // A SHELL PREFIX GLUED TO THE PROGRAM WORD is no path: the shell runs
        // the prefix first (CLOUD-2840 review of r3).
        for glued in [
            "{touch,PWN};/usr/bin/batten startup --session",
            "x;batten startup --session",
            "$(touch PWN)/batten startup --session",
            "`touch PWN`/batten startup --session",
            "'batten' startup --session",
            "a&&/usr/bin/batten startup --session",
        ] {
            assert!(!is_dispatch(glued), "{glued}");
        }
        assert!(!is_dispatch("batten startup"));
        assert!(!is_dispatch("batten startup --session && cargo build"));
        assert!(!is_dispatch("mise exec -- batten startup --session"));
        assert!(!is_dispatch("notbatten startup --session"));
        assert!(!is_dispatch(""));
    }

    /// Fails by: a host with no background facility told to dispatch in the
    /// background, which it cannot, so it is never told the dispatch the gate
    /// admits there; or a host that has one told to run it inline, which the
    /// gate holds there (CLOUD-2840 r5).
    #[test]
    fn the_instruction_asks_each_host_for_the_dispatch_it_can_make() {
        let background = instruction(true);
        assert!(
            background.contains("run_in_background") && background.contains("never inline"),
            "{background}"
        );
        let inline = instruction(false);
        assert!(
            inline.contains(&format!("`{DISPATCH}` once, inline"))
                && !inline.contains("run_in_background")
                && !inline.contains("never inline"),
            "{inline}"
        );
    }

    /// Fails by: `started` answering true where setup was never prepared.
    #[test]
    fn a_task_is_started_only_once_its_directory_exists() -> std::io::Result<()> {
        let files = crate::fsio::memory::Memory::new();
        let git_dir = files.scratch("session-setup-started");
        assert!(!started(
            &batten_ambient::host::HostEnv::default().sealed(),
            &files,
            &git_dir
        ));
        files.create_dir_all_at(dir(
            &batten_ambient::host::HostEnv::default().sealed(),
            &git_dir,
        ))?;
        assert!(started(
            &batten_ambient::host::HostEnv::default().sealed(),
            &files,
            &git_dir
        ));
        Ok(())
    }

    /// Fails by: `prepare` answering "setup owed" where this session's task
    /// finished, so a resume or a compaction asks for a second install; or
    /// "nothing owed" before any dispatch, or for a new session, or after a
    /// crash, so the agent is never told. `prepare` spawns nothing: the
    /// registry it leaves holds no record.
    #[test]
    fn prepare_owes_a_dispatch_per_session() {
        let files = crate::fsio::memory::Memory::new();
        let git_dir = files.scratch("session-setup-prepare");
        assert!(
            prepare(
                &batten_ambient::host::HostEnv::default().sealed(),
                &files,
                &git_dir,
                "{}",
                "s1"
            ),
            "never dispatched: owed"
        );
        assert_eq!(
            files
                .source_text_at(payload_path(
                    &batten_ambient::host::HostEnv::default().sealed(),
                    &git_dir
                ))
                .ok()
                .as_deref(),
            Some("{}"),
            "the payload is spooled for the task"
        );
        assert!(
            task::partition(&batten_fsio::disk::Disk, &git_dir)
                .0
                .is_empty(),
            "prepare registers nothing"
        );
        left(
            &batten_ambient::host::HostEnv::default().sealed(),
            &files,
            &git_dir,
            "s1",
            "4194305",
            Some(task::OK),
        );
        assert!(
            !prepare(
                &batten_ambient::host::HostEnv::default().sealed(),
                &files,
                &git_dir,
                "{}",
                "s1"
            ),
            "a finished session owes nothing"
        );
        assert!(
            prepare(
                &batten_ambient::host::HostEnv::default().sealed(),
                &files,
                &git_dir,
                "{}",
                "s2"
            ),
            "a new session owes its own"
        );
        left(
            &batten_ambient::host::HostEnv::default().sealed(),
            &files,
            &git_dir,
            "s3",
            "4194305",
            None,
        );
        assert!(
            prepare(
                &batten_ambient::host::HostEnv::default().sealed(),
                &files,
                &git_dir,
                "{}",
                "s3"
            ),
            "a crash owes a re-dispatch"
        );
    }

    /// Fails by: a crash read as said only once it HAS an outcome, so a task
    /// that died before writing one is never surfaced.
    #[test]
    fn a_task_gone_without_an_outcome_is_surfaced_once_as_a_crash() -> std::io::Result<()> {
        let files = crate::fsio::memory::Memory::new();
        let git_dir = files.scratch("session-setup-crashed");
        files.create_dir_all_at(dir(
            &batten_ambient::host::HostEnv::default().sealed(),
            &git_dir,
        ))?;
        left(
            &batten_ambient::host::HostEnv::default().sealed(),
            &files,
            &git_dir,
            "s1",
            "999999999",
            None,
        );
        assert_eq!(
            surface(
                &batten_ambient::host::HostEnv::default().sealed(),
                &files,
                &git_dir
            ),
            vec![Finding::Workspace {
                name: TASK.to_owned(),
                reason: "crashed".to_owned(),
                subjects: Vec::new(),
            }]
        );
        assert!(
            surface(
                &batten_ambient::host::HostEnv::default().sealed(),
                &files,
                &git_dir
            )
            .is_empty(),
            "said once"
        );
        Ok(())
    }

    /// Fails by: a task that ENDED, ok or failed, with no outcome on disk
    /// reported as a crash (and its marker spent).
    #[test]
    fn a_finished_task_with_no_outcome_says_nothing() {
        let files = crate::fsio::memory::Memory::new();
        for phase in [task::OK, task::FAILED] {
            let git_dir = files.scratch(&format!("session-setup-ended-{phase}"));
            left(
                &batten_ambient::host::HostEnv::default().sealed(),
                &files,
                &git_dir,
                "s1",
                "4194305",
                Some(phase),
            );
            assert!(
                surface(
                    &batten_ambient::host::HostEnv::default().sealed(),
                    &files,
                    &git_dir
                )
                .is_empty(),
                "{phase}"
            );
            assert!(
                !crate::fsio::files::Files::exists(
                    &files,
                    &dir(&batten_ambient::host::HostEnv::default().sealed(), &git_dir)
                        .join(SURFACED)
                ),
                "{phase}"
            );
        }
        let git_dir = files.scratch("session-setup-ended-crashed");
        left(
            &batten_ambient::host::HostEnv::default().sealed(),
            &files,
            &git_dir,
            "s1",
            "4194305",
            None,
        );
        assert_eq!(
            surface(
                &batten_ambient::host::HostEnv::default().sealed(),
                &files,
                &git_dir
            )
            .len(),
            1
        );
        assert!(
            surface(
                &batten_ambient::host::HostEnv::default().sealed(),
                &files,
                &git_dir
            )
            .is_empty(),
            "said once"
        );
    }

    /// Fails by: an outcome on disk skipped because a crash marker is already
    /// there, so a finding the task recorded after its crash was said is never
    /// surfaced (the early return read as `outcome.exists() && …`, CLOUD-2789).
    #[test]
    fn an_outcome_beside_a_spent_crash_marker_is_still_surfaced() -> std::io::Result<()> {
        let files = crate::fsio::memory::Memory::new();
        let git_dir = files.scratch("session-setup-outcome-after-crash");
        left(
            &batten_ambient::host::HostEnv::default().sealed(),
            &files,
            &git_dir,
            "s1",
            "4194305",
            Some(task::FAILED),
        );
        let report = Finding::Report {
            id: "step".to_owned(),
            text: "said".to_owned(),
        };
        let line = batten_facts::json::to_string(&report).unwrap_or_default();
        files.replace_at(
            dir(&batten_ambient::host::HostEnv::default().sealed(), &git_dir).join(OUTCOME),
            format!("{line}\n"),
        )?;
        files.replace_at(
            dir(&batten_ambient::host::HostEnv::default().sealed(), &git_dir).join(SURFACED),
            "",
        )?;
        assert_eq!(
            surface(
                &batten_ambient::host::HostEnv::default().sealed(),
                &files,
                &git_dir
            ),
            vec![report]
        );
        assert!(
            surface(
                &batten_ambient::host::HostEnv::default().sealed(),
                &files,
                &git_dir
            )
            .is_empty(),
            "said once"
        );
        Ok(())
    }

    /// Fails by: a passing `[[startup]]` row reported as a finding, or the
    /// rows read as failed when every one passed.
    #[test]
    fn a_passing_startup_row_is_no_finding() {
        let root = crate::scratch::scratch("session-setup-health");
        let row = |id: &str, check: &str| crate::config_model::Startup {
            id: id.to_owned(),
            gloss: "a fixture row".to_owned(),
            check: vec![check.to_owned()],
            decided_by: crate::config_model::Decided::ExitStatus,
            repair: None,
            preset: None,
        };
        let named = |findings: &[Finding], id: &str| {
            findings
                .iter()
                .any(|f| matches!(f, Finding::Workspace { name, .. } if name == id))
        };
        let mut no_actions = |_: &str| {};
        let cache = crate::run_cache::ParseCache::off();
        let mut steps = crate::SessionSteps {
            cache: &cache,
            root: &root,
            handlers: &[],
            fire: &mut no_actions,
            mcp: None,
            answering: &crate::fetch::Answering::network(),
        };
        let mut findings = Vec::new();
        assert!(steps.health(&[row("passes", "true")], &mut findings));
        assert!(!named(&findings, "passes"));
        let mut findings = Vec::new();
        assert!(!steps.health(&[row("fails", "false")], &mut findings));
        assert!(named(&findings, "fails"));
    }

    /// Fails by: the parent read calling a tool other than `get_session`, which
    /// a server refuses and this read takes as no parent (CLOUD-2888).
    #[test]
    fn the_parent_read_calls_the_servers_get_session() {
        use crate::fsio::files::Files as _;
        let root = Path::new("/repo");
        let files = crate::fsio::memory::Memory::new();
        files.create_dir_all(root).expect("the case's root");
        files
            .append(
                &root.join(".mcp.json"),
                r#"{"mcpServers":{"toolbox":{"url":"https://mcp.invalid/mcp"}}}"#,
            )
            .expect("the case's wiring");
        let child = batten_facts::json::json!(
            {"structuredContent": {"ccr": {"parent_session_id": "p"}}}
        );
        let answering = crate::mcp_served::Served::recorded()
            .expect("the recorded toolbox")
            .serving("get_session", &child)
            .answering();
        let config: crate::config_model::McpConfig = toml::from_str(
            "session_server = \"toolbox\"\n\
             [[source]]\nid = \"project\"\npath = \".mcp.json\"\nnode = \"mcpServers\"\n",
        )
        .expect("the case's sources");
        let cache = crate::run_cache::ParseCache::off().with_files(std::sync::Arc::new(files));
        let mut steps = crate::SessionSteps {
            cache: &cache,
            root,
            handlers: &[],
            fire: &mut |_: &str| {},
            mcp: Some(&config),
            answering: &answering,
        };
        let read = Steps::read_parent(&mut steps).expect("the server answered");
        assert_eq!(
            batten_facts::dispatch::parent_of(&read),
            batten_facts::dispatch::Parent::Is("p")
        );
    }

    /// A failing `[[startup]]` row fails the run even when every handler
    /// passed: the task's verdict is the conjunction of both phases.
    ///
    /// Fails by: `handlers_passed && rows_passed` read as `||`, so a session
    /// with no handlers reported setup passed over a failing row.
    #[test]
    fn a_failing_row_fails_the_run_though_no_handler_failed() {
        let row = |id: &str, check: &str| crate::config_model::Startup {
            id: id.to_owned(),
            gloss: "a fixture row".to_owned(),
            check: vec![check.to_owned()],
            decided_by: crate::config_model::Decided::ExitStatus,
            repair: None,
            preset: None,
        };
        let root = crate::scratch::scratch("session-setup-run-passes");
        let git_dir = root.join(".git");
        let mut no_actions = |_: &str| {};
        let mut steps =
            |root: &std::path::PathBuf, git_dir: &Path, rows: &[crate::config_model::Startup]| {
                run(
                    &batten_ambient::host::HostEnv::default().sealed(),
                    &batten_ambient::clock::Clock::default(),
                    &crate::fsio::disk::Disk,
                    git_dir,
                    rows,
                    &mut crate::SessionSteps {
                        cache: &crate::run_cache::ParseCache::off(),
                        root,
                        handlers: &[],
                        fire: &mut no_actions,
                        mcp: None,
                        answering: &crate::fetch::Answering::network(),
                    },
                )
            };
        assert!(steps(&root, &git_dir, &[row("passes", "true")]));
        let root = crate::scratch::scratch("session-setup-run-fails");
        let git_dir = root.join(".git");
        assert!(!steps(&root, &git_dir, &[row("fails", "false")]));
    }

    /// Fails by: a parent record believed by a session that did not write it
    /// (a stale record in a shared checkout yielding a false `parent`), a
    /// record that does not round-trip its parent, or an unread payload
    /// recorded as if it had been read (CLOUD-2888).
    #[test]
    fn a_parent_record_is_believed_only_by_the_session_that_wrote_it() {
        use crate::fsio::files::Files as _;
        // THE STORE IS THE CASE'S OWN, in memory (AU31): nothing reaches the
        // disk, so a record another case or the host wrote cannot be read.
        let files = crate::fsio::memory::Memory::new();
        let git_dir = Path::new("/repo/.git");
        let child = batten_facts::json::json!({"ccr": {"id": "c", "parent_session_id": "p"}, "lineage": {}});
        assert!(record_parent(
            &batten_ambient::host::HostEnv::default().sealed(),
            &files,
            git_dir,
            "s1",
            &child
        ));
        let believed = parent_record(
            &batten_ambient::host::HostEnv::default().sealed(),
            &files,
            git_dir,
            "s1",
        );
        assert_eq!(
            believed.as_ref().map(batten_facts::dispatch::parent_of),
            Some(batten_facts::dispatch::Parent::Is("p"))
        );
        assert_eq!(
            parent_record(
                &batten_ambient::host::HostEnv::default().sealed(),
                &files,
                git_dir,
                "s2"
            ),
            None
        );
        assert_eq!(
            parent_record(
                &batten_ambient::host::HostEnv::default().sealed(),
                &crate::fsio::disk::Disk,
                git_dir,
                "s1"
            ),
            None,
            "the record went to the run's filesystem, not the disk"
        );

        let orphan = batten_facts::json::json!({"ccr": {"id": "t"}, "lineage": {}});
        assert!(record_parent(
            &batten_ambient::host::HostEnv::default().sealed(),
            &files,
            git_dir,
            "s3",
            &orphan
        ));
        assert_eq!(
            parent_record(
                &batten_ambient::host::HostEnv::default().sealed(),
                &files,
                git_dir,
                "s3"
            )
            .as_ref()
            .map(batten_facts::dispatch::parent_of),
            Some(batten_facts::dispatch::Parent::Orphan)
        );

        let fresh = crate::fsio::memory::Memory::new();
        let unread = batten_facts::json::json!({"content": [{"type": "text", "text": "x"}]});
        assert!(!record_parent(
            &batten_ambient::host::HostEnv::default().sealed(),
            &fresh,
            git_dir,
            "s1",
            &unread
        ));
        assert!(!fresh.exists(
            &dir(&batten_ambient::host::HostEnv::default().sealed(), git_dir).join(PARENT)
        ));
        assert_eq!(
            parent_record(
                &batten_ambient::host::HostEnv::default().sealed(),
                &fresh,
                git_dir,
                "s1"
            ),
            None
        );
    }
}
