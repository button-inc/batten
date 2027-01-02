//! A rule's history, and the gate that makes reading it the price of changing it
//! (CLOUD-2144).
//!
//! # The failure this closes
//!
//! A rule's reasons live in the comment block above its row, the class paragraph
//! beside it and the commits that shaped it — and nothing linked them to the rule
//! or checked that anyone read them. So a row could be rewritten by a context
//! that never saw why it existed, which is how a gate's prose decays.
//!
//! # The shape
//!
//! * **The owner map.** A row of the config authority owns its own lines, the
//!   comment block directly above its header, and the sub-tables that follow it
//!   (`[[rule.*]]` under a rule, `[[verdict.route]]` under a class). An id-less
//!   row — `[[mint]]`, `[pattern]`, a plain section — owns nothing gated.
//! * **The digest is of the owned text at HEAD.** A commit that changes the row
//!   changes it; the agent's own uncommitted edits do not, so a context that read
//!   the history can make several edits. The gate never walks history: that
//!   costs about a second per row, far over the hook budget.
//! * **The receipt is per context.** One file per (row, context), so one
//!   session's read never admits another's edit, and a compaction drops this
//!   context's reads because what was read left the window with it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// The most bytes `--history` prints for one row: about 2,000 tokens at bytes/4.
pub const HISTORY_BYTES: usize = 8_000;

/// Whether an entry of `entry` bytes still fits after `used` bytes of the
/// change list: the one comparison both the full-message choice and the cut
/// make, so the two can never disagree about where the cap falls.
#[must_use]
pub const fn within_cap(used: usize, entry: usize) -> bool {
    used + entry <= HISTORY_BYTES
}

/// How many commits that changed a row a history read walks back to.
const CHANGES_MAX: usize = 12;

/// How many of the newest changes print their whole message, not just a subject.
const FULL_MESSAGES: usize = 3;

/// One region of the config authority and the id it is gated under, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The `id` of the `[[rule]]` or `[[verdict]]` row, or `None` where the
    /// region is not a gated row.
    pub id: Option<String>,
    /// The first byte the row owns: the start of its leading comment block.
    pub start: usize,
    /// One past the last byte it owns.
    pub end: usize,
}

/// What a header line opens.
enum Opens {
    /// A gated row of this kind.
    Gated(&'static str),
    /// A sub-table of the gated row of this kind that precedes it.
    Child(&'static str),
    /// Anything else, which owns nothing gated.
    Other,
}

fn opens(header: &str) -> Opens {
    match header {
        "[[rule]]" => Opens::Gated("rule"),
        "[[verdict]]" => Opens::Gated("verdict"),
        _ if header.starts_with("[[rule.") || header.starts_with("[rule.") => Opens::Child("rule"),
        _ if header.starts_with("[[verdict.") || header.starts_with("[verdict.") => {
            Opens::Child("verdict")
        }
        _ => Opens::Other,
    }
}

/// Every row of `text`, in order, covering it end to end.
#[must_use]
pub fn rows(text: &str) -> Vec<Row> {
    // (byte offset, line) pairs, so every boundary below is a byte offset.
    let mut lines: Vec<(usize, &str)> = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        lines.push((at, line));
        at += line.len();
    }
    let mut rows: Vec<Row> = Vec::new();
    let mut kinds: Vec<Option<&'static str>> = Vec::new();
    for (index, &(_, line)) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            let header = trimmed.split('#').next().unwrap_or(trimmed).trim();
            match opens(header) {
                Opens::Child(kind) if kinds.last().copied().flatten() == Some(kind) => {}
                opened => {
                    // THE COMMENT BLOCK ABOVE A HEADER IS THE ROW'S OWN: it starts
                    // after the last content line before the header.
                    let start = comment_start(&lines, index);
                    if let Some(previous) = rows.last_mut() {
                        previous.end = start;
                    }
                    let id = match opened {
                        Opens::Gated(_) => row_id(&lines[index + 1..]),
                        _ => None,
                    };
                    kinds.push(match opened {
                        Opens::Gated(kind) => Some(kind),
                        _ => None,
                    });
                    rows.push(Row {
                        id,
                        start,
                        end: text.len(),
                    });
                }
            }
        }
    }
    if rows.first().is_none_or(|first| first.start > 0) {
        let end = rows.first().map_or(text.len(), |first| first.start);
        rows.insert(
            0,
            Row {
                id: None,
                start: 0,
                end,
            },
        );
    }
    rows
}

/// The first byte of the comment block directly above line `index`.
///
/// No floor at the last content line: the walk stops at the first line that is
/// not a comment, and every content line, blank and header is such a line.
fn comment_start(lines: &[(usize, &str)], index: usize) -> usize {
    let mut start = lines[index].0;
    for &(offset, line) in lines[..index].iter().rev() {
        if !line.trim().starts_with('#') {
            break;
        }
        start = offset;
    }
    start
}

/// The `id = "…"` a row declares before its next header.
fn row_id(after_header: &[(usize, &str)]) -> Option<String> {
    for &(_, line) in after_header {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            return None;
        }
        if let Some(value) = trimmed.strip_prefix("id") {
            let value = value.trim_start().strip_prefix('=')?.trim();
            let parsed: toml::Value = toml::from_str(&format!("v = {value}")).ok()?;
            return parsed.get("v")?.as_str().map(str::to_owned);
        }
    }
    None
}

/// The gated ids whose rows a change over `ranges` touches.
///
/// A range is `[start, end)` in `text`. An empty range is an insertion: it is
/// owned only when it falls strictly inside a row, because an insertion at a
/// row's boundary is new text between rows — a new row, which owes no history.
#[must_use]
pub fn owner_of(text: &str, ranges: &[(usize, usize)]) -> BTreeSet<String> {
    let mut owners = BTreeSet::new();
    for row in rows(text) {
        let Some(id) = row.id else { continue };
        let touched = ranges.iter().any(|&(start, end)| {
            if start == end {
                row.start < start && start < row.end
            } else {
                row.start < end && start < row.end
            }
        });
        if touched {
            owners.insert(id);
        }
    }
    owners
}

/// The text every row gated under `id` owns, concatenated, or `None` where no
/// row declares it — a new row.
#[must_use]
pub fn owned_text(text: &str, id: &str) -> Option<String> {
    let owned: String = rows(text)
        .into_iter()
        .filter(|row| row.id.as_deref() == Some(id))
        .map(|row| &text[row.start..row.end])
        .collect();
    (!owned.is_empty()).then_some(owned)
}

/// The digest a history receipt is checked against.
#[must_use]
pub fn digest(owned: &str) -> String {
    crate::digest::sha256_hex(owned.as_bytes())
}

/// The byte ranges in `current` that a write replaces.
///
/// `content` is a whole-file write; `spans` an edit's old/new pairs. `None` is
/// could-not-look — an old span not found in the file — which the gate allows,
/// because a gate that cannot locate the change must not refuse every change.
#[must_use]
pub fn changed_ranges(
    current: &str,
    content: Option<&str>,
    spans: &[(String, String, bool)],
) -> Option<Vec<(usize, usize)>> {
    if let Some(new) = content {
        let prefix = current
            .bytes()
            .zip(new.bytes())
            .take_while(|(left, right)| left == right)
            .count();
        let suffix = current[prefix..]
            .bytes()
            .rev()
            .zip(new[prefix.min(new.len())..].bytes().rev())
            .take_while(|(left, right)| left == right)
            .count();
        if prefix == current.len() && prefix == new.len() {
            return Some(Vec::new());
        }
        return Some(vec![(prefix, current.len() - suffix)]);
    }
    let mut ranges = Vec::new();
    for (old, _, replace_all) in spans {
        if old.is_empty() {
            return None;
        }
        let found: Vec<usize> = current
            .match_indices(old.as_str())
            .map(|(at, _)| at)
            .collect();
        let first = *found.first()?;
        let starts = if *replace_all { found } else { vec![first] };
        ranges.extend(starts.into_iter().map(|at| (at, at + old.len())));
    }
    Some(ranges)
}

/// The receipt file for one (row, context) pair.
fn receipt_path(git_dir: &Path, id: &str, context: &str) -> PathBuf {
    let short = |text: &str| crate::digest::sha256_hex(text.as_bytes())[..16].to_owned();
    git_dir
        .join("batten-receipts")
        .join(format!("history-read.{}.{}", short(id), short(context)))
}

/// Record that `context` read `id`'s history while its owned text digested to
/// `digest`.
///
/// # Errors
///
/// When the receipt directory cannot be written.
pub fn record_read(
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
    context: &str,
    id: &str,
    digest: &str,
    now: u64,
) -> std::io::Result<()> {
    let path = receipt_path(git_dir, id, context);
    if let Some(dir) = path.parent() {
        files.create_dir_all(dir)?;
    }
    files.replace(&path, format!("{id}\x1f{digest}\x1f{now}\n").as_bytes())
}

/// Whether `context` holds a read of `id`'s history at `digest`.
#[must_use]
pub fn admits(
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
    context: &str,
    id: &str,
    digest: &str,
) -> bool {
    files
        .source_text(&receipt_path(git_dir, id, context))
        .ok()
        .and_then(|body| body.split('\x1f').nth(1).map(str::to_owned))
        .is_some_and(|held| held == digest)
}

/// Drop every history read `context` holds, for a compaction, clear or startup.
///
/// # Errors
///
/// When the receipt directory exists and cannot be listed.
pub fn forget_context(
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
    context: &str,
) -> std::io::Result<()> {
    let dir = git_dir.join("batten-receipts");
    let Ok(names) = files.list(&dir) else {
        return Ok(());
    };
    let suffix = format!(".{}", &crate::digest::sha256_hex(context.as_bytes())[..16]);
    for name in names {
        if name.starts_with("history-read.") && name.ends_with(&suffix) {
            files.remove_file(&dir.join(name))?;
        }
    }
    Ok(())
}

/// The gated ids a write to the config authority touches that `context` has not
/// read the current history of.
///
/// `head` is the authority's text at `HEAD`; `current` the working text the
/// ranges index. An id absent at `HEAD` is a new row and owes nothing.
#[must_use]
pub fn unread(
    files: &dyn crate::fsio::files::Files,
    git_dir: &Path,
    context: &str,
    head: &str,
    current: &str,
    ranges: &[(usize, usize)],
) -> Vec<String> {
    let owned_at_head = |id: &str| owned_text(head, id).unwrap_or_default();
    owner_of(current, ranges)
        .into_iter()
        .filter(|id| owned_text(head, id).is_some())
        .filter(|id| !admits(files, git_dir, context, id, &digest(&owned_at_head(id))))
        .collect()
}

/// The histories one `batten policy explain <id>… --history` call prints.
///
/// ONE WALK PER CALL, NOT PER ROW. A sweep reads many rows' histories at once,
/// and one squash commit commonly changed all of them: re-reading every version
/// of the authority per row cost seconds each, and re-printing that commit's
/// whole message under every row it touched cost about 2,000 tokens a row for
/// nothing new. So the versions are walked once, each version's text is read
/// once, and a commit's message prints in full the first time only.
#[derive(Debug)]
pub struct Assembler<'a> {
    /// The run's environment: the authority's history is read from the
    /// repository it finds, never the process's (AU30).
    env: &'a batten_ambient::host::HostEnv,
    root: &'a Path,
    config: &'a str,
    head: String,
    versions: Vec<(String, String)>,
    texts: std::collections::HashMap<String, Option<String>>,
    shown: BTreeSet<String>,
}

impl<'a> Assembler<'a> {
    /// Reads the authority at `HEAD` and lists the commits that changed it.
    ///
    /// # Errors
    ///
    /// When the authority cannot be read at `HEAD`, or its history cannot be
    /// walked (a shallow clone).
    pub fn new(
        env: &'a batten_ambient::host::HostEnv,
        root: &'a Path,
        config: &'a str,
    ) -> anyhow::Result<Self> {
        Ok(Self {
            env,
            root,
            config,
            head: crate::git::show(env, root, "HEAD", config)?,
            versions: crate::git::path_changes(env, root, config)?,
            texts: std::collections::HashMap::new(),
            shown: BTreeSet::new(),
        })
    }

    /// One row's owned text at the `index`th version, read at most once a call.
    fn owned_at(&mut self, index: usize, id: &str) -> Option<String> {
        let sha = self.versions.get(index)?.0.clone();
        let (env, root, config) = (self.env, self.root, self.config);
        self.texts
            .entry(sha)
            .or_insert_with_key(|sha| crate::git::show(env, root, sha, config).ok())
            .as_deref()
            .and_then(|text| owned_text(text, id))
    }

    /// The history printed for one row, or `None` when `HEAD` declares no such id.
    ///
    /// The row as it stands at `HEAD` (its comment block, keys and class
    /// paragraph), then the commits that changed it, newest first: the newest
    /// few in full unless this call already printed them, the rest as
    /// `sha subject`, capped at [`HISTORY_BYTES`].
    pub fn assemble(&mut self, id: &str) -> Option<String> {
        let now = owned_text(&self.head, id)?;
        let mut out = format!("{}\n", now.trim_end());
        // THE CAP BOUNDS THE CHANGES, NOT THE ROW: a row whose own comment block
        // filled it printed "… N older change(s) not shown" and no change at all,
        // which is the history read failing on the rows that carry the most.
        let row = out.len();
        let mut changes: Vec<(String, String)> = Vec::new();
        for index in 0..self.versions.len() {
            let here = self.owned_at(index, id);
            let before = self.owned_at(index + 1, id);
            if here != before {
                changes.push(self.versions[index].clone());
            }
            if before.is_none() || changes.len() >= CHANGES_MAX {
                break;
            }
        }
        if !changes.is_empty() {
            out.push_str("\nchanged by, newest first:\n");
        }
        for (index, (sha, subject)) in changes.iter().enumerate() {
            let short = &sha[..sha.len().min(10)];
            // A FULL MESSAGE THAT WOULD NOT FIT FALLS BACK TO ITS SUBJECT rather than
            // ending the list: a row whose newest change is one long squash would
            // otherwise print no change at all.
            let fits = |entry_len: usize| within_cap(out.len() - row, entry_len);
            let message = (!self.shown.contains(sha) && index < FULL_MESSAGES).then(|| {
                crate::git::message_of(self.env, self.root, sha).unwrap_or_else(|_| subject.clone())
            });
            let full = message
                .as_ref()
                .is_some_and(|message| fits(short.len() + message.trim_end().len() + 3));
            let entry = if self.shown.contains(sha) {
                format!("{short} {subject} (printed above)\n")
            } else if let Some(message) = message.as_ref().filter(|_| full) {
                format!("\n{short}\n{}\n", message.trim_end())
            } else {
                format!("{short} {subject}\n")
            };
            if !fits(entry.len()) {
                let unshown = changes.len() - index;
                out.push_str("… ");
                out.push_str(&unshown.to_string());
                out.push_str(" older change(s) not shown\n");
                break;
            }
            // MARKED ONLY ONCE IT IS IN THE OUTPUT: a message the cap cut was
            // never printed, so a later row must not point at it as if it were.
            if full {
                self.shown.insert(sha.clone());
            }
            out.push_str(&entry);
        }
        Some(out)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    #[cfg(test)]
    const CONFIG: &str = "\
version = 1

# Why the first rule exists.
[[rule]]
id = \"first rule\"
kind = \"x\"

[[rule.conserves]]
case = \"a\"

[[mint]]
name = \"m\"

# The class.
[[verdict]]
id = \"some class\"
gloss = \"g\"

[[verdict.route]]
id = \"r\"
";

    fn at(text: &str) -> usize {
        CONFIG.find(text).expect("the fixture carries it")
    }

    /// The cap is inclusive: an entry ending exactly on it is printed, and one
    /// byte past it is the first that is not.
    #[test]
    fn an_entry_ending_on_the_cap_fits_and_one_byte_more_does_not() {
        assert!(within_cap(HISTORY_BYTES - 5, 5));
        assert!(within_cap(0, HISTORY_BYTES));
        assert!(!within_cap(HISTORY_BYTES - 5, 6));
        assert!(!within_cap(1, HISTORY_BYTES));
    }

    #[test]
    fn owner_of_maps_a_toml_hunk_to_its_rule_id() {
        let in_rule = at("kind = \"x\"");
        assert_eq!(
            owner_of(CONFIG, &[(in_rule, in_rule + 3)]),
            BTreeSet::from(["first rule".to_owned()])
        );
        let comment = at("# Why the first");
        assert!(
            owner_of(CONFIG, &[(comment, comment + 5)]).contains("first rule"),
            "a row owns the comment block above it"
        );
        let child = at("case = \"a\"");
        assert!(owner_of(CONFIG, &[(child, child + 4)]).contains("first rule"));
        let route = at("id = \"r\"");
        assert!(owner_of(CONFIG, &[(route, route + 4)]).contains("some class"));
        let mint = at("name = \"m\"");
        assert!(
            owner_of(CONFIG, &[(mint, mint + 4)]).is_empty(),
            "an id-less row"
        );
        let version = at("version");
        assert!(owner_of(CONFIG, &[(version, version + 3)]).is_empty());
    }

    #[test]
    fn owned_text_is_a_rows_comment_and_its_children() {
        let owned = owned_text(CONFIG, "first rule").expect("declared");
        assert!(owned.starts_with("# Why the first rule exists."), "{owned}");
        assert!(owned.contains("case = \"a\""), "{owned}");
        assert!(!owned.contains("[[mint]]"), "{owned}");
        assert_eq!(owned_text(CONFIG, "no such row"), None);
    }

    #[test]
    fn an_edit_span_is_located_and_an_unfound_one_is_could_not_look() {
        let spans = vec![("kind = \"x\"".to_owned(), "kind = \"y\"".to_owned(), false)];
        let ranges = changed_ranges(CONFIG, None, &spans).expect("found");
        assert_eq!(ranges, vec![(at("kind = \"x\""), at("kind = \"x\"") + 10)]);
        let missing = vec![("absent".to_owned(), "x".to_owned(), false)];
        assert_eq!(changed_ranges(CONFIG, None, &missing), None);
    }

    #[test]
    fn a_whole_file_write_is_the_span_between_its_common_ends() {
        let new = CONFIG.replace("kind = \"x\"", "kind = \"yy\"");
        let ranges = changed_ranges(CONFIG, Some(&new), &[]).expect("a write");
        assert_eq!(
            owner_of(CONFIG, &ranges),
            BTreeSet::from(["first rule".to_owned()])
        );
    }

    /// Two rows back to back, the second's comment block directly under the
    /// first's last key, with a prelude before either.
    const TWO: &str = "\
v = 1
[[rule]]
id = \"a\"
x = 1
# about b
[[rule]]
id = \"b\"
";

    fn row(id: Option<&str>, start: usize, end: usize) -> Row {
        Row {
            id: id.map(str::to_owned),
            start,
            end,
        }
    }

    #[test]
    fn a_comment_directly_under_content_is_the_next_rows_own() {
        let a = TWO.find("[[rule]]").expect("a");
        let b = TWO.find("# about b").expect("b");
        assert_eq!(
            rows(TWO),
            vec![
                row(None, 0, a),
                row(Some("a"), a, b),
                row(Some("b"), b, TWO.len())
            ]
        );
        let bare = &TWO[a..];
        assert_eq!(
            rows(bare).len(),
            2,
            "no empty prelude before a leading header"
        );
    }

    #[test]
    fn only_a_child_of_the_preceding_kind_is_absorbed() {
        let text = "[[verdict]]\nid = \"v\"\n[board]\nx = 1\n[[rule]]\nid = \"r\"\n[[verdict.route]]\nid = \"q\"\n";
        let ids: Vec<Option<String>> = rows(text).into_iter().map(|row| row.id).collect();
        assert_eq!(
            ids,
            [Some("v".to_owned()), None, Some("r".to_owned()), None]
        );
    }

    #[test]
    fn an_insertion_is_owned_strictly_inside_a_row_and_a_range_by_overlap() {
        let b = TWO.find("# about b").expect("b");
        let owners = |ranges: &[(usize, usize)]| -> Vec<String> {
            owner_of(TWO, ranges).into_iter().collect()
        };
        assert!(
            owners(&[(b, b)]).is_empty(),
            "a boundary insertion is a new row"
        );
        assert_eq!(owners(&[(b + 2, b + 2)]), ["b"]);
        assert_eq!(owners(&[(b + 1, b + 3)]), ["b"]);
        assert_eq!(owners(&[(b - 3, b)]), ["a"]);
        assert_eq!(owners(&[(b, b + 1)]), ["b"]);
    }

    #[test]
    fn a_whole_file_write_is_cut_to_its_differing_middle() {
        assert_eq!(
            changed_ranges("abcX", Some("abcY"), &[]),
            Some(vec![(3, 4)])
        );
        assert_eq!(
            changed_ranges("Xabc", Some("Yabc"), &[]),
            Some(vec![(0, 1)])
        );
        assert_eq!(changed_ranges("abc", Some("abcd"), &[]), Some(vec![(3, 3)]));
        assert_eq!(changed_ranges("abc", Some("abc"), &[]), Some(Vec::new()));
    }

    /// Fails by: a context's reads surviving its expiry, another context's
    /// reads expired with it, or a read admitted at a digest it was not taken
    /// at.
    #[test]
    fn forgetting_one_context_keeps_anothers_reads() {
        let files = crate::fsio::memory::Memory::new();
        let git_dir = Path::new("/git");
        record_read(&files, git_dir, "one", "a", "d", 0).expect("recorded");
        record_read(&files, git_dir, "two", "a", "d", 0).expect("recorded");
        assert!(
            !admits(&files, git_dir, "two", "a", "other"),
            "another digest"
        );
        forget_context(&files, git_dir, "one").expect("forgotten");
        assert!(!admits(&files, git_dir, "one", "a", "d"));
        assert!(admits(&files, git_dir, "two", "a", "d"));
    }

    /// A repository whose `batten.toml` went through `versions`, oldest first,
    /// each committed with its message.
    fn repo(name: &str, versions: &[(&str, &str)]) -> std::path::PathBuf {
        let dir = crate::scratch::scratch(name);
        crate::gitwrite::init_on_main(&dir).expect("a repository");
        for (text, message) in versions {
            std::fs::write(dir.join("batten.toml"), text).expect("the config");
            crate::gitwrite::commit_paths(&dir, &["batten.toml".to_owned()], message)
                .expect("a commit");
        }
        dir
    }

    fn rule(body: &str) -> String {
        format!("v = 1\n[[rule]]\nid = \"a\"\nx = \"{body}\"\n")
    }

    fn assembled(dir: &Path) -> String {
        Assembler::new(
            &batten_ambient::host::HostEnv::default().sealed(),
            dir,
            "batten.toml",
        )
        .expect("the history walks")
        .assemble("a")
        .expect("the row is declared")
    }

    /// A ROW'S HISTORY IS WALKED UNDER THE RUN'S CEILING (26 Dec, ring HI1,
    /// CLOUD-2904): the authority's versions are read from the repository the
    /// run's own environment finds.
    ///
    /// Fails by: the assembler handing git the process slot instead of the
    /// environment it borrows — the fenced walk then passes its ceiling and
    /// reads a history its run cannot see. Red only with both of `new`'s
    /// reads planted: either one alone still errors, the other read fenced.
    #[test]
    fn a_rows_history_is_walked_under_the_runs_ceiling() {
        let dir = repo("history-ceiling", &[(&rule("1"), "created")]);
        let nested = dir.join("a").join("b");
        std::fs::create_dir_all(&nested).expect("nested");
        let open = batten_ambient::host::HostEnv::default().sealed();
        let fenced = open.clone().set(
            "GIT_CEILING_DIRECTORIES",
            dir.join("a").display().to_string(),
        );
        assert!(
            Assembler::new(&open, &nested, "batten.toml").is_ok(),
            "the premise: an unfenced run walks the history"
        );
        assert!(
            Assembler::new(&fenced, &nested, "batten.toml").is_err(),
            "the run's own ceiling fences the repository"
        );
    }

    #[test]
    fn the_newest_three_changes_print_whole_and_the_rest_by_subject() {
        let texts: Vec<String> = (1..=4).map(|n| rule(&n.to_string())).collect();
        let messages = ["change 1", "change 2", "change 3", "change 4"];
        let versions: Vec<(&str, &str)> = texts.iter().map(String::as_str).zip(messages).collect();
        let out = assembled(&repo("history-four", &versions));
        assert!(out.contains("\nchanged by, newest first:\n"), "{out}");
        for whole in ["change 4", "change 3", "change 2"] {
            assert!(out.contains(&format!("\n{whole}\n")), "{out}");
        }
        assert!(out.ends_with(" change 1\n"), "{out}");
    }

    #[test]
    fn the_walk_stops_where_the_row_did_not_exist() {
        let gone = "v = 1\n".to_owned();
        let (old, new) = (rule("old"), rule("new"));
        let out = assembled(&repo(
            "history-recreated",
            &[(&old, "created"), (&gone, "removed"), (&new, "recreated")],
        ));
        assert_eq!(out.matches("created").count(), 1, "{out}");
        assert!(!out.contains("removed"), "{out}");
    }

    #[test]
    fn a_whole_message_just_past_the_cap_falls_back_to_its_subject() {
        let header = "\nchanged by, newest first:\n".len();
        // short sha, two newlines around the message and the one after it.
        let body = "x".repeat(HISTORY_BYTES - header - 10 - 3 + 2 - "subject\n\n".len());
        let message = format!("subject\n\n{body}");
        let out = assembled(&repo("history-borderline", &[(&rule("1"), &message)]));
        assert!(
            out.ends_with(" subject\n"),
            "{}",
            &out[out.len().saturating_sub(80)..]
        );
    }

    #[test]
    fn a_long_row_still_lists_its_change_and_a_cut_counts_what_it_left() {
        let long = format!(
            "v = 1\n# {}\n[[rule]]\nid = \"a\"\nx = \"1\"\n",
            "c".repeat(7_000)
        );
        let out = assembled(&repo("history-long-row", &[(&long, "short")]));
        assert!(
            out.ends_with("\nshort\n"),
            "{}",
            &out[out.len().saturating_sub(80)..]
        );
        let subject = "s".repeat(HISTORY_BYTES);
        let out = assembled(&repo(
            "history-cut",
            &[(&rule("1"), &subject), (&rule("2"), "newer")],
        ));
        assert!(
            out.ends_with("… 1 older change(s) not shown\n"),
            "{}",
            &out[out.len().saturating_sub(80)..]
        );
    }
}
