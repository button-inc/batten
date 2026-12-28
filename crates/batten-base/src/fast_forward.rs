//! Asking the fast-forward bot to land a head, and reading the answer it gave
//! THIS request.
//!
//! # Why this is a module and not three lines in the lap
//!
//! The lap's other four steps decide from something local — a rebase outcome, a
//! gate's exit code, a push's CAS report. This one asks a THIRD PARTY and then
//! has to work out which of that party's answers was addressed to it, and the
//! whole difficulty is in the second half. So the protocol lives here, beside its
//! own join key, and [`crate::land`] orchestrates.
//!
//! # The join key, which is the entire correctness argument
//!
//! An `issue_comment` workflow run attaches to the DEFAULT BRANCH's tip. Its
//! `head_branch` and `head_sha` both name trunk on every one of these runs, and
//! no other field records which pull request asked. So a lap that polled by
//! timestamp alone would read strangers' refusals as its own — measured on the
//! predecessor at ~400 runs in thirty minutes, 243 of them refusals, which is a
//! near-certainty of finding somebody else's within any lap's window. That is how
//! "the bot is silent or slow" was concluded while the bot was in fact answering
//! every attempt within 23 seconds.
//!
//! [`key`] is what closes it: the comment id comes back from the POST that
//! created it, the workflow mints the same string as its `run-name`, and
//! `display_title` carries it. One request, one answer.
//!
//! # Two fences, and the client-side one is the correctness half
//!
//! `created=>=<since>` bounds the page server-side, which is what makes paging
//! terminate over a finite window rather than over all history. But a query
//! parameter is an OPTIMISATION: mistype it, or meet an endpoint that ignores it,
//! and the fence vanishes with nothing failing. The `created_at >= since`
//! comparison here is what actually holds the line, and it is also what stops an
//! EARLIER LAP of this same pull request being re-read as this lap's verdict —
//! the livelock the stamp exists to prevent, and the reason the stamp is taken
//! before the comment is posted rather than after.
//!
//! # Pointer-only
//!
//! A refusal names the status, the endpoint's last segment, or a conclusion
//! token. Never a response body: a forge error can echo a header dump back, and a
//! token with it (non-negotiable rule 4, and `bot::forge`'s own posture).

use anyhow::Result;

use crate::error::UsageError;
use crate::forge::{Conclusion, RunState};

/// Runs per page when reading for the answer.
///
/// The maximum the endpoint offers, because the page size is not a fence — the
/// `created` window is — and a smaller page only costs more round trips inside
/// the same window.
const PER_PAGE: u32 = 100;

/// How many pages one read will walk before giving up.
///
/// A RUNAWAY BACKSTOP AND NOTHING ELSE. Paging stops when a page comes back
/// short, which terminates because `created>=since` bounds the set server-side.
/// Reaching this cap means that fence stopped being honoured, not that the window
/// is genuinely this deep: at the predecessor's measured 13 runs/minute, 2000
/// runs is ~2.5 hours, far outside any lap's stamp.
const MAX_PAGES: u32 = 20;

/// The open pull request for `branch`, where the forge names one.
///
/// HERE RATHER THAN IN THE LAP, for the reason [`crate::pr_watch::read`] states
/// about its own read: a lap that built the request itself would be a second
/// authority over the endpoint and the failure posture. `land` reaches this
/// module and no other, which is also what keeps `land -> bot` off the layering
/// table for one number.
///
/// **The `--jq` filter is gone with the spawn, and the guard it needed with it.**
/// The predecessor wrote `.[0].number // empty` because the client prints the
/// STRING `null` for a missing field — not empty, and it would sail past a
/// caller's guard as a pull request number. Reading the document here, an absent
/// entry is `None` by construction and there is no rendering to be fooled by.
/// # THE HEAD FILTER IS `owner:branch`, NEVER A BARE BRANCH
///
/// The forge documents this parameter as *"head user or head organization and
/// branch name in the format of `user:ref-name`"*. A bare ref is not that shape,
/// and an unmatched filter returns an empty array rather than an error — so the
/// failure is `None`, which reads exactly like *this branch has no open pull
/// request* and sends the lap down the has-nothing-to-land path.
///
/// The owner is taken from `repo` rather than from a second argument, which is
/// correct for a branch in the repository being landed and is the only case this
/// loop has: `land` drives THIS repository's own branches, trunk-based, and a
/// fork's head would carry the fork owner instead. Stated rather than left
/// implied — a consumer landing fork branches needs the head owner threaded
/// through, and this function would answer `None` for every one of them.
#[must_use]
pub fn open_pull_request(
    fixture: &crate::rest::RunForge,
    repo: &str,
    branch: &str,
) -> Option<String> {
    match look_up_pull_request(fixture, repo, branch) {
        Lookup::Found(number) => Some(number),
        Lookup::None | Lookup::Unreadable(_) => None,
    }
}

/// Whether the forge says this pull request actually MERGED.
///
/// **The workflow's conclusion is not this, and reading it as this deleted
/// branches** (review of #848). `Answer::Accepted` says the bot's run finished
/// without refusing; it does not say a merge happened, and `answer`'s own module
/// header says so — *"the merge shows up as the pull request's own terminal state
/// rather than here"*. Nothing read that state, so `Progress::Landed` retired the
/// branch on the bot's say-so: `refs/heads/<branch>` deleted on the remote, the
/// tracking ref gone, the receipts swept, under a pull request that could still
/// be open.
///
/// The predecessor asked exactly this question at exactly this point and died on
/// anything but a merge. This restores that gate.
///
/// Three-valued for [`Lookup`]'s reason: a forge that would not answer must not
/// read as *not merged*, because the caller's action on that is to keep lapping,
/// which is the safe direction — where reading it as merged deletes things.
#[must_use]
pub fn merged(fixture: &crate::rest::RunForge, repo: &str, pr: &str) -> Merged {
    merged_of(crate::rest::get(
        fixture,
        &format!("repos/{repo}/pulls/{pr}"),
        None,
    ))
}

/// [`merged`]'s reading of the forge's answer.
fn merged_of(answer: Option<crate::rest::Answer>) -> Merged {
    let Some(answer) = answer else {
        return Merged::Unreadable(0);
    };
    if !answer.is_reading() {
        return Merged::Unreadable(answer.status);
    }
    let Ok(document) = batten_facts::json::from_str::<batten_facts::json::Value>(&answer.body)
    else {
        return Merged::Unreadable(answer.status);
    };
    // `merged` is the forge's own boolean and is the only field that answers
    // this. `state == "closed"` does NOT: a pull request closed without merging
    // is closed, and treating that as landed is the predecessor's own `die`
    // case.
    match document
        .get("merged")
        .and_then(batten_facts::json::Value::as_bool)
    {
        Some(true) => Merged::Yes,
        Some(false) => Merged::No,
        None => Merged::Unreadable(answer.status),
    }
}

/// The forge's answer to "did this pull request merge".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Merged {
    /// It merged. The branch has done its job.
    Yes,
    /// The forge answered and it has not merged.
    No,
    /// The forge did not answer. **Never a fact about the pull request.**
    Unreadable(u16),
}

/// What a pull-request lookup actually found, with could-not-look kept apart.
///
/// **[`open_pull_request`]'s `None` COLLAPSED TWO ANSWERS and every caller
/// printed the wrong one** (review of #848). `rest::get` hands back an `Answer`
/// for a `404` as readily as for a `200` — the body is the error document — so an
/// unauthenticated read of a private repository parsed as *not an array* and came
/// back `None`, identical to a branch that genuinely has no pull request. The
/// callers then wrote *"no open pull request for `<branch>`"*, which states a fact
/// about the branch on evidence that says only that nobody looked.
///
/// The distinction is the whole type. A missing credential, a rate limit and a
/// repository slug that did not resolve are all [`Lookup::Unreadable`], carrying
/// the status so the operator is pointed at their environment rather than at
/// their branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup {
    /// The forge named an open pull request for this branch.
    Found(String),
    /// The forge answered, and there is none. A fact about the branch.
    None,
    /// The forge did not answer usefully, carrying the status it did answer.
    /// **Never a fact about the branch.**
    Unreadable(u16),
}

/// The pull request for `branch` WHATEVER its state.
///
/// **[`look_up_pull_request`] filters `state=open`, and a merged pull request is
/// CLOSED** — so asking it to confirm a merge asks a question whose `Yes` is
/// unreachable by construction. `landed_for_real` did exactly that: the
/// fast-forward succeeded, the lookup found nothing, the merge read as
/// could-not-look, and the lap went round until the budget was spent and exited
/// `3` without ever retiring the branch (review of #848). The gate against
/// deleting a branch on an unmerged pull request became a gate against ever
/// landing.
///
/// `state=all`, and it is a different question from the open-only one rather
/// than a widening of it: that lookup asks *is there work in flight for this
/// branch*, and this asks *what became of the work there was*.
#[must_use]
pub fn pull_request_in_any_state(
    fixture: &crate::rest::RunForge,
    repo: &str,
    branch: &str,
) -> Lookup {
    look_up(
        fixture,
        &format!(
            "repos/{repo}/pulls?head={}:{branch}&state=all&per_page=1",
            repo.split('/').next().unwrap_or(repo)
        ),
    )
}

/// The three-valued lookup [`open_pull_request`] flattens.
#[must_use]
pub fn look_up_pull_request(fixture: &crate::rest::RunForge, repo: &str, branch: &str) -> Lookup {
    let owner = repo.split('/').next().unwrap_or(repo);
    look_up(
        fixture,
        &format!("repos/{repo}/pulls?head={owner}:{branch}&state=open&per_page=1"),
    )
}

/// The reading both lookups share. One parser, two questions.
///
/// The path is the whole of the question: both callers bake the repository and
/// the branch into it, so carrying them again as arguments was two more ways for
/// a caller to name a different pull request than the one it asks for.
fn look_up(fixture: &crate::rest::RunForge, path: &str) -> Lookup {
    look_up_of(crate::rest::get(fixture, path, None))
}

/// [`look_up`]'s reading of the forge's answer.
fn look_up_of(answer: Option<crate::rest::Answer>) -> Lookup {
    let Some(answer) = answer else {
        // The request did not complete at all — no host, no route, no answer.
        // `0` rather than a status, because there was none to carry.
        return Lookup::Unreadable(0);
    };
    if !answer.is_reading() {
        return Lookup::Unreadable(answer.status);
    }
    // Past here the forge answered `200`, so an absent entry IS the answer: this
    // branch has no open pull request. A body that will not parse as the array
    // this endpoint documents is the forge disagreeing with itself, which is a
    // could-not-look rather than an empty result.
    let Ok(document) = batten_facts::json::from_str::<batten_facts::json::Value>(&answer.body)
    else {
        return Lookup::Unreadable(answer.status);
    };
    let Some(entries) = document.as_array() else {
        return Lookup::Unreadable(answer.status);
    };
    let Some(number) = entries.first().and_then(|entry| entry.get("number")) else {
        return Lookup::None;
    };
    // A NUMBER OR A STRING, for `comment_id`'s reason one function down: the
    // forge sends a number, and a string-only read would answer `None` over a
    // good response.
    number
        .as_u64()
        .map(|found| found.to_string())
        .or_else(|| number.as_str().map(str::to_owned))
        .map_or(Lookup::Unreadable(answer.status), Lookup::Found)
}

/// [`look_up_pull_request`] with the open pull request's body beside it.
///
/// One request, two readings (CLOUD-2697): the body names every row a bundle
/// closes before any commit does, so `claim check` can tell a row a sibling
/// session on this branch moved from a rival's. The body is `None` wherever
/// the number is not `Found`.
#[must_use]
pub fn look_up_pull_request_with_body(
    fixture: &crate::rest::RunForge,
    repo: &str,
    branch: &str,
) -> (Lookup, Option<String>) {
    let owner = repo.split('/').next().unwrap_or(repo);
    let answer = crate::rest::get(
        fixture,
        &format!("repos/{repo}/pulls?head={owner}:{branch}&state=open&per_page=1"),
        None,
    );
    let body = body_of(answer.as_ref());
    (look_up_of(answer), body)
}

/// The body of the open pull request a [`look_up_pull_request`] answer names:
/// `None` for no answer, a non-`200`, no entry, or a null body.
fn body_of(answer: Option<&crate::rest::Answer>) -> Option<String> {
    let answer = answer.filter(|answer| answer.is_reading())?;
    let document = batten_facts::json::from_str::<batten_facts::json::Value>(&answer.body).ok()?;
    document
        .as_array()?
        .first()?
        .get("body")?
        .as_str()
        .map(str::to_owned)
}

/// What the lap needs to ask, and to recognise the answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    /// The repository, in the forge's own `owner/name` spelling.
    pub repo: String,
    /// The pull request number, as written.
    pub pr: String,
    /// The workflow file whose runs carry the verdict.
    pub workflow: String,
    /// The commit CI graded: the only head the bot may push (CLOUD-2970 part 12).
    pub sha: String,
}

/// The sha a directive names: the token after `/fast-forward `, when it is a
/// full 40- or 64-hex object id. Anything else names none.
#[must_use]
pub fn named_sha(body: &str) -> Option<&str> {
    let mut words = body.split_whitespace();
    if words.next()? != "/fast-forward" {
        return None;
    }
    let sha = words.next()?;
    let hex = sha
        .bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    (words.next().is_none() && hex && matches!(sha.len(), 40 | 64)).then_some(sha)
}

/// The directive's body, naming the graded commit.
///
/// The workflow still reads the head itself and refuses unless it equals this
/// sha, so the named value only ever narrows what it will push.
#[must_use]
pub fn directive(sha: &str) -> String {
    format!("/fast-forward {sha}")
}

/// The join key the workflow mints as its `run-name`.
///
/// Built from the comment id the POST returned, so it cannot be guessed ahead of
/// the request and cannot collide with another lap's.
#[must_use]
pub fn key(pr: &str, comment: &str) -> String {
    format!("fast-forward #{pr} @{comment}")
}

/// What asking produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Asked {
    /// The comment exists, and this is the id the answer will be keyed to.
    Commented(String),
    /// The forge did not create it. Pointer-only: the status, never the body.
    ///
    /// **THE SUCCESS LINE IS A CONSEQUENCE OF THE COMMENT EXISTING**, not of
    /// control reaching the next statement. Measured on the predecessor at PR
    /// #330: the forge answered a secondary rate limit, the client exited
    /// non-zero, nobody read it, and the lap reported "commented /fast-forward …
    /// waiting for the merge" over a comment that was never created — then waited
    /// for a merge nothing had been asked to perform.
    Refused(u16),
}

/// Post the `/fast-forward` directive and read back the comment's own id.
///
/// # Errors
///
/// Only for an [`Ask`] naming no pull request. Every failure to REACH the forge
/// is an [`Asked::Refused`], because a lap must survive one.
pub fn ask(fixture: &crate::rest::RunForge, ask: &Ask) -> Result<Asked> {
    if ask.pr.is_empty() {
        return Err(UsageError::raise(String::from(
            "land: no pull request to ask for a fast-forward",
        )));
    }
    // `-i` so the RESPONSE HEADERS come back with the body: when this is refused,
    // the reason and the delay are stated there, and asking a second endpoint for
    // them would be one more request against the limit that just refused this one.
    //
    // The API rather than the client's own `pr comment` porcelain, and not for
    // style: this returns the created comment OBJECT, so `.id` — the key the read
    // below needs — comes back on stdout, and a non-2xx gives both a real
    // non-zero exit and a status worth naming.
    // THE API RATHER THAN THE CLIENT'S COMMENT PORCELAIN, and the predecessor's
    // reason survives the transport change: this returns the created comment
    // OBJECT, so `.id` — the key the read below needs — comes back in the body.
    //
    // The response headers used to need `-i` so a refusal's reason and delay
    // arrived with the body. They arrive typed now: `crate::rest::Answer`
    // carries the status the transport read, so there is no header block to
    // parse and no second request to ask for one.
    let endpoint = format!("repos/{}/issues/{}/comments", ask.repo, ask.pr);
    let body = batten_facts::json::json!({ "body": directive(&ask.sha) });
    let Some(answer) = crate::rest::post_json(fixture, &endpoint, &body) else {
        return Ok(Asked::Refused(0));
    };
    let Some(id) = comment_id(&answer.body) else {
        return Ok(Asked::Refused(answer.status));
    };
    Ok(Asked::Commented(id))
}

/// The `id` field of a created comment, as a string whatever its JSON type.
///
/// The forge sends a NUMBER here, so a string-only read answers `None` over a
/// perfectly good response and the lap reports a comment it did create as
/// refused — which is the false-negative direction, and the one that costs a lap.
fn comment_id(body: &str) -> Option<String> {
    let value: batten_facts::json::Value = batten_facts::json::from_str(body).ok()?;
    let id = value.get("id")?;
    if let Some(number) = id.as_u64() {
        return Some(number.to_string());
    }
    id.as_str().map(str::to_owned)
}

/// What the bot said about THIS request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// No keyed run yet. The ordinary state, and not a verdict.
    Pending,
    /// It ran and did not refuse. The merge shows up as the pull request's own
    /// terminal state rather than here.
    Accepted,
    /// It ran and refused: the branch is no longer a direct descendant.
    Refused,
    /// It ran and decided nothing, or the answer could not be read. Carries the
    /// conclusion token, which is a closed vocabulary and never prose.
    ///
    /// **NEVER "main moved"** — that is a fact about a ref, and only the
    /// staleness arm may assert it. Reading every non-success conclusion as
    /// staleness is what the predecessor did, and across 24 laps of one landing
    /// that diagnosis was wrong twice over: 7 of 8 laps in one run reached green
    /// CI, and several refusals were the rate limit rather than trunk moving. The
    /// loop's response to being rate-limited was to generate more of exactly the
    /// request that had been refused.
    Unknown(String),
}

/// The API-relative path one page of the answer read asks for.
///
/// Built rather than formatted at the call site so the window, the page size and
/// the event filter are one object a test can read.
///
/// **A PATH RATHER THAN AN ARGV**, which is the shape change the in-process
/// transport buys: there is no `api` subcommand word to prepend and no client to
/// resolve, so what a case reads here is the endpoint itself.
#[must_use]
pub fn answer_request(ask: &Ask, since: &str, page: u32) -> String {
    format!(
        "repos/{}/actions/workflows/{}/runs?event=issue_comment&per_page={PER_PAGE}&page={page}&created=%3E%3D{since}",
        ask.repo, ask.workflow
    )
}

/// Read whether the run keyed to `comment` has concluded.
///
/// Pages until a page comes back short, which is what makes the depth a property
/// of the WINDOW rather than of a page size. The two limits are independent: the
/// key says which run is this lap's, the depth says whether this lap's run is in
/// the page at all. A keyed filter over a window that has already rolled past the
/// run returns empty, which reads as [`Answer::Pending`] — byte-identical to a
/// silent bot, and the reading that cost the predecessor its diagnosis.
/// Seconds between two reads of the same lap's fast-forward answer.
///
/// The bot takes roughly twenty seconds to create its run at all, so the first
/// read of any lap is `Pending` by construction. Two seconds is short enough that
/// the answer is reported promptly once it exists and long enough that the wait
/// is a handful of requests rather than a spin — and this endpoint is not the
/// conditional one, so each ask is a real request against the rate limit.
///
/// **The loop is the caller's, never this module's**, for the reason
/// [`crate::main_watch`]'s header gives about its own: a module holding an
/// unbounded loop becomes a second authority over when to stop asking.
///
/// Spelled `f64` because the one sleep in this crate is
/// [`crate::pr_watch::pause_until`] and that is what it takes. A second timer
/// here would need a second `disallowed_methods` escape, which is the widening
/// `spawn-widening` refuses and which `land.rs`'s stale arm already declines for
/// the same reason.
pub const ANSWER_POLL_SECONDS: f64 = 2.0;

#[must_use]
pub fn answer(fixture: &crate::rest::RunForge, ask: &Ask, since: &str, comment: &str) -> Answer {
    answer_with(ask, since, comment, |path| run(fixture, path))
}

/// [`answer`] over `read`, which answers one API-relative path.
fn answer_with(
    ask: &Ask,
    since: &str,
    comment: &str,
    read: impl Fn(&str) -> Option<String>,
) -> Answer {
    let wanted = key(&ask.pr, comment);
    let mut page = 1;
    while page <= MAX_PAGES {
        let Some(raw) = read(&answer_request(ask, since, page)) else {
            return Answer::Unknown(String::from("unreadable"));
        };
        let Ok(value) = batten_facts::json::from_str::<batten_facts::json::Value>(&raw) else {
            return Answer::Unknown(String::from("unreadable"));
        };
        // A body that is not a runs list can never read as an answer. Absent and
        // present-but-wrong-shape are one reading here on purpose: both mean the
        // question was not answered, and neither is a verdict about the branch.
        let Some(runs) = value.get("workflow_runs").and_then(|r| r.as_array()) else {
            return Answer::Unknown(String::from("unreadable"));
        };
        let seen = runs.len();
        if let Some(conclusion) = concluded(runs, since, &wanted) {
            return grade(&conclusion);
        }
        if seen < PER_PAGE as usize {
            break;
        }
        page += 1;
    }
    Answer::Pending
}

/// The conclusion of the first completed run carrying `wanted`, inside the window.
fn concluded(runs: &[batten_facts::json::Value], since: &str, wanted: &str) -> Option<Conclusion> {
    runs.iter().find_map(|run| {
        let created = run
            .get("created_at")
            .and_then(batten_facts::json::Value::as_str)?;
        if created < since {
            return None;
        }
        let title = run
            .get("display_title")
            .and_then(batten_facts::json::Value::as_str)?;
        if title != wanted {
            return None;
        }
        RunState::of_row(run).conclusion().cloned()
    })
}

/// A conclusion token, as the lap's three-valued reading of it.
///
/// A CLOSED VOCABULARY, and `failure` is the only one that is a verdict about the
/// branch. Everything that is not `success` or `failure` — `cancelled`,
/// `timed_out`, `startup_failure`, `stale`, `action_required` — is the bot not
/// deciding, which is not the branch's fault and must not stop the landing.
///
/// **`skipped` USED TO JOIN `success` AND THAT WAS A BRANCH-DESTROYING READ**
/// (review of #848). The reasoning was *"the bot ran and did not refuse"*, which
/// is true and is not the question: a workflow skipped by a job-level `if:`, a
/// path filter or a concurrency rule NEVER MERGED ANYTHING. `Accepted` reaches
/// `Progress::Landed`, which retires the branch — deleting `refs/heads/<branch>`
/// on the remote, its tracking ref and its receipts — so a skip deleted the head
/// branch out from under a pull request that was still open.
///
/// It is `Unknown` now, which laps rather than lands. A caller that wants to know
/// whether the merge actually happened must read the pull request's own terminal
/// state, which is what the predecessor did and what this answer deliberately
/// does not claim to be.
fn grade(conclusion: &Conclusion) -> Answer {
    match conclusion {
        Conclusion::Success => Answer::Accepted,
        Conclusion::Failure => Answer::Refused,
        // A completed run with no conclusion keeps the placeholder it was
        // always reported under.
        other if other.as_str().is_empty() => Answer::Unknown(String::from("-")),
        other => Answer::Unknown(other.as_str().to_owned()),
    }
}

/// The bot's own refusal sentence, or `None` where there is none to read
/// (CLOUD-1617).
///
/// A `failure` conclusion says a run refused; it does not say on which ground,
/// and `fast-forward.yml` refuses on several. The predecessor asserted
/// non-descent from that bare token and was measured wrong: on PR #895 the
/// refusal was a draft head, `main` had not moved, the branch was a perfect
/// descendant — and the head was a draft because `land` itself re-drafts on a
/// failed lap. The loop created the refusing condition, reported it as an
/// external one, and lapped against something no rebase can change.
///
/// **THE BOT'S OWN WORDS, NOT A MAPPING** — [`crate::land::Admitted::Refused`]'s
/// rule at a second site: *the gate is the authority on its own remedy and a
/// summary here would be a second, staler copy of it*. An engine-side table from
/// refusal to remedy would also put one consumer's tracker keys in this crate as
/// matched DATA, which is the shape CLOUD-48 moved out of `hook.rs` and what
/// non-negotiable rule 1 refuses.
///
/// So this decides nothing about what the prose means (rule 3). It finds the
/// comment the bot posted and returns its first line.
///
/// **THE COMMENT RATHER THAN THE JOB LOG**, which is what makes this a read the
/// engine can already make: every refusing arm posts through
/// `repos/{repo}/issues/{pr}/comments`, the endpoint this module already POSTs
/// the directive to. The log would need the archive endpoint and a zip reader for
/// the same answer.
///
/// `None` covers an unreadable forge and a refusal that was never posted — which
/// is what a run that DIED before reaching its refusal logic looks like from
/// here. Both are could-not-look, and neither may become a claim about the
/// branch.
#[must_use]
pub fn refusal(fixture: &crate::rest::RunForge, ask: &Ask) -> Option<String> {
    let path = format!("repos/{}/issues/{}/comments?per_page=100", ask.repo, ask.pr);
    let raw = run(fixture, &path)?;
    let value = batten_facts::json::from_str::<batten_facts::json::Value>(&raw).ok()?;
    let comments = value.as_array()?;
    // THE LAST ONE, because a pull request that has lapped carries the refusals
    // of earlier laps too and the newest is this lap's. The endpoint returns
    // oldest first.
    comments
        .iter()
        .filter_map(|comment| {
            comment
                .get("body")
                .and_then(batten_facts::json::Value::as_str)
        })
        .filter_map(refusal_line)
        .next_back()
}

/// The first line of one comment body, if it is a refusal at all.
///
/// Anchored on the bot's own opening words, so a human quoting a refusal — or the
/// `/fast-forward` directive itself — is not read as one. The same
/// `startsWith`-not-`contains` discipline `fast-forward.yml` applies to its own
/// trigger, after a comment DISCUSSING the trigger fired it (PR #624).
///
/// **The opener is the one literal, and it is the bot's protocol rather than a
/// consumer's vocabulary**: any repository wiring a fast-forward bot to this
/// lander posts a refusal that begins this way, which is why it can live here
/// while the ROWS a particular bot cites cannot.
///
/// One line, never the body: a refusal comment carries a paragraph of remedy and
/// the pointer is its first sentence (rule 4).
fn refusal_line(body: &str) -> Option<String> {
    if !body.starts_with(REFUSAL_OPENER) {
        return None;
    }
    body.lines().next().map(str::trim).map(ToOwned::to_owned)
}

/// How every refusing arm of a fast-forward bot opens its comment.
const REFUSAL_OPENER: &str = "Refusing to fast-forward";

/// One REST call, or `None` where the forge could not be reached.
///
/// **IN PROCESS, over [`crate::rest`].** This was a `gh` spawn annotated
/// `#[expect(clippy::disallowed_types)]` on the claim that the crate carries no
/// HTTP client that resolves a forge credential. It does — `fetch.rs`, vendored
/// under CLOUD-745 — and `lease.rs` was already using it with a bearer header.
/// Every one of the four spawns CLOUD-1338 removed carried that same sentence.
///
/// `None` rather than an error, for [`crate::main_watch::read`]'s reason: every
/// failure to reach the forge is a could-not-look the caller's own loop must
/// survive.
fn run(fixture: &crate::rest::RunForge, path: &str) -> Option<String> {
    crate::rest::get(fixture, path, None).map(|answer| answer.body)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_ask_names_the_sha_ci_passed() {
        let sha = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(super::directive(sha), format!("/fast-forward {sha}"));
        assert_eq!(super::named_sha(&super::directive(sha)), Some(sha));
        assert_eq!(super::named_sha("/fast-forward"), None);
        assert_eq!(super::named_sha("/fast-forward abc123"), None);
        assert_eq!(super::named_sha(&format!("/fast-forward {sha} x")), None);
        assert_eq!(super::named_sha(&format!("/fast-forwardx {sha}")), None);
    }

    use super::*;

    #[test]
    fn the_key_names_the_comment_rather_than_the_pull_request_alone() {
        // Two laps of ONE pull request must not share a key, which is the whole
        // reason the comment id is in it.
        assert_ne!(key("42", "1001"), key("42", "1002"));
        assert_eq!(key("42", "1001"), "fast-forward #42 @1001");
    }

    #[test]
    fn a_numeric_comment_id_is_read_as_readily_as_a_string_one() {
        // The forge sends a number. A string-only read answers `None` over a good
        // response, and the lap then reports a comment it DID create as refused.
        assert_eq!(comment_id(r#"{"id": 1001}"#), Some(String::from("1001")));
        assert_eq!(comment_id(r#"{"id": "1001"}"#), Some(String::from("1001")));
        assert_eq!(comment_id(r#"{"nothing": true}"#), None);
    }

    /// The refusal `fast-forward.yml` actually posts for a draft head, quoted
    /// from the workflow rather than paraphrased: a fixture inventing the wording
    /// would pass over a bot whose wording moved.
    const DRAFT_REFUSAL: &str = "Refusing to fast-forward #895: it is a draft, so no required check has graded its head. `main` must not advance to a SHA CI never ran on (CLOUD-853). Mark it ready for review, let CI grade the head, then ask again.";

    #[test]
    fn the_refusal_is_reported_in_the_bot_s_own_words() {
        // THE MEASURED CASE, PR #895. A bare `failure` conclusion says a run
        // refused and nothing more; the bot's own comment says why. The engine
        // repeats that sentence and interprets none of it (rule 3).
        assert_eq!(
            refusal_line(DRAFT_REFUSAL).as_deref(),
            Some(DRAFT_REFUSAL),
            "the refusal fits one line, so that line is the whole of it"
        );
    }

    #[test]
    fn only_the_first_line_is_carried_however_long_the_remedy_is() {
        // POINTER, NEVER PAYLOAD (rule 4). A refusal comment carries a paragraph
        // of remedy under its opening sentence, and a reader that pasted the
        // whole body would be reprinting somebody else's document into a lap
        // log — the posture this module's header states about response bodies.
        let body = format!("{DRAFT_REFUSAL}\n\nA second paragraph of remedy.\nAnd a third.");
        assert_eq!(refusal_line(&body).as_deref(), Some(DRAFT_REFUSAL));
    }

    #[test]
    fn a_ground_this_build_has_never_seen_is_still_reported() {
        // THE WHOLE POINT OF NOT HAVING A TABLE. A fifth arm added to the
        // workflow needs no engine release to be narrated, and cannot be
        // misfiled into an existing bucket, because nothing here classifies.
        // A table would also have put one consumer's tracker keys in this crate
        // as matched DATA — non-negotiable rule 1, and the shape CLOUD-48 moved
        // out of `hook.rs`.
        let body = "Refusing to fast-forward #1: some ground invented after this build shipped.";
        assert_eq!(refusal_line(body).as_deref(), Some(body));
    }

    #[test]
    fn a_comment_that_is_not_a_refusal_is_not_read_as_one() {
        // The directive itself, and a human quoting a refusal, both live in the
        // same comment list. `starts_with`, never `contains` — the discipline
        // `fast-forward.yml` applies to its own trigger after a comment
        // DISCUSSING the trigger fired it (PR #624).
        assert_eq!(refusal_line("/fast-forward abc123"), None);
        assert_eq!(
            refusal_line(&format!("I think this is wrong: {DRAFT_REFUSAL}")),
            None
        );
    }

    #[test]
    fn the_window_is_enforced_client_side_and_not_only_by_the_query() {
        // The server-side `created` bound is an optimisation; this is the fence.
        // A run carrying the right key from BEFORE the stamp is an earlier lap of
        // this same pull request, and reading it is the livelock.
        let runs = vec![batten_facts::json::json!({
            "created_at": "2026-09-04T00:00:00Z",
            "display_title": "fast-forward #42 @1001",
            "status": "completed",
            "conclusion": "failure",
        })];
        assert_eq!(
            concluded(&runs, "2026-09-04T01:00:00Z", "fast-forward #42 @1001"),
            None,
            "a run predating the stamp is an earlier lap, never this one's verdict"
        );
        assert_eq!(
            concluded(&runs, "2026-09-03T23:00:00Z", "fast-forward #42 @1001"),
            Some(Conclusion::Failure),
            "the same run inside the window is this lap's answer"
        );
    }

    #[test]
    fn a_stranger_s_run_in_the_same_window_is_not_this_lap_s_answer() {
        // The measured failure: ~400 runs in thirty minutes, 243 refusals, all
        // attached to trunk's tip. Only the key tells them apart.
        let runs = vec![batten_facts::json::json!({
            "created_at": "2026-09-04T02:00:00Z",
            "display_title": "fast-forward #99 @2002",
            "status": "completed",
            "conclusion": "failure",
        })];
        assert_eq!(
            concluded(&runs, "2026-09-04T01:00:00Z", "fast-forward #42 @1001"),
            None
        );
    }

    #[test]
    fn an_incomplete_run_is_not_yet_an_answer() {
        let runs = vec![batten_facts::json::json!({
            "created_at": "2026-09-04T02:00:00Z",
            "display_title": "fast-forward #42 @1001",
            "status": "in_progress",
            "conclusion": batten_facts::json::Value::Null,
        })];
        assert_eq!(
            concluded(&runs, "2026-09-04T01:00:00Z", "fast-forward #42 @1001"),
            None
        );
    }

    /// The window is inclusive: a run created at the stamp itself is this lap's.
    #[test]
    fn a_run_created_at_the_stamp_is_inside_the_window() {
        let runs = vec![batten_facts::json::json!({
            "created_at": "2026-09-04T01:00:00Z",
            "display_title": "fast-forward #42 @1001",
            "status": "completed",
            "conclusion": "success",
        })];
        assert_eq!(
            concluded(&runs, "2026-09-04T01:00:00Z", "fast-forward #42 @1001"),
            Some(Conclusion::Success)
        );
    }

    /// A completed run with no conclusion keeps the `-` placeholder.
    #[test]
    fn a_completed_run_with_no_conclusion_is_the_placeholder() {
        assert_eq!(
            grade(&Conclusion::Unknown(String::new())),
            Answer::Unknown(String::from("-"))
        );
    }

    fn reading(status: u16, body: &str) -> crate::rest::Answer {
        crate::rest::Answer {
            status,
            etag: None,
            poll_floor: None,
            backoff: None,
            body: body.to_owned(),
            headers: std::collections::BTreeMap::new(),
        }
    }

    /// The wrappers over the forge, through the fixture seam (CLOUD-2509).
    #[test]
    fn the_open_pull_request_and_the_last_refusal_are_read_off_the_forge() {
        let dir = crate::rest::routed(
            "fast-forward-forge",
            &[
                ("head=o:b&state=open", 200, r#"[{"number": 12}]"#),
                ("head=o:none&state=open", 200, "[]"),
                (
                    "issues/12/comments",
                    200,
                    r#"[{"body":"Refusing to fast-forward #12: first."},
                        {"body":"Refusing to fast-forward #12: second.\nremedy"},
                        {"body":"/fast-forward abc123"}]"#,
                ),
                (
                    "issues/13/comments",
                    200,
                    r#"[{"body":"/fast-forward abc123"}]"#,
                ),
            ],
        );
        {
            let fixture = crate::rest::RunForge::at(&dir);
            assert_eq!(
                open_pull_request(&fixture, "o/r", "b").as_deref(),
                Some("12")
            );
            assert_eq!(open_pull_request(&fixture, "o/r", "none"), None);
            let ask = |pr: &str| Ask {
                repo: String::from("o/r"),
                pr: pr.to_owned(),
                workflow: String::from("ff.yml"),
                sha: String::from("0123456789abcdef0123456789abcdef01234567"),
            };
            assert_eq!(
                refusal(&fixture, &ask("12")).as_deref(),
                Some("Refusing to fast-forward #12: second.")
            );
            assert_eq!(refusal(&fixture, &ask("13")), None);
            assert_eq!(refusal(&fixture, &ask("14")), None);
        };
    }

    /// CLOUD-2697: the open PR's body names every row the branch closes before
    /// any commit does. Fails by: the body dropped, or an unreadable answer or
    /// a null body read as text.
    #[test]
    fn the_open_pull_requests_body_is_read_with_its_number() {
        assert_eq!(body_of(None), None);
        assert_eq!(body_of(Some(&reading(404, "[]"))), None);
        assert_eq!(
            body_of(Some(&reading(200, r#"[{"number": 7, "body": null}]"#))),
            None
        );
        assert_eq!(
            body_of(Some(&reading(
                200,
                r#"[{"number": 7, "body": "Closes CLOUD-1"}]"#
            ))),
            Some(String::from("Closes CLOUD-1"))
        );
    }

    #[test]
    fn a_lookup_is_found_none_or_could_not_look() {
        assert_eq!(look_up_of(None), Lookup::Unreadable(0));
        assert_eq!(
            look_up_of(Some(reading(404, "[]"))),
            Lookup::Unreadable(404)
        );
        assert_eq!(
            look_up_of(Some(reading(200, "not json"))),
            Lookup::Unreadable(200)
        );
        assert_eq!(
            look_up_of(Some(reading(200, "{}"))),
            Lookup::Unreadable(200)
        );
        assert_eq!(look_up_of(Some(reading(200, "[]"))), Lookup::None);
        assert_eq!(
            look_up_of(Some(reading(200, r#"[{"number": 7}]"#))),
            Lookup::Found(String::from("7"))
        );
        assert_eq!(
            look_up_of(Some(reading(200, r#"[{"number": "8"}]"#))),
            Lookup::Found(String::from("8"))
        );
        assert_eq!(
            look_up_of(Some(reading(200, r#"[{"number": null}]"#))),
            Lookup::Unreadable(200)
        );
    }

    #[test]
    fn only_the_forge_s_own_boolean_says_merged() {
        assert_eq!(merged_of(None), Merged::Unreadable(0));
        assert_eq!(merged_of(Some(reading(403, "{}"))), Merged::Unreadable(403));
        assert_eq!(
            merged_of(Some(reading(200, "not json"))),
            Merged::Unreadable(200)
        );
        assert_eq!(
            merged_of(Some(reading(200, r#"{"merged": true}"#))),
            Merged::Yes
        );
        assert_eq!(
            merged_of(Some(reading(200, r#"{"merged": false}"#))),
            Merged::No
        );
        assert_eq!(
            merged_of(Some(reading(200, r#"{"state": "closed"}"#))),
            Merged::Unreadable(200)
        );
    }

    fn ask() -> Ask {
        Ask {
            repo: String::from("o/r"),
            pr: String::from("42"),
            workflow: String::from("land.yml"),
            sha: String::from("0123456789abcdef0123456789abcdef01234567"),
        }
    }

    /// One page of `count` stranger runs, plus this lap's run when `mine` names
    /// its conclusion.
    fn page(count: usize, mine: Option<&str>) -> String {
        let mut runs: Vec<batten_facts::json::Value> = (0..count)
            .map(|at| {
                batten_facts::json::json!({
                    "created_at": "2026-09-04T02:00:00Z",
                    "display_title": format!("fast-forward #9 @{at}"),
                    "status": "completed",
                    "conclusion": "failure",
                })
            })
            .collect();
        if let Some(conclusion) = mine {
            runs.push(batten_facts::json::json!({
                "created_at": "2026-09-04T02:00:00Z",
                "display_title": "fast-forward #42 @1001",
                "status": "completed",
                "conclusion": conclusion,
            }));
        }
        batten_facts::json::json!({ "workflow_runs": runs }).to_string()
    }

    const SINCE: &str = "2026-09-04T01:00:00Z";

    /// The answer is paged until a page comes back short, and only then pending.
    #[test]
    fn the_answer_is_read_across_full_pages_and_stops_at_a_short_one() {
        let full = PER_PAGE as usize;
        let asked = std::cell::RefCell::new(Vec::new());
        let read = |path: &str| {
            asked.borrow_mut().push(path.to_owned());
            let at = asked.borrow().len();
            Some(match at {
                1 => page(full, None),
                2 => page(full - 1, Some("success")),
                _ => page(0, None),
            })
        };
        assert_eq!(answer_with(&ask(), SINCE, "1001", read), Answer::Accepted);
        assert_eq!(asked.borrow().len(), 2);
        assert!(
            asked.borrow()[1].contains("&page=2&"),
            "{:?}",
            asked.borrow()
        );

        let asked = std::cell::Cell::new(0);
        let short = |_: &str| {
            asked.set(asked.get() + 1);
            Some(page(full - 1, None))
        };
        assert_eq!(answer_with(&ask(), SINCE, "1001", short), Answer::Pending);
        assert_eq!(asked.get(), 1, "a short page is the end of the window");
    }

    /// A window of full pages is read to its page budget and no further. The
    /// reader stops answering one page past the budget, so a walk whose page
    /// never advances ends unreadable rather than spinning (CLOUD-2789).
    #[test]
    fn the_answer_reads_at_most_the_page_budget() {
        let asked = std::cell::Cell::new(0u32);
        let full = |_: &str| {
            asked.set(asked.get() + 1);
            (asked.get() <= MAX_PAGES).then(|| page(PER_PAGE as usize, None))
        };
        assert_eq!(answer_with(&ask(), SINCE, "1001", full), Answer::Pending);
        assert_eq!(asked.get(), MAX_PAGES);
    }

    #[test]
    fn an_unreadable_answer_page_is_never_a_verdict() {
        let unknown = Answer::Unknown(String::from("unreadable"));
        assert_eq!(answer_with(&ask(), SINCE, "1001", |_| None), unknown);
        assert_eq!(
            answer_with(&ask(), SINCE, "1001", |_| Some(String::from("x"))),
            unknown
        );
        assert_eq!(
            answer_with(&ask(), SINCE, "1001", |_| Some(String::from("{}"))),
            unknown
        );
    }

    #[test]
    fn only_failure_is_a_verdict_about_the_branch() {
        assert_eq!(grade(&Conclusion::Success), Answer::Accepted);
        assert_eq!(grade(&Conclusion::Failure), Answer::Refused);
        // **`skipped` IS NOT AN ACCEPTANCE, and this case asserted that it was**
        // for as long as `grade` said so. A skip merges nothing, and `Accepted`
        // reaches `Progress::Landed`, which retires the branch — so the pair
        // agreed with each other about a reading that deleted branches. Listed
        // with the other not-a-verdict tokens now, where it belongs.
        for token in [
            "cancelled",
            "timed_out",
            "startup_failure",
            "stale",
            "skipped",
        ] {
            assert_eq!(
                grade(&Conclusion::of(token)),
                Answer::Unknown(token.to_owned()),
                "{token} is the bot not deciding, which is not the branch's fault"
            );
        }
    }

    #[test]
    fn the_answer_request_carries_both_the_window_and_the_event_filter() {
        let ask = Ask {
            repo: String::from("o/r"),
            pr: String::from("42"),
            workflow: String::from("land.yml"),
            sha: String::from("0123456789abcdef0123456789abcdef01234567"),
        };
        let url = answer_request(&ask, "2026-09-04T01:00:00Z", 3);
        assert!(
            !url.starts_with('/'),
            "API-relative, never rooted — a leading slash is a 404 that reads as \
             could-not-look: {url}"
        );
        assert!(url.contains("event=issue_comment"), "got {url}");
        assert!(url.contains("page=3"), "got {url}");
        assert!(url.contains("created=%3E%3D2026-09-04T01"), "got {url}");
    }
}
