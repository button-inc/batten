//! Published receipts (CLOUD-1544): every proof a gate mints, carried off the
//! container that minted it, to the private state repository.
//!
//! # Why this module exists
//!
//! A receipt lives on one disk. A reclaimed container takes every verify, step,
//! claim and spent-override receipt with it, and the next session re-runs every
//! gate from nothing — measured on 2026-11-24 as 34 cloud sessions re-deriving
//! the same proofs. [`publish`] carries them to a ref in the state repository and
//! [`pull`] brings them back into a fresh checkout, where
//! [`crate::receipt::published_validity`] judges them by what they bind rather
//! than by the checkout that minted them.
//!
//! # Where they go, and where they never go
//!
//! **The remote is the state repository, never origin** (owner ruling,
//! 2026-11-24): receipts are session data and session data is private. The remote
//! is derived as CLOUD-2718 derives it — the project origin's scheme and host,
//! with the path replaced by [`crate::session::STATE_REPO_ENV`] — so no host and
//! no repository name is spelled in the core (non-negotiable rule 1). Unset is
//! inert: [`state_remote`] answers [`Remote::Off`] before it derives anything,
//! and neither verb makes a call or writes a file.
//!
//! The ref is `refs/heads/batten/receipts/<branch>`, one per branch, so sessions
//! on different branches never race one compare-and-swap. `refs/heads` because
//! the agent proxy refuses a push anywhere else (`lease.rs`'s own header).
//!
//! # One parentless commit, never a chain
//!
//! Each publish fetches the ref, unions its tree with the local set, mints a
//! PARENTLESS commit over that union and swaps it in against the head it
//! observed. A lost swap re-fetches and re-unions. Never a chain: each publish
//! orphans the last, and the remote's gc reaps it, so the ref's size is the live
//! set's and not its history's.
//!
//! # What is carried, and what is not
//!
//! The line is re-derivation cost (the row's own): a statement receipt from the
//! canonical store, a step, claim or head-keyed compatibility receipt from
//! `$GIT_DIR/batten-receipts/`, and a SPENT override record. Never a journal,
//! capture or `issue-read` receipt, which cost one re-scan or one tracker call.
//! Never `step.batten-check.*`: its key is input files and its verdict depends
//! on remote state (CLOUD-725), so sharing it would make that defect fleet-wide.
//! The same filter is applied to what [`pull`] reads, so a blob a producer
//! should not have published is never materialised either.
//!
//! # Placement
//!
//! A submodule of `land`, because it is `lease`'s consumer exactly as `land` is:
//! `policy/module-layering.rego` already refuses `hook -> land` and
//! `check -> land`, so no mediated call can come to reach the network through
//! it. `receipt` gains only the validity arm and never an edge to `lease`.

use crate::fsio::files::FilesAt as _;
use crate::fsio::reads::ReadsAt as _;
use std::collections::BTreeMap;
use std::path::Path;

use anyhow::Result;

use crate::error::UsageError;
use crate::lease::{self, Object, Outcome, Service, Update, ZERO};

/// The ref namespace every branch's receipt set lives under, in the state
/// repository.
pub const REF_PREFIX: &str = "refs/heads/batten/receipts/";

/// How many lost compare-and-swaps a publish absorbs before it reports: the
/// largest shard pool the design declares (conformance P4).
///
/// A COUNT, never a clock. Each loss means another writer's swap landed in the
/// window between a fetch and a swap, and each retry re-unions what it wrote.
/// A shard pool publishes to ONE branch's ref at once, so with K writers each
/// publishing once, one writer loses at most K - 1 times: a bound of the pool
/// size never fails a pool that size. Measured: 4 failed 24 of 32 writers.
pub const CAS_TRIES: usize = 32;

/// The three directories of a published tree.
const STATEMENT: &str = "statement";
/// `$GIT_DIR/batten-receipts/` files, by name.
const COMPAT: &str = "compat";
/// Spent override records, by name.
const OVERRIDE: &str = "override";
/// Step receipts from `$GIT_DIR/batten-records/step-receipts/<group>/<key>`,
/// as `<group>.<key>`: both halves digests, so the name is a content key
/// (CLOUD-2784's layout; CLOUD-2789's manual carry moved exactly these).
const STEP: &str = "step";
/// The producer of every other entry, as `<kind>.<name>` holding one
/// `Name <email>` line (row §5): the accountable identity from `[attribution]`
/// that published it, so a consumer policy can narrow which producers it
/// honours before signing lands (CLOUD-877).
const PRODUCER: &str = "producer";

/// Where the state repository is, as this machine sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Remote {
    /// [`crate::session::STATE_REPO_ENV`] is unset or empty: the feature is off.
    Off,
    /// The variable is set and the project has no `http(s)` origin to derive
    /// the remote from.
    NoHttpOrigin,
    /// The variable names the SAME repository as origin, under some spelling —
    /// case, a `.git` suffix, a URL or an origin-host prefix. Refused: receipts
    /// are session data and session data never reaches origin (owner ruling,
    /// 2026-11-24), and an equal-by-normalisation target is origin.
    IsOrigin,
    /// The state repository's smart-HTTP URL.
    At(String),
}

/// The state repository's URL: `origin`'s scheme and host, with the path
/// replaced by `value`.
///
/// Carried from 03d50c20 (CLOUD-2718's `offbox::remote_for`) so the two
/// derivations cannot disagree. `None` where `origin` is not `http(s)` or names
/// no host. Any userinfo the origin carries is dropped — the credential is the
/// transport's to attach, and one copied out of a clone's config would travel
/// into every error line that names the remote.
#[must_use]
pub fn remote_for(origin: &str, value: &str) -> Option<String> {
    let (scheme, rest) = origin.trim().split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit('@').next().unwrap_or_default();
    if host.is_empty() {
        return None;
    }
    Some(format!("{scheme}://{host}/{}", value.trim_matches('/')))
}

/// A repository URL's `(host, path)`, normalised for comparison: host
/// lowercased with any userinfo dropped, path lowercased with surrounding `/`
/// and any `.git` suffix removed. `http(s)` URLs and scp-style `user@host:path`
/// both parse; a bare local path is `None`.
fn repository_of(url: &str) -> Option<(String, String)> {
    let url = url.trim();
    let (authority, path) = if let Some((_, rest)) = url.split_once("://") {
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        (authority, path)
    } else {
        // scp-style: a `:` before any `/`.
        let (authority, path) = url.split_once(':')?;
        if authority.contains('/') {
            return None;
        }
        (authority, path)
    };
    let host = authority.rsplit('@').next().unwrap_or_default();
    if host.is_empty() {
        return None;
    }
    Some((host.to_ascii_lowercase(), normal_path(path)))
}

/// A repository path, lowercased, without query, fragment, surrounding `/` or
/// any `.git` suffix — the spellings a forge resolves to one repository.
fn normal_path(path: &str) -> String {
    let mut path = path
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    loop {
        let trimmed = path.trim_matches('/');
        let trimmed = trimmed.strip_suffix(".git").unwrap_or(trimmed);
        if trimmed.len() == path.len() {
            return path;
        }
        path = trimmed.to_owned();
    }
}

/// Whether the variable's `value` names `origin`'s own repository, in any
/// spelling: the bare path, a case variant, a `.git` suffix, a full URL, an
/// scp form, or the path prefixed with origin's host.
///
/// Conservative by design: a refusal here costs one misconfigured publish, and
/// a miss pushes session data to origin.
#[must_use]
pub fn names_origin(origin: &str, value: &str) -> bool {
    let Some((host, path)) = repository_of(origin) else {
        return false;
    };
    let value = value.trim();
    let mut candidates = vec![normal_path(value)];
    if let Some((_, named)) = repository_of(value) {
        candidates.push(named);
    }
    // `host/owner/name`, with or without a port on either side.
    let bare_host = host.split(':').next().unwrap_or_default().to_owned();
    for candidate in candidates.clone() {
        if let Some((first, rest)) = candidate.split_once('/')
            && (first == host || first.split(':').next() == Some(bare_host.as_str()))
        {
            candidates.push(normal_path(rest));
        }
    }
    candidates.contains(&path)
}

/// Whether this session can read the state repository (CLOUD-2939), asked as
/// the carry asks it: ref discovery for upload-pack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// It answered `200`: the carry will reach it.
    Granted,
    /// It answered 401, 403 or 404: this session has no access, and every
    /// carry would answer the same. The status is kept for the reader.
    Refused(u16),
    /// Any other answer, or none: could-not-look, never a statement that the
    /// session lacks access, so nothing is held on it.
    Unknown,
}

/// [`Access`] of one ref-discovery answer.
#[must_use]
pub fn access_of(answer: &Result<u16>) -> Access {
    match answer {
        Ok(200) => Access::Granted,
        Ok(status @ (401 | 403 | 404)) => Access::Refused(*status),
        _ => Access::Unknown,
    }
}

/// [`Access`] to the state repository at `remote`: one ref discovery.
#[must_use]
pub fn access(fixture: &crate::rest::RunForge, remote: &str) -> Access {
    access_of(&lease::discovery_status(
        fixture,
        remote,
        Service::UploadPack,
    ))
}

/// Resolve the state repository from the variable's value and the origin.
///
/// Both passed in, so the decision is a pure function of them: unset decides
/// before anything is derived, and a value naming origin's own repository is
/// [`Remote::IsOrigin`] before any URL is formed — compared on the value AND on
/// the derived remote, so no spelling routes around the check.
#[must_use]
pub fn state_remote(value: Option<&str>, origin: Option<&str>) -> Remote {
    let value = value.map_or_default(str::trim);
    if value.is_empty() {
        return Remote::Off;
    }
    let Some(origin) = origin else {
        return Remote::NoHttpOrigin;
    };
    let Some(remote) = remote_for(origin, value) else {
        return Remote::NoHttpOrigin;
    };
    if names_origin(origin, value) || repository_of(&remote) == repository_of(origin) {
        return Remote::IsOrigin;
    }
    Remote::At(remote)
}

/// The ref a branch's receipt set lives at, or a usage error for a branch name
/// git would refuse.
///
/// # Errors
///
/// [`UsageError`] when `branch` does not make a valid ref name.
pub fn reference(branch: &str) -> Result<String> {
    let name = format!("{REF_PREFIX}{branch}");
    if !lease::is_ref_name(&name) {
        return Err(UsageError::raise(format!(
            "receipt: `{branch}` does not make a valid ref name for the receipt set"
        )));
    }
    Ok(name)
}

/// Whether `name` is lowercase hex of exactly `len` characters.
fn is_hex(name: &str, len: usize) -> bool {
    name.len() == len
        && name
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// Whether a file name is one segment a tree entry and a path join both read as
/// that file: no separator, no traversal, nothing hidden.
fn plain(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
}

/// The claim receipt `branch` keys — `claim`'s own spelling, so the filter and
/// the writer cannot disagree.
fn claim_of(branch: &str) -> String {
    crate::claim::receipt_name(branch)
}

/// Whether a `$GIT_DIR/batten-receipts/` file is carried on the ref whose
/// branch's claim is `claim`.
///
/// A step receipt (never `batten-check`'s, CLOUD-725), THIS branch's claim, or
/// a head-keyed compatibility receipt `<check>.<sha>`. Everything else in that
/// directory — read receipts, punts, histories — costs one call to re-derive
/// and stays local.
///
/// **Only this branch's claim.** Another branch's claim is that branch's
/// state: carried here, a `claim --adopt-from` that moved and deleted it would
/// see the next pull write it back, so the published set could only grow. The
/// same filter on what [`pull`] and [`publish`] read off the ref drops one an
/// older engine published, so the next publish prunes it.
fn carried_compat(name: &str, claim: &str) -> bool {
    if !plain(name) {
        return false;
    }
    if name.starts_with("step.") {
        return !name.starts_with("step.batten-check.");
    }
    if name.starts_with("claim.") {
        return name == claim;
    }
    name.rsplit_once('.')
        .is_some_and(|(check, sha)| !check.is_empty() && is_hex(sha, 40))
}

/// Whether `<step>.<key>` names a carried step receipt: both halves the
/// lowercase hex of a non-empty step id and content key (CLOUD-2979), and the
/// step never `batten-check`, whose receipts are this checkout's own.
fn carried_step(name: &str) -> bool {
    step_row(name).is_some_and(|(step, _)| step != b"batten-check")
}

/// The step id and content key a carried `<step>.<key>` name spells, each
/// decoded from lowercase hex; `None` for any other spelling.
fn step_row(name: &str) -> Option<(Vec<u8>, Vec<u8>)> {
    let (step, key) = name.split_once('.')?;
    let step = unhex(step)?;
    let key = unhex(key)?;
    // A CONTENT KEY IS HEX: a per-checkout slot (a pass, a pending key) rides
    // the same table under a key naming its checkout, and never travels.
    let content = !key.is_empty() && key.iter().all(u8::is_ascii_hexdigit);
    (!step.is_empty() && content && !step.contains(&0)).then_some((step, key))
}

/// `text` decoded from lowercase hex, or `None` for an odd length or any
/// other character.
fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !is_hex(text, text.len()) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
        .collect()
}

/// `bytes` as lowercase hex.
fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = std::fmt::Write::write_fmt(&mut out, format_args!("{byte:02x}"));
        out
    })
}

/// The name a statement is published under: `<fingerprint>.<subject>.json`,
/// both halves content keys, so two receipts for one check at two heads are two
/// blobs and a union keeps both.
fn statement_name(statement: &crate::receipt::Statement) -> Option<String> {
    let fingerprint = &statement.predicate.identity.fingerprint;
    let subject = &statement.subject.first()?.digest.git_commit;
    (is_hex(fingerprint, 64) && is_hex(subject, 40))
        .then(|| format!("{fingerprint}.{subject}.json"))
}

/// Whether an override record is spent — the only state carried, because an
/// ISSUED record pulled into a second container would be spendable twice.
fn spent(bytes: &[u8]) -> bool {
    batten_facts::json::from_slice::<crate::admission::Record>(bytes)
        .is_ok_and(|record| record.state == crate::admission::State::Spent)
}

/// The admission an override record names as its `prev`, if it parses and has one.
fn prev_of(bytes: &[u8]) -> Option<String> {
    batten_facts::json::from_slice::<crate::admission::Record>(bytes)
        .ok()
        .and_then(|record| record.binding.prev)
}

/// The top-level files of `dir` through `files`, by name; an absent directory
/// is an empty set. A link's own kind decides, as `DirEntry::file_type` did.
fn top_files(
    files: &dyn crate::fsio::files::Files,
    dir: &Path,
) -> Vec<(String, std::path::PathBuf)> {
    let Ok(names) = files.list(dir) else {
        return Vec::new();
    };
    // `list` is sorted, so the pairs are too.
    names
        .into_iter()
        .map(|name| {
            let path = dir.join(&name);
            (name, path)
        })
        .filter(|(_, path)| {
            files
                .symlink_meta(path)
                .is_ok_and(|meta| meta.kind == crate::fsio::files::Kind::File)
        })
        .collect()
}

/// Where one checkout keeps what is carried: every path [`local_set`],
/// [`pull`] and the mutate carry read or write, resolved once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stores {
    /// The canonical statement store, `<state>/receipts`.
    pub receipts: std::path::PathBuf,
    /// `$GIT_DIR/batten-receipts`: step-era compatibility files and claims.
    pub compat: std::path::PathBuf,
    /// The unit store, `<common git dir>/batten-records/units.redb`, whose
    /// `step` table holds the step receipts (CLOUD-2979).
    pub steps: std::path::PathBuf,
    /// The schema mirror's state, `<state>/mutate/schema`: the verdict journal
    /// and the reach record.
    pub mutate: std::path::PathBuf,
}

// Built by [`crate::receipt_stores`], at the crate root: the step store's
// path is `record`'s and `step`'s to name, and this module reaching either
// would put it in their reach for two constants (CLOUD-2789, the modules
// ratchet's 5268 -> 5277 at 9bc54081c).

/// The receipt set this checkout holds, as `<kind>/<name>` to bytes.
///
/// `branch` is the branch the set is published for, whose claim alone travels.
/// A file that cannot be read or parsed is left out rather than refused: one
/// unreadable receipt must not stop the rest travelling, and it would read
/// `Missing` wherever it landed.
#[must_use]
pub fn local_set(
    files: &dyn crate::fsio::files::Files,
    stores: &Stores,
    branch: &str,
) -> BTreeMap<String, Vec<u8>> {
    let receipts_dir = stores.receipts.as_path();
    let compat_dir = stores.compat.as_path();
    let claim = claim_of(branch);
    let mut set = BTreeMap::new();
    for (name, path) in top_files(files, receipts_dir) {
        if !Path::new(&name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        {
            continue;
        }
        let Ok(bytes) = files.source_text(&path).map(String::into_bytes) else {
            continue;
        };
        let Ok(statement) = batten_facts::json::from_slice::<crate::receipt::Statement>(&bytes)
        else {
            continue;
        };
        if let Some(key) = statement_name(&statement) {
            set.insert(format!("{STATEMENT}/{key}"), bytes);
        }
    }
    // EVERY LINK A CARRIED OVERRIDE NAMES TRAVELS WITH IT. A spent record's
    // `prev` can be an admission issued and never spent; carrying the spent
    // record alone left its chain pointing at nothing wherever it landed, and
    // `admission::consume` refuses a chain with a missing link, so every later
    // admission on that subject read chain-broken there. One read per record:
    // the spent ones seed the walk and the rest are looked up from it.
    let mut held = BTreeMap::new();
    for (name, path) in top_files(files, &receipts_dir.join("overrides")) {
        if !plain(&name) {
            continue;
        }
        if let Ok(bytes) = files.source_text(&path).map(String::into_bytes) {
            held.insert(name, bytes);
        }
    }
    let mut pending: Vec<String> = held
        .iter()
        .filter(|(_, bytes)| spent(bytes))
        .map(|(name, _)| name.clone())
        .collect();
    while let Some(name) = pending.pop() {
        let key = format!("{OVERRIDE}/{name}");
        if set.contains_key(&key) {
            continue;
        }
        let Some(bytes) = held.get(&name) else {
            continue;
        };
        pending.extend(prev_of(bytes).map(|link| format!("{link}.json")));
        set.insert(key, bytes.clone());
    }
    for (name, path) in top_files(files, compat_dir) {
        if carried_compat(&name, &claim)
            && let Ok(bytes) = files.source_text(&path).map(String::into_bytes)
        {
            set.insert(format!("{COMPAT}/{name}"), bytes);
        }
    }
    // THE STEP TABLE'S ROWS, each as `<commit>\n<receipt>` (CLOUD-2979), so
    // the pull files it at the commit it was written at and the prune can
    // retire it once that commit lands.
    let rows = batten_facts::unit_store::open(&stores.steps)
        .ok()
        .and_then(|units| units.scan(batten_facts::unit_store::STEP).ok())
        .unwrap_or_default();
    for row in rows {
        let Some(at) = row.key.iter().position(|byte| *byte == 0) else {
            continue;
        };
        let (step, key) = (&row.key[..at], &row.key[at + 1..]);
        let name = format!("{}.{}", hex(step), hex(key));
        if carried_step(&name) {
            let mut bytes = format!("{}\n", row.commit).into_bytes();
            bytes.extend_from_slice(&row.value);
            set.insert(format!("{STEP}/{name}"), bytes);
        }
    }
    set
}

/// Whether a producer blob is one line naming an identity.
fn producer_line(bytes: &[u8]) -> bool {
    std::str::from_utf8(bytes).is_ok_and(|text| {
        let line = text.strip_suffix('\n').unwrap_or(text);
        !line.trim().is_empty()
            && !line.contains('\n')
            && line.contains(" <")
            && line.ends_with('>')
    })
}

/// The producer entry's path for a receipt's `<kind>/<name>`.
fn producer_path(path: &str) -> Option<String> {
    let (kind, name) = path.split_once('/')?;
    (kind != PRODUCER).then(|| format!("{PRODUCER}/{kind}.{name}"))
}

/// Keep only receipts that carry a producer, and producers whose receipt is
/// present: row §5's "on every published blob", enforced on both what is
/// read and what is written, so a blob with no accountable producer neither
/// travels nor lands.
fn paired(mut set: BTreeMap<String, Vec<u8>>) -> BTreeMap<String, Vec<u8>> {
    let present: std::collections::BTreeSet<String> = set.keys().cloned().collect();
    set.retain(|path, _| {
        path.starts_with("producer/")
            || producer_path(path).is_some_and(|producer| present.contains(&producer))
    });
    let wanted: std::collections::BTreeSet<String> =
        set.keys().filter_map(|path| producer_path(path)).collect();
    set.retain(|path, _| !path.starts_with("producer/") || wanted.contains(path));
    set
}

/// `local` with every receipt's producer entry set to `producer`.
///
/// # Errors
///
/// A [`UsageError`] when `producer` is not one `Name <email>` line: a set
/// published with no accountable producer is the one this row refuses.
pub fn produced_by(
    local: &BTreeMap<String, Vec<u8>>,
    producer: &str,
) -> Result<BTreeMap<String, Vec<u8>>> {
    let line = format!("{}\n", producer.trim());
    if !producer_line(line.as_bytes()) {
        return Err(UsageError::raise(
            "receipt publish: no accountable producer identity ([attribution])",
        ));
    }
    let mut set = BTreeMap::new();
    for (path, bytes) in local {
        let Some(producer) = producer_path(path) else {
            continue;
        };
        set.insert(path.clone(), bytes.clone());
        set.insert(producer, line.clone().into_bytes());
    }
    Ok(set)
}

/// Whether a published path is one this module would have written: the filter
/// [`local_set`] applies, applied again to what a remote hands back.
fn admissible(path: &str, bytes: &[u8], claim: &str) -> bool {
    let Some((kind, name)) = path.split_once('/') else {
        return false;
    };
    match kind {
        STATEMENT => {
            batten_facts::json::from_slice::<crate::receipt::Statement>(bytes)
                .ok()
                .and_then(|statement| statement_name(&statement))
                .as_deref()
                == Some(name)
        }
        OVERRIDE => plain(name) && spent(bytes),
        COMPAT => carried_compat(name, claim),
        STEP => carried_step(name),
        PRODUCER => {
            plain(name)
                && producer_line(bytes)
                && name
                    .split_once('.')
                    .is_some_and(|(kind, rest)| admissible_name(kind, rest, claim))
        }
        _ => false,
    }
}

/// Whether `<kind>/<name>` names a receipt this module could have written,
/// judged on the name alone — what a producer entry can be checked against.
fn admissible_name(kind: &str, name: &str, claim: &str) -> bool {
    match kind {
        STATEMENT => name
            .strip_suffix(".json")
            .and_then(|stem| stem.split_once('.'))
            .is_some_and(|(fingerprint, subject)| is_hex(fingerprint, 64) && is_hex(subject, 40)),
        OVERRIDE => plain(name),
        COMPAT => carried_compat(name, claim),
        STEP => carried_step(name),
        _ => false,
    }
}

/// Hash and serialise one object.
fn object(kind: lease::ObjectKind, body: Vec<u8>) -> Result<Object> {
    lease::hashed(kind, body).map_err(|err| anyhow::anyhow!("receipt: {err}"))
}

/// One tree over `entries`, already in git's order.
fn tree(entries: &[lease::TreeEntry]) -> Result<Object> {
    lease::tree_object(entries).map_err(|err| anyhow::anyhow!("receipt: {err}"))
}

/// The objects a set is published as: one blob per receipt, one tree per kind,
/// and the root tree LAST, so the caller reads its id off the end.
///
/// # Errors
///
/// An object that will not serialise or hash.
pub fn tree_objects(set: &BTreeMap<String, Vec<u8>>) -> Result<Vec<Object>> {
    let mut objects = Vec::new();
    // A root-level path names no kind: skipped, as it always was.
    let nested: Vec<(&str, &Vec<u8>)> = set
        .iter()
        .filter(|(path, _)| path.contains('/'))
        .map(|(path, bytes)| (path.as_str(), bytes))
        .collect();
    let root = tree_of(&nested, &mut objects)?;
    objects.push(root);
    Ok(objects)
}

/// The tree over `items` (paths relative to it), its subtrees and blobs pushed
/// onto `objects` before it. Any depth: a receipt set is `kind/name`, the
/// shared store `table/shard/key` (CLOUD-1544).
fn tree_of(items: &[(&str, &Vec<u8>)], objects: &mut Vec<Object>) -> Result<Object> {
    let mut dirs: BTreeMap<&str, Vec<(&str, &Vec<u8>)>> = BTreeMap::new();
    let mut here: Vec<lease::TreeEntry> = Vec::new();
    for (path, bytes) in items {
        if let Some((dir, rest)) = path.split_once('/') {
            dirs.entry(dir).or_default().push((rest, bytes));
        } else {
            let blob = object(lease::ObjectKind::Blob, (*bytes).clone())?;
            here.push(((*path).to_owned(), blob.id.clone(), false));
            objects.push(blob);
        }
    }
    for (dir, inner) in dirs {
        let sub = tree_of(&inner, objects)?;
        here.push((dir.to_owned(), sub.id.clone(), true));
        objects.push(sub);
    }
    // GIT'S ORDER: a tree sorts as if its name ended in `/`.
    here.sort_by(|a, b| {
        let key = |entry: &lease::TreeEntry| {
            let mut name = entry.0.clone().into_bytes();
            if entry.2 {
                name.push(b'/');
            }
            name
        };
        key(a).cmp(&key(b))
    });
    tree(&here)
}

/// The identity a receipt-set commit is authored by — pinned, for
/// `lease::lease_object`'s reason: a commit nobody authored and nothing merges.
const AUTHOR_NAME: &str = "batten";
/// The email half of [`AUTHOR_NAME`].
const AUTHOR_EMAIL: &str = "batten@localhost";

/// Mint the receipt-set commit over `root`.
///
/// **Parentless**, which is the property the row's mutation guards: a chain
/// would make the ref carry every set ever published, and the gc that reaps an
/// orphan could reap nothing. `observed` — the head this commit replaces — is
/// named in the message, so a reader of the ref can see the succession the
/// parent list deliberately does not carry.
///
/// # Errors
///
/// A commit that will not serialise or hash.
pub fn commit_over(root: &Object, count: usize, observed: &str, seconds: i64) -> Result<Object> {
    lease::parentless_commit(
        &root.id,
        (AUTHOR_NAME, AUTHOR_EMAIL),
        seconds,
        &format!("batten receipts: {count} published\n\nreplaces {observed}\n"),
    )
    .map_err(|err| anyhow::anyhow!("receipt: {err}"))
}

/// What the remote's ref holds: its head and its set.
struct Held {
    /// The head the ref reads, or [`ZERO`] when it does not exist.
    head: String,
    /// The root tree's id, or empty when there is no ref.
    root: String,
    /// The set, filtered by [`admissible`].
    set: BTreeMap<String, Vec<u8>>,
    /// Every object id the ref's commit reaches — what the remote already
    /// holds, so a publish sends only what is new. A carried reach record is
    /// tens of megabytes, and re-sending it on every step end would make the
    /// publish cost what the record saves.
    known: std::collections::BTreeSet<String>,
}

/// The local ref a fetched set is kept under, so its objects stay in this
/// clone's odb and the next fetch names it as a `have`: the remote then sends
/// only what changed since, and a ref that has not moved costs no fetch at all
/// (`lease::fetch` answers from the odb). `refs/batten/cached/...`, outside
/// `refs/heads` and `refs/remotes`, so no branch listing and no tracking-ref
/// prune ever reads it.
///
/// NOT `refs/batten/carried/` (5 Dec, CLOUD-3050): a pull before 0173a4ada set
/// those refs to a tip whose blobs it never fetched, and a slot whose cached
/// tip equals the remote's is skipped before any gap check, so those rows
/// stayed stranded until the slot moved. A fresh namespace lists every slot
/// once (about 1.2 s for 16 slots, measured) through the path that refetches
/// a gap.
fn cache_ref(name: &str) -> String {
    format!(
        "refs/batten/cached/{}",
        name.strip_prefix("refs/heads/").unwrap_or(name)
    )
}

/// The local ref a pull sets once every row slot `name` needs is in the unit
/// store, and the only one its skip trusts (CLOUD-3044, D14).
///
/// NOT [`cache_ref`]: a publish, a retention pass and a swap all set that one
/// when they fetch a slot, and none of them imports a row. A pull that skipped
/// on it left a reader sharing the writer's clone without the writer's rows,
/// and an import that failed under contention stranded its rows the same way,
/// until the slot next moved.
fn pulled_ref(store: &str, name: &str) -> String {
    format!(
        "refs/batten/pulled/{store}/{}",
        name.strip_prefix("refs/heads/").unwrap_or(name)
    )
}

/// An object's body, from the fetched pack or, where the odb already had it,
/// from the odb.
fn body_of(
    env: &batten_ambient::host::HostEnv,
    fetched: &BTreeMap<String, Object>,
    repo: &Path,
    id: &str,
    kind: lease::ObjectKind,
) -> Result<Vec<u8>> {
    if let Some(found) = fetched.get(id) {
        if found.kind != kind {
            return Err(anyhow::anyhow!(
                "receipt: {id} is a {} where a {kind} was expected",
                found.kind
            ));
        }
        return Ok(found.body.clone());
    }
    let (found, data) = lease::odb_object(env, repo, id).map_err(|err| {
        anyhow::anyhow!("receipt: {id} is in neither the answer nor the odb: {err}")
    })?;
    if found != kind {
        return Err(anyhow::anyhow!(
            "receipt: {id} is a {found} where a {kind} was expected"
        ));
    }
    Ok(data)
}

/// The entries of a tree body, as `(name, id, is_tree)`.
fn entries(body: &[u8]) -> Result<Vec<lease::TreeEntry>> {
    lease::tree_entries(body).map_err(|err| anyhow::anyhow!("receipt: {err}"))
}

/// Read what `remote` holds at `name`, fetching into `repo`'s transport, with
/// `claim` the one claim receipt the ref may carry.
fn held(
    cache: &crate::run_cache::ParseCache,
    fixture: &crate::rest::RunForge,
    remote: &str,
    repo: &Path,
    name: &str,
    claim: &str,
) -> Result<Held> {
    held_by(cache, fixture, remote, repo, name, |path, bytes| {
        admissible(path, bytes, claim)
    })
}

/// Read what `remote` holds at `name`, keeping the entries `keep` admits,
/// every one of them: a store slot's `table/shard/key` rows carry no
/// `producer/` sibling, so pairing them, as [`held_by`] does, read a held slot
/// as empty and the next publish's swap dropped every row it held (CLOUD-1544).
fn held_slot(
    cache: &crate::run_cache::ParseCache,
    fixture: &crate::rest::RunForge,
    remote: &str,
    repo: &Path,
    name: &str,
    keep: impl Fn(&str, &[u8]) -> bool,
) -> Result<Held> {
    // THE WAIT IS NAMED IN THE LAP RECORD BEFORE IT STARTS (conformance T2, T3).
    crate::recorder::record_wait_entry(
        &cache.clock(),
        &cache.env(),
        cache.stores(),
        cache.files(),
        repo,
        "read receipts",
    );
    let advertised = lease::advertise(fixture, remote, Service::UploadPack)?;
    if advertised.head_of(name) == ZERO {
        return Ok(Held {
            head: ZERO.to_owned(),
            root: String::new(),
            set: BTreeMap::new(),
            known: std::collections::BTreeSet::new(),
        });
    }
    let fetched = lease::fetch(fixture, remote, repo, name)?;
    // KEPT, so the next exchange is a delta (see [`cache_ref`]). Best effort:
    // a clone that will not take the objects still reads them from the answer.
    if !fetched.objects.is_empty()
        && crate::gitwrite::write_objects(&cache.env(), repo, &fetched.objects).is_ok()
    {
        let _ = crate::gitwrite::set_ref(&cache.env(), repo, &cache_ref(name), &fetched.head);
    }
    let objects: BTreeMap<String, Object> = fetched
        .objects
        .into_iter()
        .map(|object| (object.id.clone(), object))
        .collect();
    let commit = body_of(
        &cache.env(),
        &objects,
        repo,
        &fetched.head,
        lease::ObjectKind::Commit,
    )?;
    let root = lease::commit_tree(&commit)
        .map_err(|err| anyhow::anyhow!("receipt: the published commit will not parse: {err}"))?;
    let read = |id: &str, kind| body_of(&cache.env(), &objects, repo, id, kind);
    let (set, mut known) = walk_published(&root, read, keep)?;
    known.insert(fetched.head.clone());
    Ok(Held {
        head: fetched.head,
        root,
        set,
        known,
    })
}

/// [`held_slot`], with only the entries that carry their `producer/` sibling:
/// what a receipt set or the mutate ref holds.
fn held_by(
    cache: &crate::run_cache::ParseCache,
    fixture: &crate::rest::RunForge,
    remote: &str,
    repo: &Path,
    name: &str,
    keep: impl Fn(&str, &[u8]) -> bool,
) -> Result<Held> {
    let held = held_slot(cache, fixture, remote, repo, name, keep)?;
    Ok(Held {
        set: paired(held.set),
        ..held
    })
}

/// What [`walk_published`] reads: the admitted bodies by path, and every
/// object id seen.
type Walked = (
    BTreeMap<String, Vec<u8>>,
    std::collections::BTreeSet<String>,
);

/// The two-level tree under `root`: each `kind/name` blob `keep` admits, and
/// every object id seen.
///
/// **ONE UNREADABLE BLOB DROPS ONLY ITS ENTRY** (CLOUD-2970 part 7): a pulled
/// record is verified alone, so a body the reader cannot produce is skipped
/// and its siblings are still pulled. The trees above it are the pull's
/// structure: one of those unread still fails the whole pull.
fn walk_published(
    root: &str,
    read: impl Fn(&str, lease::ObjectKind) -> Result<Vec<u8>>,
    keep: impl Fn(&str, &[u8]) -> bool,
) -> Result<Walked> {
    let mut set = BTreeMap::new();
    let mut known = std::collections::BTreeSet::from([root.to_owned()]);
    for (kind, id, is_tree) in entries(&read(root, lease::ObjectKind::Tree)?)? {
        if !is_tree {
            continue;
        }
        known.insert(id.clone());
        walk_under(&kind, &id, &read, &keep, &mut set, &mut known)?;
    }
    Ok((set, known))
}

/// Every blob under the tree `id` at `prefix`, at any depth: a receipt set is
/// `kind/name`, the shared store `table/shard/key` (CLOUD-1544).
fn walk_under(
    prefix: &str,
    id: &str,
    read: &impl Fn(&str, lease::ObjectKind) -> Result<Vec<u8>>,
    keep: &impl Fn(&str, &[u8]) -> bool,
    set: &mut BTreeMap<String, Vec<u8>>,
    known: &mut std::collections::BTreeSet<String>,
) -> Result<()> {
    for (name, child, nested) in entries(&read(id, lease::ObjectKind::Tree)?)? {
        known.insert(child.clone());
        let path = format!("{prefix}/{name}");
        if nested {
            walk_under(&path, &child, read, keep, set, known)?;
            continue;
        }
        let Ok(bytes) = read(&child, lease::ObjectKind::Blob) else {
            continue;
        };
        if keep(&path, &bytes) {
            set.insert(path, bytes);
        }
    }
    Ok(())
}

/// What a publish or a pull did, as pointers: the ref, the commit it reads, and
/// a count. Never a receipt body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moved {
    /// The ref in the state repository.
    pub reference: String,
    /// The commit the ref reads afterwards, or [`ZERO`] when there is none.
    pub commit: String,
    /// Receipts published (the set's size) or pulled (files written).
    pub count: usize,
}

/// Publish `local` to `name` on `remote`, unioned with what is already there.
///
/// `repo` is the checkout whose odb the fetch negotiates from; what the ref
/// reads is kept in it under [`cache_ref`], so the next exchange is a delta. `branch` is the branch `name` keys, whose claim alone the
/// ref may carry: what the ref holds is read through that filter, so a claim an
/// older engine published for another branch is PRUNED here rather than
/// carried. `local` is [`produced_by`]'s set: a receipt without its producer
/// entry is not published. A set the remote already holds whole is not pushed
/// again: the same tree under a new commit would move the ref for no new fact.
/// `count` is receipts, never producer entries.
///
/// # Errors
///
/// A transport failure (could-not-look, exit `3`), or [`CAS_TRIES`] swaps lost
/// in a row.
pub fn publish(
    (cache, fixture): (&crate::run_cache::ParseCache, &crate::rest::RunForge),
    remote: &str,
    repo: &Path,
    name: &str,
    branch: &str,
    local: &BTreeMap<String, Vec<u8>>,
    seconds: i64,
) -> Result<Moved> {
    let claim = claim_of(branch);
    publish_with(
        (cache, fixture),
        remote,
        repo,
        name,
        || held(cache, fixture, remote, repo, name, &claim),
        (
            |_: &BTreeMap<String, Vec<u8>>| Ok(local.clone()),
            |_: &mut BTreeMap<String, Vec<u8>>| {},
        ),
        seconds,
    )
}

/// Publish this checkout's mutate state — the journal lines and the sealed
/// reach record the ref lacks — to `name` on `remote`, bounded by
/// [`mutate_prune`]. `mutate` is the schema state directory; `producer` is the
/// accountable identity every added entry carries.
///
/// # Errors
///
/// As [`publish`].
pub fn publish_mutate(
    (cache, fixture): (&crate::run_cache::ParseCache, &crate::rest::RunForge),
    remote: &str,
    repo: &Path,
    name: &str,
    mutate: &Path,
    producer: &str,
    seconds: i64,
) -> Result<Moved> {
    let stores = cache.stores();
    publish_with(
        (cache, fixture),
        remote,
        repo,
        name,
        || held_mutate(cache, fixture, remote, repo, name),
        (
            |theirs: &BTreeMap<String, Vec<u8>>| {
                mutate_additions(cache.files(), stores, mutate, theirs, producer, seconds)
            },
            |union: &mut BTreeMap<String, Vec<u8>>| mutate_prune(union, producer),
        ),
        seconds,
    )
}

/// A publish: what is added computed against what the ref already holds
/// (`read`), and the union shaped by `prune` before it is minted.
///
/// `additions` sees the remote's set and answers the entries this checkout adds
/// (producer entries included). It is asked again after a lost swap, so an
/// addition computed as "what the remote lacks" stays right when a rival moved
/// the ref. `prune` may drop entries from the union — compaction and a bound —
/// and is the only way anything leaves a ref: a rival's entry that lands between
/// the fetch and the swap makes the swap lose, and the retry re-unions it, so a
/// concurrent publisher's entry is never pruned unseen.
///
/// Only objects the ref does not already reach are sent.
///
/// # Errors
///
/// As [`publish`], or an `additions` that fails.
fn publish_with(
    (cache, fixture): (&crate::run_cache::ParseCache, &crate::rest::RunForge),
    remote: &str,
    repo: &Path,
    name: &str,
    read: impl Fn() -> Result<Held>,
    (additions, prune): (
        impl Fn(&BTreeMap<String, Vec<u8>>) -> Result<BTreeMap<String, Vec<u8>>>,
        impl Fn(&mut BTreeMap<String, Vec<u8>>),
    ),
    seconds: i64,
) -> Result<Moved> {
    let mut last = String::new();
    for _ in 0..CAS_TRIES {
        // A TIP THAT MOVED BETWEEN THE ADVERTISEMENT AND THE FETCH IS A LOST
        // RACE, as a refused swap is (conformance P4): the next try reads the
        // ref afresh. Only the bound ends the loop.
        let theirs = match read() {
            Ok(theirs) => theirs,
            Err(error) => {
                last = format!("{error:#}");
                continue;
            }
        };
        let local = additions(&theirs.set)?;
        match attempt(
            (cache, fixture),
            (remote, repo, name),
            theirs,
            local,
            &prune,
            true,
            seconds,
        )? {
            Ok(moved) => return Ok(moved),
            Err(reason) => last = reason,
        }
    }
    // THE SERVER'S LAST WORD, carried: a remote that refuses every swap for
    // a reason of its own (a rule, a hook) is not a race, and "run it again"
    // alone would send the reader round the same loop.
    Err(anyhow::anyhow!(
        "receipt publish: {name} refused each of {CAS_TRIES} swaps (last: {last}); run it again"
    ))
}

/// One union and swap onto `name`: `Ok(Ok(moved))` when it applied or there
/// was nothing to move, `Ok(Err(reason))` when the swap was refused.
fn attempt(
    (cache, fixture): (&crate::run_cache::ParseCache, &crate::rest::RunForge),
    (remote, repo, name): (&str, &Path, &str),
    theirs: Held,
    local: BTreeMap<String, Vec<u8>>,
    prune: &impl Fn(&mut BTreeMap<String, Vec<u8>>),
    receipts: bool,
    seconds: i64,
) -> Result<std::result::Result<Moved, String>> {
    {
        let mut union = theirs.set;
        // Local wins a name both hold: every name is content-keyed but a
        // claim's and a compatibility receipt's, and for those this checkout's
        // reading is the newer one.
        union.extend(local);
        prune(&mut union);
        // A RECEIPT SET pairs each receipt with its producer; the shared
        // store's rows carry their provenance inside the row (CLOUD-1544).
        let union = if receipts { paired(union) } else { union };
        let count = union
            .keys()
            .filter(|path| !path.starts_with("producer/"))
            .count();
        // NOTHING TO CARRY MINTS NO REF: an empty tree under a new ref says
        // nothing a reader could use, and would answer every pull with a fetch.
        if union.is_empty() && theirs.head == ZERO {
            return Ok(Ok(Moved {
                reference: name.to_owned(),
                commit: ZERO.to_owned(),
                count: 0,
            }));
        }
        let objects = tree_objects(&union)?;
        let root = objects
            .last()
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("receipt: a tree set with no root"))?;
        if root.id == theirs.root {
            return Ok(Ok(Moved {
                reference: name.to_owned(),
                commit: theirs.head,
                count,
            }));
        }
        let commit = commit_over(&root, count, &theirs.head, seconds)?;
        let new = commit.id.clone();
        // ONE COPY OF EACH OBJECT. Every producer entry is the same line, so
        // a set of N receipts names one producer blob N times, and a pack
        // carrying it N times is refused by a forge (`ng <ref> failed`) where a
        // local `receive-pack` accepts it. And none the ref already reaches.
        let mut seen = theirs.known.clone();
        let mut objects: Vec<Object> = objects
            .into_iter()
            .filter(|object| seen.insert(object.id.clone()))
            .collect();
        objects.push(commit);
        let pack = lease::pack_of(&objects)?;
        let update = Update {
            old: theirs.head,
            new: new.clone(),
            name: name.to_owned(),
        };
        // THE WAIT IS NAMED IN THE LAP RECORD BEFORE IT STARTS (conformance T2, T3).
        crate::recorder::record_wait_entry(
            &cache.clock(),
            &cache.env(),
            cache.stores(),
            cache.files(),
            repo,
            "push receipts",
        );
        match lease::swap(fixture, remote, &update, &pack)? {
            Outcome::Applied => {
                // The pushed set is this clone's newest reading: kept, so the
                // next fetch is answered from the odb.
                if crate::gitwrite::write_objects(&cache.env(), repo, &objects).is_ok() {
                    let _ = crate::gitwrite::set_ref(&cache.env(), repo, &cache_ref(name), &new);
                }
                Ok(Ok(Moved {
                    reference: name.to_owned(),
                    commit: new,
                    count,
                }))
            }
            Outcome::Rejected { reason } => Ok(Err(reason)),
        }
    }
}

/// Publish `entries` into slot `name` as a PATCH (CLOUD-1544): only the trees
/// on the new entries' paths are read and rewritten, every other subtree keeps
/// the id the slot already holds, and the pack carries only the new blobs, the
/// rewritten trees and the commit. A publish costs O(what it adds), never
/// O(what the slot holds), which `held_slot`'s full walk did. Every entry is
/// content-keyed, so a path the slot already holds takes this checkout's bytes,
/// as the union did. A lost swap is `Err`, and the caller tries the next slot.
fn publish_slot(
    cache: &crate::run_cache::ParseCache,
    fixture: &crate::rest::RunForge,
    run: &State,
    (remote, repo, name, store): (&str, &Path, &str, &str),
    entries: &BTreeMap<String, Vec<u8>>,
    seconds: i64,
) -> Result<std::result::Result<Moved, String>> {
    // THE SWAP IS THE OBSERVATION WHERE THIS CLONE HOLDS THE SLOT'S LAST TIP
    // (F3, F4): the push names `old`, so a tip that moved since is rejected
    // and nothing is written. The advertisement it replaces lists EVERY ref
    // the state repository holds, so each push cost grew with refs no push
    // touches (F3 read one more ref's line per round; F4's store holds
    // 10,000 branches). A rejection or a transport failure here falls through
    // to the observed path, whose answer is the authoritative one.
    match crate::git::resolve_ref(&cache.env(), repo, &cache_ref(name)) {
        Ok(Some(cached)) => {
            if let Ok(Ok(moved)) = publish_over(
                cache,
                fixture,
                (remote, repo, name, store),
                entries,
                seconds,
                &cached,
            ) {
                return Ok(Ok(moved));
            }
        }
        // A SLOT THIS PROCESS'S PULL LISTED AS ABSENT IS OBSERVED ABSENT (F3):
        // that listing is the observation, as the one below would be, so the
        // push swaps over zero at once. A slot made since is rejected and
        // the caller takes the next slot (conformance P4), as it would after
        // a fresh listing; the absence is spent, so the next push lists.
        Ok(None) if take_listed_absent(run, remote, name) => {
            return publish_over(
                cache,
                fixture,
                (remote, repo, name, store),
                entries,
                seconds,
                ZERO,
            );
        }
        _ => {}
    }
    // THE WAIT IS NAMED IN THE LAP RECORD BEFORE IT STARTS (conformance T2, T3).
    crate::recorder::record_wait_entry(
        &cache.clock(),
        &cache.env(),
        cache.stores(),
        cache.files(),
        repo,
        "read receipts",
    );
    let advertised = lease::advertise(fixture, remote, Service::UploadPack)?;
    publish_over(
        cache,
        fixture,
        (remote, repo, name, store),
        entries,
        seconds,
        advertised.head_of(name),
    )
}

/// Whether the last pull from `remote` listed slot `name` as absent; the
/// absence is spent, so it answers once.
fn take_listed_absent(run: &State, remote: &str, name: &str) -> bool {
    run.listed_absent.lock().is_ok_and(|mut listed| {
        listed
            .as_mut()
            .is_some_and(|(from, absent)| from == remote && absent.remove(name))
    })
}

/// [`publish_slot`] over the slot tip `observed` (`ZERO` for none): the
/// patch, the commit and the swap that expects `observed`.
fn publish_over(
    cache: &crate::run_cache::ParseCache,
    fixture: &crate::rest::RunForge,
    (remote, repo, name, store): (&str, &Path, &str, &str),
    entries: &BTreeMap<String, Vec<u8>>,
    seconds: i64,
    observed: &str,
) -> Result<std::result::Result<Moved, String>> {
    // A TIP THIS REPOSITORY ALREADY HOLDS IS NOT FETCHED AGAIN (F3): after
    // this process's own push, or a pull that brought it, the advertised
    // commit is in the odb, and objects are content-addressed, so the odb's
    // copy is the slot's. Fetching it cost a second advertisement and a pack
    // per push, which is what made a lap's traffic follow its push count.
    let body = |objects: &BTreeMap<String, Object>, id: &str, kind| {
        body_of(&cache.env(), objects, repo, id, kind)
    };
    let local_root = (observed != ZERO)
        .then(|| body(&BTreeMap::new(), observed, lease::ObjectKind::Commit).ok())
        .flatten()
        .and_then(|commit| lease::commit_tree(&commit).ok())
        .filter(|root| body(&BTreeMap::new(), root, lease::ObjectKind::Tree).is_ok());
    let (head, root, fetched) = if observed == ZERO {
        (ZERO.to_owned(), None, BTreeMap::new())
    } else if let Some(root) = local_root {
        (observed.to_owned(), Some(root), BTreeMap::new())
    } else {
        let fetched = lease::fetch(fixture, remote, repo, name)?;
        if !fetched.objects.is_empty()
            && crate::gitwrite::write_objects(&cache.env(), repo, &fetched.objects).is_ok()
        {
            let _ = crate::gitwrite::set_ref(&cache.env(), repo, &cache_ref(name), &fetched.head);
        }
        let objects: BTreeMap<String, Object> = fetched
            .objects
            .into_iter()
            .map(|object| (object.id.clone(), object))
            .collect();
        let commit = body(&objects, &fetched.head, lease::ObjectKind::Commit)?;
        let root = lease::commit_tree(&commit).map_err(|err| {
            anyhow::anyhow!("receipt: the published commit will not parse: {err}")
        })?;
        (fetched.head, Some(root), objects)
    };
    let read = |id: &str| body(&fetched, id, lease::ObjectKind::Tree);
    let items: Vec<(&str, &Vec<u8>)> = entries
        .iter()
        .filter(|(path, _)| path.contains('/'))
        .map(|(path, bytes)| (path.as_str(), bytes))
        .collect();
    let mut written = Vec::new();
    let mut bases = BTreeMap::new();
    let patched = patch_tree(root.as_deref(), &items, &read, (&mut written, &mut bases))?;
    if root.as_deref() == Some(patched.id.as_str()) {
        return Ok(Ok(Moved {
            reference: name.to_owned(),
            commit: head,
            count: 0,
        }));
    }
    written.push(patched.clone());
    let commit = commit_over(&patched, items.len(), &head, seconds)?;
    let new = commit.id.clone();
    let mut seen = std::collections::BTreeSet::new();
    let mut objects: Vec<Object> = written
        .into_iter()
        .filter(|object| seen.insert(object.id.clone()))
        .collect();
    objects.push(commit);
    // THIN: each rewritten tree a delta against the one the slot's tip holds.
    let pack = lease::thin_pack_of(&objects, &bases)?;
    let update = Update {
        old: head,
        new: new.clone(),
        name: name.to_owned(),
    };
    // THE WAIT IS NAMED IN THE LAP RECORD BEFORE IT STARTS (conformance T2, T3).
    crate::recorder::record_wait_entry(
        &cache.clock(),
        &cache.env(),
        cache.stores(),
        cache.files(),
        repo,
        "push receipts",
    );
    // K15, THE PACK BUILT AND THE SWAP NOT SENT (conformance X1–X4).
    batten_ambient::stop::at(&cache.env(), "K15");
    batten_ambient::stop::fail(&cache.env(), "K15")?;
    match lease::swap(fixture, remote, &update, &pack)? {
        Outcome::Applied => {
            if crate::gitwrite::write_objects(&cache.env(), repo, &objects).is_ok() {
                let _ = crate::gitwrite::set_ref(&cache.env(), repo, &cache_ref(name), &new);
                // A SWAP OVER WHAT THIS CLONE LAST PULLED LEAVES NOTHING UNSEEN
                // (conformance A1, A3b): the new tip is that pull plus this
                // clone's own rows, so the next lap's pull skips the slot.
                // Left behind, it read the clone's own push as news and spent
                // a second listing on it.
                let pulled = crate::git::resolve_ref(&cache.env(), repo, &pulled_ref(store, name))
                    .ok()
                    .flatten();
                let caught_up = match pulled {
                    Some(tip) => tip == update.old,
                    None => update.old == ZERO,
                };
                if caught_up {
                    let _ = crate::gitwrite::set_ref(
                        &cache.env(),
                        repo,
                        &pulled_ref(store, name),
                        &new,
                    );
                }
            }
            Ok(Ok(Moved {
                reference: name.to_owned(),
                commit: new,
                count: items.len(),
            }))
        }
        Outcome::Rejected { reason } => Ok(Err(reason)),
    }
}

/// The tree `root` (none for an empty one) with `items` written into it, by
/// paths relative to it: each directory an item names is read and rewritten,
/// every other entry kept by id. New blobs and trees go to `objects`.
fn patch_tree(
    root: Option<&str>,
    items: &[(&str, &Vec<u8>)],
    read: &impl Fn(&str) -> Result<Vec<u8>>,
    (objects, bases): (&mut Vec<Object>, &mut Bases),
) -> Result<Object> {
    let base = root
        .map(|id| read(id).map(|body| (id.to_owned(), body)))
        .transpose()?;
    let mut here: BTreeMap<String, lease::TreeEntry> = match &base {
        Some((_, body)) => entries(body)?
            .into_iter()
            .map(|entry| (entry.0.clone(), entry))
            .collect(),
        None => BTreeMap::new(),
    };
    let mut dirs: BTreeMap<&str, Vec<(&str, &Vec<u8>)>> = BTreeMap::new();
    for (path, bytes) in items {
        if let Some((dir, rest)) = path.split_once('/') {
            dirs.entry(dir).or_default().push((rest, bytes));
        } else {
            let blob = object(lease::ObjectKind::Blob, (*bytes).clone())?;
            here.insert(
                (*path).to_owned(),
                ((*path).to_owned(), blob.id.clone(), false),
            );
            objects.push(blob);
        }
    }
    for (dir, inner) in dirs {
        let existing = here
            .get(dir)
            .filter(|entry| entry.2)
            .map(|entry| entry.1.clone());
        let sub = patch_tree(
            existing.as_deref(),
            &inner,
            read,
            (&mut *objects, &mut *bases),
        )?;
        here.insert(dir.to_owned(), (dir.to_owned(), sub.id.clone(), true));
        objects.push(sub);
    }
    let mut listed: Vec<lease::TreeEntry> = here.into_values().collect();
    // GIT'S ORDER: a tree sorts as if its name ended in `/`.
    listed.sort_by(|a, b| {
        let key = |entry: &lease::TreeEntry| {
            let mut name = entry.0.clone().into_bytes();
            if entry.2 {
                name.push(b'/');
            }
            name
        };
        key(a).cmp(&key(b))
    });
    let patched = tree(&listed)?;
    if let Some(base) = base.filter(|(id, _)| *id != patched.id) {
        bases.insert(patched.id.clone(), base);
    }
    Ok(patched)
}

/// Each rewritten tree's id, and the id and body of the tree it replaced.
type Bases = BTreeMap<String, (String, Vec<u8>)>;

/// The shared store's slot refs (CLOUD-1544): a fixed set, so no ref is ever
/// named for a branch or a container and none needs deleting.
pub const SLOTS: u8 = 16;

/// Slot `n`'s ref.
#[must_use]
pub fn slot_ref(n: u8) -> String {
    format!("refs/heads/batten/store/{:02x}", n % SLOTS)
}

/// The variable that fixes the first slot a writer tries, for tests.
pub const SLOT_ENV: &str = "BATTEN_STORE_SLOT";

/// The slot this process tries first: [`SLOT_ENV`], else the low four bits of
/// a hash of its command line, so concurrent writers spread over the slots
/// and one process takes the same slot on every run.
#[must_use]
pub fn first_slot(cache: &crate::run_cache::ParseCache) -> u8 {
    cache
        .env()
        .var(SLOT_ENV)
        .and_then(|value| value.parse::<u8>().ok())
        // BY WHAT THE PROCESS IS, NOT WHICH PID IT GOT (CLOUD-3078): two steps
        // whose pids shared their low bits took one slot, and which steps did
        // changed from run to run. The command line is the same each run and
        // still spreads the steps of one lap across the slots.
        .unwrap_or_else(|| {
            let hash = std::env::args_os().fold(0xcbf2_9ce4_8422_2325_u64, |hash, arg| {
                arg.as_encoded_bytes()
                    .iter()
                    .chain(&[0])
                    .fold(hash, |hash, byte| {
                        (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3)
                    })
            });
            u8::try_from(hash & 0xf).unwrap_or(0)
        })
}

/// Every row the store has not exported, as the shared store names it:
/// `<table>/<first two hex of key>/<key hex>`, one blob per row.
/// The shared store's entries by path, and each row's (table, key) to mark.
type Unexported = (BTreeMap<String, Vec<u8>>, Vec<Mark>);

/// One row to mark exported: its table, key and value.
type Mark = (&'static str, Vec<u8>, Vec<u8>);

fn unexported_entries(
    units: &batten_facts::unit_store::Units,
    only: Option<&Batch>,
) -> Result<Unexported> {
    let mut entries = BTreeMap::new();
    let mut marks = Vec::new();
    for table in batten_facts::unit_store::TABLES {
        for row in units.unexported(table)? {
            if only.is_some_and(|batch| !batch.contains(&((*table).to_owned(), row.key.clone()))) {
                continue;
            }
            // A GROUP'S RECENCY IS THIS CONTAINER'S (conformance A1, A3b): `used`
            // restamps it once a process, so published it was the one push
            // every zero-change lap made. Never published, and never counted.
            if stays_local(table, &row.key) {
                continue;
            }
            let hex = batten_facts::digest::hex(&row.key);
            let shard = hex.get(..2).unwrap_or("00").to_owned();
            entries.insert(
                format!("{table}/{shard}/{hex}"),
                batten_facts::unit_store::encode_row(&row),
            );
            marks.push((*table, row.key, row.value));
        }
    }
    // A GROUP'S STAMP TRAVELS WITH ITS ROWS, NEVER ALONE: shared retention
    // orders groups by stamp (`retain_shared`), so a published group needs its
    // stamp in the store; a zero-change lap publishes no rows, so it still
    // pushes nothing (conformance A1, A3b). The count of unexported rows keeps
    // excluding stamps through `stays_local`.
    let published: std::collections::BTreeSet<(String, String)> = marks
        .iter()
        .filter_map(|(table, key, _)| {
            let row = units.row(table, key).ok().flatten()?;
            (*table != batten_facts::unit_store::GROUP).then_some((row.step, row.branch))
        })
        .collect();
    if !published.is_empty() {
        for row in units.unexported(batten_facts::unit_store::GROUP)? {
            let Some((group, _)) = batten_facts::unit_store::group_stamp(&row) else {
                continue;
            };
            if !published.contains(&group) {
                continue;
            }
            let hex = batten_facts::digest::hex(&row.key);
            let shard = hex.get(..2).unwrap_or("00").to_owned();
            entries.insert(
                format!("{}/{shard}/{hex}", batten_facts::unit_store::GROUP),
                batten_facts::unit_store::encode_row(&row),
            );
            marks.push((batten_facts::unit_store::GROUP, row.key, row.value));
        }
    }
    Ok((entries, marks))
}

/// Publish every row the store has not exported into one slot (CLOUD-1544):
/// starting at [`first_slot`], a lost swap takes the next slot and never
/// retries the same one, so no writer makes more than [`SLOTS`] attempts. A
/// swap is a union with the slot it observed, so no writer replaces another's
/// rows. What it pushed is marked exported.
///
/// # Errors
///
/// A remote that cannot be read, or one that refused every slot.
pub fn publish_rows(
    cache: &crate::run_cache::ParseCache,
    fixture: &crate::rest::RunForge,
    remote: &str,
    repo: &Path,
    units: &batten_facts::unit_store::Units,
    seconds: i64,
) -> Result<Moved> {
    publish_batch(
        (cache, fixture),
        &of_run(cache),
        remote,
        repo,
        units,
        seconds,
        None,
    )
}

/// One write's rows: (table, key) for each row it put.
type Batch = std::collections::BTreeSet<(String, Vec<u8>)>;

/// One row's key and value, borrowed, as a table's mark batch holds it.
type KeyValue<'a> = (&'a [u8], &'a [u8]);

/// A row changed while its batch was pushed: the run's next pass publishes
/// every unexported row.
fn rewritten_during_push(run: &State) {
    run.leftovers
        .store(true, std::sync::atomic::Ordering::SeqCst);
    run.dirty.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// [`publish_rows`] over the unexported rows of `only` (every unexported row
/// for `None`).
/// Records a pushed batch: its rows marked exported, then counted, then any
/// row rewritten while the push was in flight left for the next pass.
fn mark_pushed(run: &State, units: &batten_facts::unit_store::Units, marks: &[Mark]) {
    // ONE WRITE PER TABLE, NEVER ONE PER ROW: each write transaction costs a
    // sync to the latest commit, and a push of N rows marked row by row paid it
    // N times.
    let mut by_table: BTreeMap<&str, Vec<KeyValue<'_>>> = BTreeMap::new();
    for (table, key, value) in marks {
        by_table
            .entry(table)
            .or_default()
            .push((key.as_slice(), value.as_slice()));
    }
    for (table, pushed) in &by_table {
        let _ = units.mark_exported_unchanged(table, pushed);
    }
    // U1 COMES AFTER THE MARK (conformance X4): a run stopped there has its
    // pushed rows marked, so the next run pushes none of them again. Counted
    // before the marks, a stop left them unexported and the next run spent
    // itself re-pushing them.
    for (_, key, _) in marks {
        pushed_receipt(units, key);
    }
    // A ROW REWRITTEN DURING THIS PUSH STAYS UNEXPORTED, and this process's
    // next pass publishes it whole.
    if marks.iter().any(|(table, key, _)| {
        units
            .row(table, key)
            .ok()
            .flatten()
            .is_some_and(|row| !row.exported)
    }) {
        rewritten_during_push(run);
    }
}

fn publish_batch(
    (cache, fixture): (&crate::run_cache::ParseCache, &crate::rest::RunForge),
    run: &State,
    remote: &str,
    repo: &Path,
    units: &batten_facts::unit_store::Units,
    seconds: i64,
    only: Option<&Batch>,
) -> Result<Moved> {
    let (entries, marks) = unexported_entries(units, only)?;
    let refused = match publish_entries(
        cache,
        fixture,
        run,
        (remote, repo, &units.store_id()),
        &entries,
        seconds,
    )? {
        Ok(moved) => {
            mark_pushed(run, units, &marks);
            return Ok(moved);
        }
        Err(last) => last,
    };
    // EVERY SLOT REFUSED THE BATCH (conformance X13): a row the store rejects
    // every time would hold every later batch with it, and the lap would end
    // not green for an operator to clear. Each row is pushed alone. A row
    // refused alone on every slot, while another row of this process was
    // accepted, is the row the store rejects: it is dropped and counted.
    // Dropping loses only reuse: its unit runs again, so no skip goes
    // unjustified (I8). Where no row is accepted the store itself is refusing
    // (a token without write access), so nothing is dropped and every row
    // waits, unexported, for the next attempt.
    let mut moved = Moved {
        reference: String::new(),
        commit: ZERO.to_owned(),
        count: 0,
    };
    let mut rejected = Vec::new();
    // HALVES, NEVER ROW BY ROW (8 Dec, step 8): a refused batch was split into
    // single rows, so a backlog of N rows cost N round trips; the `2e5d61a`
    // lap pushed 377 one-row commits ("1 published") after its `ci` group and
    // held the lap there. A refused part splits in two until a part pushes or
    // is one row; a row refused ALONE is still X13's verdict, so the outcome
    // per row is unchanged and k bad rows cost about k·log₂ N pushes.
    let _ = writeln!(
        cache.stderr(),
        "receipt publish: {} rows refused as one batch ({refused}); halving",
        marks.len()
    );
    let path_of = |table: &str, key: &[u8]| {
        let hex = batten_facts::digest::hex(key);
        let shard = hex.get(..2).unwrap_or("00").to_owned();
        format!("{table}/{shard}/{hex}")
    };
    let mut pending: Vec<&[Mark]> = vec![marks.as_slice()];
    while let Some(part) = pending.pop() {
        let subset: BTreeMap<String, Vec<u8>> = part
            .iter()
            .filter_map(|(table, key, _)| {
                let path = path_of(table, key);
                entries.get(&path).map(|bytes| (path, bytes.clone()))
            })
            .collect();
        if subset.is_empty() {
            continue;
        }
        match publish_entries(
            cache,
            fixture,
            run,
            (remote, repo, &units.store_id()),
            &subset,
            seconds,
        )? {
            Ok(pushed) => {
                moved.count += pushed.count;
                moved.reference = pushed.reference;
                moved.commit = pushed.commit;
                for (table, key, value) in part {
                    let _ =
                        units.mark_exported_unchanged(table, &[(key.as_slice(), value.as_slice())]);
                    pushed_receipt(units, key);
                }
            }
            Err(reason) => {
                if let [(table, key, _)] = part {
                    rejected.push((table, key, reason));
                } else {
                    let (left, right) = part.split_at(part.len() / 2);
                    pending.push(right);
                    pending.push(left);
                }
            }
        }
    }
    // THIS PROCESS'S EARLIER PUSHES COUNT TOO: a last pass holding only the
    // refused rows has no row of its own accepted, yet the store took this
    // process's writes before it. AND A ROW THE STORE DECLINES IS ITS VERDICT
    // ON THAT ROW (conformance X13), dropped and counted even where it is all
    // this process holds: before a group's recency stayed local, a restamped
    // group row rode along and pushed, which alone kept this from reading a
    // refusal as contention. Only lost swaps, every one, mean run it again.
    let declined = rejected
        .iter()
        .any(|(_, _, reason)| reason.contains("declined"));
    if !declined && moved.count == 0 && run.pushed.load(std::sync::atomic::Ordering::Relaxed) == 0 {
        return Err(anyhow::anyhow!(
            "receipt publish: every one of {SLOTS} slots refused the swap (last: {refused}); run it again"
        ));
    }
    for (table, key, _) in rejected {
        run.dropped
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let _ = units.mark_exported(table, &[key.as_slice()]);
    }
    Ok(moved)
}

/// U1 (conformance X4): one receipt the store took, counted across the run's
/// processes, so a run can be stopped after exactly one more is pushed. A
/// step's slot or start record is no unit's verdict and is not counted.
fn pushed_receipt(units: &batten_facts::unit_store::Units, key: &[u8]) {
    if key.ends_with(b"\0pass") || key.ends_with(b"\0fail") {
        batten_ambient::stop::nth(&units.env(), "U1");
    }
}

/// `entries` into one slot: starting at [`first_slot`], a lost swap takes the
/// next slot and never retries the same one, so no writer makes more than
/// [`SLOTS`] attempts. The inner `Err` carries a refusal the store reported
/// when no slot took the entries.
///
/// # Errors
///
/// A transport failure on every slot: a store that could not be reached.
fn publish_entries(
    cache: &crate::run_cache::ParseCache,
    fixture: &crate::rest::RunForge,
    run: &State,
    (remote, repo, store): (&str, &Path, &str),
    entries: &BTreeMap<String, Vec<u8>>,
    seconds: i64,
) -> Result<std::result::Result<Moved, String>> {
    let start = first_slot(cache);
    let mut refused = None;
    let mut failed = None;
    for offset in 0..SLOTS {
        let name = slot_ref(start.wrapping_add(offset));
        if entries.is_empty() {
            return Ok(Ok(Moved {
                reference: name,
                commit: ZERO.to_owned(),
                count: 0,
            }));
        }
        // A SLOT WHOSE TIP MOVED UNDER ITS FETCH IS A LOST SWAP (conformance
        // P4): the next slot is tried, within the same bound.
        match publish_slot(
            cache,
            fixture,
            run,
            (remote, repo, &name, store),
            entries,
            seconds,
        ) {
            Ok(Ok(moved)) => return Ok(Ok(moved)),
            // A STORE RULE'S REFUSAL IS ITS VERDICT ON THE CONTENT, NOT A LOST
            // SWAP (conformance X13): every slot reads the same rows and refuses
            // them alike, so a hook's decline ends the round at once. Tried on
            // all sixteen, one refused row cost sixteen pushes per halving.
            Ok(Err(reason)) if reason.contains("hook declined") => return Ok(Err(reason)),
            Ok(Err(reason)) => refused = Some(reason),
            Err(error) => failed = Some(error),
        }
    }
    // A REFUSAL THE STORE REPORTED IS AN ANSWER; a transport failure on every
    // slot is not, and is never read as one: nothing is dropped for a store
    // that could not be reached.
    match (refused, failed) {
        (Some(reason), _) => Ok(Err(reason)),
        (None, Some(error)) => Err(error),
        (None, None) => Ok(Err(String::new())),
    }
}

/// What the drainer publishes from and to, set by [`arm`]: one clone and its
/// state remote at a time.
struct Drain {
    /// The environment, stores, files and clock of the run that armed it,
    /// remembering nothing of its own: holding the run itself would keep both
    /// alive for good, the run holding this drain.
    cache: crate::run_cache::ParseCache,
    /// The forge of the run that armed it: whose credential every push and
    /// pull of this drain carries, never another run's.
    fixture: crate::rest::RunForge,
    remote: String,
    repo: std::path::PathBuf,
    units: std::sync::Arc<batten_facts::unit_store::Units>,
}

/// One run's publishing state (CLOUD-2904, the trophy), kept on the run
/// ([`of_run`]) and dropped with it, by return or by unwind, as a killed
/// process's was. A drainer in flight holds its own handle, so a push it
/// started finishes against the run that started it.
#[derive(Default)]
pub(crate) struct State {
    /// The armed drain. RE-ARMED WHEN THE CLONE OR ITS REMOTE CHANGES (#1276).
    drain: std::sync::Mutex<Option<std::sync::Arc<Drain>>>,
    /// A row was written since the drainer last read the store.
    dirty: std::sync::atomic::AtomicBool,
    /// The one drainer, while it runs.
    worker: crate::exec::Coalesced,
    /// Checks now answering in this run ([`answer_only`]): while any is,
    /// nothing arms; an armed drain keeps pushing, as the lap's did.
    answering: std::sync::atomic::AtomicUsize,
    /// Set while the run pushes in its own call ([`pushing_alone`]): a wake
    /// marks the store dirty and starts no drainer, so one push is in flight.
    deferred: std::sync::atomic::AtomicBool,
    /// Set in the one process of a lap that exports: the step graph, between
    /// its groups ([`export_now`]).
    exports: std::sync::atomic::AtomicBool,
    /// Set once this run has put a row (CLOUD-1544 A6b): arming alone wakes
    /// the drainer too, and a run that only armed must never wait on it.
    wrote: std::sync::atomic::AtomicBool,
    /// Writes not yet pushed, in the order they were made, each its own batch.
    queue: std::sync::Mutex<std::collections::VecDeque<Batch>>,
    /// The next pass pushes every unexported row, not one batch: set at
    /// arming and after a failed push, so a row a batch could not push is
    /// never left.
    leftovers: std::sync::atomic::AtomicBool,
    /// Why this run's last failed push failed: what a lap refused for rows
    /// that never left says beside its count, so the refusal names its cause.
    last_failure: std::sync::Mutex<Option<String>>,
    /// Rows this run's drainer pushed, pass by pass. Not a counter the lap
    /// prints; the harness reads `pushed` from the store.
    pushed: std::sync::atomic::AtomicUsize,
    /// Rows the store refused alone on every slot, dropped rather than held
    /// (conformance X13's `dropped` counter).
    dropped: std::sync::atomic::AtomicUsize,
    /// The slots the last pull in this run listed as absent, and the remote it
    /// listed: [`publish_slot`]'s observation for a slot it holds no tip of.
    listed_absent: std::sync::Mutex<Option<(String, std::collections::BTreeSet<String>)>>,
    /// The run's forge ([`serve`]), which [`arm`] hands its drain: the
    /// store's open arms it with no fixture of its own to pass.
    forge: std::sync::Mutex<Option<crate::rest::RunForge>>,
}

/// [`State`] as the run's carrier keeps it: shared, so a drainer on the reactor
/// holds the run it was woken from.
#[derive(Default)]
struct OfRun(std::sync::Arc<State>);

/// `cache`'s run's own publishing state.
fn of_run(cache: &crate::run_cache::ParseCache) -> std::sync::Arc<State> {
    std::sync::Arc::clone(&cache.memo::<OfRun>().0)
}

/// A check answering in a run: the run arms no drainer until this drops.
#[must_use = "the check answers only while this lives"]
pub struct Answering(std::sync::Arc<State>);

impl std::fmt::Debug for Answering {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("Answering").finish_non_exhaustive()
    }
}

impl Drop for Answering {
    fn drop(&mut self) {
        self.0
            .answering
            .fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// The run's armed drain, if any.
fn armed(cache: &crate::run_cache::ParseCache) -> Option<std::sync::Arc<Drain>> {
    of_run(cache)
        .drain
        .lock()
        .ok()
        .and_then(|held| held.clone())
}

/// The run answers and does not publish (CLOUD-2904): [`arm`] installs no
/// drainer, so an unchanged `step check` pushes nothing, the leftovers of
/// every earlier process included (52M of its instructions). Its own rows stay
/// unexported in the local store, and the next publishing process's start
/// pushes them as leftovers, as it does a killed process's.
///
/// SCOPED TO THE CHECK (#1276): a lap whose graph asked one `step check` arms
/// its drainer again once that check has answered. A drain the lap already
/// armed goes on pushing meanwhile (conformance X6b's K5).
pub fn answer_only(cache: &crate::run_cache::ParseCache) -> Answering {
    let run = of_run(cache);
    run.answering
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    Answering(run)
}

/// Hand the run its forge (CLOUD-2904): the drain [`arm`] installs for it
/// pushes and pulls with this run's credential. `run` serves the one it
/// carries before any verb opens a store.
pub fn serve(cache: &crate::run_cache::ParseCache, fixture: &crate::rest::RunForge) {
    if let Ok(mut forge) = of_run(cache).forge.lock() {
        *forge = Some(fixture.clone());
    }
}

/// Arm publish-on-write for `cache`'s run over the store at `root`
/// (CLOUD-1544): the store's `put` wakes the drainer from now on, and rows a
/// killed process left unexported are pushed at once. Inert, and arming
/// nothing, where the state repository is unset or unusable, so an unset
/// `BATTEN_STATE_REPO` makes no network call.
pub fn arm(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    units: &std::sync::Arc<batten_facts::unit_store::Units>,
) {
    let run = of_run(cache);
    if run.answering.load(std::sync::atomic::Ordering::SeqCst) > 0 {
        return;
    }
    let env = cache.env();
    let served = run.forge.lock().ok().and_then(|forge| forge.clone());
    let fixture = served.unwrap_or_else(|| {
        crate::rest::RunForge::live()
            .with_env(env.clone().into_owned())
            .with_clock(cache.clock())
    });
    // A RUNNING LAP OF THIS CHECKOUT EXPORTS FOR IT (8 Dec): a hook or hand
    // call outside the lap writes the local store only, as a step inside it
    // does. Measured: 174 pushes in a lap's first 130 s while no unit had run,
    // every one from the session's own hook processes.
    // A GRAPH'S NODE NEVER PUSHES FROM ITS OWN PROCESS (17 Dec, the
    // hook-never-waits case): inside a lap its graph exports after each group,
    // and under a git hook (the hook manager marks every hook step a node) its rows
    // stay local for the next lap's start, as `joins_at_exit` already says.
    let node = env.var(crate::step::GRAPH_NODE).is_some();
    let lapping = lapping(
        super::in_this_lap(cache.cwd(), &env) || node,
        crate::lap_tree::live_target(&env, root).is_some(),
    );
    if !arms_here(
        lapping,
        run.exports.load(std::sync::atomic::Ordering::SeqCst),
    ) {
        return;
    }
    let value = env.var(crate::session::STATE_REPO_ENV);
    let origin = crate::git::remotes(&env, root)
        .unwrap_or_default()
        .into_iter()
        .find_map(|(name, url)| (name == "origin").then_some(url));
    let Remote::At(remote) = state_remote(value.as_deref(), origin.as_deref()) else {
        return;
    };
    let Ok(repo) = crate::git::store_git_dir(&env, root) else {
        return;
    };
    {
        let Ok(mut held) = run.drain.lock() else {
            return;
        };
        if held.as_ref().is_some_and(|drain| {
            drain.remote == remote && drain.repo == repo && drain.fixture == fixture
        }) {
            return;
        }
        *held = Some(std::sync::Arc::new(Drain {
            cache: cache.for_one_run(),
            fixture,
            remote,
            repo,
            units: std::sync::Arc::clone(units),
        }));
    }
    // THE WAKE HOLDS THIS RUN (AU14): a put after the run ended wakes this
    // run's drainer, never another's.
    let owner = std::sync::Arc::clone(&run);
    units.on_put(std::sync::Arc::new(move |table, keys| {
        wake_written(&owner, table, keys);
    }));
    // WHAT A KILLED PROCESS LEFT goes first, as one push of every row the
    // store holds unexported.
    run.leftovers
        .store(true, std::sync::atomic::Ordering::SeqCst);
    wake_run(&run);
}

/// Whether a process arms the drainer: everywhere outside a lap, and inside
/// one only in the process that exports for it.
///
/// A LAP EXPORTS A HANDFUL OF TIMES, NEVER ONCE PER RECEIPT (8 Dec). Every
/// step process armed its own drainer, and each write and each nextest pass
/// woke a push: one lap on #1276 made 428 `push receipts` and 192 `read
/// receipts` round trips to the state store. A row is durable in the local
/// store the moment it is written, so a step inside a lap writes there only,
/// and the graph exports everything unexported after each group
/// ([`export_now`]), as `land` does once more at the lap's end.
fn arms_here(in_lap: bool, exports: bool) -> bool {
    !in_lap || exports
}

/// Whether a process counts as inside a lap for [`arms_here`]: a step the lap
/// spawned, or any process of a checkout whose lap is running (8 Dec), whose
/// graph exports for it.
fn lapping(in_lap: bool, lap_running: bool) -> bool {
    in_lap || lap_running
}

/// Push every row the local store holds unexported, in one pass, and wait for
/// it: the step graph's export after each group, inside a lap.
pub fn export_now(cache: &crate::run_cache::ParseCache, root: &Path) {
    export_soon(cache, root);
    join(cache);
}

/// [`export_now`] without the wait: the drainer is woken to push every
/// unexported row and the caller goes on. A lap's graph calls it as each node
/// passes (conformance A8), so a receipt reaches a second container laping
/// the same head while its group still runs; wakes that land while a push is
/// in flight coalesce into the drainer's next pass, never one push each.
pub fn export_soon(cache: &crate::run_cache::ParseCache, root: &Path) {
    of_run(cache)
        .exports
        .store(true, std::sync::atomic::Ordering::SeqCst);
    // ARMED HERE, NOT ONLY BY THE STORE'S OPEN HOOK (conformance F6): a
    // library caller that installed no hook exports all the same. `arm` is
    // once per run.
    if let Some(units) = crate::record::open_units(cache.stores(), root) {
        arm(cache, root, &units);
    }
    wake_leftovers(cache);
}

/// The store's `on_put`: queue the write's rows as one batch, [`wake`], and
/// remember that a row was written.
fn wake_written(run: &std::sync::Arc<State>, table: &str, keys: &[&[u8]]) {
    run.wrote.store(true, std::sync::atomic::Ordering::SeqCst);
    if let Ok(mut queue) = run.queue.lock() {
        queue.push_back(
            keys.iter()
                .map(|key| (table.to_owned(), key.to_vec()))
                .collect(),
        );
    }
    wake_run(run);
}

/// [`join`], only in a process that wrote a row (CLOUD-1544 A6b).
///
/// A RECEIPT AND ITS RECORD LEAVE TOGETHER: a step wrote its receipt, the
/// drainer pushed it, then the step closed its record and exited before the
/// next pass, so a fresh container held the receipt and wrote the record
/// again (A6b measured `records=2`). A step that wrote waits for its rows; a
/// hit, which wrote nothing, still exits at once (no exit join: `main.rs`).
pub fn join_if_written(cache: &crate::run_cache::ParseCache) {
    if joins_at_exit(
        of_run(cache)
            .wrote
            .load(std::sync::atomic::Ordering::SeqCst),
        super::in_this_lap(cache.cwd(), &cache.env()),
    ) {
        join(cache);
    }
}

/// Whether a process waits for its written rows to reach the store before it
/// exits: only inside a lap, whose receipt and record leave together (A6b).
///
/// A GIT HOOK'S STEP NEVER WAITS ON THE NETWORK (8 Dec): the first `pre-push`
/// after a commit took 62.4 s, 58 s of it exporting two receipts after the
/// steps had answered. Its rows stay in the local store, `unpushed`, and the
/// next lap's start exports them.
fn joins_at_exit(wrote: bool, in_lap: bool) -> bool {
    wrote && in_lap
}

/// [`wake`] over every unexported row, not only queued writes: a run's
/// last pass (`land verify`'s end), which publishes a row a batch left
/// unexported because it changed during its push ([`publish_batch`]).
pub fn wake_leftovers(cache: &crate::run_cache::ParseCache) {
    let run = of_run(cache);
    run.leftovers
        .store(true, std::sync::atomic::Ordering::SeqCst);
    wake_run(&run);
}

/// Mark the run's store dirty and start its drainer if none runs. One push is
/// in flight at a time; a wake during it is drained by the same worker's next
/// pass.
pub fn wake(cache: &crate::run_cache::ParseCache) {
    wake_run(&of_run(cache));
}

/// [`wake`] for the run whose state `run` is.
fn wake_run(run: &std::sync::Arc<State>) {
    run.dirty.store(true, std::sync::atomic::Ordering::SeqCst);
    if run.deferred.load(std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    // THE DRAINER HOLDS THE RUN IT WAS WOKEN FROM (CLOUD-2904): it runs on the
    // reactor after this returns, and the run may have ended by then.
    let held = std::sync::Arc::clone(run);
    run.worker.wake(move || drain(&held));
}

/// Publish until no row was written since the last pass. A failed push leaves
/// its rows unexported, for the next wake or the next process's start.
fn drain(run: &State) {
    let Some(drain) = run.drain.lock().ok().and_then(|held| held.clone()) else {
        return;
    };
    // ONE PUSH PER WRITE, IN ORDER (CLOUD-3078): a pass that pushed whatever
    // was unexported when it read made the batching follow the timing of the
    // writes against the thread, so two laps of the same work pushed a
    // different number of times (F3, 552 bytes apart). Each write is pushed
    // as it was made; the same writes make the same pushes.
    while run.dirty.swap(false, std::sync::atomic::Ordering::SeqCst) {
        let push = |only: Option<&Batch>| {
            let seconds = i64::try_from(drain.fixture.clock().unix_seconds()).unwrap_or(i64::MAX);
            match publish_batch(
                (&drain.cache, &drain.fixture),
                run,
                &drain.remote,
                &drain.repo,
                &drain.units,
                seconds,
                only,
            ) {
                Ok(moved) => {
                    run.pushed
                        .fetch_add(moved.count, std::sync::atomic::Ordering::Relaxed);
                }
                Err(why) => {
                    if let Ok(mut last) = run.last_failure.lock() {
                        *last = Some(format!("{why:#}"));
                    }
                    run.leftovers
                        .store(true, std::sync::atomic::Ordering::SeqCst);
                }
            }
        };
        if run
            .leftovers
            .swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            push(None);
            if let Ok(mut queue) = run.queue.lock() {
                queue.clear();
            }
        }
        while let Some(batch) = run
            .queue
            .lock()
            .ok()
            .and_then(|mut queue| queue.pop_front())
        {
            push(Some(&batch));
        }
    }
}

/// Pull the shared store's rows another writer published since this
/// run armed (conformance P9): what a unit about to run asks first, so a
/// lap beside a shard pool drops what the pool has receipted. How many rows
/// arrived; `0` where nothing is armed or the store cannot be read, which
/// leaves the miss a miss.
#[must_use]
pub fn refresh(cache: &crate::run_cache::ParseCache) -> usize {
    armed(cache).map_or(0, |drain| {
        pull_rows(
            cache,
            &drain.fixture,
            &drain.remote,
            &drain.repo,
            &drain.units,
        )
        .unwrap_or(0)
    })
}

/// The run's last push failure, where one of its pushes has failed.
#[must_use]
pub fn last_push_failure(cache: &crate::run_cache::ParseCache) -> Option<String> {
    of_run(cache)
        .last_failure
        .lock()
        .ok()
        .and_then(|last| last.clone())
}

/// The `pushed` counter line, where the drainer was armed: a run with no
/// state repository prints none.
#[must_use]
pub fn pushed_line(cache: &crate::run_cache::ParseCache) -> Option<String> {
    armed(cache).map(|drain| {
        // `unpushed` (conformance T4, T5): rows still unexported after the
        // last drain, so a lap whose store never answered says how many of
        // its receipts wait in the local store for the next start.
        // NO `pushed` HERE (conformance P1c): a step child exits without
        // joining the drainer, so which process exports a row is timing, and
        // a per-process count summed over a lap moved with it. The harness
        // reads `pushed` from what the store gained.
        format!(
            "step counters unpushed={} dropped={}",
            unexported_receipts(&drain),
            of_run(cache)
                .dropped
                .load(std::sync::atomic::Ordering::Relaxed)
        )
    })
}

/// The shared store's rows, pulled once as a lap starts (CLOUD-3044,
/// conformance A2): a fresh container's lap lists every slot once and imports
/// what this clone lacks, so the records and receipts another container
/// published answer here without a `receipt pull` run by hand. `None`, and
/// no network call, where the state repository is unset or unusable; else
/// the rows imported, the listing counted in `record_listings`.
#[must_use]
pub fn pull_at_start(
    cache: &crate::run_cache::ParseCache,
    fixture: &crate::rest::RunForge,
    root: &Path,
) -> Option<usize> {
    let value = cache.env().var(crate::session::STATE_REPO_ENV);
    let origin = crate::git::remotes(&cache.env(), root)
        .unwrap_or_default()
        .into_iter()
        .find_map(|(name, url)| (name == "origin").then_some(url));
    let Remote::At(remote) = state_remote(value.as_deref(), origin.as_deref()) else {
        return None;
    };
    let repo = crate::git::store_git_dir(&cache.env(), root).ok()?;
    // OPENED HERE AND CLOSED ON RETURN, NEVER ARMED OR CACHED: redb allows one
    // open of a store at a time, and this verb's step processes open it next.
    // Through `open_units` the parent held it for the whole lap, and a step
    // that could not open the store died of it (F5: verify exited 3 after
    // 71 of 79 steps).
    let units = batten_facts::unit_store::open(
        &crate::record::units_path(cache.files(), &cache.env(), root).ok()?,
    )
    .ok()?;
    pull_rows(cache, fixture, &remote, &repo, &units).ok()
}

/// Run `push`, the caller's own push, with no drainer beside it, then drain
/// what it woke (#1276): ONE PUSH IN FLIGHT, IN ONE ORDER. The drainer and a
/// verb's own push raced, so the order of the store's requests, and which
/// push a failure landed on, followed timing (exit 0 or 3 for one input).
///
/// # Errors
///
/// As `push`.
pub fn pushing_alone<T>(
    cache: &crate::run_cache::ParseCache,
    push: impl FnOnce() -> Result<T>,
) -> Result<T> {
    join(cache);
    let run = of_run(cache);
    run.deferred
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let pushed = push();
    run.deferred
        .store(false, std::sync::atomic::Ordering::SeqCst);
    if pushed.is_ok() {
        join(cache);
    }
    pushed
}

/// Wait for the run's drainer, then drain once more here, so a wake that raced
/// the worker's last check is never lost.
pub fn join(cache: &crate::run_cache::ParseCache) {
    let run = of_run(cache);
    run.worker.join();
    // A STOP ON THE DRAINER ENDS ITS JOINER (CLOUD-2904): a kill there took
    // every thread at once, so the caller never went on to its own push and
    // wrote no record line past the drainer's `wait push receipts` (T2).
    cache.env().stops().reraise();
    drain(&run);
}

/// Wait for the run's push in flight, and make NO NEW PASS: how a caller that
/// outlives its run, where the binary would have exited, ends it.
pub fn settle(cache: &crate::run_cache::ParseCache) {
    of_run(cache).worker.join();
}

/// Each slot whose advertised tip this clone has not pulled, with that tip;
/// the absent slots are noted for [`LISTED_ABSENT`] on the way.
fn moved_slots(
    env: &batten_ambient::host::HostEnv,
    run: &State,
    (remote, repo, store): (&str, &Path, &str),
    advertised: &lease::Advertisement,
) -> Vec<(String, String)> {
    if let Ok(mut listed) = run.listed_absent.lock() {
        *listed = Some((
            remote.to_owned(),
            (0..SLOTS)
                .map(slot_ref)
                .filter(|name| advertised.head_of(name) == ZERO)
                .collect(),
        ));
    }
    (0..SLOTS)
        .map(slot_ref)
        .filter_map(|name| {
            let tip = advertised.head_of(&name).to_owned();
            let held = crate::git::resolve_ref(env, repo, &pulled_ref(store, &name))
                .ok()
                .flatten();
            (tip != ZERO && held.as_deref() != Some(tip.as_str())).then_some((name, tip))
        })
        .collect()
}

/// Pull the shared store's union into `units` (CLOUD-1544): one listing of
/// every slot, and a fetch only of a slot whose tip this clone does not
/// already hold. Each row is imported as exported, so it is never pushed back.
/// How many rows were imported.
///
/// # Errors
///
/// A remote that cannot be listed or a slot that cannot be fetched.
pub fn pull_rows(
    cache: &crate::run_cache::ParseCache,
    fixture: &crate::rest::RunForge,
    remote: &str,
    repo: &Path,
    units: &batten_facts::unit_store::Units,
) -> Result<usize> {
    // THE WAIT IS NAMED IN THE LAP RECORD BEFORE IT STARTS (conformance T2, T3).
    crate::recorder::record_wait_entry(
        &cache.clock(),
        &cache.env(),
        cache.stores(),
        cache.files(),
        repo,
        "read receipts",
    );
    // THE LISTING AND ITS FETCH ARE ONE READ (conformance E4): a rival's swap
    // between them orphans the tip that was listed, so a refused want lists
    // the slots again. What an attempt fetched is kept, so the next asks only
    // for the slots that moved since.
    let Pulled {
        moved,
        mut listings,
        blobs,
    } = lease::retry_moved(|| fetch_moved(cache, fixture, remote, repo, units))?;
    let mut count = 0;
    let env = cache.env();
    for (name, tip) in &moved {
        let Some(listing) = listings.remove(name) else {
            continue;
        };
        let mut missing = 0_usize;
        let mut unread = 0_usize;
        // ONE IMPORT PER TABLE, NOT PER ROW (CLOUD-3050): each `import` is a
        // durable commit, so an fsync. A chunk is concatenated records, so a
        // table's row blobs joined are one valid chunk.
        let mut by_table: BTreeMap<String, Vec<Vec<u8>>> = BTreeMap::new();
        // A MUTABLE TABLE'S HELD KEY IS NOT FINAL (CLOUD-1544 tombstones): a
        // released claim crosses as a tombstone over a key this store holds,
        // so its rows are settled, burial lists first, never skipped.
        let mut mutable: Vec<(bool, String, Vec<u8>, String)> = Vec::new();
        for (path, id) in listing {
            let Some((table, key)) = row_of(&path) else {
                continue;
            };
            if batten_facts::unit_store::MUTABLE.contains(&table) {
                let list = batten_facts::unit_store::is_burial_list(&key);
                mutable.push((!list, table.to_owned(), key, id));
                continue;
            }
            if let Some(held) = units.row(table, &key).ok().flatten()
                && !closes_owed(table, &held.value, || {
                    body_of(&cache.env(), &blobs, repo, &id, lease::ObjectKind::Blob)
                        .ok()
                        .and_then(|body| batten_facts::unit_store::decode_row(&body))
                        .map(|row| row.value)
                })
            {
                continue;
            }
            // A REVOCATION'S BURIAL LIST IS APPLIED, NOT JUST STORED (#1276): an
            // immutable table's held key is final to an import, so a revoked
            // row's old body is buried here when its list first arrives.
            if batten_facts::unit_store::is_burial_list(&key) {
                mutable.push((false, table.to_owned(), key, id));
                continue;
            }
            missing += 1;
            if let Ok(body) = body_of(&cache.env(), &blobs, repo, &id, lease::ObjectKind::Blob) {
                by_table.entry(table.to_owned()).or_default().push(body);
            } else {
                unread += 1;
            }
        }
        let imported = import_by_table(units, &by_table);
        mutable.sort();
        // SETTLED IS ITS OWN COUNT (5 Dec): a mutable row is never one of the
        // `missing`, so adding it to `imported` printed 4486 of 4485.
        let settled = mutable
            .iter()
            .filter(|(_, table, _, id)| {
                body_of(&cache.env(), &blobs, repo, id, lease::ObjectKind::Blob)
                    .ok()
                    .and_then(|body| batten_facts::unit_store::decode_row(&body))
                    .is_some_and(|row| {
                        if batten_facts::unit_store::MUTABLE.contains(&table.as_str()) {
                            units.settle(table, &row).unwrap_or(false)
                        } else {
                            units.import_burials(table, &row).unwrap_or(false)
                        }
                    })
            })
            .count();
        // THE SLOT COUNTS AS PULLED ONLY WHOLE (CLOUD-3044): a row that would
        // not read or import leaves the ref where it was, so the next pull
        // lists the slot again rather than skipping a row it never took.
        if unread == 0 && imported == missing {
            let _ = crate::gitwrite::set_ref(&env, repo, &pulled_ref(&units.store_id(), name), tip);
        }
        if missing > 0 || settled > 0 {
            let _ = writeln!(
                cache.stderr(),
                "receipt pull: {name} imported {imported} of {missing} missing rows, settled {settled}"
            );
        }
        count += imported + settled;
    }
    Ok(count)
}

/// What one listing of the shared store found moved, and its fetch.
struct Pulled {
    /// Each moved slot and the tip it was listed at.
    moved: Vec<(String, String)>,
    /// Each moved slot's blob paths with their object ids.
    listings: BTreeMap<String, BTreeMap<String, String>>,
    /// Every object the fetch answered with, keyed by id.
    blobs: BTreeMap<String, Object>,
}

/// One listing of every slot and the fetch of those that moved: the attempt
/// [`lease::retry_moved`] makes again while a listed tip is swapped away.
fn fetch_moved(
    cache: &crate::run_cache::ParseCache,
    fixture: &crate::rest::RunForge,
    remote: &str,
    repo: &Path,
    units: &batten_facts::unit_store::Units,
) -> Result<Pulled> {
    let advertised = lease::advertise(fixture, remote, Service::UploadPack)?;
    let env = cache.env();
    let moved = moved_slots(
        &env,
        &of_run(cache),
        (remote, repo, &units.store_id()),
        &advertised,
    );
    // THE WHOLE OF EVERY MOVED SLOT IN ONE FETCH, BLOBS INCLUDED (CLOUD-3050).
    // Measured on the 16-slot store (37,207 blobs): a request per blob ran 2.2
    // a second, hours for a fresh clone; 1,472 blob `want` lines in one request
    // drew a 408 after 10 s, because the forge checks each wanted blob's
    // reachability. A `want` per slot TIP is sixteen commits at most. Keys this
    // store already holds cost bytes in that pack, never a round trip.
    let listed = |slots: &[(String, String)], complete: bool| {
        slot_listings(&env, fixture, remote, repo, &advertised, slots, complete)
    };
    let (mut listings, mut blobs) = listed(&moved, false)?;
    // A CLONE THAT ONCE FETCHED `blob:none` (CLOUD-3050): the delta above
    // leaves out blobs its `have` commits reach, so every slot with a row whose
    // blob is in neither the answer nor the odb goes round once more, whole,
    // all in one request. Measured before this: `store/09` imported 5 of 3,378.
    let gapped: Vec<(String, String)> = moved
        .iter()
        .filter(|(name, _)| {
            listings
                .get(name)
                .is_some_and(|listing| blob_gap(&env, listing, &blobs, repo, units))
        })
        .cloned()
        .collect();
    let (whole, more) = listed(&gapped, true)?;
    listings.extend(whole);
    blobs.extend(more);
    Ok(Pulled {
        moved,
        listings,
        blobs,
    })
}

/// Whether a pulled step record CLOSES the owed one this store holds
/// (CLOUD-3044, conformance F5): a step's record is written owed at its start
/// and closed at its end under one key, and each write may go to another slot.
/// A held key is otherwise final to an import, so a pull that read the owed
/// copy's slot first kept it, and the fresh lap re-closed the record (F5: 59
/// of 79 records written where A2 says none). Closed supersedes owed; nothing
/// supersedes closed.
fn closes_owed(table: &str, held: &[u8], pulled: impl FnOnce() -> Option<Vec<u8>>) -> bool {
    let owed = |value: &[u8]| {
        value
            .split(|byte| *byte == b'\n')
            .any(|line| line == b"owed 1")
    };
    table == batten_facts::unit_store::STEP_AT_COMMIT
        && owed(held)
        && pulled().is_some_and(|value| !owed(&value))
}

/// Whether a row this pull needs has its blob in neither `blobs` (the fetch's
/// answer) nor `repo`'s odb (CLOUD-3050), so the slot must be fetched whole.
///
/// A row is needed when its table is MUTABLE (a held key may be superseded)
/// or this store does not hold its key. A held key in an immutable table is
/// never read, so its blob's absence is no gap.
fn blob_gap(
    env: &batten_ambient::host::HostEnv,
    listing: &BTreeMap<String, String>,
    blobs: &BTreeMap<String, Object>,
    repo: &Path,
    units: &batten_facts::unit_store::Units,
) -> bool {
    listing.iter().any(|(path, id)| {
        let Some((table, key)) = row_of(path) else {
            return false;
        };
        // A HELD OWED STEP RECORD IS NEEDED TOO: its pulled copy may close it
        // ([`closes_owed`]), which only its blob can say.
        let needed =
            batten_facts::unit_store::MUTABLE.contains(&table)
                || units.row(table, &key).ok().flatten().is_none_or(|held| {
                    closes_owed(table, &held.value, || Some(b"owed 0".to_vec()))
                });
        needed && !blobs.contains_key(id) && lease::odb_object(env, repo, id).is_err()
    })
}

/// Import each table's row chunks in one transaction, and how many rows
/// landed (CLOUD-3050).
///
/// A chunk is concatenated records, so a table's chunks joined are one valid
/// chunk and one durable commit. A batch that will not import is retried a row
/// at a time, so one unreadable row costs itself rather than its whole table.
fn import_by_table(
    units: &batten_facts::unit_store::Units,
    by_table: &BTreeMap<String, Vec<Vec<u8>>>,
) -> usize {
    let mut imported = 0;
    for (table, bodies) in by_table {
        if units.import(table, &bodies.concat()).is_ok() {
            imported += bodies.len();
            continue;
        }
        imported += bodies
            .iter()
            .filter(|body| units.import(table, body).is_ok())
            .count();
    }
    imported
}

/// A slot entry's table and key: `<table>/<shard>/<key hex>`.
fn row_of(path: &str) -> Option<(&str, Vec<u8>)> {
    let (table, rest) = path.split_once('/')?;
    let hex = rest.rsplit('/').next()?;
    if hex.len() % 2 != 0 {
        return None;
    }
    let key = (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok())
        .collect::<Option<Vec<u8>>>()?;
    Some((table, key))
}

/// Each slot's blob paths with their object ids, and every object the fetch
/// answered with, keyed by id.
type SlotListings = (
    BTreeMap<String, BTreeMap<String, String>>,
    BTreeMap<String, Object>,
);

/// Every `(slot, tip)` in `slots` fetched in ONE upload-pack request over the
/// held `advertised`, then each slot listed. The fetched objects are kept, so
/// the next exchange is a delta. `complete` asks for whole closures, as
/// [`lease::fetch_complete`] does.
///
/// ONE REQUEST FOR EVERY SLOT (8 Dec): the sixteen slots were fetched one by
/// one, each with its own advertisement and its own request, so a pull was up
/// to 33 round trips at 0.37–0.62 s an advertisement.
fn slot_listings(
    env: &batten_ambient::host::HostEnv,
    fixture: &crate::rest::RunForge,
    remote: &str,
    repo: &Path,
    advertised: &lease::Advertisement,
    slots: &[(String, String)],
    complete: bool,
) -> Result<SlotListings> {
    if slots.is_empty() {
        return Ok((BTreeMap::new(), BTreeMap::new()));
    }
    let wants: Vec<String> = slots.iter().map(|(_, tip)| tip.clone()).collect();
    let fetched = lease::fetch_heads(fixture, remote, repo, advertised, &wants, true, !complete)?;
    if fetched.is_empty() || crate::gitwrite::write_objects(env, repo, &fetched).is_ok() {
        for (name, tip) in slots {
            let _ = crate::gitwrite::set_ref(env, repo, &cache_ref(name), tip);
        }
    }
    let objects: BTreeMap<String, Object> = fetched
        .into_iter()
        .map(|object| (object.id.clone(), object))
        .collect();
    let listings = slots
        .iter()
        .map(|(name, tip)| Ok((name.clone(), slot_walk(env, &objects, repo, tip)?)))
        .collect::<Result<_>>()?;
    Ok((listings, objects))
}

/// Every blob path under the slot commit `head` with its object id, read from
/// `objects` first and the local odb after.
fn slot_walk(
    env: &batten_ambient::host::HostEnv,
    objects: &BTreeMap<String, Object>,
    repo: &Path,
    head: &str,
) -> Result<BTreeMap<String, String>> {
    let commit = body_of(env, objects, repo, head, lease::ObjectKind::Commit)?;
    let root = lease::commit_tree(&commit)
        .map_err(|err| anyhow::anyhow!("receipt: the slot commit will not parse: {err}"))?;
    let mut listing = BTreeMap::new();
    let mut pending = vec![(String::new(), root)];
    while let Some((prefix, id)) = pending.pop() {
        for (name, child, nested) in
            entries(&body_of(env, objects, repo, &id, lease::ObjectKind::Tree)?)?
        {
            let path = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}/{name}")
            };
            if nested {
                pending.push((path, child));
            } else {
                listing.insert(path, child);
            }
        }
    }
    Ok(listing)
}

/// The most passes [`retain_shared`] makes: each removes one group or reads a
/// slot a rival swapped first, so the cap only stops a store that never fits.
const RETAIN_PASSES: usize = 64;

/// Bring the shared store at or under `budget` bytes (CLOUD-1544), the rule
/// CLOUD-2979 sets for the local side: while the union of every slot's rows
/// is over, the (step, branch) group with the lowest stamp goes from every
/// slot holding it, never `own_branch`'s. The only order is the stamps; no
/// clock is read. A lost swap is read again on the next pass, and a kill
/// between swaps can only cause a re-run. Returns how many groups went.
///
/// # Errors
///
/// A remote that cannot be read or written.
pub fn retain_shared(
    cache: &crate::run_cache::ParseCache,
    fixture: &crate::rest::RunForge,
    (remote, repo): (&str, &Path),
    budget: u64,
    own_branch: &str,
    seconds: i64,
) -> Result<usize> {
    use batten_facts::unit_store::{decode_row, group_stamp};
    let mut removed = 0;
    for _ in 0..RETAIN_PASSES {
        // THE WAIT IS NAMED IN THE LAP RECORD BEFORE IT STARTS (conformance T2, T3).
        crate::recorder::record_wait_entry(
            &cache.clock(),
            &cache.env(),
            cache.stores(),
            cache.files(),
            repo,
            "read receipts",
        );
        let advertised = lease::advertise(fixture, remote, Service::UploadPack)?;
        let mut slots = Vec::new();
        for n in 0..SLOTS {
            let name = slot_ref(n);
            if advertised.head_of(&name) != ZERO {
                let held = held_slot(cache, fixture, remote, repo, &name, |_, _| true)?;
                slots.push((name, held));
            }
        }
        let mut total = 0_u64;
        let mut stamps: BTreeMap<(String, String), u64> = BTreeMap::new();
        for (_, held) in &slots {
            for (path, bytes) in &held.set {
                let Some(row) = decode_row(bytes) else {
                    continue;
                };
                if path.starts_with("group/") {
                    if let Some((group, stamp)) = group_stamp(&row) {
                        stamps.insert(group, stamp);
                    }
                } else {
                    total += u64::try_from(bytes.len()).unwrap_or(u64::MAX);
                }
            }
        }
        if total <= budget {
            return Ok(removed);
        }
        let Some(oldest) = stamps
            .iter()
            .filter(|((_, branch), _)| branch != own_branch)
            .min_by_key(|(_, stamp)| **stamp)
            .map(|(group, _)| group.clone())
        else {
            return Ok(removed);
        };
        let in_group = |path: &str, bytes: &[u8]| {
            decode_row(bytes).is_some_and(|row| {
                if path.starts_with("group/") {
                    group_stamp(&row).is_some_and(|(group, _)| group == oldest)
                } else {
                    (row.step.as_str(), row.branch.as_str())
                        == (oldest.0.as_str(), oldest.1.as_str())
                }
            })
        };
        for (name, held) in slots {
            let kept: BTreeMap<String, Vec<u8>> = held
                .set
                .iter()
                .filter(|(path, bytes)| !in_group(path, bytes))
                .map(|(path, bytes)| (path.clone(), bytes.clone()))
                .collect();
            if kept.len() != held.set.len() {
                let _ = replace_slot(cache, fixture, (remote, repo, &name), held, &kept, seconds)?;
            }
        }
        removed += 1;
    }
    Ok(removed)
}

/// Swap slot `name` from what `theirs` read to exactly `set`: the one write
/// that removes rows, where [`attempt`] only ever unions. Whether it applied.
fn replace_slot(
    cache: &crate::run_cache::ParseCache,
    fixture: &crate::rest::RunForge,
    (remote, repo, name): (&str, &Path, &str),
    theirs: Held,
    set: &BTreeMap<String, Vec<u8>>,
    seconds: i64,
) -> Result<bool> {
    let objects = tree_objects(set)?;
    let root = objects
        .last()
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("receipt: a tree set with no root"))?;
    let commit = commit_over(&root, set.len(), &theirs.head, seconds)?;
    let new = commit.id.clone();
    let mut seen = theirs.known.clone();
    let mut objects: Vec<Object> = objects
        .into_iter()
        .filter(|object| seen.insert(object.id.clone()))
        .collect();
    objects.push(commit);
    let pack = lease::pack_of(&objects)?;
    let update = Update {
        old: theirs.head,
        new: new.clone(),
        name: name.to_owned(),
    };
    // THE WAIT IS NAMED IN THE LAP RECORD BEFORE IT STARTS (conformance T2, T3).
    crate::recorder::record_wait_entry(
        &cache.clock(),
        &cache.env(),
        cache.stores(),
        cache.files(),
        repo,
        "push receipts",
    );
    let applied = matches!(
        lease::swap(fixture, remote, &update, &pack)?,
        Outcome::Applied
    );
    if applied && crate::gitwrite::write_objects(&cache.env(), repo, &objects).is_ok() {
        let _ = crate::gitwrite::set_ref(&cache.env(), repo, &cache_ref(name), &new);
    }
    Ok(applied)
}

/// Step receipts still unexported in the armed store, the `unpushed`
/// counter (conformance T4): one per unit a lap ran and could not push.
fn unexported_receipts(drain: &Drain) -> usize {
    drain
        .units
        .unexported(batten_facts::unit_store::STEP)
        .map_or(0, |rows| {
            // A RECEIPT, NOT ANY STEP ROW (conformance T4): the step
            // table also holds each checkout's slots and each step's
            // start record, which are no unit's verdict. A receipt's
            // address is `<step>\0<key>\0<pass|fail>` (A7), the reading
            // the store's own `refuse_unread` takes. Counted by "no `@`",
            // a lap whose store never answered reported 7 unpushed for
            // its 2 receipts.
            rows.iter()
                .filter(|row| row.key.ends_with(b"\0pass") || row.key.ends_with(b"\0fail"))
                .count()
        })
}

/// Rows still unexported in the armed store; `0` where nothing is armed.
#[must_use]
pub fn unexported_count(cache: &crate::run_cache::ParseCache) -> usize {
    armed(cache).map_or(0, |drain| {
        batten_facts::unit_store::TABLES
            .iter()
            .map(|table| {
                drain.units.unexported(table).map_or(0, |rows| {
                    rows.iter()
                        .filter(|row| !stays_local(table, &row.key))
                        .count()
                })
            })
            .sum()
    })
}

/// A row that never leaves this container, so no count of unexported rows
/// holds it: a checkout's slots, keyed by its own git dir, and a group's
/// recency, which orders only this store's retention (conformance A1, A3b,
/// X9). One predicate for publish and the count, so they cannot disagree.
fn stays_local(table: &str, key: &[u8]) -> bool {
    table == batten_facts::unit_store::GROUP
        || (table == batten_facts::unit_store::STEP && crate::record::is_checkout_slot(key))
        // A KEY WHOSE ENTRY NAME A REMOTE REFUSES (CLOUD-3099): a row's leaf is
        // `hex(key)`, and GitHub's fsck refuses a tree entry name over
        // [`MAX_ENTRY_NAME`] bytes (`largePathname`) and with it the whole
        // batch. Measured 8 Dec: every lap's entry export was refused and
        // halved, about 11 pushes, before its first stage. Kept local, the row
        // loses only reuse elsewhere, which is X13's outcome for it anyway.
        || key.len().saturating_mul(2) > MAX_ENTRY_NAME
}

/// The longest tree entry name a remote's fsck accepts (git's
/// `largePathname`, 4096 bytes).
const MAX_ENTRY_NAME: usize = 4096;

/// Whether a pulled step receipt's `value` parses as a receipt for `key`.
fn body_names_key(value: &[u8], key: &[u8]) -> bool {
    std::str::from_utf8(value)
        .ok()
        .and_then(crate::step::stored_key)
        .is_some_and(|stored| stored.as_bytes() == key)
}

/// File a pulled `step/<step>.<key>` entry into the step table, where no row
/// holds that key: a step receipt is content-keyed, so one already here is the
/// same fact. Whether a row was written.
fn step_into(units: &batten_facts::unit_store::Units, path: &str, bytes: &[u8]) -> bool {
    let Some((STEP, name)) = path.split_once('/') else {
        return false;
    };
    let Some((step, key)) = step_row(name).filter(|_| carried_step(name)) else {
        return false;
    };
    let Some(at) = bytes.iter().position(|byte| *byte == b'\n') else {
        return false;
    };
    let (Ok(commit), value) = (std::str::from_utf8(&bytes[..at]), &bytes[at + 1..]) else {
        return false;
    };
    // THE BODY MUST BE A RECEIPT FOR THE KEY ITS NAME CARRIES (CLOUD-2970
    // part 7): admitted on the name's shape alone, a body naming another key
    // was filed under this one and read as its hit's record.
    if !body_names_key(value, &key) {
        return false;
    }
    let mut row = step;
    row.push(0);
    row.extend_from_slice(&key);
    // THE ADDRESS IS (KEY, VERDICT) (conformance A7): an opposite verdict for
    // the same key is kept beside this one, never dropped as already present.
    row.push(0);
    row.extend_from_slice(
        crate::step::verdict_of(std::str::from_utf8(value).unwrap_or_default()).as_bytes(),
    );
    let table = batten_facts::unit_store::STEP;
    matches!(units.get(table, &row), Ok(None)) && units.put(table, &row, value, commit).is_ok()
}

/// Where a pulled receipt is materialised, and whether it is written.
///
/// A statement for `head` goes to the published store, replacing what is there
/// (it is the published store, never a local mint). A compatibility file or an
/// override goes where its local twin lives, and only where none is: a local
/// file is this checkout's own reading and a pulled one never displaces it —
/// except an ISSUED override a pulled SPENT one supersedes, which is the
/// direction that can only refuse a re-spend.
fn destination(
    files: &dyn crate::fsio::files::Files,
    path: &str,
    stores: &Stores,
    head: &str,
) -> Option<std::path::PathBuf> {
    let (receipts_dir, compat_dir) = (stores.receipts.as_path(), stores.compat.as_path());
    let (kind, name) = path.split_once('/')?;
    match kind {
        STATEMENT => {
            let (fingerprint, rest) = name.split_once('.')?;
            (rest == format!("{head}.json")).then(|| {
                receipts_dir
                    .join(crate::receipt::PUBLISHED_DIR)
                    .join(format!("{fingerprint}.json"))
            })
        }
        COMPAT => {
            let target = compat_dir.join(name);
            (!files.exists(&target)).then_some(target)
        }
        OVERRIDE => {
            let target = receipts_dir.join("overrides").join(name);
            let local = files.source_text(&target).ok().map(String::into_bytes);
            local.is_none_or(|bytes| !spent(&bytes)).then_some(target)
        }
        // A step receipt is a row, filed by `step_into`, never a file.
        _ => None,
    }
}

/// Pull `name` from `remote` into this checkout's stores. `branch` is the
/// branch `name` keys: another branch's claim on the ref is never written, so
/// one `claim --adopt-from` deleted stays deleted.
///
/// # Errors
///
/// A transport failure (could-not-look, exit `3`), or a store that cannot be
/// written.
pub fn pull(
    (cache, fixture): (&crate::run_cache::ParseCache, &crate::rest::RunForge),
    remote: &str,
    repo: &Path,
    name: &str,
    branch: &str,
    stores: &Stores,
    head: &str,
) -> Result<Moved> {
    let theirs = held(cache, fixture, remote, repo, name, &claim_of(branch))?;
    let mut count = 0;
    let units = batten_facts::unit_store::open(&stores.steps).ok();
    for (path, bytes) in &theirs.set {
        if let Some(units) = &units
            && step_into(units, path, bytes)
        {
            count += 1;
            continue;
        }
        let Some(target) = destination(cache.files(), path, stores, head) else {
            continue;
        };
        if let Some(parent) = target.parent() {
            cache.files().create_dir_all(parent)?;
        }
        cache.files().replace(&target, bytes)?;
        count += 1;
    }
    Ok(Moved {
        reference: name.to_owned(),
        commit: theirs.head,
        count,
    })
}

// ---------------------------------------------------------------------------
// THE MUTATE CARRY (CLOUD-1544 for #1276): the schema sweep's verdict journal
// and its sealed reach record, on a ref of their own.
//
// A REF OF THEIR OWN, `refs/heads/batten/mutate/<branch>`, because of size: the
// receipt set is kilobytes and is published at every step end, while #1276's
// journal held 281,351 lines and its reach record 92,506 files (815 MB). On one
// ref, every step's publish would fetch the whole record.
//
// THE JOURNAL TRAVELS AS CHUNKS, each named by the digest of its bytes and
// holding the lines the ref did not yet hold when it was minted. Two sessions
// each add a chunk; a lost swap re-reads and re-chunks; the union of chunks is
// the union of lines, so concurrent publishers lose nothing. Every publish
// compacts the union into one chunk (CLOUD-2979: no count bounds it), which
// is safe for the same reason: a chunk a rival adds between the fetch and the swap loses this
// swap, and the retry compacts it too.
//
// THE REACH RECORD TRAVELS SEALED OR NOT AT ALL: one gzipped tar of the
// record's directory, cut into parts under [`PART_BYTES`] (a forge refuses a
// blob over 100 MB), named `<sealed-digest>.<archive-digest>.<i>-of-<n>`, with
// `<sealed-digest>.<archive-digest>.at` holding the second it was sealed. Two
// producers sealing one tree mint two archives under two names, so their parts
// never mix. Only the newest whole archive stays: a pull unpacks the newest
// and nothing else ([`unpack_reach`]), so an older one is never read.
//
// AN IN-FLIGHT PARTIAL CARRIES ONLY SEALED RECORDS (CLOUD-2994): a stage still
// running publishes the records it has sealed as
// `<tree-digest>.partial-<k>.<archive-digest>.<i>-of-<n>`, `k` the finished
// count at the seal. A digest keeps its newest partial only until its whole
// archive lands, which deletes them all.
// ---------------------------------------------------------------------------

/// The ref namespace a branch's mutate state lives under.
pub const MUTATE_PREFIX: &str = "refs/heads/batten/mutate/";
/// Verdict-journal chunks, `<digest>.tsv`.
const VERDICTS: &str = "verdicts";
/// Sealed reach archives, in parts.
const REACH: &str = "reach";
/// The reach record's directory under the schema state.
const REACH_DIR: &str = "reach";
/// The file a finished reach run writes, holding the tree digest it sealed.
const SEALED: &str = "sealed";
/// The largest part a reach archive is cut into.
const PART_BYTES: usize = 48 << 20;

/// The ref a branch's mutate state lives at.
///
/// # Errors
///
/// [`UsageError`] when `branch` does not make a valid ref name.
pub fn mutate_reference(branch: &str) -> Result<String> {
    let name = format!("{MUTATE_PREFIX}{branch}");
    if !lease::is_ref_name(&name) {
        return Err(UsageError::raise(format!(
            "receipt: `{branch}` does not make a valid ref name for the mutate carry"
        )));
    }
    Ok(name)
}

/// The ONE mutate ref every branch publishes to and pulls from (CLOUD-2973
/// part 4): verdicts are content keys, reach archives are named by their
/// tree, and a recorded `since` commit is used only where it is in the
/// puller's own `base..head`, so nothing in it is a branch's alone.
pub const MUTATE_SHARED: &str = "refs/heads/batten/mutate-shared";

/// Each step's recorded passing commits, `since/<step>.<commit>`.
const SINCE: &str = "since";

/// A `since` entry's `(step, commit)`, where its name is one.
fn since_name(name: &str) -> Option<(&str, &str)> {
    let (step, commit) = name.rsplit_once('.')?;
    (crate::since::is_step(step) && crate::since::is_commit(commit)).then_some((step, commit))
}

/// The `since` entries the mutate store `mutate` holds that `theirs` lacks.
fn since_additions(
    files: &dyn crate::fsio::files::Files,
    mutate: &Path,
    theirs: &BTreeMap<String, Vec<u8>>,
) -> BTreeMap<String, Vec<u8>> {
    let mut added = BTreeMap::new();
    let Ok(steps) = files.read_dir_at(mutate.join(crate::since::DIR)) else {
        return added;
    };
    for step in steps.filter_map(std::result::Result::ok) {
        let Ok(step) = step.file_name().into_string() else {
            continue;
        };
        for commit in crate::since::recorded(files, mutate, &step) {
            let path = format!("{SINCE}/{step}.{commit}");
            if !theirs.contains_key(&path) {
                let at = files
                    .source_bytes_at(mutate.join(crate::since::DIR).join(&step).join(&commit))
                    .unwrap_or_default();
                added.insert(path, at);
            }
        }
    }
    added
}

/// Write every `since` entry `theirs` holds into the mutate store `mutate`.
fn since_pull(
    files: &dyn crate::fsio::files::Files,
    mutate: &Path,
    theirs: &BTreeMap<String, Vec<u8>>,
) -> usize {
    let mut count = 0;
    for (path, bytes) in theirs {
        let Some((step, commit)) = path.strip_prefix("since/").and_then(since_name) else {
            continue;
        };
        let seconds = std::str::from_utf8(bytes)
            .ok()
            .and_then(|text| text.trim().parse().ok())
            .unwrap_or(0);
        // THE MUTATE CARRY STILL READS THE DISK DIRECTLY (its own slice);
        // the since store takes the disk here until that slice lands.
        if !crate::since::recorded(files, mutate, step)
            .iter()
            .any(|held| held == commit)
            && crate::since::record(files, mutate, step, commit, seconds).is_ok()
        {
            count += 1;
        }
    }
    count
}

/// Keep the newest [`crate::since::KEPT`] `since` entries of each step.
fn since_prune(union: &mut BTreeMap<String, Vec<u8>>) {
    let mut by_step: BTreeMap<String, Vec<(i64, String)>> = BTreeMap::new();
    for (path, bytes) in union.iter() {
        if let Some((step, _)) = path.strip_prefix("since/").and_then(since_name) {
            let at = std::str::from_utf8(bytes)
                .ok()
                .and_then(|text| text.trim().parse().ok())
                .unwrap_or(0);
            by_step
                .entry(step.to_owned())
                .or_default()
                .push((at, path.clone()));
        }
    }
    for mut held in by_step.into_values() {
        if held.len() > crate::since::KEPT {
            held.sort();
            for (_, path) in &held[..held.len() - crate::since::KEPT] {
                union.remove(path);
            }
        }
    }
}

/// Whether a verdict chunk's name is the digest of its bytes.
fn verdict_chunk(name: &str, bytes: &[u8]) -> bool {
    name.strip_suffix(".tsv")
        .is_some_and(|stem| is_hex(stem, 32) && crate::tools::digest(bytes) == stem)
}

/// A reach entry's `(sealed, archive, part, partial)`, where `part` is
/// `Some((i, n))` for a part and `None` for the `.at` stamp, and `partial` is
/// `Some(k)` for an in-flight archive sealed at `k` finished records.
type ReachName<'n> = (&'n str, &'n str, Option<(usize, usize)>, Option<usize>);

/// The [`ReachName`] of a reach entry's file `name`, or `None` where it names none.
fn reach_name(name: &str) -> Option<ReachName<'_>> {
    let (sealed, rest) = name.split_once('.')?;
    let (partial, rest) = match rest.strip_prefix("partial-") {
        Some(rest) => {
            let (k, rest) = rest.split_once('.')?;
            let count: usize = k.parse().ok()?;
            // ONE SPELLING PER COUNT, as per part below.
            if count.to_string() != k {
                return None;
            }
            (Some(count), rest)
        }
        None => (None, rest),
    };
    let (archive, rest) = rest.split_once('.')?;
    if !is_hex(sealed, 64) || !is_hex(archive, 32) {
        return None;
    }
    if rest == "at" {
        return Some((sealed, archive, None, partial));
    }
    let (first, last) = rest.split_once("-of-")?;
    let (i, n): (usize, usize) = (first.parse().ok()?, last.parse().ok()?);
    // ONE SPELLING PER PART: `01-of-2` and `1-of-2` would be two names for one
    // part, and a union would keep both.
    (i >= 1 && i <= n && i.to_string() == first && n.to_string() == last).then_some((
        sealed,
        archive,
        Some((i, n)),
        partial,
    ))
}

/// The stem every file of one reach archive shares under `reach/`.
fn reach_stem(sealed: &str, id: &str, partial: Option<usize>) -> String {
    match partial {
        Some(k) => format!("{sealed}.partial-{k}.{id}"),
        None => format!("{sealed}.{id}"),
    }
}

/// Whether a mutate entry is admissible, judged as [`admissible`] judges a
/// receipt: on its name, and where the name is a content key, on its bytes.
fn admissible_mutate(path: &str, bytes: &[u8]) -> bool {
    let Some((kind, name)) = path.split_once('/') else {
        return false;
    };
    match kind {
        VERDICTS => verdict_chunk(name, bytes),
        SINCE => {
            since_name(name).is_some()
                && std::str::from_utf8(bytes).is_ok_and(|at| at.trim().parse::<i64>().is_ok())
        }
        REACH => reach_name(name).is_some_and(|(_, _, part, _)| {
            part.is_some()
                || std::str::from_utf8(bytes).is_ok_and(|at| at.trim().parse::<i64>().is_ok())
        }),
        PRODUCER => {
            producer_line(bytes)
                && name.split_once('.').is_some_and(|(kind, rest)| match kind {
                    VERDICTS => rest
                        .strip_suffix(".tsv")
                        .is_some_and(|stem| is_hex(stem, 32)),
                    REACH => reach_name(rest).is_some(),
                    _ => false,
                })
        }
        _ => false,
    }
}

/// The lines of a journal text, in order, each with its newline.
fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.split_inclusive('\n')
        .filter(|line| line.ends_with('\n'))
}

/// Every journal line `set`'s chunks hold.
fn held_lines(set: &BTreeMap<String, Vec<u8>>) -> std::collections::BTreeSet<String> {
    set.iter()
        .filter(|(path, _)| path.starts_with("verdicts/"))
        .flat_map(|(_, bytes)| {
            lines(&String::from_utf8_lossy(bytes))
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect()
}

/// The chunk entry for `text`, as `(path, bytes)`.
fn chunk(text: &str) -> Vec<(String, Vec<u8>)> {
    chunk_within(text, PART_BYTES)
}

/// `text`'s lines as verdict files of at most `limit` bytes each, a line never
/// split: a forge refuses one file over its own limit, and a journal one file
/// held reached 100.41 MB against GitHub's 100 MB (CLOUD-2959). A line longer
/// than `limit` is a file of its own.
fn chunk_within(text: &str, limit: usize) -> Vec<(String, Vec<u8>)> {
    let mut files = Vec::new();
    let mut part = String::new();
    for line in text.split_inclusive('\n') {
        if !part.is_empty() && part.len() + line.len() > limit {
            files.push(std::mem::take(&mut part));
        }
        part.push_str(line);
    }
    if !part.is_empty() {
        files.push(part);
    }
    files
        .into_iter()
        .map(|part| {
            let bytes = part.into_bytes();
            (
                format!("{VERDICTS}/{}.tsv", crate::tools::digest(&bytes)),
                bytes,
            )
        })
        .collect()
}

/// The sealed reach record under `mutate`, as `(sealed digest, archive bytes)`,
/// or `None` where there is none or it moved while it was read.
///
/// # Errors
///
/// A record that will not archive.
fn sealed_archive(
    files: &dyn crate::fsio::files::Files,
    stores: &dyn batten_facts::unit_store::Stores,
    mutate: &Path,
) -> Result<Option<(String, Vec<u8>)>> {
    let dir = mutate.join(REACH_DIR);
    let Ok(sealed) = files.source_text_at(dir.join(SEALED)) else {
        return Ok(None);
    };
    let sealed = sealed.trim().to_owned();
    if !is_hex(&sealed, 64) {
        return Ok(None);
    }
    let archive = tarred(files, stores, &dir, std::slice::from_ref(&dir))?;
    // MOVED WHILE READ: a sweep that re-sealed under this read made a mixed
    // archive. Left for the next step end, which reads it whole.
    let after = files.source_text_at(dir.join(SEALED)).unwrap_or_default();
    Ok((after.trim() == sealed).then_some((sealed, archive)))
}

/// Every file under each of `roots`, as one deterministic gzipped tar named
/// relative to `dir`: sorted paths, mtime 0, mode 0644.
///
/// # Errors
///
/// A file that cannot be read, or a root outside `dir`.
fn tarred(
    files: &dyn crate::fsio::files::Files,
    stores: &dyn batten_facts::unit_store::Stores,
    dir: &Path,
    roots: &[std::path::PathBuf],
) -> Result<Vec<u8>> {
    let store = dir.join(batten_facts::unit_store::REACH_FILE);
    let mut entries: BTreeMap<std::path::PathBuf, Vec<u8>> = BTreeMap::new();
    let mut pending = roots.to_vec();
    while let Some(next) = pending.pop() {
        // A ROOT MAY BE ONE FILE, a format a partial archive carries.
        if files.is_file(&next) && next != store {
            entries.insert(
                next.strip_prefix(dir)?.to_path_buf(),
                files.source_bytes_at(&next)?,
            );
            continue;
        }
        let Ok(listing) = files.read_dir_at(&next) else {
            continue;
        };
        for entry in listing.filter_map(std::result::Result::ok) {
            let path = entry.path();
            match entry.file_type()? {
                crate::fsio::files::Kind::Dir => pending.push(path),
                crate::fsio::files::Kind::File if path != store => {
                    entries.insert(
                        path.strip_prefix(dir)?.to_path_buf(),
                        files.source_bytes_at(&path)?,
                    );
                }
                crate::fsio::files::Kind::File | crate::fsio::files::Kind::Other => {}
            }
        }
    }
    // EACH FINISHED CASE IS A ROW (CLOUD-2979), archived as the files it was,
    // so a pull unpacks the same record either way.
    if stores.is_file(&store)
        && let Ok(units) = stores.open(&store)
    {
        for row in units
            .scan(batten_facts::unit_store::REACH)
            .unwrap_or_default()
        {
            let Ok(name) = std::str::from_utf8(&row.key) else {
                continue;
            };
            let record = dir.join(name);
            if !roots.iter().any(|root| root == dir || *root == record) || files.is_dir(&record) {
                continue;
            }
            for (file, bytes) in
                batten_facts::unit_store::unpack_files(&row.value).unwrap_or_default()
            {
                entries.insert(std::path::Path::new(name).join(file), bytes);
            }
        }
    }
    let gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    let mut tarred = tar::Builder::new(gz);
    for (relative, bytes) in &entries {
        let mut header = tar::Header::new_gnu();
        header.set_size(bytes.len() as u64);
        header.set_mode(0o644);
        header.set_mtime(0);
        header.set_cksum();
        tarred.append_data(&mut header, relative, bytes.as_slice())?;
    }
    Ok(tarred.into_inner()?.finish()?)
}

/// The in-flight archive of `records`, record directories under the reach
/// directory `reach` (CLOUD-2994): the same deterministic tar as a whole one,
/// holding only the records named, so no `sealed`, `tree`, `listed` or context
/// file travels and no `sealed` file is needed.
///
/// # Errors
///
/// A record that will not archive.
fn partial_archive(
    files: &dyn crate::fsio::files::Files,
    stores: &dyn batten_facts::unit_store::Stores,
    reach: &Path,
    records: &[std::path::PathBuf],
) -> Result<Vec<u8>> {
    // THE FORMATS TRAVEL WITH THE RECORDS (CLOUD-2784): a record names the
    // format its digest was taken in by key, and a puller with no such
    // `format-<key>.json` drops it as unreadable. Measured on a pulling
    // container: 16,769 sealed records, every one naming a format it lacked.
    let mut roots = records.to_vec();
    if let Ok(listing) = files.read_dir_at(reach) {
        roots.extend(
            listing
                .filter_map(std::result::Result::ok)
                .map(|entry| entry.path())
                .filter(|path| {
                    path.file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| {
                            name.starts_with("format-")
                                && std::path::Path::new(name)
                                    .extension()
                                    .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
                        })
                }),
        );
    }
    tarred(files, stores, reach, &roots)
}

/// Write one archive's parts and `.at` stamp into `added`.
fn add_archive(
    added: &mut BTreeMap<String, Vec<u8>>,
    (sealed, partial): (&str, Option<usize>),
    archive: &[u8],
    seconds: i64,
) {
    let id = crate::tools::digest(archive);
    let stem = reach_stem(sealed, &id, partial);
    let parts: Vec<&[u8]> = archive.chunks(PART_BYTES).collect();
    let n = parts.len();
    for (i, part) in parts.into_iter().enumerate() {
        added.insert(format!("{REACH}/{stem}.{}-of-{n}", i + 1), part.to_vec());
    }
    added.insert(
        format!("{REACH}/{stem}.at"),
        format!("{seconds}\n").into_bytes(),
    );
}

/// What the mutate ref gains from an unfinished stage (CLOUD-2994): the
/// in-flight archive of `records`, sealed under the reach directory `reach`
/// over `tree` at `k` finished records. Nothing where there are no records or
/// `tree`'s whole archive is already held: it supersedes every partial.
///
/// # Errors
///
/// No accountable producer, or a record that will not archive.
fn in_flight_additions(
    files: &dyn crate::fsio::files::Files,
    stores: &dyn batten_facts::unit_store::Stores,
    reach: &Path,
    theirs: &BTreeMap<String, Vec<u8>>,
    (tree, k, records): (&str, usize, &[std::path::PathBuf]),
    producer: &str,
    seconds: i64,
) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut added = BTreeMap::new();
    let whole = theirs.keys().any(|path| {
        path.strip_prefix("reach/")
            .and_then(reach_name)
            .is_some_and(|(held, _, _, partial)| held == tree && partial.is_none())
    });
    if is_hex(tree, 64) && !whole && !records.is_empty() {
        let archive = partial_archive(files, stores, reach, records)?;
        add_archive(&mut added, (tree, Some(k)), &archive, seconds);
    }
    produced_by(&added, producer)
}

/// Publish the sealed records of an unfinished reach stage to `name` on
/// `remote` (CLOUD-2994), bounded by [`mutate_prune`]. `reach` is the reach
/// directory, whose `tree` file names the digest the stage runs over; `k` the
/// finished count at the seal; `records` the sealed record directories.
///
/// # Errors
///
/// As [`publish`].
pub fn publish_reach_in_flight(
    cache: &crate::run_cache::ParseCache,
    fixture: &crate::rest::RunForge,
    (remote, repo, name): (&str, &Path, &str),
    reach: &Path,
    (k, records): (usize, &[std::path::PathBuf]),
    producer: &str,
    seconds: i64,
) -> Result<Moved> {
    let stores = cache.stores();
    let tree = cache
        .files()
        .source_text_at(reach.join("tree"))
        .unwrap_or_default();
    let tree = tree.trim();
    publish_with(
        (cache, fixture),
        remote,
        repo,
        name,
        || held_mutate(cache, fixture, remote, repo, name),
        (
            |theirs: &BTreeMap<String, Vec<u8>>| {
                in_flight_additions(
                    cache.files(),
                    stores,
                    reach,
                    theirs,
                    (tree, k, records),
                    producer,
                    seconds,
                )
            },
            |union: &mut BTreeMap<String, Vec<u8>>| mutate_prune(union, producer),
        ),
        seconds,
    )
}

/// What the mutate ref gains from this checkout, given what it holds:
/// one chunk of the journal lines it lacks, and the sealed reach record where
/// no archive for that seal is there yet. Producer entries included.
///
/// # Errors
///
/// No accountable producer, or a reach record that will not archive.
pub fn mutate_additions(
    files: &dyn crate::fsio::files::Files,
    stores: &dyn batten_facts::unit_store::Stores,
    mutate: &Path,
    theirs: &BTreeMap<String, Vec<u8>>,
    producer: &str,
    seconds: i64,
) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut added = since_additions(files, mutate, theirs);
    let journal = journal_rows(stores, mutate);
    let held = held_lines(theirs);
    let mut seen = std::collections::BTreeSet::new();
    let fresh: String = lines(&journal)
        .filter(|line| !held.contains(*line) && seen.insert(*line))
        .collect();
    if !fresh.is_empty() {
        added.extend(chunk(&fresh));
    }
    let sealed = files
        .source_text_at(mutate.join(REACH_DIR).join(SEALED))
        .unwrap_or_default();
    let sealed = sealed.trim();
    // A WHOLE ARCHIVE ONLY (CLOUD-2994): an in-flight partial of the same
    // digest never stands for the stage's whole record.
    let carried = theirs.keys().any(|path| {
        path.strip_prefix("reach/")
            .and_then(reach_name)
            .is_some_and(|(held, _, _, partial)| held == sealed && partial.is_none())
    });
    if is_hex(sealed, 64)
        && !carried
        && let Some((sealed, archive)) = sealed_archive(files, stores, mutate)?
    {
        add_archive(&mut added, (&sealed, None), &archive, seconds);
    }
    produced_by(&added, producer)
}

/// One complete reach archive a ref holds, whole or in flight.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Archive {
    /// The second its `.at` stamp holds.
    at: i64,
    /// The tree digest it was sealed over.
    sealed: String,
    /// Its own digest.
    id: String,
    /// How many parts it is cut into.
    n: usize,
    /// `Some(k)` for an in-flight partial sealed at `k` records.
    partial: Option<usize>,
}

impl Archive {
    /// The stem its files share under `reach/`.
    fn stem(&self) -> String {
        reach_stem(&self.sealed, &self.id, self.partial)
    }
}

/// Every complete reach archive in `set`, whole and partial, newest first by
/// `(stamp, k)`: equal stamps fall back to the larger `k`, and a whole archive
/// counts as larger than any partial.
fn reach_archives(set: &BTreeMap<String, Vec<u8>>) -> Vec<Archive> {
    let mut found = Vec::new();
    for (path, bytes) in set {
        let Some((sealed, id, None, partial)) = path.strip_prefix("reach/").and_then(reach_name)
        else {
            continue;
        };
        let Some(at) = std::str::from_utf8(bytes)
            .ok()
            .and_then(|at| at.trim().parse::<i64>().ok())
        else {
            continue;
        };
        let prefix = format!("reach/{}.", reach_stem(sealed, id, partial));
        let parts: Vec<(usize, usize)> = set
            .range(prefix.clone()..)
            .take_while(|(path, _)| path.starts_with(&prefix))
            .filter_map(|(path, _)| reach_name(path.strip_prefix("reach/")?)?.2)
            .collect();
        let Some(&(_, n)) = parts.first() else {
            continue;
        };
        let whole = parts.len() == n && parts.iter().all(|(_, of)| *of == n);
        if whole {
            found.push(Archive {
                at,
                sealed: sealed.to_owned(),
                id: id.to_owned(),
                n,
                partial,
            });
        }
    }
    found.sort_by(|a, b| {
        let key = |x: &Archive| (x.at, x.partial.unwrap_or(usize::MAX));
        key(b).cmp(&key(a)).then_with(|| b.id.cmp(&a.id))
    });
    found
}

/// Bound the mutate ref by what a pull reads, never by a count (CLOUD-2979):
/// the journal chunks compacted into one, and only the newest whole reach
/// archive, the one [`unpack_reach`] unpacks. The compacted chunk is this
/// publisher's, so `producer` is its producer.
pub fn mutate_prune(union: &mut BTreeMap<String, Vec<u8>>, producer: &str) {
    since_prune(union);
    let chunks: Vec<String> = union
        .keys()
        .filter(|path| path.starts_with("verdicts/"))
        .cloned()
        .collect();
    if chunks.len() > 1 {
        let mut seen = std::collections::BTreeSet::new();
        let mut text = String::new();
        for path in &chunks {
            if let Some(bytes) = union.remove(path) {
                for line in lines(&String::from_utf8_lossy(&bytes)) {
                    if seen.insert(line.to_owned()) {
                        text.push_str(line);
                    }
                }
            }
        }
        if let Ok(produced) = produced_by(&chunk(&text).into_iter().collect(), producer) {
            union.extend(produced);
        }
    }
    // THE NEWEST WHOLE ARCHIVES, AND A PARTIAL ONLY WHILE ITS TREE HAS NONE
    // (CLOUD-2994): a whole archive supersedes every partial of its digest,
    // and of a digest still in flight only the newest partial stays.
    let archives = reach_archives(union);
    let wholes: std::collections::BTreeSet<&str> = archives
        .iter()
        .filter(|archive| archive.partial.is_none())
        .map(|archive| archive.sealed.as_str())
        .collect();
    let dropped: Vec<(String, String)> = archives
        .iter()
        .filter(|archive| archive.partial.is_none())
        .skip(1)
        .map(|archive| (archive.sealed.clone(), archive.id.clone()))
        .collect();
    let mut newest = std::collections::BTreeSet::new();
    let kept_partials: Vec<(String, String, usize)> = archives
        .iter()
        .filter_map(|archive| Some((archive, archive.partial?)))
        .filter(|(archive, _)| {
            !wholes.contains(archive.sealed.as_str()) && newest.insert(archive.sealed.clone())
        })
        .map(|(archive, k)| (archive.sealed.clone(), archive.id.clone(), k))
        .collect();
    union.retain(|path, _| {
        let name = path
            .strip_prefix("reach/")
            .or_else(|| path.strip_prefix("producer/reach."));
        let Some((sealed, id, _, partial)) = name.and_then(reach_name) else {
            return true;
        };
        match partial {
            Some(k) => kept_partials
                .iter()
                .any(|(kept, kept_id, at)| kept == sealed && kept_id == id && *at == k),
            None => !dropped
                .iter()
                .any(|(gone, gone_id)| gone == sealed && gone_id == id),
        }
    });
}

/// Read `remote`'s mutate ref `name`, through [`admissible_mutate`].
fn held_mutate(
    cache: &crate::run_cache::ParseCache,
    fixture: &crate::rest::RunForge,
    remote: &str,
    repo: &Path,
    name: &str,
) -> Result<Held> {
    held_by(cache, fixture, remote, repo, name, admissible_mutate)
}

/// Merge the reach records `pulled` holds into the local reach directory
/// `local`, record by record (CLOUD-2959 part 4): a pulled record goes in where
/// `local` has none of that name, or has one naming no provenance; a local
/// record that names its provenance is never overwritten. How many went in.
///
/// SOUND BECAUSE NOTHING MERGED IS TRUSTED UNREAD: a merged record may have
/// been sealed over another tree, so a merge that adds one clears `local`'s
/// `sealed` marker, and the next sweep verifies every record through
/// `carry_forward` rather than resuming the store whole.
///
/// # Errors
///
/// A directory cannot be read, or a record cannot be moved into place.
fn merge_reach(
    files: &dyn crate::fsio::files::Files,
    local: &Path,
    pulled: &Path,
) -> Result<usize> {
    files.create_dir_all_at(local)?;
    let proven = |dir: &Path| {
        files
            .lines_at(dir.join("depends"))
            .is_ok_and(|mut lines| lines.any(|line| line.is_ok_and(|line| line.starts_with('P'))))
    };
    let mut merged = 0;
    for entry in files.read_dir_at(pulled)? {
        let from = entry?.path();
        // THE FORMATS COME IN WITH THE RECORDS (CLOUD-2959): a record names the
        // format its digest was taken in, and only record directories were
        // moved, so a pulling container held every record and could read none
        // ("held 0 of 20 sealed; dropped 20 unreadable format"). A format is
        // content-named, so one already held is the same file.
        if files.is_file(&from)
            && let Some(name) = from.file_name().and_then(|name| name.to_str())
            && name.starts_with("format-")
            && std::path::Path::new(name)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        {
            let to = local.join(name);
            if !files.exists(&to) {
                files.rename(&from, &to)?;
            }
            continue;
        }
        if !files.is_dir(&from) || !files.exists(&from.join("case")) || !proven(&from) {
            continue;
        }
        let Some(name) = from.file_name() else {
            continue;
        };
        let to = local.join(name);
        if files.exists(&to) && proven(&to) {
            continue;
        }
        let _ = files.remove_dir_all(&to);
        files.rename(&from, &to)?;
        merged += 1;
    }
    if merged > 0 {
        let _ = files.remove_file_at(local.join(SEALED));
    }
    Ok(merged)
}

/// Unpack the newest complete reach archive `set` holds, whole or in flight,
/// into the schema state `mutate`: a whole one renamed into an empty, unsealed
/// reach directory; anything else — and a partial always (CLOUD-2994), even
/// into an empty one — merged record by record. A partial carries no `sealed`
/// file, so it never marks the local store sealed. How many went in.
///
/// # Errors
///
/// An archive that will not unpack, or a record that cannot be moved.
fn unpack_reach(
    files: &dyn crate::fsio::files::Files,
    set: &BTreeMap<String, Vec<u8>>,
    mutate: &Path,
) -> Result<usize> {
    let dir = mutate.join(REACH_DIR);
    let Some(newest) = reach_archives(set).into_iter().next() else {
        return Ok(0);
    };
    let stem = newest.stem();
    let mut archive = Vec::new();
    for part in 1..=newest.n {
        if let Some(bytes) = set.get(&format!("reach/{stem}.{part}-of-{}", newest.n)) {
            archive.extend_from_slice(bytes);
        }
    }
    if crate::tools::digest(&archive) != newest.id {
        return Ok(0);
    }
    // AN ARCHIVE ALREADY MERGED IS NOT UNPACKED AGAIN (8 Dec): a pull of an
    // unchanged store untarred all of it — 72,721 file operations, 58.1 s of
    // a 91.4 s `receipt pull` — and merged none (`reach 0`).
    let merged_mark = mutate.join(REACH_MERGED);
    let held = files.source_text_at(&merged_mark).ok();
    if already_merged(held.as_deref(), &newest.id) {
        return Ok(0);
    }
    let staging = mutate.join(format!("{REACH_DIR}.pulling"));
    let _ = files.remove_dir_all(&staging);
    files.create_dir_all_at(&staging)?;
    unpack_through(files, &archive, &staging)?;
    // EVERY PULL IS MERGED RECORD BY RECORD (CLOUD-2970 part 7), an empty
    // local store included: renamed in whole, a pulled archive kept its own
    // `sealed` and every record it carried, proven or not, and was resumed
    // with no per-record check.
    files.create_dir_all_at(&dir)?;
    let merged = merge_reach(files, &dir, &staging)?;
    let _ = files.remove_dir_all(&staging);
    // Written only after the merge returned whole, so a kill mid-merge leaves
    // the mark unwritten and the next pull merges again.
    let _ = files.replace_at(&merged_mark, &newest.id);
    Ok(merged)
}

/// Unpack the gzipped tar `archive` under `into`, through `files`: `tar`'s own
/// `unpack` writes the host's disk whatever filesystem the run carries.
///
/// An entry's path is read as `tar` reads it: a root or `.` part is dropped and
/// an entry naming `..` is skipped. Only files and directories are written, so
/// no link in a pulled archive can lead a later write out of `into`.
///
/// # Errors
///
/// An archive that does not read, or a file that cannot be written.
fn unpack_through(
    files: &dyn crate::fsio::files::Files,
    archive: &[u8],
    into: &Path,
) -> Result<()> {
    use std::path::Component;
    let mut packed = tar::Archive::new(flate2::read::GzDecoder::new(archive));
    for entry in packed.entries()? {
        let mut entry = entry?;
        let named = entry.path()?.into_owned();
        if named.components().any(|part| part == Component::ParentDir) {
            continue;
        }
        let to = named
            .components()
            .filter(|part| matches!(part, Component::Normal(_)))
            .fold(into.to_path_buf(), |to, part| to.join(part));
        let kind = entry.header().entry_type();
        if kind == tar::EntryType::Directory {
            files.create_dir_all(&to)?;
        } else if kind == tar::EntryType::Regular {
            if let Some(parent) = to.parent() {
                files.create_dir_all(parent)?;
            }
            let mut out = files.create(&to)?;
            crate::stream::pump(&mut entry, &mut [&mut out])?;
        }
    }
    Ok(())
}

/// The file naming the last reach archive merged whole, by its digest.
const REACH_MERGED: &str = "reach.merged";

/// Whether the reach archive `id` was already merged whole: the mark names it.
fn already_merged(held: Option<&str>, id: &str) -> bool {
    held.is_some_and(|held| held.trim() == id)
}

/// The verdict journal the schema state `mutate` holds, as the text its
/// lines make: every row of its store's `verdict` table (CLOUD-2979).
fn journal_rows(stores: &dyn batten_facts::unit_store::Stores, mutate: &Path) -> String {
    let store = mutate.join(batten_facts::unit_store::REACH_FILE);
    if !stores.is_file(&store) {
        return String::new();
    }
    stores
        .open(&store)
        .ok()
        .and_then(|units| units.scan(batten_facts::unit_store::VERDICT).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|row| String::from_utf8_lossy(&row.value).into_owned())
        .collect()
}

/// The verdict lines of `theirs` (a journal, appended in order, the last line
/// for a key winning) that are NEWER than what `local` (one row per key, the
/// `verdict` table's) holds: per key, theirs' last line when the key is not
/// held, or when the held line occurs in theirs before a later one. A held line
/// theirs never names is this checkout's own, unpublished, and is kept.
///
/// KEYED, NOT BY LINE (8 Dec): the table keeps one line per key, the journal
/// every line ever appended, so each superseded journal line was "missing"
/// locally on every pull. Measured: one tip, `6a2d001`, imported all 26,733
/// lines on 24 laps, and the stale ones, written in journal order over held
/// keys, could put an older verdict back over a newer one.
fn newer_verdicts(local: &str, theirs: &str) -> String {
    use batten_facts::unit_store::verdict_key;
    let held: BTreeMap<String, &str> = lines(local).map(|line| (verdict_key(line), line)).collect();
    let mut by_key: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for line in lines(theirs) {
        by_key.entry(verdict_key(line)).or_default().push(line);
    }
    let mut fresh = String::new();
    for (key, journal) in &by_key {
        let Some(last) = journal.last() else {
            continue;
        };
        let newer = match held.get(key) {
            None => true,
            Some(mine) => journal
                .iter()
                .rposition(|line| line == mine)
                .is_some_and(|at| at + 1 < journal.len() && last != mine),
        };
        if newer {
            fresh.push_str(last);
        }
    }
    fresh
}

/// Pull `name`'s mutate state from `remote` into the schema state `mutate`.
///
/// The journal gains every line a chunk holds that it does not: appended, never
/// rewritten, so a line this checkout journaled is never lost and a sweep that
/// is appending as this runs loses nothing either. The reach record is written
/// only where there is none — no `sealed` file and nothing left over — from the
/// newest whole archive, checked against its own digest, unpacked beside the
/// record's directory and moved into place, so a reader sees all of it or none.
///
/// `count` is journal lines appended plus archives unpacked.
///
/// # Errors
///
/// A transport failure (could-not-look, exit `3`), or a store that cannot be
/// written.
pub fn pull_mutate(
    cache: &crate::run_cache::ParseCache,
    fixture: &crate::rest::RunForge,
    remote: &str,
    repo: &Path,
    name: &str,
    mutate: &Path,
) -> Result<Moved> {
    let stores = cache.stores();
    let theirs = held_mutate(cache, fixture, remote, repo, name)?;
    let local = journal_rows(stores, mutate);
    let text: String = theirs
        .set
        .iter()
        .filter(|(path, _)| path.starts_with("verdicts/"))
        .map(|(_, bytes)| String::from_utf8_lossy(bytes).into_owned())
        .collect();
    let fresh = newer_verdicts(&local, &text);
    let mut count = lines(&fresh).count();
    if !fresh.is_empty() {
        let units = stores
            .open(&mutate.join(batten_facts::unit_store::REACH_FILE))
            .map_err(|error| anyhow::anyhow!("mutate pull: {error:?}"))?;
        // ONE TRANSACTION FOR THE WHOLE PULL (CLOUD-3050): a `put` per verdict
        // was a durable commit, so an fsync, per row.
        let keyed: Vec<(String, &str)> = lines(&fresh)
            .map(|line| (batten_facts::unit_store::verdict_key(line), line))
            .collect();
        let rows: Vec<(&[u8], &[u8])> = keyed
            .iter()
            .map(|(key, line)| (key.as_bytes(), line.as_bytes()))
            .collect();
        units
            .put_many(batten_facts::unit_store::VERDICT, &rows, "-")
            .map_err(|error| anyhow::anyhow!("mutate pull: {error}"))?;
    }
    let verdicts = count;
    let reach = unpack_reach(cache.files(), &theirs.set, mutate)?;
    let since = since_pull(cache.files(), mutate, &theirs.set);
    count += reach + since;
    // EACH PART COUNTED APART (8 Dec): one tip, `6a2d001`, reported 26,733
    // on every pull, before and after verdicts were judged per key, and the
    // single sum could not say which part repeated.
    let _ = writeln!(
        cache.stderr(),
        "mutate pull: verdicts {verdicts} reach {reach} since {since}"
    );
    Ok(Moved {
        reference: name.to_owned(),
        commit: theirs.head,
        count,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    /// What a run is publishing is that run's: a clone of its carrier is the
    /// same run, and another run in the process shares none of it.
    ///
    /// Fails by: the state kept anywhere two runs both read, so a check
    /// answering in one keeps the other from arming, and one run's drain
    /// carries the other's credential.
    #[test]
    fn two_runs_in_one_process_publish_apart() {
        use std::sync::atomic::Ordering::SeqCst;
        let [one, two] = [(); 2].map(|()| crate::run_cache::ParseCache::off());
        let answering =
            |cache: &crate::run_cache::ParseCache| super::of_run(cache).answering.load(SeqCst);
        let served = |cache: &crate::run_cache::ParseCache| {
            super::of_run(cache).forge.lock().unwrap().is_some()
        };
        super::serve(&one, &crate::rest::RunForge::live());
        let check = super::answer_only(&one);
        assert_eq!(
            [answering(&one), answering(&one.clone()), answering(&two)],
            [1, 1, 0]
        );
        assert_eq!(
            [served(&one), served(&one.clone()), served(&two)],
            [true, true, false]
        );
        drop(check);
        assert_eq!(
            answering(&one),
            0,
            "the run arms again once it has answered"
        );
    }

    /// A SWAPPED SLOT IS CACHED UNDER THE RUN'S CEILING (26 Dec, ring LR1,
    /// CLOUD-2904): after a swap applies, the slot's objects and its cache ref
    /// are written into the repository the run's own environment finds.
    ///
    /// Fails by: `replace_slot` handing git the process slot instead of
    /// `cache.env()` — the fenced run then walks past its ceiling and caches
    /// the slot in a repository its run cannot see.
    #[test]
    fn a_swapped_slot_is_cached_under_the_runs_ceiling() {
        batten_core::lease::supply_local_writes(batten_core::lease::LocalWrites {
            write_objects: batten_core::gitwrite::write_objects,
            compare_and_swap_ref: batten_core::gitwrite::compare_and_swap_ref,
        });
        let top = crate::scratch::scratch("receipts-slot-ceiling");
        let cached = |case: &str, fenced: bool| {
            let remote = top.join(case).join("remote.git");
            crate::gitwrite::init_bare_on_main(&remote).unwrap();
            let root = top.join(case).join("repo");
            crate::gitwrite::init_on_main(&root).unwrap();
            crate::gitwrite::commit_paths(&root, &[], "fixture").unwrap();
            let nested = root.join("a").join("b");
            std::fs::create_dir_all(&nested).unwrap();
            let open = batten_ambient::host::HostEnv::default().sealed();
            let env = if fenced {
                open.clone().set(
                    "GIT_CEILING_DIRECTORIES",
                    root.join("a").display().to_string(),
                )
            } else {
                open.clone()
            };
            let cache = crate::run_cache::ParseCache::off()
                .with_host_env(env)
                .with_stores(std::sync::Arc::new(
                    batten_facts::unit_store::InMemory::default(),
                ));
            let theirs = super::Held {
                head: super::ZERO.to_owned(),
                root: String::new(),
                set: std::collections::BTreeMap::new(),
                known: std::collections::BTreeSet::new(),
            };
            let set = std::collections::BTreeMap::from([("receipt".to_owned(), b"x\n".to_vec())]);
            let remote = format!("file://{}", remote.display());
            let name = "refs/heads/slot";
            assert!(
                super::replace_slot(
                    &cache,
                    &crate::rest::RunForge::live(),
                    (&remote, &nested, name),
                    theirs,
                    &set,
                    0,
                )
                .unwrap(),
                "the premise: the swap applies"
            );
            crate::git::resolve_ref(&open, &root, &super::cache_ref(name))
                .unwrap()
                .is_some()
        };
        assert!(
            cached("open", false),
            "the premise: an unfenced run caches the slot"
        );
        assert!(
            !cached("fenced", true),
            "the run's own ceiling fences the repository"
        );
    }

    /// A WRITER'S FIRST SLOT IS READ FROM ITS RUN'S ENVIRONMENT (AU30): two
    /// runs stating different slots each start at their own, so neither reads
    /// the process's environment nor the other's. Fails by: the read put back
    /// on the process slot, where neither stated value is visible.
    #[test]
    fn a_writers_first_slot_is_its_runs_own() {
        let run = |slot: &str| {
            crate::run_cache::ParseCache::off()
                .with_host_env(batten_ambient::host::HostEnv::default().set(super::SLOT_ENV, slot))
        };
        assert_eq!(super::first_slot(&run("3")), 3);
        assert_eq!(super::first_slot(&run("11")), 11);
    }

    /// A PULLED STATEMENT FOR THIS HEAD IS FILED WHERE THE PUBLISHED ARM READS,
    /// and one for another head is filed nowhere (N1; moved from
    /// `lap_scenarios` by CLOUD-2904). Fails by: the head comparison dropped,
    /// so a second container answers from another commit's receipt, or the
    /// statement filed outside the published store, so it answers nothing.
    #[test]
    fn a_pulled_statement_lands_in_the_published_store_only_for_this_head() {
        let stores = super::Stores {
            receipts: std::path::PathBuf::from("/s/receipts"),
            compat: std::path::PathBuf::from("/g/compat"),
            steps: std::path::PathBuf::from("/g/units.redb"),
            mutate: std::path::PathBuf::from("/s/mutate"),
        };
        let files = crate::fsio::memory::Memory::default();
        assert_eq!(
            super::destination(&files, "statement/fp.head1.json", &stores, "head1"),
            Some(
                std::path::PathBuf::from("/s/receipts")
                    .join(crate::receipt::PUBLISHED_DIR)
                    .join("fp.json")
            )
        );
        assert_eq!(
            super::destination(&files, "statement/fp.head2.json", &stores, "head1"),
            None,
            "another head's receipt is not filed"
        );
    }

    /// A PULLED FILE NEVER DISPLACES ITS LOCAL TWIN, and the twin is looked up
    /// in the filesystem the pull is handed. Fails by: the twin read off the
    /// disk, so a checkout whose store is elsewhere overwrites its own spent
    /// override and its compatibility files with the remote's.
    #[test]
    fn a_local_twin_in_the_handed_store_keeps_a_pulled_file_out() {
        use crate::fsio::files::Files as _;
        let stores = super::Stores {
            receipts: std::path::PathBuf::from("/s/receipts"),
            compat: std::path::PathBuf::from("/g/compat"),
            steps: std::path::PathBuf::from("/g/units.redb"),
            mutate: std::path::PathBuf::from("/s/mutate"),
        };
        let files = crate::fsio::memory::Memory::default();
        let compat = format!("{}/claim.main", super::COMPAT);
        let spent_override = format!("{}/a.json", super::OVERRIDE);
        assert!(super::destination(&files, &compat, &stores, "h").is_some());
        assert!(super::destination(&files, &spent_override, &stores, "h").is_some());
        files.create_dir_all(&stores.compat).unwrap();
        files
            .replace(&stores.compat.join("claim.main"), b"local\n")
            .unwrap();
        files
            .create_dir_all(&stores.receipts.join("overrides"))
            .unwrap();
        let mut record = crate::admission::Record::issue(crate::admission::Binding {
            rule: "r".to_owned(),
            verdict: "v".to_owned(),
            subject: "s".to_owned(),
            anchor: crate::admission::Anchor::Call {
                head: "0123456789abcdef".to_owned(),
            },
            epoch: "e".to_owned(),
            answers: std::collections::BTreeMap::new(),
            prev: None,
            author: "a".to_owned(),
        });
        record.state = crate::admission::State::Spent;
        files
            .replace(
                &stores.receipts.join("overrides").join("a.json"),
                &batten_facts::json::to_vec(&record).unwrap(),
            )
            .unwrap();
        assert_eq!(
            super::destination(&files, &compat, &stores, "h"),
            None,
            "a local compatibility file is kept"
        );
        assert_eq!(
            super::destination(&files, &spent_override, &stores, "h"),
            None,
            "a local spent override is kept"
        );
    }

    /// A SPENT OVERRIDE CARRIES ITS WHOLE CHAIN, an unspent link included, and
    /// an issued record nothing spent names stays home.
    ///
    /// Fails by: carrying only spent records, so a chain whose oldest link was
    /// issued and never spent lands pointing at nothing, and every later
    /// admission on that subject reads chain-broken on the pulling checkout.
    #[test]
    fn a_spent_override_carries_its_unspent_ancestor() {
        use crate::admission::{Anchor, Binding, Record, State};
        use crate::fsio::files::Files as _;
        // THE SET IS READ FROM THE FILESYSTEM IT IS HANDED: an in-memory store
        // the disk does not hold.
        // The step table is a redb file `local_set` opens (and creates), so its
        // root is a scratch directory; the receipts live only in memory there.
        let files = crate::fsio::memory::Memory::default();
        let dir = crate::scratch::scratch("receipts-override-chain");
        let receipts = dir.join("receipts");
        let overrides = receipts.join("overrides");
        files.create_dir_all(&overrides).unwrap();
        let binding = |prev: Option<&Record>| Binding {
            rule: "protected-mutation".to_owned(),
            verdict: "path write refused".to_owned(),
            subject: "policy/a.rego Edit".to_owned(),
            anchor: Anchor::Call {
                head: "0123456789abcdef".to_owned(),
            },
            epoch: "epoch-1".to_owned(),
            answers: std::collections::BTreeMap::new(),
            prev: prev.map(|record| record.admission.clone()),
            author: "a".to_owned(),
        };
        let root = Record::issue(binding(None));
        let mut child = Record::issue(binding(Some(&root)));
        child.state = State::Spent;
        let mut loose = Record::issue(binding(None));
        loose.binding.subject = "policy/b.rego Edit".to_owned();
        loose = Record::issue(loose.binding);
        for record in [&root, &child, &loose] {
            files
                .replace(
                    &overrides.join(format!("{}.json", record.admission)),
                    &batten_facts::json::to_vec(record).unwrap(),
                )
                .unwrap();
        }
        let stores = super::Stores {
            receipts,
            compat: dir.join("compat"),
            steps: dir.join("units.redb"),
            mutate: dir.join("mutate"),
        };
        assert!(
            super::local_set(&crate::fsio::disk::Disk, &stores, "main").is_empty(),
            "the disk holds none of it"
        );
        let set = super::local_set(&files, &stores, "main");
        let carried = |record: &Record| {
            set.contains_key(&format!("{}/{}.json", super::OVERRIDE, record.admission))
        };
        assert!(carried(&child), "the spent record travels");
        assert!(carried(&root), "and the unspent link it names");
        assert!(
            !carried(&loose),
            "an issued record nothing spent names stays"
        );
    }

    /// Fails by: a row whose leaf name a remote's fsck refuses
    /// (`largePathname`, CLOUD-3099) offered for export, so the whole batch is
    /// refused; or a key at the limit kept back.
    #[test]
    fn a_key_whose_entry_name_a_remote_refuses_stays_local() {
        use super::{MAX_ENTRY_NAME, stays_local};
        let step = batten_facts::unit_store::STEP;
        let at_limit = vec![b'a'; MAX_ENTRY_NAME / 2];
        let over = vec![b'a'; MAX_ENTRY_NAME / 2 + 1];
        assert!(!stays_local(step, &at_limit), "a key at the limit exports");
        assert!(stays_local(step, &over), "a longer key stays local");
    }

    /// Fails by: a step inside a lap arming its own drainer (428 pushes in
    /// one lap, 8 Dec), the lap's exporting graph not arming, or a step
    /// outside any lap left unexported.
    #[test]
    fn inside_a_lap_only_the_exporting_process_arms() {
        use super::arms_here;
        assert!(arms_here(false, false), "outside a lap every process arms");
        assert!(!arms_here(true, false), "a lap's step writes locally only");
        assert!(arms_here(true, true), "the lap's graph exports");
    }

    /// Fails by: a hook outside the lap arming while a lap of its checkout
    /// runs (174 pushes in 130 s with no unit run, 8 Dec), or a hook with no
    /// lap running left unexported.
    #[test]
    fn a_running_lap_exports_for_its_checkouts_hooks() {
        use super::{arms_here, lapping};
        assert!(
            !arms_here(lapping(false, true), false),
            "the lap exports for it"
        );
        assert!(
            arms_here(lapping(false, false), false),
            "no lap: the hook exports"
        );
        assert!(lapping(true, false), "a step inside a lap is lapping");
    }

    /// Fails by: an archive merged whole unpacked again on every pull (58.1 s
    /// of a 91.4 s pull, 8 Dec), a new archive skipped, or no mark read as
    /// merged.
    #[test]
    fn a_merged_reach_archive_is_not_unpacked_again() {
        use super::already_merged;
        assert!(already_merged(Some("abc\n"), "abc"));
        assert!(!already_merged(Some("abc"), "def"), "a new archive merges");
        assert!(!already_merged(None, "abc"), "nothing merged yet");
    }

    /// Fails by: a superseded journal line imported on every pull (26,733 a
    /// lap, 8 Dec), an older verdict written back over a newer held one, a
    /// newer published verdict skipped, or this checkout's unpublished one
    /// overwritten.
    #[test]
    fn a_pull_imports_only_verdicts_newer_than_the_held_row() {
        use super::newer_verdicts;
        let journal = "k1\tsurvived\tm1\nk1\tcaught\tm1\nk2\tcaught\tm2\n";
        // Held at the journal's last line: nothing to import, ever.
        assert_eq!(
            newer_verdicts("k1\tcaught\tm1\nk2\tcaught\tm2\n", journal),
            ""
        );
        // Held at a superseded line: the last line comes in, once.
        assert_eq!(
            newer_verdicts("k1\tsurvived\tm1\nk2\tcaught\tm2\n", journal),
            "k1\tcaught\tm1\n"
        );
        // Not held: the last line only, never the superseded one.
        assert_eq!(
            newer_verdicts("k2\tcaught\tm2\n", journal),
            "k1\tcaught\tm1\n"
        );
        // Held, unpublished (theirs never names it): kept.
        assert_eq!(
            newer_verdicts("k1\tunviable\tm1\nk2\tcaught\tm2\n", journal),
            ""
        );
    }

    /// Fails by: a closed record kept over by a held owed one, an owed one
    /// taken over a held closed one, or the rule reaching another table.
    #[test]
    fn a_pulled_closed_step_record_supersedes_a_held_owed_one() {
        use batten_facts::unit_store::{STEP, STEP_AT_COMMIT};
        let owed = b"tree t\nowed 1\nseq 1\n".to_vec();
        let closed = b"tree t\nowed 0\nseq 2\n".to_vec();
        assert!(super::closes_owed(STEP_AT_COMMIT, &owed, || Some(
            closed.clone()
        )));
        assert!(!super::closes_owed(STEP_AT_COMMIT, &closed, || Some(
            owed.clone()
        )));
        assert!(!super::closes_owed(STEP_AT_COMMIT, &owed, || Some(
            owed.clone()
        )));
        assert!(!super::closes_owed(STEP_AT_COMMIT, &owed, || None));
        assert!(!super::closes_owed(STEP, &owed, || Some(closed.clone())));
    }

    /// Fails by: a partial reach archive carrying the records it names but not
    /// the formats they were taken in, so every pulled record reads as an
    /// unreadable format and the selection holds 0 (CLOUD-2784).
    #[test]
    fn a_partial_archive_carries_the_formats_its_records_name() {
        let memory = std::sync::Arc::new(batten_fsio::memory::Memory::new());
        let reach = memory.scratch("receipts-partial-formats").join("reach");
        memory.create_dir_all_at(reach.join("case-a")).unwrap();
        memory
            .write_at(reach.join("case-a").join("tested"), "k1\tdigest\n")
            .unwrap();
        memory.write_at(reach.join("format-k1.json"), "{}").unwrap();
        memory.write_at(reach.join("sealed"), "tree\n").unwrap();
        let archive = super::partial_archive(
            &*memory,
            &batten_facts::unit_store::InMemory::over(memory.clone()),
            &reach,
            &[reach.join("case-a")],
        )
        .unwrap();
        let mut names: Vec<String> =
            tar::Archive::new(flate2::read::GzDecoder::new(archive.as_slice()))
                .entries()
                .unwrap()
                .map(|entry| entry.unwrap().path().unwrap().display().to_string())
                .collect();
        names.sort();
        assert_eq!(names, ["case-a/tested", "format-k1.json"]);
    }

    /// A raw tree body: each `(mode, name, 20-byte id)` in git's encoding.
    fn tree(rows: &[(&str, &str, u8)]) -> Vec<u8> {
        let mut body = Vec::new();
        for (mode, name, id) in rows {
            body.extend_from_slice(format!("{mode} {name}\0").as_bytes());
            body.extend_from_slice(&[*id; 20]);
        }
        body
    }

    /// **A NEEDED ROW WHOSE BLOB IS NOWHERE SENDS THE SLOT ROUND WHOLE**
    /// (CLOUD-3050): a clone that once listed slots `blob:none` holds their
    /// commits without their blobs, and a negotiated fetch then omits them.
    ///
    /// Fails by: a gap missed for a missing key whose blob is in neither the
    /// answer nor the odb (rows silently uncounted, the slot then cached as
    /// held); a gap claimed when the blob is in the answer or the odb (a full
    /// fetch every lap); a gap claimed for a held immutable key, whose blob
    /// is never read; or a held MUTABLE key's absent blob not counted.
    #[test]
    fn a_needed_row_whose_blob_is_nowhere_is_a_gap() {
        use batten_facts::unit_store::{CLAIM, Row, STEP, encode_row, open};
        let root = crate::scratch::scratch("receipts-blob-gap");
        let repo = root.join("repo");
        crate::gitwrite::init_on_main(&repo).unwrap();
        let units = open(&root.join("units.redb")).unwrap();
        let body = |key: &[u8]| {
            encode_row(&Row {
                key: key.to_vec(),
                value: b"v".to_vec(),
                commit: "c1".to_owned(),
                sealed: false,
                exported: false,
                step: "lint".to_owned(),
                branch: "feature/x".to_owned(),
                minter: batten_facts::unit_store::NO_ORIGIN.to_owned(),
            })
        };
        let blob = |key: &[u8]| lease::hashed(lease::ObjectKind::Blob, body(key)).unwrap();
        let path = |table: &str, key: &[u8]| {
            let hex = key.iter().fold(String::new(), |mut hex, byte| {
                let _ = std::fmt::Write::write_fmt(&mut hex, format_args!("{byte:02x}"));
                hex
            });
            format!("{table}/00/{hex}")
        };
        let (in_answer, in_odb, nowhere, held) =
            (blob(b"ans"), blob(b"odb"), blob(b"gone"), blob(b"held"));
        crate::gitwrite::write_objects(
            &batten_ambient::host::HostEnv::default(),
            &repo,
            std::slice::from_ref(&in_odb),
        )
        .unwrap();
        units.import(STEP, &body(b"held")).unwrap();
        let answer: BTreeMap<String, Object> = [(in_answer.id.clone(), in_answer.clone())].into();
        let listing = |rows: &[(&str, &[u8], &Object)]| -> BTreeMap<String, String> {
            rows.iter()
                .map(|(table, key, object)| (path(table, key), object.id.clone()))
                .collect()
        };

        let covered = listing(&[
            (STEP, b"ans", &in_answer),
            (STEP, b"odb", &in_odb),
            (STEP, b"held", &held),
        ]);
        assert!(
            !super::blob_gap(
                &batten_ambient::host::HostEnv::default(),
                &covered,
                &answer,
                &repo,
                &units
            ),
            "every needed blob is in the answer or the odb, and a held key's absent blob is never read"
        );
        let missing = listing(&[(STEP, b"ans", &in_answer), (STEP, b"gone", &nowhere)]);
        assert!(
            super::blob_gap(
                &batten_ambient::host::HostEnv::default(),
                &missing,
                &answer,
                &repo,
                &units
            ),
            "a missing key whose blob is nowhere is a gap"
        );
        let mutable = listing(&[(CLAIM, b"held", &held)]);
        units.import(CLAIM, &body(b"held")).unwrap();
        assert!(
            super::blob_gap(
                &batten_ambient::host::HostEnv::default(),
                &mutable,
                &answer,
                &repo,
                &units
            ),
            "a held key in a MUTABLE table is still read, so its absent blob is a gap"
        );
    }

    /// **ONE BAD ROW COSTS ONLY ITSELF** (CLOUD-3050): a table's chunks import
    /// in one transaction, and a batch that will not import falls back to one
    /// row at a time.
    ///
    /// Fails by: the corrupt row taking its table's good rows with it (no
    /// fallback), a corrupt row counted as imported, the batch's rows missing
    /// from the store, or another table's batch touched by this one's failure.
    #[test]
    fn a_corrupt_row_costs_only_itself_in_a_batched_import() {
        use batten_facts::unit_store::{Row, STEP, VERDICT, encode_row, open};
        let row = |key: &[u8], value: &[u8]| {
            encode_row(&Row {
                key: key.to_vec(),
                value: value.to_vec(),
                commit: "c1".to_owned(),
                sealed: false,
                exported: false,
                step: "lint".to_owned(),
                branch: "feature/x".to_owned(),
                minter: batten_facts::unit_store::NO_ORIGIN.to_owned(),
            })
        };
        // A record that claims more bytes than it carries: `decode_chunk`
        // refuses it, and so refuses any batch it is joined into.
        let torn = {
            let mut bytes = 9_u32.to_le_bytes().to_vec();
            bytes.extend_from_slice(b"k");
            bytes
        };
        let mut by_table = std::collections::BTreeMap::new();
        by_table.insert(
            VERDICT.to_owned(),
            vec![row(b"a", b"one"), torn, row(b"b", b"two")],
        );
        by_table.insert(
            STEP.to_owned(),
            vec![row(b"x", b"ten"), row(b"y", b"eleven")],
        );
        let units =
            open(&crate::scratch::scratch("receipts-import-by-table").join("units.redb")).unwrap();

        assert_eq!(super::import_by_table(&units, &by_table), 4);
        let keys = |table: &str| {
            units
                .scan(table)
                .unwrap()
                .into_iter()
                .map(|row| (row.key, row.value, row.exported))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            keys(VERDICT),
            [
                (b"a".to_vec(), b"one".to_vec(), true),
                (b"b".to_vec(), b"two".to_vec(), true)
            ],
            "the good rows land around the corrupt one"
        );
        assert_eq!(
            keys(STEP),
            [
                (b"x".to_vec(), b"ten".to_vec(), true),
                (b"y".to_vec(), b"eleven".to_vec(), true)
            ],
            "the other table's batch lands whole"
        );
    }

    /// **ONE UNREADABLE BLOB DROPS ONLY ITS ENTRY** (CLOUD-2970 part 7).
    ///
    /// Fails by: the pull failing whole on the one missing body (`held_by`'s
    /// `?` on every blob), or the unreadable entry kept with empty bytes.
    #[test]
    fn one_unreadable_blob_drops_only_its_entry() {
        let hex = |id: u8| format!("{id:02x}").repeat(20);
        let root = tree(&[("40000", "step", 1)]);
        let kind = tree(&[("100644", "good", 2), ("100644", "torn", 3)]);
        let read = |id: &str, _: lease::ObjectKind| -> Result<Vec<u8>> {
            match id {
                found if found == hex(0) => Ok(root.clone()),
                found if found == hex(1) => Ok(kind.clone()),
                found if found == hex(2) => Ok(b"body".to_vec()),
                other => Err(anyhow::anyhow!("receipt: {other} unreadable")),
            }
        };
        let (set, known) = super::walk_published(&hex(0), read, |_, _| true).unwrap();
        assert_eq!(set.keys().collect::<Vec<_>>(), ["step/good"]);
        assert!(known.contains(&hex(3)), "the torn blob is still known");
    }
    use super::*;
    use crate::fsio::files::Files as _;

    /// One reach record at `base/name`, proven or not.
    fn reach_record(
        memory: &std::sync::Arc<batten_fsio::memory::Memory>,
        base: &Path,
        name: &str,
        proven: bool,
        marker: &str,
    ) {
        let dir = base.join(name);
        memory.create_dir_all_at(&dir).unwrap();
        memory
            .write_at(dir.join("case"), format!("{name}\tbin"))
            .unwrap();
        let from = if proven {
            "Pfrom seal_dir e t 1@1\n"
        } else {
            ""
        };
        memory
            .write_at(dir.join("depends"), format!("D{marker}\nFf\n{from}"))
            .unwrap();
    }

    /// **A PULLED STEP RECEIPT WHOSE BODY NAMES ANOTHER KEY IS DROPPED**
    /// (CLOUD-2970 part 7).
    ///
    /// Fails by: a step receipt admitted on its name's shape alone, so a body
    /// for one key is filed, and hit, under another.
    #[test]
    fn a_pulled_step_receipt_whose_body_names_another_key_is_dropped() {
        assert!(body_names_key(b"1700000000 abc\n", b"abc"));
        assert!(!body_names_key(b"1700000000 other\n", b"abc"));
        assert!(!body_names_key(b"", b"abc"));
        assert!(!body_names_key(&[0xff, 0xfe], b"abc"));
        let root = crate::scratch::scratch("receipts-step-key");
        let units = batten_facts::unit_store::open(&root.join("units")).unwrap();
        let hex = |text: &str| {
            text.bytes().fold(String::new(), |mut out, b| {
                use std::fmt::Write as _;
                let _ = write!(out, "{b:02x}");
                out
            })
        };
        let path = format!("{STEP}/{}.{}", hex("lint"), hex("abc"));
        assert!(
            !step_into(&units, &path, b"c0ffee\n1700000000 other\n"),
            "a body naming another key is not filed"
        );
        assert!(step_into(
            &units,
            &path,
            b"c0ffee\n1700000000 abc\nreads declared\n"
        ));
    }

    /// **A PULLED ARCHIVE WITHOUT PROVENANCE IS RE-RUN AND COUNTED**
    /// (CLOUD-2970 part 7): into an empty store, a pulled record is merged on
    /// its own proof, and the pulled `sealed` never arrives.
    ///
    /// Fails by: the archive renamed in whole (the unproven record kept and
    /// the pulled `sealed` trusted), or the proven record dropped.
    #[test]
    fn a_pulled_archive_without_provenance_is_rerun_and_counted() {
        let memory = std::sync::Arc::new(batten_fsio::memory::Memory::new());
        let root = memory.scratch("receipts-pull-empty");
        let mutate = root.join("mutate");
        let source = root.join("source");
        reach_record(&memory, &source, "proven", true, "theirs");
        reach_record(&memory, &source, "anon", false, "theirs");
        memory.write_at(source.join(SEALED), "tree").unwrap();
        let archive = tarred(
            &*memory,
            &batten_facts::unit_store::InMemory::over(memory.clone()),
            &source,
            std::slice::from_ref(&source),
        )
        .unwrap();
        let id = crate::tools::digest(&archive);
        let sealed = "a".repeat(64);
        let set: BTreeMap<String, Vec<u8>> = [
            (format!("reach/{sealed}.{id}.1-of-1"), archive),
            (format!("reach/{sealed}.{id}.at"), b"1".to_vec()),
        ]
        .into();
        assert_eq!(
            unpack_reach(&*memory, &set, &mutate).unwrap(),
            1,
            "the proven record"
        );
        let dir = mutate.join(REACH_DIR);
        assert!(memory.is_dir(&dir.join("proven")));
        assert!(
            !memory.exists(&dir.join("anon")),
            "an unproven record is re-run"
        );
        assert!(
            !memory.exists(&dir.join(SEALED)),
            "the pulled seal is never kept"
        );
    }

    /// Fails by: a pulled store left out because the local one is sealed
    /// (CLOUD-2959 part 4, `receipts.rs` before it: 0 of 11,967 merged), a
    /// proven local record overwritten, or a merge that leaves the local
    /// `sealed` marker trusting records it never verified.
    #[test]
    fn a_pulled_record_is_merged_into_a_sealed_local_store() {
        let memory = std::sync::Arc::new(batten_fsio::memory::Memory::new());
        let root = memory.scratch("receipts-merge-reach");
        let local = root.join("reach");
        let pulled = root.join("pulled");
        reach_record(&memory, &local, "mine", true, "local");
        reach_record(&memory, &local, "stale", false, "local");
        memory.write_at(local.join(SEALED), "tree").unwrap();
        reach_record(&memory, &pulled, "mine", true, "theirs");
        reach_record(&memory, &pulled, "stale", true, "theirs");
        reach_record(&memory, &pulled, "new", true, "theirs");
        reach_record(&memory, &pulled, "anon", false, "theirs");
        assert_eq!(
            merge_reach(&*memory, &local, &pulled).unwrap(),
            2,
            "stale and new"
        );
        let read = |name: &str| {
            memory
                .source_text_at(local.join(name).join("depends"))
                .unwrap()
        };
        assert!(
            read("mine").starts_with("Dlocal"),
            "a proven local record stands"
        );
        assert!(
            read("stale").starts_with("Dtheirs"),
            "a proven pull replaces an unproven one"
        );
        assert!(
            read("new").starts_with("Dtheirs"),
            "a record only they held comes in"
        );
        assert!(
            !memory.exists(&local.join("anon")),
            "an unproven pull is never merged"
        );
        assert!(
            !memory.exists(&local.join(SEALED)),
            "what came in is verified before use"
        );
    }

    #[test]
    fn unset_is_off_before_any_origin_is_read() {
        assert_eq!(state_remote(None, Some("https://h/o/r")), Remote::Off);
        assert_eq!(state_remote(Some("  "), None), Remote::Off);
    }

    #[test]
    fn the_remote_is_the_origins_host_with_the_state_path() {
        assert_eq!(
            state_remote(Some("o/state"), Some("https://u:p@h.example/o/r")),
            Remote::At("https://h.example/o/state".to_owned())
        );
        assert_eq!(
            state_remote(Some("o/state"), Some("/srv/git/r.git")),
            Remote::NoHttpOrigin
        );
    }

    #[test]
    fn batten_checks_step_receipt_never_travels() {
        let claim = claim_of("feat/x");
        assert!(carried_compat("step.cargo-test.abc", &claim));
        assert!(!carried_compat("step.batten-check.abc", &claim));
        assert!(carried_compat("claim.feat-x", &claim));
        assert!(carried_compat(
            &format!("verify.{}", "a".repeat(40)),
            &claim
        ));
        assert!(!carried_compat("issue-read.CLOUD-1", &claim));
        assert!(!carried_compat("../claim.x", &claim));
    }

    /// Fails by: a claim keyed to another branch travelling on this one's ref,
    /// so a `claim --adopt-from` that deleted it sees the next pull restore it.
    #[test]
    fn only_this_branchs_claim_travels() {
        let claim = claim_of("feat/x");
        assert!(!carried_compat("claim.other", &claim));
        assert!(!admissible("compat/claim.other", b"base x\n", &claim));
        assert!(admissible("compat/claim.feat-x", b"base x\n", &claim));
    }

    /// Fails by: any spelling of origin's own repository resolving to a remote
    /// (the privacy rule's one escape), one assertion per spelling.
    #[test]
    fn a_state_repo_naming_origin_is_refused_in_every_spelling() {
        // A RESERVED FIXTURE ORIGIN, and every other spelling derived from it:
        // no real owner or repository is named in the core (rule 1).
        let (host, owner, repo) = ("example.invalid", "o", "r");
        let origin = format!("https://{host}/{owner}/{repo}");
        let path = format!("{owner}/{repo}");
        let upper = path.to_uppercase();
        for value in [
            path.clone(),
            upper.clone(),
            format!("{path}.git"),
            format!("{upper}.GIT"),
            format!("/{path}/"),
            format!("{path}.git/"),
            origin.clone(),
            format!("{origin}.git"),
            format!("https://user@{}/{upper}.git", host.to_uppercase()),
            format!("git@{host}:{path}.git"),
            format!("{host}/{path}"),
            format!("{}/{path}.git", host.to_uppercase()),
        ] {
            assert_eq!(
                state_remote(Some(&value), Some(&origin)),
                Remote::IsOrigin,
                "{value}"
            );
        }
        // Origin's own spelling varies too: `.git`, case, userinfo.
        for spelled in [
            format!("{origin}.git"),
            format!(
                "https://x-access-token:t@{}/{upper}.git/",
                host.to_uppercase()
            ),
        ] {
            assert_eq!(
                state_remote(Some(&path), Some(&spelled)),
                Remote::IsOrigin,
                "{spelled}"
            );
        }
        // The control: a state repository beside origin, on the same host,
        // resolves — its name derived from origin's, never written out.
        let state = format!("{path}-state");
        assert_eq!(
            state_remote(Some(&state), Some(&origin)),
            Remote::At(format!("https://{host}/{state}"))
        );
    }

    /// Fails by: a receipt with no producer entry being kept, or a producer
    /// entry outliving its receipt (row §5: a producer on every published blob).
    #[test]
    fn every_kept_receipt_carries_its_producer() {
        let mut local = BTreeMap::new();
        local.insert("compat/claim.feat-x".to_owned(), b"base x\n".to_vec());
        let produced = produced_by(&local, "Alice Example <alice@example.com>");
        assert!(produced.is_ok(), "one `Name <email>` line is a producer");
        let produced = produced.unwrap_or_default();
        assert_eq!(
            produced
                .get("producer/compat.claim.feat-x")
                .map(Vec::as_slice),
            Some(&b"Alice Example <alice@example.com>\n"[..])
        );
        assert!(
            produced_by(&local, "  ").is_err(),
            "no identity, no publish"
        );
        let mut orphaned = produced.clone();
        orphaned.insert("compat/step.x.y".to_owned(), b"z".to_vec());
        orphaned.insert(
            "producer/compat.step.gone.y".to_owned(),
            b"A <a@b>\n".to_vec(),
        );
        let kept = paired(orphaned);
        assert_eq!(kept, produced);
    }

    #[test]
    fn a_step_receipt_travels_and_batten_checks_never_does() {
        assert!(!carried_step(&format!(
            "{}.{}",
            hex(b"lint"),
            hex(b"step-passes@/r/.git")
        )));
        let key = hex(b"0123abcd");
        assert!(carried_step(&format!("{}.{key}", hex(b"lint"))));
        assert!(!carried_step(&format!("{}.{key}", hex(b"batten-check"))));
        assert!(!carried_step(&format!(
            "{}.{key}",
            hex(b"lint").to_uppercase()
        )));
        assert!(!carried_step(&format!("{}.{key}", hex(b"li\0nt"))));
        assert!(!carried_step(&format!(".{key}")));
        assert!(!carried_step(&key));
        assert_eq!(unhex(&hex(b"step")), Some(b"step".to_vec()));
    }

    #[test]
    fn a_reach_part_has_one_spelling() {
        let (sealed, id) = ("a".repeat(64), "b".repeat(32));
        assert_eq!(
            reach_name(&format!("{sealed}.{id}.1-of-2")),
            Some((sealed.as_str(), id.as_str(), Some((1, 2)), None))
        );
        assert_eq!(
            reach_name(&format!("{sealed}.{id}.at")),
            Some((sealed.as_str(), id.as_str(), None, None))
        );
        for bad in ["01-of-2", "3-of-2", "0-of-2", "1-of-02", "x"] {
            assert_eq!(reach_name(&format!("{sealed}.{id}.{bad}")), None, "{bad}");
        }
    }

    #[test]
    fn a_verdict_chunk_is_named_by_its_bytes() {
        let [(path, bytes)] = &chunk("k\tcaught\tm\n")[..] else {
            panic!("one line is one file");
        };
        assert!(admissible_mutate(path, bytes));
        assert!(!admissible_mutate(path, b"k\tmissed\tm\n"));
    }

    /// Fails by: a journal published as one file past a forge's file limit,
    /// so every publish is refused (GH001 at 100.41 MB, CLOUD-2959).
    #[test]
    fn a_journal_past_the_limit_is_published_as_files_within_it() {
        let text = "k1\tcaught\tm1\nk2\tcaught\tm2\nk3\tcaught\tm3\n";
        let files = chunk_within(text, 26);
        assert_eq!(files.len(), 2);
        assert!(files.iter().all(|(_, bytes)| bytes.len() <= 26));
        assert!(
            files
                .iter()
                .all(|(path, bytes)| admissible_mutate(path, bytes))
        );
        let joined: Vec<u8> = files.into_iter().flat_map(|(_, bytes)| bytes).collect();
        assert_eq!(joined, text.as_bytes());
        assert_eq!(chunk_within(text, 1).len(), 3);
    }

    #[test]
    fn pruning_compacts_every_line_and_keeps_the_newest_reach() {
        let mut union = BTreeMap::new();
        for n in 0..=32 {
            let produced = produced_by(
                &chunk(&format!("k{n}\tcaught\tm{n}\n"))
                    .into_iter()
                    .collect(),
                PRODUCER,
            );
            assert!(produced.is_ok(), "a chunk under the producer is admitted");
            union.extend(produced.unwrap_or_default());
        }
        for (at, sealed) in [(1, "a"), (2, "b"), (3, "c")] {
            let (sealed, id) = (sealed.repeat(64), "d".repeat(32));
            union.insert(format!("reach/{sealed}.{id}.1-of-1"), vec![0]);
            union.insert(
                format!("reach/{sealed}.{id}.at"),
                format!("{at}\n").into_bytes(),
            );
        }
        mutate_prune(&mut union, PRODUCER);
        let chunks: Vec<_> = union
            .keys()
            .filter(|path| path.starts_with("verdicts/"))
            .collect();
        assert_eq!(chunks.len(), 1, "compacted");
        assert_eq!(held_lines(&union).len(), 33, "no line lost");
        let kept: Vec<_> = reach_archives(&union)
            .into_iter()
            .map(|archive| archive.at)
            .collect();
        assert_eq!(
            kept,
            vec![3],
            "only the newest whole archive, the one a pull reads"
        );
    }

    /// A reach directory under `mutate` holding `names` as proven records,
    /// and the record directories, in order.
    fn reach_records(
        memory: &std::sync::Arc<batten_fsio::memory::Memory>,
        mutate: &Path,
        names: &[&str],
    ) -> Vec<std::path::PathBuf> {
        let reach = mutate.join(REACH_DIR);
        names
            .iter()
            .map(|name| {
                reach_record(memory, &reach, name, true, "flight");
                reach.join(name)
            })
            .collect()
    }

    /// Fails by: a partial counted as the stage's whole archive, so the whole
    /// one never publishes; a partial outliving its tree's whole archive; an
    /// older partial kept beside a newer one; or a malformed partial name
    /// admitted (CLOUD-2994).
    #[test]
    fn an_in_flight_archive_never_blocks_the_whole_one_and_is_deleted_by_it() {
        let memory = std::sync::Arc::new(batten_fsio::memory::Memory::new());
        let mutate = memory.scratch("receipts-in-flight-whole");
        let reach = mutate.join(REACH_DIR);
        let records = reach_records(&memory, &mutate, &["one", "two"]);
        let tree = "e".repeat(64);
        let mut union = BTreeMap::new();
        let other = ("f".repeat(64), "d".repeat(32));
        union.insert(format!("reach/{}.{}.1-of-1", other.0, other.1), vec![0]);
        union.insert(format!("reach/{}.{}.at", other.0, other.1), b"1\n".to_vec());
        for (k, seconds) in [(256, 2), (512, 3)] {
            let added = in_flight_additions(
                &*memory,
                &batten_facts::unit_store::InMemory::over(memory.clone()),
                &reach,
                &union,
                (&tree, k, &records[..k / 256]),
                PRODUCER,
                seconds,
            )
            .unwrap();
            assert!(
                added
                    .keys()
                    .all(|path| path.starts_with("reach/") || path.starts_with("producer/reach.")),
                "nothing outside reach/: {added:?}"
            );
            union.extend(added);
            mutate_prune(&mut union, PRODUCER);
        }
        let partials = |union: &BTreeMap<String, Vec<u8>>| -> Vec<String> {
            union
                .keys()
                .filter(|path| path.starts_with(&format!("reach/{tree}.partial-")))
                .cloned()
                .collect()
        };
        let held = partials(&union);
        assert!(!held.is_empty(), "the newest partial stays");
        assert!(
            held.iter().all(|path| path.contains(".partial-512.")),
            "only the newest partial: {held:?}"
        );
        assert!(
            union
                .keys()
                .any(|path| path.starts_with(&format!("producer/reach.{tree}.partial-512."))),
            "its producer entry follows it"
        );
        assert!(
            !union.keys().any(|path| path.contains(".partial-256.")),
            "the older partial and its producer entry go"
        );
        memory.write_at(reach.join(SEALED), &tree).unwrap();
        let whole = mutate_additions(
            &*memory,
            &batten_facts::unit_store::InMemory::over(memory.clone()),
            &mutate,
            &union,
            PRODUCER,
            4,
        )
        .unwrap();
        assert!(
            whole.keys().any(
                |path| path.starts_with(&format!("reach/{tree}.")) && !path.contains("partial")
            ),
            "the whole archive is added beside a partial: {whole:?}"
        );
        union.extend(whole);
        mutate_prune(&mut union, PRODUCER);
        assert!(
            partials(&union).is_empty(),
            "the whole archive deletes every partial"
        );
        assert!(
            !union.keys().any(|path| path.contains(".partial-")),
            "no partial producer entry either"
        );
        assert!(
            !union.contains_key(&format!("reach/{}.{}.1-of-1", other.0, other.1)),
            "an older whole archive of another tree goes: a pull reads only the newest"
        );
        let id = "b".repeat(32);
        assert!(admissible_mutate(
            &format!("reach/{tree}.partial-256.{id}.1-of-1"),
            b"x"
        ));
        assert!(!admissible_mutate(
            &format!("reach/{tree}.partial-x.{id}.1-of-1"),
            b"x"
        ));
        assert!(!admissible_mutate(
            &format!("reach/{tree}.partial-0256.{id}.1-of-1"),
            b"x"
        ));
    }

    /// The set a ref would hold after an in-flight publish of `records` under
    /// `from` over `tree`.
    fn published(
        memory: &std::sync::Arc<batten_fsio::memory::Memory>,
        from: &Path,
        records: &[std::path::PathBuf],
        tree: &str,
    ) -> BTreeMap<String, Vec<u8>> {
        in_flight_additions(
            &**memory,
            &batten_facts::unit_store::InMemory::over(memory.clone()),
            &from.join(REACH_DIR),
            &BTreeMap::new(),
            (tree, 2, records),
            PRODUCER,
            1,
        )
        .unwrap()
    }

    /// Fails by: an entry written outside the directory it is unpacked into, a
    /// link written at all, a directory or a nested file dropped, or bytes that
    /// reach the host's disk instead of the run's filesystem.
    #[test]
    fn an_archive_unpacks_inside_its_directory_and_nowhere_else() {
        use tar::EntryType;
        let memory = batten_fsio::memory::Memory::new();
        let root = memory.scratch("receipts-unpack-through");
        let into = root.join("into");
        let mut packed = tar::Builder::new(flate2::write::GzEncoder::new(
            Vec::new(),
            flate2::Compression::fast(),
        ));
        // THE RAW NAME: `append_data` refuses the very paths under test.
        let mut entry = |name: &str, kind: EntryType, body: &[u8]| {
            let mut header = tar::Header::new_gnu();
            header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
            header.set_entry_type(kind);
            header.set_size(body.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            packed.append(&header, body).unwrap();
        };
        entry("./empty/", EntryType::Directory, b"");
        entry("./a/b", EntryType::Regular, b"nested");
        entry("/rooted", EntryType::Regular, b"rooted");
        entry("../climbed", EntryType::Regular, b"climbed");
        entry("a/../../climbed", EntryType::Regular, b"climbed");
        entry("link", EntryType::Symlink, b"");
        let archive = packed.into_inner().unwrap().finish().unwrap();

        unpack_through(&memory, &archive, &into).unwrap();

        assert!(memory.is_dir(&into.join("empty")));
        assert_eq!(memory.source_text_at(into.join("a/b")).unwrap(), "nested");
        assert_eq!(
            memory.source_text_at(into.join("rooted")).unwrap(),
            "rooted"
        );
        assert!(!memory.exists(&root.join("climbed")), "a path that climbs");
        assert!(!memory.exists(&into.join("climbed")), "is skipped whole");
        assert!(
            !memory.exists(&into.join("link")),
            "a link is never written"
        );
        assert!(!into.exists(), "the host's disk holds none of it");
    }

    /// Fails by: a pulled partial replacing the local store, or marking it
    /// sealed over records it never verified (CLOUD-2994).
    #[test]
    fn a_pulled_in_flight_archive_is_merged_and_leaves_the_store_unsealed() {
        let memory = std::sync::Arc::new(batten_fsio::memory::Memory::new());
        let root = memory.scratch("receipts-in-flight-pull");
        let (mine, theirs) = (root.join("mine"), root.join("theirs"));
        reach_records(&memory, &mine, &["a", "b"]);
        memory
            .write_at(mine.join(REACH_DIR).join(SEALED), "e".repeat(64))
            .unwrap();
        let records = reach_records(&memory, &theirs, &["c", "d", "e"]);
        let set = published(&memory, &theirs, &records, &"e".repeat(64));
        assert_eq!(unpack_reach(&*memory, &set, &mine).unwrap(), 3);
        let reach = mine.join(REACH_DIR);
        for name in ["a", "b", "c", "d", "e"] {
            let depends = memory
                .source_text_at(reach.join(name).join("depends"))
                .unwrap();
            assert!(depends.lines().any(|line| line.starts_with('P')), "{name}");
        }
        assert!(
            !memory.exists(&reach.join(SEALED)),
            "a partial never seals the store"
        );
    }

    /// Fails by: a partial renamed whole into an empty store, keeping a record
    /// with no provenance that a merge drops (CLOUD-2994).
    #[test]
    fn a_partial_pulled_into_an_empty_store_is_merged_not_renamed() {
        let memory = std::sync::Arc::new(batten_fsio::memory::Memory::new());
        let root = memory.scratch("receipts-in-flight-empty");
        let (mine, theirs) = (root.join("mine"), root.join("theirs"));
        memory.create_dir_all_at(mine.join(REACH_DIR)).unwrap();
        let mut records = reach_records(&memory, &theirs, &["c", "d"]);
        reach_record(&memory, &theirs.join(REACH_DIR), "anon", false, "flight");
        records.push(theirs.join(REACH_DIR).join("anon"));
        let set = published(&memory, &theirs, &records, &"e".repeat(64));
        assert_eq!(unpack_reach(&*memory, &set, &mine).unwrap(), 2);
        let reach = mine.join(REACH_DIR);
        assert!(memory.is_dir(&reach.join("c")) && memory.is_dir(&reach.join("d")));
        assert!(!memory.exists(&reach.join("anon")), "merged, not renamed");
        assert!(!memory.exists(&reach.join(SEALED)));
    }

    const PRODUCER: &str = "Fixture Producer <producer@example.com>";
}
