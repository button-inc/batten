//! `review open twice`: one pull request per branch until it lands (CLOUD-1891).
//!
//! AGENTS.md's "one PR all of it" was prose, and a session split a bundle into a
//! second PR twice in two days. The mechanism is a branch-keyed marker minted from
//! `create_pull_request`'s own result and a row that refuses the next
//! `create_pull_request` while it exists. These cases run the committed config,
//! so they break if either half of the pair is edited away.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;
use batten::capture::Streamed as _;

use std::path::{Path, PathBuf};

use common::{Fixture, stderr};

/// Carries a `/`, because the marker's filename replaces it.
const BRANCH: &str = "claude/one-pr-probe";

const TOOL: &str = "mcp__github__create_pull_request";

/// What the close cases append to the committed config: nothing, now.
///
/// The `clear` row that frees a branch whose PR closed unmerged (CLOUD-2083)
/// was carried here until a released engine knew `mode = "clear"`, because
/// `engine gate` refuses a config the pinned release cannot load. v0.0.206 does,
/// so the row is committed in `batten.toml` (CLOUD-2127) and these cases run it
/// from there. Kept as a name, so the cases read unchanged.
const CLEAR_ROW: &str = "";

/// This repository's own rows and modules, on [`BRANCH`].
fn repo(name: &str) -> PathBuf {
    repo_with(name, "")
}

/// [`repo`], with `extra` appended to the committed config.
fn repo_with(name: &str, extra: &str) -> PathBuf {
    let config = format!("{}{extra}", common::committed_config());
    let staged = Fixture::new(name).config(&config);
    let modules = staged.path().join("policy");
    std::fs::create_dir_all(&modules).expect("the fixture's policy directory is creatable");
    let committed = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("policy");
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
    let dir = staged.git().base_commit().build();
    common::git_command(&dir, &["checkout", "-q", "-b", BRANCH])
        .status()
        .expect("checkout the probe branch");
    dir
}

fn marker(dir: &Path) -> PathBuf {
    let output = common::git_command(dir, &["rev-parse", "--absolute-git-dir"])
        .streamed_output()
        .expect("resolve the git dir");
    PathBuf::from(String::from_utf8(output.stdout).expect("utf-8").trim())
        .join("batten-receipts")
        .join(format!("pr-open.{}", BRANCH.replace('/', "-")))
}

fn envelope(event: &str, extra: &str) -> String {
    format!(
        "{{\"hook_event_name\":\"{event}\",\"tool_name\":\"{TOOL}\",\
         \"tool_input\":{{\"title\":\"t\",\"head\":\"{BRANCH}\",\"base\":\"main\"}}{extra}}}"
    )
}

fn open_a_pr(dir: &Path) -> std::process::Output {
    common::adjudicate_output(
        dir,
        &["--harness", "exit-code"],
        &envelope("PreToolUse", ""),
    )
}

/// The result of a PR that really opened mints the marker, and the next
/// `create_pull_request` on the same branch is refused by `review open twice`.
///
/// MUTANT: dropping `while_marker = "pr-open"` from the row denies EVERY PR,
/// which `a_branch_with_no_open_pr_may_open_one` catches; dropping the `[[mint]]`
/// leaves the marker unwritten and this case goes red.
#[test]
fn a_second_pr_while_the_first_is_unlanded_is_refused() {
    let dir = repo("one-pr-second");
    let _ = common::adjudicate_output(
        &dir,
        &["--harness", "exit-code"],
        &envelope(
            "PostToolUse",
            ",\"tool_response\":{\"id\":\"1\",\"url\":\"https://github.com/o/r/pull/1\"}",
        ),
    );
    assert!(
        marker(&dir).exists(),
        "an opened PR mints the branch marker"
    );

    let refusal = open_a_pr(&dir);
    assert_eq!(refusal.status.code(), Some(2), "{}", stderr(&refusal));
    let text = stderr(&refusal);
    assert!(
        crate::common::refusing_rule(&text).as_deref() == Some("review open twice"),
        "refused by the one-PR row: {text}"
    );
}

/// A PR CLOSED UNMERGED FREES ITS BRANCH (CLOUD-2083). Before the `clear` row
/// only landing swept the marker, so a superseded PR left its branch name refused
/// forever and the marker was deleted by hand.
///
/// MUTANT: `clear-writes-nothing` turns the removal into a no-op, and the marker
/// survives the close.
#[test]
fn a_pull_request_closed_unmerged_frees_its_branch_for_the_next_one() {
    let dir = fast_repo("one-pr-closed");
    fast_plant(&dir);
    fast_update(&dir, "closed");
    assert!(!fast_marker(&dir).exists(), "a close clears the marker");
    let (_, text) = fast_open(&dir);
    assert!(
        !text.contains("review open twice"),
        "the branch may open another PR: {text}"
    );
}

/// ANTI-VACUITY for the case above: an update that does not close leaves the
/// refusal standing, so the `clear` row is not a sweep on every update.
#[test]
fn an_update_that_does_not_close_leaves_the_marker() {
    let dir = fast_repo("one-pr-reopened");
    fast_plant(&dir);
    fast_update(&dir, "open");
    assert!(
        fast_marker(&dir).exists(),
        "a non-closing update keeps the marker"
    );
    let (code, text) = fast_open(&dir);
    assert_eq!(code, Some(2), "{text}");
}

/// ANTI-VACUITY: a branch with no open PR is not refused, so the row is not a
/// blanket ban on opening pull requests.
#[test]
fn a_branch_with_no_open_pr_may_open_one() {
    let dir = repo("one-pr-first");
    assert!(!marker(&dir).exists());
    let decided = open_a_pr(&dir);
    assert!(
        !stderr(&decided).contains("review open twice"),
        "the first PR on a branch is allowed: {}",
        stderr(&decided)
    );
}

// ---------------------------------------------------------------------------
// In process (CLOUD-2904): the committed rows and modules over a gix-written
// fixture, each call handed to the library's `adjudicate`.
// ---------------------------------------------------------------------------

/// The committed one-PR rows alone: the `pr-open` mints and the refusal.
fn fast_repo(name: &str) -> PathBuf {
    let config = common::committed_rows(&[
        ("mint", "name", "pr-open"),
        ("rule", "id", "review open twice"),
    ]);
    common::rows_repo(name, &format!("{config}{CLEAR_ROW}"), BRANCH, &[])
}

fn fast_marker(dir: &Path) -> PathBuf {
    dir.join(".git/batten-receipts")
        .join(format!("pr-open.{}", BRANCH.replace('/', "-")))
}

fn fast_open(dir: &Path) -> (Option<i32>, String) {
    let (code, _, err) = common::adjudicate_in(dir, &envelope("PreToolUse", ""));
    (code, err)
}

fn fast_plant(dir: &Path) {
    let _ = common::adjudicate_in(
        dir,
        &envelope(
            "PostToolUse",
            ",\"tool_response\":{\"id\":\"1\",\"url\":\"https://github.com/o/r/pull/1\"}",
        ),
    );
    assert!(
        fast_marker(dir).exists(),
        "an opened PR mints the branch marker"
    );
}

fn fast_update(dir: &Path, state: &str) {
    let _ = common::adjudicate_in(
        dir,
        &format!(
            "{{\"hook_event_name\":\"PostToolUse\",\
             \"tool_name\":\"mcp__github__update_pull_request\",\
             \"tool_input\":{{\"owner\":\"o\",\"repo\":\"r\",\"pullNumber\":1,\
             \"state\":\"{state}\"}},\
             \"tool_response\":{{\"id\":\"1\",\"url\":\"https://github.com/o/r/pull/1\"}}}}"
        ),
    );
}
