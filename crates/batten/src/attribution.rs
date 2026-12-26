//! Commit-metadata attribution policy (CLOUD-274), the mechanism for the
//! agent-neutral attribution decision record (CLOUD-268).
//!
//! The record separates three surfaces. Two of them reach public history and are
//! this module's subject:
//!
//! - **Authorship** — `author`/`committer` identity, `Co-authored-by`,
//!   `Signed-off-by` — asserts *accountability*. Accountability attaches to the
//!   human or service identity that directs, reviews and adopts a change, never
//!   to a model identity. Origin certification is a human act.
//! - **Disclosure** — one trailer in tool-identity form — asserts *what tooling
//!   assisted*. Consumer communities diverge from disclosure-required to
//!   AI-forbidden, so the posture is data in `[attribution]`, never a constant
//!   here.
//!
//! The third surface, provenance records, is deliberately out of scope: it is
//! Batten's own observability rather than git (CLOUD-275).
//!
//! # Why this is a gate over the artifact and not a setting
//!
//! Measured 2026-08-09 on this repository: 39 of the first 50 commits on `main`
//! were authored by an environment-injected vendor identity, 18 carried a
//! model-versioned co-authorship trailer, 20 a session URL. The injection is
//! environment-level — container git config plus harness prompt — and the host's
//! own suppression setting demonstrably does not govern every path: one trailer
//! is added by a path that ignores the off-switch. So the invariant is only ever
//! checkable on the produced commit. Trusting configuration here would be
//! trusting the thing that already lied.
//!
//! # Deny is the default; the allow-set is the carve-out
//!
//! One pair of lists expresses every posture. A trailer matching `trailer_deny`
//! is refused *unless* it matches `trailer_allow`. Listing the disclosure form in
//! both is how a repository opts in: silent leaves `trailer_allow` empty, so
//! every disclosure trailer is refused; disclosing sets it to the well-formed
//! shape, so a well-formed trailer passes and a malformed one is still refused.
//!
//! **An empty `trailer_allow` exempts nothing.** It cannot be implemented as an
//! empty pattern: an empty regex matches every input, which would exempt
//! everything and silently invert the gate. The emptiness is a branch, not a
//! pattern, and it has its own test.
//!
//! # Not a classifier
//!
//! This never decides whether a phrase *means* marketing or whether a name *is* a
//! model (non-negotiable rule 3). It asks whether a configured pattern matches a
//! named field, which is a computable predicate over text. Every pattern is
//! consumer data in `batten.toml`; this module carries none, and neither does the
//! rest of the crate.
//!
//! # Pointer, never payload
//!
//! A finding names its declared class, the commit and the **field** —
//! `commit carry refused a1b2c3d4 trailer:Co-Authored-By` — never the matched text (non-negotiable rule 4, house style §6). Everything
//! this gate reads is by definition content someone wanted suppressed, so echoing
//! it back would make the gate republish exactly what it exists to catch.

use crate::hook::HarnessExt as _;
use std::fmt::Write as _;
use std::path::Path;

use anyhow::Result;
use regex::Regex;
use serde::Serialize;

use crate::config_model::Harness;
use crate::config_model::{Attribution, Identity};
use crate::decision::{Caller, Provenance};
use crate::error::Native;
use crate::error::UsageError;
use crate::git;
use crate::hook::Capability;
use crate::verdict::Subject as Pointer;

/// The compiled form of one pattern list.
struct Matchers(Vec<Regex>);

impl Matchers {
    fn compile(key: &str, patterns: &[String]) -> Result<Self> {
        let mut compiled = Vec::with_capacity(patterns.len());
        for pattern in patterns {
            let regex = Regex::new(pattern).map_err(|error| {
                // The pattern is the consumer's own config, not commit content,
                // so naming it here is a pointer to the line they must fix.
                UsageError::raise(format!(
                    "attribution.{key}: `{pattern}` is not a valid regular expression: {error}"
                ))
            })?;
            compiled.push(regex);
        }
        Ok(Self(compiled))
    }

    /// Whether any pattern matches. An empty list matches nothing, so as an
    /// allow list it is **no exemption**, never "exempt everything".
    fn matches(&self, text: &str) -> bool {
        self.0.iter().any(|regex| regex.is_match(text))
    }
}

/// One commit's judgeable metadata, however it was obtained.
///
/// `label` is what a finding points at: a short SHA for a commit that exists, the
/// word `pending` for a message that does not yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitMeta {
    /// The finding's pointer prefix.
    pub label: String,
    /// `Name <email>` as git renders the author.
    pub author: String,
    /// `Name <email>` as git renders the committer.
    pub committer: String,
    /// Trailer lines, each a whole `Key: value`.
    pub trailers: Vec<String>,
    /// The full commit message.
    pub body: String,
}

/// A refusal, as a pointer.
///
/// Both fields are safe to print: `label` is a SHA or the literal `pending`, and
/// `field` is a field name or a trailer **key**. The matched text is never
/// carried, so there is no payload to leak downstream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    /// The commit the refusal is about.
    pub label: String,
    /// Which surface carried it: `author`, `committer`, `body`, or
    /// `trailer:<Key>`.
    pub field: String,
    /// The declared class the refusal leads with (CLOUD-1960), serialized as its
    /// token so `-J` gains one trailing key.
    #[serde(serialize_with = "crate::commit::serialize_verdict")]
    pub verdict: Native,
}

impl Finding {
    /// The refusal line, house style §6: `<class> <label> <field>`, through the
    /// same projection every declared refusal renders with.
    #[must_use]
    pub fn line(&self) -> String {
        let token = self.verdict.id();
        let subjects = [
            Pointer::Artifact {
                artifact: self.label.clone(),
            },
            Pointer::Artifact {
                artifact: self.field.clone(),
            },
        ];
        crate::verdict::render_line(&[], token, &subjects)
    }
}

/// Whether a rendered tagger identity is the one this repository is
/// accountable to.
///
/// AN ALLOW-FORM, AND THAT IS THE POINT. A deny list would catch only the
/// identity somebody thought to name; this refuses every identity that is not
/// the declared one, so a release cut by an unexpected credential is refused
/// whether or not anyone predicted that credential. It is also why no vendor
/// literal appears in this crate for the tag surface at all — non-negotiable
/// rule 1 is satisfied by not needing the name rather than by relocating it.
///
/// `identity_deny` is still consulted, so an identity that is both permitted
/// and denied is refused. Config that contradicts itself is a finding, not a
/// pass, and the deny list is the half that wins.
///
/// A FREE FUNCTION, deliberately: the two lists are passed in already
/// compiled, so this is a pure predicate over them, and the policy they came
/// from is not a second input it could disagree with. It was an associated
/// function only by placement, and on the `pub` extension trait it would have
/// exposed the private `Matchers` (CLOUD-2793).
fn tagger_is_accountable(rendered: &str, permitted: &Matchers, denied: &Matchers) -> bool {
    permitted.matches(rendered) && !denied.matches(rendered)
}

/// `Attribution` behaviour that belongs to this module's layer, not the type's (CLOUD-2793).
pub trait AttributionExt: Sized {
    /// Validate the table at load.
    ///
    /// # Errors
    ///
    /// Returns a [`UsageError`] (→ exit `1`) when a deny list is empty or any
    /// pattern fails to compile. An empty deny list is refused because a table
    /// declaring no patterns is the half-change rule 2 exists to catch: it reads
    /// as though a policy is recorded when nothing is. `trailer_allow` may be
    /// empty — there, emptiness is a meaningful posture.
    fn validate(&self) -> Result<()>;

    /// Judge one commit's metadata, returning every refusal as a pointer.
    ///
    /// # Errors
    ///
    /// Returns a [`UsageError`] (→ exit `1`) if a configured pattern does not
    /// compile. Validated at load too, so this is the belt to that suspenders and
    /// keeps the function total.
    fn judge(&self, commit: &CommitMeta) -> Result<Vec<Finding>>;

    /// Judge who cut a tag, returning every refusal as a pointer.
    ///
    /// `label` is the tag name, which is safe to print. The tagger identity never
    /// reaches a finding — the same rule-4 discipline [`Attribution::judge`] keeps
    /// over commit metadata.
    ///
    /// # Errors
    ///
    /// Returns a [`UsageError`] (→ exit `1`) if `tag_identity_allow` is empty, or
    /// if it or `identity_deny` does not compile.
    fn judge_tagger(&self, label: &str, tagger: &git::Tagger) -> Result<Vec<Finding>>;
}

impl AttributionExt for Attribution {
    fn validate(&self) -> Result<()> {
        for (key, patterns) in [
            ("identity_deny", &self.identity_deny),
            ("trailer_deny", &self.trailer_deny),
            ("body_deny", &self.body_deny),
            // `tag_identity_allow` IS DELIBERATELY NOT IN THIS LOOP, and that is
            // the one row worth the sentence (CLOUD-1789). Every key above is
            // mandatory because `[attribution]` exists to govern COMMITS and a
            // table that declares no patterns for them is the half-change rule 2
            // catches. Tag identity is a different question, asked only by a
            // consumer that cuts release tags, and requiring it here would refuse
            // every `[attribution]` table written before the key existed.
            //
            // The "empty is not a policy" half is not lost, only moved to where it
            // can be answered honestly: `judge_tagger` refuses to DECIDE over an
            // empty list rather than passing every tag, so absence is
            // could-not-look at the point of use instead of a parse error for
            // consumers who never ask the question.
        ] {
            if patterns.is_empty() {
                return Err(UsageError::raise(format!(
                    "attribution.{key}: declares no patterns; a deny list matching nothing is not \
                     a policy"
                )));
            }
            Matchers::compile(key, patterns)?;
        }
        Matchers::compile("trailer_allow", &self.trailer_allow)?;
        if let Some(identity) = &self.identity {
            let blank = identity.name.is_empty() || identity.email.is_empty();
            if blank {
                return Err(UsageError::raise(
                    "attribution.identity: name and email are both required; an accountable \
                     identity with a blank half is not one"
                        .to_owned(),
                ));
            }
        }
        Ok(())
    }

    fn judge(&self, commit: &CommitMeta) -> Result<Vec<Finding>> {
        let identity = Matchers::compile("identity_deny", &self.identity_deny)?;
        let trailer = Matchers::compile("trailer_deny", &self.trailer_deny)?;
        let body = Matchers::compile("body_deny", &self.body_deny)?;
        let allow = Matchers::compile("trailer_allow", &self.trailer_allow)?;

        let mut findings = Vec::new();
        let point = |field: &str, verdict: Native| Finding {
            label: commit.label.clone(),
            field: field.to_owned(),
            verdict,
        };

        if identity.matches(&commit.author) {
            findings.push(point("author", Native::IdentityDenied));
        }
        if identity.matches(&commit.committer) {
            findings.push(point("committer", Native::IdentityDenied));
        }
        for line in &commit.trailers {
            if !trailer.matches(line) {
                continue;
            }
            // The carve-out. An empty list matches nothing, so emptiness means
            // *no exemption* rather than a pattern that matches everything —
            // `an_empty_allow_set_exempts_nothing` holds it.
            if allow.matches(line) {
                continue;
            }
            // The key alone. The value is the payload.
            let key = line.split_once(':').map_or(line.as_str(), |(key, _)| key);
            findings.push(point(&format!("trailer:{key}"), Native::TrailerDenied));
        }
        if body.matches(&commit.body) {
            findings.push(point("body", Native::BodyDenied));
        }
        Ok(findings)
    }

    fn judge_tagger(&self, label: &str, tagger: &git::Tagger) -> Result<Vec<Finding>> {
        // COULD NOT LOOK, NEVER CLEAN, and this is where `validate`'s "an empty
        // allow list is not a policy" lives now that the key is optional
        // (CLOUD-1789). An empty list permits nothing, so deciding over it would
        // refuse every tag — a gate that fires on correct behaviour, which gets
        // switched off and then protects nothing. Passing every tag instead is the
        // opposite and worse failure: the exact silent green that let three broken
        // releases ship. So the verb declines to answer, loudly, at exit `1`.
        if self.tag_identity_allow.is_empty() {
            return Err(UsageError::raise(
                "attribution.tag_identity_allow: declares no patterns, so who may cut a tag is \
                 undeclared and nothing can be decided. Name the identity the release credential \
                 renders as — never the bot identity being refused, which does not have to appear \
                 anywhere",
            ));
        }
        let permitted = Matchers::compile("tag_identity_allow", &self.tag_identity_allow)?;
        let denied = Matchers::compile("identity_deny", &self.identity_deny)?;
        let point = |field: &str, verdict: Native| Finding {
            label: label.to_owned(),
            field: field.to_owned(),
            verdict,
        };
        // The two no-identity arms are JOINED, and the `#[allow(match_same_arms)]`
        // that once kept them apart is gone. It was an added clippy escape, which
        // `spawn add other` refuses with no override route — correctly, since that
        // rule counts any escape outside the three test-module lints.
        //
        // Neither thing the separate arms were said to buy survives inspection.
        // Exhaustiveness is unaffected: `A | B` introduces no wildcard, so a fourth
        // variant still fails to compile. Independent mutatability was the real
        // reason — a `|` inside a mutated expression is split as a field separator
        // by `mutate`'s own row parser — but it was speculative: this module's one
        // `#MUTANT` row, `attribution-refusal-unexplained`, is over `Finding::line`,
        // and none is declared over these arms. An author who later declares one
        // over them can split them again and will own the escape that costs.
        Ok(match tagger {
            git::Tagger::Signed(rendered) => {
                if tagger_is_accountable(rendered, &permitted, &denied) {
                    Vec::new()
                } else {
                    vec![point("tagger", Native::TaggerUnaccountable)]
                }
            }
            git::Tagger::Unsigned | git::Tagger::Lightweight => {
                vec![point("tagger:unannotated", Native::TaggerUnannotated)]
            }
        })
    }
}

/// Read every non-merge commit in `base..head`.
///
/// The enumeration and the per-commit read are both named questions in
/// `git.rs` now (CLOUD-742): the four-field record arrives as a
/// [`git::CommitRecord`], so this module no longer holds half of a format
/// string and the split that reverses it.
///
/// # Errors
///
/// Returns an error when the range does not resolve or git cannot be run. That is
/// exit `1` — "could not look" — never a clean pass over commits nobody read.
/// A commit whose record does not carry all four fields is refused there, where
/// it used to answer with empty strings here.
pub fn read_range(
    dir: &Path,
    base: &str,
    head: &str,
    passed: &std::collections::BTreeSet<String>,
) -> Result<Vec<CommitMeta>> {
    let mut commits = Vec::new();
    for sha in git::commits_in_range(
        &batten_ambient::host::current().unwrap_or_default(),
        dir,
        base,
        head,
    )? {
        // A commit holding a passing receipt is not read (CLOUD-2962).
        if passed.contains(&sha) {
            continue;
        }
        let record = git::commit_record(
            &batten_ambient::host::current().unwrap_or_default(),
            dir,
            &sha,
        )?;
        commits.push(CommitMeta {
            label: short(&sha),
            author: record.author,
            committer: record.committer,
            trailers: record.trailers,
            body: record.body,
        });
    }
    Ok(commits)
}

/// Read the pending commit message plus the identity git is about to stamp.
///
/// This is the earliest computable moment: the message is on disk and `git var`
/// already resolves what the commit will carry, so a refusal here means the bad
/// commit is never created rather than created and found later in a range.
///
/// # Errors
///
/// Returns an error when the message file cannot be read or git cannot resolve an
/// identity — exit `1`, not a pass.
pub fn read_message(
    env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    dir: &Path,
    message: &Path,
) -> Result<CommitMeta> {
    let body = files.source_text(message).map_err(|error| {
        UsageError::raise(format!(
            "attribution: cannot read the commit message file `{}`: {error}",
            message.display()
        ))
    })?;
    Ok(CommitMeta {
        label: "pending".to_owned(),
        author: git::stamped_identity(env, dir, "GIT_AUTHOR_IDENT")?,
        committer: git::stamped_identity(env, dir, "GIT_COMMITTER_IDENT")?,
        trailers: git::message_trailers(dir, message)?,
        body,
    })
}

/// Set the repo-local identity when it is unset or denied; report what happened.
///
/// **Resolved at run time, never read from the committed table** (CLOUD-2659).
/// Candidates, each judged against `identity_deny`; the first not denied wins and
/// a denied one falls through, never echoed or written:
///
/// 1. git's own resolution — the identity [`read_message`] judges, so the verb
///    and the gate read one identity. Both halves accountable is `LeftAlone`;
/// 2. the session owner, from the host's declared variable;
/// 3. the forge user.
///
/// Nothing resolved is [`Outcome::Unresolved`]: nothing is written and a vendor
/// identity is never a fallback. **Repo-local only, never `--global`.** After the
/// write both stamped identities are re-read, because git ranks the
/// `GIT_AUTHOR_*` variables and `author.*` keys above `user.*`; one that still
/// stamps a denied identity is [`Outcome::Outranked`], naming what set it.
///
/// `env` is the process environment, passed so a case can fence it.
///
/// # Errors
///
/// Returns an error when the deny list does not compile or the write fails.
pub fn set_identity(
    fixture: &crate::rest::Fixture,
    dir: &Path,
    attribution: &Attribution,
    env: &batten_ambient::host::HostEnv,
) -> Result<Outcome> {
    let deny = Matchers::compile("identity_deny", &attribution.identity_deny)?;
    // AN EMPTY VALUE IS UNSET for the owner and the overriding names, as the
    // reader the verb handed in read it (CLOUD-2659).
    let read = |var: &str| env.var(var).filter(|value| !value.is_empty());
    let git = stamped_pair(env, dir).ok();
    let was = match &git {
        // A contributor who set their own accountable identity keeps it.
        Some((author, committer)) if !deny.matches(author) && !deny.matches(committer) => {
            return Ok(Outcome::LeftAlone);
        }
        Some(_) => Prior::Denied,
        None => Prior::Unset,
    };
    let owner = session_owner(&read);
    let forge = forge_user(fixture);
    let mut candidates = Vec::new();
    if let Some(email) = owner {
        // The forge user's name when it answered, else the address's own local
        // part: the person's own address, never a fabricated one.
        let name = forge.as_ref().map_or_else(
            || email.split('@').next().unwrap_or_default().to_owned(),
            |user| user.name.clone(),
        );
        candidates.push(Identity { name, email });
    }
    candidates.extend(forge);
    let Some(identity) = first_accountable(candidates, &deny) else {
        return Ok(Outcome::Unresolved);
    };
    git::set_config_local(env, dir, "user.name", &identity.name)?;
    git::set_config_local(env, dir, "user.email", &identity.email)?;
    if still_denied(env, dir, &deny)? {
        return Ok(Outcome::Outranked {
            identity,
            was,
            by: overriding_names(env, dir),
        });
    }
    Ok(Outcome::Written { identity, was })
}

/// The accountable identity an artifact this clone publishes names as its
/// producer (CLOUD-1544 §5): the committer git would stamp, when
/// `identity_deny` matches neither half of the stamped pair. `None` where
/// either half is unresolved or denied — a vendor identity is never a
/// producer, the same rule [`set_identity`] keeps for a commit.
///
/// # Errors
///
/// Returns an error when the deny list does not compile.
pub fn producer(
    env: &batten_ambient::host::HostEnv,
    dir: &Path,
    attribution: &Attribution,
) -> Result<Option<String>> {
    let deny = Matchers::compile("identity_deny", &attribution.identity_deny)?;
    let Ok((author, committer)) = stamped_pair(env, dir) else {
        return Ok(None);
    };
    Ok((!deny.matches(&author) && !deny.matches(&committer)).then_some(committer))
}

/// The first candidate `identity_deny` does not match.
fn first_accountable(candidates: Vec<Identity>, deny: &Matchers) -> Option<Identity> {
    candidates
        .into_iter()
        .find(|candidate| !deny.matches(&candidate.rendered()))
}

/// Both identities git would stamp, or an error where either half is
/// unresolved or blank — half an identity is no identity.
fn stamped_pair(env: &batten_ambient::host::HostEnv, dir: &Path) -> Result<(String, String)> {
    let author = git::stamped_identity(env, dir, "GIT_AUTHOR_IDENT")?;
    let committer = git::stamped_identity(env, dir, "GIT_COMMITTER_IDENT")?;
    for stamped in [&author, &committer] {
        let (name, email) = stamped
            .rsplit_once(" <")
            .map_or_default(|(name, email)| (name.trim(), email.trim_end_matches('>').trim()));
        if name.is_empty() || email.is_empty() {
            return Err(UsageError::raise(
                "could not resolve the identity git would stamp".to_owned(),
            ));
        }
    }
    Ok((author, committer))
}

/// What a commit-creating call would stamp and sign with where it acts
/// (CLOUD-2976), as the `commit-stamp` fact: the directory, which half
/// `identity_deny` matches (`none`, `author`, `committer` or `both`; never the
/// identity's text), whether a half resolves to nothing, and whether signing
/// is on with a signer the posture refuses. The call's own overrides apply.
///
/// # Errors
///
/// Returns an error when the deny list does not compile.
pub fn commit_stamp(
    cache: &crate::config::ParseCache,
    files: &dyn crate::fsio::files::Files,
    site: &crate::hook::CommitSite,
    attribution: &Attribution,
) -> Result<batten_facts::json::Value> {
    let deny = Matchers::compile("identity_deny", &attribution.identity_deny)?;
    let author = stamped_half(cache, site, "author");
    let committer = stamped_half(cache, site, "committer");
    let denied = |half: &Option<String>| half.as_deref().is_some_and(|it| deny.matches(it));
    let denied_half = match (denied(&author), denied(&committer)) {
        (true, true) => "both",
        (true, false) => "author",
        (false, true) => "committer",
        (false, false) => "none",
    };
    Ok(batten_facts::json::json!({
        "dir": site.dir.display().to_string(),
        "placed": true,
        "denied_half": denied_half,
        "unresolved": author.is_none() || committer.is_none(),
        "signer_refused": signer_refused(&cache.env(), files, site),
    }))
}

/// One half git would stamp for `site`, as `Name <email>`, applying the
/// call's overrides field by field in git's order: config, then `-c`
/// (`<half>.<field>` over `user.<field>`), then the env prefix, then
/// `--author` for the author. `None` where a field resolves to nothing.
fn stamped_half(
    cache: &crate::config::ParseCache,
    site: &crate::hook::CommitSite,
    half: &str,
) -> Option<String> {
    let var = format!("GIT_{}_IDENT", half.to_uppercase());
    let base = git::stamped_identity(&cache.env(), &site.dir, &var).ok();
    let (mut name, mut email) = base
        .as_deref()
        .and_then(|it| it.rsplit_once(" <"))
        .map_or_default(|(name, email)| {
            (
                Some(name.trim().to_owned()),
                Some(email.trim_end_matches('>').trim().to_owned()),
            )
        });
    for (field, slot) in [("name", &mut name), ("email", &mut email)] {
        let env_key = format!("GIT_{}_{}", half.to_uppercase(), field.to_uppercase());
        // The hook's own environment is the shell's, and outranks `-c`.
        if cache.env().var(&env_key).is_none() {
            let configured = |key: String| {
                site.config
                    .iter()
                    .rev()
                    .find(|(k, _)| k.eq_ignore_ascii_case(&key))
                    .map(|(_, v)| v.clone())
            };
            if let Some(value) = configured(format!("{half}.{field}"))
                .or_else(|| configured(format!("user.{field}")))
            {
                *slot = Some(value);
            }
        }
        if let Some((_, value)) = site.env.iter().rev().find(|(k, _)| *k == env_key) {
            *slot = Some(value.clone());
        }
    }
    if half == "author"
        && let Some((n, e)) = site.author.as_deref().and_then(|it| it.rsplit_once('<'))
    {
        name = Some(n.trim().to_owned());
        email = Some(e.trim_end_matches('>').trim().to_owned());
    }
    match (name, email) {
        (Some(name), Some(email)) if !name.is_empty() && !email.is_empty() => {
            Some(format!("{name} <{email}>"))
        }
        _ => None,
    }
}

/// Whether `site` signs, with the call's overrides, and its signer is one
/// [`batten_core::signer_posture::posture`] refuses.
fn signer_refused(
    env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    site: &crate::hook::CommitSite,
) -> bool {
    let value = |key: &str| {
        site.config
            .iter()
            .rev()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.clone())
            .or_else(|| git::config_value(env, &site.dir, key).ok().flatten())
    };
    let on = site.sign.unwrap_or_else(|| {
        value("commit.gpgsign").is_some_and(|it| {
            matches!(
                it.trim().to_ascii_lowercase().as_str(),
                "true" | "yes" | "on" | "1"
            )
        })
    });
    if !on {
        return false;
    }
    let key = site
        .signing_key
        .clone()
        .filter(|key| !key.is_empty())
        .or_else(|| value("user.signingkey"))
        .unwrap_or_default();
    let program = value("gpg.ssh.program").unwrap_or_default();
    matches!(
        batten_core::signer_posture::posture(files, &key, &program),
        batten_core::signer_posture::Posture::Broken(_)
    )
}

/// Whether either stamped identity is still denied after the write.
fn still_denied(env: &batten_ambient::host::HostEnv, dir: &Path, deny: &Matchers) -> Result<bool> {
    let (author, committer) = stamped_pair(env, dir)?;
    Ok(deny.matches(&author) || deny.matches(&committer))
}

/// The session owner's address, from every host's declared variable.
///
/// Two hosts' variables set to DIFFERENT values is no answer: it never guesses.
fn session_owner(env: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let found: std::collections::BTreeSet<String> = Harness::ALL
        .iter()
        .filter_map(|harness| harness.session_owner_email_var())
        .filter_map(env)
        .map(|value| value.trim().to_owned())
        .filter(|value| value.contains('@'))
        .collect();
    let mut found = found.into_iter();
    match (found.next(), found.next()) {
        (Some(email), None) => Some(email),
        _ => None,
    }
}

/// The forge user, through the in-process REST tier; `None` where it did not
/// answer with a reading.
fn forge_user(fixture: &crate::rest::Fixture) -> Option<Identity> {
    let answer = crate::rest::get(fixture, "user", None)?;
    if !answer.is_reading() {
        return None;
    }
    let user: batten_facts::json::Value = batten_facts::json::from_str(&answer.body).ok()?;
    let login = user["login"].as_str().filter(|login| !login.is_empty())?;
    let name = user["name"]
        .as_str()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(login);
    let email = match user["email"].as_str().filter(|email| !email.is_empty()) {
        Some(email) => email.to_owned(),
        None => format!("{}+{login}@users.noreply.github.com", user["id"].as_u64()?),
    };
    Some(Identity {
        name: name.to_owned(),
        email,
    })
}

/// The names of whatever outranks the repo-local `user.*`, never their values.
fn overriding_names(env: &batten_ambient::host::HostEnv, dir: &Path) -> Vec<String> {
    let read = |var: &str| env.var(var).filter(|value| !value.is_empty());
    let mut names: Vec<String> = [
        "GIT_AUTHOR_NAME",
        "GIT_AUTHOR_EMAIL",
        "GIT_COMMITTER_NAME",
        "GIT_COMMITTER_EMAIL",
    ]
    .into_iter()
    .filter(|var| read(var).is_some())
    .map(ToOwned::to_owned)
    .collect();
    let count = read("GIT_CONFIG_COUNT")
        .and_then(|count| count.trim().parse::<usize>().ok())
        .unwrap_or(0);
    for n in 0..count {
        let var = format!("GIT_CONFIG_KEY_{n}");
        if read(&var).is_some_and(|key| identity_key(&key)) {
            names.push(var);
        }
    }
    for key in [
        "author.name",
        "author.email",
        "committer.name",
        "committer.email",
    ] {
        if git::config_value(env, dir, key).ok().flatten().is_some() {
            names.push(key.to_owned());
        }
    }
    names
}

/// Whether a config key names an identity git stamps.
fn identity_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    ["user.", "author.", "committer."]
        .iter()
        .any(|prefix| key.starts_with(prefix))
}

/// The identity state before the write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Prior {
    /// No identity resolved.
    Unset,
    /// The resolved identity matched the deny-set.
    Denied,
}

impl Prior {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Unset => "unset",
            Self::Denied => "denied",
        }
    }
}

/// What [`set_identity`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Outcome {
    /// A resolved, accountable identity was written.
    Written {
        /// What was written.
        identity: Identity,
        /// The state it replaced.
        was: Prior,
    },
    /// An accountable identity was already configured and was not touched.
    LeftAlone,
    /// No candidate resolved, or every one was denied; nothing was written.
    Unresolved,
    /// Written, but something git ranks above `user.*` still stamps a denied
    /// identity.
    Outranked {
        /// What was written.
        identity: Identity,
        /// The state it replaced.
        was: Prior,
        /// The variable or key names that outrank it, never their values.
        by: Vec<String>,
    },
}

impl Outcome {
    /// The report, pointer-only: it names the prior *state* and the overriding
    /// names, never the denied value.
    #[must_use]
    pub fn line(&self) -> String {
        match self {
            Self::Written { identity, was } => format!(
                "attribution: repo-local identity set to {} (was: {})",
                identity.rendered(),
                was.as_str()
            ),
            Self::LeftAlone => {
                "attribution: identity already accountable; left as configured".to_owned()
            }
            Self::Unresolved => {
                "attribution: no accountable identity resolved (git, session owner, forge)"
                    .to_owned()
            }
            Self::Outranked { identity, was, by } => format!(
                "attribution: repo-local identity set to {} (was: {})\n\
                 attribution: a denied identity outranks the repo-local one; set by {}; unset them",
                identity.rendered(),
                was.as_str(),
                if by.is_empty() {
                    "an unnamed source".to_owned()
                } else {
                    by.join(", ")
                }
            ),
        }
    }

    /// The exit this outcome owes: `0` written or left alone, `1` nothing
    /// resolvable, `2` written but outranked.
    #[must_use]
    pub const fn exit(&self) -> crate::exit::ExitCode {
        match self {
            Self::Written { .. } | Self::LeftAlone => crate::exit::ExitCode::Success,
            Self::Unresolved => crate::exit::ExitCode::Usage,
            Self::Outranked { .. } => crate::exit::ExitCode::Violation,
        }
    }
}

/// Capture the caller's provenance at the fidelity this host **declares**
/// (CLOUD-276).
///
/// # The declaration governs, not the payload
///
/// A row that is not [`crate::hook::Declaration::Yes`] yields [`Provenance::Unknown`] *even
/// when the host reported a value*. That is the whole point rather than an
/// oversight: capture fidelity is a property of what the host is known to
/// expose, and a value arriving from a surface the table does not vouch for is a
/// value nobody can say is a model identity. Trusting it would make the table
/// decorative — the defect non-negotiable rule 3 names, a claim resting on
/// something no predicate decided.
///
/// The reverse case is covered too: a row declaring `Yes` and a payload carrying
/// nothing still degrades, through [`Provenance::from_host`], because a host that
/// should have filled a field and did not has not told us anything.
///
/// # Enforcement is untouched
///
/// Nothing here reaches [`Attribution::judge`], [`read_range`], [`read_message`]
/// or [`set_identity`]. Those take no harness and cannot: the enforcement seams
/// are git-native — a commit hook and CI over the produced object — and a commit
/// carries no record of which host made it. **Only capture fidelity varies by
/// host**; that asymmetry is the invariant, not a convenience.
///
/// The `harness` field is always [`Provenance::Declared`]. It is known by
/// construction: the caller selected the adapter with `--harness`, so there is no
/// host to ask and nothing to degrade.
#[must_use]
pub fn capture(harness: Harness, model_id: Option<&str>, session: Option<&str>) -> Caller {
    let declares = |capability| harness.capabilities().declares(capability).is_capturable();
    Caller {
        model_id: if declares(Capability::ExposesModelId) {
            Provenance::from_host(model_id)
        } else {
            Provenance::Unknown
        },
        harness: Provenance::Declared(harness.as_str().to_owned()),
        session: if declares(Capability::ExposesSessionId) {
            Provenance::from_host(session)
        } else {
            Provenance::Unknown
        },
    }
}

/// What this host is expected to do to a produced commit, and what it can be
/// asked about its caller — the declared rows, in [`Capability::ATTRIBUTION`]
/// order.
///
/// Derived from the table rather than re-listed, so a new attribution row appears
/// here by being declared. The order is the const's and not a map's, which is
/// what makes a document built from this byte-stable (§6).
///
/// Pointer-only by construction: every value is a capability token and a
/// declaration token. There is no field here that could carry a commit's content.
#[must_use]
pub fn expectations(harness: Harness) -> Vec<(&'static str, &'static str)> {
    let capabilities = harness.capabilities();
    Capability::ATTRIBUTION
        .iter()
        .map(|capability| {
            (
                capability.as_str(),
                capabilities.declares(*capability).as_str(),
            )
        })
        .collect()
}

/// Render a run's findings as pointer lines, one per line.
#[must_use]
pub fn report(findings: &[Finding]) -> String {
    let mut rendered = String::new();
    for finding in findings {
        // Infallible on a String sink; the `_ =` is what says so.
        _ = writeln!(rendered, "{}", finding.line());
    }
    rendered
}

/// A commit's short form, as every other pointer in this repository renders it.
fn short(sha: &str) -> String {
    sha.chars().take(8).collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    fn policy() -> Attribution {
        Attribution {
            identity_deny: vec![r"^Vendor <".to_owned(), r"@no-reply\.example>$".to_owned()],
            trailer_deny: vec![
                r"^Co-Authored-By:.*Vendor".to_owned(),
                r"^Vendor-Session:".to_owned(),
                r"^Assisted-by:".to_owned(),
            ],
            body_deny: vec![r"[Gg]enerated with".to_owned()],
            trailer_allow: Vec::new(),
            // The release credential's identity, deliberately DIFFERENT from
            // `identity` below: that asymmetry is the real shape this repository
            // has, and a fixture where the two coincide would pass a judge that
            // conflated them.
            tag_identity_allow: vec![r"^Release Cutter <releases@example\.test>$".to_owned()],
            identity: Some(Identity {
                name: "Accountable Human".to_owned(),
                email: "human@example.test".to_owned(),
            }),
        }
    }

    fn commit() -> CommitMeta {
        CommitMeta {
            label: "a1b2c3d4".to_owned(),
            author: "Accountable Human <human@example.test>".to_owned(),
            committer: "Accountable Human <human@example.test>".to_owned(),
            trailers: vec!["Refs: CLOUD-274".to_owned()],
            body: "fix(x): a real change\n\nRefs: CLOUD-274\n".to_owned(),
        }
    }

    #[test]
    fn a_clean_commit_yields_nothing() {
        assert!(policy().judge(&commit()).unwrap().is_empty());
    }

    /// The tagger as git renders it, for a tag the release credential cut.
    fn accountable_tagger() -> git::Tagger {
        git::Tagger::Signed("Release Cutter <releases@example.test>".to_owned())
    }

    fn tagger_fields(tagger: &git::Tagger) -> Vec<String> {
        policy()
            .judge_tagger("v0.0.1", tagger)
            .unwrap()
            .into_iter()
            .map(|finding| finding.field)
            .collect()
    }

    #[test]
    fn a_tag_cut_by_a_ci_bot_is_refused() {
        // THE DEFECT, as a case. v0.0.159-v0.0.161 were cut by a CI job token
        // rather than the accountable identity, and nothing in the tree could say
        // so. Note the identity is never named in this crate: the allow-form
        // refuses it for not being the declared one, not for being any particular
        // bot.
        let tagger = git::Tagger::Signed("github-actions[bot] <41898282+bot@users.noreply>".into());
        assert_eq!(tagger_fields(&tagger), vec!["tagger".to_owned()]);
    }

    #[test]
    fn a_tag_cut_by_the_accountable_identity_passes() {
        // The partner. Without it the fix is satisfied by a rule that refuses
        // every release, which would be a worse outage than the one it replaces.
        assert!(tagger_fields(&accountable_tagger()).is_empty());
    }

    #[test]
    fn a_tagger_differing_only_in_email_is_refused() {
        // The match is the whole rendered identity. A same-name, different-address
        // tagger is a different credential, which is exactly the substitution this
        // gate exists to catch.
        let tagger = git::Tagger::Signed("Release Cutter <other@example.test>".to_owned());
        assert_eq!(tagger_fields(&tagger), vec!["tagger".to_owned()]);
    }

    #[test]
    fn a_denied_identity_pattern_still_refuses_a_tagger() {
        // The second conjunct is live rather than decorative.
        let tagger = git::Tagger::Signed("Vendor <bot@no-reply.example>".to_owned());
        assert_eq!(tagger_fields(&tagger), vec!["tagger".to_owned()]);
    }

    #[test]
    fn an_unsigned_tag_object_is_its_own_arm() {
        // An annotated tag whose header carries no tagger. Not clean, and not the
        // same answer as a tag that was never annotated.
        assert_eq!(
            tagger_fields(&git::Tagger::Unsigned),
            vec!["tagger:unannotated".to_owned()]
        );
    }

    #[test]
    fn a_lightweight_tag_is_refused_rather_than_read_as_accountable() {
        // A ref pointing straight at a commit carries no identity at all. Reading
        // that as clean is how a release cut by anyone would pass.
        assert_eq!(
            tagger_fields(&git::Tagger::Lightweight),
            vec!["tagger:unannotated".to_owned()]
        );
    }

    #[test]
    fn an_undeclared_allow_list_declines_to_decide_rather_than_passing() {
        // THE ARM THE KEY BEING OPTIONAL CREATES (CLOUD-1789), and the one that
        // decides whether making it optional was safe. With no declared allow
        // list, "who may cut a tag" is unanswered — and the two ways of answering
        // it anyway are both wrong: refusing every tag is a gate that fires on
        // correct behaviour, and passing every tag is the silent green that let
        // three broken releases ship. So it is an error, not a verdict.
        //
        // Asserted over a tag that WOULD be clean under the fixture's policy, so a
        // pass here could not be mistaken for the accountable arm working.
        let mut undeclared = policy();
        undeclared.tag_identity_allow = Vec::new();
        let answer = undeclared.judge_tagger("v1.0.0", &accountable_tagger());
        assert!(
            answer.is_err(),
            "an undeclared allow list must not decide: {answer:?}"
        );
    }

    #[test]
    fn a_declared_allow_list_still_decides_both_ways() {
        // ANTI-VACUITY'S OTHER HALF. Without this, the arm above is satisfied by a
        // `judge_tagger` that errors unconditionally — which would be a gate that
        // never passes, the shape that gets switched off in a day.
        assert!(
            tagger_fields(&accountable_tagger()).is_empty(),
            "the accountable identity must still pass"
        );
        assert_eq!(
            tagger_fields(&git::Tagger::Signed(
                "github-actions[bot] <bot@example.test>".to_owned()
            )),
            vec!["tagger".to_owned()]
        );
    }

    #[test]
    fn no_finding_carries_the_tagger_identity() {
        // Rule 4 held in the assertion, not just in the comment: the refusal is a
        // pointer, so the identity that failed must not reach the output.
        let secret = "Leaky Person <leak@example.test>";
        let findings = policy()
            .judge_tagger("v0.0.1", &git::Tagger::Signed(secret.to_owned()))
            .unwrap();
        assert_eq!(findings.len(), 1);
        for finding in &findings {
            assert!(!finding.line().contains("leak@example.test"));
            assert!(!finding.line().contains("Leaky Person"));
        }
    }

    #[test]
    fn a_denied_author_is_pointed_at_by_field() {
        let mut subject = commit();
        subject.author = "Vendor <bot@no-reply.example>".to_owned();
        let found = policy().judge(&subject).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].line(), "commit own refused a1b2c3d4 author");
    }

    #[test]
    fn the_committer_field_is_judged_too() {
        // The field `git log` does not show by default, and the one a repair
        // reaching only `author` leaves behind.
        let mut subject = commit();
        subject.committer = "Vendor <bot@no-reply.example>".to_owned();
        let found = policy().judge(&subject).unwrap();
        assert_eq!(found[0].line(), "commit own refused a1b2c3d4 committer");
    }

    #[test]
    fn a_denied_trailer_reports_the_key_and_never_the_value() {
        let mut subject = commit();
        subject
            .trailers
            .push("Vendor-Session: https://example.test/session_secret".to_owned());
        let found = policy().judge(&subject).unwrap();
        assert_eq!(
            found[0].line(),
            "commit carry refused a1b2c3d4 trailer:Vendor-Session"
        );
        assert!(!report(&found).contains("session_secret"));
    }

    #[test]
    fn a_denied_body_reports_the_field_and_never_the_text() {
        let mut subject = commit();
        subject.body = "fix(x): a change\n\nGenerated with SomeTool\n".to_owned();
        let found = policy().judge(&subject).unwrap();
        assert_eq!(found[0].line(), "commit state refused a1b2c3d4 body");
        assert!(!report(&found).contains("SomeTool"));
    }

    #[test]
    fn an_empty_allow_set_exempts_nothing() {
        // The inversion this branch exists to prevent: an empty pattern matches
        // every input, so an allow-set implemented as one would exempt everything
        // — silently disarming the gate for the exact configuration that means
        // "disclose nothing".
        let mut subject = commit();
        subject
            .trailers
            .push("Assisted-by: some-agent:some-model".to_owned());
        let found = policy().judge(&subject).unwrap();
        assert_eq!(
            found[0].line(),
            "commit carry refused a1b2c3d4 trailer:Assisted-by"
        );
    }

    #[test]
    fn opting_in_carves_out_the_well_formed_shape_and_only_that_shape() {
        let mut disclosing = policy();
        disclosing.trailer_allow = vec![r"^Assisted-by: [a-z0-9-]+:[a-z0-9.-]+$".to_owned()];

        let mut well_formed = commit();
        well_formed
            .trailers
            .push("Assisted-by: some-agent:some-model".to_owned());
        assert!(disclosing.judge(&well_formed).unwrap().is_empty());

        // Opting in must not mean "stop checking".
        let mut malformed = commit();
        malformed
            .trailers
            .push("Assisted-by: Vendor Model <bot@no-reply.example>".to_owned());
        assert_eq!(
            disclosing.judge(&malformed).unwrap()[0].line(),
            "commit carry refused a1b2c3d4 trailer:Assisted-by"
        );
    }

    #[test]
    fn every_offending_surface_on_one_commit_is_reported() {
        // Findings are not short-circuited: an author fixed in isolation would
        // otherwise reveal a trailer nobody had been told about.
        let mut subject = commit();
        subject.author = "Vendor <bot@no-reply.example>".to_owned();
        subject.committer = "Vendor <bot@no-reply.example>".to_owned();
        subject.trailers.push("Vendor-Session: x".to_owned());
        subject.body = "Generated with SomeTool".to_owned();
        assert_eq!(policy().judge(&subject).unwrap().len(), 4);
    }

    /// A mutant dropping a field's class reddens here (CLOUD-1960): every
    /// field this module raises leads its line with its own declared class.
    #[test]
    fn every_attribution_finding_names_its_vendored_class() {
        let offending = CommitMeta {
            label: "a1b2c3d4".to_owned(),
            author: "Vendor <x@no-reply.example>".to_owned(),
            committer: "Vendor <x@no-reply.example>".to_owned(),
            trailers: vec!["Vendor-Session: s".to_owned()],
            body: "fix: x\n\nGenerated with SomeTool\n".to_owned(),
        };
        let mut found = policy().judge(&offending).unwrap();
        found.extend(
            policy()
                .judge_tagger(
                    "v1",
                    &git::Tagger::Signed("Somebody Else <s@example.test>".into()),
                )
                .unwrap(),
        );
        found.extend(
            policy()
                .judge_tagger("v1", &git::Tagger::Lightweight)
                .unwrap(),
        );

        let expected = [
            ("author", Native::IdentityDenied),
            ("committer", Native::IdentityDenied),
            ("trailer:Vendor-Session", Native::TrailerDenied),
            ("body", Native::BodyDenied),
            ("tagger", Native::TaggerUnaccountable),
            ("tagger:unannotated", Native::TaggerUnannotated),
        ];
        let fields: Vec<&str> = found.iter().map(|f| f.field.as_str()).collect();
        assert_eq!(
            fields,
            expected.iter().map(|(field, _)| *field).collect::<Vec<_>>()
        );
        let registry = crate::config_check::verdict::vendored();
        for (finding, (field, class)) in found.iter().zip(expected) {
            assert_eq!(finding.verdict, class, "{field}");
            let line = finding.line();
            assert!(line.contains(class.id()), "{line}");
            assert!(
                line.contains(&format!("{} {field}", finding.label)),
                "{line}"
            );
            assert!(
                registry.iter().any(|row| row.id == class.id()),
                "{} is not vendored",
                class.id()
            );
            for row in &registry {
                assert!(
                    row.id == class.id() || !line.contains(row.id.as_str()),
                    "{line} also carries {}",
                    row.id
                );
            }
        }
    }

    #[test]
    fn an_empty_deny_list_is_refused_at_validate() {
        let mut empty = policy();
        empty.body_deny = Vec::new();
        assert!(empty.validate().is_err());
    }

    #[test]
    fn an_uncompilable_pattern_is_refused_at_validate() {
        let mut broken = policy();
        broken.identity_deny = vec!["(unclosed".to_owned()];
        assert!(broken.validate().is_err());
    }

    #[test]
    fn a_blank_half_of_the_identity_is_refused() {
        let mut blank = policy();
        blank.identity.as_mut().unwrap().email = String::new();
        assert!(blank.validate().is_err());
    }

    #[test]
    fn a_valid_table_validates() {
        assert!(policy().validate().is_ok());
    }

    #[test]
    fn a_trailer_with_no_colon_points_at_the_whole_line() {
        // Defensive: `%(trailers:only)` should never emit one, and a panic here
        // would be a gate that crashes on malformed input rather than judging it.
        let mut subject = commit();
        subject.trailers = vec!["Assisted-by".to_owned()];
        let mut policy = policy();
        policy.trailer_deny = vec!["^Assisted-by".to_owned()];
        assert_eq!(
            policy.judge(&subject).unwrap()[0].line(),
            "commit carry refused a1b2c3d4 trailer:Assisted-by"
        );
    }

    #[test]
    fn an_identity_renders_as_git_renders_an_author() {
        assert_eq!(
            policy().identity.unwrap().rendered(),
            "Accountable Human <human@example.test>"
        );
    }

    #[test]
    fn the_report_is_one_pointer_line_per_finding() {
        let mut subject = commit();
        subject.author = "Vendor <bot@no-reply.example>".to_owned();
        subject.body = "Generated with SomeTool".to_owned();
        let found = policy().judge(&subject).unwrap();
        assert_eq!(
            report(&found),
            format!("{}\n{}\n", found[0].line(), found[1].line())
        );
        assert_eq!(report(&[]), "");
    }

    /// Every non-merge commit in the range is read, labelled by its short SHA.
    #[test]
    fn a_range_reads_each_commit_it_holds() {
        let dir = crate::scratch::scratch("attribution-read-range");
        crate::gitwrite::init_on_main(&dir).unwrap();
        std::fs::write(dir.join("a"), "a").unwrap();
        crate::gitwrite::commit_paths(&dir, &["a".to_owned()], "first").unwrap();
        std::fs::write(dir.join("a"), "b").unwrap();
        crate::gitwrite::commit_paths(&dir, &["a".to_owned()], "second\n").unwrap();
        let read = read_range(&dir, "HEAD~1", "HEAD", &std::collections::BTreeSet::new()).unwrap();
        assert_eq!(read.len(), 1, "{read:?}");
        assert_eq!(read[0].label.len(), 8);
        assert!(read[0].body.starts_with("second"), "{:?}", read[0].body);
    }

    /// Half an identity is no identity: a name with no email is written over,
    /// never left alone as though it were accountable.
    #[test]
    fn an_identity_missing_either_half_is_unset() {
        let dir = crate::scratch::scratch("attribution-set-identity-half");
        crate::gitwrite::init_on_main(&dir).unwrap();
        git::set_config_local(
            &batten_ambient::host::current().unwrap_or_default(),
            &dir,
            "user.name",
            "Somebody",
        )
        .unwrap();
        git::set_config_local(
            &batten_ambient::host::current().unwrap_or_default(),
            &dir,
            "user.email",
            " ",
        )
        .unwrap();
        let owner = batten_ambient::host::HostEnv::default()
            .sealed()
            .set("CLAUDE_CODE_USER_EMAIL", "o@example.test");
        let forge = crate::rest::routed("attribution-half-forge", &[("/user", 401, "{}")]);
        assert_eq!(
            set_identity(&crate::rest::Fixture::at(&forge), &dir, &policy(), &owner).unwrap(),
            Outcome::Written {
                identity: Identity {
                    name: "o".to_owned(),
                    email: "o@example.test".to_owned(),
                },
                was: Prior::Unset,
            }
        );
        assert_eq!(
            git::config_value(
                &batten_ambient::host::HostEnv::default().sealed(),
                &dir,
                "user.email"
            )
            .unwrap()
            .as_deref(),
            Some("o@example.test")
        );
    }

    #[test]
    fn the_outcome_line_names_the_state_not_the_denied_value() {
        let identity = policy().identity.unwrap();
        let written = |was| Outcome::Written {
            identity: identity.clone(),
            was,
        };
        assert!(written(Prior::Denied).line().contains("was: denied"));
        assert!(written(Prior::Unset).line().contains("was: unset"));
        assert!(Outcome::LeftAlone.line().contains("left as configured"));
        let outranked = Outcome::Outranked {
            identity: identity.clone(),
            was: Prior::Denied,
            by: vec!["GIT_AUTHOR_NAME".to_owned()],
        }
        .line();
        assert!(outranked.contains("set by GIT_AUTHOR_NAME"), "{outranked}");
    }

    #[test]
    fn a_declared_row_captures_and_an_undeclared_one_degrades() {
        // CLOUD-276 §5, and the load-bearing half is the SECOND assertion: a
        // value is offered for the model id and the capture is still `unknown`,
        // because no surveyed host declares that row. The declaration governs, not
        // the payload — otherwise the table is decorative and the capture rests on
        // whatever a host happened to put on the wire.
        let captured = capture(Harness::ClaudeCode, Some("some-model"), Some("session-1"));
        assert_eq!(captured.session.as_str(), "session-1");
        assert_eq!(
            captured.model_id.as_str(),
            crate::decision::UNKNOWN,
            "a value offered for a row the host does not declare is not captured"
        );
        // The harness is known by construction: the caller selected the adapter,
        // so there is no host to ask and nothing to degrade.
        assert_eq!(captured.harness.as_str(), "claude-code");
    }

    #[test]
    fn a_declared_row_with_nothing_offered_degrades_too() {
        // The reverse direction. A host that should have filled a field and did
        // not has told us nothing, so `Yes` is permission to record a value and
        // never a promise that one exists.
        let captured = capture(Harness::ClaudeCode, None, None);
        assert_eq!(captured.session.as_str(), crate::decision::UNKNOWN);
        assert_eq!(captured.model_id.as_str(), crate::decision::UNKNOWN);
    }

    #[test]
    fn no_host_captures_a_model_id_and_the_neutral_contract_captures_no_more() {
        // Every host, so the invariant is a property rather than one example: the
        // same offered pair, and the only field that survives is the one the
        // survey answers.
        for harness in Harness::ALL {
            let captured = capture(*harness, Some("some-model"), Some("session-1"));
            assert_eq!(
                captured.model_id.as_str(),
                crate::decision::UNKNOWN,
                "{}: no surveyed host exposes a model id at record time",
                harness.as_str()
            );
            assert_eq!(
                captured.session.as_str(),
                "session-1",
                "{}: the session id is the one row every host declares",
                harness.as_str()
            );
        }
    }

    #[test]
    fn every_provenance_field_is_present_whatever_the_declarations_say() {
        // The shape contract `decision::Caller` already keeps (CLOUD-275), asserted
        // from this side too: the fields degrade in their VALUE, never by
        // disappearing, so a consumer can tell "this host declares nothing" from
        // "this record predates the field".
        let rendered =
            batten_facts::json::to_value(capture(Harness::ExitCode, None, None)).unwrap();
        for field in ["modelId", "harness", "session"] {
            assert!(
                rendered[field].is_string(),
                "{field} must be present, got {rendered}"
            );
        }
    }

    #[test]
    fn the_expectation_document_is_derived_and_byte_stable() {
        // Derived from `Capability::ATTRIBUTION`, so a new row joins it by being
        // declared rather than by someone remembering this list. Byte-stability is
        // the const's ordering (§6), not a map's.
        let rows = expectations(Harness::ClaudeCode);
        assert_eq!(rows, expectations(Harness::ClaudeCode));
        assert_eq!(rows.len(), Capability::ATTRIBUTION.len());
        assert!(rows.contains(&("injects-coauthorship-trailer", "yes")));
        assert!(rows.contains(&("attribution-config-surface", "partial")));
        assert!(rows.contains(&("exposes-model-id", "unknown")));

        // And the two non-capturable answers stay distinguishable in the
        // document, which is where CLOUD-276's stated assumption becomes visible
        // to a reader rather than only to the type system.
        assert!(expectations(Harness::ExitCode).contains(&("exposes-model-id", "no")));
        assert!(expectations(Harness::GeminiCli).contains(&("exposes-model-id", "unknown")));
    }

    #[test]
    fn capture_reads_the_table_and_never_a_host_name() {
        // Non-negotiable rule 1, extended to vendors as this module's docs state:
        // the engine holds the matcher and the table holds the answer, so no
        // vendor's trailer spelling appears in what capture produces. The harness
        // TOKEN is Batten's own vocabulary (`--harness claude-code`), not a
        // vendor's product string in a commit.
        for harness in Harness::ALL {
            let rendered =
                batten_facts::json::to_string(&capture(*harness, Some("m"), Some("s"))).unwrap();
            assert!(
                !rendered.contains("Co-Authored-By") && !rendered.contains("Assisted-by"),
                "{}: a trailer spelling reached the capture",
                harness.as_str()
            );
        }
    }

    #[test]
    fn short_shas_are_eight_characters() {
        assert_eq!(short("a1b2c3d4e5f6"), "a1b2c3d4");
        assert_eq!(short("abc"), "abc");
    }
}
