//! What this session has read, file by file (task #49).
//!
//! One account per file a read tool returned in this session: what the file
//! digested to and how many lines it had when read, and the line spans the
//! reads returned. A read of the same file at another digest or length starts
//! its account over, so lines read of an older text are never credited to the
//! newer one. The accounts are the session's — keyed by its sighting context,
//! as `history-read` receipts are — and forgotten at startup, `/clear` and
//! compaction, the three starts whose context holds none of what was read.
//!
//! The engine reports, per file, how many of its lines are still unread and
//! whether it has changed since; which file must be read before which write is
//! a policy module's decision, never this module's.

use crate::fsio::files::Files;
use std::path::{Path, PathBuf};

/// The receipt name's prefix; the rest is the path's and the context's digests.
const PREFIX: &str = "file-read.";

/// Lines `first ..= first + count - 1`, one-based, as a read tool returned them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    /// The first line returned, one-based.
    pub first: u64,
    /// How many lines were returned.
    pub count: u64,
}

/// One file's account in one session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    /// The file, repository-relative where it lies in the repository.
    pub path: String,
    /// The file's digest when it was read.
    pub digest: String,
    /// The file's line count when it was read.
    pub total: u64,
    /// Every span a read of this text returned.
    pub spans: Vec<Span>,
}

impl Account {
    /// A fresh account for a read of `path` at `digest` with `total` lines.
    #[must_use]
    pub fn new(path: &str, digest: &str, total: u64) -> Self {
        Self {
            path: path.to_owned(),
            digest: digest.to_owned(),
            total,
            spans: Vec::new(),
        }
    }

    /// The account after one more read: a read of another text — another
    /// digest or another length — starts the account over at that text.
    #[must_use]
    pub fn with_read(self, digest: &str, total: u64, span: Span) -> Self {
        let mut next = if self.digest == digest && self.total == total {
            self
        } else {
            Self::new(&self.path, digest, total)
        };
        next.spans.push(span);
        next
    }

    /// How many of the file's lines no read has returned.
    #[must_use]
    pub fn unread(&self) -> u64 {
        unread_of(self.total, &self.spans)
    }

    /// The receipt's text: a header `path␟digest␟total`, then one line per span.
    #[must_use]
    pub fn render(&self) -> String {
        use std::fmt::Write as _;
        let mut text = format!("{}\u{1f}{}\u{1f}{}\n", self.path, self.digest, self.total);
        for span in &self.spans {
            // Writing to a `String` cannot fail.
            let _ = writeln!(text, "{} {}", span.first, span.count);
        }
        text
    }

    /// The account a receipt holds; `None` where its header does not parse.
    /// A span line that does not parse is dropped, which can only leave lines
    /// unread — the direction a gate over this account may err in.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let mut header = lines.next()?.split('\u{1f}');
        let (Some(path), Some(digest), Some(total), None) =
            (header.next(), header.next(), header.next(), header.next())
        else {
            return None;
        };
        let mut account = Self::new(path, digest, total.parse().ok()?);
        account.spans = lines
            .filter_map(|line| {
                let (first, count) = line.split_once(' ')?;
                Some(Span {
                    first: first.parse().ok()?,
                    count: count.parse().ok()?,
                })
            })
            .collect();
        Some(account)
    }
}

/// The key a read of `absolute` is recorded under: repository-relative where
/// it lies under `root`, else as resolved.
#[must_use]
pub fn key(root: &Path, absolute: &Path) -> String {
    let canonical = crate::git::canonical(absolute);
    canonical
        .strip_prefix(crate::git::canonical(root))
        .map_or_else(
            |_| canonical.to_string_lossy().into_owned(),
            |relative| relative.to_string_lossy().into_owned(),
        )
}

/// How many of lines `1 ..= total` no span in `spans` covered.
#[must_use]
pub fn unread_of(total: u64, spans: &[Span]) -> u64 {
    let mut covered_spans: Vec<(u64, u64)> = spans
        .iter()
        .filter(|span| span.count > 0 && span.first >= 1 && span.first <= total)
        .map(|span| {
            (
                span.first,
                span.first.saturating_add(span.count - 1).min(total),
            )
        })
        .collect();
    covered_spans.sort_unstable();
    let mut covered = 0_u64;
    let mut reached = 0_u64;
    for (first, last) in covered_spans {
        let from = first.max(reached + 1);
        if last >= from {
            covered += last - from + 1;
            reached = last;
        }
    }
    total - covered
}

/// The source lines a read of a capture view returned, where the view holds a
/// read's content at view lines `from ..= to` and that content began at
/// source line `source_first`: the read's span clipped to the content and
/// shifted onto the source. `None` where the read returned none of the content.
#[must_use]
pub fn through_view(from: u64, to: u64, source_first: u64, read: Span) -> Option<Span> {
    if read.count == 0 || from == 0 || to < from {
        return None;
    }
    let read_last = read.first.saturating_add(read.count - 1);
    let first = read.first.max(from);
    let last = read_last.min(to);
    (first <= last).then(|| Span {
        first: source_first + (first - from),
        count: last - first + 1,
    })
}

/// The 16-hex-digit digest a receipt name keys on.
fn short(text: &str) -> String {
    crate::digest::sha256_hex(text.as_bytes())[..16].to_owned()
}

fn receipt_path(git_dir: &Path, context: &str, path: &str) -> PathBuf {
    git_dir
        .join("batten-receipts")
        .join(format!("{PREFIX}{}.{}", short(path), short(context)))
}

/// Record that `context` read `span` of `path` while the file digested to
/// `digest` and had `total` lines.
///
/// # Errors
///
/// When the receipt directory cannot be written.
pub fn note(
    files: &dyn Files,
    git_dir: &Path,
    context: &str,
    path: &str,
    (digest, total, span): (&str, u64, Span),
) -> std::io::Result<()> {
    let receipt = receipt_path(git_dir, context, path);
    let held = files
        .source_text(&receipt)
        .ok()
        .and_then(|text| Account::parse(&text))
        .filter(|account| account.path == path)
        .unwrap_or_else(|| Account::new(path, digest, total));
    if let Some(dir) = receipt.parent() {
        files.create_dir_all(dir)?;
    }
    files.replace(
        &receipt,
        held.with_read(digest, total, span).render().as_bytes(),
    )
}

/// Every account `context` holds.
///
/// # Errors
///
/// When the receipt directory exists and cannot be listed.
pub fn accounts(files: &dyn Files, git_dir: &Path, context: &str) -> std::io::Result<Vec<Account>> {
    let dir = git_dir.join("batten-receipts");
    let mut accounts: Vec<Account> = held_receipts(files, &dir, context)?
        .into_iter()
        .filter_map(|name| files.source_text(&dir.join(name)).ok())
        .filter_map(|text| Account::parse(&text))
        .collect();
    accounts.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(accounts)
}

/// The names of the receipts `context` holds in `dir`; none when `dir` is
/// absent.
fn held_receipts(files: &dyn Files, dir: &Path, context: &str) -> std::io::Result<Vec<String>> {
    let suffix = format!(".{}", short(context));
    let names = match files.list(dir) {
        Ok(names) => names,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    Ok(names
        .into_iter()
        .filter(|name| name.starts_with(PREFIX) && name.ends_with(&suffix))
        .collect())
}

/// Drop every account `context` holds, for a startup, `/clear` or compaction.
///
/// # Errors
///
/// When the receipt directory exists and cannot be listed, or a receipt
/// cannot be removed.
pub fn forget_context(files: &dyn Files, git_dir: &Path, context: &str) -> std::io::Result<()> {
    let dir = git_dir.join("batten-receipts");
    for name in held_receipts(files, &dir, context)? {
        files.remove_file(&dir.join(name))?;
    }
    Ok(())
}

/// The fact a policy module reads: per file the session read, how many of its
/// lines no read returned and whether it has changed since it was read (its
/// digest now differs, or it is gone). A file the session never read is
/// absent, which a module reads as wholly unread.
#[must_use]
pub fn fact(files: &dyn Files, accounts: &[Account], root: &Path) -> batten_facts::json::Value {
    let mut out = batten_facts::json::Map::new();
    for account in accounts {
        let now = files
            .open(&root.join(&account.path))
            .and_then(crate::digest::sha256_hex_of)
            .ok();
        out.insert(
            account.path.clone(),
            batten_facts::json::json!({
                "unread": account.unread(),
                "changed": now.as_deref() != Some(account.digest.as_str()),
            }),
        );
    }
    batten_facts::json::Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::{Account, Span, accounts, forget_context, note};
    use std::path::Path;

    fn span(first: u64, count: u64) -> Span {
        Span { first, count }
    }

    /// Fails by: overlapping or adjacent spans counted twice, or a span past
    /// the end credited beyond the file.
    #[test]
    fn unread_is_the_lines_no_span_covered() {
        let account = Account::new("a.md", "d", 10)
            .with_read("d", 10, span(1, 4))
            .with_read("d", 10, span(3, 4))
            .with_read("d", 10, span(9, 50));
        assert_eq!(account.unread(), 2, "lines 7 and 8");
        assert_eq!(Account::new("a.md", "d", 10).unread(), 10);
        assert_eq!(
            Account::new("a.md", "d", 3)
                .with_read("d", 3, span(1, 3))
                .unread(),
            0
        );
    }

    /// Fails by: lines read of an older text credited to the newer one.
    #[test]
    fn a_read_of_another_text_starts_the_account_over() {
        let account = Account::new("a.md", "old", 4)
            .with_read("old", 4, span(1, 4))
            .with_read("new", 4, span(1, 2));
        assert_eq!(account.digest, "new");
        assert_eq!(account.unread(), 2);
        let longer = account.with_read("new", 6, span(1, 2));
        assert_eq!(longer.spans, vec![span(1, 2)]);
    }

    /// Fails by: a view line outside the content credited, or the content's
    /// lines not shifted onto the source's numbering.
    #[test]
    fn a_read_of_a_view_maps_onto_the_source_lines_it_holds() {
        // The view holds source lines 40..=49 at view lines 2..=11.
        assert_eq!(
            super::through_view(2, 11, 40, span(1, 3)),
            Some(span(40, 2))
        );
        assert_eq!(
            super::through_view(2, 11, 40, span(5, 100)),
            Some(span(43, 7))
        );
        assert_eq!(super::through_view(2, 11, 40, span(12, 5)), None);
        assert_eq!(super::through_view(2, 11, 40, span(1, 1)), None);
    }

    /// Fails by: a receipt that does not round-trip, or a broken header read
    /// as an account.
    #[test]
    fn a_receipt_round_trips_and_a_broken_header_is_none() {
        let account = Account::new("rules/rust.md", "abc", 7)
            .with_read("abc", 7, span(1, 3))
            .with_read("abc", 7, span(5, 3));
        assert_eq!(Account::parse(&account.render()), Some(account));
        assert_eq!(Account::parse("only-a-path\n1 2\n"), None);
        assert_eq!(Account::parse(""), None);
    }

    /// Fails by: a read not kept across calls, another session's receipts
    /// listed or forgotten with this one's, or an absent store not read as
    /// empty.
    #[test]
    fn a_sessions_reads_are_kept_listed_and_forgotten_alone() -> std::io::Result<()> {
        let files = crate::fsio::memory::Memory::new();
        let git_dir = Path::new("/session-reads/.git");
        assert_eq!(accounts(&files, git_dir, "mine")?, vec![]);
        note(&files, git_dir, "mine", "a.md", ("d", 9, span(1, 3)))?;
        note(&files, git_dir, "mine", "a.md", ("d", 9, span(4, 6)))?;
        note(&files, git_dir, "theirs", "a.md", ("d", 9, span(1, 9)))?;
        let mine = accounts(&files, git_dir, "mine")?;
        assert_eq!(
            mine.iter().map(Account::unread).collect::<Vec<_>>(),
            vec![0]
        );
        forget_context(&files, git_dir, "mine")?;
        assert_eq!(accounts(&files, git_dir, "mine")?, vec![]);
        assert_eq!(accounts(&files, git_dir, "theirs")?.len(), 1);
        Ok(())
    }
}
