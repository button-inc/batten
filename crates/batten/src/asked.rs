//! The asked ledger: a weakening is admitted by a human's recorded answer and by
//! nothing an author can write alone (CLOUD-1078).
//!
//! # The hole this closes
//!
//! `config lint` detects a weakening — a waiver added, a rule removed, a
//! protected path dropped — and used to admit one on a `Weakens:` commit trailer.
//! In CI there is no groom receipt (it lives under `$GIT_DIR` and never reaches a
//! runner), so the trailer was the whole admission, and the trailer is written by
//! the same author making the weakening. Measured: #962's squash self-admitted 16,
//! including the removal of `batten.toml` from the protected set. No rule can close
//! that from inside the config, because a waiver reaches every rule kind and a
//! second waiver silences the rule that bans the first.
//!
//! # What admits instead
//!
//! The owner's decision, recorded on CLOUD-1078: a weakening is admitted only
//! through a question the host puts to the human, clearly explained, with the
//! text presented and the option selected recorded. The host's question tool is a
//! host fact ([`crate::config_model::Harness::question_tool`]); at `PostToolUse` on it,
//! the hook appends one [`Entry`] per question to [`LEDGER`], in the working tree,
//! so it is committed with the change it admits and reaches CI with it.
//!
//! The result the host returns carries BOTH halves — every question with its
//! options, and the answers keyed by question text — so the record is taken from
//! the host's own bytes and never from the call's input, which the agent wrote.
//!
//! # The predicate
//!
//! A pair `<smell-id> <key>` is admitted iff a ledger line ADDED on this branch
//! (present at head, beyond the base's lines) has a question containing the pair
//! verbatim and an answer that is exactly the label of one of its presented
//! options, and that label begins with [`ADMIT`]. Free text typed in place of an
//! option never admits: it is recorded, and it is not a selection. A line
//! inherited from the base never admits: an answer given for an earlier change is
//! not an answer about this one.
//!
//! The ledger is append-only against the base. A head that does not begin with
//! every base line is [`Ledger::Rewritten`], and a rewritten ledger admits
//! nothing, because a record that can be edited records nothing.
//!
//! # Threat model
//!
//! Batten's is honest error. The ledger is protected from the host's write tools
//! by the consumer's `protected` set, and only the hook appends to it; an author
//! determined to forge a line can still hand-run the hook, as they could forge any
//! receipt. What this removes is the DECLARED route by which an author admitted
//! their own weakening without anyone being asked.

use std::path::Path;

use anyhow::Result;
use serde::{Deserialize, Serialize};

/// Where the ledger lives, relative to the repository root.
///
/// Engine vocabulary rather than a consumer's (non-negotiable rule 1): it names
/// no tracker, branch or repository, only the mechanism, the way `batten-receipts`
/// does under `$GIT_DIR`. It is in the WORKING TREE because the record has to
/// travel with the change to the runner that adjudicates it.
pub const LEDGER: &str = ".batten/asked.jsonl";

/// The prefix an option's label must carry for selecting it to admit.
///
/// Stated in the label rather than inferred from position or wording, so the
/// human reads exactly the word that decides: an option that does not say
/// "Admit" cannot admit, however the question around it is phrased.
pub const ADMIT: &str = "Admit";

/// One option as the host presented it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    /// The option's label, verbatim.
    pub label: String,
    /// The option's explanation, verbatim.
    pub description: String,
}

/// Whether `text` names `pair` whole: some occurrence the name does not run on
/// past, so an answer about `a_case_twice` admits nothing for `a_case`.
fn names_whole(text: &str, pair: &str) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    !pair.is_empty()
        && text.match_indices(pair).any(|(at, _)| {
            let mut after = text[at + pair.len()..].chars();
            let (next, then) = (after.next(), after.next());
            // A JOINER RUNS ON ONLY INTO MORE NAME: `x.` ends a sentence,
            // `x.severity` names a field.
            let joined = next.is_some_and(|c| matches!(c, '.' | '-' | '/'));
            let past = if joined { then } else { next };
            (next, then) != (Some(':'), Some(':')) && !past.is_some_and(word)
        })
}

/// One question and its answer, exactly as the host recorded them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// The question text presented.
    pub question: String,
    /// Every option presented, in order.
    pub options: Vec<Choice>,
    /// The answer returned: an option's label, or whatever the human typed.
    pub answer: String,
    /// Seconds since the Unix epoch at which the hook recorded it.
    pub at: u64,
    /// The commit checked out when it was asked, if one resolved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
}

impl Entry {
    /// Whether this question names `pair` — the first of [`Entry::admits`]'s
    /// conjuncts, and the one `config lint` also reads to tell an answer that
    /// declined from a question never asked (CLOUD-2303).
    #[must_use]
    pub fn names(&self, pair: &str) -> bool {
        names_whole(&self.question, pair)
    }

    /// Whether selecting this answer admits `pair`.
    ///
    /// Three conjuncts and each is load-bearing: the pair is NAMED (an answer
    /// about something else admits nothing), the answer IS a presented option
    /// (free text is recorded, never a selection), and that option SAYS it admits.
    ///
    /// A MULTI-SELECT ANSWER IS THE OPTIONS IT JOINS. The host reports one as
    /// the selected labels joined by `", "`; read as one label it matched none,
    /// so a question `admit-ask` let through was recorded and admitted nothing —
    /// the re-ask loop that module exists to stop (#1276, seven pairs answered
    /// Admit and refused). The answer must decompose wholly into presented
    /// labels ([`Entry::selected`]), so typed text still admits nothing; and
    /// where some option's label names `pair`, that option must be among those
    /// selected, so selecting one pair's Admit admits no sibling.
    #[must_use]
    pub fn admits(&self, pair: &str) -> bool {
        let Some(selected) = self.selected() else {
            return false;
        };
        if !self.names(pair) {
            return false;
        }
        if self
            .options
            .iter()
            .any(|option| names_whole(&option.label, pair))
        {
            return selected
                .iter()
                .any(|label| names_whole(label, pair) && label.starts_with(ADMIT));
        }
        !selected.is_empty() && selected.iter().all(|label| label.starts_with(ADMIT))
    }

    /// The presented labels the answer selects: the one label it equals, or the
    /// labels a multi-select answer joins with `", "`, in order. `None` when
    /// the answer is anything else — typed text is recorded, never a selection.
    #[must_use]
    pub fn selected(&self) -> Option<Vec<&str>> {
        fn split<'a>(rest: &str, options: &'a [Choice]) -> Option<Vec<&'a str>> {
            for option in options {
                let label = option.label.as_str();
                if rest == label {
                    return Some(vec![label]);
                }
                if let Some(tail) = rest
                    .strip_prefix(label)
                    .and_then(|after| after.strip_prefix(", "))
                    && let Some(mut more) = split(tail, options)
                {
                    more.insert(0, label);
                    return Some(more);
                }
            }
            None
        }
        split(&self.answer, &self.options)
    }
}

/// Whether `label` affirms an override: it says [`ADMIT`], or it is a "yes"
/// that names the override (`Yes, override`), the two spellings the owner's
/// answers on this ledger use.
fn affirms_override(label: &str) -> bool {
    let lower = label.to_ascii_lowercase();
    label.starts_with(ADMIT) || (lower.starts_with("yes") && lower.contains("override"))
}

/// Whether the OWNER answered yes to overriding `rule`'s `verdict` on `path`,
/// on the ledger under `root`, at or after `since` (CLOUD-2926).
///
/// THE HOST'S QUESTION TOOL IS THE ONLY WRITER of the ledger (its `PostToolUse`
/// hook appends, and the ledger is protected), so an entry here is a human's
/// answer and an agent's own words are not. An entry counts when its question
/// names the rule, the class and the path, its answer is a presented option
/// ([`Entry::selected`]: typed text is recorded, never a selection), one
/// selected label affirms the override, and it was recorded no earlier than
/// the admission it authorizes was issued: an answer given before the ask
/// answered some other request.
#[must_use]
pub fn owner_admits(
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    rule: &str,
    verdict: &str,
    path: &str,
    since: u64,
) -> bool {
    let Ok(text) = files
        .open(&root.join(LEDGER))
        .map(crate::fsio::stream::lines_of)
    else {
        return false;
    };
    text.map_while(Result::ok)
        .filter_map(|line| batten_facts::json::from_str::<Entry>(&line).ok())
        .any(|entry| {
            entry.at >= since
                && entry.names(rule)
                && entry.names(verdict)
                && entry.names(path)
                && entry
                    .selected()
                    .is_some_and(|labels| labels.into_iter().any(affirms_override))
        })
}

/// Every question-and-answer pair in one host result.
///
/// Pure over the result so the parse is testable without a host. A question
/// with no answer produces no entry: the host did not report one, and an entry
/// with an invented answer would be exactly the forgery this module removes.
#[must_use]
pub fn entries(result: &batten_facts::json::Value, at: u64, head: Option<&str>) -> Vec<Entry> {
    let Some(questions) = result
        .get("questions")
        .and_then(batten_facts::json::Value::as_array)
    else {
        return Vec::new();
    };
    let answers = result.get("answers");
    questions
        .iter()
        .filter_map(|asked| {
            let question = asked.get("question")?.as_str()?;
            let answer = answers?.get(question)?.as_str()?;
            let options = asked
                .get("options")
                .and_then(batten_facts::json::Value::as_array)
                .map_or_default(|options| {
                    options
                        .iter()
                        .filter_map(|option| {
                            Some(Choice {
                                label: option.get("label")?.as_str()?.to_owned(),
                                description: option
                                    .get("description")
                                    .and_then(batten_facts::json::Value::as_str)
                                    .unwrap_or_default()
                                    .to_owned(),
                            })
                        })
                        .collect()
                });
            Some(Entry {
                question: question.to_owned(),
                options,
                answer: answer.to_owned(),
                at,
                head: head.map(str::to_owned),
            })
        })
        .collect()
}

/// The roots whose ledgers an answer recorded at `anchor` belongs in.
///
/// **An anchor that is a Batten checkout is the one root, as it always was.**
/// Otherwise the session is standing ABOVE its checkouts — a workspace whose
/// parent directory holds several repositories, which is where a host that
/// registers its hooks at that parent runs them — and the answer goes to every
/// repository directly beneath that declares a `batten.toml`.
///
/// Measured 2026-10-12: the hook resolved such a parent as its own root and wrote
/// three answers to a ledger at the parent, which is not a repository, so no
/// commit carried them and no gate read them; the gate refused, the question was
/// asked again, and the answer was lost again. Writing into each checkout beneath
/// is safe because an entry admits only the `<smell-id> <key>` pairs its question
/// quotes verbatim, so a line in a checkout it is not about admits nothing there.
#[must_use]
pub fn ledger_roots(
    files: &dyn crate::fsio::files::Files,
    anchor: &Path,
) -> Vec<std::path::PathBuf> {
    let declares = |dir: &Path| {
        files
            .meta(&dir.join(crate::config_model::CONFIG_FILE))
            .is_ok_and(|meta| meta.kind == crate::fsio::files::Kind::File)
    };
    if declares(anchor) || crate::git::repo_root(anchor).is_ok() {
        return vec![anchor.to_path_buf()];
    }
    let Ok(children) = files.list(anchor) else {
        return Vec::new();
    };
    let mut roots: Vec<std::path::PathBuf> = children
        .into_iter()
        .map(|name| anchor.join(name))
        .filter(|dir| declares(dir) && crate::git::repo_root(dir).is_ok())
        .collect();
    roots.sort();
    roots
}

/// Append every entry in `result` to the ledger under `root`.
///
/// # Errors
///
/// Returns the I/O error when the directory cannot be created or a line cannot
/// be durably appended. The hook boundary swallows it, as every recorder there
/// does: the admission that reads the ledger simply refuses again.
pub fn record(
    env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    result: &batten_facts::json::Value,
    at: u64,
) -> Result<usize> {
    let head = crate::git::head_commit(env, root).ok();
    let found = entries(result, at, head.as_deref());
    if found.is_empty() {
        return Ok(0);
    }
    let path = root.join(LEDGER);
    if let Some(parent) = path.parent() {
        files.create_dir_all(parent)?;
    }
    for entry in &found {
        files.append(&path, &batten_facts::json::to_string(entry)?)?;
    }
    Ok(found.len())
}

/// What this branch added to the ledger, or that it rewrote it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ledger {
    /// The head begins with every base line; these are the lines after them
    /// that parse as entries.
    Added(Vec<Entry>),
    /// A base line was removed or changed. Nothing is admitted.
    Rewritten,
}

impl Ledger {
    /// The entries that may admit anything.
    #[must_use]
    pub fn admitting(&self) -> &[Entry] {
        match self {
            Ledger::Added(entries) => entries,
            Ledger::Rewritten => &[],
        }
    }
}

/// Compare two ledger texts: `base` at the fork point, `head` in the tree.
///
/// Pure, so append-only is decided without a repository. A line that does not
/// parse is skipped rather than fatal: it cannot admit, and refusing every other
/// line over it would let one malformed byte revoke answers already given.
#[must_use]
pub fn compare(base: &str, head: &str) -> Ledger {
    let base_lines: Vec<&str> = base.lines().collect();
    let head_lines: Vec<&str> = head.lines().collect();
    if !head_lines.starts_with(&base_lines) {
        return Ledger::Rewritten;
    }
    Ledger::Added(
        head_lines
            .get(base_lines.len()..)
            .unwrap_or_default()
            .iter()
            .filter_map(|line| batten_facts::json::from_str(line).ok())
            .collect(),
    )
}

/// The ledger as this branch changed it, against the fork point with `base`.
///
/// THE FORK POINT, NOT THE TIP. A trunk that gained ledger lines after this
/// branch was cut would otherwise read as this branch having removed them, and
/// every admission here would be refused for someone else's answer.
///
/// # Errors
///
/// Returns an error when `base` does not resolve: a comparison that cannot see
/// its baseline has not shown what was added, and must not admit.
pub fn added_since(
    env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    base: &str,
) -> Result<Ledger> {
    let fork = crate::git::merge_base(env, root, base)?.unwrap_or_else(|| base.to_owned());
    let mut base_text = String::new();
    crate::git::for_each_blob_at_rev(env, root, &fork, LEDGER, |path, text| {
        if path == LEDGER {
            text.clone_into(&mut base_text);
        }
    })?;
    let head_text = files.source_text(&root.join(LEDGER)).unwrap_or_default();
    Ok(compare(&base_text, &head_text))
}

use crate::owner_marker::Marker;

/// Every marker no ledger entry answers: none with both an equal `at` and an
/// `answer` equal byte for byte (CLOUD-2968).
#[must_use]
pub fn unfound(markers: &[Marker], ledger: &[Entry]) -> Vec<Marker> {
    markers
        .iter()
        .filter(|marker| {
            !ledger
                .iter()
                .any(|entry| entry.at == marker.at && entry.answer == marker.answer)
        })
        .cloned()
        .collect()
}

/// Every entry on the ledgers under `roots`; an unreadable line or ledger
/// contributes none.
#[must_use]
pub fn ledger_entries(
    files: &dyn crate::fsio::files::Files,
    roots: &[std::path::PathBuf],
) -> Vec<Entry> {
    roots
        .iter()
        // A ledger that fails part way is dropped whole, as the whole read did:
        // never a silently shorter one.
        .filter_map(|root| {
            files
                .open(&root.join(LEDGER))
                .map(crate::fsio::stream::lines_of)
                .ok()?
                .map(|line| line.map(|line| batten_facts::json::from_str::<Entry>(&line).ok()))
                .collect::<std::io::Result<Vec<_>>>()
                .ok()
        })
        .flatten()
        .flatten()
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::owner_marker::markers;

    fn entry(at: u64, answer: &str) -> Entry {
        Entry {
            question: "q".to_owned(),
            options: Vec::new(),
            answer: answer.to_owned(),
            at,
            head: None,
        }
    }

    /// AN ADMISSION NAMES ITS SUBJECT WHOLE: one test's name can begin another's,
    /// and its Admit must cover that one alone.
    ///
    /// Fails by: a longer test, path, nested case or field admitting the name
    /// it starts with, or a name closed by punctuation no longer found.
    #[test]
    fn a_name_is_admitted_whole_or_not_at_all() {
        for named in [
            "`a::b`",
            "a::b; c",
            "a::b",
            "a::b.",
            "a::b: why",
            "a::b?",
            "a::b - why",
        ] {
            assert!(names_whole(named, "a::b"), "{named}");
        }
        for longer in [
            "a::b_twice",
            "a::bc",
            "a::b::d",
            "a::b.severity",
            "a::b/d",
            "a::b-d",
        ] {
            assert!(!names_whole(longer, "a::b"), "{longer}");
        }
        assert!(
            names_whole("a::bc and a::b", "a::b"),
            "any whole occurrence"
        );
        assert!(!names_whole("anything", ""));
    }

    /// Fails by: a true citation refused.
    #[test]
    fn a_marker_matching_a_ledger_answer_is_found() {
        let found = markers("hi\n> owner (asked 10): Yes, override\n");
        assert_eq!(found.len(), 1);
        assert!(unfound(&found, &[entry(10, "Yes, override")]).is_empty());
    }

    /// Fails by: a citation of a second nobody answered at passing.
    #[test]
    fn a_marker_with_an_unknown_at_is_unfound() {
        let found = markers("> owner (asked 11): Yes, override");
        assert_eq!(unfound(&found, &[entry(10, "Yes, override")]).len(), 1);
    }

    /// Fails by: an altered quote passing.
    #[test]
    fn a_marker_whose_answer_differs_by_a_byte_is_unfound() {
        let found = markers("> owner (asked 10): Yes, override!");
        assert_eq!(unfound(&found, &[entry(10, "Yes, override")]).len(), 1);
    }

    /// Fails by: only the first entry at a second consulted.
    #[test]
    fn a_marker_is_found_when_any_entry_at_that_second_matches() {
        let found = markers("> owner (asked 10): B");
        assert!(unfound(&found, &[entry(10, "A"), entry(10, "B")]).is_empty());
    }

    /// Fails by: plain text or a plain quote read as a marker.
    #[test]
    fn text_with_no_marker_counts_nothing() {
        assert!(markers("hello\n> a quote\nowner (asked 10): x").is_empty());
    }

    /// Fails by: continuation lines dropped or joined wrongly.
    #[test]
    fn a_multi_line_answer_quoted_whole_is_found() {
        let found = markers("> owner (asked 10): one\n> two\n> three\nafter");
        assert_eq!(found[0].answer, "one\ntwo\nthree");
        assert!(unfound(&found, &[entry(10, "one\ntwo\nthree")]).is_empty());
    }

    /// Fails by: a truncated quote of a multi-line answer passing.
    #[test]
    fn a_multi_line_answer_quoted_in_part_is_unfound() {
        let found = markers("> owner (asked 10): one\n> two");
        assert_eq!(unfound(&found, &[entry(10, "one\ntwo\nthree")]).len(), 1);
    }

    /// Fails by: a second marker swallowed as a continuation.
    #[test]
    fn a_second_owner_line_starts_a_new_marker() {
        let found = markers("> owner (asked 10): A\n> owner (asked 12): B");
        assert_eq!(
            found,
            vec![
                Marker {
                    at: 10,
                    answer: "A".to_owned()
                },
                Marker {
                    at: 12,
                    answer: "B".to_owned()
                },
            ]
        );
    }

    /// Fails by: a refusing or typed answer read as the owner's yes, or the
    /// owner's own spellings (`Admit the edit`, `Yes, override`) read as no.
    #[test]
    fn only_an_affirming_label_admits_an_override() {
        assert!(affirms_override("Admit the edit"));
        assert!(affirms_override("Yes, override"));
        assert!(!affirms_override("Refuse"));
        assert!(!affirms_override("No"));
        assert!(!affirms_override("Yes"), "a bare yes names no override");
        assert!(
            !affirms_override("admit"),
            "the label says Admit, capitalised"
        );
    }

    /// Fails by: an owner answer counted when it names another rule, verdict
    /// or path, was typed rather than selected, refused, or predates the ask
    /// (CLOUD-2926); or a matching one ignored.
    #[test]
    fn the_owners_answer_must_match_and_follow_the_ask() -> Result<()> {
        let root = crate::scratch::scratch("asked-owner-admits");
        let line = |question: &str, answer: &str, at: u64| {
            batten_facts::json::json!({
                "question": question,
                "options": [
                    {"label": "Admit the edit", "description": ""},
                    {"label": "Refuse", "description": ""},
                ],
                "answer": answer,
                "at": at,
            })
            .to_string()
        };
        let asked =
            "Override `protected-mutation` (verdict `path write refused`) for policy/x.rego?";
        let files = crate::fsio::memory::Memory::new();
        let check = |lines: &[String]| -> Result<bool> {
            crate::fsio::files::FilesAt::create_dir_all_at(&files, root.join(".batten"))?;
            crate::fsio::files::FilesAt::replace_at(
                &files,
                root.join(LEDGER),
                lines.join("\n") + "\n",
            )?;
            Ok(owner_admits(
                &files,
                &root,
                "protected-mutation",
                "path write refused",
                "policy/x.rego",
                100,
            ))
        };
        assert!(check(&[line(asked, "Admit the edit", 100)])?);
        assert!(
            !check(&[line(asked, "Admit the edit", 99)])?,
            "before the ask"
        );
        assert!(!check(&[line(asked, "Refuse", 200)])?, "a refusal");
        assert!(!check(&[line(asked, "admit it", 200)])?, "typed text");
        let other_path = asked.replace("policy/x.rego", "policy/y.rego");
        assert!(!check(&[line(&other_path, "Admit the edit", 200)])?);
        let other_rule = asked.replace("protected-mutation", "another-rule");
        assert!(!check(&[line(&other_rule, "Admit the edit", 200)])?);
        let other_verdict = asked.replace("path write refused", "rule read missing");
        assert!(!check(&[line(&other_verdict, "Admit the edit", 200)])?);
        assert!(check(&[line(asked, "Admit the edit", 100)])?);
        assert!(
            !owner_admits(
                &crate::fsio::disk::Disk,
                &root,
                "protected-mutation",
                "path write refused",
                "policy/x.rego",
                100,
            ),
            "the ledger lives only in the run's filesystem"
        );
        crate::fsio::files::Files::remove_file(&files, &root.join(LEDGER))?;
        assert!(!owner_admits(
            &files,
            &root,
            "protected-mutation",
            "path write refused",
            "policy/x.rego",
            0
        ));
        Ok(())
    }
    #[cfg(test)]
    const PAIR: &str = "rule-removed rule[task carry other]";

    fn result(answer: &str) -> batten_facts::json::Value {
        let question = format!("Admit the weakening `{PAIR}`? It deletes the body-count ratchet.");
        batten_facts::json::json!({
            "questions": [{
                "question": question,
                "header": "Weakening",
                "multiSelect": false,
                "options": [
                    {"label": "Admit it", "description": "the line ratchet replaces it"},
                    {"label": "Refuse", "description": "keep the row"}
                ]
            }],
            "answers": {question: answer}
        })
    }

    fn only(answer: &str) -> Entry {
        let mut found = entries(&result(answer), 7, Some("abc"));
        assert_eq!(found.len(), 1);
        found.remove(0)
    }

    #[test]
    fn the_entry_carries_the_text_presented_and_the_answer_verbatim() {
        let entry = only("Admit it");
        assert!(entry.question.contains(PAIR));
        assert_eq!(entry.options.len(), 2);
        assert_eq!(entry.options[0].description, "the line ratchet replaces it");
        assert_eq!(entry.answer, "Admit it");
        assert_eq!(entry.head.as_deref(), Some("abc"));
    }

    #[test]
    fn selecting_the_admit_option_admits_the_named_pair() {
        assert!(only("Admit it").admits(PAIR));
    }

    #[test]
    fn selecting_the_other_option_admits_nothing() {
        assert!(!only("Refuse").admits(PAIR));
    }

    #[test]
    fn free_text_is_recorded_and_never_a_selection() {
        // Typed text that happens to start with the word is still not an option
        // the human was shown, so it admits nothing.
        let entry = only("Admit it, and also the other one");
        assert_eq!(entry.answer, "Admit it, and also the other one");
        assert!(!entry.admits(PAIR));
    }

    /// A multi-select question, one option per pair, answered as the host
    /// reports it: the selected labels joined by `", "`.
    fn multi(answer: &str) -> Entry {
        let question = "Pairs: rule-predicate-changed rule[a].glob; \
                        rule-predicate-changed rule[b].glob. Which do you admit?";
        let value = batten_facts::json::json!({
            "questions": [{
                "question": question,
                "header": "Widen",
                "multiSelect": true,
                "options": [
                    {"label": "Admit rule-predicate-changed rule[a].glob", "description": ""},
                    {"label": "Admit rule-predicate-changed rule[b].glob", "description": ""},
                    {"label": "Refuse both", "description": ""}
                ]
            }],
            "answers": {question: answer}
        });
        entries(&value, 7, None).remove(0)
    }

    /// Fails by: reading a multi-select answer as one label (the #1276 loop).
    #[test]
    fn a_multi_select_answer_admits_each_selected_pair() {
        let entry = multi(
            "Admit rule-predicate-changed rule[a].glob, Admit rule-predicate-changed rule[b].glob",
        );
        assert!(entry.admits("rule-predicate-changed rule[a].glob"));
        assert!(entry.admits("rule-predicate-changed rule[b].glob"));
    }

    /// Fails by: one selected Admit admitting a sibling pair whose own option
    /// was left unselected.
    #[test]
    fn a_multi_select_answer_admits_only_the_pairs_it_selected() {
        let entry = multi("Admit rule-predicate-changed rule[a].glob");
        assert!(entry.admits("rule-predicate-changed rule[a].glob"));
        assert!(!entry.admits("rule-predicate-changed rule[b].glob"));
        assert!(!multi("Refuse both").admits("rule-predicate-changed rule[a].glob"));
    }

    /// Fails by: a joined answer with a typed segment counting as a selection.
    #[test]
    fn a_joined_answer_with_typed_text_selects_nothing() {
        let entry = multi("Admit rule-predicate-changed rule[a].glob, and b too");
        assert_eq!(entry.selected(), None);
        assert!(!entry.admits("rule-predicate-changed rule[a].glob"));
    }

    #[test]
    fn an_answer_about_another_pair_admits_nothing() {
        assert!(!only("Admit it").admits("waiver-added waiver[x]"));
    }

    #[test]
    fn a_question_the_host_reported_no_answer_for_is_not_recorded() {
        let mut value = result("Admit it");
        value["answers"] = batten_facts::json::json!({});
        assert!(entries(&value, 0, None).is_empty());
    }

    #[test]
    fn only_lines_after_the_base_are_added() {
        let old = batten_facts::json::to_string(&only("Admit it")).unwrap();
        let new = batten_facts::json::to_string(&only("Refuse")).unwrap();
        let ledger = compare(&format!("{old}\n"), &format!("{old}\n{new}\n"));
        assert_eq!(ledger, Ledger::Added(vec![only("Refuse")]));
        // The inherited admit is not among them, so it cannot admit here.
        assert!(!ledger.admitting().iter().any(|entry| entry.admits(PAIR)));
    }

    #[test]
    fn a_rewritten_ledger_admits_nothing() {
        let old = batten_facts::json::to_string(&only("Refuse")).unwrap();
        let new = batten_facts::json::to_string(&only("Admit it")).unwrap();
        let ledger = compare(&format!("{old}\n"), &format!("{new}\n"));
        assert_eq!(ledger, Ledger::Rewritten);
        assert!(ledger.admitting().is_empty());
    }

    #[test]
    fn an_absent_base_makes_every_head_line_added() {
        let line = batten_facts::json::to_string(&only("Admit it")).unwrap();
        let ledger = compare("", &format!("{line}\n"));
        assert!(ledger.admitting().iter().any(|entry| entry.admits(PAIR)));
    }

    /// Fails by: a parent whose children are only half a checkout taken as one,
    /// or a lone config read as no checkout, so an answer lands where no gate
    /// reads it.
    #[test]
    fn the_ledger_roots_are_the_anchor_or_its_configured_checkouts() {
        let lone = crate::scratch::scratch("asked-roots-lone");
        std::fs::write(lone.join(crate::config_model::CONFIG_FILE), "").unwrap();
        assert_eq!(
            ledger_roots(&crate::fsio::disk::Disk, &lone),
            vec![lone.clone()],
            "a config alone"
        );

        let parent = crate::scratch::scratch("asked-roots-parent");
        for name in ["both", "config-only", "repo-only"] {
            std::fs::create_dir_all(parent.join(name)).unwrap();
        }
        crate::gitwrite::init_on_main(&parent.join("both")).unwrap();
        std::fs::write(
            parent.join("both").join(crate::config_model::CONFIG_FILE),
            "",
        )
        .unwrap();
        std::fs::write(
            parent
                .join("config-only")
                .join(crate::config_model::CONFIG_FILE),
            "",
        )
        .unwrap();
        crate::gitwrite::init_on_main(&parent.join("repo-only")).unwrap();
        assert_eq!(
            ledger_roots(&crate::fsio::disk::Disk, &parent),
            vec![parent.join("both")]
        );

        assert!(ledger_roots(&crate::fsio::disk::Disk, &parent.join("absent")).is_empty());
    }

    /// Fails by: the count returned instead of the lines written, either way;
    /// or the ledger written or read anywhere but the run's filesystem — the
    /// in-memory store holds both answers and the disk none.
    #[test]
    fn record_appends_each_answer_and_counts_it() {
        use crate::fsio::files::Files as _;
        let files = crate::fsio::memory::Memory::new();
        let root = std::path::PathBuf::from("/asked-record");
        files.create_dir_all(&root).unwrap();
        assert_eq!(
            record(
                &batten_ambient::host::HostEnv::default(),
                &files,
                &root,
                &result("Admit it"),
                7
            )
            .unwrap(),
            1
        );
        assert_eq!(
            record(
                &batten_ambient::host::HostEnv::default(),
                &files,
                &root,
                &result("Refuse"),
                8
            )
            .unwrap(),
            1
        );
        let text = files.source_text(&root.join(LEDGER)).unwrap();
        assert_eq!(text.lines().count(), 2);
        let answers: Vec<String> = ledger_entries(&files, std::slice::from_ref(&root))
            .into_iter()
            .map(|entry| entry.answer)
            .collect();
        assert_eq!(answers, ["Admit it", "Refuse"]);
        assert!(!root.join(LEDGER).exists(), "the disk holds no ledger");
        let mut unanswered = result("Admit it");
        unanswered["answers"] = batten_facts::json::json!({});
        assert_eq!(
            record(
                &batten_ambient::host::HostEnv::default(),
                &files,
                &root,
                &unanswered,
                9
            )
            .unwrap(),
            0
        );
    }

    /// AN ANSWER IS STAMPED WITH THE HEAD THE RUN CAN SEE (26 Dec, CLOUD-2904).
    ///
    /// Fails by: `record` handing git the process slot instead of the
    /// environment it is handed — the fenced run then stamps a head its run
    /// cannot see.
    #[test]
    fn an_answer_is_stamped_with_the_head_under_the_runs_ceiling() {
        use crate::fsio::files::Files as _;
        let top = crate::scratch::scratch("asked-record-ceiling");
        crate::gitwrite::init_on_main(&top).unwrap();
        std::fs::write(top.join("seed"), "seed\n").unwrap();
        crate::gitwrite::commit_paths(&top, &["seed".to_owned()], "base").unwrap();
        let nested = top.join("a").join("b");
        std::fs::create_dir_all(&nested).unwrap();
        let open = batten_ambient::host::HostEnv::default().sealed();
        let fenced = open.clone().set(
            "GIT_CEILING_DIRECTORIES",
            top.join("a").display().to_string(),
        );
        let stamped = |env: &batten_ambient::host::HostEnv| {
            let files = crate::fsio::memory::Memory::new();
            files.create_dir_all(&nested).unwrap();
            assert_eq!(
                record(env, &files, &nested, &result("Admit it"), 7).unwrap(),
                1
            );
            ledger_entries(&files, std::slice::from_ref(&nested))
                .into_iter()
                .map(|entry| entry.head)
                .collect::<Vec<_>>()
        };
        assert!(
            stamped(&open)[0].is_some(),
            "the premise: an unfenced run stamps the repository's head"
        );
        assert_eq!(
            stamped(&fenced),
            [None],
            "the run's own ceiling fences the repository"
        );
    }

    /// Fails by: the fork point's own ledger not read, so every inherited line
    /// reads as this branch's addition.
    #[test]
    fn only_lines_after_the_fork_points_ledger_are_added() {
        let root = crate::scratch::scratch("asked-added-since");
        crate::gitwrite::init_on_main(&root).unwrap();
        let old = batten_facts::json::to_string(&only("Admit it")).unwrap();
        let new = batten_facts::json::to_string(&only("Refuse")).unwrap();
        std::fs::create_dir_all(root.join(".batten")).unwrap();
        std::fs::write(root.join(LEDGER), format!("{old}\n")).unwrap();
        crate::gitwrite::commit_paths(&root, &[LEDGER.to_owned()], "base").unwrap();
        std::fs::write(root.join(LEDGER), format!("{old}\n{new}\n")).unwrap();
        assert_eq!(
            added_since(
                &batten_ambient::host::HostEnv::default(),
                &crate::fsio::disk::Disk,
                &root,
                "HEAD"
            )
            .unwrap(),
            Ledger::Added(vec![only("Refuse")])
        );
    }
}
