//! A config row changed by a context that has not read its history is refused
//! (CLOUD-2144), over the compiled binary and a fixture carrying this
//! repository's committed `batten.toml` at `HEAD`.
//!
//! Every case drives the hook the way a host does: a `PreToolUse` `Edit` of the
//! authority, a `PostToolUse` `Bash` of `batten policy explain … --history` for the
//! read, and a `SessionStart` for the compaction. The receipt store is the
//! fixture's own `$GIT_DIR`, so no case reads or writes the tree under test.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use std::path::{Path, PathBuf};

use common::{Fixture, git_in, run_with_stdin, stderr, without_session_handlers};

/// The row every case edits, and a line only it carries.
const ROW: &str = "tool select other";
const ROW_LINE: &str = "id = \"tool select other\"";

/// The cases' fixture: a minimal authority holding [`ROW`] alone (CLOUD-2904).
///
/// The committed config grades the history gate with no `native` row, so the
/// gate runs at its default `deny` there and here alike; what only the whole
/// config can show — that no committed row switches it off — is
/// [`history_census_the_committed_config_gates_an_unread_row_edit`]'s, run by
/// the `shape-census` step.
fn fixture(name: &str) -> PathBuf {
    common::adjudicable_with(name, &format!("{}\n{OTHER_ROW}", common::SUBSTITUTION_ROW))
}

/// The second row the shared-commit cases sweep beside [`ROW`]. They test how
/// `policy explain --history` prints a commit over two rows, which any second
/// row exercises; a plain one keeps the committed module it would need out.
const OTHER_ROW: &str = "[[rule]]\n\
                         id = \"path write unsafe\"\n\
                         kind = \"forbid\"\n\
                         glob = \"src/**\"\n\
                         pattern = \"never\"\n\
                         scope = \"tree\"\n\
                         severity = \"deny\"\n\
                         no_fix_reason = \"a fixture row\"\n";

/// A fixture whose `HEAD` carries the committed authority AND its policy
/// modules: without the modules the config does not load, and the landed floor
/// admits any edit of the authority — which would pass every case vacuously.
fn committed_fixture(name: &str) -> PathBuf {
    // Plus the retired substitution row (CLOUD-2698), the row every case edits.
    let config = format!(
        "{}{}",
        without_session_handlers(&common::committed_config()),
        common::SUBSTITUTION_ROW
    );
    let staged = Fixture::new(name).config(&config);
    let modules = staged.path().join("policy");
    std::fs::create_dir_all(&modules).expect("the fixture's policy directory is creatable");
    let committed = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../policy");
    for entry in std::fs::read_dir(&committed).expect("the committed policy directory is readable")
    {
        let path = entry.expect("a policy directory entry").path();
        if path
            .extension()
            .is_some_and(|extension| extension == "rego")
        {
            std::fs::copy(&path, modules.join(path.file_name().expect("a file name")))
                .expect("copy a policy module");
        }
    }
    staged.git().base_commit().build()
}

/// A `PreToolUse` `Edit` of the authority in `session`, replacing `old` with `new`.
fn edit(repo: &Path, session: &str, old: &str, new: &str) -> String {
    let payload = batten_facts::json::json!({
        "hook_event_name": "PreToolUse",
        "session_id": common::session_id(session),
        "tool_name": "Edit",
        "tool_input": {
            "file_path": repo.join("batten.toml").display().to_string(),
            "old_string": old,
            "new_string": new,
        },
    });
    // Claude Code's adapter, whose tool vocabulary names `Edit` as a write; the
    // refusal travels in its decision document on stdout.
    let run = common::adjudicate_output(repo, &["--harness", "claude-code"], &payload.to_string());
    format!("{}{}", common::stdout(&run), stderr(&run))
}

/// The row's own line, edited in place.
fn edit_row(repo: &Path, session: &str) -> String {
    edit(repo, session, ROW_LINE, &format!("{ROW_LINE}\n# touched"))
}

/// The `PostToolUse` a `--history` read of `ROW` produces, in `session`.
fn read_history(repo: &Path, session: &str) {
    let payload = batten_facts::json::json!({
        "hook_event_name": "PostToolUse",
        "session_id": common::session_id(session),
        "tool_name": "Bash",
        "tool_input": { "command": format!("batten policy explain '{ROW}' --history") },
        "tool_response": { "stdout": "the history", "stderr": "", "interrupted": false },
    });
    let _ = common::adjudicate_output(repo, &["--harness", "claude-code"], &payload.to_string());
}

fn refused(line: &str) -> bool {
    line.contains("rule read missing") && line.contains(ROW)
}

/// A MINIMAL authority holding [`ROW`] and `rows` (CLOUD-2291).
///
/// Not [`fixture`]'s full one: there the claim-receipt gate refuses this edit
/// next in the chain, so a history gate graded `warn` would be hidden behind a
/// refusal that is not its own. Nothing here gates an edit but the history gate.
fn fixture_with(name: &str, rows: &str) -> PathBuf {
    common::adjudicable_with(
        name,
        &format!(
            "[[rule]]\n\
             {ROW_LINE}\n\
             kind = \"forbid\"\n\
             glob = \"src/**\"\n\
             pattern = \"never\"\n\
             scope = \"tree\"\n\
             severity = \"deny\"\n\
             no_fix_reason = \"a fixture row\"\n\n\
             {rows}"
        ),
    )
}

/// Whether the host was told to refuse the call.
fn denied(line: &str) -> bool {
    line.contains("\"permissionDecision\":\"deny\"")
}

/// CLOUD-2291 (the name is the Ready block's). The gate runs at its own row's
/// severity and at `deny` with no row of its own: another gate's row leaves it
/// refusing, `allow` switches it off, `deny` refuses, `warn` allows and still
/// names the class.
#[test]
fn the_history_gate_runs_only_when_a_row_enables_it_at_its_severity() {
    let row = common::native_row;

    let other = fixture_with("history-native-other", &row("singleton", "deny"));
    let line = edit_row(&other, "s1");
    assert!(
        refused(&line) && denied(&line),
        "no row of its own still refuses: {line}"
    );

    let off = fixture_with("history-native-off", &row("history", "allow"));
    let line = edit_row(&off, "s1");
    assert!(!refused(&line), "an allow row switches it off: {line}");

    let deny = fixture_with("history-native-deny", &row("history", "deny"));
    let line = edit_row(&deny, "s1");
    assert!(
        refused(&line) && denied(&line),
        "a deny row refuses: {line}"
    );

    let warn = fixture_with("history-native-warn", &row("history", "warn"));
    let line = edit_row(&warn, "s1");
    assert!(!denied(&line), "a warn row allows: {line}");
    assert!(refused(&line), "and says what it would refuse: {line}");
}

#[test]
fn an_edit_to_a_rule_row_without_its_history_read_is_refused() {
    let repo = fixture("history-unread");
    let line = edit_row(&repo, "s1");
    assert!(
        refused(&line),
        "an unread row is refused, naming it: {line}"
    );
    assert!(
        line.contains("--history"),
        "and the line names the read that admits: {line}"
    );
    read_history(&repo, "s1");
    let line = edit_row(&repo, "s1");
    assert!(!refused(&line), "the same edit after the read: {line}");
}

/// THE WHOLE-CONFIG HALF (CLOUD-2904): the committed authority, with every
/// row and module, still refuses an unread row's edit and admits it after the
/// read — the property the minimal [`fixture`] cannot see, since only a
/// committed row could grade the gate off. Ignored in the suite and run by the
/// `shape-census` step, because a whole-config load cannot meet the trophy.
#[test]
#[ignore = "whole-config census: the `shape-census` step runs it at verify (CLOUD-2904)"]
fn history_census_the_committed_config_gates_an_unread_row_edit() {
    let repo = committed_fixture("history-census");
    let line = edit_row(&repo, "s1");
    assert!(
        refused(&line),
        "the committed authority refuses an unread row: {line}"
    );
    read_history(&repo, "s1");
    let line = edit_row(&repo, "s1");
    assert!(!refused(&line), "and admits it after the read: {line}");
}

/// Fails by: a `PostToolUse` that carries no result minting the read, as if
/// the call had answered (CLOUD-2789).
#[test]
fn a_history_read_with_no_result_does_not_admit() {
    let repo = fixture("history-no-result");
    let payload = batten_facts::json::json!({
        "hook_event_name": "PostToolUse",
        "session_id": common::session_id("s1"),
        "tool_name": "Bash",
        "tool_input": { "command": format!("batten policy explain '{ROW}' --history") },
    });
    let _ = common::adjudicate_output(&repo, &["--harness", "claude-code"], &payload.to_string());
    let line = edit_row(&repo, "s1");
    assert!(
        refused(&line),
        "a read that never answered admits nothing: {line}"
    );
    read_history(&repo, "s1");
    let line = edit_row(&repo, "s1");
    assert!(
        !refused(&line),
        "the same read with its result admits: {line}"
    );
}

#[test]
fn another_contexts_receipt_does_not_admit() {
    let repo = fixture("history-other-context");
    read_history(&repo, "s2");
    let line = edit_row(&repo, "s1");
    assert!(refused(&line), "s2's read is not s1's: {line}");
}

#[test]
fn a_new_commit_to_the_rule_invalidates_the_history_receipt() {
    let repo = fixture("history-new-commit");
    read_history(&repo, "s1");
    assert!(!refused(&edit_row(&repo, "s1")), "read, so admitted");
    // A commit that changes the row: the old receipt file stays in place, and
    // only its digest no longer matches.
    let path = repo.join("batten.toml");
    let text = batten::fsio::stream::source_text(&path).unwrap();
    std::fs::write(
        &path,
        text.replacen(ROW_LINE, &format!("# changed upstream\n{ROW_LINE}"), 1),
    )
    .unwrap();
    git_in(&repo, &["commit", "-q", "-am", "change the row"]);
    let line = edit_row(&repo, "s1");
    assert!(refused(&line), "the row changed since it was read: {line}");
}

#[test]
fn a_compaction_drops_the_history_receipt() {
    let repo = fixture("history-compaction");
    read_history(&repo, "s1");
    assert!(!refused(&edit_row(&repo, "s1")), "read, so admitted");
    let start = batten_facts::json::json!({
        "hook_event_name": "SessionStart",
        "session_id": common::session_id("s1"),
        "source": "compact",
    });
    let _ = common::adjudicate_output(&repo, &["--harness", "claude-code"], &start.to_string());
    let line = edit_row(&repo, "s1");
    assert!(refused(&line), "what was read left the window: {line}");
    // RESUME KEEPS IT: the window carried over.
    read_history(&repo, "s1");
    let resume = batten_facts::json::json!({
        "hook_event_name": "SessionStart",
        "session_id": common::session_id("s1"),
        "source": "resume",
    });
    let _ = common::adjudicate_output(&repo, &["--harness", "claude-code"], &resume.to_string());
    assert!(!refused(&edit_row(&repo, "s1")), "a resume keeps the read");
}

#[test]
fn one_commit_over_two_rows_prints_its_message_once() {
    let repo = fixture("history-shared-commit");
    let other_line = "id = \"path write unsafe\"";
    let path = repo.join("batten.toml");
    let text = batten::fsio::stream::source_text(&path).unwrap();
    let text = text
        .replacen(ROW_LINE, &format!("# swept\n{ROW_LINE}"), 1)
        .replacen(other_line, &format!("# swept\n{other_line}"), 1);
    std::fs::write(&path, text).unwrap();
    git_in(
        &repo,
        &[
            "commit",
            "-q",
            "-am",
            "sweep both rows\n\nA body only this sweep carries.",
        ],
    );
    let run = run_with_stdin(
        &repo,
        &["policy", "explain", ROW, "path write unsafe", "--history"],
        "",
    );
    let out = common::stdout(&run);
    assert!(
        out.contains("== path write unsafe"),
        "both rows print: {out}"
    );
    assert_eq!(
        out.matches("A body only this sweep carries.").count(),
        1,
        "the shared commit's message prints in full once: {out}"
    );
    assert!(
        out.contains("sweep both rows (printed above)"),
        "and is pointed at the second time: {out}"
    );
}

#[test]
fn a_message_the_cap_cut_is_not_pointed_at() {
    let repo = fixture("history-cap-cut");
    let other = "path write unsafe";
    let other_line = "id = \"path write unsafe\"";
    // SIZED FROM THE ROWS THEMSELVES, so the case cannot pass vacuously: the
    // sweep's message fits under the other row's cap, and the filler leaves the
    // first row no room for it.
    // The CHANGE LIST's length: the cap bounds that, never the row's own text.
    let measured = |id: &str| {
        let out = common::stdout(&run_with_stdin(
            &repo,
            &["policy", "explain", id, "--history"],
            "",
        ));
        out.split_once("\nchanged by, newest first:\n")
            .map_or(0, |(_, changes)| changes.len())
    };
    let cap = 8_000;
    let sweep_body = "s".repeat(cap - measured(other) - 300);
    let filler_body = "f".repeat(cap - measured(ROW) - 300);
    let path = repo.join("batten.toml");
    let text = batten::fsio::stream::source_text(&path).unwrap();
    let text = text
        .replacen(ROW_LINE, &format!("# swept\n{ROW_LINE}"), 1)
        .replacen(other_line, &format!("# swept\n{other_line}"), 1);
    std::fs::write(&path, &text).unwrap();
    let sweep = format!("sweep both rows\n\nA body only this sweep carries.\n{sweep_body}");
    git_in(&repo, &["commit", "-q", "-am", &sweep]);
    // A newer commit to ROW alone whose message fills its cap, so ROW's history
    // cuts the sweep's message rather than printing it.
    std::fs::write(
        &path,
        text.replacen(ROW_LINE, &format!("# again\n{ROW_LINE}"), 1),
    )
    .unwrap();
    git_in(
        &repo,
        &[
            "commit",
            "-q",
            "-am",
            &format!("fill the cap\n\n{filler_body}"),
        ],
    );
    let alone = common::stdout(&run_with_stdin(
        &repo,
        &["policy", "explain", ROW, "--history"],
        "",
    ));
    assert!(
        alone.contains("fill the cap") && !alone.contains("A body only this sweep carries."),
        "the premise: ROW's cap prints the filler and cuts the sweep: {alone}"
    );
    assert!(
        alone.contains(" sweep both rows\n"),
        "a message too long to fit still lists its subject: {alone}"
    );
    let run = run_with_stdin(&repo, &["policy", "explain", ROW, other, "--history"], "");
    let out = common::stdout(&run);
    assert!(
        out.contains("A body only this sweep carries."),
        "the second row prints the message the first row's cap cut: {out}"
    );
    assert!(
        !out.contains("sweep both rows (printed above)"),
        "and never points at it as printed: {out}"
    );
}

/// A row whose own comment block is longer than the cap still lists the
/// commits that changed it: the cap bounds the change list, not the row.
///
/// The suite `history-cap-counts-row` is killed in.
#[test]
fn a_row_longer_than_the_cap_still_lists_its_changes() {
    let repo = fixture("history-long-row");
    let path = repo.join("batten.toml");
    let text = batten::fsio::stream::source_text(&path).unwrap();
    let block = "# a long rationale line for the cap to count\n".repeat(400);
    assert!(
        block.len() > batten::history::HISTORY_BYTES,
        "the premise: the row alone overruns the cap"
    );
    std::fs::write(
        &path,
        text.replacen(ROW_LINE, &format!("{block}{ROW_LINE}"), 1),
    )
    .unwrap();
    git_in(
        &repo,
        &["commit", "-q", "-am", "a long row's newest change"],
    );
    let out = common::stdout(&run_with_stdin(
        &repo,
        &["policy", "explain", ROW, "--history"],
        "",
    ));
    assert!(
        out.contains("a long row's newest change"),
        "the newest change is listed however long the row is: {}",
        &out[out.len().saturating_sub(600)..]
    );
}

#[test]
fn a_new_row_is_admitted_and_an_existing_one_is_not() {
    let repo = fixture("history-new-row");
    // Inserted beside an id-less row, so the edit touches no gated row.
    let anchor = "[[mint]]\nname = \"issue-read\"";
    let new_row = format!("[[rule]]\nid = \"brand new row\"\nkind = \"x\"\n\n{anchor}");
    let line = edit(&repo, "s1", anchor, &new_row);
    assert!(
        !line.contains("rule read missing"),
        "a new row owes no history: {line}"
    );
    let line = edit_row(&repo, "s1");
    assert!(refused(&line), "an existing row does: {line}");
}
