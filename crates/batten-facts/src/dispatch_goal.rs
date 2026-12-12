//! A dispatched child's goal Check, and the receipts that prove it passed
//! (CLOUD-3140).
//!
//! # The failure this exists for
//!
//! A dispatcher judged a child done from the child's own report, archived it
//! while cases still failed at the branch tip, and let later scope-cut messages
//! replace the child's Check with a narrower one. Nothing recorded the Check the
//! child was dispatched with, and nothing tied archiving to that Check passing.
//!
//! # The three records, under `<git-dir>/batten-receipts/dispatch/`
//!
//! - `checks/<session>.sh` — the fenced block under the brief's `## Check`
//!   heading, written ONCE when `create_session` returns the session's id. A
//!   later `send_message` reaches no writer here, and the writer refuses to
//!   replace an existing goal, so neither route moves it.
//! - `branches/<session>` — the branch the child was dispatched on.
//! - `ledger.tsv` — `<session>\t<sha>\t<exit>` rows appended by `batten session
//!   verify`, one per run of the goal Check at the branch tip.
//!
//! [`archive_admitted`] is the one predicate the archive gate reads: an exit-0
//! row for the session at the current tip, and nothing else, admits.

use std::io::{BufRead, Write as _};
use std::path::{Path, PathBuf};

/// The heading a brief's goal Check sits under.
const CHECK_HEADING: &str = "## Check";

/// The directory, under a store's git directory, holding the dispatch records.
#[must_use]
pub fn dir(git_dir: &Path) -> PathBuf {
    git_dir.join("batten-receipts").join("dispatch")
}

/// The fenced block under a brief's `## Check` heading, without its fences.
///
/// `None` when the brief has no such heading, or the heading has no fenced
/// block before the next heading.
#[must_use]
pub fn goal_check(prompt: &str) -> Option<&str> {
    let start = prompt
        .match_indices(CHECK_HEADING)
        .find(|(at, _)| *at == 0 || prompt[..*at].ends_with('\n'))?
        .0;
    let body = prompt[start..].split_once('\n')?.1;
    let section = body.find("\n#").map_or(body, |end| &body[..end]);
    let open = section.find("```")?;
    let rest = section[open..].split_once('\n')?.1;
    let close = rest.find("```")?;
    Some(rest[..close].trim_end_matches('\n'))
}

/// Whether a session id is safe to name a file by.
#[must_use]
pub fn safe_session(session: &str) -> bool {
    !session.is_empty()
        && session.len() <= 128
        && session
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

/// The first `session_…` id in a `create_session` result's text, skipping the
/// `session_id` key a JSON result names it under.
#[must_use]
pub fn session_in(result: &str) -> Option<&str> {
    result.match_indices("session_").find_map(|(at, _)| {
        let tail = &result[at..];
        let end = tail
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
            .unwrap_or(tail.len());
        Some(&tail[..end]).filter(|id| id.len() > "session_".len() && *id != "session_id")
    })
}

/// The branch a `create_session` dispatches on: `outcome_branch`, else the
/// first backticked name after `Branch ` in the brief.
#[must_use]
pub fn branch_of<'a>(arguments: &'a serde_json::Value, prompt: &'a str) -> Option<&'a str> {
    if let Some(branch) = arguments
        .get("outcome_branch")
        .and_then(serde_json::Value::as_str)
        .filter(|branch| !branch.is_empty())
    {
        return Some(branch);
    }
    let marker = "Branch `";
    let after = &prompt[prompt.find(marker)? + marker.len()..];
    after
        .split_once('`')
        .map(|(branch, _)| branch)
        .filter(|branch| !branch.is_empty())
}

/// Record a call's goal Check, if the call is a `create_session` whose result
/// names the session. Returns whether a goal was written.
///
/// A `send_message`, or any other method, records nothing: the goal is the
/// Check the child was dispatched with, never a later one. A session that
/// already has a goal keeps it.
///
/// # Errors
///
/// A directory or file that cannot be written.
pub fn record(
    dir: &Path,
    tool: &str,
    arguments: &serde_json::Value,
    result: &str,
) -> std::io::Result<bool> {
    if !tool.starts_with("mcp__") || tool.rsplit("__").next() != Some("create_session") {
        return Ok(false);
    }
    let Some(prompt) = arguments.get("prompt").and_then(serde_json::Value::as_str) else {
        return Ok(false);
    };
    let (Some(check), Some(session)) = (goal_check(prompt), session_in(result)) else {
        return Ok(false);
    };
    let written = write_once(&check_path(dir, session), check)?;
    if written && let Some(branch) = branch_of(arguments, prompt) {
        write_once(&dir.join("branches").join(session), branch)?;
    }
    Ok(written)
}

/// Write `text` to `path` unless it already exists.
fn write_once(path: &Path, text: &str) -> std::io::Result<bool> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(mut file) => {
            file.write_all(text.as_bytes())?;
            file.write_all(b"\n")?;
            Ok(true)
        }
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(error),
    }
}

/// The path of a session's recorded goal Check.
#[must_use]
pub fn check_path(dir: &Path, session: &str) -> PathBuf {
    dir.join("checks").join(format!("{session}.sh"))
}

/// The branch a session was dispatched on, if one was recorded.
#[must_use]
pub fn branch(dir: &Path, session: &str) -> Option<String> {
    if !safe_session(session) {
        return None;
    }
    let file = std::fs::File::open(dir.join("branches").join(session)).ok()?;
    std::io::BufReader::new(file)
        .lines()
        .next()?
        .ok()
        .filter(|branch| !branch.is_empty())
}

/// One ledger row: the goal Check of `session` exited `exit` at `sha`.
#[must_use]
pub fn receipt_row(session: &str, sha: &str, exit: i32) -> String {
    format!("{session}\t{sha}\t{exit}\n")
}

/// Append a receipt row to the ledger.
///
/// # Errors
///
/// A ledger that cannot be opened or written.
pub fn append_receipt(dir: &Path, session: &str, sha: &str, exit: i32) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(dir.join("ledger.tsv"))?
        .write_all(receipt_row(session, sha, exit).as_bytes())
}

/// Whether the ledger holds an exit-0 receipt for `session` at `tip`, with no
/// later failing receipt for the same pair. Streamed, row by row.
#[must_use]
pub fn archive_admitted(ledger: impl BufRead, session: &str, tip: &str) -> bool {
    let mut admitted = false;
    for line in ledger.lines().map_while(Result::ok) {
        let mut fields = line.split('\t');
        if let (Some(s), Some(sha), Some(exit)) = (fields.next(), fields.next(), fields.next())
            && s == session
            && sha == tip
        {
            admitted = exit == "0";
        }
    }
    admitted
}

/// [`archive_admitted`] over the ledger file in `dir`; no ledger admits nothing.
#[must_use]
pub fn archive_admitted_in(dir: &Path, session: &str, tip: &str) -> bool {
    std::fs::File::open(dir.join("ledger.tsv"))
        .is_ok_and(|file| archive_admitted(std::io::BufReader::new(file), session, tip))
}
