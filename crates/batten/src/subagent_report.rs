//! A validated subagent report (CLOUD-3003).
//!
//! One question, asked by the Stop rung and by the receipt writer alike: *the
//! report a subagent delivered for a declared report kind, validated, or the
//! refusal to give it.* Nothing here judges the report's content — a label is a
//! token the reviewer chose, and the engine checks only that it parses, that its
//! request token was asked, and that every row it names was asked under that
//! token (non-negotiable rule 3).
//!
//! # The two receipts
//!
//! Both are claim-partitioned records under `.git/batten-receipts/`, written
//! through [`crate::recorder::record_path`]:
//!
//! * [`ASKED`] — `ask <token> <KEY> <updated> native|shim`, `dispatched
//!   <token>`, `waited <token>`, `refused <agent_id>`, `said <KEY> <updated>
//!   punt|independent`.
//! * [`REVIEW`] — `<KEY> <updated> punt|independent native|shim`.
//!
//! A verdict line COUNTS iff its source column equals the delivery column of the
//! pair's `ask` line, and the FIRST counting line for a pair wins: a later one is
//! never written.
//!
//! # Delivery
//!
//! Which route a report takes is the host's
//! [`crate::hook::SubagentDelivery`]: read natively off a subagent event, piped
//! to `batten review submit`, or — on a host with no subagents — nothing at all.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

/// The receipt family holding the requests and their bookkeeping.
pub const ASKED: &str = "filed-row-asked";

/// The receipt family holding the reviewer's verdicts.
pub const REVIEW: &str = "filed-row-review";

/// The key that marks a subagent's text as a filed-row report.
pub const MARKER: &str = "filed_row_review";

/// How many times one subagent's invalid report is refused before its exit is
/// allowed and its token's pairs read `punt`.
pub const REFUSAL_BOUND: usize = 3;

/// The route a report took, as its receipt column spells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    /// Read off a subagent event by the engine.
    Native,
    /// Piped to `batten review submit`.
    Shim,
}

impl Source {
    /// The receipt column's spelling.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Shim => "shim",
        }
    }

    fn parse(word: &str) -> Option<Self> {
        match word {
            "native" => Some(Self::Native),
            "shim" => Some(Self::Shim),
            _ => None,
        }
    }
}

/// The reviewer's label for one row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Label {
    /// The row is a deferral of the tasked work: the session keeps building.
    Punt,
    /// The row is outside every tasked row: it goes to the parent.
    Independent,
}

impl Label {
    /// The receipt column's spelling.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Punt => "punt",
            Self::Independent => "independent",
        }
    }

    fn parse(word: &str) -> Option<Self> {
        match word {
            "punt" => Some(Self::Punt),
            "independent" => Some(Self::Independent),
            _ => None,
        }
    }
}

/// The reply's shape: two fields, refused past them.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    filed_row_review: String,
    rows: Vec<ReplyRow>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ReplyRow {
    key: String,
    label: Label,
}

/// Why a report was refused. Its [`fmt::Display`] is the pointer, never the
/// payload (house style §6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// The document did not parse into the reply's shape, at this path.
    Parse(String),
    /// The document's token was never asked.
    TokenUnasked,
    /// The document names a row its token did not ask about.
    RowUnasked(String),
    /// A submission names a row whose request was made natively.
    DeliveryOther(String),
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse(path) => write!(f, "report parse {path}"),
            Self::TokenUnasked => f.write_str("report token unasked"),
            Self::RowUnasked(key) => write!(f, "report row unasked {key}"),
            Self::DeliveryOther(key) => write!(f, "report delivery other {key}"),
        }
    }
}

/// A report that validated: its token and each row's label, with the `updated`
/// taken from the asked line, never from the reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Accepted {
    /// The request token the report answers.
    pub token: String,
    /// `(key, updated, label)` per row.
    pub rows: Vec<(String, String, Label)>,
}

/// The abstraction: a declared report kind, asked of a subagent's text.
pub trait SubagentReport {
    /// What a valid report validates to.
    type Report;

    /// `None` when the text is not this kind's report (no marker), else the
    /// validated report or the refusal to give it.
    fn report(&self, text: &str) -> Option<Result<Self::Report, Refused>>;
}

/// One `ask` line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ask {
    /// The request token.
    pub token: String,
    /// The row's key.
    pub key: String,
    /// The row's `updated` when asked.
    pub updated: String,
    /// The host's delivery when asked.
    pub delivery: Source,
}

/// The [`ASKED`] record, parsed. Lines this reader cannot parse are skipped.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AskedRecord {
    /// Every `ask` line, in order.
    pub asks: Vec<Ask>,
    /// Tokens whose spawn was observed.
    pub dispatched: BTreeSet<String>,
    /// Tokens a continued Stop already waited on.
    pub waited: BTreeSet<String>,
    /// Invalid reports refused, per subagent.
    pub refused: BTreeMap<String, usize>,
    /// `(key, updated, label)` already named at a Stop.
    pub said: BTreeSet<(String, String, Label)>,
}

impl AskedRecord {
    /// Parse the record's text.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let mut record = Self::default();
        for line in text.lines() {
            let columns: Vec<&str> = line.split_whitespace().collect();
            match columns.as_slice() {
                ["ask", token, key, updated, delivery] => {
                    if let Some(delivery) = Source::parse(delivery) {
                        record.asks.push(Ask {
                            token: (*token).to_owned(),
                            key: (*key).to_owned(),
                            updated: (*updated).to_owned(),
                            delivery,
                        });
                    }
                }
                ["dispatched", token] => {
                    record.dispatched.insert((*token).to_owned());
                }
                ["waited", token] => {
                    record.waited.insert((*token).to_owned());
                }
                ["refused", agent] => {
                    *record.refused.entry((*agent).to_owned()).or_default() += 1;
                }
                ["said", key, updated, label] => {
                    if let Some(label) = Label::parse(label) {
                        record
                            .said
                            .insert(((*key).to_owned(), (*updated).to_owned(), label));
                    }
                }
                _ => {}
            }
        }
        record
    }

    /// Whether `token` was asked at all.
    #[must_use]
    pub fn asked(&self, token: &str) -> bool {
        self.asks.iter().any(|ask| ask.token == token)
    }

    /// The `ask` line for `key` under `token`.
    #[must_use]
    pub fn ask_of(&self, token: &str, key: &str) -> Option<&Ask> {
        self.asks
            .iter()
            .find(|ask| ask.token == token && ask.key == key)
    }

    /// The `ask` line for the pair `(key, updated)`, under any token.
    #[must_use]
    pub fn ask_for(&self, key: &str, updated: &str) -> Option<&Ask> {
        self.asks
            .iter()
            .find(|ask| ask.key == key && ask.updated == updated)
    }

    /// Every asked token whose text occurs in `haystack` and has no dispatch.
    #[must_use]
    pub fn undispatched_in(&self, haystack: &str) -> Vec<String> {
        let tokens: BTreeSet<&str> = self.asks.iter().map(|ask| ask.token.as_str()).collect();
        tokens
            .into_iter()
            .filter(|token| !self.dispatched.contains(*token) && haystack.contains(*token))
            .map(ToOwned::to_owned)
            .collect()
    }
}

/// One [`REVIEW`] line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
    /// The row's key.
    pub key: String,
    /// The row's `updated` the verdict is for.
    pub updated: String,
    /// The label.
    pub label: Label,
    /// The route it came by.
    pub source: Source,
}

/// Parse the [`REVIEW`] record. Lines this reader cannot parse are skipped.
#[must_use]
pub fn parse_review(text: &str) -> Vec<Verdict> {
    text.lines()
        .filter_map(|line| {
            let columns: Vec<&str> = line.split_whitespace().collect();
            let [key, updated, label, source] = columns.as_slice() else {
                return None;
            };
            Some(Verdict {
                key: (*key).to_owned(),
                updated: (*updated).to_owned(),
                label: Label::parse(label)?,
                source: Source::parse(source)?,
            })
        })
        .collect()
}

/// The label of the pair's first COUNTING verdict: one whose source equals the
/// delivery of the pair's `ask` line.
#[must_use]
pub fn counting_label(
    asked: &AskedRecord,
    review: &[Verdict],
    key: &str,
    updated: &str,
) -> Option<Label> {
    let delivery = asked.ask_for(key, updated)?.delivery;
    review
        .iter()
        .find(|verdict| {
            verdict.key == key && verdict.updated == updated && verdict.source == delivery
        })
        .map(|verdict| verdict.label)
}

/// The filed-row report kind, validated against the asked record.
pub struct FiledRowReport<'a> {
    asked: &'a AskedRecord,
}

impl<'a> FiledRowReport<'a> {
    /// Validate against `asked`.
    #[must_use]
    pub const fn new(asked: &'a AskedRecord) -> Self {
        Self { asked }
    }
}

/// The marker document, when `text` is one: JSON whose object carries
/// [`MARKER`].
fn marker_document(text: &str) -> Option<Value> {
    let value: Value = serde_json::from_str(text.trim()).ok()?;
    value.as_object()?.contains_key(MARKER).then_some(value)
}

/// The token a marker document names, readable or not as a whole.
#[must_use]
pub fn readable_token(text: &str) -> Option<String> {
    marker_document(text)?
        .get(MARKER)?
        .as_str()
        .map(ToOwned::to_owned)
}

/// The path, in the reply's shape, of the first place `value` departs from it.
fn shape_path(value: &Value) -> Option<String> {
    let Some(object) = value.as_object() else {
        return Some("$".to_owned());
    };
    if let Some(extra) = object
        .keys()
        .find(|key| !matches!(key.as_str(), "filed_row_review" | "rows"))
    {
        return Some(format!("$.{extra}"));
    }
    if !object.get(MARKER).is_some_and(Value::is_string) {
        return Some(format!("$.{MARKER}"));
    }
    let Some(rows) = object.get("rows").and_then(Value::as_array) else {
        return Some("$.rows".to_owned());
    };
    for (at, row) in rows.iter().enumerate() {
        let Some(fields) = row.as_object() else {
            return Some(format!("$.rows[{at}]"));
        };
        if let Some(extra) = fields
            .keys()
            .find(|key| !matches!(key.as_str(), "key" | "label"))
        {
            return Some(format!("$.rows[{at}].{extra}"));
        }
        if !fields.get("key").is_some_and(Value::is_string) {
            return Some(format!("$.rows[{at}].key"));
        }
        if !fields
            .get("label")
            .and_then(Value::as_str)
            .is_some_and(|label| Label::parse(label).is_some())
        {
            return Some(format!("$.rows[{at}].label"));
        }
    }
    None
}

impl SubagentReport for FiledRowReport<'_> {
    type Report = Accepted;

    fn report(&self, text: &str) -> Option<Result<Accepted, Refused>> {
        let value = marker_document(text)?;
        if let Some(path) = shape_path(&value) {
            return Some(Err(Refused::Parse(path)));
        }
        let reply: Reply = match serde_json::from_value(value) {
            Ok(reply) => reply,
            Err(_) => return Some(Err(Refused::Parse("$".to_owned()))),
        };
        if !self.asked.asked(&reply.filed_row_review) {
            return Some(Err(Refused::TokenUnasked));
        }
        let mut rows = Vec::with_capacity(reply.rows.len());
        for row in reply.rows {
            let Some(ask) = self.asked.ask_of(&reply.filed_row_review, &row.key) else {
                return Some(Err(Refused::RowUnasked(row.key)));
            };
            rows.push((row.key, ask.updated.clone(), row.label));
        }
        Some(Ok(Accepted {
            token: reply.filed_row_review,
            rows,
        }))
    }
}

/// The two receipts of one claim.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Store {
    /// The [`ASKED`] record's path.
    pub asked: PathBuf,
    /// The [`REVIEW`] record's path.
    pub review: PathBuf,
}

impl Store {
    /// The claim's two receipts, resolved from `dir` as
    /// [`crate::recorder::record_path`] does. `None` with no branch or no claim.
    #[must_use]
    pub fn for_checkout(dir: &Path) -> Option<Self> {
        let branch = crate::git::current_branch(dir).ok().flatten()?;
        let git_dir = crate::git::git_dir(dir).ok()?;
        let claim = crate::claim::claimed_token(&git_dir.join("batten-receipts"), &branch)?;
        Some(Self {
            asked: crate::recorder::record_path(&git_dir, ASKED, &branch, Some(&claim)),
            review: crate::recorder::record_path(&git_dir, REVIEW, &branch, Some(&claim)),
        })
    }

    /// The asked record; absent reads empty.
    #[must_use]
    pub fn asked(&self) -> AskedRecord {
        AskedRecord::parse(&crate::fsio::read_to_string(&self.asked).unwrap_or_default())
    }

    /// The review record; absent reads empty.
    #[must_use]
    pub fn review(&self) -> Vec<Verdict> {
        parse_review(&crate::fsio::read_to_string(&self.review).unwrap_or_default())
    }

    /// Append one line to the asked record.
    ///
    /// # Errors
    ///
    /// The append's own I/O error.
    pub fn note(&self, line: &str) -> std::io::Result<()> {
        append(&self.asked, line)
    }

    /// Write a verdict for each pair with no counting line yet, in the source
    /// of the pair's `ask` line when `source` is `None`.
    ///
    /// # Errors
    ///
    /// The first append's I/O error.
    pub fn record(
        &self,
        rows: &[(String, String, Label)],
        source: Option<Source>,
    ) -> std::io::Result<usize> {
        let asked = self.asked();
        let mut review = self.review();
        let mut written = 0;
        for (key, updated, label) in rows {
            if counting_label(&asked, &review, key, updated).is_some() {
                continue;
            }
            let Some(ask) = asked.ask_for(key, updated) else {
                continue;
            };
            let source = source.unwrap_or(ask.delivery);
            append(
                &self.review,
                &format!("{key} {updated} {} {}", label.word(), source.word()),
            )?;
            review.push(Verdict {
                key: key.clone(),
                updated: updated.clone(),
                label: *label,
                source,
            });
            written += 1;
        }
        Ok(written)
    }

    /// `punt` for every pair of `token` with no counting verdict, in the
    /// delivery of each pair's `ask` line.
    ///
    /// # Errors
    ///
    /// The first append's I/O error.
    pub fn punt_token(&self, token: &str) -> std::io::Result<usize> {
        let rows: Vec<(String, String, Label)> = self
            .asked()
            .asks
            .into_iter()
            .filter(|ask| ask.token == token)
            .map(|ask| (ask.key, ask.updated, Label::Punt))
            .collect();
        self.record(&rows, None)
    }
}

fn append(path: &Path, line: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    crate::durable::append(path, line)
}

/// What a subagent event's text did to the receipts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Not a report, or nothing to write.
    Nothing,
    /// A valid report, or a bounded invalid one, was recorded.
    Recorded,
    /// Refuse the subagent's exit with this pointer.
    Refuse(String),
}

/// Handle a subagent's text on a Native host.
///
/// `continued` is the event's `stop_hook_active`: a continued event is never
/// refused. An invalid report is refused at most [`REFUSAL_BOUND`] times per
/// `agent`; past that, or when continued, its readable asked token's pairs read
/// `punt`. A refusal whose `refused` line could not be written is not issued.
#[must_use]
pub fn on_subagent_text(store: &Store, text: &str, agent: &str, continued: bool) -> Outcome {
    let asked = store.asked();
    let Some(answer) = FiledRowReport::new(&asked).report(text) else {
        return Outcome::Nothing;
    };
    match answer {
        Ok(accepted) => match store.record(&accepted.rows, Some(Source::Native)) {
            Ok(_) => Outcome::Recorded,
            Err(_) => Outcome::Nothing,
        },
        Err(refused) => {
            let spent = asked.refused.get(agent).copied().unwrap_or_default();
            if continued || spent >= REFUSAL_BOUND {
                return match readable_token(text).filter(|token| asked.asked(token)) {
                    Some(token) => match store.punt_token(&token) {
                        Ok(_) => Outcome::Recorded,
                        Err(_) => Outcome::Nothing,
                    },
                    None => Outcome::Nothing,
                };
            }
            match store.note(&format!("refused {agent}")) {
                Ok(()) => Outcome::Refuse(refused.to_string()),
                Err(_) => Outcome::Nothing,
            }
        }
    }
}

/// Handle `batten review submit`'s stdin: `Ok(written)` or the refusal. Writes
/// nothing when any named row was asked natively.
///
/// # Errors
///
/// The refusal, as a pointer.
pub fn submit(store: &Store, text: &str) -> Result<usize, Refused> {
    let asked = store.asked();
    let answer = FiledRowReport::new(&asked)
        .report(text)
        .unwrap_or_else(|| Err(Refused::Parse(format!("$.{MARKER}"))))?;
    for (key, updated, _) in &answer.rows {
        if asked
            .ask_for(key, updated)
            .is_some_and(|ask| ask.delivery == Source::Native)
        {
            return Err(Refused::DeliveryOther(key.clone()));
        }
    }
    store
        .record(&answer.rows, Some(Source::Shim))
        .map_err(|_| Refused::Parse("$".to_owned()))
}

/// Observe a main-thread spawn: append `dispatched <token>` once for each
/// asked, undispatched token the call's input names.
pub fn observe_dispatch(store: &Store, input: &Value) {
    let haystack = input.to_string();
    for token in store.asked().undispatched_in(&haystack) {
        let _ = store.note(&format!("dispatched {token}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked() -> AskedRecord {
        AskedRecord::parse(
            "ask t1 CLOUD-1 2026-01-01T00:00:00Z native\nask t1 CLOUD-2 2026-01-02T00:00:00Z native\n",
        )
    }

    #[test]
    fn a_valid_report_takes_updated_from_the_ask() {
        let asked = asked();
        let report = FiledRowReport::new(&asked).report(
            r#"{"filed_row_review":"t1","rows":[{"key":"CLOUD-2","label":"independent"}]}"#,
        );
        assert_eq!(
            report,
            Some(Ok(Accepted {
                token: "t1".to_owned(),
                rows: vec![(
                    "CLOUD-2".to_owned(),
                    "2026-01-02T00:00:00Z".to_owned(),
                    Label::Independent
                )],
            }))
        );
    }

    #[test]
    fn each_refusal_is_its_pointer() {
        let asked = asked();
        let kind = FiledRowReport::new(&asked);
        let pointer = |text: &str| kind.report(text).map(|r| r.map_err(|e| e.to_string()));
        assert_eq!(
            pointer(r#"{"filed_row_review":"t1","rows":[{"key":"CLOUD-1","label":"maybe"}]}"#),
            Some(Err("report parse $.rows[0].label".to_owned()))
        );
        assert_eq!(
            pointer(r#"{"filed_row_review":"t9","rows":[]}"#),
            Some(Err("report token unasked".to_owned()))
        );
        assert_eq!(
            pointer(r#"{"filed_row_review":"t1","rows":[{"key":"CLOUD-9","label":"punt"}]}"#),
            Some(Err("report row unasked CLOUD-9".to_owned()))
        );
        assert_eq!(pointer("no marker here"), None);
        assert_eq!(pointer(r#"{"rows":[]}"#), None);
    }

    #[test]
    fn only_the_asked_delivery_counts() {
        let asked = asked();
        let review = parse_review(
            "CLOUD-1 2026-01-01T00:00:00Z independent shim\nCLOUD-1 2026-01-01T00:00:00Z punt native\n",
        );
        assert_eq!(
            counting_label(&asked, &review, "CLOUD-1", "2026-01-01T00:00:00Z"),
            Some(Label::Punt)
        );
    }
}
