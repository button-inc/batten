//! Declared forge reads, recorded for a module to decide over (CLOUD-843).
//!
//! # What this is, and the line it holds
//!
//! A `[[forge.query]]` row ([`crate::rest::Query`]) names a paginated REST read:
//! an endpoint template, where the rows sit in the body, a page size and budget,
//! an optional trailing time window, and the fields to keep. `batten record query
//! <id>` walks it through [`crate::forge::window_until`] over [`crate::rest::get`]
//! — the ETag-cached, `total_count`-checked walk that already existed for exactly
//! this — reduces each row to the declared fields, and writes the result as the
//! record family `<id>` through [`crate::record::store_named`], which is the
//! store `Fact::Records` projects onto `input.tree.records.<id>`.
//!
//! **It fetches, reduces and writes; it DECIDES NOTHING.** Whether a window is
//! healthy is the module that reads the family, in `policy/*.rego` or a preset.
//! The eleven shell bodies this facility exists to absorb each fused the three —
//! a `gh api --paginate`, a `jq` projection and a threshold in one string — which
//! is why none of their decisions could be tested apart from a network.
//!
//! # Mechanism only, and the consumer's facts stay the consumer's
//!
//! Nothing here names an endpoint, a workflow, a field or a window: every one of
//! those is a row in the consumer's `batten.toml` (non-negotiable rule 1). What
//! the engine owns is the grammar of a row, the walk, the clock, and the record's
//! shape.
//!
//! # The record's shape
//!
//! One `row<TAB><json>` line per kept row — the declared fields and nothing else,
//! as a compact JSON object, so a value holding a tab or a newline cannot tear a
//! line — then ONE closing line:
//!
//! ```text
//! window<TAB>state=whole<TAB>read=<n><TAB>kept=<n>[<TAB>since=<rfc3339>]
//! window<TAB>state=truncated<TAB>read=<n><TAB>kept=<n><TAB>total=<n|-><TAB>pages=<n>[<TAB>since=<rfc3339>]
//! ```
//!
//! The closing line is last on `timeout-drift`'s reasoning: a record present
//! without exactly one of it is torn, and a module can say so. `kept` restates
//! the row count for the same reason.
//!
//! # Three answers, kept apart
//!
//! * **whole** — the walk reached the end of the collection, or of the declared
//!   window on a collection the consumer says is ordered.
//! * **truncated** — the page budget ran out first. The PREFIX is recorded with
//!   the state saying so, because deciding what a partial window means is the
//!   module's job and a producer that discarded the prefix would leave it
//!   nothing to decide over. The exit is still 0: the record is the answer.
//! * **could not look** — no remote to name the repository, no clock, a forge
//!   that refused or answered something unparseable, or a row with no readable
//!   instant in its declared `since` field. The record is REMOVED rather than
//!   left, because a module cannot tell a stale window from a fresh one (the
//!   clock is not on its surface), and the verb exits 3 with a pointer.
//!
//! # Pointer-only
//!
//! A refusal names the query, an endpoint template, a placeholder, a status or a
//! row NUMBER — never a byte of a response body (rule 4). The rows themselves go
//! only into the store, reduced to what the consumer declared.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

use anyhow::Result;

#[cfg(test)]
use crate::config_check::forge_query::MAX_PER_PAGE;
use crate::config_check::forge_query::Piece;
use crate::config_check::forge_query::RESERVED;
#[cfg(test)]
use crate::config_check::forge_query::is_name;
use crate::config_check::forge_query::pieces;
use crate::config_check::forge_query::placeholders;
use crate::config_check::forge_query::segments;
#[cfg(test)]
use crate::config_check::forge_query::validate;
#[cfg(test)]
use crate::config_check::forge_query::validate_endpoint;
use crate::error::UsageError;
use crate::exit::ExitCode;
use crate::forge::{self, Shape, Transport, Window};
use crate::rest::Query;

// THE PRODUCER'S OWN DISCRIMINATION (CLOUD-843), each over the compiled binary so
// the mutation has to survive the whole path a consumer depends on: the row
// loads, the walk runs against the fixture forge, the record lands, and a module
// decides over it. Each row restores one failure the header names.

/// The leaf this module answers for, as a refusal names it.
const VERB: &str = "record query";

// --- the row grammar ------------------------------------------------------------

// --- binding --------------------------------------------------------------------

/// Percent-encode everything but RFC 3986's unreserved characters.
///
/// Applied to every BOUND value and to every parameter, so a branch name with a
/// slash, an instant with colons or an operator like `>=` reaches the forge as
/// one parameter value rather than as syntax the URI parser rejects or splits.
///
/// `pub(crate)` since `ci_signal`'s producers bind a caller's instant into a
/// query parameter: a second encoder would be a second answer to which bytes
/// survive a URL.
pub(crate) fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            use std::fmt::Write as _;
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// How much of a rendered template is percent-encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Encoding {
    /// Only the bound values: a PATH, whose literal text `validate_endpoint`
    /// already held to a path's safe characters, and whose `/` separators must
    /// survive as separators.
    Values,
    /// The whole rendered value: a query PARAMETER, whose literal text may carry
    /// an operator like `>=` that the URI parser rejects unencoded.
    Whole,
}

// The unit tier's own row: a parameter's LITERAL text left unencoded is the
// defect this split was written to close, and only a template carrying an
// operator can see it.
/// Render one template with its placeholders bound, encoded as `encoding` says.
fn render(
    template: &str,
    values: &BTreeMap<&str, String>,
    encoding: Encoding,
) -> std::result::Result<String, String> {
    let mut out = String::new();
    for piece in pieces(template)? {
        match piece {
            Piece::Literal(text) => out.push_str(text),
            Piece::Name(name) => {
                let Some(value) = values.get(name) else {
                    return Err(format!(
                        "names `{{{name}}}`, and nothing bound it — pass `--input {name}=<value>`"
                    ));
                };
                match encoding {
                    Encoding::Values => out.push_str(&encode(value)),
                    Encoding::Whole => out.push_str(value),
                }
            }
        }
    }
    Ok(match encoding {
        Encoding::Values => out,
        Encoding::Whole => encode(&out),
    })
}

/// A row's request, bound: the API-relative path and the encoded parameters,
/// `per_page` included.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Request {
    /// The endpoint, placeholders bound.
    path: String,
    /// The query-string parameters, keys and values encoded, `per_page` last.
    params: Vec<(String, String)>,
}

/// What a producer run concluded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Produced {
    /// The record body to write: the reduced rows and the closing line.
    Recorded(String),
    /// The forge, the remote or the clock could not be asked. A POINTER — an
    /// endpoint, a status, a row number — never a body.
    CouldNotLook(String),
}

/// Why a run did not produce a record: the caller's fault or the world's.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Refusal {
    /// The invocation cannot run as written → exit 1.
    Usage(String),
    /// The invocation is fine and the world did not answer → exit 3.
    CouldNotLook(String),
}

/// Bind a row's templates to the caller's inputs, the remote's slug and the
/// window's cut-off.
fn bind(
    query: &Query,
    inputs: &BTreeMap<String, String>,
    slug: Option<&str>,
    since: Option<&str>,
) -> std::result::Result<Request, Refusal> {
    let named = placeholders(query);
    let mut values: BTreeMap<&str, String> = BTreeMap::new();
    for (key, value) in inputs {
        if RESERVED.contains(&key.as_str()) {
            return Err(Refusal::Usage(format!(
                "`--input {key}` is bound by the engine — `owner`/`repo` from the forge remote, \
                 `since` from the declared window — and cannot be supplied"
            )));
        }
        // A KEY NOBODY READS IS A USAGE ERROR, `record derive`'s rule: a caller
        // who misspelled one would otherwise get a clean record of a read that
        // ran on something else.
        if !named.contains(key.as_str()) {
            return Err(Refusal::Usage(format!(
                "query `{}` names no placeholder `{{{key}}}`",
                query.id
            )));
        }
        values.insert(key.as_str(), value.clone());
    }
    if named.contains("owner") || named.contains("repo") {
        // COULD NOT LOOK, not a usage error: the invocation is right and the
        // checkout names no repository this can derive a slug from.
        let Some((owner, repo)) = slug.and_then(|slug| slug.split_once('/')) else {
            return Err(Refusal::CouldNotLook(String::from(
                "no forge remote names the repository `{owner}/{repo}` is about",
            )));
        };
        values.insert("owner", owner.to_owned());
        values.insert("repo", repo.to_owned());
    }
    if let Some(since) = since {
        values.insert("since", since.to_owned());
    }
    let path = render(&query.endpoint, &values, Encoding::Values)
        .map_err(|why| Refusal::Usage(format!("`endpoint` {why}")))?;
    let mut params = Vec::with_capacity(query.params.len() + 1);
    for (key, template) in &query.params {
        let value = render(template, &values, Encoding::Whole)
            .map_err(|why| Refusal::Usage(format!("`params.{key}` {why}")))?;
        params.push((encode(key), value));
    }
    params.push((String::from("per_page"), query.per_page.to_string()));
    Ok(Request { path, params })
}

// --- the reduction ----------------------------------------------------------------

/// One field path's value in a row, or `None` where the path leads nowhere.
///
/// A numeric segment indexes an array; any other segment reads an object key.
fn field<'a>(
    row: &'a batten_facts::json::Value,
    path: &str,
) -> Option<&'a batten_facts::json::Value> {
    let mut at = row;
    for segment in segments(path)? {
        at = match at {
            batten_facts::json::Value::Object(map) => map.get(segment)?,
            batten_facts::json::Value::Array(items) => items.get(segment.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(at)
}

/// A row reduced to the declared fields, each path a key, `null` where it led
/// nowhere — so every recorded row has every key.
fn reduce(row: &batten_facts::json::Value, select: &[String]) -> batten_facts::json::Value {
    let mut kept = batten_facts::json::Map::new();
    for path in select {
        kept.insert(
            path.clone(),
            field(row, path)
                .cloned()
                .unwrap_or(batten_facts::json::Value::Null),
        );
    }
    batten_facts::json::Value::Object(kept)
}

/// The instant a row carries in its declared `since` field, in epoch seconds.
fn dated(row: &batten_facts::json::Value, path: &str) -> Option<i64> {
    field(row, path)
        .and_then(batten_facts::json::Value::as_str)
        .and_then(crate::landed::second_of)
}

/// Seconds in a UTC day, which is what makes a civil-day count a division.
const DAY: i64 = 86_400;

/// One declared span over a row, or `null` where an instant it reads is absent.
///
/// `null` rather than a refusal, and the asymmetry with `since` is deliberate: a
/// `since` field decides which rows are KEPT, so an undated row there would be
/// silently dropped, while a span is a recorded value a module reads and can see
/// is missing.
fn measured(
    row: &batten_facts::json::Value,
    span: &crate::rest::Span,
    now: i64,
) -> batten_facts::json::Value {
    let Some(from) = dated(row, &span.from) else {
        return batten_facts::json::Value::Null;
    };
    let to = match &span.to {
        Some(path) => dated(row, path),
        None => Some(now),
    };
    let Some(to) = to else {
        return batten_facts::json::Value::Null;
    };
    let value = match span.unit {
        crate::rest::SpanUnit::Seconds => to.saturating_sub(from),
        crate::rest::SpanUnit::Days => to.div_euclid(DAY) - from.div_euclid(DAY),
    };
    batten_facts::json::Value::from(value)
}

/// A row reduced to what its query declares: the selected fields, each span,
/// and — for a fan-out member — the value the member was bound to.
fn reduced(
    query: &Query,
    row: &batten_facts::json::Value,
    now: i64,
    tag: Option<(&str, &batten_facts::json::Value)>,
) -> batten_facts::json::Value {
    let mut kept = reduce(row, &query.select);
    if let batten_facts::json::Value::Object(map) = &mut kept {
        for span in &query.span {
            map.insert(span.name.clone(), measured(row, span, now));
        }
        if let Some((key, value)) = tag {
            map.insert(key.to_owned(), value.clone());
        }
    }
    kept
}

/// A walk's recorded rows and the fields its closing line reports.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Composed {
    /// The `row<TAB><json>` lines, each newline-terminated.
    lines: String,
    /// `whole` or `truncated`.
    state: &'static str,
    /// Rows the walk read.
    read: usize,
    /// Rows the window kept.
    kept: usize,
    /// The truncation fields, `<TAB>total=…<TAB>pages=…`, or nothing.
    tail: String,
}

/// The whole record for one walk: its rows, then the one closing line.
fn closed(composed: &Composed, cutoff: Option<&str>) -> String {
    let since = cutoff.map_or_else(String::new, |text| format!("\tsince={text}"));
    format!(
        "{}window\tstate={}\tread={}\tkept={}{}{since}\n",
        composed.lines, composed.state, composed.read, composed.kept, composed.tail
    )
}

/// Compose the record body from a walk's answer.
fn compose(
    query: &Query,
    window: Window,
    cutoff: Option<(i64, &str)>,
    now: i64,
    tag: Option<(&str, &batten_facts::json::Value)>,
) -> std::result::Result<Composed, Refusal> {
    let (state, rows, tail) = match window {
        Window::Whole(rows) => ("whole", rows, String::new()),
        Window::Truncated {
            rows, total, pages, ..
        } => (
            "truncated",
            rows,
            format!(
                "\ttotal={}\tpages={pages}",
                total.map_or_else(|| String::from("-"), |count| count.to_string())
            ),
        ),
        Window::CouldNotLook { endpoint, status } => {
            return Err(Refusal::CouldNotLook(format!(
                "the forge did not answer for {endpoint} (status {})",
                status.map_or_else(|| String::from("none"), |code| code.to_string())
            )));
        }
    };
    let mut body = String::new();
    let mut kept = 0_usize;
    for (index, row) in rows.iter().enumerate() {
        if let (Some((cutoff, _)), Some(since)) = (cutoff, &query.since) {
            // AN UNDATED ROW IS COULD-NOT-LOOK, never "outside the window". A
            // misspelled `since.field` would otherwise drop every row and record
            // an empty window over a collection that was full — the vacuous pass
            // CLOUD-251 names, arriving from the declaration side.
            //
            // A PRESENT `null` is the one exception (CLOUD-2565): the field is
            // spelled right and the row is not dated YET — a draft release's
            // `published_at` — so it is outside the window, never a lost
            // reading. Unconditional rather than a `since` key, because the
            // pinned engine must still load this config, and an absent field
            // keeps CLOUD-251's refusal.
            if field(row, &since.field).is_some_and(batten_facts::json::Value::is_null) {
                continue;
            }
            let Some(at) = dated(row, &since.field) else {
                return Err(Refusal::CouldNotLook(format!(
                    "row {} carries no RFC 3339 instant at `{}`",
                    index + 1,
                    since.field
                )));
            };
            if at < cutoff {
                continue;
            }
        }
        body.push_str("row\t");
        body.push_str(&reduced(query, row, now, tag).to_string());
        body.push('\n');
        kept += 1;
    }
    Ok(Composed {
        lines: body,
        state,
        read: rows.len(),
        kept,
        tail,
    })
}

/// A walk's answer: its rows and the cut-off it measured back to, or the
/// could-not-look pointer.
type Walked = std::result::Result<(Composed, Option<String>), String>;

/// One member's walk: bound, fetched, reduced — its rows and its window's end.
///
/// The outer `Result` is the caller's fault (a usage refusal); the inner one is
/// the world's, carrying the could-not-look pointer.
fn walk(
    query: &Query,
    inputs: &BTreeMap<String, String>,
    slug: Option<&str>,
    now: u64,
    (files, git_dir): (&dyn crate::fsio::files::Files, &Path),
    fetch: Transport<'_>,
    tag: Option<(&str, &batten_facts::json::Value)>,
) -> Result<Walked> {
    let refused = |refusal: Refusal| -> Result<Walked> {
        match refusal {
            Refusal::Usage(why) => Err(UsageError::raise(format!("{VERB} {}: {why}", query.id))),
            Refusal::CouldNotLook(why) => Ok(Err(why)),
        }
    };
    // A SPAN MEASURED TO NOW NEEDS A NOW, for the `since` arm's reason below.
    if now == 0 && query.span.iter().any(|span| span.to.is_none()) {
        return Ok(Err(String::from(
            "the clock did not read, so a span measured to now has no end",
        )));
    }
    let cutoff = match &query.since {
        None => None,
        // A CLOCK THAT DID NOT READ IS NOT AN INSTANT, `rest::backoff_of`'s rule:
        // `unix_seconds` answers 0 on failure, and a window measured back from the
        // epoch would keep nothing and record that as the reading.
        Some(_) if now == 0 => {
            return Ok(Err(String::from(
                "the clock did not read, so the window has no end to measure back from",
            )));
        }
        Some(since) => {
            let back = i64::try_from(since.seconds).unwrap_or(i64::MAX);
            let cutoff = i64::try_from(now).unwrap_or(i64::MAX).saturating_sub(back);
            let text = crate::clock::rfc3339_utc(u64::try_from(cutoff).unwrap_or(0));
            Some((cutoff, text))
        }
    };
    let request = match bind(
        query,
        inputs,
        slug,
        cutoff.as_ref().map(|(_, text)| text.as_str()),
    ) {
        Ok(request) => request,
        Err(refusal) => return refused(refusal),
    };
    let shape = match &query.rows {
        Some(key) => Shape::Wrapped(key),
        None => Shape::Bare,
    };
    let params: Vec<(&str, &str)> = request
        .params
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    // THE STOP IS THE CONSUMER'S ORDER CLAIM, passed only where it was made. An
    // undated row never stops the walk: the reduction below refuses it, and a
    // stop on it would end the walk at the very row that is could-not-look.
    let stop_at = match (&query.since, &cutoff) {
        (Some(since), Some((cutoff, _))) if since.stop => Some((since.field.as_str(), *cutoff)),
        _ => None,
    };
    let stop = move |row: &batten_facts::json::Value| {
        stop_at.is_some_and(|(path, cutoff)| dated(row, path).is_some_and(|at| at < cutoff))
    };
    let window = forge::window_until(
        (files, git_dir),
        &request.path,
        &params,
        shape,
        query.max_pages,
        stop_at.is_some().then_some(&stop as forge::Stop<'_>),
        fetch,
    );
    let clock = i64::try_from(now).unwrap_or(i64::MAX);
    let answer = compose(
        query,
        window,
        cutoff.as_ref().map(|(at, text)| (*at, text.as_str())),
        clock,
        tag,
    );
    match answer {
        Ok(composed) => Ok(Ok((composed, cutoff.map(|(_, text)| text)))),
        Err(refusal) => refused(refusal),
    }
}

/// Run one declared query over a transport: bind, walk, reduce, compose.
///
/// Everything a run needs is an argument — the slug, the instant, the git
/// directory, the transport — so the whole of it is testable without a
/// network, a clock or a remote, and [`run`] is this with the live ones bound.
///
/// # Errors
///
/// A [`UsageError`] when the invocation cannot run as written: an input the row
/// names no placeholder for, a reserved one, or a placeholder nothing bound.
pub fn produce(
    files: &dyn crate::fsio::files::Files,
    query: &Query,
    inputs: &BTreeMap<String, String>,
    slug: Option<&str>,
    now: u64,
    git_dir: &Path,
    fetch: Transport<'_>,
) -> Result<Produced> {
    Ok(
        match walk(query, inputs, slug, now, (files, git_dir), fetch, None)? {
            Ok((composed, since)) => Produced::Recorded(closed(&composed, since.as_deref())),
            Err(why) => Produced::CouldNotLook(why),
        },
    )
}

/// A member's value as a placeholder binds it: a string as written, anything
/// else as its JSON text (an id is a number on the wire).
fn bound_text(value: &batten_facts::json::Value) -> String {
    match value {
        batten_facts::json::Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// Run a fan-out row once per member and record every member's rows as one
/// family (CLOUD-843).
///
/// Each kept row carries the member it was walked for under `each.input`, so a
/// module can join it back to the source family. The closing line sums the
/// members' reads and keeps, and names how many members there were and how many
/// of their walks ran out of budget:
///
/// ```text
/// window<TAB>state=whole|truncated<TAB>read=<n><TAB>kept=<n><TAB>members=<n><TAB>truncated=<n>[<TAB>since=<rfc3339>]
/// ```
///
/// **One member that could not be looked at makes the whole family
/// could-not-look**, never a family with that member missing: a module reading
/// the record cannot tell an absent member from one with no rows.
///
/// # Errors
///
/// As [`produce`], and a [`UsageError`] when an `--input` names the placeholder
/// the fan-out binds per member.
pub fn produce_each(
    (files, query): (&dyn crate::fsio::files::Files, &Query),
    inputs: &BTreeMap<String, String>,
    members: &[batten_facts::json::Value],
    slug: Option<&str>,
    now: u64,
    git_dir: &Path,
    fetch: Transport<'_>,
) -> Result<Produced> {
    let Some(each) = &query.each else {
        return produce(files, query, inputs, slug, now, git_dir, fetch);
    };
    if inputs.contains_key(&each.input) {
        return Err(UsageError::raise(format!(
            "{VERB} {}: `--input {}` is bound per member by `each`, and cannot be supplied",
            query.id, each.input
        )));
    }
    let mut lines = String::new();
    let (mut read, mut kept, mut truncated) = (0_usize, 0_usize, 0_usize);
    let mut since: Option<String> = None;
    for (index, member) in members.iter().enumerate() {
        let mut bound = inputs.clone();
        bound.insert(each.input.clone(), bound_text(member));
        let tag = Some((each.input.as_str(), member));
        match walk(query, &bound, slug, now, (files, git_dir), fetch, tag)? {
            Ok((composed, cutoff)) => {
                lines.push_str(&composed.lines);
                read += composed.read;
                kept += composed.kept;
                if composed.state != "whole" {
                    truncated += 1;
                }
                since = since.or(cutoff);
            }
            // THE MEMBER'S NUMBER, never its value: a member is a forge-supplied
            // token, and a pointer names where to look rather than what was there.
            Err(why) => {
                return Ok(Produced::CouldNotLook(format!(
                    "member {} of {}: {why}",
                    index + 1,
                    members.len()
                )));
            }
        }
    }
    let state = if truncated == 0 { "whole" } else { "truncated" };
    let since = since.map_or_else(String::new, |text| format!("\tsince={text}"));
    let count = members.len();
    Ok(Produced::Recorded(format!(
        "{lines}window\tstate={state}\tread={read}\tkept={kept}\tmembers={count}\ttruncated={truncated}{since}\n"
    )))
}

/// The distinct values at `field_path` across a recorded family's rows, in the
/// order the family recorded them.
///
/// `field_path` is a KEY of the recorded row — one of the source's `select`
/// paths, which the reduction writes flat — so it is a single lookup and never a
/// walk; [`validate`] has already refused a path the source did not select.
///
/// # Errors
///
/// A could-not-look pointer when the body is torn — not exactly one closing
/// line — or a row is unparseable or carries nothing at `field_path`. A member
/// that silently dropped out would shrink the fan-out without the record saying
/// so.
fn members_of(
    body: &str,
    field_path: &str,
) -> std::result::Result<Vec<batten_facts::json::Value>, String> {
    let closes = body
        .lines()
        .filter(|line| line.starts_with("window\t"))
        .count();
    if closes != 1 {
        return Err(String::from(
            "the source record is torn: it does not carry exactly one closing `window` line",
        ));
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut members = Vec::new();
    for (index, line) in body.lines().enumerate() {
        let Some(json) = line.strip_prefix("row\t") else {
            continue;
        };
        let Some(value) = batten_facts::json::from_str::<batten_facts::json::Value>(json)
            .ok()
            .and_then(|row| row.get(field_path).cloned())
            .filter(|value| value.is_string() || value.is_number())
        else {
            return Err(format!(
                "the source record's line {} carries no value at `{field_path}`",
                index + 1
            ));
        };
        if seen.insert(value.to_string()) {
            members.push(value);
        }
    }
    Ok(members)
}

/// `batten record query <id>`: run a declared query and write its family.
///
/// # Errors
///
/// A [`UsageError`] when no `[[forge.query]]` row declares `id`, when an input
/// is malformed or unread, or when the checkout has no branch to key the record
/// on. An internal error when the store cannot be written. Could-not-look is not
/// an error: it removes any stale record, names what could not be asked on
/// `err`, and answers [`ExitCode::Internal`].
pub fn run(
    cache: &crate::run_cache::ParseCache,
    fixture: &crate::rest::RunForge,
    id: &str,
    inputs: &[String],
    overrides: &crate::resolve::Overrides,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    let config = crate::resolve::committed(cache, cache.cwd(), overrides)?;
    let Some(query) = config
        .forge()
        .as_ref()
        .and_then(|forge| forge.query.iter().find(|query| query.id == id))
    else {
        return Err(UsageError::raise(format!(
            "{VERB}: no `[[forge.query]]` row declares the id `{id}`"
        )));
    };
    let inputs = crate::record::inputs_of(VERB, inputs)?;
    let root = cache.cwd();
    let git_dir = crate::git::store_git_dir(&cache.env(), root)?;
    let files = cache.files();
    let slug = crate::race::repo_slug(cache, root);
    let transport = |path: &str, etag: Option<&str>| crate::rest::get(fixture, path, etag);
    let produced = match &query.each {
        None => produce(
            files,
            query,
            &inputs,
            slug.as_deref(),
            cache.clock().unix_seconds(),
            &git_dir,
            &transport,
        )?,
        // THE SOURCE IS READ FROM THE STORE, never re-walked: the members are
        // what the source family RECORDED, which is also what a module joining
        // the two reads, so the fan-out and the join cannot disagree.
        Some(each) => {
            match crate::record::load_named(
                cache.cwd(),
                &cache.env(),
                cache.stores(),
                cache.files(),
                VERB,
                &each.query,
            )? {
                None => Produced::CouldNotLook(format!(
                    "the source family `{}` is not recorded; run `record query {}` first",
                    each.query, each.query
                )),
                Some(body) => match members_of(&body, &each.field) {
                    Err(why) => Produced::CouldNotLook(why),
                    Ok(members) => produce_each(
                        (files, query),
                        &inputs,
                        &members,
                        slug.as_deref(),
                        cache.clock().unix_seconds(),
                        &git_dir,
                        &transport,
                    )?,
                },
            }
        }
    };
    match produced {
        Produced::Recorded(body) => {
            crate::record::store_named(
                cache.cwd(),
                &cache.env(),
                cache.stores(),
                cache.files(),
                VERB,
                &query.id,
                &body,
            )?;
            Ok(ExitCode::Success)
        }
        Produced::CouldNotLook(why) => {
            crate::record::clear_named(
                cache.cwd(),
                &cache.env(),
                cache.stores(),
                cache.files(),
                VERB,
                &query.id,
            )?;
            writeln!(err, "batten: {VERB} {}: could not look: {why}", query.id)?;
            Ok(ExitCode::Internal)
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    #[cfg(test)]
    use crate::rest::{Answer, Since};

    fn query(endpoint: &str) -> Query {
        Query {
            id: String::from("runs"),
            endpoint: endpoint.to_owned(),
            rows: Some(String::from("workflow_runs")),
            params: BTreeMap::new(),
            per_page: 2,
            max_pages: 3,
            since: None,
            select: vec![String::from("id"), String::from("conclusion")],
            each: None,
            span: Vec::new(),
        }
    }

    /// A fan-out row over `runs`' ids, measuring each job's duration.
    fn jobs() -> Query {
        Query {
            id: String::from("jobs"),
            rows: Some(String::from("jobs")),
            select: vec![String::from("name")],
            each: Some(crate::rest::Each {
                query: String::from("runs"),
                field: String::from("id"),
                input: String::from("run"),
            }),
            span: vec![crate::rest::Span {
                name: String::from("seconds"),
                from: String::from("started_at"),
                to: Some(String::from("completed_at")),
                unit: crate::rest::SpanUnit::Seconds,
            }],
            ..query("repos/{owner}/{repo}/actions/runs/{run}/jobs")
        }
    }

    // THE FAN-OUT'S OWN DISCRIMINATION (CLOUD-843). Two members, each walked
    // against its own bound path; every row carries the member it came from and
    // the span it declared, and the closing line counts the members.
    #[test]
    fn a_fan_out_walks_each_recorded_member_and_tags_its_rows() {
        let files = crate::fsio::memory::Memory::new();
        let git = files.scratch("each");
        let asked = std::cell::RefCell::new(Vec::new());
        let pages = [
            r#"{"total_count": 1, "jobs": [{"name": "build", "started_at": "2026-08-29T10:00:00Z", "completed_at": "2026-08-29T10:02:00Z"}]}"#,
            r#"{"total_count": 1, "jobs": [{"name": "dist (x86)", "started_at": "2026-08-29T10:00:00Z"}]}"#,
        ];
        let members = [batten_facts::json::json!(7), batten_facts::json::json!(9)];
        let body = recorded(
            produce_each(
                (&files, &jobs()),
                &BTreeMap::new(),
                &members,
                Some("o/r"),
                1_788_000_000,
                &git,
                &served(&pages, &asked),
            )
            .unwrap(),
        );
        assert_eq!(
            body,
            "row\t{\"name\":\"build\",\"run\":7,\"seconds\":120}\n\
             row\t{\"name\":\"dist (x86)\",\"run\":9,\"seconds\":null}\n\
             window\tstate=whole\tread=2\tkept=2\tmembers=2\ttruncated=0\n"
        );
        assert_eq!(
            asked.borrow().clone(),
            vec![
                String::from("repos/o/r/actions/runs/7/jobs?page=1&per_page=2"),
                String::from("repos/o/r/actions/runs/9/jobs?page=1&per_page=2"),
            ]
        );
        // The member is the engine's to bind, never the caller's.
        let supplied = BTreeMap::from([(String::from("run"), String::from("1"))]);
        assert!(
            produce_each(
                (&files, &jobs()),
                &supplied,
                &members,
                Some("o/r"),
                1_788_000_000,
                &git,
                &served(&pages, &asked),
            )
            .is_err()
        );
    }

    #[test]
    fn an_age_counts_utc_calendar_days_back_from_the_clock() {
        // 1_788_000_000 is 2026-08-29T10:40:00Z. A commit at 23:59 two days
        // earlier is two civil days old, though it is under 59 hours.
        let span = crate::rest::Span {
            name: String::from("age"),
            from: String::from("at"),
            to: None,
            unit: crate::rest::SpanUnit::Days,
        };
        let row = batten_facts::json::json!({"at": "2026-08-27T23:59:00Z"});
        assert_eq!(
            measured(&row, &span, 1_788_000_000),
            batten_facts::json::json!(2)
        );
        let undated = batten_facts::json::json!({"at": "yesterday"});
        assert_eq!(
            measured(&undated, &span, 1_788_000_000),
            batten_facts::json::Value::Null
        );
    }

    #[test]
    fn a_torn_or_memberless_source_is_could_not_look_and_members_are_distinct() {
        assert!(members_of("row\t{\"id\":1}\n", "id").is_err(), "no close");
        assert!(
            members_of("row\t{\"x\":1}\nwindow\tstate=whole\n", "id").is_err(),
            "a row with no member"
        );
        assert_eq!(
            members_of(
                "row\t{\"id\":1}\nrow\t{\"id\":2}\nrow\t{\"id\":1}\nwindow\tstate=whole\n",
                "id"
            )
            .unwrap(),
            vec![batten_facts::json::json!(1), batten_facts::json::json!(2)]
        );
    }

    #[test]
    fn a_fan_out_or_span_that_could_never_run_is_refused_at_load() {
        let families = [family("runs"), family("jobs")];
        let runs = query("repos/{owner}/{repo}/actions/runs");
        assert!(validate(&[runs.clone(), jobs()], &families).is_ok());
        let refused = |row: Query| {
            assert!(validate(&[runs.clone(), row], &families).is_err());
        };
        // A source nobody declares, a self-reference, and a binding no template reads.
        let mut row = jobs();
        row.each = row.each.map(|each| crate::rest::Each {
            query: String::from("missing"),
            ..each
        });
        refused(row);
        let mut row = jobs();
        row.each = row.each.map(|each| crate::rest::Each {
            query: String::from("jobs"),
            ..each
        });
        refused(row);
        let mut row = jobs();
        row.each = row.each.map(|each| crate::rest::Each {
            input: String::from("unread"),
            ..each
        });
        refused(row);
        // A member field the source never selected, so no row it records carries
        // the key — refused at load rather than read as could-not-look per run.
        let mut row = jobs();
        row.each = row.each.map(|each| crate::rest::Each {
            field: String::from("run_id"),
            ..each
        });
        refused(row);
        // A span colliding with a selected key.
        let mut row = jobs();
        row.span[0].name = String::from("name");
        refused(row);
    }

    fn family(name: &str) -> crate::config_model::RecordDeclared {
        crate::config_model::RecordDeclared {
            record: name.to_owned(),
            writer: format!("batten record query {name}"),
        }
    }

    fn page(body: &str) -> Answer {
        Answer {
            status: 200,
            etag: None,
            poll_floor: None,
            backoff: None,
            body: body.to_owned(),
            headers: BTreeMap::new(),
        }
    }

    /// Serve `pages` in order, recording each request path.
    fn served<'a>(
        pages: &'a [&'a str],
        asked: &'a std::cell::RefCell<Vec<String>>,
    ) -> impl Fn(&str, Option<&str>) -> Option<Answer> + 'a {
        move |path, _| {
            let mut asked = asked.borrow_mut();
            let body = pages.get(asked.len())?;
            asked.push(path.to_owned());
            Some(page(body))
        }
    }

    fn recorded(produced: Produced) -> String {
        match produced {
            Produced::Recorded(body) => body,
            other @ Produced::CouldNotLook(_) => panic!("expected a record, got {other:?}"),
        }
    }

    #[test]
    fn a_template_splits_into_literals_and_names_and_refuses_a_broken_brace() {
        assert_eq!(
            pieces("repos/{owner}/{repo}/runs").unwrap(),
            vec![
                Piece::Literal("repos/"),
                Piece::Name("owner"),
                Piece::Literal("/"),
                Piece::Name("repo"),
                Piece::Literal("/runs"),
            ]
        );
        for broken in ["repos/{owner", "repos/owner}", "repos/{}/x", "repos/{a b}"] {
            assert!(pieces(broken).is_err(), "{broken:?} is not a template");
        }
    }

    #[test]
    fn a_well_formed_row_with_a_declared_family_validates() {
        // THE ANTI-VACUITY HALF: every refusal below would also pass over a
        // validator that refused everything.
        assert!(
            validate(
                &[query("repos/{owner}/{repo}/actions/runs")],
                &[family("runs")]
            )
            .is_ok()
        );
    }

    #[test]
    fn a_row_that_could_never_run_as_written_is_refused_at_load() {
        let families = [family("runs")];
        let refused = |row: Query| {
            let err = validate(&[row], &families).unwrap_err();
            assert!(err.downcast_ref::<UsageError>().is_some(), "{err}");
        };
        refused(query("/repos/{owner}/{repo}/runs"));
        refused(query("repos/{owner}/{repo}/runs?status=done"));
        refused(query("repos/{owner/runs"));
        refused(Query {
            per_page: 0,
            ..query("repos/x")
        });
        refused(Query {
            per_page: MAX_PER_PAGE + 1,
            ..query("repos/x")
        });
        refused(Query {
            max_pages: 0,
            ..query("repos/x")
        });
        refused(Query {
            select: Vec::new(),
            ..query("repos/x")
        });
        refused(Query {
            select: vec![String::from("a..b")],
            ..query("repos/x")
        });
        refused(Query {
            select: vec![String::from("id"), String::from("id")],
            ..query("repos/x")
        });
        refused(Query {
            rows: Some(String::new()),
            ..query("repos/x")
        });
        refused(Query {
            params: BTreeMap::from([(String::from("page"), String::from("2"))]),
            ..query("repos/x")
        });
        refused(Query {
            params: BTreeMap::from([(String::from("created"), String::from(">={since}"))]),
            ..query("repos/x")
        });
        refused(Query {
            since: Some(Since {
                field: String::from("created_at"),
                seconds: 0,
                stop: false,
            }),
            ..query("repos/x")
        });
        refused(Query {
            id: String::from("../escape"),
            ..query("repos/x")
        });
        // Twice, and a family nobody declares.
        assert!(validate(&[query("repos/x"), query("repos/y")], &families).is_err());
        assert!(validate(&[query("repos/x")], &[family("other")]).is_err());
    }

    #[test]
    fn binding_resolves_the_slug_the_inputs_and_encodes_every_value() {
        let row = Query {
            params: BTreeMap::from([
                (String::from("branch"), String::from("{branch}")),
                (String::from("created"), String::from(">={since}")),
            ]),
            since: Some(Since {
                field: String::from("created_at"),
                seconds: 60,
                stop: false,
            }),
            ..query("repos/{owner}/{repo}/actions/workflows/{workflow}/runs")
        };
        let inputs = BTreeMap::from([
            (String::from("workflow"), String::from("land.yml")),
            (String::from("branch"), String::from("feature/x y")),
        ]);
        let bound = bind(
            &row,
            &inputs,
            Some("acme/widgets"),
            Some("2026-08-29T10:40:00Z"),
        )
        .unwrap();
        assert_eq!(
            bound.path,
            "repos/acme/widgets/actions/workflows/land.yml/runs"
        );
        assert_eq!(
            bound.params,
            vec![
                (String::from("branch"), String::from("feature%2Fx%20y")),
                (
                    String::from("created"),
                    String::from("%3E%3D2026-08-29T10%3A40%3A00Z")
                ),
                (String::from("per_page"), String::from("2")),
            ]
        );
    }

    #[test]
    fn an_unread_input_a_reserved_one_and_a_missing_one_are_usage_and_no_slug_is_could_not_look() {
        let row = query("repos/{owner}/{repo}/actions/workflows/{workflow}/runs");
        let one = |key: &str| BTreeMap::from([(key.to_owned(), String::from("v"))]);
        assert!(matches!(
            bind(&row, &one("typo"), Some("o/r"), None),
            Err(Refusal::Usage(_))
        ));
        assert!(matches!(
            bind(&row, &one("owner"), Some("o/r"), None),
            Err(Refusal::Usage(_))
        ));
        assert!(matches!(
            bind(&row, &BTreeMap::new(), Some("o/r"), None),
            Err(Refusal::Usage(_))
        ));
        assert!(matches!(
            bind(&row, &one("workflow"), None, None),
            Err(Refusal::CouldNotLook(_))
        ));
        assert!(bind(&row, &one("workflow"), Some("o/r"), None).is_ok());
    }

    #[test]
    fn a_whole_walk_records_every_row_reduced_and_closes_the_window() {
        let files = crate::fsio::memory::Memory::new();
        let git = files.scratch("whole");
        let asked = std::cell::RefCell::new(Vec::new());
        let pages = [
            r#"{"total_count": 3, "workflow_runs": [{"id": 1, "conclusion": "success", "title": "secret"}, {"id": 2, "conclusion": null}]}"#,
            r#"{"total_count": 3, "workflow_runs": [{"id": 3}]}"#,
        ];
        let body = recorded(
            produce(
                &files,
                &query("repos/{owner}/{repo}/actions/runs"),
                &BTreeMap::new(),
                Some("o/r"),
                1_788_000_000,
                &git,
                &served(&pages, &asked),
            )
            .unwrap(),
        );
        assert_eq!(
            body,
            "row\t{\"conclusion\":\"success\",\"id\":1}\n\
             row\t{\"conclusion\":null,\"id\":2}\n\
             row\t{\"conclusion\":null,\"id\":3}\n\
             window\tstate=whole\tread=3\tkept=3\n"
        );
        assert!(
            !body.contains("secret"),
            "the reduction keeps only what it declared"
        );
        assert_eq!(
            asked.borrow().first().map(String::as_str),
            Some("repos/o/r/actions/runs?page=1&per_page=2")
        );
    }

    #[test]
    fn a_truncated_walk_records_its_prefix_and_says_it_is_one() {
        let files = crate::fsio::memory::Memory::new();
        // THE DISCRIMINATING CASE: the prefix is kept AND labelled. A producer
        // that dropped it would leave a module nothing to decide over; one that
        // recorded it as `whole` would report a window as a population.
        let git = files.scratch("truncated");
        let asked = std::cell::RefCell::new(Vec::new());
        let pages = [r#"{"total_count": 9, "workflow_runs": [{"id": 1}, {"id": 2}]}"#];
        let body = recorded(
            produce(
                &files,
                &Query {
                    max_pages: 1,
                    ..query("repos/x/runs")
                },
                &BTreeMap::new(),
                None,
                1_788_000_000,
                &git,
                &served(&pages, &asked),
            )
            .unwrap(),
        );
        assert!(
            body.contains("row\t{\"conclusion\":null,\"id\":1}\n"),
            "{body}"
        );
        assert!(
            body.ends_with("window\tstate=truncated\tread=2\tkept=2\ttotal=9\tpages=1\n"),
            "{body}"
        );
    }

    #[test]
    fn the_since_window_keeps_the_recent_rows_and_the_stop_spares_the_next_page() {
        let files = crate::fsio::memory::Memory::new();
        // `total_count` says 40 and the budget is ten pages, so without the stop
        // the walk would read on. The first page already holds a row older than
        // the cut-off, and the collection is declared newest-first, so the
        // window is whole after ONE request.
        let git = files.scratch("since");
        let asked = std::cell::RefCell::new(Vec::new());
        let pages = [
            r#"{"total_count": 40, "workflow_runs": [{"id": 1, "created_at": "2026-08-29T10:39:30Z"}, {"id": 2, "created_at": "2026-08-29T10:30:00Z"}]}"#,
            r#"{"total_count": 40, "workflow_runs": [{"id": 3, "created_at": "2026-08-29T10:00:00Z"}]}"#,
        ];
        let row = Query {
            max_pages: 10,
            since: Some(Since {
                field: String::from("created_at"),
                seconds: 60,
                stop: true,
            }),
            ..query("repos/x/runs")
        };
        let body = recorded(
            produce(
                &files,
                &row,
                &BTreeMap::new(),
                None,
                1_788_000_000,
                &git,
                &served(&pages, &asked),
            )
            .unwrap(),
        );
        assert_eq!(asked.borrow().len(), 1, "the stop ended the walk");
        assert_eq!(
            body,
            "row\t{\"conclusion\":null,\"id\":1}\n\
             window\tstate=whole\tread=2\tkept=1\tsince=2026-08-29T10:39:00Z\n"
        );

        // AND WITHOUT THE ORDER CLAIM the same collection is walked to the end
        // of the budget: `stop` is the consumer's to make, never inferred.
        let asked = std::cell::RefCell::new(Vec::new());
        let unordered = Query {
            max_pages: 2,
            since: Some(Since {
                field: String::from("created_at"),
                seconds: 60,
                stop: false,
            }),
            ..query("repos/x/runs")
        };
        let body = recorded(
            produce(
                &files,
                &unordered,
                &BTreeMap::new(),
                None,
                1_788_000_000,
                &files.scratch("since-unordered"),
                &served(&pages, &asked),
            )
            .unwrap(),
        );
        assert_eq!(asked.borrow().len(), 2);
        assert!(body.contains("state=truncated"), "{body}");
    }

    #[test]
    fn a_row_exactly_at_the_cut_off_is_kept_and_one_second_older_is_not() {
        let files = crate::fsio::memory::Memory::new();
        // THE BOUNDARY, PINNED: the window is `[cut-off, now]`, closed at the
        // cut-off. A consumer reading `kept == 0` as "older than the window"
        // (`release grade early`) is therefore due only once the newest row is
        // STRICTLY older than it — the direction CLOUD-843's retirement moved the
        // release debounce, recorded in that tier's ledger.
        let asked = std::cell::RefCell::new(Vec::new());
        let pages = [
            r#"{"total_count": 2, "workflow_runs": [{"id": 1, "created_at": "2026-08-29T10:39:00Z"}, {"id": 2, "created_at": "2026-08-29T10:38:59Z"}]}"#,
        ];
        let row = Query {
            max_pages: 1,
            since: Some(Since {
                field: String::from("created_at"),
                seconds: 60,
                stop: false,
            }),
            ..query("repos/x/runs")
        };
        let body = recorded(
            produce(
                &files,
                &row,
                &BTreeMap::new(),
                None,
                1_788_000_000,
                &files.scratch("since-boundary"),
                &served(&pages, &asked),
            )
            .unwrap(),
        );
        assert_eq!(
            body,
            "row\t{\"conclusion\":null,\"id\":1}\n\
             window\tstate=whole\tread=2\tkept=1\tsince=2026-08-29T10:39:00Z\n"
        );
    }

    #[test]
    fn a_null_instant_is_skipped_and_an_absent_one_is_still_could_not_look() {
        let files = crate::fsio::memory::Memory::new();
        // CLOUD-2565: the release debounce read `/releases`, whose newest row was
        // the cut's own DRAFT with `published_at: null`, and deadlocked on it.
        let row = Query {
            max_pages: 1,
            since: Some(Since {
                field: String::from("created_at"),
                seconds: 60,
                stop: false,
            }),
            ..query("repos/x/runs")
        };
        let draft_first = [
            r#"{"total_count": 2, "workflow_runs": [{"id": 1, "created_at": null}, {"id": 2, "created_at": "2026-08-29T10:39:30Z"}]}"#,
        ];
        let asked = std::cell::RefCell::new(Vec::new());
        let body = recorded(
            produce(
                &files,
                &row,
                &BTreeMap::new(),
                None,
                1_788_000_000,
                &files.scratch("since-null-skipped"),
                &served(&draft_first, &asked),
            )
            .unwrap(),
        );
        assert_eq!(
            body,
            "row\t{\"conclusion\":null,\"id\":2}\n\
             window\tstate=whole\tread=2\tkept=1\tsince=2026-08-29T10:39:00Z\n"
        );
        // An ABSENT field (a misspelling) is still could-not-look.
        let missing = [r#"{"workflow_runs": [{"id": 1, "created": "2026-08-29T10:39:30Z"}]}"#];
        let asked = std::cell::RefCell::new(Vec::new());
        let absent = produce(
            &files,
            &row,
            &BTreeMap::new(),
            None,
            1_788_000_000,
            &files.scratch("since-null-absent"),
            &served(&missing, &asked),
        )
        .unwrap();
        assert!(matches!(absent, Produced::CouldNotLook(_)), "{absent:?}");
    }

    #[test]
    fn an_undated_row_is_could_not_look_rather_than_outside_the_window() {
        let files = crate::fsio::memory::Memory::new();
        // A misspelled `since.field` would otherwise drop every row and record an
        // empty window over a full collection.
        let asked = std::cell::RefCell::new(Vec::new());
        let pages = [r#"{"workflow_runs": [{"id": 1, "created": "2026-08-29T10:39:30Z"}]}"#];
        let row = Query {
            since: Some(Since {
                field: String::from("created_at"),
                seconds: 60,
                stop: false,
            }),
            ..query("repos/x/runs")
        };
        let produced = produce(
            &files,
            &row,
            &BTreeMap::new(),
            None,
            1_788_000_000,
            &files.scratch("undated"),
            &served(&pages, &asked),
        )
        .unwrap();
        assert!(
            matches!(produced, Produced::CouldNotLook(_)),
            "{produced:?}"
        );
        // And a clock that did not read is not an instant either, over rows that
        // are dated, so the clock alone decides.
        let dated = [r#"{"workflow_runs": [{"id": 1, "created_at": "2026-08-29T10:39:30Z"}]}"#];
        assert!(matches!(
            produce(
                &files,
                &row,
                &BTreeMap::new(),
                None,
                0,
                &files.scratch("undated-clock"),
                &served(&dated, &std::cell::RefCell::new(Vec::new())),
            )
            .unwrap(),
            Produced::CouldNotLook(_)
        ));
    }

    /// The order claim stops the walk only at a row STRICTLY older than the
    /// cut-off: one exactly at it, or newer, walks on.
    #[test]
    fn the_stop_waits_for_a_row_strictly_older_than_the_cut_off() {
        let files = crate::fsio::memory::Memory::new();
        let asked = std::cell::RefCell::new(Vec::new());
        let pages = [
            r#"{"total_count": 3, "workflow_runs": [{"id": 1, "created_at": "2026-08-29T10:39:30Z"}, {"id": 2, "created_at": "2026-08-29T10:39:00Z"}]}"#,
            r#"{"total_count": 3, "workflow_runs": [{"id": 3, "created_at": "2026-08-29T10:00:00Z"}]}"#,
        ];
        let row = Query {
            max_pages: 10,
            since: Some(Since {
                field: String::from("created_at"),
                seconds: 60,
                stop: true,
            }),
            ..query("repos/x/runs")
        };
        recorded(
            produce(
                &files,
                &row,
                &BTreeMap::new(),
                None,
                1_788_000_000,
                &files.scratch("stop-boundary"),
                &served(&pages, &asked),
            )
            .unwrap(),
        );
        assert_eq!(asked.borrow().len(), 2);
    }

    #[test]
    fn a_fan_out_counts_the_members_whose_walk_ran_out_of_budget() {
        let files = crate::fsio::memory::Memory::new();
        let asked = std::cell::RefCell::new(Vec::new());
        let pages = [
            r#"{"total_count": 9, "jobs": [{"name": "a", "started_at": "2026-08-29T10:00:00Z"}, {"name": "b", "started_at": "2026-08-29T10:00:00Z"}]}"#,
        ];
        let row = Query {
            max_pages: 1,
            ..jobs()
        };
        let body = recorded(
            produce_each(
                (&files, &row),
                &BTreeMap::new(),
                &[batten_facts::json::json!(7)],
                Some("o/r"),
                1_788_000_000,
                &files.scratch("each-truncated"),
                &served(&pages, &asked),
            )
            .unwrap(),
        );
        assert!(
            body.ends_with("window\tstate=truncated\tread=2\tkept=2\tmembers=1\ttruncated=1\n"),
            "{body}"
        );
    }

    #[test]
    fn a_placeholder_name_and_a_field_path_are_never_empty() {
        assert!(is_name("run_id-2"));
        assert!(!is_name(""));
        assert!(!is_name("a b"));
        assert_eq!(segments("a.b.0"), Some(vec!["a", "b", "0"]));
        assert_eq!(segments(""), None);
        assert_eq!(segments("a..b"), None);
        assert_eq!(segments("a."), None);
    }

    #[test]
    fn an_endpoint_is_a_relative_path_of_safe_characters() {
        assert!(validate_endpoint("repos/{owner}/{repo}/actions/runs").is_ok());
        assert!(validate_endpoint("").is_err());
        assert!(validate_endpoint("/repos/x").is_err());
        assert!(validate_endpoint("repos/x?per_page=1").is_err());
        assert!(validate_endpoint("repos/{bad name}").is_err());
    }

    /// A span measured to now needs the clock, and only that span does.
    #[test]
    fn an_age_needs_a_clock_and_a_clock_is_all_it_needs() {
        let files = crate::fsio::memory::Memory::new();
        let pages = [r#"{"workflow_runs": [{"id": 1, "created_at": "2026-08-27T23:59:00Z"}]}"#];
        let row = Query {
            span: vec![crate::rest::Span {
                name: String::from("age"),
                from: String::from("created_at"),
                to: None,
                unit: crate::rest::SpanUnit::Days,
            }],
            ..query("repos/x/runs")
        };
        let asked = std::cell::RefCell::new(Vec::new());
        let body = recorded(
            produce(
                &files,
                &row,
                &BTreeMap::new(),
                None,
                1_788_000_000,
                &files.scratch("age"),
                &served(&pages, &asked),
            )
            .unwrap(),
        );
        assert!(body.starts_with("row\t{\"age\":2,"), "{body}");
        let asked = std::cell::RefCell::new(Vec::new());
        assert!(matches!(
            produce(
                &files,
                &row,
                &BTreeMap::new(),
                None,
                0,
                &files.scratch("age-clock"),
                &served(&pages, &asked),
            )
            .unwrap(),
            Produced::CouldNotLook(_)
        ));
        assert!(
            asked.borrow().is_empty(),
            "nothing is asked without a clock"
        );
    }

    #[test]
    fn a_refusing_forge_is_could_not_look_and_names_no_body() {
        let files = crate::fsio::memory::Memory::new();
        let refusing = |_: &str, _: Option<&str>| {
            Some(Answer {
                status: 403,
                ..page(r#"{"message": "Resource not accessible by integration"}"#)
            })
        };
        let produced = produce(
            &files,
            &query("repos/x/runs"),
            &BTreeMap::new(),
            None,
            1_788_000_000,
            &files.scratch("refused"),
            &refusing,
        )
        .unwrap();
        match produced {
            Produced::CouldNotLook(why) => {
                assert!(why.contains("403"), "{why}");
                assert!(!why.contains("Resource"), "rule 4: {why}");
            }
            other @ Produced::Recorded(_) => panic!("a 403 is could-not-look, got {other:?}"),
        }
    }

    #[test]
    fn a_field_path_reads_through_objects_and_arrays_and_null_marks_nowhere() {
        let row = batten_facts::json::json!({"a": {"b": [{"c": 7}]}, "d": "x"});
        let reduced = reduce(
            &row,
            &[
                String::from("a.b.0.c"),
                String::from("d"),
                String::from("a.b.9.c"),
                String::from("d.e"),
            ],
        );
        assert_eq!(
            reduced,
            batten_facts::json::json!({"a.b.0.c": 7, "d": "x", "a.b.9.c": null, "d.e": null})
        );
    }
}
