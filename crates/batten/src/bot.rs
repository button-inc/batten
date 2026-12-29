//! Turn a bot's pull request into a refined tracker row (CLOUD-1295).
//!
//! `mise-tasks/bot-issue.sh`, ported. Two halves, kept apart inside one module
//! for CLOUD-346's reason: the PREDICATES below decide — is this PR one of the
//! lane's, which manifests it touched, what Conventional type its subject
//! declares, whether a body still closes a key — and every one of them is a pure
//! function testable with no network at all. The [`forge`] half underneath is the
//! only thing that talks to anybody, through the same client [`crate::pr_watch`]
//! reads check runs with.
//!
//! # Why the forge's own client rather than this crate's HTTP transport
//!
//! [`crate::fetch`] could send these requests, and sending them would put
//! credential resolution into `crates/batten` — where no config row declares a
//! forge credential and where the token would then have to be read from an
//! environment this crate does not otherwise consult. `gh` resolves it outside,
//! which is the standing CLOUD-1143 already gave the check-run read, and it is
//! also byte-for-byte the call the retired program made.
//!
//! # Why a bot row can be mechanical, which is the honest part
//!
//! A bump has no design question to refine: the source of truth is the manifest,
//! the predicate is "CI green on the bump", the effect is none, and the type
//! follows the one the bot's own config already decided. That is exactly why this
//! must NOT reuse the agent refinement path, where a human judgement is the thing
//! being attested — the two attest different things, and CLOUD-431 exists to keep
//! them apart.
//!
//! # Every consumer fact is config, and that is non-negotiable rule 1
//!
//! Which repository, which bot logins, which manifests a lane owns, which markers
//! tie a row to its PR — all of it is the consumer's, and none of it is spelled
//! here. `[bot_lane]` in `batten.toml` carries the answers; this module carries
//! the matcher. A grep of `crates/batten` for a bot's name or a manifest path
//! returns nothing, which is the same standing `[attribution]` has.
//!
//! verified-by: batten-check — the rule-1 `forbid` rows over `crates/**` in this repository's own `batten.toml`, which run on every gate invocation.
//!
//! # Pointer-only per non-negotiable rule 4
//!
//! Every refusal names a PR number, an issue key, a login or a path. Never a diff
//! body, never a version, never the PR body — a bot PR carries a release-notes
//! dump, and echoing it would put that in the log of every landing.

use anyhow::Result;

use crate::error::UsageError;

// The section's declaration lives with the model (CLOUD-2789).

/// The placeholders [`BotLane::body_template`] may carry.
///
/// A closed set, checked at substitution: a template naming one this engine does
/// not fill would render the literal `{{...}}` into a tracker row, and a row
/// carrying a template artifact reads as a lane that half-ran.
pub const PLACEHOLDERS: &[&str] = &["pr", "branch", "login", "manifests", "type"];

/// Whether `login` is one of the lane's bots.
///
/// Exact, case-sensitively: a forge login is a literal, and `renovate` is not
/// `Renovate` to the API that assigned it.
#[must_use]
pub fn is_lane_bot(login: &str, bots: &[String]) -> bool {
    bots.iter().any(|bot| bot == login)
}

/// The subset of `files` this lane owns, in the order given.
///
/// The glob is the same matcher every other path row in this engine is decided
/// by, so a lane cannot grow a second opinion about what a recursive pattern
/// means. Which globs a lane declares is the consumer's, in `[bot_lane]`, and
/// non-negotiable rule 1 is why not one of them is named here — not even as an
/// example, which is what `document_facts` caught in the first draft of this
/// comment.
///
/// # Errors
///
/// [`UsageError`] when a declared glob will not compile — a lane whose pattern
/// cannot be read must refuse rather than silently own nothing.
pub fn owned<'a>(files: &'a [String], globs: &[String]) -> Result<Vec<&'a String>> {
    let mut builder = globset::GlobSetBuilder::new();
    for glob in globs {
        builder.add(globset::Glob::new(glob).map_err(|err| {
            UsageError::raise(format!(
                "bot lane: owned_manifests glob {glob} will not compile: {err}"
            ))
        })?);
    }
    let set = builder
        .build()
        .map_err(|err| UsageError::raise(format!("bot lane: owned_manifests: {err}")))?;
    Ok(files.iter().filter(|path| set.is_match(path)).collect())
}

/// The Conventional type a subject declares, or `None` where it declares none.
///
/// READ rather than chosen: the bot's own config already decided it, and
/// re-deciding here would be a second authority for one fact. A subject with no
/// prefix is a lane defect, not something to paper over — the commit gate would
/// refuse it anyway, so the caller says so instead of inventing a type.
#[must_use]
pub fn conventional_type(subject: &str) -> Option<&str> {
    let head = subject.split(':').next()?;
    if head == subject {
        // No colon at all, so nothing was split and there is no prefix.
        return None;
    }
    let word = head
        .split_once('(')
        .map_or_else(|| head.trim_end_matches('!'), |(before, _)| before);
    let word = word.trim_end_matches('!');
    (!word.is_empty() && word.chars().all(|ch| ch.is_ascii_lowercase())).then_some(word)
}

/// The closing verbs a body may use to move a row, as the board reads them.
const CLOSING_VERBS: &[&str] = &[
    "close", "closes", "closed", "fix", "fixes", "fixed", "resolve", "resolves", "resolved",
];

/// The first tracker key `body` **closes**, or `None`.
///
/// The predicate is the board gate's, verbatim, and deliberately not a narrower
/// one matching only what this lane writes: a body a human edited to say
/// "Fixes CLOUD-767" closes the row just as well, and a gate that refused it
/// would be wrong about the one thing it exists to decide.
///
/// A key merely NAMED does not count, which is the whole failure being caught: a
/// bot regenerates its body on every rebase and the closing line goes with it,
/// leaving a body that still mentions the key and moves nothing.
#[must_use]
pub fn closing_key(body: &str, prefix: &str) -> Option<String> {
    let lowered = body.to_lowercase();
    let mut best: Option<(usize, String)> = None;
    for (at, _) in lowered.match_indices(&prefix.to_lowercase()) {
        let Some(key) = key_at(body, at, prefix) else {
            continue;
        };
        // The word before the key, skipping the separators a body may put between
        // them: whitespace, a colon, and the `#` some forges want.
        let before = lowered[..at].trim_end_matches(['#', ':', ' ', '\t', '\n', '\r']);
        let verb = before
            .rsplit(|ch: char| !(ch.is_ascii_alphabetic()))
            .next()
            .unwrap_or_default();
        // `DO-NOT-CLOSE CLOUD-388` ends in a closing verb and is the one marker
        // that must not read as a close, so the character before the verb decides:
        // a hyphen means the verb is part of a longer token.
        let joined = before
            .strip_suffix(verb)
            .is_some_and(|rest| rest.ends_with('-'));
        if !joined && CLOSING_VERBS.contains(&verb) && best.is_none() {
            best = Some((at, key));
        }
    }
    best.map(|(_, key)| key)
}

/// The first tracker key `body` NAMES, closing or not.
///
/// What idempotence keys on: a body already carrying any key has had its row
/// filed, and filing a second one is the failure a per-tick call must not have.
#[must_use]
pub fn named_key(body: &str, prefix: &str) -> Option<String> {
    body.match_indices(prefix)
        .find_map(|(at, _)| key_at(body, at, prefix))
}

/// The whole `<prefix><digits>` token starting at `at`, or `None` where the
/// prefix is not followed by at least one digit.
fn key_at(body: &str, at: usize, prefix: &str) -> Option<String> {
    let rest = body.get(at + prefix.len()..)?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    (!digits.is_empty()).then(|| format!("{}{digits}", &body[at..at + prefix.len()]))
}

/// The derived row's body: the template with every placeholder substituted.
///
/// # Errors
///
/// [`UsageError`] when the template names a placeholder this engine does not
/// fill. Refusing is the safe direction — the alternative is a tracker row
/// carrying a literal `{{...}}`, which reads as a lane that half-ran and which
/// nobody would notice until a human opened the row.
pub fn render(template: &str, values: &[(&str, String)]) -> Result<String> {
    let mut body = template.to_owned();
    for (name, value) in values {
        body = body.replace(&format!("{{{{{name}}}}}"), value);
    }
    if let Some(at) = body.find("{{") {
        let rest = &body[at..];
        let name: String = rest
            .trim_start_matches('{')
            .chars()
            .take_while(|ch| *ch != '}')
            .collect();
        return Err(UsageError::raise(format!(
            "bot lane: the body template names placeholder {{{{{name}}}}}, which nothing fills — \
             the declared set is {}",
            PLACEHOLDERS.join(", ")
        )));
    }
    Ok(body)
}

/// The file name the bot receipt is keyed to.
///
/// Keyed by BRANCH, like the agent claim and for the same reason: it attests a
/// decision about the pull request that every commit on the branch continues to
/// serve, where a SHA-keyed one would demand a re-claim per commit. A slash is
/// the one character a file name cannot carry, so it is spelled out.
#[must_use]
pub fn receipt_name(branch: &str) -> String {
    format!("bot.{}", branch.replace('/', "-"))
}

/// Write the bot receipt.
///
/// **Pointer-only**: the key, the login, the pull request number, a timestamp and
/// the base commit. Never the body, never a version.
///
/// The `base` line gives this receipt CLOUD-516's staleness rule: a branch
/// restarted out from under its receipt is void rather than silently trusted.
///
/// # Errors
///
/// [`UsageError`] when the receipt cannot be written.
pub fn mint(
    files: &dyn crate::fsio::files::Files,
    receipts: &std::path::Path,
    branch: &str,
    attested: &Attested,
    base: Option<&str>,
    at: &str,
) -> Result<std::path::PathBuf> {
    use std::fmt::Write as _;

    let mut body = String::new();
    writeln!(body, "{}", attested.key)?;
    writeln!(body, "bot {}", attested.login)?;
    writeln!(body, "pr {}", attested.pr)?;
    writeln!(body, "derived-at {at}")?;
    writeln!(body, "base {}", base.unwrap_or("-"))?;

    files.create_dir_all(receipts).map_err(|err| {
        UsageError::raise(format!(
            "claim bot: cannot create {}: {err}",
            receipts.display()
        ))
    })?;
    let path = receipts.join(receipt_name(branch));
    files.replace(&path, body.as_bytes()).map_err(|err| {
        UsageError::raise(format!("claim bot: cannot write {}: {err}", path.display()))
    })?;
    Ok(path)
}

/// The facts a bot receipt records, once every one of them holds.
///
/// A struct rather than three loose arguments so a caller cannot mint one with a
/// key it never checked: the only way to build it is to have read all three.
#[derive(Debug, Clone)]
pub struct Attested {
    /// The tracker key the pull request's body names.
    pub key: String,
    /// The login that opened it.
    pub login: String,
    /// The pull request number.
    pub pr: String,
}

/// What a pull request is, as far as this lane is concerned.
///
/// The fields the predicates above read and nothing else. Notably NOT the body's
/// prose: a bot PR carries a release-notes dump, and a struct with a place to put
/// it is a struct a report can leak it from.
#[derive(Debug, Clone)]
pub struct Pull {
    /// The number, as given.
    pub number: String,
    /// The subject, which is also the derived row's title.
    pub title: String,
    /// The body, read for the keys it names and never emitted.
    pub body: String,
    /// The login that opened it.
    pub login: String,
    /// The head branch.
    pub head: String,
}

/// The forge half: every call this lane makes, and nothing that decides anything.
pub mod forge {
    use anyhow::Result;

    use super::Pull;
    use crate::error::UsageError;

    /// One GET against the forge's REST tier, parsed as JSON (CLOUD-1924).
    ///
    /// IN-PROCESS through [`crate::rest`], which resolves the credential itself
    /// ([`crate::rest::credential`]). This lane used to spawn `gh api … --jq`,
    /// on the reasoning that the forge's own client resolved the credential
    /// outside this crate; `rest` made that untrue, and the spawn was the last
    /// one standing on it.
    ///
    /// Pointer-only on the failure path: the endpoint and the status, never the
    /// response body — a forge error can echo a header dump back, and a token
    /// with it.
    ///
    /// # Errors
    ///
    /// Anything but a readable answer is an internal error (→ exit `3`): a lane
    /// that cannot read the pull request must not report that it filed nothing.
    fn get(fixture: &crate::rest::RunForge, endpoint: &str) -> Result<batten_facts::json::Value> {
        read(endpoint, crate::rest::get(fixture, endpoint, None))
    }

    /// A read's answer as JSON, refused unless the forge answered it.
    fn read(
        endpoint: &str,
        answer: Option<crate::rest::Answer>,
    ) -> Result<batten_facts::json::Value> {
        let answer = answer.ok_or_else(|| {
            anyhow::anyhow!("bot lane: cannot reach the forge for {endpoint} — nothing is written")
        })?;
        if !answer.is_reading() {
            return Err(anyhow::anyhow!(
                "bot lane: the forge refused {endpoint} ({}) — cannot read the pull request, so \
                 nothing is written",
                answer.status
            ));
        }
        batten_facts::json::from_str(&answer.body).map_err(|_| {
            anyhow::anyhow!("bot lane: {endpoint} answered with no JSON — nothing is written")
        })
    }

    /// A write's answer, refused unless the forge accepted it.
    fn written(
        endpoint: &str,
        answer: Option<crate::rest::Answer>,
    ) -> Result<batten_facts::json::Value> {
        let answer = answer.ok_or_else(|| {
            anyhow::anyhow!("bot lane: cannot reach the forge for {endpoint} — nothing is written")
        })?;
        if !(200..300).contains(&answer.status) {
            return Err(anyhow::anyhow!(
                "bot lane: the forge refused {endpoint} ({}) — nothing is written",
                answer.status
            ));
        }
        Ok(batten_facts::json::from_str(&answer.body).unwrap_or(batten_facts::json::Value::Null))
    }

    /// A JSON value as the text `--jq` printed for it: a string raw, a number
    /// in decimal, anything absent or null as empty.
    fn text(value: &batten_facts::json::Value) -> String {
        match value {
            batten_facts::json::Value::String(text) => text.clone(),
            batten_facts::json::Value::Null => String::new(),
            other => other.to_string(),
        }
    }

    /// The elements of a listing, or none where the answer was not one.
    fn items(listing: &batten_facts::json::Value) -> &[batten_facts::json::Value] {
        listing.as_array().map_or(&[], Vec::as_slice)
    }

    /// The pull request, as [`Pull`].
    ///
    /// # Errors
    ///
    /// As [`get`], plus a [`UsageError`] where the answer carries no title: the
    /// derived row's title IS the PR's, so there is nothing to file.
    pub fn pull(fixture: &crate::rest::RunForge, repo: &str, number: &str) -> Result<Pull> {
        pull_of(
            number,
            &get(fixture, &format!("repos/{repo}/pulls/{number}"))?,
        )
    }

    /// [`pull`]'s reading of the forge's answer.
    fn pull_of(number: &str, pull: &batten_facts::json::Value) -> Result<Pull> {
        let title = text(&pull["title"]);
        if title.is_empty() {
            return Err(UsageError::raise(format!(
                "bot lane: #{number} has no title, and the row's title is the pull request's — so \
                 there is nothing to file"
            )));
        }
        Ok(Pull {
            number: number.to_owned(),
            title,
            body: text(&pull["body"]),
            login: text(&pull["user"]["login"]),
            head: text(&pull["head"]["ref"]),
        })
    }

    /// The paths the pull request changed, capped at one page.
    ///
    /// A bump touches two files; a PR touching more than a page is not a bump,
    /// and the cap refusing it is the safe direction rather than a truncation
    /// nobody sees.
    ///
    /// # Errors
    ///
    /// As [`get`].
    pub fn files(fixture: &crate::rest::RunForge, repo: &str, number: &str) -> Result<Vec<String>> {
        let listing = get(
            fixture,
            &format!("repos/{repo}/pulls/{number}/files?per_page=100"),
        )?;
        Ok(items(&listing)
            .iter()
            .map(|file| text(&file["filename"]))
            .filter(|name| !name.is_empty())
            .collect())
    }

    /// The mirror issue this pull request already has, if any.
    ///
    /// LISTED rather than searched: the search API's indexing lag is measured in
    /// tens of seconds, and a tick running inside that window would file a second
    /// row for the same pull request.
    ///
    /// # Errors
    ///
    /// As [`get`].
    pub fn mirror(
        fixture: &crate::rest::RunForge,
        repo: &str,
        number: &str,
        marker_prefix: &str,
    ) -> Result<Option<String>> {
        let marker = format!("{marker_prefix}{number} -->");
        let listing = get(
            fixture,
            &format!("repos/{repo}/issues?state=all&per_page=100"),
        )?;
        Ok(items(&listing)
            .iter()
            .find(|issue| issue["pull_request"].is_null() && text(&issue["body"]).contains(&marker))
            .map(|issue| text(&issue["number"]))
            .filter(|found| !found.is_empty()))
    }

    /// The tracker's linkback comment on `issue`, or empty while the sync has not
    /// run yet.
    ///
    /// Read from the comment alone: the issue BODY is this lane's own text, so a
    /// key named there would be one we wrote rather than one the tracker
    /// assigned.
    ///
    /// # Errors
    ///
    /// As [`get`].
    pub fn linkback(
        fixture: &crate::rest::RunForge,
        repo: &str,
        issue: &str,
        marker: &str,
    ) -> Result<String> {
        let listing = get(
            fixture,
            &format!("repos/{repo}/issues/{issue}/comments?per_page=100"),
        )?;
        Ok(items(&listing)
            .iter()
            .map(|comment| text(&comment["body"]))
            .find(|body| body.contains(marker))
            .unwrap_or_default())
    }

    /// Open the mirror issue and answer with its number.
    ///
    /// The body travels on STDIN rather than on the command line: it is a page of
    /// markdown carrying newlines and backticks, and an argument of that shape is
    /// a quoting bug waiting for the first template edit.
    ///
    /// # Errors
    ///
    /// As [`get`], plus an internal error where the forge accepted the issue and
    /// named no number — no row exists then, and none is invented.
    pub fn open_issue(
        fixture: &crate::rest::RunForge,
        repo: &str,
        title: &str,
        body: &str,
    ) -> Result<String> {
        let endpoint = format!("repos/{repo}/issues");
        let created = text(
            &written(
                &endpoint,
                crate::rest::post_json(
                    fixture,
                    &endpoint,
                    &batten_facts::json::json!({ "title": title, "body": body }),
                ),
            )?["number"],
        );
        if created.is_empty() {
            return Err(anyhow::anyhow!(
                "bot lane: the mirror issue was accepted and named no number, so no row exists \
                 and none is invented"
            ));
        }
        Ok(created)
    }

    /// Replace the pull request's body.
    ///
    /// # Errors
    ///
    /// As [`get`]: a body that could not be written means the row exists and the
    /// merge would not move it, which is a failure rather than a quiet skip.
    pub fn set_body(
        fixture: &crate::rest::RunForge,
        repo: &str,
        number: &str,
        body: &str,
    ) -> Result<()> {
        let endpoint = format!("repos/{repo}/pulls/{number}");
        written(
            &endpoint,
            crate::rest::patch_json(
                fixture,
                &endpoint,
                &batten_facts::json::json!({ "body": body }),
            ),
        )
        .map(|_| ())
    }

    /// The number of the open pull request whose head is `branch`, if any.
    ///
    /// # Errors
    ///
    /// As [`get`].
    pub fn open_for(
        fixture: &crate::rest::RunForge,
        repo: &str,
        branch: &str,
    ) -> Result<Option<String>> {
        let listing = get(
            fixture,
            &format!("repos/{repo}/pulls?state=open&per_page=100"),
        )?;
        Ok(items(&listing)
            .iter()
            .find(|pull| text(&pull["head"]["ref"]) == branch)
            .map(|pull| text(&pull["number"]))
            .filter(|found| !found.is_empty()))
    }

    /// Every open pull request, as the fields a claim is derived from.
    ///
    /// **`head.sha` is why this exists beside [`open_for`] rather than reusing
    /// it** (CLOUD-1422). That function answers "which pull request has THIS
    /// branch as its head", which is unanswerable from a detached checkout —
    /// the question the retired `claim-race-check.sh` asked and could not get an
    /// answer to. This returns the whole listing with each head's commit, so the
    /// caller identifies itself by SHA and needs no branch name at all.
    ///
    /// ONE PAGE, and the cap is deliberate rather than an oversight: a
    /// repository with more than a hundred open pull requests would have the
    /// surplus fall outside this listing, and an unseen competitor reads as no
    /// competitor — a false green in the one direction the gate exists to
    /// prevent. [`open_pulls_are_complete`] is what turns that into a refusal;
    /// this function reports the truncation rather than deciding on it.
    ///
    /// # Errors
    ///
    /// As [`get`].
    pub fn open_pulls(
        fixture: &crate::rest::RunForge,
        repo: &str,
    ) -> Result<Vec<crate::race::Pull>> {
        let listing = get(
            fixture,
            &format!("repos/{repo}/pulls?state=open&per_page=100"),
        )?;
        Ok(items(&listing)
            .iter()
            .map(|pull| crate::race::Pull {
                number: text(&pull["number"]),
                head_ref: text(&pull["head"]["ref"]),
                head_sha: text(&pull["head"]["sha"]),
                base_ref: text(&pull["base"]["ref"]),
                title: text(&pull["title"]),
                body: text(&pull["body"]).replace(['\t', '\n'], " "),
                commits: Vec::new(),
            })
            .collect())
    }

    /// Whether the listing [`open_pulls`] returned is the whole of it.
    ///
    /// One page holds a hundred, so a listing OF a hundred may be truncated and
    /// anything shorter cannot be. Read conservatively: at the cap the caller
    /// must refuse rather than report a clean verdict it could not have reached.
    #[must_use]
    pub fn open_pulls_are_complete(pulls: &[crate::race::Pull]) -> bool {
        pulls.len() < PAGE
    }

    /// The forge's page size for a listing, which bounds what one read can see.
    const PAGE: usize = 100;

    /// One pull request's commit messages, joined — sources 1 and 3.
    ///
    /// # Errors
    ///
    /// As [`get`].
    pub fn commit_messages(
        fixture: &crate::rest::RunForge,
        repo: &str,
        number: &str,
    ) -> Result<String> {
        Ok(commits(fixture, repo, number)?
            .into_iter()
            .map(|(_, message)| message)
            .collect::<Vec<_>>()
            .join("\n"))
    }

    /// Each commit of pull request `number` as `(sha, message)`, so a caller
    /// can subtract the commits it shares with another branch by identity
    /// rather than by matching prose: a stacked pull request carries the
    /// identical commits of the one it is built on.
    ///
    /// # Errors
    ///
    /// When the listing cannot be read.
    pub fn commits(
        fixture: &crate::rest::RunForge,
        repo: &str,
        number: &str,
    ) -> Result<Vec<(String, String)>> {
        let listing = get(
            fixture,
            &format!("repos/{repo}/pulls/{number}/commits?per_page=100"),
        )?;
        Ok(commits_of(&listing))
    }

    /// [`commits`] for every pull of `numbers` at once, each read on its own,
    /// in order: one runtime's requests, never a thread per pull (CLOUD-2692).
    #[must_use]
    pub fn commits_many(
        fixture: &crate::rest::RunForge,
        repo: &str,
        numbers: &[&str],
    ) -> Vec<Result<Vec<(String, String)>>> {
        let endpoints: Vec<String> = numbers
            .iter()
            .map(|number| format!("repos/{repo}/pulls/{number}/commits?per_page=100"))
            .collect();
        crate::rest::get_many(fixture, &endpoints)
            .into_iter()
            .zip(&endpoints)
            .map(|(answer, endpoint)| read(endpoint, answer).map(|listing| commits_of(&listing)))
            .collect()
    }

    /// Each commit of a pull's listing: its SHA and message.
    fn commits_of(listing: &batten_facts::json::Value) -> Vec<(String, String)> {
        items(listing)
            .iter()
            .map(|commit| (text(&commit["sha"]), text(&commit["commit"]["message"])))
            .collect()
    }

    #[cfg(test)]
    // Panicking on a refusal the case does not expect is the idiomatic way for a
    // test to fail loudly.
    #[allow(clippy::unwrap_used, clippy::expect_used)]
    mod tests {
        use super::*;
        #[cfg(test)]
        fn answer(status: u16, body: &str) -> crate::rest::Answer {
            crate::rest::Answer {
                status,
                etag: None,
                poll_floor: None,
                backoff: None,
                body: body.to_owned(),
                headers: std::collections::BTreeMap::new(),
            }
        }

        fn pulls(n: usize) -> Vec<crate::race::Pull> {
            (0..n)
                .map(|at| crate::race::Pull {
                    number: at.to_string(),
                    head_ref: String::new(),
                    head_sha: String::new(),
                    base_ref: String::new(),
                    title: String::new(),
                    body: String::new(),
                    commits: Vec::new(),
                })
                .collect()
        }

        #[test]
        fn text_is_what_the_jq_filter_printed() {
            let value = batten_facts::json::json!({ "s": "raw", "n": 41, "z": null });
            assert_eq!(text(&value["s"]), "raw");
            assert_eq!(text(&value["n"]), "41");
            assert_eq!(text(&value["z"]), "");
            assert_eq!(text(&value["absent"]), "");
        }

        #[test]
        fn items_are_a_listing_s_elements_and_nothing_else() {
            let listing = batten_facts::json::json!([{ "a": 1 }, { "a": 2 }]);
            assert_eq!(items(&listing).len(), 2);
            assert_eq!(items(&listing)[1]["a"], 2);
            assert!(items(&batten_facts::json::json!({ "a": 1 })).is_empty());
        }

        #[test]
        fn a_write_is_refused_unless_the_forge_accepted_it() {
            assert!(written("e", None).is_err());
            assert!(written("e", Some(answer(422, "{}"))).is_err());
            assert!(written("e", Some(answer(300, "{}"))).is_err());
            assert!(written("e", Some(answer(199, "{}"))).is_err());
            let created = written("e", Some(answer(201, r#"{"number":41}"#))).unwrap();
            assert_eq!(created["number"], 41);
            // An accepted write with no JSON is accepted, and reads as nothing.
            assert!(written("e", Some(answer(204, ""))).unwrap().is_null());
        }

        #[test]
        fn a_pull_is_read_from_its_fields_and_one_with_no_title_is_refused() {
            let answer = batten_facts::json::json!({
                "title": "build(deps): x",
                "body": "b",
                "user": { "login": "renovate[bot]" },
                "head": { "ref": "renovate/x" },
            });
            let pull = pull_of("7", &answer).unwrap();
            assert_eq!(
                (
                    pull.number.as_str(),
                    pull.title.as_str(),
                    pull.body.as_str(),
                    pull.login.as_str(),
                    pull.head.as_str()
                ),
                ("7", "build(deps): x", "b", "renovate[bot]", "renovate/x")
            );
            assert!(pull_of("7", &batten_facts::json::json!({ "body": "b" })).is_err());
        }

        #[test]
        fn a_listing_at_the_page_cap_may_be_truncated_and_one_below_cannot() {
            assert!(open_pulls_are_complete(&pulls(0)));
            assert!(open_pulls_are_complete(&pulls(PAGE - 1)));
            assert!(!open_pulls_are_complete(&pulls(PAGE)));
            assert!(!open_pulls_are_complete(&pulls(PAGE + 1)));
        }

        /// Each forge read over the fixture seam (CLOUD-2509): the wrapper's
        /// own reading, not only the pure half beneath it.
        #[test]
        fn a_read_is_refused_unless_the_forge_answered_json() {
            let dir = crate::rest::routed(
                "bot-forge-get",
                &[
                    ("pulls/1", 200, r#"{"title":"t"}"#),
                    ("pulls/2", 404, r#"{"message":"Not Found"}"#),
                    ("pulls/3", 200, "not json"),
                ],
            );
            {
                let fixture = crate::rest::RunForge::at(&dir);
                assert_eq!(pull(&fixture, "o/r", "1").unwrap().title, "t");
                assert!(pull(&fixture, "o/r", "2").is_err());
                assert!(pull(&fixture, "o/r", "3").is_err());
                assert!(pull(&fixture, "o/r", "4").is_err());
            };
        }

        #[test]
        fn the_listings_are_read_field_by_field() {
            let dir = crate::rest::routed(
                "bot-forge-listings",
                &[
                    (
                        "pulls/7/files",
                        200,
                        r#"[{"filename":"a"},{"filename":""},{"sha":"1"}]"#,
                    ),
                    (
                        "pulls/7/commits",
                        200,
                        r#"[{"commit":{"message":"m1"}},{"commit":{"message":"m2"}}]"#,
                    ),
                    (
                        "issues/9/comments",
                        200,
                        r#"[{"body":"x"},{"body":"synced CLOUD-1 here"}]"#,
                    ),
                    ("issues/8/comments", 200, r#"[{"body":"x"}]"#),
                    (
                        "issues?state=all",
                        200,
                        r#"[{"body":"none","number":1},
                            {"pull_request":{},"body":"<!-- m7 -->","number":2},
                            {"body":"<!-- m7 -->","number":3},
                            {"body":"<!-- m6 -->"}]"#,
                    ),
                    (
                        "pulls?state=open",
                        200,
                        r#"[{"number":4,"head":{"ref":"other","sha":"s4"},"title":"t4","body":"a"},
                            {"number":5,"head":{"ref":"b","sha":"s5"},"title":"t5","body":"x\ty\nz"},
                            {"head":{"ref":"nameless"}}]"#,
                    ),
                ],
            );
            {
                let fixture = crate::rest::RunForge::at(&dir);
                assert_eq!(
                    files(&fixture, "o/r", "7").unwrap(),
                    vec![String::from("a")]
                );
                assert_eq!(commit_messages(&fixture, "o/r", "7").unwrap(), "m1\nm2");
                assert_eq!(
                    linkback(&fixture, "o/r", "9", "CLOUD-").unwrap(),
                    "synced CLOUD-1 here"
                );
                assert_eq!(linkback(&fixture, "o/r", "8", "CLOUD-").unwrap(), "");
                assert_eq!(
                    mirror(&fixture, "o/r", "7", "<!-- m").unwrap().as_deref(),
                    Some("3")
                );
                assert_eq!(mirror(&fixture, "o/r", "6", "<!-- m").unwrap(), None);
                assert_eq!(mirror(&fixture, "o/r", "5", "<!-- m").unwrap(), None);
                assert_eq!(
                    open_for(&fixture, "o/r", "b").unwrap().as_deref(),
                    Some("5")
                );
                assert_eq!(open_for(&fixture, "o/r", "nameless").unwrap(), None);
                assert_eq!(open_for(&fixture, "o/r", "absent").unwrap(), None);
                let open = open_pulls(&fixture, "o/r").unwrap();
                assert_eq!(open.len(), 3);
                assert_eq!(
                    (
                        open[1].number.as_str(),
                        open[1].head_ref.as_str(),
                        open[1].head_sha.as_str(),
                        open[1].title.as_str(),
                        open[1].body.as_str()
                    ),
                    ("5", "b", "s5", "t5", "x y z")
                );
            };
        }

        #[test]
        fn a_write_answers_what_the_forge_accepted() {
            let dir = crate::rest::routed(
                "bot-forge-writes",
                &[
                    (
                        "POST https://api.github.com/repos/o/r/issues",
                        201,
                        r#"{"number":42}"#,
                    ),
                    (
                        "POST https://api.github.com/repos/o/blank/issues",
                        201,
                        "{}",
                    ),
                    (
                        "POST https://api.github.com/repos/o/refused/issues",
                        500,
                        r#"{"message":"Server Error"}"#,
                    ),
                    ("PATCH https://api.github.com/repos/o/r/pulls/7", 200, "{}"),
                    (
                        "PATCH https://api.github.com/repos/o/refused/pulls/7",
                        422,
                        "{}",
                    ),
                ],
            );
            {
                let fixture = crate::rest::RunForge::at(&dir);
                assert_eq!(open_issue(&fixture, "o/r", "t", "b").unwrap(), "42");
                assert!(open_issue(&fixture, "o/blank", "t", "b").is_err());
                assert!(open_issue(&fixture, "o/refused", "t", "b").is_err());
                set_body(&fixture, "o/r", "7", "b").unwrap();
                assert!(set_body(&fixture, "o/refused", "7", "b").is_err());
            };
            assert!(
                crate::rest::asked(&dir).contains("PATCH https://api.github.com/repos/o/r/pulls/7")
            );
        }
    }
}

#[cfg(test)]
// Panicking on a refusal the case does not expect is the idiomatic way for a
// test to fail loudly.
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    /// The key prefix the cases below use. A literal here rather than the
    /// consumer's, because these are assertions about the MATCHER.
    const KEY: &str = "CLOUD-";

    #[test]
    fn a_listed_login_is_the_lane_and_a_neighbour_is_not() {
        let bots = vec!["renovate[bot]".to_owned()];
        assert!(is_lane_bot("renovate[bot]", &bots));
        // The retired sibling: a row filed for a bot that cannot open a PR would
        // be a claim about a lane this repository does not have.
        assert!(!is_lane_bot("dependabot[bot]", &bots));
        // Case is the forge's, not ours to normalise.
        assert!(!is_lane_bot("Renovate[bot]", &bots));
    }

    #[test]
    fn only_the_declared_manifests_are_owned() {
        // Neutral names for rule 1's reason: a consumer's artifact path may not
        // reach `crates/batten`, and a unit test is still `crates/batten`.
        let files = vec![
            "manifest.toml".to_owned(),
            "src/main.rs".to_owned(),
            "lane/nested/one.yml".to_owned(),
        ];
        let globs = vec!["manifest.toml".to_owned(), "lane/**".to_owned()];
        let owned = owned(&files, &globs).unwrap();
        assert_eq!(owned.len(), 2);
        assert!(owned.iter().all(|path| *path != "src/main.rs"));
    }

    #[test]
    fn a_glob_that_will_not_compile_refuses_rather_than_owning_nothing() {
        let files = vec!["manifest.toml".to_owned()];
        assert!(owned(&files, &["[".to_owned()]).is_err());
    }

    #[test]
    fn the_type_is_read_from_the_subject_and_a_bare_one_has_none() {
        assert_eq!(
            conventional_type("build(deps): update cargo"),
            Some("build")
        );
        assert_eq!(conventional_type("ci: bump the action"), Some("ci"));
        assert_eq!(conventional_type("feat!: a breaking change"), Some("feat"));
        assert_eq!(conventional_type("update cargo"), None);
        // Not a Conventional prefix: a capitalised word is not a type word, and
        // reading it as one would let a subject the commit gate refuses through.
        assert_eq!(conventional_type("Update: cargo"), None);
    }

    #[test]
    fn a_closing_verb_closes_and_a_bare_key_does_not() {
        assert_eq!(
            closing_key("Closes CLOUD-700", KEY).as_deref(),
            Some("CLOUD-700")
        );
        assert_eq!(
            closing_key("Fixes #CLOUD-701", KEY).as_deref(),
            Some("CLOUD-701")
        );
        assert_eq!(
            closing_key("resolved: CLOUD-702", KEY).as_deref(),
            Some("CLOUD-702")
        );
        // THE WHOLE FAILURE BEING CAUGHT: a rebase leaves the key named and the
        // closing line gone, and a merge on that body moves nothing.
        assert_eq!(closing_key("See CLOUD-703 for context", KEY), None);
        assert_eq!(closing_key("nothing here", KEY), None);
    }

    #[test]
    fn the_do_not_close_marker_does_not_read_as_a_close() {
        // It ends in a closing verb, which is exactly why the character before
        // the verb has to decide rather than the verb alone.
        assert_eq!(closing_key("DO-NOT-CLOSE CLOUD-388", KEY), None);
    }

    #[test]
    fn a_named_key_is_found_whether_or_not_it_closes() {
        assert_eq!(
            named_key("See CLOUD-703 for context", KEY).as_deref(),
            Some("CLOUD-703")
        );
        // A prefix with no digits is not a key, so a body discussing "CLOUD-"
        // as a string does not read as one already filed.
        assert_eq!(named_key("the CLOUD- prefix", KEY), None);
    }

    #[test]
    fn a_template_naming_an_unfilled_placeholder_refuses() {
        let filled = render("pr {{pr}}", &[("pr", "7".to_owned())]).unwrap();
        assert_eq!(filled, "pr 7");
        let refused = render("pr {{pr}} by {{whoever}}", &[("pr", "7".to_owned())]);
        let message = refused
            .expect_err("an unfilled placeholder must refuse")
            .to_string();
        // The refusal names the placeholder alone, cut at its closing brace.
        assert!(message.contains("placeholder {{whoever}},"), "{message}");
    }

    #[test]
    fn the_receipt_is_named_for_the_branch_with_its_slashes_spelled_out() {
        assert_eq!(receipt_name("renovate/cargo-1.x"), "bot.renovate-cargo-1.x");
    }

    #[test]
    fn a_minted_receipt_is_the_pointer_lines_at_the_branch_s_name() {
        use crate::fsio::files::Files as _;
        let files = crate::fsio::memory::Memory::new();
        let receipts = std::path::Path::new("/git/batten-receipts");
        let attested = Attested {
            key: "CLOUD-700".to_owned(),
            login: "renovate[bot]".to_owned(),
            pr: "7".to_owned(),
        };
        let path = mint(
            &files,
            receipts,
            "renovate/x",
            &attested,
            None,
            "2026-01-01T00:00:00Z",
        )
        .unwrap();
        assert_eq!(path, receipts.join("bot.renovate-x"));
        assert_eq!(
            files.source_text(&path).unwrap(),
            "CLOUD-700\nbot renovate[bot]\npr 7\nderived-at 2026-01-01T00:00:00Z\nbase -\n"
        );
    }
}
