//! Whether an issue is pullable, and the receipt that records the pull
//! (CLOUD-272, CLOUD-431; ported from `mise-tasks/claim-check.sh` by CLOUD-1121).
//!
//! The tracker's automation fires on the PR event — the END of the work — so
//! nothing reserves an issue at the moment somebody starts it. What that costs,
//! measured rather than hypothesised: CLOUD-49 went In Progress at 04:29:34, a
//! second session started writing it six minutes later, and the result was
//! thrown away. The board carried the claim the whole time; nothing made that
//! session read it.
//!
//! This is that read, given an exit code and a receipt.
//!
//! ## Agents fetch, gates decide
//!
//! No tracker credential exists here, so this is a pure function of the payloads
//! its caller supplies — no network, and therefore nothing that can hang,
//! rate-limit, or fail differently in a sandbox than in CI. Since CLOUD-1121 the
//! caller can resolve those payloads from the capture store by key
//! ([`crate::capture::find`]) instead of piping them, so the bytes never have to
//! enter an agent's context at all.
//!
//! ## Two questions, and conflating them is how the hole shipped
//!
//! [`Competitor`] rules detect **somebody else**: already In Progress, already
//! assigned, already carrying a live pull request. Every one reads "clear" when
//! nobody else is involved, so all three are blind by construction to a SOLE
//! agent moving too fast.
//!
//! [`Sequence`] rules answer the other question — **was this story refined
//! before the session implementing it** (CLOUD-431). Measured on CLOUD-427: an
//! agent asked to discuss a design instead filed the issue, wrote its own Ready
//! block, moved it Todo, piped a hand-written payload to this gate, took the
//! receipt, and implemented ~600 lines. Every guard that fired gated the SHAPE
//! of an action; none gated the SEQUENCE, and against a self-minted receipt "the
//! gates are your authorization" resolves to "I authorized myself".
//!
//! **The takeover clears the first set and never the second** (CLOUD-816). They
//! shared a counter once, so `--takeover` — documented for "the competitor is
//! this branch" — also cleared `refined-this-session`, which is the whole of
//! CLOUD-431. Measured on a payload with no competitor at all: without the flag
//! the gate refused on the sequence rule; with it the gate exited 0 and minted a
//! receipt.
//!
//! ## And a third: a row nobody holds
//!
//! [`Unheld`] answers neither question. A row outside the ready queue and outside
//! every `[board] started` column has nobody on it, so there is no competitor to
//! take over from (CLOUD-3121). It was refused as a competitor, which said
//! "someone is already on it" and let `--takeover` claim a Backlog row nobody had
//! refined. No flag clears it: the remedy is to refine the row and move it to the
//! ready queue.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::Result;
use crate::error::UsageError;
// THE ONE SPELLING OF THE PULL-REQUEST SHAPE (non-negotiable rule 1,
// CLOUD-1623). This module carried its own copy that additionally required the
// literal `github.com/`, so on any other forge `live_pull_request` answered
// `None` for every real pull request and the open-competitor check was dead — a
// claim gate silently missing the one competitor it exists to find. The
// host-free version in `landed` is the survivor; its doc carries the reasoning.
use crate::landed::is_pull_request_url;

/// The out-of-tree receipt directory both halves of the claim protocol share.
///
/// HERE, NOT AT THE CRATE ROOT (CLOUD-2789): the mutant mirror names it to
/// leave the engine's runtime state out, and a reference to the root from
/// `mutate::schema` made every module reaching the schema reach the whole
/// crate, which `modules-ratchet` measured as propagation 5268 to 5374.
pub(crate) const RECEIPT_DIR: &str = "batten-receipts";

/// A refusal: which issue, and which rule.
///
/// **Pointer-only** (rule 4): the issue key, the rule id, and a PR number where
/// there is one. Never a body and never a title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// The issue this is about.
    pub id: String,
    /// The rule id plus its parenthesised detail.
    pub rule: String,
    /// Whether a takeover clears it. Only [`Competitor`] refusals do.
    pub kind: Kind,
}

/// Which question a refusal answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Somebody else is on it. Cleared by a deliberate takeover.
    Competitor,
    /// The story was not refined before the session implementing it. **Never**
    /// cleared by a takeover — that flag answers a different question.
    Sequence,
    /// The row is neither in the ready queue nor in a started column, so nobody
    /// holds it. **Never** cleared by a takeover (see the module header).
    Unheld,
}

impl Kind {
    /// The token `claim check --json` reports this kind as.
    #[must_use]
    pub const fn token(self) -> &'static str {
        match self {
            Self::Competitor => "competitor",
            Self::Sequence => "sequence",
            Self::Unheld => "unheld",
        }
    }
}

/// One issue, as much of it as this gate reads.
///
/// **The entry contract is what EVERY issue needs: `id` and `status`**
/// (CLOUD-526). `description` is demanded by the one rule that reads it, at its
/// own site, by name — three of the four rules decide from `status`, `assignee`
/// and `attachments` and never look at the body, and demanding the largest field
/// on the row for all of them is what made the common refusals cost a full
/// re-typed description to reach.
///
/// `assignee` is deliberately not required, and that is a fact about the tracker
/// rather than a softening: it omits the key entirely for an unassigned issue,
/// so requiring it would refuse the very payloads the `assigned` rule exists to
/// pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    /// The issue key.
    pub id: String,
    /// The column it sits in.
    pub status: String,
    /// Whether anyone's name is on it.
    ///
    /// Deliberately NOT "assigned to someone else", because in this workspace it
    /// cannot be: every agent authenticates as the same tracker user, so self and
    /// other are indistinguishable in the payload. Reporting a name comparison
    /// would be a check that looks like it discriminates and does not.
    pub assigned: bool,
    /// Every **live** pull request attached to it, by the URL's number, in
    /// attachment order.
    ///
    /// ALL OF THEM, NOT THE FIRST (CLOUD-2697). The own-claim test asks whether
    /// this branch's PR is the row's ONLY live one; reading the first alone let a
    /// row carrying this branch's PR first and a rival's live PR second past every
    /// competitor rule.
    pub live_prs: Vec<String>,
    /// The body, when the caller supplied one.
    pub description: Option<String>,
    /// When the tracker says the row was created, for the prose-dialect cutover.
    ///
    /// **Read here rather than dropped, because the premise for dropping it was
    /// false** (CLOUD-472). This field carried `None` at the call site with a
    /// comment saying "this gate reads a `claim check` payload rather than a full
    /// `get_issue` one, so it has no creation instant" — but a `claim check`
    /// payload IS a `get_issue` payload: the refusal's own remedy says to pipe
    /// one, and every route it names hands over what the tracker returned.
    /// Measured 2026-09-02 over the ten payloads this branch claimed with: all
    /// ten carry `createdAt`.
    ///
    /// The cost of the gap was a hole at the worst moment. `ready lint` refuses a
    /// post-cutover prose block and `claim check` accepted one, so the ratchet was
    /// open exactly where work STARTS — and `graph-check` enforces `Todo =>
    /// ready-lint exits 0`, so the two gates disagreed about the same row.
    ///
    /// Still could-not-look when absent, which is the posture the wrong comment
    /// was reaching for: a caller who hands over a payload without the field gets
    /// the row judged exactly as before, and a claim is never refused for a field
    /// nobody fetched.
    pub created_at: Option<String>,
}

impl Issue {
    /// Parse one payload.
    ///
    /// # Errors
    ///
    /// [`UsageError`] when `id` or `status` is missing — the entry contract.
    pub fn parse(value: &batten_facts::json::Value) -> Result<Self> {
        let field = |key: &str| value.get(key).and_then(batten_facts::json::Value::as_str);
        let id = field("id")
            .ok_or_else(|| {
                UsageError::raise(
                    "claim: not a set of get_issue payloads (need id and status per issue). \
                     Hand-assembling one is the wrong route and the Ready block will \
                     refuse the paraphrase: run `batten mcp call <server> get_issue \
                     '{\"id\":\"<KEY>\"}'`, which stores the whole body, then \
                     `claim check --issue <KEY>` to read it back"
                        .to_owned(),
                )
            })?
            .to_owned();
        let status = value
            .get("status")
            .and_then(|s| {
                s.as_str().map(str::to_owned).or_else(|| {
                    s.get("name")
                        .and_then(batten_facts::json::Value::as_str)
                        .map(str::to_owned)
                })
            })
            .ok_or_else(|| {
                UsageError::raise(format!(
                    "claim: {id} carries no status — the entry contract is id and status"
                ))
            })?;
        Ok(Self {
            id,
            status,
            assigned: value.get("assignee").is_some_and(|value| !value.is_null()),
            live_prs: live_pull_requests(value),
            description: value
                .get("description")
                .and_then(batten_facts::json::Value::as_str)
                .map(str::to_owned),
            created_at: value
                .get("createdAt")
                .and_then(batten_facts::json::Value::as_str)
                .map(str::to_owned),
        })
    }
}

/// Every attachment that is a **live** GitHub pull request, in order.
///
/// LIVE, NOT MERELY PRESENT (CLOUD-520). This rule catches somebody who
/// published before the column moved, which is a claim about an OPEN pull
/// request. A MERGED one is the opposite signal — evidence that work finished —
/// and refusing on it makes an issue released back to Todo permanently
/// unpullable. Measured on CLOUD-479: Todo, unassigned, its own body inviting
/// the next taker, refused on a PR that had merged the day before.
///
/// **The state comes from the CALLER**, and that is forced rather than chosen:
/// the tracker's attachment objects carry `id`, `title`, `subtitle` and `url`
/// and no state at all (measured 2026-08-19), and this gate has no credential to
/// look one up. **Absent refuses**, so a caller supplying nothing gets exactly
/// the old behaviour — this narrowing can only ever turn a false refusal into a
/// pull, never a real competitor into a silent pass. Malformed refuses too: a
/// parse failure must not become a pass.
fn live_pull_requests(value: &batten_facts::json::Value) -> Vec<String> {
    let Some(attachments) = value
        .get("attachments")
        .and_then(batten_facts::json::Value::as_array)
    else {
        return Vec::new();
    };
    attachments
        .iter()
        .filter_map(|attachment| {
            let url = attachment
                .get("url")
                .and_then(batten_facts::json::Value::as_str)?;
            if !is_pull_request_url(url) {
                return None;
            }
            if crate::forge::PullState::of(attachment).is_finished() {
                return None;
            }
            Some(url.rsplit('/').next().unwrap_or(url).to_owned())
        })
        .collect()
}

/// What the caller asked for, beyond the payloads.
#[derive(Debug, Clone, Default)]
pub struct Request {
    /// The deliberate takeover: claim over the competitor refusals and record
    /// what was overridden.
    pub takeover: bool,
    /// "I refined this story in my own session, on purpose" — the one way a
    /// human clears the sequence rules, and it says so in the receipt.
    pub bypass_sequence: bool,
    /// The number of THIS branch's open pull request, as the forge answered it.
    ///
    /// A bundle's draft PR names every row it closes, and the forge's own
    /// automation then moves each to In Progress, assigned, with that PR attached
    /// — before the bundle has pulled any but the first (CLOUD-2697, measured on
    /// #1276). Those rows are this branch's claim, not a competitor's, so a row
    /// whose live PR is this one is judged past the competitor rules. `None` when
    /// the forge was not asked or did not answer, which changes nothing.
    pub own_pr: Option<String>,
    /// The keys this branch's own commits name (`origin/main..HEAD`).
    ///
    /// Every session on one branch shares one tracker identity, so the assignee
    /// cannot tell a second session from a rival; the branch can (CLOUD-2697,
    /// owner's ruling 2026-12-11). A row these commits name, carrying no live PR
    /// of another, is this branch's claim — the case the own-PR test misses when
    /// a row moved before the forge attached the PR. Empty changes nothing.
    pub branch_keys: Vec<String>,
}

/// Which of `keys` the commit `messages` name, each as a whole word so `CLOUD-1`
/// is not found inside `CLOUD-12`. Returned in `keys` order.
pub fn keys_named<'a>(messages: &str, keys: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let word = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    keys.into_iter()
        .filter(|key| {
            messages.match_indices(key).any(|(at, _)| {
                let before = messages[..at].chars().next_back();
                let after = messages[at + key.len()..].chars().next();
                !before.is_some_and(word) && !after.is_some_and(|c| c.is_ascii_alphanumeric())
            })
        })
        .map(str::to_owned)
        .collect()
}

/// What the gate decided.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Verdict {
    /// Every refusal, in the order the issues were judged.
    pub refusals: Vec<Refusal>,
    /// What a takeover overrode, for the receipt to name rather than merely
    /// admit that something was overridden.
    pub overridden: Vec<String>,
}

impl Verdict {
    /// The one remedy a refused verdict names.
    ///
    /// NAMING WHICH HALF REFUSED, because the remedies are different and offering
    /// the wrong one is what shipped the hole CLOUD-816 records: a takeover
    /// answers "the competitor is this branch", a sequence refusal answers "was
    /// this story refined before the session implementing it", and a remedy that
    /// works for the wrong reason reads as permission. An unheld row's remedy wins
    /// (CLOUD-3121), then a sequence refusal's, then the competitor's.
    #[must_use]
    pub fn remedy(&self) -> &'static str {
        let has = |kind| self.refusals.iter().any(|refusal| refusal.kind == kind);
        if has(Kind::Unheld) {
            "claim check: nobody holds this row, so there is nothing to take over. Refine it \
             until `batten ready lint --issue <KEY>` passes, move it to the ready queue, and \
             claim again. --takeover does not apply."
        } else if has(Kind::Sequence) {
            "claim check: a refinement-sequence refusal above, and --takeover does not clear it. \
             If the honest answer is that you refined this yourself, that decision is \
             --bypass-sequence, which says so in the receipt."
        } else {
            "claim check: not pullable — someone is already on it. Pick another issue, or take \
             it over deliberately with --takeover, which mints the receipt and records what it \
             overrode."
        }
    }

    /// Whether a receipt may be minted.
    ///
    /// A [`Kind::Sequence`] or [`Kind::Unheld`] refusal survives a takeover,
    /// which is the arm that makes this module's header true rather than merely
    /// stated.
    #[must_use]
    pub fn pullable(&self, request: &Request) -> bool {
        self.refusals
            .iter()
            .all(|refusal| request.takeover && matches!(refusal.kind, Kind::Competitor))
    }
}

/// Judge a set of issues.
///
/// The competitor rules run first and their answer is final for that issue: if
/// any refused, no reading of the body can make it pullable, so the body is
/// never demanded (CLOUD-526). That also keeps them REACHABLE — without the
/// short-circuit an assigned issue sent without a body would fall through to the
/// readiness rule, be reported as unreadable, and lose the `assigned` refusal it
/// had already earned behind "could not look".
///
/// # Errors
///
/// [`UsageError`] when an issue reaches the readiness rule carrying no body.
/// Refused by name rather than by the readiness predicate's own message, which
/// would send the reader to the wrong question.
pub fn judge(
    cache: &crate::run_cache::ParseCache,
    grammar: &crate::ready::Grammar,
    columns: &crate::board::Columns,
    issues: &[Issue],
    request: &Request,
    root: &Path,
    receipts: Option<&Path>,
) -> Result<Verdict> {
    // THE READY QUEUE IS THE CONSUMER'S WORD (non-negotiable rule 1,
    // CLOUD-1623). It was the literal `"Todo"` here, so on any board spelling
    // its queue differently EVERY row read as not-pullable — a refusal that
    // never lets anyone claim anything, which is the loud direction of this
    // defect and the only reason it would have been noticed at all.
    //
    // Undeclared refuses the RUN rather than every row: a claim gate that
    // cannot name the queue has not decided that nothing is pullable.
    let ready_column = columns.ready().map_err(|undeclared| {
        UsageError::raise(format!(
            "claim: {undeclared}. Declare the column your board calls the ready \
             queue, and this decides again."
        ))
    })?;
    let mut verdict = Verdict::default();
    for issue in issues {
        let before = verdict.refusals.len();
        // THIS BRANCH'S OWN CLAIM: its only live PR is this branch's open one.
        // The column, the assignee and the PR are the forge recording that claim,
        // so none of them is a competitor; the readiness and sequence rules below
        // still decide.
        // Or, carrying no live PR at all, its key is named by this branch's own
        // commits: a sibling session on the branch moved it before the forge
        // attached the PR (CLOUD-2697, owner's ruling 2026-12-11). A row carrying
        // ANOTHER live PR is never this branch's by that route.
        let own = if issue.live_prs.is_empty() {
            request.branch_keys.contains(&issue.id)
        } else {
            issue
                .live_prs
                .iter()
                .all(|number| request.own_pr.as_deref() == Some(number.as_str()))
        };

        if !own {
            if issue.status != ready_column {
                // Only a started column is held ([`Kind::Unheld`]). An undeclared
                // `started` keeps every non-ready row a competitor, as before.
                let held = columns.started.is_empty() || columns.started.contains(&issue.status);
                let kind = if held { Kind::Competitor } else { Kind::Unheld };
                verdict.refusals.push(Refusal {
                    id: issue.id.clone(),
                    // The token carries the consumer's word for the queue, so a
                    // reader is told which column their row failed to be in.
                    rule: format!("not-{} (in {})", ready_column.to_lowercase(), issue.status),
                    kind,
                });
                continue;
            }
            if issue.assigned {
                verdict.refusals.push(Refusal {
                    id: issue.id.clone(),
                    rule: "assigned".to_owned(),
                    kind: Kind::Competitor,
                });
            }
            for number in &issue.live_prs {
                verdict.refusals.push(Refusal {
                    id: issue.id.clone(),
                    rule: format!(
                        "has-pr ({number}) — if it is merged or closed, say so on the attachment \
                         (\"state\": \"merged\") and re-run"
                    ),
                    kind: Kind::Competitor,
                });
            }
        }

        // Skipped wholesale under the bypass: both rules below are about the
        // SEQUENCE of refinement, and the bypass is the one way a human says "I
        // refined it just now, on purpose".
        if request.bypass_sequence {
            continue;
        }
        // The cheap rules have had their say. If any refused, this issue is not
        // pullable and the body cannot change that.
        if verdict.refusals.len() != before {
            continue;
        }

        let Some(description) = &issue.description else {
            return Err(UsageError::raise(format!(
                "claim: {} carries no description, and nothing else has refused it — the \
                 not-ready rule decides on the body. Re-fetch this one issue and try again.",
                issue.id
            )));
        };
        if !is_ready(cache, grammar, issue, description, root)? {
            verdict.refusals.push(Refusal {
                id: issue.id.clone(),
                rule: "not-ready (the Ready block is refused — run `batten ready lint` on it)"
                    .to_owned(),
                kind: Kind::Sequence,
            });
            continue;
        }

        // OUTSIDE A CHECKOUT the question is not applicable rather than
        // unanswerable, and skipping it there closes no hole: the receipt is a
        // side effect of being in a clone, so a run from anywhere else mints
        // nothing for any reader to honour. Refusing would only break the
        // composability this gate and the board sweep share.
        let Some(receipts) = receipts else {
            continue;
        };
        if let Some(refusal) = sequence_refusal(cache.files(), issue, description, receipts)? {
            verdict.refusals.push(refusal);
        }
    }
    verdict.overridden = if request.takeover {
        verdict
            .refusals
            .iter()
            .filter(|refusal| matches!(refusal.kind, Kind::Competitor))
            .map(|refusal| format!("{} {}", refusal.id, refusal.rule))
            .collect()
    } else {
        Vec::new()
    };
    Ok(verdict)
}

/// The refinement-sequence verdict for one issue, read out of this clone's own
/// receipt store.
///
/// **This is the forgery-resistant half.** The payload is agent-supplied, so any
/// CONTENT claim in it can be authored by the thing being checked — the readiness
/// rule alone is a gate an agent satisfies by writing better prose. The baseline
/// is different in kind: a hash this clone wrote down BEFORE the body could be
/// rewritten, living under `$GIT_DIR`, so a restart cannot reset it. A
/// hand-edited payload defeats it, and that is fabrication rather than honest
/// error — outside the threat model, and recorded in the row's own history on the
/// tracker regardless.
///
/// # Errors
///
/// [`UsageError`] — could-not-look — when the receipt or its store EXISTS and
/// cannot be read. That is not a missing receipt: the file may be there and say
/// the body is unchanged, and collapsing the two is CLOUD-251's error one more
/// time.
fn sequence_refusal(
    files: &dyn crate::fsio::files::Files,
    issue: &Issue,
    description: &str,
    receipts: &Path,
) -> Result<Option<Refusal>> {
    // INSIDE a clone, a MISSING stamp is a REFUSAL rather than a pass. The
    // sequence question is answerable here and we simply cannot see the answer,
    // and a gate that silently clears everything it cannot see is the false green
    // this repository keeps re-meeting. The remedy is local and cheap — the
    // SessionStart handler writes it before it does anything else.
    //
    // **THE REMEDY NAMES A TASK THAT EXISTS, which it did not.** This said
    // `.claude/hooks/session-start.sh` — a script RETIRED into declared handler
    // rows, so the one thing the refusal told a reader to run had not existed
    // for some time. That is CLOUD-1050's class exactly, in the file whose own
    // header argues for it: a `msg` was a `String`, so "naming a task that does
    // not exist" was expressible and uncheckable. Measured 2026-09-05, when a
    // session followed this line and found nothing there.
    if !files.exists(&receipts.join(SESSION_STAMP)) {
        return Ok(Some(Refusal {
            id: issue.id.clone(),
            rule: "no-session-stamp (a session start through `batten hook` writes it, or \
                   pass --bypass-sequence)"
                .to_owned(),
            kind: Kind::Sequence,
        }));
    }

    let receipt = receipts.join(format!("{READ_RECEIPT_PREFIX}{}", issue.id));
    let baseline = match read_baseline(files, &receipt, receipts)? {
        // A hollow receipt (`-`, CLOUD-691's class) certifies nothing, so it is
        // absence rather than a weaker yes — the distinction that made this rule
        // opt-out in the first place.
        Some(baseline) if baseline != "-" => baseline,
        _ => {
            // ABSENCE IS NOT AN ANSWER (CLOUD-820). The baseline cannot be reset;
            // it can be DELETED, by an agent's own clone, with no bypass and no
            // record — and it used to fall through to a clock comparison that
            // CLOUD-597 and CLOUD-615 each proved wrong in one direction. So the
            // strong half was opt-out. It is a refusal now.
            return Ok(Some(Refusal {
                id: issue.id.clone(),
                rule: format!(
                    "no-read-receipt (no body baseline for {} under $GIT_DIR/batten-receipts — \
                     read the row over the tracker and the receipt mints itself, or pass \
                     --bypass-sequence)",
                    issue.id
                ),
                kind: Kind::Sequence,
            }));
        }
    };

    // THE DESCRIPTION EXACTLY AS THE TRACKER RETURNED IT, with no trailing
    // newline, because that is what the engine hashed when it minted the baseline
    // (CLOUD-1121). The shell hashed `jq -r`'s output, which appends one, so the
    // two could never agree for any body not already ending in a newline: the rule
    // refused every claim in every clone, unconditionally, and the only way past
    // it was the bypass it reserves for a human's visible decision. It stayed
    // invisible because the suite fabricated the baseline the same wrong way, so
    // reader and fixture agreed with each other and neither agreed with the
    // writer. Sharing `git::blob_id` with the minting side is what makes a second
    // spelling unwritable rather than merely wrong.
    let Some(now) = crate::git::blob_id(description) else {
        return Err(UsageError::raise(format!(
            "claim: could not hash {}'s body to compare against the read this clone recorded",
            issue.id
        )));
    };
    if now == baseline {
        return Ok(None);
    }
    Ok(Some(Refusal {
        id: issue.id.clone(),
        rule: "refined-this-session (body baseline: the body changed since this clone read it)"
            .to_owned(),
        kind: Kind::Sequence,
    }))
}

/// The recorded baseline digest, or `None` where no receipt was written.
///
/// # Errors
///
/// [`UsageError`] when the receipt or the store exists and will not read.
fn read_baseline(
    files: &dyn crate::fsio::files::Files,
    receipt: &Path,
    store: &Path,
) -> Result<Option<String>> {
    // STREAMED (S1): only the first line is read. A receipt that opens and
    // will not read (a directory) fails at that line, and takes the same
    // could-not-look arm the whole read's failure took.
    let first = files
        .open(receipt)
        .and_then(|opened| crate::fsio::stream::lines_of(opened).next().transpose());
    match first {
        Ok(line) => Ok(line.and_then(|line| line.split_whitespace().nth(3).map(str::to_owned))),
        // A path that EXISTS and will not read is could-not-look, and it is the
        // one a suite can exercise without depending on whether the runner is
        // root — where a permission fixture would assert nothing.
        Err(_) if files.exists(receipt) => Err(UsageError::raise(format!(
            "claim: a read receipt exists at {} and cannot be read, so the body baseline could \
             not be looked at — this is not the same as having none",
            receipt.display()
        ))),
        Err(_)
            if files
                .meta(store)
                .is_ok_and(|meta| meta.kind != crate::fsio::files::Kind::Dir) =>
        {
            Err(UsageError::raise(format!(
                "claim: the receipt store at {} is not a readable directory, so no baseline could be \
             looked at",
                store.display()
            )))
        }
        Err(_) => Ok(None),
    }
}

/// The session boundary, written by the `SessionStart` hook before it does
/// anything else, so its presence means a session began in this clone.
const SESSION_STAMP: &str = "session-start";

/// Write the session boundary under `receipts` (CLOUD-1991).
///
/// **THE ENGINE WRITES WHAT THE ENGINE READS.** [`sequence_refusal`] compares an
/// issue's `updatedAt` against this file's mtime, and for its whole life the file
/// was written by a consumer's `mise` task that one `[[hook.handler]]` row
/// dispatched — so the gate's precondition was a task name a repository had to
/// know to declare, and a repository that had not refused every claim with
/// `no-session-stamp`. The write is mechanism with no consumer fact in it: one
/// empty file at a fixed name under the per-worktree receipt store.
///
/// Replaced rather than touched, through [`crate::durable::replace`], so the
/// mtime is the moment of this call — which is the property the ordering rests
/// on: refinement must PREDATE the session that implements it.
///
/// # Errors
///
/// Whatever creating the store or writing the file reports; the caller decides
/// whether a session start may continue without it.
pub fn stamp_session(
    files: &dyn crate::fsio::files::Files,
    receipts: &Path,
) -> std::io::Result<()> {
    files.create_dir_all(receipts)?;
    files.replace(&receipts.join(SESSION_STAMP), b"")
}

/// The prefix `[[mint]] issue-read` writes one file per issue key under.
const READ_RECEIPT_PREFIX: &str = "issue-read.";

/// Whether the issue's Ready block satisfies the checkable clauses.
///
/// Delegates to [`crate::ready`] rather than re-reading the grammar: that module
/// is the single authority the shell program was, and a second reading of it is
/// a copy that drifts silently — the grammar is subtle enough that CLOUD-290's
/// whole-code-span anchor was found only by experiment.
///
/// # Errors
///
/// Propagates the readiness predicate's own could-not-read.
fn is_ready(
    cache: &crate::run_cache::ParseCache,
    grammar: &crate::ready::Grammar,
    issue: &Issue,
    description: &str,
    root: &Path,
) -> Result<bool> {
    let payload = crate::ready::Payload {
        id: issue.id.clone(),
        description: description.to_owned(),
        // The readiness predicate's own cross-checks need the relations, which
        // this gate does not carry. It reports them as could-not-look rather than
        // as violations, so a claim is never refused for a gap in what the caller
        // fetched — CLOUD-679's split, honoured across the module boundary.
        relations_present: false,
        blocked_by: Vec::new(),
        all_relations: Vec::new(),
        // THE CUTOVER APPLIES HERE TOO (CLOUD-472). This read `None` with a
        // comment claiming a `claim check` payload is not a full `get_issue` one
        // and so carries no creation instant. It is one: the refusal's own remedy
        // says to pipe a `get_issue` payload, and all ten this branch claimed with
        // carry `createdAt`. The gap left the ratchet open exactly where work
        // STARTS, with `ready lint` refusing a post-cutover prose block and this
        // gate accepting it — while `graph-check` enforces `Todo => ready-lint
        // exits 0`, so two gates disagreed about one row.
        //
        // Absent stays could-not-look, which is what the wrong comment was
        // reaching for: a caller whose payload omits the field gets the row judged
        // exactly as before.
        created_at: issue.created_at.clone(),
    };
    let report = crate::ready::lint(cache, grammar, &payload, root)?;
    Ok(report.findings.is_empty())
}

// ---------------------------------------------------------------------------
// The claim receipt, and the recovery that re-keys a stranded one.
// ---------------------------------------------------------------------------

/// The filename a claim receipt takes for `branch`.
///
/// A slash is the one character a filename cannot carry and a branch name
/// routinely does. The spelling must match `receipt`'s own — the mediated
/// `claim-needs-receipt` row reads what this writes, and two spellings of one
/// filename mean the gate reports a missing receipt for one that exists.
#[must_use]
pub fn receipt_name(branch: &str) -> String {
    format!("claim.{}", branch.replace('/', "-"))
}

/// The ids an existing receipt for this branch still speaks for.
///
/// Empty for every reason that is not "the same branch, still on the same base":
/// no receipt, an unreadable one, one with no `base` line, or one whose base is
/// not the base being claimed against now. **Could-not-look drops the list rather
/// than carrying it**, which is the safe direction here — a lost claim costs one
/// re-run of `claim check`, while a carried-over stale one is the defect
/// CLOUD-516 measured, where a receipt sat on a restarted branch through four
/// unrelated stories reporting nothing.
///
/// `-` never matches, because [`mint`] writes it for a base that did not resolve
/// and two unresolvable bases are not evidence of the same branch.
fn carried_ids(
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    receipt: &Path,
    base: Option<&str>,
) -> Vec<String> {
    let Some(existing) = receipt_on_the_same_base(stores, files, receipt, base) else {
        return Vec::new();
    };
    existing
        .lines()
        .next()
        .unwrap_or_default()
        .split_whitespace()
        .map(str::to_owned)
        .collect()
}

/// The receipt's bytes, but only when it describes this same branch on this same
/// base — the one condition both carries are guarded by.
///
/// `None` for every reason that is not "the same branch, still on the same base":
/// no receipt, an unreadable one, one with no `base` line, or one whose base is
/// not the base being claimed against now. **Could-not-look drops the record
/// rather than carrying it**, which is the safe direction here — a lost claim
/// costs one re-run of `claim check`, while a carried-over stale one is the
/// defect CLOUD-516 measured, where a receipt sat on a restarted branch through
/// four unrelated stories reporting nothing.
///
/// `-` never matches, because [`mint`] writes it for a base that did not resolve
/// and two unresolvable bases are not evidence of the same branch.
fn receipt_on_the_same_base(
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    receipt: &Path,
    base: Option<&str>,
) -> Option<String> {
    let base = base?;
    let existing = claim_text(stores, files, receipt)?;
    existing
        .lines()
        .filter_map(|line| line.strip_prefix("base "))
        .any(|recorded| recorded == base && recorded != "-")
        .then_some(existing)
}

/// The keys this branch's claim names, as one filename-safe token (CLOUD-1300).
///
/// **What it exists for: a branch NAME outlives the branch it described.** That is
/// CLOUD-516's finding one file over — `git checkout -B <name> origin/main`
/// discards the commits that were the branch while every name-keyed file survives,
/// and the claim receipt answers it by recording the base it was made against. A
/// `[[recorder]]`'s record had no such discriminator at all, so the next attempt on
/// a reused branch name read the previous one's lines as its own. Measured: after
/// PR #810 merged and the branch was reset, `pr-closes.<branch>` still named that
/// PR's keys, and `issue file same`'s exemption was evaluated against them.
///
/// **The CLAIM rather than the base, and the difference is what makes it usable.**
/// A base moves on every rebase, and `land` rebases every lap — keying a record on
/// one would discard it mid-landing, which is the failure it is meant to prevent
/// arriving by another route. A claim is re-minted per PULL and is stable across
/// every rebase in between, so it partitions exactly the attempts that should not
/// see each other.
///
/// `None` is could-not-look — no receipt, or one whose first line is empty — and
/// the caller keeps the unpartitioned path for it rather than inventing a
/// partition, so a branch with no claim behaves exactly as it did before.
#[must_use]
pub fn claimed_token(
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    receipts: &Path,
    branch: &str,
) -> Option<String> {
    let body = claim_text(stores, files, &receipts.join(receipt_name(branch)))?;
    // LINE 1 IS THE ID LIST and `mint` says so in as many words, so this reads the
    // documented position rather than scanning for a shape.
    let ids = body.lines().next()?.trim();
    if ids.is_empty() {
        return None;
    }
    // Filename-safe and order-insensitive: a claim over two keys must produce one
    // token whichever order they were listed in, or a re-claim of the same work
    // would partition itself away from its own record.
    let mut keys: Vec<&str> = ids.split_whitespace().collect();
    if keys.is_empty() {
        return None;
    }
    keys.sort_unstable();
    Some(keys.join("-").replace(['/', '\\', '.'], "-"))
}

/// Write the claim receipt.
///
/// **Only on the pullable path**, which is what makes it a claim rather than a
/// record of an attempt: a refused issue mints nothing.
///
/// Keyed by BRANCH rather than by the commit SHA a verification receipt uses. A
/// verification attests to a property of exact bytes and should expire on an
/// amend; a claim attests to a decision about an *issue*, which every commit on
/// the branch continues to serve, and a SHA-keyed one would demand a re-claim per
/// commit — the false-positive rate that gets a guard bypassed.
///
/// **Pointer-only** (rule 4): keys, a verdict word, timestamps and a base commit.
/// Never a line of the body that was linted.
///
/// # Errors
///
/// [`UsageError`] when the receipt cannot be written.
pub fn mint(
    (stores, files, receipts): (
        &dyn batten_facts::unit_store::Stores,
        &dyn crate::fsio::files::Files,
        &Path,
    ),
    branch: &str,
    issues: &[Issue],
    verdict: &Verdict,
    request: &Request,
    base: Option<&str>,
    claimed_at: &str,
) -> Result<PathBuf> {
    let dest = receipts.join(receipt_name(branch));

    // LINE 1 IS THE ID LIST, exactly where it has always been, so any reader that
    // did parse it still finds it. Everything below is read BY KEY for the same
    // reason: a line added here must not move one somebody else counts on.
    //
    // A SECOND CLAIM ON AN OPEN BRANCH ADDS TO THE LIST RATHER THAN REPLACING IT
    // (CLOUD-472). `mint` has always taken a SLICE, so the many-row shape was
    // expressible in one invocation — but the write is `fs::write`, so a second
    // INVOCATION dropped the first row's claim on the floor. That is the model
    // backwards: one commit is one issue, one branch is as many issues as the
    // work needs, and a second row found mid-branch is claimed and worked there.
    //
    // Measured 2026-09-01: an agent read the branch-keyed receipt as forbidding a
    // second row, declined to pull one onto an open branch, and reported the
    // storage key as the rule. The prose that pointed it there is corrected in
    // `rules/toolchain.md`; this is the half that makes the correction
    // true rather than merely stated.
    //
    // THE BASE IS WHAT MAKES THE UNION SAFE, and it is CLOUD-516's arm reused
    // rather than a new judgement. A branch NAME outlives the branch it described
    // — `git checkout -B <name> origin/main` discards the commits while this file,
    // keyed by the name, survives — so ids carry over only when the recorded base
    // still matches. A restarted branch starts a fresh list, which is exactly the
    // stale-claim defect CLOUD-516 records rather than a case this widens.
    let mut ids: Vec<String> = carried_ids(stores, files, &dest, base);
    for issue in issues {
        if !ids.iter().any(|held| held == &issue.id) {
            ids.push(issue.id.clone());
        }
    }

    let mut body = String::new();
    body.push_str(&ids.join(" "));
    body.push('\n');
    if request.bypass_sequence {
        body.push_str("ready-lint bypassed (--bypass-sequence)\n");
    } else {
        body.push_str("ready-lint pass\n");
    }
    // A takeover is recorded with WHAT it overrode, never as a bare flag: the
    // reason to allow one is that a resumed branch looks identical to a collision,
    // and the only thing that tells them apart afterwards is which rules fired for
    // which ids.
    if !verdict.overridden.is_empty() {
        writeln!(
            body,
            "takeover {} refusal(s) overridden: {}",
            verdict.overridden.len(),
            verdict.overridden.join("; ")
        )?;
    }
    writeln!(body, "claimed-at {claimed_at}")?;
    // THE BASE THIS CLAIM WAS MADE AGAINST (CLOUD-516). A branch NAME outlives the
    // branch it described — `git checkout -B <name> origin/main` discards the
    // commits that were the branch while this file, keyed by the name, survives —
    // so a receipt recording nothing cannot notice, and one claim sat on a
    // restarted branch through four unrelated stories reporting nothing. Recorded
    // rather than derived later: no amount of looking afterwards recovers what was
    // true at claim time. `-` where the base did not resolve, which a reader treats
    // as void rather than as agreement.
    writeln!(body, "base {}", base.unwrap_or("-"))?;
    // THE BRANCH THIS WAS MINTED FOR (CLOUD-733), which the FILENAME already
    // encodes — until the branch is renamed, at which point the filename is the
    // only record and it names something that no longer exists.
    writeln!(body, "branch {branch}")?;

    // THE CLAIM IS A UNIT-STORE ROW TOO (CLOUD-1544): the store's publisher
    // carries it to the next container, so no branch-keyed ref has to. No
    // store (not a repository) writes the file alone; a store that refuses the
    // row fails the claim, since a claim that cannot cross is one the next
    // container cannot see.
    if let Some(units) = units_beside(stores, receipts) {
        units
            .put(
                batten_facts::unit_store::CLAIM,
                receipt_name(branch).as_bytes(),
                body.as_bytes(),
                base.unwrap_or("-"),
            )
            .map_err(|error| {
                UsageError::raise(format!("claim: the unit store refused the claim: {error}"))
            })?;
    }
    files
        .create_dir_all(receipts)
        .and_then(|()| files.replace(&dest, body.as_bytes()))
        .map_err(|_| {
            UsageError::raise(format!(
                "claim: could not write the claim receipt at {}",
                dest.display()
            ))
        })?;
    Ok(dest)
}

/// The unit store of the repository whose receipts directory is `receipts`
/// (CLOUD-1544): that directory sits in the store's git directory, so the work
/// tree [`crate::record::open_units`] resolves from is two levels up. Opened
/// from the git directory itself, `common_dir` resolved another path and the
/// claim's record was read from a store that never held it.
fn units_beside(
    stores: &dyn batten_facts::unit_store::Stores,
    receipts: &Path,
) -> Option<std::sync::Arc<batten_facts::unit_store::Units>> {
    crate::record::open_units_to_read(stores, receipts.parent()?.parent()?)
}

/// The claim receipt at `receipt`: its file, else the unit-store row keyed by
/// its file name (CLOUD-1544), which is how a claim minted in another
/// container reads here after the store's rows are pulled.
fn claim_text(
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    receipt: &Path,
) -> Option<String> {
    if let Ok(text) = files.source_text(receipt) {
        return Some(text);
    }
    let name = receipt.file_name()?.to_str()?;
    // A READ NEVER MINTS THE STORE (perf-gate, `check` 1.54x Ir): with no
    // store file there is no row, and opening one would create it, arm the
    // drain and read the remotes, all to answer `None`.
    // The store sits in the COMMON git dir: git's own `commondir` file names
    // it for a linked worktree, and its absence means the git dir is common.
    // Read off the file, not a repository discovery, which costs ~300k Ir.
    let git_dir = receipt.parent()?.parent()?;
    let common = match files.source_text(&git_dir.join("commondir")) {
        Ok(text) => git_dir.join(text.trim_end()),
        Err(_) => git_dir.to_path_buf(),
    };
    // THE PRESENCE CHECK IS THE RUN'S; opening the store is the unit-store
    // slice's (redb's own file), so a filesystem holding no store answers None.
    if !files
        .meta(&common.join("batten-records").join("units.redb"))
        .is_ok_and(|meta| meta.kind == crate::fsio::files::Kind::File)
    {
        return None;
    }
    let units = receipt.parent().and_then(|dir| units_beside(stores, dir))?;
    let row = units
        .get(batten_facts::unit_store::CLAIM, name.as_bytes())
        .ok()
        .flatten()?;
    // A RELEASED CLAIM READS AS NONE (CLOUD-1544): its record is a tombstone,
    // never a fallback that brings the claim back.
    if batten_facts::unit_store::is_tombstone(&row) {
        return None;
    }
    String::from_utf8(row).ok()
}

/// Release `branch`'s claim (CLOUD-1544): the receipt file goes and its record
/// becomes a tombstone, so the release crosses to every container that pulled
/// the claim, and no reader falls back to the record.
///
/// # Errors
///
/// [`UsageError`] when the store refuses the tombstone or the file will not go.
pub fn release(
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    receipts: &Path,
    branch: &str,
) -> Result<()> {
    let name = receipt_name(branch);
    if let Some(units) = units_beside(stores, receipts) {
        units
            .bury(batten_facts::unit_store::CLAIM, name.as_bytes(), "-")
            .map_err(|error| {
                UsageError::raise(format!(
                    "claim: the unit store refused the release: {error}"
                ))
            })?;
    }
    match files.remove_file(&receipts.join(&name)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(UsageError::raise(
            format!("claim: could not remove the claim receipt `{name}`"),
        )),
        _ => Ok(()),
    }
}

/// A stranded receipt this branch may adopt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Orphan {
    /// The file it lives in.
    pub path: PathBuf,
    /// The branch it records — one that no longer resolves as a ref.
    pub recorded: String,
}

/// Re-key a stranded claim receipt onto `branch` (CLOUD-733).
///
/// A branch NAME outlives nothing, but the receipt keyed by it does: `git branch
/// -m` destroys the old ref and leaves the receipt on disk, describing this exact
/// work and unreachable by every reader. Measured on CLOUD-730, where it cost a
/// closed pull request to recover by hand.
///
/// **This is on the MINT side, and that is the whole design.** The obvious fix is
/// a reader that notices the stray and adopts it, and it cannot work: the mediated
/// claim row fires on the FIRST WRITE, before the branch carries a commit, so the
/// only thing that could corroborate the claim — the issue keys the branch's own
/// commits name — does not exist yet. A reader left to infer from the receipt
/// alone would adopt a stray from a DELETED branch as readily as one from a
/// rename, which is a gate weakening itself on a guess. So the author asserts it,
/// once, and the assertion is recorded.
///
/// ORPHAN, not "any other receipt": one whose recorded branch no longer resolves.
/// A rename destroys exactly one ref, so it produces exactly one orphan, and a
/// receipt belonging to a branch that still exists is that branch's, not a stray.
///
/// # Errors
///
/// [`UsageError`] when this branch already carries a receipt, when nothing is
/// adoptable, or when more than one candidate is and `from` did not pick one.
pub fn adopt(
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    receipts: &Path,
    branch: &str,
    from: Option<&str>,
    lives: &dyn Fn(&str) -> bool,
) -> Result<Orphan> {
    let dest = receipts.join(receipt_name(branch));
    if files.exists(&dest) {
        return Err(UsageError::raise(format!(
            "claim: branch {branch} already carries a claim receipt; adopting over it would \
             discard the claim it records"
        )));
    }
    let mut candidates: Vec<Orphan> = Vec::new();
    let Ok(names) = files.list(receipts) else {
        return Err(UsageError::raise(
            "claim: no receipt store to adopt from".to_owned(),
        ));
    };
    for name in names {
        if !name.starts_with("claim.") {
            continue;
        }
        let path = receipts.join(&name);
        if !files
            .meta(&path)
            .is_ok_and(|meta| meta.kind == crate::fsio::files::Kind::File)
        {
            continue;
        }
        let Ok(text) = files.source_text(&path) else {
            continue;
        };
        // Read by KEY, never by line number: line 1 is the id list every existing
        // reader parses, and `branch` is emitted with the others.
        let Some(recorded) = text
            .lines()
            .find_map(|line| line.strip_prefix("branch "))
            .map(str::trim)
            .filter(|recorded| !recorded.is_empty())
        else {
            // A receipt predating this record is NOT adoptable. Reading "no branch
            // line" as "adopt me" would grandfather in every receipt ever written,
            // which is the direction that turns a recovery into a bypass.
            continue;
        };
        // Still a live branch: this receipt is that branch's, not a stray.
        if lives(recorded) {
            continue;
        }
        if from.is_some_and(|wanted| wanted != recorded) {
            continue;
        }
        candidates.push(Orphan {
            path,
            recorded: recorded.to_owned(),
        });
    }
    candidates.sort_by(|left, right| left.recorded.cmp(&right.recorded));
    let mut found = candidates.into_iter();
    let Some(orphan) = found.next() else {
        return Err(UsageError::raise(
            "claim: no orphaned claim receipt to adopt — every receipt here names a branch that \
             still exists, or records no branch at all"
                .to_owned(),
        ));
    };
    if found.next().is_some() {
        return Err(UsageError::raise(
            "claim: more than one orphaned receipt; name the one this branch continues with \
             --adopt-from"
                .to_owned(),
        ));
    }

    // RECORDED, never silent. A recovery indistinguishable from a clean pull is a
    // bypass wearing a better name — the same reason the takeover names the
    // refusals it overrode. `branch` is rewritten so the receipt keeps describing
    // where it lives, and `adopted-from` keeps where it came from.
    let Ok(text) = files.open(&orphan.path).map(crate::fsio::stream::lines_of) else {
        return Err(UsageError::raise(
            "claim: the orphaned receipt could not be re-read to adopt it".to_owned(),
        ));
    };
    let mut body = String::new();
    for line in text
        .map_while(Result::ok)
        .filter(|line| !line.starts_with("branch "))
    {
        writeln!(body, "{line}")?;
    }
    writeln!(body, "branch {branch}")?;
    writeln!(body, "adopted-from {}", orphan.recorded)?;
    files
        .replace(&dest, body.as_bytes())
        .and_then(|()| files.remove_file(&orphan.path))
        .map_err(|_| {
            UsageError::raise(
                "claim: could not move the orphaned receipt onto this branch".to_owned(),
            )
        })?;
    // THE ORPHAN'S RECORD IS BURIED WITH ITS FILE (CLOUD-1544), or the old
    // branch's claim would come back from the record in the next container.
    if let (Some(units), Some(key)) = (
        units_beside(stores, receipts),
        orphan.path.file_name().and_then(|name| name.to_str()),
    ) {
        let _ = units.bury(batten_facts::unit_store::CLAIM, key.as_bytes(), "-");
    }
    Ok(orphan)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
pub(crate) mod tests {
    use super::*;
    use crate::fsio::files::FilesAt as _;

    /// A RELEASE IS IDEMPOTENT, NEVER SILENT: a receipt already gone releases
    /// cleanly, and one that will not go is refused.
    ///
    /// Fails by: refusing a second release of the same branch (the guard read
    /// as any error), or reporting a receipt that would not go as released
    /// (the guard read as `NotFound` only).
    #[test]
    fn a_gone_receipt_releases_and_one_that_will_not_go_is_refused() {
        use crate::fsio::files::Files as _;
        let files = crate::fsio::memory::Memory::new();
        let receipts = Path::new("/memory/claim-release-guard/repo/.git/receipts");
        files.create_dir_all_at(receipts).unwrap();
        files
            .write_at(receipts.join(receipt_name("held")), "a b c -\n")
            .unwrap();
        assert!(
            release(&batten_facts::unit_store::OnDisk, &files, receipts, "held").is_ok(),
            "a held receipt releases"
        );
        assert!(
            !files.exists(&receipts.join(receipt_name("held"))),
            "the released receipt is gone from the store it was handed"
        );
        assert!(
            release(&batten_facts::unit_store::OnDisk, &files, receipts, "gone").is_ok(),
            "no receipt file releases cleanly"
        );
        files
            .create_dir_all_at(receipts.join(receipt_name("stuck")).join("held"))
            .unwrap();
        assert!(
            release(&batten_facts::unit_store::OnDisk, &files, receipts, "stuck").is_err(),
            "a receipt path that cannot be removed is refused"
        );
    }

    #[cfg(test)]
    /// Fails by: readiness answered as a constant rather than by the one
    /// definition of Ready.
    #[test]
    fn readiness_is_the_ready_lints_own_answer() {
        let grammar = crate::ready::Grammar::committed();
        let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
        let issue =
            Issue::parse(&batten_facts::json::json!({"id": "A-1", "status": "Todo"})).unwrap();
        let refined = "**Refinement — Ready (a summary)**\n\
                       * **Source of truth (§1).** One artifact.\n\
                       * **Commit / bump (§6).** `ci` → **no bump**.\n";
        assert!(
            is_ready(
                &crate::run_cache::ParseCache::off(),
                grammar,
                &issue,
                refined,
                root
            )
            .unwrap()
        );
        assert!(
            !is_ready(
                &crate::run_cache::ParseCache::off(),
                grammar,
                &issue,
                "no block",
                root
            )
            .unwrap()
        );
    }

    /// This repository's own ready-queue column, as `batten.toml` declares it.
    ///
    /// An INPUT to the predicate now rather than a constant inside it — which is
    /// the whole of CLOUD-1623, made visible at every call site below.
    fn test_columns() -> crate::board::Columns {
        crate::board::Columns {
            ready: Some("Todo".to_owned()),
            in_progress: Some("In Progress".to_owned()),
            review: Some("In Review".to_owned()),
            started: vec![
                "In Progress".to_owned(),
                "In Review".to_owned(),
                "Done".to_owned(),
            ],
        }
    }

    /// A tracker row with just the two fields the sequence rules read.
    fn issue(id: &str, status: &str) -> Issue {
        Issue {
            id: id.to_owned(),
            status: status.to_owned(),
            assigned: false,
            live_prs: Vec::new(),
            description: None,
            created_at: None,
        }
    }

    /// CLOUD-3121. Fails by: a Backlog or Canceled row refused as `Competitor`,
    /// or pullable under a takeover; or a started row, or any row on a board
    /// declaring no `started`, losing its competitor refusal.
    #[test]
    fn a_row_nobody_holds_is_unheld_and_takeover_cannot_claim_it() {
        let grammar = crate::ready::Grammar::committed();
        let takeover = Request {
            takeover: true,
            ..Request::default()
        };
        let judged_on = |columns: &crate::board::Columns, row: Issue| {
            judge(
                &crate::run_cache::ParseCache::off(),
                grammar,
                columns,
                &[row],
                &takeover,
                &crate::fixture_root::fixture_root(
                    "a_row_nobody_holds_is_unheld_and_takeover_cannot_claim_it",
                ),
                None,
            )
            .expect("a non-ready row needs no body")
        };
        let judged = |row: Issue| judged_on(&test_columns(), row);
        let backlog = judged(issue("CLOUD-1", "Backlog"));
        assert_eq!(backlog.refusals[0].kind, Kind::Unheld);
        assert!(
            !backlog.pullable(&takeover),
            "a takeover cannot claim a row nobody holds"
        );
        let retired = judged(issue("CLOUD-2", "Canceled"));
        assert_eq!(retired.refusals[0].kind, Kind::Unheld);
        let held = judged(issue("CLOUD-3", "In Progress"));
        assert_eq!(held.refusals[0].kind, Kind::Competitor);
        let undeclared = crate::board::Columns {
            started: Vec::new(),
            ..test_columns()
        };
        let before = judged_on(&undeclared, issue("CLOUD-4", "Backlog"));
        assert_eq!(before.refusals[0].kind, Kind::Competitor);
    }

    /// Each kind's remedy and token, and the precedence between remedies. Fails
    /// by: a mixed verdict naming the takeover, or a token drifting from the
    /// `--json` contract.
    #[test]
    fn each_refusal_kind_names_its_own_remedy_and_token() {
        let of = |kinds: &[Kind]| Verdict {
            refusals: kinds
                .iter()
                .map(|&kind| Refusal {
                    id: "CLOUD-1".to_owned(),
                    rule: "r".to_owned(),
                    kind,
                })
                .collect(),
            ..Verdict::default()
        };
        assert!(
            of(&[Kind::Competitor])
                .remedy()
                .contains("someone is already on it")
        );
        assert!(
            of(&[Kind::Competitor, Kind::Sequence])
                .remedy()
                .contains("--bypass-sequence")
        );
        assert!(
            of(&[Kind::Sequence, Kind::Unheld, Kind::Competitor])
                .remedy()
                .contains("nobody holds this row")
        );
        assert_eq!(
            [Kind::Competitor, Kind::Sequence, Kind::Unheld].map(Kind::token),
            ["competitor", "sequence", "unheld"]
        );
    }

    /// A payload as `Issue::parse` reads one, so the field under test comes
    /// through the real parser rather than being set by hand.
    fn parsed(id: &str, created_at: Option<&str>) -> Issue {
        let mut value = batten_facts::json::json!({"id": id, "status": "Todo"});
        if let Some(stamp) = created_at {
            value["createdAt"] = batten_facts::json::Value::String(stamp.to_owned());
        }
        Issue::parse(&value).expect("the entry contract is id and status")
    }

    /// THE CUTOVER REACHES THE CLAIM PATH (CLOUD-472). `is_ready` passed `None`
    /// here with a comment claiming a `claim check` payload is not a full
    /// `get_issue` one — it is, and all ten payloads this branch claimed with
    /// carry the field. The gap left `ready lint` refusing a post-cutover prose
    /// block while this gate accepted it, at the moment work starts.
    #[test]
    fn the_creation_instant_survives_the_parse() {
        assert_eq!(
            parsed("CLOUD-1", Some("2026-09-02T10:00:00.000Z")).created_at,
            Some("2026-09-02T10:00:00.000Z".to_owned())
        );
    }

    /// COULD-NOT-LOOK, and it is the arm that keeps the fix from over-refusing:
    /// a payload without the field leaves the row judged exactly as before, so a
    /// claim is never refused for something nobody fetched. Without this case the
    /// parse could default to a stamp and every prose row would refuse.
    #[test]
    fn a_payload_with_no_creation_instant_carries_none() {
        assert_eq!(parsed("CLOUD-1", None).created_at, None);
    }

    /// A wiped receipts directory, per case, on tmpfs where the host has one:
    /// the receipt writes are durable, and an fsync on a disk-backed temp dir
    /// put these cases over the 10 ms trophy budget (CLOUD-3122).
    fn scratch(name: &str) -> PathBuf {
        let dir = crate::claim::tests::scratch_base()
            .join("batten-claim-tests")
            .join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Where a claim case keeps its files: `/dev/shm` when it is a directory,
    /// else the platform temp dir.
    pub(crate) fn scratch_base() -> PathBuf {
        let shm = Path::new("/dev/shm");
        if shm.is_dir() {
            shm.to_path_buf()
        } else {
            std::env::temp_dir()
        }
    }

    /// Mint through the real function, so these cases exercise the write the
    /// engine actually performs rather than a hand-rolled file.
    fn mint_one(receipts: &Path, id: &str, base: Option<&str>) -> String {
        let dest = mint(
            (
                &batten_facts::unit_store::OnDisk,
                &crate::fsio::disk::Disk,
                receipts,
            ),
            "user/branch",
            &[issue(id, "Todo")],
            &Verdict::default(),
            &Request::default(),
            base,
            "2026-09-01T00:00:00Z",
        )
        .unwrap();
        crate::fsio::stream::source_text(dest).unwrap()
    }

    /// **A claim is minted and read back through the run's filesystem alone**
    /// (AU31): the receipt lands in the case's in-memory store, its token reads
    /// back from there, and the disk holds nothing at the path.
    ///
    /// Fails by: `mint` writing, or `claim_text` reading, around the seam.
    #[test]
    fn a_claim_minted_in_the_runs_filesystem_reads_back_from_it() {
        use crate::fsio::files::Files as _;
        let files = crate::fsio::memory::Memory::new();
        let receipts = PathBuf::from("/claim-held/.git/batten-receipts");
        let dest = mint(
            (&batten_facts::unit_store::OnDisk, &files, &receipts),
            "user/branch",
            &[issue("CLOUD-7", "Todo"), issue("CLOUD-3", "Todo")],
            &Verdict::default(),
            &Request::default(),
            Some("abc123"),
            "2026-09-01T00:00:00Z",
        )
        .unwrap();
        assert!(files.exists(&dest), "the receipt is in the run's store");
        assert!(
            !dest.exists(),
            "nothing reached the disk: {}",
            dest.display()
        );
        assert_eq!(
            claimed_token(
                &batten_facts::unit_store::OnDisk,
                &files,
                &receipts,
                "user/branch"
            )
            .as_deref(),
            Some("CLOUD-3-CLOUD-7")
        );
    }

    /// A CLAIM CROSSES CONTAINERS AS A UNIT-STORE ROW (CLOUD-1544): minted in a
    /// repository, its file gone (a fresh container holds only the pulled
    /// rows), the branch's claim still reads from the row.
    ///
    /// Fails by: `mint` writing the file alone, or `claimed_token` reading the
    /// file alone.
    #[test]
    fn a_claim_reads_from_its_unit_row_when_the_file_is_gone() {
        let repo = scratch("claim-row");
        crate::gitwrite::init_on_main(&repo).unwrap();
        let receipts = repo.join(".git").join("batten-receipts");
        mint_one(&receipts, "CLOUD-9", Some("abc123"));
        std::fs::remove_file(receipts.join(receipt_name("user/branch"))).unwrap();
        assert_eq!(
            claimed_token(
                &batten_facts::unit_store::OnDisk,
                &crate::fsio::disk::Disk,
                &receipts,
                "user/branch"
            )
            .as_deref(),
            Some("CLOUD-9")
        );
    }

    /// A CLAIM READ NEVER MINTS THE STORE (perf-gate): with no claim file and
    /// no store, the answer is `None` and the store file does not appear.
    ///
    /// Fails by: `claim_text` opening the unit store to look a row up, which
    /// creates `units.redb` and arms the drain on every `batten check`.
    #[test]
    fn an_unclaimed_read_creates_no_store() {
        let repo = scratch("claim-no-store");
        crate::gitwrite::init_on_main(&repo).unwrap();
        let receipts = repo.join(".git").join("batten-receipts");
        assert_eq!(
            claimed_token(
                &batten_facts::unit_store::OnDisk,
                &crate::fsio::disk::Disk,
                &receipts,
                "user/branch"
            ),
            None
        );
        let store = crate::record::units_path(
            &batten_fsio::disk::Disk,
            &batten_ambient::host::HostEnv::default(),
            &repo,
        )
        .unwrap();
        assert!(!store.exists(), "a read created {}", store.display());
    }

    /// ONE BRANCH, MANY ISSUES (CLOUD-472). The receipt's first line has always
    /// been an id LIST and `mint` has always taken a slice, but the write is a
    /// whole-file replace — so a second `claim check` INVOCATION dropped the first
    /// row's claim silently. That is the branching model backwards: a second row
    /// found mid-branch is claimed and worked there.
    #[test]
    fn a_second_claim_on_an_open_branch_joins_the_first() {
        let receipts = scratch("second-claim");
        mint_one(&receipts, "CLOUD-1", Some("abc123"));
        let body = mint_one(&receipts, "CLOUD-2", Some("abc123"));
        assert_eq!(
            body.lines().next().unwrap(),
            "CLOUD-1 CLOUD-2",
            "the branch speaks for both rows:\n{body}"
        );
    }

    /// ANTI-VACUITY: the union must not turn a re-claim into a duplicate, or the
    /// list grows without bound across the laps a long branch makes.
    #[test]
    fn re_claiming_the_same_row_does_not_duplicate_it() {
        let receipts = scratch("re-claim");
        mint_one(&receipts, "CLOUD-1", Some("abc123"));
        let body = mint_one(&receipts, "CLOUD-1", Some("abc123"));
        assert_eq!(body.lines().next().unwrap(), "CLOUD-1", "{body}");
    }

    /// A RESTARTED BRANCH STARTS A FRESH LIST, which is CLOUD-516's arm reused
    /// rather than widened. `git checkout -B <name> origin/main` discards the
    /// commits while the receipt, keyed by the NAME, survives — so carrying ids
    /// across a changed base is exactly the stale claim that sat through four
    /// unrelated stories reporting nothing.
    #[test]
    fn a_branch_restarted_on_a_new_base_carries_no_earlier_ids() {
        let receipts = scratch("restarted");
        mint_one(&receipts, "CLOUD-1", Some("abc123"));
        let body = mint_one(&receipts, "CLOUD-2", Some("def456"));
        assert_eq!(body.lines().next().unwrap(), "CLOUD-2", "{body}");
    }

    /// COULD-NOT-LOOK DROPS THE LIST rather than carrying it. `mint` writes `-`
    /// for a base that did not resolve, and two unresolvable bases are not
    /// evidence of the same branch — a lost claim costs one re-run, a carried
    /// stale one is the defect.
    #[test]
    fn an_unresolvable_base_carries_nothing_in_either_direction() {
        let receipts = scratch("no-base");
        mint_one(&receipts, "CLOUD-1", None);
        let body = mint_one(&receipts, "CLOUD-2", None);
        assert_eq!(body.lines().next().unwrap(), "CLOUD-2", "{body}");
    }

    #[test]
    fn a_merged_pull_request_is_a_predecessor_rather_than_a_competitor() {
        // CLOUD-520, measured on CLOUD-479: Todo, unassigned, its own body
        // inviting the next taker, refused on a PR that had merged the day
        // before. A merged PR is evidence the work finished, not that it is in
        // flight, and refusing on it makes a released issue permanently
        // unpullable.
        let merged = batten_facts::json::json!({
            "id": "CLOUD-1", "status": "Todo",
            "attachments": [{ "url": "https://github.com/o/r/pull/376", "state": "merged" }]
        });
        let Ok(parsed) = Issue::parse(&merged) else {
            panic!("a well-formed payload must parse")
        };
        assert!(parsed.live_prs.is_empty());
    }

    #[test]
    fn an_open_pull_request_still_refuses_and_an_absent_state_refuses_too() {
        // The narrowing must only ever turn a false refusal into a pull, never a
        // real competitor into a silent pass — so absent refuses.
        for attachment in [
            batten_facts::json::json!({ "url": "https://github.com/o/r/pull/9", "state": "open" }),
            batten_facts::json::json!({ "url": "https://github.com/o/r/pull/9" }),
            batten_facts::json::json!({ "url": "https://github.com/o/r/pull/9", "state": "nonsense" }),
        ] {
            let value = batten_facts::json::json!({
                "id": "CLOUD-1", "status": "Todo", "attachments": [attachment]
            });
            let Ok(parsed) = Issue::parse(&value) else {
                panic!("a well-formed payload must parse")
            };
            assert_eq!(
                parsed.live_prs,
                [String::from("9")],
                "only an explicit merged/closed reading may stand down"
            );
        }
    }

    #[test]
    fn a_takeover_clears_a_competitor_and_never_a_sequence_refusal() {
        // CLOUD-816. The two shared a counter once, so `--takeover` cleared
        // `refined-this-session` — the whole of CLOUD-431 — on a payload with no
        // competitor at all.
        let verdict = Verdict {
            refusals: vec![
                Refusal {
                    id: "CLOUD-1".to_owned(),
                    rule: "assigned".to_owned(),
                    kind: Kind::Competitor,
                },
                Refusal {
                    id: "CLOUD-1".to_owned(),
                    rule: "not-ready".to_owned(),
                    kind: Kind::Sequence,
                },
            ],
            overridden: Vec::new(),
        };
        let takeover = Request {
            takeover: true,
            bypass_sequence: false,
            own_pr: None,
            branch_keys: Vec::new(),
        };
        assert!(
            !verdict.pullable(&takeover),
            "a takeover must not clear a sequence refusal"
        );

        let competitor_only = Verdict {
            refusals: vec![Refusal {
                id: "CLOUD-1".to_owned(),
                rule: "assigned".to_owned(),
                kind: Kind::Competitor,
            }],
            overridden: Vec::new(),
        };
        assert!(competitor_only.pullable(&takeover));
        assert!(!competitor_only.pullable(&Request::default()));
    }

    #[test]
    fn a_status_that_is_not_todo_short_circuits_the_rest() {
        // The body is never demanded once a competitor rule has answered, which
        // is CLOUD-526's projection: three of the four rules never look at it.
        let issues = [issue("CLOUD-1", "In Progress")];
        let grammar = crate::ready::Grammar::committed();
        let Ok(verdict) = judge(
            &crate::run_cache::ParseCache::off(),
            grammar,
            &test_columns(),
            &issues,
            &Request::default(),
            &crate::fixture_root::fixture_root("a_status_that_is_not_todo_short_circuits_the_rest"),
            None,
        ) else {
            panic!("a non-Todo issue needs no body")
        };
        assert_eq!(verdict.refusals.len(), 1);
        assert!(verdict.refusals[0].rule.starts_with("not-todo"));
    }

    /// CLOUD-2697: a bundle's draft PR moves every row it closes to In Progress,
    /// assigned, with that PR attached. Fails by: that row refused as held by
    /// another when the PR is this branch's own, or a DIFFERENT PR let through.
    #[test]
    fn a_row_held_only_by_this_branchs_own_pr_is_its_claim() {
        let held = Issue {
            assigned: true,
            live_prs: vec![String::from("1276")],
            ..issue("CLOUD-1", "In Progress")
        };
        let grammar = crate::ready::Grammar::committed();
        let judged = |own: Option<&str>| {
            let request = Request {
                own_pr: own.map(str::to_owned),
                ..Request::default()
            };
            judge(
                &crate::run_cache::ParseCache::off(),
                grammar,
                &test_columns(),
                std::slice::from_ref(&held),
                &request,
                &crate::fixture_root::fixture_root(
                    "a_row_held_only_by_this_branchs_own_pr_is_its_claim",
                ),
                None,
            )
        };
        // Its own: past every competitor rule, so the body is what decides — and
        // this one carries none, which is the readiness rule asking for it.
        assert!(
            judged(Some("1276")).is_err(),
            "this branch's own row reaches the readiness rule"
        );
        // Another PR is still a competitor, column first.
        let Ok(other) = judged(Some("1300")) else {
            panic!("a competitor needs no body")
        };
        assert!(other.refusals[0].rule.starts_with("not-todo"));
        // And no answer from the forge changes nothing.
        let Ok(unknown) = judged(None) else {
            panic!("a competitor needs no body")
        };
        assert!(unknown.refusals[0].rule.starts_with("not-todo"));
    }

    /// CLOUD-2697 (owner's ruling 2026-12-11): a second session on the same
    /// branch is not a rival. A row moved before the forge attached the PR carries
    /// no live PR, so the own-PR test cannot see it; the branch's own commits
    /// naming the key can. Fails by: that row refused as a competitor, or a row
    /// carrying ANOTHER branch's PR let through because this branch names it.
    #[test]
    fn a_row_this_branchs_commits_name_is_its_claim_for_every_session() {
        let moved = Issue {
            assigned: true,
            ..issue("CLOUD-1", "In Progress")
        };
        let rivals = Issue {
            live_prs: vec![String::from("1300")],
            ..moved.clone()
        };
        let grammar = crate::ready::Grammar::committed();
        // The keys come the way `with_own_pr` takes them: named by the branch's
        // commit messages, so a second session reading the same log agrees.
        let judged = |row: &Issue, log: &str| {
            let request = Request {
                branch_keys: keys_named(log, ["CLOUD-1", "CLOUD-2"]),
                ..Request::default()
            };
            judge(
                &crate::run_cache::ParseCache::off(),
                grammar,
                &test_columns(),
                std::slice::from_ref(row),
                &request,
                // Never read: each case is decided before the body is. Its
                // own root all the same, never the working directory
                // (`git::tests::no_lib_case_hands_the_cwd_as_a_root`).
                &crate::fixture_root::fixture_root(
                    "a_row_this_branchs_commits_name_is_its_claim_for_every_session",
                ),
                None,
            )
        };
        assert!(
            judged(&moved, "feat: the first session's work (CLOUD-1)\n").is_err(),
            "this branch's own row reaches the readiness rule"
        );
        let Ok(unnamed) = judged(&moved, "feat: another row's work (CLOUD-2)\n") else {
            panic!("a competitor needs no body")
        };
        assert!(unnamed.refusals[0].rule.starts_with("not-todo"));
        let Ok(rival) = judged(&rivals, "feat: the first session's work (CLOUD-1)\n") else {
            panic!("a competitor needs no body")
        };
        assert!(rival.refusals[0].rule.starts_with("not-todo"));
    }

    /// Fails by: a key matched inside a longer one (`CLOUD-1` in `CLOUD-12`), or
    /// after a word character, `-` and `_` included (`X-CLOUD-4`, `a_CLOUD-5`).
    #[test]
    fn a_key_is_named_only_as_a_whole_word() {
        let named = keys_named(
            "fix(claim): CLOUD-12 and CLOUD-3.\n",
            ["CLOUD-1", "CLOUD-3", "CLOUD-12"],
        );
        assert_eq!(named, [String::from("CLOUD-3"), String::from("CLOUD-12")]);
        let glued = keys_named(
            "X-CLOUD-4 a_CLOUD-5 xCLOUD-6\n",
            ["CLOUD-4", "CLOUD-5", "CLOUD-6"],
        );
        assert!(glued.is_empty(), "{glued:?}");
    }

    /// CLOUD-2697's "ONLY": a row carrying this branch's PR FIRST and a rival's
    /// live PR SECOND is not this branch's claim. Fails by: the own-claim test
    /// reading the first live PR alone, which let that row past every competitor
    /// rule; or a rival's PR left out of the refusals.
    #[test]
    fn a_rivals_live_pr_beside_this_branchs_own_keeps_the_row_a_competitor() {
        let parsed = Issue::parse(&batten_facts::json::json!({
            "id": "CLOUD-1", "status": "In Progress",
            "attachments": [
                { "url": "https://github.com/o/r/pull/1276", "state": "open" },
                { "url": "https://github.com/o/r/pull/1300", "state": "open" }
            ]
        }));
        let Ok(parsed) = parsed else {
            panic!("a well-formed payload must parse")
        };
        assert_eq!(
            parsed.live_prs,
            [String::from("1276"), String::from("1300")]
        );
        let request = Request {
            own_pr: Some(String::from("1276")),
            ..Request::default()
        };
        let grammar = crate::ready::Grammar::committed();
        let Ok(verdict) = judge(
            &crate::run_cache::ParseCache::off(),
            grammar,
            &test_columns(),
            std::slice::from_ref(&parsed),
            &request,
            &crate::fixture_root::fixture_root(
                "a_rivals_live_pr_beside_this_branchs_own_keeps_the_row_a_competitor",
            ),
            None,
        ) else {
            panic!("a competitor needs no body")
        };
        assert!(
            verdict.refusals[0].rule.starts_with("not-todo"),
            "{verdict:?}"
        );
    }

    #[test]
    fn an_unrefusable_issue_with_no_body_is_a_usage_error_rather_than_a_pass() {
        // Reaching the readiness rule with nothing to read is could-not-look, and
        // it is refused BY NAME so the reader is sent to the right question.
        let issues = [issue("CLOUD-1", "Todo")];
        let grammar = crate::ready::Grammar::committed();
        let answer = judge(
            &crate::run_cache::ParseCache::off(),
            grammar,
            &test_columns(),
            &issues,
            &Request::default(),
            &crate::fixture_root::fixture_root(
                "an_unrefusable_issue_with_no_body_is_a_usage_error_rather_than_a_pass",
            ),
            None,
        );
        assert!(
            answer.is_err(),
            "a bodyless payload must not read as pullable"
        );
    }

    #[test]
    fn only_a_non_null_assignee_is_an_assignment() {
        let read = |assignee: batten_facts::json::Value| {
            Issue::parse(&batten_facts::json::json!({
                "id": "CLOUD-1", "status": "Todo", "assignee": assignee
            }))
            .unwrap()
            .assigned
        };
        assert!(read(batten_facts::json::json!("someone")));
        assert!(!read(batten_facts::json::Value::Null));
    }

    /// Fails by: a body the Ready lint refuses passing the not-ready rule.
    #[test]
    fn a_body_with_no_ready_block_is_refused_as_not_ready() {
        let mut todo = issue("CLOUD-1", "Todo");
        todo.description = Some(String::from("A body with no Ready block at all."));
        let verdict = judge(
            &crate::run_cache::ParseCache::off(),
            crate::ready::Grammar::committed(),
            &test_columns(),
            &[todo],
            &Request::default(),
            &crate::fixture_root::fixture_root(
                "a_body_with_no_ready_block_is_refused_as_not_ready",
            ),
            None,
        )
        .unwrap();
        assert_eq!(verdict.refusals.len(), 1);
        assert!(verdict.refusals[0].rule.starts_with("not-ready"));
    }

    /// The rule half of a sequence verdict, or `None`.
    fn sequence(
        files: &dyn crate::fsio::files::Files,
        receipts: &Path,
        description: &str,
    ) -> Option<String> {
        sequence_refusal(files, &issue("CLOUD-1", "Todo"), description, receipts)
            .unwrap()
            .map(|refusal| refusal.rule)
    }

    /// Fails by: a missing stamp, a missing or hollow receipt, or a changed
    /// body admitted, or an unchanged one refused.
    #[test]
    fn the_sequence_rule_reads_the_stamp_the_receipt_and_the_body() {
        use crate::fsio::files::Files as _;
        let files = crate::fsio::memory::Memory::new();
        // THE STORE IS THE CASE'S OWN (AU31), rooted where only it holds a file.
        let receipts = PathBuf::from("/memory/batten-claim-tests/sequence");
        files.create_dir_all_at(&receipts).unwrap();
        let body = "the body as read";
        assert!(
            sequence(&files, &receipts, body)
                .unwrap()
                .starts_with("no-session-stamp")
        );
        stamp_session(&files, &receipts).unwrap();
        assert!(files.is_file(&receipts.join(SESSION_STAMP)));
        assert!(
            sequence(&files, &receipts, body)
                .unwrap()
                .starts_with("no-read-receipt")
        );
        let receipt = receipts.join(format!("{READ_RECEIPT_PREFIX}CLOUD-1"));
        files.write_at(&receipt, "a b c -\n").unwrap();
        assert!(
            sequence(&files, &receipts, body)
                .unwrap()
                .starts_with("no-read-receipt")
        );
        let digest = crate::git::blob_id(body).unwrap();
        files
            .write_at(&receipt, format!("a b c {digest}\n"))
            .unwrap();
        assert_eq!(sequence(&files, &receipts, body), None);
        assert!(
            sequence(&files, &receipts, "a body rewritten since")
                .unwrap()
                .starts_with("refined-this-session")
        );
    }

    /// Fails by: a receipt that exists and will not read, or a store that is
    /// not a directory, answered as no receipt — or a plain absence refused.
    #[test]
    fn a_baseline_that_cannot_be_looked_at_is_not_an_absent_one() {
        use crate::fsio::files::Files as _;
        // THE STORE IS THE CASE'S OWN, in memory (AU31): the disk holds none of
        // it, so a read that reached the disk would answer every arm `None`.
        let files = crate::fsio::memory::Memory::new();
        let store = std::path::PathBuf::from("/claim-baseline/.git/batten-receipts");
        files.create_dir_all(&store).unwrap();
        let receipt = store.join(format!("{READ_RECEIPT_PREFIX}CLOUD-1"));
        assert_eq!(read_baseline(&files, &receipt, &store).unwrap(), None);
        files.replace(&receipt, b"a b c digest\n").unwrap();
        assert_eq!(
            read_baseline(&files, &receipt, &store).unwrap().as_deref(),
            Some("digest")
        );
        files.remove_file(&receipt).unwrap();
        files.create_dir_all(&receipt).unwrap();
        assert!(
            read_baseline(&files, &receipt, &store).is_err(),
            "a receipt that will not read"
        );
        let file_store = store.join("not-a-dir");
        files.replace(&file_store, b"").unwrap();
        assert!(read_baseline(&files, &file_store.join("x"), &file_store).is_err());
    }

    /// Fails by: a takeover minted with no record of what it overrode, or a
    /// record written for one that overrode nothing.
    #[test]
    fn a_receipt_records_what_a_takeover_overrode() {
        let receipts = scratch("takeover-record");
        let overrode = Verdict {
            refusals: Vec::new(),
            overridden: vec![String::from("CLOUD-1 assigned")],
        };
        let dest = mint(
            (
                &batten_facts::unit_store::OnDisk,
                &crate::fsio::disk::Disk,
                &receipts,
            ),
            "user/branch",
            &[issue("CLOUD-1", "Todo")],
            &overrode,
            &Request::default(),
            Some("abc"),
            "2026-09-01T00:00:00Z",
        )
        .unwrap();
        let body = crate::fsio::stream::source_text(dest).unwrap();
        assert!(
            body.contains("takeover 1 refusal(s) overridden: CLOUD-1 assigned\n"),
            "{body}"
        );
        assert!(!mint_one(&scratch("no-takeover"), "CLOUD-1", None).contains("takeover"));
    }

    /// Fails by: a directory, a file that is not a claim receipt, a receipt
    /// naming no branch, or the wrong named orphan adopted — or the old branch
    /// line carried onto the new receipt.
    #[test]
    fn adoption_moves_exactly_the_named_orphan_onto_this_branch() {
        use crate::fsio::files::Files as _;
        // THE STORE IS THE CASE'S OWN, in memory (AU31): the disk holds none of
        // these receipts, so an adoption that reached it would find no orphan.
        let files = crate::fsio::memory::Memory::new();
        let receipts = std::path::PathBuf::from("/claim-adopt/.git/batten-receipts");
        files.create_dir_all(&receipts.join("claim.dir")).unwrap();
        for (name, body) in [
            (receipt_name("old"), "CLOUD-1\nbranch old\n"),
            (receipt_name("older"), "CLOUD-2\nbranch older\n"),
            (receipt_name("blank"), "CLOUD-3\nbranch \n"),
            (String::from("notes.txt"), "branch stray\n"),
        ] {
            files
                .replace(&receipts.join(name), body.as_bytes())
                .unwrap();
        }
        let orphan = adopt(
            &batten_facts::unit_store::OnDisk,
            &files,
            &receipts,
            "new",
            Some("old"),
            &|_| false,
        )
        .unwrap();
        assert_eq!(orphan.recorded, "old");
        assert_eq!(
            files
                .source_text(&receipts.join(receipt_name("new")))
                .unwrap(),
            "CLOUD-1\nbranch new\nadopted-from old\n"
        );
        assert!(!files.exists(&receipts.join(receipt_name("old"))));
    }

    #[test]
    fn a_claimed_token_is_the_sorted_keys_of_the_receipts_first_line() {
        let files = crate::fsio::memory::Memory::new();
        let receipts = files.scratch("token");
        assert_eq!(receipt_name("user/branch"), "claim.user-branch");
        assert_eq!(
            claimed_token(
                &batten_facts::unit_store::OnDisk,
                &files,
                &receipts,
                "user/branch"
            ),
            None
        );
        files
            .replace_at(
                receipts.join(receipt_name("user/branch")),
                "CLOUD-2 CLOUD-1\nbase abc\n",
            )
            .unwrap();
        assert_eq!(
            claimed_token(
                &batten_facts::unit_store::OnDisk,
                &files,
                &receipts,
                "user/branch"
            )
            .as_deref(),
            Some("CLOUD-1-CLOUD-2")
        );
    }
}
