//! The `released` reading: which tracker rows a release tag shipped, and the two
//! facts that make shipping necessary but not sufficient for Done (CLOUD-174,
//! CLOUD-257, CLOUD-309), retired off `[tasks.released]`'s inline body under
//! CLOUD-843.
//!
//! # What retired into here, and what did not
//!
//! The body walked `git describe` and `git log` for the range, piped the payload
//! set through `jq` five times, ran `batten board check` as a child and grepped
//! its stderr for each id's rule. The walk is [`crate::git`]'s, in process; the
//! payload set is [`crate::board_check::payload_set`]'s one parse; and the board
//! gate is COMPOSED in process through [`crate::board_check::graph_findings`] —
//! its verdict forwarded, never its predicate copied, so no pull-request
//! spelling appears here. Every DECISION over the record — that a held or a
//! refused row in the review column must not move, and that a dangling blocker
//! is a property of the piped set rather than a refusal — is the
//! `tracker-hygiene` preset's `shipping-is-not-sufficient` module.
//!
//! # Repo-agnostic by construction (non-negotiable rule 1)
//!
//! The issue key is the consumer's `ready-issue-key` row through
//! [`crate::ready::Grammar`]; the hold marker a `[[pattern]]` row the caller
//! names; the review column `[board] review`. None is a literal here.
//!
//! # Could-not-look writes nothing
//!
//! A tag that does not exist, a set that is not payloads, a review-column
//! payload missing a key the board gate decides on — PRESENCE, never truthiness
//! — and a board gate that could not run are each a [`UsageError`], and the
//! caller has cleared the family first, so the store holds this answer or none.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use anyhow::Result;
use batten_facts::json::Value;
use regex::Regex;

use crate::board::Board;
use crate::error::UsageError;
use crate::pattern::NamedPattern;
use crate::ready::Grammar;

/// The record family this module writes, and the key the module reads.
pub const FAMILY: &str = "released";

/// The keys a review-column payload must CARRY for the board gate to answer
/// about it, each with the re-fetch that supplies it (CLOUD-783).
///
/// Checked here because the gate keys these absences to its `graph` pseudo-id,
/// which no per-row lookup matches: a payload without one would read as a row
/// nothing refused. One key per line, so a `#MUTANT` row can drop exactly one.
const REVIEW_KEYS: &[(&str, &str)] = &[
    ("attachments", "re-fetch with attachments included"),
    ("description", "re-fetch with the description included"),
    ("relations", "re-fetch with `includeRelations: true`"),
];

/// A could-not-look refusal, worded once.
/// The release glob a tag implies when the caller declares none: the tag's
/// literal prefix (everything before its first ASCII digit), then `*`. So `v1.2.0`
/// implies `v*` and `release-1.2.0` implies `release-*`; the version after the
/// prefix is still parsed, never matched by shape.
fn glob_of(tag: &str) -> String {
    let end = tag.find(|c: char| c.is_ascii_digit()).unwrap_or(tag.len());
    format!("{}*", &tag[..end])
}

fn refuse(why: &str) -> anyhow::Error {
    UsageError::raise(format!("record derive {FAMILY}: {why}. Nothing recorded."))
}

/// The composed board gate did not answer — never an empty report.
fn could_not_run(why: &anyhow::Error) -> anyhow::Error {
    refuse(&format!(
        "batten board check could not run ({why}); a gate that cannot run is not a pass"
    ))
}

/// Refuse an input key this reading does not take.
fn only(inputs: &BTreeMap<String, String>) -> Result<()> {
    match inputs
        .keys()
        .find(|key| !["tag", "hold", "released"].contains(&key.as_str()))
    {
        Some(key) => Err(refuse(&format!("reads no input `{key}`"))),
        None => Ok(()),
    }
}

/// A JSON value as `jq -r` renders it: a string bare, anything else as JSON.
fn text_of(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// One payload's `id`, or `None` where it carries none.
fn id_of(issue: &Value) -> Option<String> {
    issue.get("id").map(text_of).filter(|id| !id.is_empty())
}

/// The digits after an id's first `-`, for a byte-stable numeric order.
fn ordinal(id: &str) -> u64 {
    id.split_once('-')
        .map(|(_, rest)| {
            rest.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
        })
        .and_then(|digits| digits.parse().ok())
        .unwrap_or(0)
}

/// The rule a board-gate pointer line names for `id`: the leading `[a-z-]` run
/// of the word after it, or `None` where the line is another row's.
fn rule_for(line: &str, id: &str) -> Option<String> {
    let rest = line.strip_prefix(id)?.strip_prefix(' ')?;
    let rule: String = rest
        .chars()
        .take_while(|c| c.is_ascii_lowercase() || *c == '-')
        .collect();
    (!rule.is_empty()).then_some(rule)
}

/// The `released` record: the tag's range, every row it shipped, and for each
/// shipped row the caller piped, its column, its hold and every rule the board
/// gate raised for it.
///
/// Inputs: `tag`, the release tag, and `hold`, the `[[pattern]]` row naming the
/// marker a row puts in its own description to hold itself open. Stdin is the
/// payload set, or nothing: an empty stdin records what the tag shipped and
/// judges no row, which is clean — a pure-chore release ships no issue.
///
/// ```text
/// range     <prev>..<tag> | <tag>
/// shipped   <id>
/// issue     <id> <review|other> <held|free>
/// refusal   <id> <rule>
/// census    issues=<n>
/// ```
///
/// # Errors
///
/// A [`UsageError`] for each could-not-look this module's header names.
pub fn reading(
    cache: &crate::run_cache::ParseCache,
    inputs: &BTreeMap<String, String>,
    board: Option<&Board>,
    patterns: &[NamedPattern],
    root: &Path,
    stdin: &str,
) -> Result<String> {
    only(inputs)?;
    let tag = inputs
        .get("tag")
        .map(String::as_str)
        .filter(|tag| !tag.is_empty())
        .ok_or_else(|| refuse("needs `--input tag=<release tag>`"))?;
    // THE CONSUMER'S RELEASE GLOB (CLOUD-2906): the predecessor is the nearest
    // RELEASE under it, and a tag that is not one records no release. OPTIONAL,
    // so a caller written before the glob existed (`tag` and `hold` only) keeps
    // its call shape: absent, the glob is the tag's own literal prefix, which
    // names the consumer's vocabulary without the core naming any.
    let derived = glob_of(tag);
    let glob = inputs
        .get("released")
        .map(String::as_str)
        .filter(|glob| !glob.is_empty())
        .unwrap_or(&derived);
    if !crate::version::is_release_under(tag, glob) {
        return Err(refuse(&format!(
            "{tag} is not a release under `{glob}`: a pre-release or a tag that is not semver \
             ships nothing"
        )));
    }
    let hold = held_by(patterns, inputs)?;
    let tip = format!("refs/tags/{tag}");
    if crate::git::resolve_ref(&cache.env(), root, &tip)?.is_none() {
        return Err(refuse(&format!(
            "no such tag: {tag}. A tag that does not exist is a caller error, not an empty release"
        )));
    }
    let grammar = Grammar::resolve(patterns)?;
    let previous = crate::git::previous_tag(&cache.env(), root, tag, glob)?;
    let range = previous
        .as_deref()
        .map_or_else(|| tag.to_owned(), |prev| format!("{prev}..{tag}"));
    let hidden: Vec<String> = previous.iter().cloned().collect();
    let tips = [tip];
    let messages = crate::git::messages_reachable(&cache.env(), root, &tips, &hidden)?;
    let commits = crate::git::commits_reachable(&cache.env(), root, &tips, &hidden)?;
    let resolve = |sha: &str| {
        crate::git::resolve_ref(&cache.env(), root, &format!("{sha}^{{commit}}"))
            .ok()
            .flatten()
    };
    let release = Release {
        range: &range,
        messages: &messages,
        commits: &commits,
        resolve: &resolve,
    };
    judge(
        &release,
        &hold,
        (cache, &grammar),
        board,
        patterns,
        root,
        stdin,
    )
}

/// What one tag shipped, already read from history: the range it names, the
/// commit messages and full shas it adds, and how a payload's `commit` resolves.
///
/// The git half of [`reading`] fills it; [`judge`] decides over it, so the
/// decision is callable in process without a tagged repository (CLOUD-2904).
pub struct Release<'a> {
    /// `<previous>..<tag>`, or the tag alone when it is the first release.
    pub range: &'a str,
    /// Every commit message the range adds, concatenated.
    pub messages: &'a str,
    /// Every full sha the range adds.
    pub commits: &'a BTreeSet<String>,
    /// A payload `commit` to its full sha, `None` when it names no commit.
    pub resolve: &'a dyn Fn(&str) -> Option<String>,
}

impl std::fmt::Debug for Release<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Release")
            .field("range", &self.range)
            .field("commits", &self.commits.len())
            .finish_non_exhaustive()
    }
}

/// The `released` record over an already-read [`Release`]: the decision half of
/// [`reading`], with no git read of its own.
///
/// # Errors
///
/// A [`UsageError`] for an unreadable stdin, an undeclared review column, or a
/// review-column payload missing a key the board gate reads.
pub fn judge(
    release: &Release<'_>,
    hold: &Regex,
    (cache, grammar): (&crate::run_cache::ParseCache, &Grammar),
    board: Option<&Board>,
    patterns: &[NamedPattern],
    root: &Path,
    stdin: &str,
) -> Result<String> {
    let range = release.range;
    let messages = release.messages;
    let mut shipped: BTreeSet<(u64, String)> = grammar
        .keys_in(messages)
        .into_iter()
        .map(|key| key.to_string())
        .map(|key| (ordinal(&key), key))
        .collect();

    let mut record = String::new();
    writeln!(record, "range\t{range}")?;
    if stdin.trim().is_empty() {
        for (_, id) in &shipped {
            writeln!(record, "shipped\t{id}")?;
        }
        writeln!(record, "census\tissues=0")?;
        return Ok(record);
    }

    let set = payloads(stdin)?;
    let review = board
        .and_then(|board| board.review.as_deref())
        .ok_or_else(|| {
            refuse("`board.review` is not declared, so no row can be read as In Review")
        })?;
    let in_review = |issue: &&Value| issue.get("status").map(text_of).as_deref() == Some(review);
    require_review_keys(&set, &in_review)?;
    let declared = crate::board_check::Declared {
        board,
        patterns,
        grammar,
        cache,
        root,
    };
    let findings = match crate::board_check::graph_findings(&set, &declared) {
        Ok(findings) => findings,
        Err(why) => return Err(could_not_run(&why)),
    };

    let by_commit = shipped_by_commit(&set, release);
    shipped.extend(by_commit.into_iter().map(|id| (ordinal(&id), id)));

    let mut judged = 0usize;
    let mut rows = String::new();
    for (_, id) in &shipped {
        writeln!(record, "shipped\t{id}")?;
        // Shipped but not piped is not a finding: the caller chose the closure.
        let Some(issue) = set.iter().find(|issue| id_of(issue).as_deref() == Some(id)) else {
            continue;
        };
        let column = if in_review(&issue) { "review" } else { "other" };
        let body = issue.get("description").map_or_default(text_of);
        let marked = if hold.is_match(&body) { "held" } else { "free" };
        writeln!(rows, "issue\t{id}\t{column}\t{marked}")?;
        judged += 1;
        for rule in findings.iter().filter_map(|line| rule_for(line, id)) {
            writeln!(rows, "refusal\t{id}\t{rule}")?;
        }
    }
    record.push_str(&rows);
    writeln!(record, "census\tissues={judged}")?;
    Ok(record)
}

/// What the `tracker-hygiene` preset decides over one `released` record, in
/// process: [`crate::board_check::record_refusals`] for this family.
///
/// # Errors
///
/// As [`crate::board_check::record_refusals`].
pub fn refusals(record: &str) -> Result<Vec<crate::policy::Violation>> {
    crate::board_check::record_refusals(FAMILY, record)
}

/// The piped `get_issue` payloads, each carrying an `id` and a `status`, or
/// the refusal naming what stdin is not.
///
/// Apart from [`reading`] so the shape is a case of its own rather than one a
/// case reaches only past a tagged repository and the committed grammar
/// (CLOUD-2509).
fn payloads(stdin: &str) -> Result<Vec<Value>> {
    crate::board_check::payload_set(stdin)
        .filter(|set| {
            set.iter()
                .all(|issue| issue.get("id").is_some() && issue.get("status").is_some())
        })
        .ok_or_else(|| {
            refuse("stdin is not a set of get_issue payloads (need id and status per issue)")
        })
}

/// Refuse a review-column payload missing a key the board gate decides on —
/// PRESENCE, never truthiness: `[]` and `""` are data.
fn require_review_keys(set: &[Value], in_review: &dyn Fn(&&Value) -> bool) -> Result<()> {
    for (key, remedy) in REVIEW_KEYS {
        let missing: Vec<String> = set
            .iter()
            .filter(|issue| in_review(issue))
            .filter(|issue| issue.get(key).is_none())
            .filter_map(id_of)
            .collect();
        if !missing.is_empty() {
            return Err(refuse(&format!(
                "no `{key}` on In Review issue(s): {}. The board gate reads that key, so a \
                 payload without it cannot answer — {remedy}",
                missing.join(" ")
            )));
        }
    }
    Ok(())
}

/// The ids whose payload `commit` the range contains.
fn shipped_by_commit(set: &[Value], release: &Release<'_>) -> BTreeSet<String> {
    // THE SECOND WAY IN (CLOUD-260): a payload's `commit`, for work that landed
    // before every change carried its key. A sha that does not resolve is
    // supplementary evidence ignored, never fatal.
    let mut by_commit: BTreeSet<String> = BTreeSet::new();
    for issue in set {
        let (Some(id), Some(sha)) = (id_of(issue), issue.get("commit").map(text_of)) else {
            continue;
        };
        if sha.is_empty() || sha == "null" {
            continue;
        }
        if (release.resolve)(&sha).is_some_and(|full| release.commits.contains(&full)) {
            by_commit.insert(id);
        }
    }
    by_commit
}

/// The hold marker's declared row, compiled.
///
/// # Errors
///
/// A [`UsageError`] when `hold` is not an input, no row declares it, or the
/// row will not compile.
pub fn held_by(patterns: &[NamedPattern], inputs: &BTreeMap<String, String>) -> Result<Regex> {
    let id = inputs
        .get("hold")
        .ok_or_else(|| refuse("needs `--input hold=<[[pattern]] row>`"))?;
    let row = patterns
        .iter()
        .find(|row| &row.id == id)
        .ok_or_else(|| refuse(&format!("no `[[pattern]]` row declares `{id}`")))?;
    Regex::new(&row.regex)
        .map_err(|_| refuse(&format!("`[[pattern]]` row `{id}` will not compile")))
}

#[cfg(test)]
mod tests {
    use super::{Release, judge, only, ordinal, payloads, rule_for, shipped_by_commit};

    /// A release over `messages` and `commits`, each payload `commit` resolving
    /// to itself when it is one of `known`.
    fn release_of<'a>(
        messages: &'a str,
        commits: &'a std::collections::BTreeSet<String>,
        resolve: &'a dyn Fn(&str) -> Option<String>,
    ) -> Release<'a> {
        Release {
            range: "v0.0.1..v0.0.2",
            messages,
            commits,
            resolve,
        }
    }

    /// WITH NO STDIN THE RECORD IS WHAT THE TAG SHIPPED, by key, once each, in
    /// key order; a tag whose messages name no key ships nothing (CLOUD-2904,
    /// the `released::with_no_stdin…`, `…double_match…` and `…chore_only…`
    /// cases' reading, in process).
    ///
    /// Fails by: a key named twice reported twice, keys out of order, the
    /// range dropped, or a keyless tag reporting a shipment.
    #[test]
    fn with_no_stdin_the_record_is_what_the_tag_shipped_once_each() -> anyhow::Result<()> {
        let grammar = crate::ready::Grammar::resolve(&crate::ready::committed_patterns())?;
        let cache = crate::run_cache::ParseCache::off();
        let hold = regex::Regex::new("^never$")?;
        let commits = std::collections::BTreeSet::new();
        let none = |_: &str| None;
        let root = crate::fixture_root::fixture_root("released-judge");
        let record = |messages: &str| {
            judge(
                &release_of(messages, &commits, &none),
                &hold,
                (&cache, &grammar),
                None,
                &[],
                &root,
                "",
            )
        };
        assert_eq!(
            record("feat: b (CLOUD-3)\nfix: a (CLOUD-2)\nfix: again (CLOUD-2)\n")?,
            "range\tv0.0.1..v0.0.2\nshipped\tCLOUD-2\nshipped\tCLOUD-3\ncensus\tissues=0\n"
        );
        assert_eq!(
            record("chore: tidy\n")?,
            "range\tv0.0.1..v0.0.2\ncensus\tissues=0\n"
        );
        Ok(())
    }

    /// A PAYLOAD'S COMMIT IS A SECOND WAY IN (CLOUD-260): an id ships when its
    /// `commit` resolves to a sha the range adds; one the range does not add,
    /// or that resolves to nothing, is ignored, never fatal.
    ///
    /// Fails by: an unresolved or out-of-range commit shipping its issue, or an
    /// in-range one not shipping it.
    #[test]
    fn a_payload_commit_the_range_adds_ships_its_issue() -> anyhow::Result<()> {
        let commits: std::collections::BTreeSet<String> = ["aaaa".to_owned()].into_iter().collect();
        let resolve = |sha: &str| ["aaaa", "bbbb"].contains(&sha).then(|| sha.to_owned());
        let release = release_of("", &commits, &resolve);
        let set: Vec<batten_facts::json::Value> = batten_facts::json::from_str(
            r#"[{"id":"CLOUD-1","commit":"aaaa"},{"id":"CLOUD-2","commit":"bbbb"},
                {"id":"CLOUD-3","commit":"zzzz"},{"id":"CLOUD-4","commit":""},{"id":"CLOUD-5"}]"#,
        )?;
        let shipped: Vec<String> = shipped_by_commit(&set, &release).into_iter().collect();
        assert_eq!(shipped, ["CLOUD-1"]);
        Ok(())
    }
    #[cfg(test)]
    #[test]
    fn a_payload_set_needs_an_id_and_a_status_on_every_issue() {
        assert_eq!(
            payloads(r#"[{"id":"A-1","status":"Done"},{"id":"A-2","status":""}]"#)
                .map(|set| set.len())
                .ok(),
            Some(2)
        );
        for malformed in [
            r#"[{"id":"A-1"}]"#,
            r#"[{"status":"Done"}]"#,
            r#"[{"id":"A-1","status":"Done"},{"id":"A-2"}]"#,
        ] {
            let refused = payloads(malformed)
                .map(|_| ())
                .err()
                .map(|err| err.to_string());
            assert!(
                refused
                    .as_deref()
                    .is_some_and(|why| why.contains("not a set of get_issue payloads")),
                "{malformed}: {refused:?}"
            );
        }
    }

    #[test]
    fn only_the_tag_and_hold_inputs_are_read() {
        let inputs = |keys: &[&str]| {
            keys.iter()
                .map(|key| ((*key).to_owned(), String::from("x")))
                .collect::<std::collections::BTreeMap<_, _>>()
        };
        assert!(only(&inputs(&["tag", "hold"])).is_ok());
        assert!(only(&inputs(&["tag", "hold", "released"])).is_ok());
        assert!(only(&inputs(&["tag", "since"])).is_err());
    }

    #[test]
    fn a_pointer_line_names_its_own_rows_rule_only() {
        assert_eq!(
            rule_for("A-2 in-review-no-pr", "A-2").as_deref(),
            Some("in-review-no-pr")
        );
        assert_eq!(rule_for("A-22 in-review-no-pr", "A-2"), None);
        assert_eq!(rule_for("graph dangling-blocker (A-9)", "A-2"), None);
        assert_eq!(
            rule_for("A-2 excluded (unjudgeable-blocker A-9)", "A-2").as_deref(),
            Some("excluded")
        );
    }

    /// An undeclared glob is the tag's own prefix, so a pre-`released` caller
    /// keeps its call shape and a pre-release is still no release under it.
    #[test]
    fn a_tag_with_no_declared_glob_implies_its_own_prefix() {
        assert_eq!(super::glob_of("v1.2.0"), "v*");
        assert_eq!(super::glob_of("release-1.2.0"), "release-*");
        assert_eq!(super::glob_of("1.2.0"), "*");
        assert!(crate::version::is_release_under(
            "v1.2.0",
            &super::glob_of("v1.2.0")
        ));
        assert!(!crate::version::is_release_under(
            "v1.2.0-rc.1",
            &super::glob_of("v1.2.0-rc.1")
        ));
    }

    #[test]
    fn keys_order_by_their_number() {
        assert!(ordinal("A-9") < ordinal("A-10"));
        assert_eq!(ordinal("no-digits"), 0);
    }
}
