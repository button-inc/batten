//! The `claude-code-cloud` preset and the module pre-approval channel, driven
//! through `batten adjudicate --harness claude-code` over real envelopes
//! (CLOUD-1949).
//!
//! **The owner's rule is the acceptance**: the host never halts on a prompt. In
//! plan mode a call reads or is refused; a read is pre-approved in every mode;
//! a `batten` verb whose declared effect is read or write is pre-approved
//! outside plan mode; and nothing any other row refuses is ever pre-approved.
//!
//! **This tier exists because the module suite was green over a dead preset.**
//! Every `test_` rule in the three modules passed while the live hook granted
//! nothing: helper rules that read `input` answered the live call with a value
//! computed under a test's `with input as`, and module-level constant sets read
//! as undefined on the hook path. Only a run of the compiled binary over the
//! committed `batten.toml` could see either, which is what every case here is.
//!
//! # Behaviours (CLOUD-2904 inventory: one line each, then the cases proving it)
//!
//! - in-process verb = spawned hook: `the_in_process_verb_decides_what_the_spawned_hook_decides`
//! - bare pinned call rewritten under the pin: `a_bare_pinned_call_runs_under_the_pin_and_says_so`, `the_bypass_variable_keeps_a_pinned_call_bare`, `a_bare_call_another_row_refuses_is_not_rewritten`
//! - background timeout pinned to the host maximum: `a_backgrounded_call_without_a_timeout_is_rewritten_to_the_maximum`, `a_raised_host_maximum_is_the_pinned_timeout`, `an_explicit_timeout_is_left_alone`, `a_backgrounded_lap_with_a_short_timeout_takes_the_maximum`, `a_backgrounded_lap_at_the_maximum_is_not_rewritten`, `a_foreground_call_is_not_rewritten`
//! - reads granted in every mode: `a_host_read_is_preapproved_in_every_mode`, `an_unsubscribe_is_preapproved_in_every_mode`, `a_read_pipeline_is_preapproved`, `an_mcp_read_verb_is_preapproved`, `a_noun_first_mcp_read_is_preapproved`, `a_session_read_is_preapproved_in_plan_mode`
//! - a read spoiled by a write is not granted: `a_reader_redirected_into_a_file_is_not_preapproved`, `a_writer_in_a_substitution_spoils_the_line`, `a_write_named_like_a_list_is_not_preapproved`, `an_mcp_trigger_is_not_preapproved`, `an_mcp_write_is_not_preapproved`
//! - a grant's reason (once per window, labelled, one document): `a_grant_says_its_definition_once_per_window`, `a_preapproval_reason_labels_its_rule_and_verdict`, `a_preapproval_carries_the_calls_advice_in_one_document`
//! - dispatch lint and mode: `a_linted_dispatch_is_granted_without_approval`, `an_unlinted_dispatch_is_refused_with_its_findings`, `a_dispatch_in_plan_mode_is_refused`
//! - subagents and workflows by mode and host: `an_implementer_subagent_and_a_workflow_are_preapproved_in_auto`, `an_implementer_subagent_is_not_preapproved_in_default_mode`, `an_implementer_subagent_is_not_preapproved_in_plan_mode`, `a_worktree_spawn_is_refused_in_auto`, `a_declared_read_only_subagent_is_preapproved`, `a_plan_mode_guide_subagent_is_allowed`
//! - memory writes outside plan mode: `a_memory_write_is_preapproved_outside_plan_mode`
//! - batten verbs by declared effect: `a_batten_lifecycle_verb_is_preapproved_outside_plan_mode`, `a_destructive_batten_verb_is_not_preapproved`, `a_batten_verb_beside_a_push_is_not_preapproved`, `a_batten_mcp_read_is_preapproved_outside_plan_mode`
//! - auto mode grants what the engine allows: `an_edit_and_a_shell_write_are_preapproved_in_auto`, `a_destructive_shell_write_is_left_to_the_host_in_auto`, `an_auto_mode_call_is_preapproved`, `an_auto_mode_grant_never_spends_a_refusal`
//! - a refusal outranks every grant: `a_refused_call_is_never_preapproved`, `outside_plan_mode_a_write_is_not_the_presets_to_refuse`
//! - plan mode refuses a write: `a_plan_mode_write_is_refused`, `a_plan_mode_skill_is_allowed_and_a_write_tool_is_not`, `a_plan_mode_substitute_on_a_repo_path_is_routed_not_plan_refused`
//! - plan mode admits its own surfaces: `the_plan_file_is_writable_in_plan_mode`, `a_plan_mode_session_dispatches_its_setup`, `a_plan_mode_session_attaches_its_state_repository`, `a_plan_mode_read_notifications_is_allowed`, `a_plan_mode_batten_mcp_read_is_allowed_and_a_write_is_not`, `a_plan_mode_batten_mcp_read_beside_another_read_is_allowed`
//! - plan mode classifies a program's reads from its writes (one per program): `a_plan_mode_printenv_is_allowed`, `a_plan_mode_ps_is_allowed`, `a_plan_mode_batten_version_is_allowed`, `a_plan_mode_git_with_global_options_is_allowed`, `a_plan_mode_git_network_read_is_allowed_and_its_writes_are_refused`, `a_plan_mode_sort_read_is_allowed_and_its_writes_are_refused`, `a_plan_mode_find_read_is_allowed_and_its_actions_are_refused`, `a_plan_mode_awk_read_is_allowed_and_its_writes_are_refused`, `a_plan_mode_sed_print_is_allowed_and_its_writes_are_refused`, `a_plan_mode_gh_read_is_allowed_and_its_writes_are_refused`, `a_plan_mode_curl_get_is_allowed_and_its_writes_are_refused`, `a_plan_mode_read_loop_is_allowed_and_a_writing_loop_is_refused`
//! - the shell grammar's edges: `a_curl_read_is_http_only`, `a_duplicating_redirect_or_a_handed_program_is_not_a_read`, `a_curl_flag_consumed_as_a_value_is_not_also_a_flag`, `an_abbreviated_or_clustered_writing_option_is_refused`, `a_git_variable_assigned_before_the_program_is_not_a_read`, `a_quoted_operator_is_an_argument_not_a_redirect`, `a_joined_gh_api_field_is_a_write`, `an_awk_option_that_writes_or_runs_is_refused`, `a_setting_date_hostname_or_tree_output_is_refused`
//! - dispatch of a tracker row by its groom state: `a_dispatch_of_an_unread_row_is_refused`, `a_dispatch_of_an_unready_row_is_refused`, `a_dispatch_of_an_ungroomed_row_is_refused`, `a_dispatch_of_a_row_edited_after_its_groom_is_refused`, `a_groom_of_another_key_does_not_cover_this_one`, `a_dispatch_of_a_groomed_ready_row_passes`, `a_groomed_row_promoted_then_dispatched_passes`, `a_dispatch_with_no_row_line_is_not_judged`
//! - one build cache (a written `CARGO_TARGET_DIR`): `a_target_dir_assignment_in_a_segment_is_refused`, `a_target_dir_assignment_through_env_is_refused`, `a_message_naming_the_target_dir_is_not_refused`, `a_post_tool_echo_of_a_target_dir_is_not_refused_again`
//!
//! Most lines name several cases because each case pins a distinct input the
//! decision must classify (a program, a mode, a groom state): those are one
//! behaviour's boundary, not duplicates. The shell-grammar and plan-mode
//! program lines decide in `batten-core`'s classifier, and owe in-crate unit
//! cases there before their `it` cases thin to one per wiring seam.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::path::PathBuf;

use common::stdout;

fn root() -> PathBuf {
    // The committed rows plus the retired substitution row (CLOUD-2698), which
    // `a_refused_call_is_never_preapproved` needs as its refusing row.
    static ROOT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    ROOT.get_or_init(|| {
        let dir = common::committed_fixture_with_substitution(&format!(
            "preapprove-{}",
            std::process::id()
        ));
        // The scripts the shell-write cases run, TRACKED AND CLEAN. Since
        // CLOUD-2775 (f52167cb) a script absent where it runs is opaque reach,
        // which `shell reach unread` refuses before any grant is asked, so an
        // absent `tools/x.py` would assert that refusal instead of the grant.
        // Reviewed code with no spawn is the write these cases mean.
        std::fs::create_dir_all(dir.join("tools")).expect("make the tools dir");
        for script in ["tools/x.py", "x.py"] {
            std::fs::write(dir.join(script), "print('x')\n").expect("write a reviewed script");
        }
        common::recommit_all(&dir, "review the scripts the cases run");
        dir
    })
    .clone()
}

fn envelope(mode: &str, tool: &str, input: &batten_facts::json::Value) -> String {
    batten_facts::json::json!({
        "hook_event_name": "PreToolUse",
        "permission_mode": mode,
        "tool_name": tool,
        "tool_input": input,
    })
    .to_string()
}

fn shell(mode: &str, command: &str) -> String {
    envelope(
        mode,
        "Bash",
        &batten_facts::json::json!({ "command": command }),
    )
}

/// The committed rows with `auto-mode-is-preapproved` left out of the preset
/// (`except`, CLOUD-2290), so a narrower grant is the one that answers.
///
/// THE MODE GRANT ANSWERS FIRST IN EVERY MODE BUT PLAN since the owner's ruling
/// of 2026-11-23 (CLOUD-2768), so in this repository's own config a narrower
/// grant's withholding, or its absence, cannot be seen: the call is granted
/// either way, under the mode grant's id. Each narrower grant's case runs here,
/// where its own answer is the only one.
fn narrow_root() -> PathBuf {
    static ROOT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    ROOT.get_or_init(|| {
        let dir = common::committed_fixture_with_substitution(&format!(
            "preapprove-narrow-{}",
            std::process::id()
        ));
        let config = dir.join("batten.toml");
        let text = batten::fsio::stream::source_text(&config).expect("read the fixture config");
        let enabling = "id = \"plan write refused\"\n";
        let at = text.find(enabling).expect("the preset's enabling row");
        let row = "preset = \"claude-code-cloud\"\n";
        let preset = at + text[at..].find(row).expect("the row names the preset") + row.len();
        let mut edited = text[..preset].to_owned();
        edited.push_str("except = [\"auto-mode-is-preapproved\"]\n");
        edited.push_str(&text[preset..]);
        std::fs::write(&config, edited).expect("write the fixture config");
        common::recommit_all(&dir, "leave the mode grant out");
        dir
    })
    .clone()
}

/// [`verdict`] in [`narrow_root`].
fn narrow_verdict(payload: &str) -> Option<(String, String)> {
    // In process (CLOUD-2904): the verb over the narrowed fixture, no spawn.
    let outcome = common::adjudicate_output(&narrow_root(), &["--harness", "claude-code"], payload);
    parsed(&outcome).iter().find_map(|document| {
        let inner = document.get("hookSpecificOutput")?;
        Some((
            inner.get("permissionDecision")?.as_str()?.to_owned(),
            inner.get("permissionDecisionReason")?.as_str()?.to_owned(),
        ))
    })
}

/// [`assert_granted_by`] in [`narrow_root`].
fn assert_narrow_granted_by(payload: &str, rule: &str) {
    let (decision, reason) = narrow_verdict(payload).unwrap_or_default();
    assert_eq!(decision, "allow", "must be pre-approved: {payload}");
    assert!(
        reason.contains(rule),
        "the grant must be `{rule}`'s: {reason}"
    );
}

/// [`assert_not_granted`] in [`narrow_root`].
fn assert_narrow_not_granted(payload: &str) {
    if let Some((decision, reason)) = narrow_verdict(payload) {
        assert_ne!(
            decision, "allow",
            "must not be pre-approved: {payload}\n{reason}"
        );
    }
}

/// Every document the hook put on stdout, parsed, decided in process over
/// [`root`] (CLOUD-2904): its reviewed scripts, session window and `batten mcp
/// call` rewrite included, under the environment a spawn is given.
fn documents(payload: &str) -> Vec<batten_facts::json::Value> {
    parsed(&common::adjudicate_output(
        &root(),
        &["--harness", "claude-code"],
        payload,
    ))
}

/// [`documents`] with the host's background maximum raised to `ms`.
fn documents_at_host_max(ms: &str, payload: &str) -> Vec<batten_facts::json::Value> {
    documents_with(&[("BASH_MAX_TIMEOUT_MS", ms)], payload)
}

/// [`documents`] with each of `vars` set on the spawn's environment, through
/// the host-environment seam rather than a spawned child's (CLOUD-2904).
fn documents_with(vars: &[(&str, &str)], payload: &str) -> Vec<batten_facts::json::Value> {
    let env = vars
        .iter()
        .fold(common::session_env(), |env, (name, value)| {
            env.set(name, *value)
        });
    let (code, out, err) =
        common::adjudicate_under(env, &root(), &["--harness", "claude-code"], payload);
    assert_ne!(code, Some(3), "the verb answered: {err}");
    out.lines()
        .filter_map(|line| batten_facts::json::from_str(line).ok())
        .collect()
}

/// THE TWO PATHS SEE ONE ENVIRONMENT (CLOUD-2904): every variable the
/// in-process scope (`common::spawn_env`) settles is settled the same way on
/// the spawned hook's command — set to the same value, or removed — so the
/// in-process verb decides over the environment the hook would. The inputs on
/// which the two once split were the host's raised background ceiling and a
/// host whose global git config signs through a program the posture refuses:
/// `BASH_MAX_TIMEOUT_MS`, `HOME` and `GIT_CONFIG_GLOBAL` are among the names.
///
/// Fails by: a variable the scope settles left to the host on the hook's
/// command, or settled to a different value.
#[test]
fn the_in_process_verb_decides_what_the_spawned_hook_decides() {
    let names = common::case_scrubbed().into_iter().chain([
        "HOME",
        "USERPROFILE",
        "GIT_CONFIG_GLOBAL",
        "BASH_MAX_TIMEOUT_MS",
        "BASH_DEFAULT_TIMEOUT_MS",
        "BATTEN_TASK_PROGRAM_ROOT",
    ]);
    for name in names {
        let scoped = common::Settled::scoped(common::spawn_env(), name);
        assert_ne!(
            scoped,
            common::Settled::Inherited,
            "the in-process scope settles {name}"
        );
        // SETTLED ON THE COMMAND, never left to inheritance: what this host
        // happens to export must not decide what the child sees.
        assert_eq!(common::hook_env(name), scoped, "{name}");
    }
}

/// A HOST THAT SETS `GIT_CONFIG_GLOBAL` DOES NOT REACH THE HOOK: the command
/// removes it, whatever the case's own environment carries, as the in-process
/// scope does.
///
/// Fails by: `common::batten_as` leaving the variable to inheritance.
#[test]
fn a_host_global_git_config_never_reaches_the_hook() {
    // REMOVED on the command, never inherited, so the answer is the same
    // whether or not the host running this case exports it.
    assert_eq!(
        common::hook_env("GIT_CONFIG_GLOBAL"),
        common::Settled::Removed
    );
}

fn parsed(outcome: &std::process::Output) -> Vec<batten_facts::json::Value> {
    stdout(outcome)
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| batten_facts::json::from_str(line).expect("the host reads JSON"))
        .collect()
}

/// The verdict, `(decision, reason)`, decided in process over the committed
/// rows and modules with the boundary's own composition — a module's grant
/// asked on an allow (CLOUD-2904). A case about the fixture repository's own
/// files reads [`verdict_spawned`] instead.
fn verdict(payload: &str) -> Option<(String, String)> {
    if IN_PROCESS.get() {
        common::decided(payload)
    } else {
        verdict_spawned(payload)
    }
}

thread_local! {
    /// Whether the running case reads [`common::decided`] (see [`InProcess`]).
    static IN_PROCESS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Held by a case whose calls the committed rows decide without the fixture's
/// own files, session window or boundary rewrite: its verdicts are read in
/// process. Every other case keeps the spawned hook over [`root`], which
/// carries those (CLOUD-2904).
struct InProcess(());

impl InProcess {
    fn on() -> Self {
        IN_PROCESS.set(true);
        Self(())
    }
}

impl Drop for InProcess {
    fn drop(&mut self) {
        IN_PROCESS.set(false);
    }
}

/// The one verdict document the spawned hook printed over [`root`], or `None`
/// when it said nothing verdict-shaped.
fn verdict_spawned(payload: &str) -> Option<(String, String)> {
    documents(payload).iter().find_map(|document| {
        let inner = document.get("hookSpecificOutput")?;
        Some((
            inner.get("permissionDecision")?.as_str()?.to_owned(),
            inner.get("permissionDecisionReason")?.as_str()?.to_owned(),
        ))
    })
}

fn assert_granted_by(payload: &str, rule: &str) {
    let (decision, reason) = verdict(payload).unwrap_or_default();
    assert_eq!(
        decision, "allow",
        "must be pre-approved: {payload}\n{reason}"
    );
    assert!(
        reason.contains(rule),
        "the grant must be `{rule}`'s: {reason}"
    );
}

fn assert_not_granted(payload: &str) {
    if let Some((decision, reason)) = verdict(payload) {
        assert_ne!(
            decision, "allow",
            "must not be pre-approved: {payload}\n{reason}"
        );
    }
}

/// The call was not granted by `rule`: it may be granted by another, as every
/// call the engine allows is in every mode but plan (owner ruling 2026-11-23,
/// CLOUD-2768), so what a narrower grant's case asserts is that ITS rule held
/// back. A grant's reason names its rule as ` — <rule>: `.
fn assert_not_granted_by(payload: &str, rule: &str) {
    if let Some((decision, reason)) = verdict(payload) {
        assert!(
            decision != "allow" || !reason.contains(&format!(" — {rule}: ")),
            "must not be `{rule}`'s grant: {payload}\n{reason}"
        );
    }
}

fn assert_plan_refused(payload: &str) {
    let (decision, reason) = verdict(payload).unwrap_or_default();
    assert_eq!(decision, "deny", "must be refused: {payload}");
    assert!(
        reason.contains("plan write refused"),
        "the refusal must be the preset's: {reason}"
    );
}

fn assert_not_plan_refused(payload: &str) {
    if let Some((_, reason)) = verdict(payload) {
        assert!(
            !reason.contains("plan write refused"),
            "must not be refused in plan mode: {payload}"
        );
    }
}

/// The `updatedInput` the grant carries, or `None` where it carries none.
fn updated_input(payload: &str) -> Option<batten_facts::json::Value> {
    updated_in(documents(payload))
}

fn updated_in(documents: Vec<batten_facts::json::Value>) -> Option<batten_facts::json::Value> {
    documents.into_iter().find_map(|document| {
        document
            .get("hookSpecificOutput")?
            .get("updatedInput")
            .cloned()
    })
}

fn background(input: &batten_facts::json::Value) -> String {
    envelope("auto", "Bash", input)
}

/// A stand-in for the mediator's install store holding `programs`, each an
/// executable file, for `MISE_DATA_DIR` to name (CLOUD-2633).
fn pinned_store(name: &str, programs: &[&str]) -> PathBuf {
    let data = common::scratch(name);
    for program in programs {
        let relative = format!("installs/tool-{program}/1.0.0/{program}");
        common::write(&data, &relative, "");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(data.join(&relative), std::fs::Permissions::from_mode(0o755))
                .expect("mode");
        }
    }
    data
}

/// A bare call to a pinned program runs under the pin instead of being refused
/// (CLOUD-2633, owner ruling 4 Dec): the grant's input is the caller's command,
/// byte for byte, behind the mediator's activation, and the call's own document
/// records the rewrite.
///
/// Fails by: the call refused (the ruling unbuilt), the command changed beyond
/// the prefix, only the first segment of a compound line reaching the pin, or
/// a rewrite nobody is told about.
#[test]
fn a_bare_pinned_call_runs_under_the_pin_and_says_so() {
    let data = pinned_store("pin-rewrite-store", &["cargo"]);
    let rewritten = |command: &str| {
        let documents = documents_with(
            &[("MISE_DATA_DIR", &data.to_string_lossy())],
            &shell("default", command),
        );
        let text = batten_facts::json::to_string(&documents).expect("documents");
        assert!(
            text.contains("call pin now"),
            "the declared verdict says so: {text}"
        );
        assert!(
            text.contains("BATTEN_PIN_BYPASS=1"),
            "the way out is named: {text}"
        );
        updated_in(documents).expect("the grant carries the rewrite")["command"].clone()
    };
    assert_eq!(
        rewritten("cargo metadata --no-deps"),
        "mise exec -- cargo metadata --no-deps"
    );
    assert_eq!(
        rewritten("cd crates && cargo metadata --no-deps"),
        "mise exec -- sh -c 'cd crates && cargo metadata --no-deps'",
        "every segment of a compound line reaches the pin"
    );
}

/// A REWRITE GRANTS NOTHING NO OTHER ROW GRANTED (18 Dec, CLOUD-2904): a bare
/// pinned call on a line no row pre-approves, `rm -rf build` beside it, still
/// runs under the pin, but the host asks about it as it would have; the
/// rewrite never answers `allow` for the rest of the line. Stated on a
/// developer's machine: in the cloud session the cloud preset's mode grant
/// pre-approves every non-plan call, so a row there does grant the line.
///
/// Fails by: the rewrite pre-approving the whole line (it did: the pin row's
/// own refusal became the grant whenever the other rows answered plain
/// `allow`, so a destructive segment ran unasked), or the rewrite dropped.
#[test]
fn a_pin_rewrite_asks_where_no_row_grants_the_line() {
    let data = pinned_store("pin-rewrite-ask", &["cargo"]);
    let documents = documents_with(
        &[
            ("MISE_DATA_DIR", &data.to_string_lossy()),
            (common::CLOUD_SESSION.0, "false"),
        ],
        &shell("default", "cargo metadata --no-deps && rm -rf build"),
    );
    let decision = documents.iter().find_map(|document| {
        document
            .get("hookSpecificOutput")?
            .get("permissionDecision")?
            .as_str()
            .map(str::to_owned)
    });
    assert_eq!(decision.as_deref(), Some("ask"), "{documents:?}");
    assert_eq!(
        updated_in(documents).expect("the ask carries the rewrite")["command"],
        "mise exec -- sh -c 'cargo metadata --no-deps && rm -rf build'"
    );
}

/// A PINNED READ KEEPS ITS OWN GRANT AND ITS WARNINGS (5 Dec, CLOUD-2904): a
/// bare `gh` read another row pre-approves is rewritten under the pin with
/// that row's reason, never the pin row's, and a warn row after the pin still
/// rides it.
///
/// Fails by: the grant answered with the pin row's refusal, or the other rows'
/// warnings dropped (cargo-mutants: `rewrite_through_pin`'s `Preapproved` arm
/// and its `Advise` comparison survived every other case).
#[test]
fn a_pinned_read_keeps_its_grant_and_its_warnings() {
    let data = pinned_store("pin-rewrite-read", &["gh"]);
    let documents = documents_with(
        &[("MISE_DATA_DIR", &data.to_string_lossy())],
        &shell("default", "gh pr view 1"),
    );
    let text = batten_facts::json::to_string(&documents).expect("documents");
    assert!(
        text.contains("call read now"),
        "the read's grant stands: {text}"
    );
    assert!(
        text.contains("forge read first"),
        "the warn row rides: {text}"
    );
    assert!(updated_in(documents).is_some(), "rewritten under the pin");
}

/// `BATTEN_PIN_BYPASS=1` on the call keeps it bare: no rewrite, no refusal
/// from the pin row (CLOUD-2633).
///
/// Fails by: the variable ignored (a caller who needs the ambient program
/// rewritten anyway), or the call refused.
#[test]
fn the_bypass_variable_keeps_a_pinned_call_bare() {
    let data = pinned_store("pin-rewrite-bypass", &["cargo"]);
    let documents = documents_with(
        &[("MISE_DATA_DIR", &data.to_string_lossy())],
        &shell("default", "BATTEN_PIN_BYPASS=1 cargo metadata --no-deps"),
    );
    assert!(
        updated_in(documents.clone()).is_none(),
        "no rewrite: {documents:?}"
    );
    let text = batten_facts::json::to_string(&documents).expect("documents");
    assert!(!text.contains("\"deny\""), "not refused: {text}");
}

/// A bare pinned call another row refuses is refused by that row, never
/// rewritten past it (CLOUD-2633): rules decide in order, so the call is judged
/// again without the pin row.
///
/// Fails by: the rewrite granting a call some other row denies.
#[test]
fn a_bare_call_another_row_refuses_is_not_rewritten() {
    let data = pinned_store("pin-rewrite-other", &["gh"]);
    let documents = documents_with(
        &[("MISE_DATA_DIR", &data.to_string_lossy())],
        &shell("default", "gh pr merge 42"),
    );
    assert!(
        updated_in(documents.clone()).is_none(),
        "no rewrite: {documents:?}"
    );
    let refused = documents.iter().find_map(|document| {
        let inner = document.get("hookSpecificOutput")?;
        Some((
            inner.get("permissionDecision")?.as_str()?.to_owned(),
            inner.get("permissionDecisionReason")?.as_str()?.to_owned(),
        ))
    });
    let (decision, reason) = refused.unwrap_or_default();
    assert_eq!(decision, "deny", "{documents:?}");
    assert!(
        !reason.contains("pin reach loose"),
        "the other row's refusal: {reason}"
    );
}

/// A backgrounded call that names no timeout runs with the host's maximum, and
/// every other key is the call's own (CLOUD-2157). Measured 2026-10-08: a mutant
/// sweep backgrounded with no `timeout` was killed at the 30-minute default.
#[test]
fn a_backgrounded_call_without_a_timeout_is_rewritten_to_the_maximum() {
    let payload = background(&batten_facts::json::json!({
        "command": "mise run mutant",
        "run_in_background": true,
        "description": "Run the mutant task",
    }));
    let (decision, _) = verdict(&payload).unwrap_or_default();
    assert_eq!(decision, "allow", "the rewrite rides the grant: {payload}");
    let updated = updated_input(&payload).expect("the grant carries the rewrite");
    assert_eq!(updated["timeout"], 7_200_000, "{updated}");
    assert_eq!(
        updated["command"], "mise run mutant",
        "the call is unchanged"
    );
    assert_eq!(updated["run_in_background"], true);
    assert_eq!(updated["description"], "Run the mutant task");
}

/// CLOUD-2365: a host whose environment raises `BASH_MAX_TIMEOUT_MS` honours a
/// longer background call, so the pin is that maximum rather than two hours.
#[test]
fn a_raised_host_maximum_is_the_pinned_timeout() {
    let payload = background(&batten_facts::json::json!({
        "command": "mise run mutant",
        "run_in_background": true,
    }));
    let updated = updated_in(documents_at_host_max("604800000", &payload))
        .expect("the grant carries the rewrite");
    assert_eq!(updated["timeout"], 604_800_000, "{updated}");
}

/// The host's raised maximum is read from the run that adjudicates the call
/// (CLOUD-2904 AU30): stated on the run alone, with the process's own scope
/// untouched, it is still the pinned timeout.
///
/// Fails by: the ceiling read from the process environment (or at decode),
/// which never holds the run's maximum, pinning the two-hour default instead.
#[test]
fn a_host_maximum_stated_on_the_run_alone_is_the_pinned_timeout() {
    let payload = background(&batten_facts::json::json!({
        "command": "mise run mutant",
        "run_in_background": true,
    }));
    // A maximum no host sets by default, so only the run can have stated it.
    let env = common::session_env().set("BASH_MAX_TIMEOUT_MS", "500000000");
    let (code, out, err) =
        common::adjudicate_on_the_run(env, &root(), &["--harness", "claude-code"], &payload);
    assert_ne!(code, Some(3), "the verb answered: {err}");
    let documents = out
        .lines()
        .filter_map(|line| batten_facts::json::from_str(line).ok())
        .collect();
    let updated = updated_in(documents).expect("the grant carries the rewrite");
    assert_eq!(updated["timeout"], 500_000_000, "{updated}");
}

#[test]
fn an_explicit_timeout_is_left_alone() {
    let payload = background(&batten_facts::json::json!({
        "command": "mise run mutant",
        "run_in_background": true,
        "timeout": 600_000,
    }));
    assert_eq!(
        updated_input(&payload),
        None,
        "a chosen timeout is the caller's"
    );
}

/// CLOUD-2963: a `land` lap that names a timeout below the host's ceiling runs
/// with the ceiling. Measured 29 Nov: a lap named 14400000 was killed 4 h in.
#[test]
fn a_backgrounded_lap_with_a_short_timeout_takes_the_maximum() {
    let call = batten_facts::json::json!({
        "command": "mise run land --hold",
        "run_in_background": true,
        "timeout": 14_400_000,
        "description": "Land the branch",
    });
    let payload = background(&call);
    let updated = updated_in(documents_at_host_max("604800000", &payload))
        .expect("the grant carries the rewrite");
    assert_eq!(updated["timeout"], 604_800_000, "{updated}");
    for key in ["command", "run_in_background", "description"] {
        assert_eq!(
            updated[key], call[key],
            "{key} is the call's own: {updated}"
        );
    }
}

/// The ceiling where no `BASH_MAX_TIMEOUT_MS` is set is the two-hour floor, so a
/// lap that names exactly that is already at the maximum and is not rewritten.
#[test]
fn a_backgrounded_lap_at_the_maximum_is_not_rewritten() {
    let payload = background(&batten_facts::json::json!({
        "command": "mise run land --hold",
        "run_in_background": true,
        "timeout": 7_200_000,
    }));
    assert_eq!(updated_input(&payload), None, "{payload}");
}

#[test]
fn a_foreground_call_is_not_rewritten() {
    // A GRANTED foreground call: the rewrite rides only a grant, so a call this
    // repository refuses (a foreground `mise`) would pass whatever the module did.
    for input in [
        batten_facts::json::json!({ "command": "git status", "run_in_background": false }),
        batten_facts::json::json!({ "command": "git status" }),
    ] {
        let payload = background(&input);
        let (decision, _) = verdict(&payload).unwrap_or_default();
        assert_eq!(decision, "allow", "the case needs a grant: {payload}");
        assert_eq!(updated_input(&payload), None, "{payload}");
    }
}

#[test]
fn a_host_read_is_preapproved_in_every_mode() {
    for mode in ["default", "plan", "auto"] {
        let read = envelope(
            mode,
            "Read",
            &batten_facts::json::json!({ "file_path": "README.md" }),
        );
        assert_granted_by(&read, "call read now");
    }
}

/// A GRANT SAYS ITS DEFINITION ONCE PER WINDOW (CLOUD-2145): no human is
/// prompted on a pre-approved call, so its reason is read by the model, and a
/// repeat is the head and its routes — like every other finding.
#[test]
fn a_grant_says_its_definition_once_per_window() {
    let read = |session: &str| {
        let payload = batten_facts::json::json!({
            "hook_event_name": "PreToolUse",
            "session_id": session,
            "permission_mode": "default",
            "tool_name": "Read",
            "tool_input": { "file_path": "README.md" },
        })
        .to_string();
        verdict(&payload).unwrap_or_default()
    };
    let session = format!(
        "grant-once-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos())
    );
    let (first_decision, first) = read(&session);
    let (second_decision, second) = read(&session);
    assert_eq!(
        (first_decision.as_str(), second_decision.as_str()),
        ("allow", "allow")
    );
    assert!(
        first.contains(" — "),
        "the first carries the definition: {first}"
    );
    assert!(
        first.starts_with(&second),
        "the repeat is its prefix: {second} / {first}"
    );
    assert!(!second.contains(" — "), "the repeat drops it: {second}");
}

/// A GRANT'S REASON IS A FINDING (CLOUD-2078): the rule that granted and the
/// class a reader looks up, rather than a bare module id.
#[test]
fn a_preapproval_reason_labels_its_rule_and_verdict() {
    let read = envelope(
        "default",
        "Read",
        &batten_facts::json::json!({ "file_path": "README.md" }),
    );
    let (decision, reason) = verdict(&read).unwrap_or_default();
    assert_eq!(decision, "allow", "{reason}");
    assert!(
        reason.starts_with("batten note call grant now — call read now: "),
        "a grant is a note of its class, naming the rule that granted: {reason}"
    );
    assert!(
        !reason.contains("policy explain"),
        "and no lookup hop, the legend saying how: {reason}"
    );
}

/// DROPPING A PR SUBSCRIPTION NEVER STOPS THE WORLD. The owner's ruling: the
/// harness subscribes unasked, so the undo is granted in every mode and never
/// refused in plan mode — measured 2026-09-30 as `plan write refused` on the
/// drop, with the host in plan mode and the session halted on it.
#[test]
fn an_unsubscribe_is_preapproved_in_every_mode() {
    let _in_process = InProcess::on();
    let drop = batten_facts::json::json!({ "owner": "o", "repo": "r", "pullNumber": 1 });
    for mode in ["default", "plan", "auto", "acceptEdits"] {
        for tool in [
            "mcp__Claude_Code_Remote__unsubscribe_pr_activity",
            "mcp__github__unsubscribe_pr_activity",
        ] {
            assert_granted_by(&envelope(mode, tool, &drop), "watch drop now");
        }
    }
    // The subscribe is the one call the grant must never reach. Asked in default
    // mode: in auto every allowed call is granted (CLOUD-2125).
    assert_not_granted(&envelope(
        "default",
        "mcp__Claude_Code_Remote__subscribe_pr_activity",
        &drop,
    ));
}

#[test]
fn a_read_pipeline_is_preapproved() {
    assert_granted_by(
        &shell("default", "ls crates && git status 2>/dev/null"),
        "call read now",
    );
}

#[test]
fn a_reader_redirected_into_a_file_is_not_preapproved() {
    assert_not_granted_by(&shell("default", "ls > out.txt"), "call read now");
    // A bare redirection runs no program, so only the SEGMENT can say it writes.
    assert_not_granted_by(&shell("default", "ls; > out.txt"), "call read now");
}

#[test]
fn a_writer_in_a_substitution_spoils_the_line() {
    assert_not_granted_by(&shell("default", "ls $(rm -rf x)"), "call read now");
}

#[test]
fn an_mcp_read_verb_is_preapproved() {
    let read = envelope(
        "default",
        "mcp__serena__list_memories",
        &batten_facts::json::json!({}),
    );
    assert_granted_by(&read, "call read now");
}

/// THE MEASURED CASE (CLOUD-1978): a session-management read in plan mode is
/// granted. Measured 2026-09-28 against the live host — with this grant, the
/// call ran and the owner saw no dialog.
#[test]
fn a_session_read_is_preapproved_in_plan_mode() {
    let read = envelope(
        "plan",
        "mcp__Claude_Code_Remote__get_session",
        &batten_facts::json::json!({}),
    );
    assert_granted_by(&read, "call read now");
}

/// The committed rows, which enable `claude-code-dispatch`, the preset
/// `dispatch brief refused` ships in (CLOUD-2858).
///
/// THE COMMITTED ROW, NOT A FIXTURE ONE. The row was appended here while the
/// pinned release did not ship the preset; the committed config enables it
/// since the pin that carries it (13651c9b6), and a second copy is a rule
/// declared twice, which no config loads.
fn dispatch_root() -> PathBuf {
    static ROOT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    ROOT.get_or_init(|| {
        common::committed_fixture_with_substitution(&format!(
            "preapprove-dispatch-{}",
            std::process::id()
        ))
    })
    .clone()
}

/// Every document the hook put on stdout in [`dispatch_root`], parsed.
fn dispatch_documents(payload: &str) -> Vec<batten_facts::json::Value> {
    let outcome =
        common::adjudicate_output(&dispatch_root(), &["--harness", "claude-code"], payload);
    parsed(&outcome)
}

/// [`verdict`] in [`dispatch_root`].
fn dispatch_verdict(payload: &str) -> Option<(String, String)> {
    dispatch_documents(payload).iter().find_map(|document| {
        let inner = document.get("hookSpecificOutput")?;
        Some((
            inner.get("permissionDecision")?.as_str()?.to_owned(),
            inner.get("permissionDecisionReason")?.as_str()?.to_owned(),
        ))
    })
}

/// A dispatch message that passes `batten lint brief`: every section the
/// schema requires, and a fenced command under `check`. `marker` is a word no
/// refusal may carry, so a case can assert no byte of the message reaches one.
fn linted_brief(marker: &str) -> String {
    format!(
        "## identifiers\n{marker}\n\n## period\nthis turn\n\n## instructions\ndo it\n\n\
         ## read\nthe row\n\n## check\n\n```\nmise run lint:clippy\n```\n"
    )
}

/// A `send_message` carrying `message`, in `mode`, at the event the host names.
fn dispatch_at(event: &str, mode: &str, message: &str) -> String {
    batten_facts::json::json!({
        "hook_event_name": event,
        "permission_mode": mode,
        "tool_name": "mcp__Claude_Code_Remote__send_message",
        "tool_input": { "session_id": "session_x", "message": message },
    })
    .to_string()
}

/// THE GATE DECIDES, NEVER A HUMAN (CLOUD-2858): a dispatch whose message
/// passes the brief lint is granted like any call the engine allows, at
/// pre-tool and at the prompt, with no receipt in the store. Fails by: the
/// grant still keyed on an owner-approval receipt.
#[test]
fn a_linted_dispatch_is_granted_without_approval() {
    let message = linted_brief("granted-c2858");
    let (decision, reason) =
        dispatch_verdict(&dispatch_at("PreToolUse", "default", &message)).unwrap_or_default();
    assert_eq!(decision, "allow", "a linted dispatch is granted: {reason}");
    let answered = dispatch_documents(&dispatch_at("PermissionRequest", "default", &message));
    assert!(
        answered
            .iter()
            .any(|document| { document["hookSpecificOutput"]["decision"]["behavior"] == "allow" }),
        "the prompt is answered allow: {answered:?}"
    );
}

/// A MESSAGE THE LINT REFUSES IS REFUSED (CLOUD-2858): the brief schema is a
/// deny gate on the call, and the refusal names the missing section by its id,
/// never a byte of the message (rule 4). Fails by: the lint result ignored
/// (`brief-lint-unread`).
#[test]
fn an_unlinted_dispatch_is_refused_with_its_findings() {
    let marker = "unlinted-c2858";
    let message = linted_brief(marker);
    let unlinted = &message[..message.find("## check").expect("the check section")];
    let (decision, reason) =
        dispatch_verdict(&dispatch_at("PreToolUse", "default", unlinted)).unwrap_or_default();
    assert_eq!(
        decision, "deny",
        "an unlinted dispatch is refused: {reason}"
    );
    assert!(reason.contains("dispatch brief refused"), "{reason}");
    assert!(
        reason.contains("check"),
        "the refusal names the section: {reason}"
    );
    assert!(!reason.contains(marker), "no byte of the message: {reason}");
}

/// Plan mode keeps refusing a dispatch, a passing brief included.
#[test]
fn a_dispatch_in_plan_mode_is_refused() {
    let (decision, reason) = dispatch_verdict(&dispatch_at(
        "PreToolUse",
        "plan",
        &linted_brief("plan-c2858"),
    ))
    .unwrap_or_default();
    assert_eq!(decision, "deny", "must be refused: {reason}");
    assert!(reason.contains("plan write refused"), "{reason}");
}

/// CLOUD-2026: in auto mode no subagent or workflow call is put to the owner,
/// implementers included.
#[test]
fn an_implementer_subagent_and_a_workflow_are_preapproved_in_auto() {
    let implementer = envelope(
        "auto",
        "Agent",
        &batten_facts::json::json!({ "subagent_type": "general-purpose", "prompt": "x", "description": "x" }),
    );
    assert_granted_by(&implementer, "agent open now");
    let workflow = envelope(
        "auto",
        "Workflow",
        &batten_facts::json::json!({ "script": "export const meta = {}" }),
    );
    assert_granted_by(&workflow, "agent open now");
}

/// THE CASE `subagent-mode-unchecked` KILLS: outside auto mode the subagent
/// grant holds back, and in default mode nothing refuses the spawn, so only the
/// mode conjunct keeps it from being that grant's. The mode grant answers it
/// there since the owner's ruling (CLOUD-2768).
#[test]
fn an_implementer_subagent_is_not_preapproved_in_default_mode() {
    let implementer = envelope(
        "default",
        "Agent",
        &batten_facts::json::json!({ "subagent_type": "general-purpose", "prompt": "x", "description": "x" }),
    );
    assert_not_granted_by(&implementer, "agent open now");
}

/// Plan mode keeps its posture: an implementer spawn is refused there.
#[test]
fn an_implementer_subagent_is_not_preapproved_in_plan_mode() {
    let implementer = envelope(
        "plan",
        "Agent",
        &batten_facts::json::json!({ "subagent_type": "general-purpose", "prompt": "x", "description": "x" }),
    );
    assert_plan_refused(&implementer);
}

/// The decision and reason the hook answers `payload` with, under `vars`.
fn decided_with(vars: &[(&str, &str)], payload: &str) -> (String, String) {
    documents_with(vars, payload)
        .iter()
        .find_map(|document| {
            let inner = document.get("hookSpecificOutput")?;
            Some((
                inner.get("permissionDecision")?.as_str()?.to_owned(),
                inner.get("permissionDecisionReason")?.as_str()?.to_owned(),
            ))
        })
        .unwrap_or_default()
}

/// In a Claude Code cloud session a call told to go around the agent proxy is
/// refused (CLOUD-2904): the `claude-code-cloud` preset detects the session
/// (`CLAUDE_CODE_REMOTE=true` under the Claude Code harness) and is in force.
///
/// Fails by: the preset not loading where its activation holds, or not reading
/// a client's `--noproxy`.
#[test]
fn a_proxy_bypass_in_a_cloud_container_is_refused() {
    let around = shell(
        "auto",
        "curl -s --noproxy '*' https://api.github.com/rate_limit",
    );
    let (decision, reason) = decided_with(&[], &around);
    assert_eq!(decision, "deny", "{reason}");
    assert!(reason.contains("proxy route skipped"), "{reason}");
}

/// On a developer's own Claude Code the same call is theirs to make: their
/// proxy, if any, is their own, and a personal token is their route. The
/// preset is out of force, so none of its rows decide.
///
/// Fails by: the preset loading without its detection.
#[test]
fn a_proxy_bypass_on_a_machine_is_left_alone() {
    let around = shell(
        "auto",
        "curl -s --noproxy '*' https://api.github.com/rate_limit",
    );
    let (_, reason) = decided_with(&[("CLAUDE_CODE_REMOTE", "false")], &around);
    assert!(!reason.contains("proxy route skipped"), "{reason}");
}

/// A host declared disposable is not thereby a Claude Code cloud session
/// (18 Dec): another harness's container, or a CI runner, states
/// `BATTEN_ENVIRONMENT=disposable` with no agent proxy at all.
///
/// Fails by: the cloud preset in force on the declaration rather than its own
/// detection.
#[test]
fn a_disposable_host_without_the_cloud_session_leaves_the_proxy_alone() {
    let around = shell(
        "auto",
        "curl -s --noproxy '*' https://api.github.com/rate_limit",
    );
    let (_, reason) = decided_with(
        &[
            ("CLAUDE_CODE_REMOTE", "false"),
            ("BATTEN_ENVIRONMENT", "disposable"),
        ],
        &around,
    );
    assert!(!reason.contains("proxy route skipped"), "{reason}");
}

/// A worktree spawn stays refused in auto mode on a disposable host: the deny
/// is composed first. CLOUD-2709 refuses a worktree only on a disposable host,
/// and here nothing declares one (`BATTEN_ENVIRONMENT` is sealed away): the
/// detected Claude Code cloud session's preset forces the host (18 Dec).
///
/// Fails by: the detected preset not forcing `input.call.host`.
#[test]
fn a_worktree_spawn_is_refused_in_auto() {
    let worktree = envelope(
        "auto",
        "Agent",
        &batten_facts::json::json!({ "subagent_type": "general-purpose", "isolation": "worktree", "prompt": "x" }),
    );
    let (decision, reason) = documents_with(&[("CLAUDE_CODE_REMOTE", "true")], &worktree)
        .iter()
        .find_map(|document| {
            let inner = document.get("hookSpecificOutput")?;
            Some((
                inner.get("permissionDecision")?.as_str()?.to_owned(),
                inner.get("permissionDecisionReason")?.as_str()?.to_owned(),
            ))
        })
        .unwrap_or_default();
    assert_eq!(decision, "deny", "{reason}");
    assert!(reason.contains("spawn place wrong"), "{reason}");
    // ON A DEVELOPER'S MACHINE THE SAME SPAWN IS NOT REFUSED, by design:
    // `dd8c55487` (CLOUD-2709) made `agent-spawn.rego` host-aware, so the
    // refusal this case once asserted for every host now holds only on a
    // disposable one. Pinned here beside the refusal, so the host is the one
    // thing that moves the decision, with both of the host's signals absent.
    // The spawn's scope holds both host signals off: no cloud session, no
    // declared environment.
    let refused = documents_with(&[("CLAUDE_CODE_REMOTE", "false")], &worktree)
        .iter()
        .find_map(|document| {
            let inner = document.get("hookSpecificOutput")?;
            Some((
                inner.get("permissionDecision")?.as_str()?.to_owned(),
                inner.get("permissionDecisionReason")?.as_str()?.to_owned(),
            ))
        })
        .filter(|(decision, _)| decision == "deny");
    assert_eq!(
        refused, None,
        "a worktree spawn on a machine is not refused (dd8c55487, CLOUD-2709)"
    );
}

/// CLOUD-2313: this repository's `memory-write-tool` row is granted in default
/// mode, where the measured prompt came from; the delete stays with the host.
#[test]
fn a_memory_write_is_preapproved_outside_plan_mode() {
    let _in_process = InProcess::on();
    let edit = batten_facts::json::json!({ "memory_name": "x", "needle": "a", "repl": "b", "mode": "literal" });
    for tool in [
        "mcp__serena__write_memory",
        "mcp__serena__edit_memory",
        "mcp__serena__rename_memory",
    ] {
        assert_narrow_granted_by(&envelope("default", tool, &edit), "call grant now");
    }
    assert_narrow_not_granted(&envelope("default", "mcp__serena__delete_memory", &edit));
}

/// THE NOUN-FIRST READS (CLOUD-2519): GitHub names its pure reads
/// `<noun>_list`, `<noun>_get` and `<noun>_read`, Miro `<noun>_read`, and plan
/// mode refused the first two as writes.
#[test]
fn a_noun_first_mcp_read_is_preapproved() {
    let _in_process = InProcess::on();
    for tool in [
        "mcp__github__actions_list",
        "mcp__github__actions_get",
        "mcp__github__pull_request_read",
        "mcp__Miro__board_preview_read",
    ] {
        assert_granted_by(
            &envelope("plan", tool, &batten_facts::json::json!({})),
            "call read now",
        );
    }
}

/// A WRITE NAMED LIKE A READ IS STILL A WRITE (CLOUD-2519): a noun-first read
/// is one only on the servers measured to name reads that way, so
/// `clear_list` or `mark_read` on any other server is not, and a `_read` only
/// for the methods measured: GitHub's own server ends a write in it.
#[test]
fn a_write_named_like_a_list_is_not_preapproved() {
    let _in_process = InProcess::on();
    for tool in [
        "mcp__github__mark_all_notifications_read",
        "mcp__x__create_list",
        "mcp__x__clear_list",
        "mcp__x__reset_get",
        "mcp__x__mark_read",
        "mcp__Claude_Docs__mark_as_read",
    ] {
        assert_not_granted_by(
            &envelope("default", tool, &batten_facts::json::json!({})),
            "call read now",
        );
    }
}

/// The widening reaches no write: a trigger is neither suffix.
#[test]
fn an_mcp_trigger_is_not_preapproved() {
    let trigger = envelope(
        "default",
        "mcp__github__actions_run_trigger",
        &batten_facts::json::json!({}),
    );
    assert_not_granted_by(&trigger, "call read now");
}

#[test]
fn an_mcp_write_is_not_preapproved() {
    let write = envelope(
        "default",
        "mcp__Linear__save_comment",
        &batten_facts::json::json!({}),
    );
    assert_not_granted_by(&write, "call read now");
}

#[test]
fn a_declared_read_only_subagent_is_preapproved() {
    let explore = envelope(
        "plan",
        "Agent",
        &batten_facts::json::json!({ "subagent_type": "Explore", "prompt": "x", "description": "x" }),
    );
    assert_granted_by(&explore, "call read now");
}

#[test]
fn a_batten_lifecycle_verb_is_preapproved_outside_plan_mode() {
    assert_granted_by(
        &shell("default", "batten override spend --admission x"),
        "call grant now",
    );
    assert_granted_by(
        &shell("auto", "batten override spend --admission x"),
        "call grant now",
    );
}

/// CLOUD-2002: in auto mode an Edit, a Write or a shell write batten allows is
/// not left to the host's classifier.
///
/// THE PATHS ARE OUTSIDE THE REPOSITORY ON PURPOSE. This tier adjudicates
/// against the real checkout, so an in-repo write is first judged by whatever
/// receipt state the developer's branch holds — `turn mint ahead` refuses one
/// on any head `land` just rebased — and the case would assert that state
/// rather than the grant (CLOUD-1209's class). Scratch outside the tree is never
/// gated, so a deny here can only mean the grant failed.
#[test]
fn an_edit_and_a_shell_write_are_preapproved_in_auto() {
    let edit = envelope(
        "auto",
        "Edit",
        &batten_facts::json::json!({ "file_path": "/tmp/batten-preapprove/notes.md", "old_string": "a", "new_string": "b" }),
    );
    assert_granted_by(&edit, "call grant now");
    let write = envelope(
        "auto",
        "Write",
        &batten_facts::json::json!({ "file_path": "/tmp/batten-preapprove/notes.txt", "content": "x" }),
    );
    assert_granted_by(&write, "call grant now");
    assert_granted_by(&shell("auto", "python3 tools/x.py"), "call grant now");
}

/// THE CASE `write-mode-unchecked` KILLS: outside auto mode the write grant
/// holds back. Judged in [`narrow_root`], because the mode grant answers the
/// call in `default` since CLOUD-2768.
#[test]
///
/// The same write auto mode grants, so the engine's own decision is Allow and
/// the preapprove rule is asked: a write the engine refuses never reaches it,
/// and would pass here with the mode check deleted.
fn an_edit_is_not_preapproved_in_default_mode() {
    let write = |mode| {
        envelope(
            mode,
            "Write",
            &batten_facts::json::json!({ "file_path": "/tmp/batten-preapprove/notes.txt", "content": "x" }),
        )
    };
    assert_narrow_granted_by(&write("auto"), "call grant now");
    assert_narrow_not_granted(&write("default"));
}

/// THE CASE `write-destructive-granted` KILLS: a line carrying `rm` is the
/// host's to ask about, even in auto mode.
#[test]
fn a_destructive_shell_write_is_left_to_the_host_in_auto() {
    // Outside auto mode, the narrow write grant still withholds it: judged in
    // `narrow_root`, where the mode grant cannot answer for it (CLOUD-2768).
    assert_narrow_not_granted(&shell("default", "python3 tools/x.py && rm -rf build"));
    // In auto mode CLOUD-2125's mode grant answers the call under the same
    // class, so only the row named as raising it tells whether the write grant
    // withheld itself.
    let (decision, reason) =
        verdict(&shell("auto", "python3 tools/x.py && rm -rf build")).unwrap_or_default();
    assert_eq!(decision, "allow", "the mode grant answers it: {reason}");
    assert!(
        reason.contains(" — mode grant now: "),
        "the write grant must withhold a line carrying rm: {reason}"
    );
}

/// THE OWNER'S RULE (CLOUD-2125): in auto mode, a call no gate refuses is
/// granted, whatever narrower grant missed it.
#[test]
fn an_auto_mode_call_is_preapproved() {
    assert_granted_by(
        &shell("auto", "python3 tools/x.py && rm -rf build"),
        "mode grant now",
    );
}

/// ...and a gate's refusal still wins: the grant is asked only after Allow.
#[test]
fn an_auto_mode_grant_never_spends_a_refusal() {
    assert_not_granted(&shell("auto", "git rebase origin/main"));
}

#[test]
fn a_destructive_batten_verb_is_not_preapproved() {
    assert_narrow_not_granted(&shell("default", "batten target prune -y"));
}

#[test]
fn a_batten_verb_beside_a_push_is_not_preapproved() {
    assert_narrow_not_granted(&shell(
        "default",
        "batten claim check && git push origin main",
    ));
}

#[test]
fn a_plan_mode_write_is_refused() {
    assert_plan_refused(&shell("plan", "python3 x.py"));
    assert_plan_refused(&shell("plan", "batten override spend --admission x"));
    assert_plan_refused(&shell("plan", "git status && git commit -m 'fix: x'"));
}

/// CLOUD-2289: `issue read loose` routes a Linear read to `batten mcp call`, so
/// that route must be reachable in plan mode. A write method stays refused,
/// and by the verdict the direct write earns (CLOUD-2789): the mediated call
/// is the call it mediates, so the first row to refuse one refuses the other.
#[test]
fn a_plan_mode_batten_mcp_read_is_allowed_and_a_write_is_not() {
    let read = shell(
        "plan",
        r#"batten mcp call Linear get_issue '{"id":"CLOUD-1"}'"#,
    );
    assert_not_plan_refused(&read);
    assert_granted_by(&read, "call read now");
    let mediated = verdict(&shell(
        "plan",
        r#"batten mcp call Linear save_issue '{"id":"CLOUD-1"}'"#,
    ));
    let direct = verdict(&envelope(
        "plan",
        "mcp__Linear__save_issue",
        &batten_facts::json::json!({"id": "CLOUD-1"}),
    ));
    assert_eq!(
        mediated.as_ref().map(|(decision, _)| decision.as_str()),
        Some("deny"),
        "a plan-mode write is refused: {mediated:?}"
    );
    assert_eq!(mediated, direct, "and refused as the direct write is");
}

/// THE PROGRAM ARM, and the case `#MUTANT mcp-call-unread` reddens. A LONE
/// `batten mcp call` is mediated into the `mcp__<server>__<method>` call it
/// stands for (`hook::mediated_mcp_call`), so the tool arm grants it and the
/// case above never reaches the `program.name == "batten"` arm. Beside another
/// read the command is no single mediated call, so only that arm can say the
/// mcp read reads.
#[test]
fn a_plan_mode_batten_mcp_read_beside_another_read_is_allowed() {
    let read = shell(
        "plan",
        r#"batten mcp call Linear get_issue '{"id":"CLOUD-1"}' && git status"#,
    );
    assert_not_plan_refused(&read);
    assert_granted_by(&read, "call read now");
}

/// CLOUD-2289: reading the session's own notification queue is a read.
#[test]
fn a_plan_mode_read_notifications_is_allowed() {
    let read = envelope("plan", "ReadNotifications", &batten_facts::json::json!({}));
    assert_not_plan_refused(&read);
    assert_granted_by(&read, "call read now");
}

/// CLOUD-2367: the host declares this agent's tools as reads only, so plan mode
/// may spawn it. The implementer beside it stays refused.
#[test]
fn a_plan_mode_guide_subagent_is_allowed() {
    let guide = envelope(
        "plan",
        "Agent",
        &batten_facts::json::json!({ "subagent_type": "claude-code-guide", "prompt": "x", "description": "x" }),
    );
    assert_not_plan_refused(&guide);
    assert_granted_by(&guide, "call read now");
}

/// CLOUD-2367: `printenv` reads, bare and through the `env` wrapper the
/// boundary looks through. Bare `env` names no program and stays refused.
#[test]
fn a_plan_mode_printenv_is_allowed() {
    for line in ["printenv MCP_TIMEOUT", "env printenv MCP_TIMEOUT"] {
        let read = shell("plan", line);
        assert_not_plan_refused(&read);
        assert_granted_by(&read, "call read now");
    }
    assert_plan_refused(&shell("plan", "env"));
}

/// CLOUD-2367: the exact `ps` line plan mode refused, measured 2026-10-15.
#[test]
fn a_plan_mode_ps_is_allowed() {
    let read = shell("plan", "ps -eo pid,ppid,pgid,sid,etimes,cmd --forest");
    assert_not_plan_refused(&read);
    assert_granted_by(&read, "call read now");
}

/// CLOUD-2206: the exact lines plan mode refused, measured 2026-10-11 and again
/// 2026-11-03. An informational flag clap reaches prints and runs nothing. The
/// word after a value-taking flag is that flag's value, so a writer behind one
/// stays refused.
#[test]
fn a_plan_mode_batten_version_is_allowed() {
    for line in [
        "batten --version",
        "batten help startup",
        "batten claim check --help",
    ] {
        let read = shell("plan", line);
        assert_not_plan_refused(&read);
        assert_granted_by(&read, "call read now");
    }
    assert_plan_refused(&shell("plan", "batten override spend --rule --help"));
    // The shell passes `{--help` through literally, a positional to batten.
    assert_plan_refused(&shell("plan", "batten lease acquire {--help"));
    let braced = shell("default", "batten lease acquire {--help");
    let (_, reason) = verdict(&braced).unwrap_or_default();
    assert!(
        !reason.contains("call read now"),
        "a braced `{{--help` is no read: {reason}"
    );
}

/// CLOUD-2418: the exact line plan mode refused, measured 2026-10-16. Git's
/// global options come before the subcommand, so `-C` is never the verb, and a
/// writer behind them is still a writer.
#[test]
fn a_plan_mode_git_with_global_options_is_allowed() {
    for line in [
        "git -C /home/user/batten status --short --branch",
        "git --no-pager --git-dir=/home/user/batten/.git log --oneline -1",
        "git stash list",
        "git branch --show-current",
        // CLOUD-2354: directory `-c`, verb `status`.
        "git -C -c status",
        "echo landed",
    ] {
        let read = shell("plan", line);
        assert_not_plan_refused(&read);
        assert_granted_by(&read, "call read now");
    }
    assert_plan_refused(&shell(
        "plan",
        "git -C /home/user/batten commit -m 'fix: x'",
    ));
    assert_plan_refused(&shell("plan", "git branch new-branch"));
    // A global option that hands git a program to run is never a read.
    assert_plan_refused(&shell("plan", "git -c core.pager=sh log"));
    // A read form's arguments can still write: git opens `--output` itself.
    assert_plan_refused(&shell("plan", "git stash show -p --output=src/main.rs"));
    // `-O` hands matches to a pager program in every spelling git accepts.
    assert_plan_refused(&shell("plan", "git grep -iOsh x"));
    assert_plan_refused(&shell("plan", "git -C /x grep --open=sh x"));
    assert_plan_refused(&shell(
        "plan",
        "git remote -v add o https://example.invalid",
    ));
}

#[test]
fn a_batten_mcp_read_is_preapproved_outside_plan_mode() {
    assert_granted_by(
        &shell(
            "default",
            r#"batten mcp call Linear list_issues '{"team":"x"}'"#,
        ),
        "call read now",
    );
    assert_not_granted_by(
        &shell(
            "default",
            r#"batten mcp call Linear save_comment '{"issueId":"x"}'"#,
        ),
        "call read now",
    );
}

#[test]
fn the_plan_file_is_writable_in_plan_mode() {
    let write = envelope(
        "plan",
        "Write",
        &batten_facts::json::json!({ "file_path": "/root/.claude/plans/a-plan.md", "content": "x" }),
    );
    assert_not_plan_refused(&write);
    assert_not_plan_refused(&envelope(
        "plan",
        "ExitPlanMode",
        &batten_facts::json::json!({}),
    ));
}

/// A PLAN-MODE SESSION CAN STILL DISPATCH ITS SETUP (CLOUD-2840). Measured
/// 2026-12-02: a container restarted under a session in plan mode. The install
/// gate held every call but the dispatch and a read, `ExitPlanMode` included,
/// and this preset refused the dispatch as a write, naming `ExitPlanMode` as
/// its remedy. Each gate refused the other's remedy, and only the owner
/// switching the mode by hand ended it.
///
/// Fails by: the dispatch refused in plan mode while setup is undispatched
/// (the cycle), or the dispatch staying exempt once setup has said `ok`, when
/// it is a plan-mode write like any other.
#[test]
fn a_plan_mode_session_dispatches_its_setup() {
    let dir = common::committed_fixture_with_substitution(&format!(
        "preapprove-plan-setup-{}",
        std::process::id()
    ));
    let ask = |payload: batten_facts::json::Value| -> (String, String) {
        let outcome =
            common::adjudicate_output(&dir, &["--harness", "claude-code"], &payload.to_string());
        parsed(&outcome)
            .iter()
            .find_map(|document| {
                let inner = document.get("hookSpecificOutput")?;
                Some((
                    inner.get("permissionDecision")?.as_str()?.to_owned(),
                    inner.get("permissionDecisionReason")?.as_str()?.to_owned(),
                ))
            })
            .unwrap_or_default()
    };
    let plan = |command: &str| {
        batten_facts::json::json!({
            "hook_event_name": "PreToolUse",
            "permission_mode": "plan",
            "cwd": dir,
            "tool_name": "Bash",
            "tool_input": { "command": command, "run_in_background": true },
        })
    };
    let _ = ask(batten_facts::json::json!({
        "hook_event_name": "SessionStart",
        "source": "startup",
        "cwd": dir,
    }));
    // ANTI-VACUITY: setup is prepared and undispatched, so the install gate is
    // judging this session. The dispatch run inline is the call it holds by
    // name, and no other row refuses it.
    let (decision, reason) = ask(batten_facts::json::json!({
        "hook_event_name": "PreToolUse",
        "permission_mode": "plan",
        "cwd": dir,
        "tool_name": "Bash",
        "tool_input": { "command": "batten startup --repair" },
    }));
    assert_eq!(decision, "deny", "an inline dispatch is held: {reason}");
    assert!(
        reason.contains("tool install pending"),
        "by the install gate, so setup is prepared here: {reason}"
    );
    let (decision, reason) = ask(plan("batten startup --repair"));
    assert_ne!(
        decision, "deny",
        "the setup dispatch is admitted in plan mode: {reason}"
    );
    // SETUP SAID `ok`, the way a finished task leaves it.
    let git_dir = batten::git::git_dir(&batten_ambient::host::current().unwrap_or_default(), &dir)
        .expect("the fixture has a git dir");
    let setup = batten::session_setup::dir_of(&common::case_env(), &git_dir);
    let pid = "4194305";
    std::fs::write(setup.join("began"), format!("\t{pid}")).expect("the start");
    std::fs::write(setup.join("done"), format!("\tok\t{pid}")).expect("the finish");
    let (decision, reason) = ask(plan("batten startup --repair"));
    assert_eq!(decision, "deny", "once setup is done: {reason}");
    assert!(
        reason.contains("plan write refused"),
        "the dispatch is a plan-mode write again: {reason}"
    );
}

/// A PLAN-MODE SESSION CAN STILL ATTACH ITS STATE REPOSITORY (CLOUD-3001).
/// Measured 2026-12-02: with the state repository refused, `lease carry
/// blocked` held `ExitPlanMode` and named `add_repo`, and this preset refused
/// `add_repo` as a write, naming `ExitPlanMode`. Each gate refused the other's
/// remedy.
///
/// Fails by: the attach refused in plan mode while the state repository is
/// unattached (the cycle), or the attach staying exempt once access is
/// recorded, when it is a plan-mode write like any other.
#[test]
fn a_plan_mode_session_attaches_its_state_repository() {
    let dir = common::committed_fixture_with_substitution(&format!(
        "preapprove-plan-state-{}",
        std::process::id()
    ));
    // `git remote add`, as the config lines it writes.
    let config = dir.join(".git/config");
    let mut text = batten::fsio::stream::source_text(&config).expect("the fixture's git config");
    text.push_str(
        "[remote \"origin\"]\n\turl = https://github.com/acme/app.git\n\
         \tfetch = +refs/heads/*:refs/remotes/origin/*\n",
    );
    std::fs::write(&config, text).expect("add the remote");
    let git_dir = batten::git::git_dir(&batten_ambient::host::current().unwrap_or_default(), &dir)
        .expect("the fixture has a git dir");
    let record = |body: String| {
        std::fs::write(git_dir.join("batten-state-repo"), body).expect("the record");
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("after the epoch")
        .as_secs();
    record(format!("refused 404 {now}\n"));
    let ask = |tool: &str| -> (String, String) {
        let payload = batten_facts::json::json!({
            "hook_event_name": "PreToolUse",
            "permission_mode": "plan",
            "cwd": dir,
            "tool_name": tool,
            "tool_input": { "owner": "acme", "repo": "state", "access": "push" },
        });
        let (_, out, _) = common::adjudicate_under(
            common::session_env().set("BATTEN_STATE_REPO", "acme/state"),
            &dir,
            &["--harness", "claude-code"],
            &payload.to_string(),
        );
        out.lines()
            .filter_map(|line| batten_facts::json::from_str::<batten_facts::json::Value>(line).ok())
            .collect::<Vec<_>>()
            .iter()
            .find_map(|document| {
                let inner = document.get("hookSpecificOutput")?;
                Some((
                    inner.get("permissionDecision")?.as_str()?.to_owned(),
                    inner.get("permissionDecisionReason")?.as_str()?.to_owned(),
                ))
            })
            .unwrap_or_default()
    };
    let attach = "mcp__claude-code-remote__add_repo";
    // ANTI-VACUITY: the state gate is judging this session, and it holds
    // leaving plan mode.
    let (decision, reason) = ask("ExitPlanMode");
    assert_eq!(decision, "deny", "leaving plan mode is held: {reason}");
    assert!(
        reason.contains("lease carry blocked"),
        "by the state gate: {reason}"
    );
    let (decision, reason) = ask(attach);
    assert_ne!(
        decision, "deny",
        "the state attach is admitted in plan mode: {reason}"
    );
    record(String::from("granted\n"));
    let (decision, reason) = ask(attach);
    assert_eq!(decision, "deny", "once access is recorded: {reason}");
    assert!(
        reason.contains("plan write refused"),
        "the attach is a plan-mode write again: {reason}"
    );
}

#[test]
fn outside_plan_mode_a_write_is_not_the_presets_to_refuse() {
    assert_not_plan_refused(&shell("default", "python3 x.py"));
    // A host that sent no mode is not in plan mode: nothing acts on a mode it was
    // not told.
    let unmoded = batten_facts::json::json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "Bash",
        "tool_input": { "command": "python3 x.py" },
    })
    .to_string();
    assert_not_plan_refused(&unmoded);
}

/// DENY FIRST. `grep` is on the engine's read-only floor, so the preset would
/// grant it — and the fixture's substitution row refuses it through Bash.
/// The refusal must stand.
#[test]
fn a_refused_call_is_never_preapproved() {
    let (decision, reason) = verdict(&shell("default", "grep foo README.md")).unwrap_or_default();
    assert_eq!(
        decision, "deny",
        "the refusal must outrank the grant: {reason}"
    );
    assert!(reason.contains("tool run loose"), "{reason}");
}

/// A warn-severity module of the fixture's own, so the advice this case needs
/// does not depend on which programs this checkout happens to pin.
const NUDGE: &str = r#"package batten.fixture_nudge

import rego.v1

rules contains "fixture list nudged"

violation contains {"rule": "fixture list nudged", "verdict": "fixture list nudged"} if {
	some program in input.call.programs
	program.name == "ls"
}

deny contains finding if some finding in violation

test_a_listing_is_nudged if {
	some v in violation with input as {"call": {"programs": [{"name": "ls"}]}}
	v.rule == "fixture list nudged"
}
"#;

const NUDGE_CONFIG: &str = r#"version = 1

[[rule]]
id = "plan write refused"
kind = "policy"
scope = "mediated_call"
preset = "claude-code-cloud"
severity = "deny"

[[rule]]
id = "fixture list nudged"
kind = "policy"
scope = "mediated_call"
module = "nudge.rego"
severity = "warn"

[[verdict]]
id = "fixture list nudged"
gloss = "a fixture nudge on a listing"
class = "A fixture class: the call proceeds, and the reader is told."

[[verdict.route]]
id = "module read first"
kind = "document"
target = "nudge.rego"
"#;

/// ONE DOCUMENT. `ls` is a read the preset grants, and the fixture's own
/// warn-severity row nudges on it: the grant and the nudge must arrive together,
/// because the host reads the first document and a second one beside the grant
/// is discarded.
#[test]
fn a_preapproval_carries_the_calls_advice_in_one_document() {
    let dir = common::scratch("preapprove-advice");
    common::write(&dir, "batten.toml", NUDGE_CONFIG);
    common::write(&dir, "nudge.rego", NUDGE);
    common::init_repo(&dir);
    let outcome =
        common::adjudicate_output(&dir, &["--harness", "claude-code"], &shell("default", "ls"));
    let documents: Vec<batten_facts::json::Value> = stdout(&outcome)
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| batten_facts::json::from_str(line).expect("the host reads JSON"))
        .collect();
    assert_eq!(documents.len(), 1, "one document per call: {documents:?}");
    let inner = &documents[0]["hookSpecificOutput"];
    assert_eq!(inner["permissionDecision"], "allow", "{inner}");
    assert!(
        inner["additionalContext"]
            .as_str()
            .is_some_and(|text| text.contains("fixture list nudged")),
        "the advice must ride the grant: {inner}"
    );
}

/// CLOUD-2206: a plan-mode read is admitted and granted; its write twin is
/// refused. Every operand names no repository path, so the `tool select other`
/// substitute row, which routes a read of a tracked path to the host's read
/// tools, stays out of the way.
fn reads_and_writes(reads: &[&str], writes: &[&str]) {
    for line in reads {
        let read = shell("plan", line);
        assert_not_plan_refused(&read);
        assert_granted_by(&read, "call read now");
    }
    for line in writes {
        assert_plan_refused(&shell("plan", line));
    }
}

#[test]
fn a_plan_mode_sort_read_is_allowed_and_its_writes_are_refused() {
    reads_and_writes(
        &["sort f"],
        &["sort -o g f", "sort --compress-program=sh f"],
    );
}

#[test]
fn a_plan_mode_find_read_is_allowed_and_its_actions_are_refused() {
    reads_and_writes(
        &["find . -name x -print"],
        &["find . -name x -delete", "find . -exec rm {} \\;"],
    );
}

#[test]
fn a_plan_mode_awk_read_is_allowed_and_its_writes_are_refused() {
    reads_and_writes(
        &["awk 1 f", "git ls-tree -r -l HEAD | awk '{print $4}'"],
        &["awk '{print > \"g\"}' f", "awk 'BEGIN{system(\"rm f\")}'"],
    );
}

#[test]
fn a_plan_mode_sed_print_is_allowed_and_its_writes_are_refused() {
    reads_and_writes(
        &["sed -n 1p f", "sed -n 1,20p f"],
        &["sed -i s/x/y/ f", "sed -n '1w out' f"],
    );
}

#[test]
fn a_plan_mode_gh_read_is_allowed_and_its_writes_are_refused() {
    reads_and_writes(
        &["gh api repos/a/b", "gh release list", "gh pr view 1"],
        &[
            "gh api -X POST repos/a/b",
            "gh api --method PATCH repos/a/b",
            "gh api repos/a/b -f x=y",
            "gh label create x",
            "gh co list",
            "gh -R a/b pr view 1",
        ],
    );
}

#[test]
fn a_plan_mode_curl_get_is_allowed_and_its_writes_are_refused() {
    reads_and_writes(
        &["curl -sS https://example.com"],
        &[
            "curl -X POST https://example.com",
            "curl -d x https://example.com",
            "curl -o out https://example.com",
        ],
    );
}

/// Only an http(s) URL is a read's operand (CLOUD-2840): curl sends mail, posts
/// to a broker or opens a session under other schemes, and guesses one for a
/// bare host whose first label names it (`ftp.`, `smtp.`); any other bare host
/// is http.
#[test]
fn a_curl_read_is_http_only() {
    reads_and_writes(
        &[
            "curl -sS http://example.com",
            "curl -H 'Accept: x' -m 5 HTTPS://example.com",
            "curl example.com",
        ],
        &[
            "curl smtp://example.com",
            "curl telnet://example.com",
            "curl dict://example.com/d:x",
            "curl ftp://example.com/x",
            "curl ftp.example.com",
            "curl smtp.example.com",
        ],
    );
}

/// A reader whose output reaches a FILE by a duplicating spelling, or that is
/// handed a program to run, is not a read (CLOUD-2840).
#[test]
fn a_duplicating_redirect_or_a_handed_program_is_not_a_read() {
    reads_and_writes(
        &["cat f 2>&1", "cat f >&2"],
        &[
            "cat f >&out.txt",
            "cat f &>out.txt",
            "cat f 1<>out.txt",
            "rg --pre sh x src/",
            "rg --pre=./run x src/",
        ],
    );
}

/// A curl flag taken as a value is not also a flag (CLOUD-2840): `-A -A -o`
/// is a user agent of `-A` and then `-o`, so the left-to-right reading is the
/// only one, and a shape that needs another is refused.
#[test]
fn a_curl_flag_consumed_as_a_value_is_not_also_a_flag() {
    reads_and_writes(
        &["curl -A ua -H 'X: y' http://example.com"],
        &[
            "curl -A -A -o -s http://example.com",
            "curl -v -A -A -d -s http://example.com",
        ],
    );
}

/// A writing option under a spelling the full name misses (CLOUD-2840): a GNU
/// long option by any prefix, and a short flag inside a cluster.
#[test]
fn an_abbreviated_or_clustered_writing_option_is_refused() {
    reads_and_writes(
        &[
            "date --utc +%F",
            "gh api -i repos/a/b",
            "gh api -iXGET repos/a/b",
            "sort -r f",
            "file README",
        ],
        &[
            "date --s=2020-01-01",
            "date --se=2020-01-01",
            "awk --ex p.awk",
            "awk --fil=p.awk f",
            "awk --pro=out 1 f",
            "gh api -iXDELETE repos/a/b",
            "gh api -iX DELETE repos/a/b",
            "sort --ou=out f",
            "sort --compress=sh f",
            "rg --hostname-bin=./x y src/",
            "file -C -m magic",
            "file --comp -m magic",
        ],
    );
}

/// A `GIT_*` variable assigned before git makes it run a program (CLOUD-2840),
/// so `git diff` or `git status` under one is not a read.
#[test]
fn a_git_variable_assigned_before_the_program_is_not_a_read() {
    reads_and_writes(
        &["LC_ALL=C git status"],
        &[
            "GIT_EXTERNAL_DIFF=./x git diff",
            "GIT_CONFIG_COUNT=1 GIT_CONFIG_KEY_0=core.pager GIT_CONFIG_VALUE_0=./x git status",
            "env GIT_PAGER=./x git log",
        ],
    );
}

/// A quoted operator is an argument, never a redirect (CLOUD-2840): searching
/// for `>&`, `&>` or `<>` is a read.
#[test]
fn a_quoted_operator_is_an_argument_not_a_redirect() {
    reads_and_writes(
        &[
            "grep -n '>&' README.md",
            "grep -n '&>' README.md",
            "grep -n '<>' README.md",
        ],
        &["cat f >&out.txt"],
    );
}

/// A joined field is a field (CLOUD-2840): `-ftitle=x` sends a body, and a
/// body makes `gh api` POST.
#[test]
fn a_joined_gh_api_field_is_a_write() {
    reads_and_writes(
        &["gh api repos/a/b --jq .name"],
        &["gh api repos/a/b -ftitle=x", "gh api repos/a/b -Fn=1"],
    );
}

/// awk's extension door and gawk's file-writing options (CLOUD-2840).
#[test]
fn an_awk_option_that_writes_or_runs_is_refused() {
    reads_and_writes(
        &["awk -F: '{print $1}' f", "awk -v n=1 '{print n}' f"],
        &[
            "awk -W exec p.awk",
            "awk -We p.awk",
            "awk --file=p.awk f",
            "awk --exec p.awk",
            "awk -d 1 f",
            "awk -o 1 f",
            "awk -p 1 f",
            "awk --profile=out 1 f",
        ],
    );
}

/// `date`, `hostname` and `tree` read until an argument sets something
/// (CLOUD-2840): the clock, the host's name, or a file of the listing.
#[test]
fn a_setting_date_hostname_or_tree_output_is_refused() {
    reads_and_writes(
        &[
            "date",
            "date -u +%F",
            "date -d yesterday +%s",
            "hostname",
            "hostname -f",
            "tree",
            "tree -L 2 src",
        ],
        &[
            "date -s 2020-01-01",
            "date --set=2020-01-01",
            "date 010100002020",
            "hostname x",
            "hostname -F f",
            "tree -o out",
            "tree -R -H . src",
        ],
    );
}

#[test]
fn a_plan_mode_git_network_read_is_allowed_and_its_writes_are_refused() {
    reads_and_writes(
        &[
            "git fetch",
            "git fetch origin main",
            "git ls-remote origin",
            "git remote show origin",
        ],
        &[
            "git fetch origin main:main",
            "git pull",
            "git push",
            "git ls-remote -u sh origin",
            "git ls-remote --upload-pack=sh origin",
            "git fetch -u origin",
            "git fetch 'ext::sh -c x'",
        ],
    );
}

#[test]
fn a_plan_mode_read_loop_is_allowed_and_a_writing_loop_is_refused() {
    reads_and_writes(
        &["git ls-files | while read f; do head -c2 \"$f\"; done"],
        &["git ls-files | while read f; do rm \"$f\"; done"],
    );
}

/// Loading a skill writes nothing; a plan-mode `Write` is still not granted.
#[test]
fn a_plan_mode_skill_is_allowed_and_a_write_tool_is_not() {
    let skill = envelope(
        "plan",
        "Skill",
        &batten_facts::json::json!({"skill": "batten"}),
    );
    assert_not_plan_refused(&skill);
    assert_granted_by(&skill, "call read now");
    assert_not_granted(&envelope(
        "plan",
        "Write",
        &batten_facts::json::json!({"file_path": "README.md", "content": "x"}),
    ));
}

/// The substitute row routes a read of a tracked path to the host's read
/// tools before plan mode is asked, so these surface its class, not plan
/// mode's. Records the routing; kills no mutant.
#[test]
fn a_plan_mode_substitute_on_a_repo_path_is_routed_not_plan_refused() {
    for line in ["sed -n 1p README.md", "find crates -name '*.rego' -print"] {
        let (_, reason) = verdict(&shell("plan", line)).unwrap_or_default();
        assert!(reason.contains("tool select other"), "{line}: {reason}");
        assert!(!reason.contains("plan write refused"), "{line}: {reason}");
    }
}

// ---------------------------------------------------------------------------
// A DISPATCH NAMING ITS ROW IS REFUSED UNLESS THE ROW IS READY AND GROOMED
// OVER THE DESCRIPTION LAST READ (CLOUD-2965).
// ---------------------------------------------------------------------------

/// Groomed, in the canonical notation: the compiled authority reads it `ready`.
const READY_DESCRIPTION: &str =
    "**Refinement — Ready**\n\n* **Authority boundary (§1).** The crate owns it.";

/// The same block with no clause: read `unready`.
const UNREADY_DESCRIPTION: &str = "**Refinement — Ready**\n\nSomething will go here.";

/// A committed fixture of its own: the committed rows enable
/// `claude-code-dispatch-ready` and declare the `groom` mint. Each case writes
/// its own receipts, so none shares a store.
fn dispatch_ready_root(name: &str) -> PathBuf {
    common::committed_fixture_with_substitution(&format!(
        "dispatch-ready-{name}-{}",
        std::process::id()
    ))
}

/// A `get_issue` of `key` returning `description` and `status`, as the host
/// answers it.
fn read_row(dir: &std::path::Path, key: &str, description: &str, status: &str) {
    common::post_tool(
        dir,
        "mcp__Linear__get_issue",
        &batten_facts::json::json!({ "id": key }),
        &batten_facts::json::json!({
            "id": key,
            "updatedAt": format!("2026-12-02T00:00:0{}Z", status.len() % 10),
            "description": description,
            "status": status,
        }),
    );
}

/// The verdict on a dispatch whose message names `key` on its `row:` line.
fn dispatch_of_row(dir: &std::path::Path, key: &str) -> (String, String) {
    let message = format!("row: {key}\n\n{}", linted_brief("row-c2965"));
    let outcome = common::adjudicate_output(
        dir,
        &["--harness", "claude-code"],
        &dispatch_at("PreToolUse", "default", &message),
    );
    parsed(&outcome)
        .iter()
        .find_map(|document| {
            let inner = document.get("hookSpecificOutput")?;
            Some((
                inner.get("permissionDecision")?.as_str()?.to_owned(),
                inner.get("permissionDecisionReason")?.as_str()?.to_owned(),
            ))
        })
        .unwrap_or_default()
}

fn assert_refused_as(dir: &std::path::Path, key: &str, state: &str) {
    let (decision, reason) = dispatch_of_row(dir, key);
    assert_eq!(decision, "deny", "must be refused: {reason}");
    assert!(reason.contains("dispatch row unready"), "{reason}");
    assert!(reason.contains(&format!("{key}:{state}")), "{reason}");
}

/// Fails by: the module absent (no fact to read, nothing refuses).
#[test]
fn a_dispatch_of_an_unread_row_is_refused() {
    let dir = dispatch_ready_root("unread");
    assert_refused_as(&dir, "CLOUD-1", "unread");
}

/// Fails by: the state left unchecked (`dispatch-row-state-unchecked`).
#[test]
fn a_dispatch_of_an_unready_row_is_refused() {
    let dir = dispatch_ready_root("unready");
    read_row(&dir, "CLOUD-1", UNREADY_DESCRIPTION, "Todo");
    common::dispatch_skill_with(&dir, "groom", Some("CLOUD-1"));
    assert_refused_as(&dir, "CLOUD-1", "unready");
}

#[test]
fn a_dispatch_of_an_ungroomed_row_is_refused() {
    let dir = dispatch_ready_root("ungroomed");
    read_row(&dir, "CLOUD-1", READY_DESCRIPTION, "Todo");
    assert_refused_as(&dir, "CLOUD-1", "ungroomed");
}

/// Groomed, then the body edited and read again: the groom is not over it.
#[test]
fn a_dispatch_of_a_row_edited_after_its_groom_is_refused() {
    let dir = dispatch_ready_root("stale");
    read_row(&dir, "CLOUD-1", READY_DESCRIPTION, "Todo");
    common::dispatch_skill_with(&dir, "groom", Some("CLOUD-1"));
    let edited = format!("{READY_DESCRIPTION}\n\n* **Effect (§3).** One more clause.");
    read_row(&dir, "CLOUD-1", &edited, "Todo");
    assert_refused_as(&dir, "CLOUD-1", "stale");
}

#[test]
fn a_groom_of_another_key_does_not_cover_this_one() {
    let dir = dispatch_ready_root("other-key");
    read_row(&dir, "CLOUD-1", READY_DESCRIPTION, "Todo");
    read_row(&dir, "CLOUD-2", READY_DESCRIPTION, "Todo");
    common::dispatch_skill_with(&dir, "groom", Some("CLOUD-2"));
    assert_refused_as(&dir, "CLOUD-1", "ungroomed");
}

#[test]
fn a_dispatch_of_a_groomed_ready_row_passes() {
    let _in_process = InProcess::on();
    let dir = dispatch_ready_root("ready");
    read_row(&dir, "CLOUD-1", READY_DESCRIPTION, "Todo");
    common::dispatch_skill_with(&dir, "groom", Some("CLOUD-1"));
    let (decision, reason) = dispatch_of_row(&dir, "CLOUD-1");
    assert_eq!(
        decision, "allow",
        "a groomed ready row is dispatched: {reason}"
    );
}

/// Promotion edits the status and `updatedAt`, never the body: still current.
#[test]
fn a_groomed_row_promoted_then_dispatched_passes() {
    let dir = dispatch_ready_root("promoted");
    read_row(&dir, "CLOUD-1", READY_DESCRIPTION, "Backlog");
    common::dispatch_skill_with(&dir, "groom", Some("CLOUD-1"));
    read_row(&dir, "CLOUD-1", READY_DESCRIPTION, "Todo");
    let (decision, reason) = dispatch_of_row(&dir, "CLOUD-1");
    assert_eq!(
        decision, "allow",
        "promotion does not stale a groom: {reason}"
    );
}

#[test]
fn a_dispatch_with_no_row_line_is_not_judged() {
    let dir = dispatch_ready_root("no-row");
    let outcome = common::adjudicate_output(
        &dir,
        &["--harness", "claude-code"],
        &dispatch_at("PreToolUse", "default", &linted_brief("no-row-c2965")),
    );
    let text = format!("{:?}", parsed(&outcome));
    assert!(!text.contains("dispatch row unready"), "{text}");
}

// ---- one build cache (CLOUD-2904): a written CARGO_TARGET_DIR= is refused ----
//
// `policy/one-build-cache.rego`'s mutant suite: each case drives the hook end
// to end over this repository's committed rows.

/// Whether the hook's verdict for `payload` names `cargo run refused`.
fn build_cache_refused(payload: &str) -> bool {
    documents(payload)
        .iter()
        .any(|document| document.to_string().contains("cargo run refused"))
}

/// Fails by: the module never matching the assignment, or no longer reading a
/// segment's own words, where `X=v cmd` is spelled.
#[test]
fn a_target_dir_assignment_in_a_segment_is_refused() {
    assert!(build_cache_refused(&shell(
        "default",
        "cd crates/batten && CARGO_TARGET_DIR=t mise exec -- cargo build"
    )));
}

/// Fails by: the module no longer reading a program's arguments, where
/// `env X=v cmd` under `mise exec` is spelled.
#[test]
fn a_target_dir_assignment_through_env_is_refused() {
    assert!(build_cache_refused(&shell(
        "default",
        "mise exec -- env CARGO_TARGET_DIR=t cargo build"
    )));
}

/// Fails by: the module matching text that mentions the variable, as its
/// first form did when it refused its own commit.
#[test]
fn a_message_naming_the_target_dir_is_not_refused() {
    assert!(!build_cache_refused(&shell(
        "default",
        "git commit -m 'set CARGO_TARGET_DIR=x from mise'"
    )));
}

/// Fails by: the pre-tool check dropped, so a post-tool echo of a refused
/// command is refused again.
#[test]
fn a_post_tool_echo_of_a_target_dir_is_not_refused_again() {
    let payload = batten_facts::json::json!({
        "hook_event_name": "PostToolUse",
        "permission_mode": "default",
        "tool_name": "Bash",
        "tool_input": {"command": "CARGO_TARGET_DIR=t mise exec -- cargo build"},
        "tool_response": {"stdout": "", "stderr": ""},
    })
    .to_string();
    let outcome = common::adjudicate_output(&root(), &["--harness", "claude-code"], &payload);
    assert!(
        !format!(
            "{}{}",
            stdout(&outcome),
            String::from_utf8_lossy(&outcome.stderr)
        )
        .contains("cargo run refused"),
        "{outcome:?}"
    );
    // THE MODULE'S OWN POST-TOOL CASE, run over the module alone: the hook
    // path above renders no post-tool deny either way, so it cannot tell a
    // module that checks the event from one that does not.
    // `test_a_post_tool_echo_is_not_repeated` can.
    let repo = common::Fixture::new("preapprove-one-build-cache-module")
        .file(
            "one-build-cache.rego",
            &common::policy_module("one-build-cache.rego"),
        )
        .config(ONE_BUILD_CACHE_ALONE)
        .git()
        .build();
    common::recommit_all(&repo, "the module alone");
    let tested = common::run_in(&repo, &["policy", "test"]);
    assert_eq!(tested.code, 0, "the module's own cases pass: {tested:?}");
}

/// `one-build-cache.rego` registered alone, with its class, for a fixture that
/// runs the module's own cases and nothing else's.
const ONE_BUILD_CACHE_ALONE: &str = r#"version = 1

[[rule]]
id = "cargo run refused"
kind = "policy"
scope = "mediated_call"
module = "one-build-cache.rego"
severity = "deny"

[[verdict]]
id = "cargo run refused"
gloss = "a fixture copy of the shipped class"
class = "A fixture copy; the registry's own row is in batten.toml."

[[verdict.route]]
id = "task run first"
kind = "document"
target = "one-build-cache.rego"
"#;
