//! A session's webhook subscription to a pull request: dropped, attested, and
//! read for a module (CLOUD-518, CLOUD-790; retired off `[tasks.pr-unsubscribed]`
//! under CLOUD-843).
//!
//! # Three arms, one receipt
//!
//! * **drop** is the actor. It asks the host's endpoint to unsubscribe and mints a
//!   receipt only for an ACCEPTED call. It fails open everywhere: every path it
//!   cannot establish says why on stdout and exits `0` without a receipt, because
//!   an actor that could refuse would put a second way to wedge a landing in
//!   front of the gate it exists to satisfy.
//! * **record** mints the same receipt from the agent's own tool answer on stdin,
//!   which must name this pull request.
//! * **check** records the reading — the session, the pull request, and whether
//!   this session holds a receipt for it — as the family a consumer module
//!   decides over. The engine never decides here.
//!
//! # Everything the host is, the consumer declares (non-negotiable rule 1)
//!
//! Which environment variable carries the session id, which carries the PATH of
//! the credential file, the endpoint's address (with `{session}` where the id
//! goes), the tool's name, the tool's ARGUMENTS and the record family are all
//! arguments. The arguments are a JSON template the consumer writes, with
//! `{owner}`, `{repo}`, `{pr}` and `{session}` filled in ([`fill_arguments`]), so
//! no host's argument shape is spelled here. The engine knows a JSON-RPC
//! `tools/call`, those four words, and a receipt's five lines, nothing else.
//!
//! # Pointer-only (non-negotiable rule 4)
//!
//! No byte of an answer is printed or stored: the receipt holds a 12-hex digest
//! and a length, and the credential is read into a header and nowhere else.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::Result;
use crate::error::UsageError;
use crate::exit::ExitCode;

/// Which of the three arms runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verb {
    /// Ask the endpoint to unsubscribe, and attest an accepted call.
    Drop,
    /// Attest the agent's own tool answer, read on stdin.
    Record,
    /// Record the reading a module decides over.
    Check,
}

impl Verb {
    /// The arm a positional names.
    ///
    /// # Errors
    ///
    /// A [`UsageError`] for any word but `drop`, `record` or `check`.
    pub fn parse(raw: &str) -> Result<Self> {
        match raw {
            "drop" => Ok(Self::Drop),
            "record" => Ok(Self::Record),
            "check" => Ok(Self::Check),
            _ => Err(UsageError::raise(
                "pr unsubscribed: the verb is one of `drop`, `record` or `check`",
            )),
        }
    }
}

/// What the consumer declares about its host.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Host {
    /// The NAME of the environment variable holding this host's session id.
    pub session_env: String,
    /// The NAME of the environment variable holding the credential file's path.
    pub token_env: Option<String>,
    /// The endpoint, with `{session}` where the session id goes.
    pub endpoint: Option<String>,
    /// The tool the endpoint is asked to call.
    pub tool: Option<String>,
    /// The tool's arguments, as a JSON object template ([`fill_arguments`]).
    pub arguments: Option<String>,
    /// The record family, and the receipts' filename prefix.
    pub family: String,
}

/// A pull request number, or a usage error.
///
/// # Errors
///
/// A [`UsageError`] for anything but a whole number.
pub fn pr_number(raw: &str) -> Result<u64> {
    if raw.is_empty() || !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(UsageError::raise(
            "pr unsubscribed: the pull request is not a number",
        ));
    }
    raw.parse::<u64>()
        .map_err(|_| UsageError::raise("pr unsubscribed: the pull request is not a number"))
}

/// This host's session, or `None` where there is none.
///
/// NO SESSION MEANS NO SUBSCRIPTION — a local clone, a CI runner — so every arm
/// reads its absence as "nothing to do", never as a refusal. An id that is not
/// one path component would put a receipt outside the store, so it reads as none.
#[must_use]
pub fn session(cache: &crate::run_cache::ParseCache, host: &Host) -> Option<String> {
    safe_id(&cache.env().var(&host.session_env)?)
}

/// `value` as a session id, or `None` where it is not one path component —
/// [`crate::config_check::record::safe_component`]'s reading, and no inner whitespace.
fn safe_id(value: &str) -> Option<String> {
    crate::config_check::record::safe_component("session id", value)
        .ok()
        .filter(|id| !id.chars().any(char::is_whitespace))
}

/// Where this session's receipt for `pr` lives.
fn receipt_path(git_dir: &Path, host: &Host, session: &str, pr: u64) -> PathBuf {
    git_dir
        .join("batten-receipts")
        .join(format!("{}.{session}.{pr}", host.family))
}

/// Whether an endpoint's answer attests an ACCEPTED call.
///
/// A receipt must attest an accepted call, not an attempted one: a `200` with a
/// body, and no MCP error carried inside it, since a tool that refused answers
/// `200` with `isError`.
#[must_use]
pub fn accepted(status: u16, body: &[u8]) -> bool {
    if status != 200 {
        return false;
    }
    if body.is_empty() {
        return false;
    }
    let text = String::from_utf8_lossy(body);
    let tool_refused = text.contains("\"isError\":true") || text.contains("\"isError\": true");
    !tool_refused
}

/// Whether an answer names this pull request, as `#<pr>`.
///
/// It deliberately judges nothing else: matching an answer's phrasing would be a
/// gate estimating an outcome from wording (non-negotiable rule 3).
#[must_use]
pub fn names_pr(answer: &str, pr: u64) -> bool {
    answer.contains(&format!("#{pr}"))
}

/// Mint this session's receipt for `pr`: five pointer lines, never the answer.
///
/// # Errors
///
/// An internal error when the store cannot be written.
pub fn mint(
    cache: &crate::run_cache::ParseCache,
    git_dir: &Path,
    host: &Host,
    session: &str,
    pr: u64,
    answer: &[u8],
    via: &str,
) -> Result<String> {
    let digest: String = crate::digest::sha256_hex(answer).chars().take(12).collect();
    let path = receipt_path(git_dir, host, session, pr);
    if let Some(store) = path.parent() {
        cache.files().create_dir_all(store)?;
    }
    let body = format!(
        "pr {pr}\nsession {session}\nvia {via}\nanswer-sha256 {digest}\nanswer-bytes {}\n",
        answer.len()
    );
    cache.files().replace(&path, body.as_bytes())?;
    Ok(digest)
}

/// The reading a module decides over, as the record family's body.
#[must_use]
pub fn reading(
    cache: &crate::run_cache::ParseCache,
    git_dir: &Path,
    host: &Host,
    pr: u64,
) -> String {
    let session = session(cache, host);
    let receipt = match &session {
        Some(session)
            if cache
                .files()
                .exists(&receipt_path(git_dir, host, session, pr)) =>
        {
            "present"
        }
        _ => "absent",
    };
    let session = session.as_deref().unwrap_or("-");
    format!("session\t{session}\npr\t{pr}\nreceipt\t{receipt}\n")
}

/// Say why nothing was dropped, and pass: the manual path is unaffected.
///
/// FAILS OPEN, and that is the arm's whole contract (CLOUD-790): an actor that
/// could refuse would put a second way to wedge a landing in front of the gate
/// it exists to satisfy.
fn give_up(out: &mut dyn Write, pr: u64, why: &str) -> Result<ExitCode> {
    writeln!(
        out,
        "pr unsubscribed: could not drop #{pr}'s webhook subscription ({why}) — the manual path is unaffected"
    )?;
    let fails_open = ExitCode::Success;
    Ok(fails_open)
}

/// The words a consumer's argument template may name.
#[derive(Debug, Clone, Copy)]
struct Words<'a> {
    owner: Option<&'a str>,
    repo: Option<&'a str>,
    pr: u64,
    session: &'a str,
}

/// Fill the consumer's argument template: a JSON object whose string leaves may
/// name `{owner}`, `{repo}`, `{pr}` and `{session}`.
///
/// A leaf that is exactly `"{pr}"` becomes the NUMBER, since a tool's schema
/// types a pull request as one. `slug` is this clone's `(owner, repo)`, and is
/// only needed when the template names either.
///
/// `None` for a template that is not a JSON object, or that names `{owner}` or
/// `{repo}` where the clone has no slug to fill them with: guessing either would
/// send a call about some other repository.
#[must_use]
pub fn fill_arguments(
    template: &str,
    pr: u64,
    session: &str,
    slug: Option<&(String, String)>,
) -> Option<batten_facts::json::Value> {
    let parsed: batten_facts::json::Value = batten_facts::json::from_str(template).ok()?;
    if !parsed.is_object() {
        return None;
    }
    let words = Words {
        owner: slug.map(|(owner, _)| owner.as_str()),
        repo: slug.map(|(_, repo)| repo.as_str()),
        pr,
        session,
    };
    fill(parsed, words)
}

/// [`fill_arguments`]' walk over one value.
fn fill(value: batten_facts::json::Value, words: Words<'_>) -> Option<batten_facts::json::Value> {
    use batten_facts::json::Value;
    Some(match value {
        Value::String(text) if text == "{pr}" => Value::from(words.pr),
        Value::String(text) => {
            // `{owner}` and `{repo}` first: their values are held to a slug's
            // characters, so no later word can be spelled by them.
            let mut filled = text;
            for (name, part) in [("{owner}", words.owner), ("{repo}", words.repo)] {
                if filled.contains(name) {
                    filled = filled.replace(name, part?);
                }
            }
            Value::String(
                filled
                    .replace("{pr}", &words.pr.to_string())
                    .replace("{session}", words.session),
            )
        }
        Value::Array(items) => Value::Array(
            items
                .into_iter()
                .map(|item| fill(item, words))
                .collect::<Option<Vec<_>>>()?,
        ),
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(key, item)| Some((key, fill(item, words)?)))
                .collect::<Option<batten_facts::json::Map<_, _>>>()?,
        ),
        other => other,
    })
}

/// `owner` and `repo` from a slug, or `None` for a shape not to guess about.
fn owner_repo(slug: &str) -> Option<(String, String)> {
    let (owner, repo) = slug.trim().split_once('/')?;
    let tidy = |part: &str| {
        !part.is_empty()
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    };
    (tidy(owner) && tidy(repo)).then(|| (owner.to_owned(), repo.to_owned()))
}

/// The actor: ask the endpoint to unsubscribe, and attest an accepted call.
///
/// # Errors
///
/// Only an output channel that cannot be written. Every failure to establish an
/// input or to reach the endpoint is a `give_up` at exit `0`.
pub fn drop_subscription(
    cache: &crate::run_cache::ParseCache,
    answering: &crate::fetch::Answering,
    git_dir: &Path,
    host: &Host,
    pr: u64,
    out: &mut dyn Write,
) -> Result<ExitCode> {
    let Some(session) = session(cache, host) else {
        return give_up(out, pr, "no session on this host");
    };
    let Some(token_file) = host
        .token_env
        .as_deref()
        .and_then(|name| cache.env().var(name))
    else {
        return give_up(out, pr, "no credential file declared");
    };
    let Ok(token) = cache.files().source_text(Path::new(&token_file)) else {
        return give_up(out, pr, "the credential file will not read");
    };
    let token = token.trim_end();
    ask_endpoint(
        cache,
        git_dir,
        host,
        (&session, token),
        pr,
        // A CALL, NOT THE FN BY NAME: `crates/batten/tests/it/narrow_adoption.rs`
        // finds the network's callers by a text match on the qualified call,
        // which neither a bare reference nor an imported, unqualified call
        // would contain.
        (
            &|calls: &[crate::fetch::Call<'_>]| crate::fetch::spend(answering, calls),
            &|| {
                crate::race::repo_slug(cache, Path::new("."))
                    .as_deref()
                    .and_then(owner_repo)
            },
        ),
        out,
    )
}

/// The transport an unsubscribe is spent through: [`crate::fetch::spend`], in
/// every caller but the unit suite.
type Spend<'a> = &'a dyn Fn(&[crate::fetch::Call<'_>]) -> Result<Vec<crate::fetch::Response>>;

/// This clone's owner/repo, read only once an endpoint, tool and template are
/// declared.
type Slug<'a> = &'a dyn Fn() -> Option<(String, String)>;

/// [`drop_subscription`] once the session and its credential are in hand: ask
/// the endpoint through `spend`, and attest only an accepted answer. `slug` is
/// this clone's owner/repo, read as [`Slug`] says.
///
/// **THE SEAM THE ACCEPTANCE IS TESTED THROUGH.** Whether an answer is a drop
/// or a refusal is the endpoint's to say, and no hermetic fixture is that
/// endpoint; a transport handed in answers as either, and no clone is read.
fn ask_endpoint(
    cache: &crate::run_cache::ParseCache,
    git_dir: &Path,
    host: &Host,
    (session, token): (&str, &str),
    pr: u64,
    (spend, slug): (Spend<'_>, Slug<'_>),
    out: &mut dyn Write,
) -> Result<ExitCode> {
    let (Some(endpoint), Some(tool), Some(template)) = (
        host.endpoint.as_deref(),
        host.tool.as_deref(),
        host.arguments.as_deref(),
    ) else {
        return give_up(out, pr, "no endpoint, tool or arguments declared");
    };
    let Some(arguments) = fill_arguments(template, pr, session, slug().as_ref()) else {
        return give_up(
            out,
            pr,
            "the arguments will not fill: not a JSON object, or no owner/repo for this clone",
        );
    };
    let url = endpoint.replace("{session}", session);
    let document = batten_facts::json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": tool,
            "arguments": arguments,
        },
    });
    let Ok(bytes) = batten_facts::json::to_vec(&document) else {
        return give_up(out, pr, "the request will not render");
    };
    let headers = vec![
        ("authorization".to_owned(), format!("Bearer {token}")),
        ("content-type".to_owned(), "application/json".to_owned()),
        (
            "accept".to_owned(),
            "application/json, text/event-stream".to_owned(),
        ),
    ];
    let call = crate::fetch::Call {
        url: &url,
        headers: &headers,
        body: Some(bytes.as_slice()),
        patch: false,
        delete: false,
        direct: false,
        credentials: &[],
    };
    let Ok(answers) = spend(&[call]) else {
        return give_up(out, pr, "the endpoint could not be reached");
    };
    let Some(answer) = answers.first() else {
        return give_up(out, pr, "the endpoint returned no answer");
    };
    if !accepted(answer.status, &answer.body) {
        return give_up(out, pr, &format!("http {}", answer.status));
    }
    let Ok(digest) = mint(cache, git_dir, host, session, pr, &answer.body, "endpoint") else {
        return give_up(out, pr, "cannot write the receipt");
    };
    writeln!(
        out,
        "pr unsubscribed: recorded the drop of #{pr}'s webhook subscription via endpoint (answer {digest})"
    )?;
    Ok(ExitCode::Success)
}

/// Attest the agent's own tool answer.
///
/// # Errors
///
/// An internal error when the store cannot be written or a channel refuses.
pub fn record(
    cache: &crate::run_cache::ParseCache,
    git_dir: &Path,
    host: &Host,
    pr: u64,
    answer: &str,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    // Off harness this is a caller doing the right thing where there was nothing
    // to do: silent success, because a gate that scolds the honest case teaches
    // its own bypass.
    let Some(session) = session(cache, host) else {
        writeln!(
            out,
            "pr unsubscribed: no session on this host, so no subscription — nothing to record for #{pr}"
        )?;
        return Ok(ExitCode::Success);
    };
    // COULD NOT LOOK, never a refusal: an empty pipe is a caller that never
    // reached the tool.
    if answer.trim().is_empty() {
        writeln!(
            err,
            "batten: pr unsubscribed: stdin is empty; pipe the tool's answer for #{pr}"
        )?;
        return Ok(ExitCode::Internal);
    }
    // THE ANSWER MUST NAME THIS PULL REQUEST, which is what stops the honest
    // error this exists for: pasting the previous PR's answer on a branch name
    // the harness reuses for a whole engagement.
    if !names_pr(answer, pr) {
        writeln!(
            err,
            "batten: pr unsubscribed: that answer does not name #{pr}, so it is not evidence about this pull request"
        )?;
        return Ok(ExitCode::Usage);
    }
    let digest = mint(
        cache,
        git_dir,
        host,
        &session,
        pr,
        answer.as_bytes(),
        "agent",
    )?;
    writeln!(
        out,
        "pr unsubscribed: recorded the drop of #{pr}'s webhook subscription via agent (answer {digest})"
    )?;
    Ok(ExitCode::Success)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    /// A fresh in-memory filesystem the case owns: no receipt reaches disk.
    fn held_cache() -> crate::run_cache::ParseCache {
        crate::run_cache::ParseCache::off()
            .with_files(std::sync::Arc::new(crate::fsio::memory::Memory::new()))
    }

    /// Fails by: any one unsafe spelling admitted as a session id, which would
    /// put a receipt outside the store.
    #[test]
    fn a_session_id_is_exactly_one_path_component() {
        assert_eq!(safe_id(" s-1 "), Some(String::from("s-1")));
        for unsafe_id in ["", "  ", ".", "..", "a/b", "a\\b", "a\0b", "a b"] {
            assert_eq!(safe_id(unsafe_id), None, "{unsafe_id:?}");
        }
    }

    /// Fails by: a signed number parsed as a pull request.
    #[test]
    fn a_pull_request_is_digits_alone() {
        assert_eq!(pr_number("12").unwrap(), 12);
        assert!(pr_number("+12").is_err());
        assert!(pr_number("").is_err());
    }

    #[test]
    fn a_refused_or_errored_call_is_not_accepted() {
        assert!(accepted(200, br#"{"result":{"content":[]}}"#));
        assert!(!accepted(403, b"{}"));
        assert!(!accepted(200, b""));
        assert!(!accepted(200, br#"{"result":{"isError":true}}"#));
        assert!(!accepted(200, br#"{"result":{"isError": true}}"#));
    }

    #[test]
    fn an_answer_must_name_this_pr() {
        assert!(names_pr("No active subscription for o/r#489.", 489));
        assert!(!names_pr("No active subscription for o/r#490.", 489));
    }

    #[test]
    fn a_pull_request_is_a_number() {
        assert_eq!(pr_number("489").unwrap(), 489);
        assert!(pr_number("abc").is_err());
        assert!(pr_number("").is_err());
        assert!(Verb::parse("frob").is_err());
    }

    /// The session a receipt is keyed to is the RUN'S (CLOUD-2904 AU30): an id
    /// stated only on the run's environment is this host's session, and a run
    /// that unsets the variable has none whatever the host holds.
    /// Fails by: the session read from the process's environment.
    #[test]
    fn the_session_is_read_from_the_runs_environment() {
        let host = Host {
            session_env: "BATTEN_UNSUBSCRIBE_AU30_SESSION".to_owned(),
            family: "pr-unsubscribed".to_owned(),
            ..Host::default()
        };
        let stated = held_cache().with_host_env(
            batten_ambient::host::HostEnv::default()
                .set("BATTEN_UNSUBSCRIBE_AU30_SESSION", "cse_au30"),
        );
        assert_eq!(session(&stated, &host).as_deref(), Some("cse_au30"));
        let unset = held_cache().with_host_env(
            batten_ambient::host::HostEnv::default().unset("BATTEN_UNSUBSCRIBE_AU30_SESSION"),
        );
        assert_eq!(
            session(&unset, &host),
            None,
            "no session the run did not state"
        );
    }

    #[test]
    fn a_receipt_is_this_sessions_for_this_pr() {
        let cache = held_cache();
        let dir = std::path::PathBuf::from("/repo/.git");
        let host = Host {
            session_env: "BATTEN_UNSUBSCRIBE_UNIT_NEVER_SET".to_owned(),
            family: "pr-unsubscribed".to_owned(),
            ..Host::default()
        };
        let digest = mint(&cache, &dir, &host, "cse_a", 489, b"secret answer", "agent").unwrap();
        assert_eq!(digest.len(), 12);
        let stored = cache
            .files()
            .source_text(&dir.join("batten-receipts/pr-unsubscribed.cse_a.489"))
            .unwrap();
        assert!(stored.starts_with("pr 489\nsession cse_a\nvia agent\n"));
        assert!(!stored.contains("secret"), "never the answer");
        let present = |session, pr| {
            cache
                .files()
                .exists(&receipt_path(&dir, &host, session, pr))
        };
        assert!(present("cse_a", 489));
        assert!(!present("cse_b", 489));
        assert!(!present("cse_a", 490));
        // The session variable is unset here, so the reading has no session.
        assert_eq!(
            reading(&cache, &dir, &host, 489),
            "session\t-\npr\t489\nreceipt\tabsent\n"
        );
    }

    fn answering(body: &'static str) -> Vec<crate::fetch::Response> {
        vec![crate::fetch::Response {
            status: 200,
            body: body.as_bytes().to_vec(),
            headers: Vec::new(),
        }]
    }

    /// Fails by: an endpoint's refusal attested as a drop, or its acceptance
    /// given up on — the receipt must follow the answer, not the exchange.
    #[test]
    fn only_an_accepted_answer_is_attested() {
        let cache = held_cache();
        let host = Host {
            session_env: "BATTEN_UNSUBSCRIBE_UNIT_NEVER_SET".to_owned(),
            endpoint: Some("https://endpoint.invalid/{session}".to_owned()),
            tool: Some("unsubscribe".to_owned()),
            arguments: Some(r#"{"pullNumber":"{pr}"}"#.to_owned()),
            family: "pr-unsubscribed".to_owned(),
            ..Host::default()
        };
        let drops: Spend<'_> = &|_| Ok(answering(r#"{"result":{"content":[]}}"#));
        let refuses: Spend<'_> = &|_| Ok(answering(r#"{"result":{"isError":true}}"#));
        for (spend, recorded) in [(drops, true), (refuses, false)] {
            let dir = std::path::PathBuf::from(format!("/repo-{recorded}/.git"));
            let mut out = Vec::new();
            let code = ask_endpoint(
                &cache,
                &dir,
                &host,
                ("cse_a", "t0ken"),
                489,
                (spend, &|| None),
                &mut out,
            )
            .unwrap();
            assert_eq!(code, ExitCode::Success, "a drop never blocks");
            assert_eq!(
                cache
                    .files()
                    .exists(&receipt_path(&dir, &host, "cse_a", 489)),
                recorded,
                "{}",
                String::from_utf8_lossy(&out)
            );
        }
    }

    #[test]
    fn the_arguments_are_the_consumers_template_filled() {
        let slug = ("o".to_owned(), "r".to_owned());
        let filled = fill_arguments(
            r##"{"owner":"{owner}","repo":"{repo}","pullNumber":"{pr}","note":"#{pr} in {session}"}"##,
            489,
            "cse_a",
            Some(&slug),
        )
        .unwrap();
        assert_eq!(
            filled,
            batten_facts::json::json!({"owner":"o","repo":"r","pullNumber":489,"note":"#489 in cse_a"})
        );
        // A host with another shape names only what it needs, and needs no slug.
        assert_eq!(
            fill_arguments(r#"{"number":"{pr}"}"#, 7, "s", None).unwrap(),
            batten_facts::json::json!({"number": 7})
        );
        // Naming the owner with no slug to fill it is no call, never a guess.
        assert_eq!(fill_arguments(r#"{"owner":"{owner}"}"#, 7, "s", None), None);
        assert_eq!(fill_arguments("[1]", 7, "s", Some(&slug)), None);
        assert_eq!(fill_arguments("not json", 7, "s", Some(&slug)), None);
    }

    #[test]
    fn a_slug_is_owner_and_repo_or_nothing() {
        assert_eq!(owner_repo("o/r"), Some(("o".to_owned(), "r".to_owned())));
        assert_eq!(owner_repo("o/r/x"), None);
        assert_eq!(owner_repo("/r"), None);
        assert_eq!(owner_repo("o"), None);
    }
}
