//! The operator's directives journal and the lines a compacted session still
//! owes a read of (CLOUD-2811, #1276).
//!
//! A module of its own so the hook reads the owed count without reaching the
//! crate root: `hook -> lib` was the one edge holding 38 modules in the crate's
//! largest cycle (`modules-ratchet`).

use std::path::{Path, PathBuf};

use crate::{git, record, recorder};

/// The receipt family journaling each operator message on a branch (CLOUD-2811).
/// Branch-keyed, so a landed branch's journal retires with it.
pub(crate) const DIRECTIVES: &str = "directives";

/// The receipt family holding the journal's line count at a compaction: the
/// lines a compacted session owes a read of. The reads that pay for them are
/// the session's own (`crate::session_reads`), so this module keeps no account
/// of its own.
const DIRECTIVES_OWED: &str = "directives-owed";

/// Where [`DIRECTIVES_OWED`] lives for `branch`.
pub(crate) fn directives_owed_path(
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
    branch: &str,
) -> PathBuf {
    record::family_path(stores, files, git_dir, branch, DIRECTIVES_OWED)
}

/// How many of the journal's lines at the compaction the session `context`
/// has not read since, and the journal's path, or `None` where nothing is
/// owed (no compaction, or every line read): the `directives-owed` fact
/// `policy/directive-read-whole.rego` reads.
///
/// `home` is the session's home, where its reads are recorded. The journal is
/// append-only, so a message journaled after the compaction is not owed: the
/// count stays the one recorded at it. A partial re-read of the grown journal
/// starts its account over and owes the lines again — the direction a gate
/// that refuses until read may err in.
///
/// Only the compacted session owes: the record names it on its second line,
/// and any other session on the branch — a new one, or a case judging with
/// this checkout — owes nothing. A record naming no session cannot say who
/// was compacted, so it charges no one.
pub(crate) fn directives_owed(
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    home: &Path,
    context: Option<&str>,
) -> Option<(u64, PathBuf)> {
    let branch = git::current_branch(&batten_ambient::host::current().unwrap_or_default(), root)
        .ok()
        .flatten()?;
    let git_dir =
        crate::git::store_git_dir(&batten_ambient::host::current().unwrap_or_default(), root)
            .ok()?;
    let text = files
        .source_text(&directives_owed_path(stores, files, &git_dir, &branch))
        .ok()?;
    let mut lines = text.lines();
    let total: u64 = lines.next()?.trim().parse().ok()?;
    let compacted = lines
        .next()
        .map(str::trim)
        .filter(|name| !name.is_empty())?;
    if context != Some(compacted) {
        return None;
    }
    let journal = recorder::record_path(&git_dir, DIRECTIVES, &branch, None);
    let key = crate::session_reads::key(home, &journal);
    let spans = context
        .zip(
            crate::git::store_git_dir(&batten_ambient::host::current().unwrap_or_default(), home)
                .ok(),
        )
        .and_then(|(context, reads)| crate::session_reads::accounts(files, &reads, context).ok())
        .and_then(|accounts| accounts.into_iter().find(|account| account.path == key))
        .map_or_else(Vec::new, |account| account.spans);
    let unread = crate::session_reads::unread_of(total, &spans);
    (unread > 0).then_some((unread, journal))
}
