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

/// The receipt family holding the journal lines a compacted session still owes
/// a read of: the journal's line count, then one `<first> <count>` line per
/// `Read` that returned part of it.
const DIRECTIVES_OWED: &str = "directives-owed";

/// Where [`DIRECTIVES_OWED`] lives for `branch`.
pub(crate) fn directives_owed_path(git_dir: &Path, branch: &str) -> PathBuf {
    record::family_path(git_dir, branch, DIRECTIVES_OWED)
}

/// How many journal lines a compacted session has not yet read, and the
/// journal's path, or `None` where nothing is owed (no compaction, or every
/// line read): the `directives-owed` fact `policy/directive-read-whole.rego`
/// reads.
pub(crate) fn directives_owed(root: &Path) -> Option<(u64, PathBuf)> {
    let branch = git::current_branch(root).ok().flatten()?;
    let git_dir = crate::git::store_git_dir(root).ok()?;
    let text =
        crate::fsio::stream::bounded_text(directives_owed_path(&git_dir, &branch), 1 << 20).ok()?;
    let mut lines = text.lines();
    let total: u64 = lines.next()?.trim().parse().ok()?;
    let mut read = vec![false; usize::try_from(total).ok()?];
    for range in lines {
        let mut parts = range.split_whitespace().map(str::parse::<u64>);
        let (Some(Ok(first)), Some(Ok(count))) = (parts.next(), parts.next()) else {
            continue;
        };
        for line in first.saturating_sub(1)..first.saturating_sub(1).saturating_add(count) {
            if let Some(seen) = usize::try_from(line).ok().and_then(|at| read.get_mut(at)) {
                *seen = true;
            }
        }
    }
    let unread = u64::try_from(read.iter().filter(|seen| !**seen).count()).ok()?;
    let journal = recorder::record_path(&git_dir, DIRECTIVES, &branch, None);
    (unread > 0).then_some((unread, journal))
}
