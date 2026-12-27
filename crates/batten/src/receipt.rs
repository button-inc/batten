//! Verification receipts (CLOUD-203): SHA-keyed claims that a named check
//! passed, with an expiry condition that is a git fact.
//!
//! The behavioural spec is the bash receipt system this module ports —
//! `mise.toml`'s `verify` body and `mise-tasks/linear-check.sh` write receipts
//! keyed to the exact HEAD they validated, and `mise-tasks/ready-guard.sh` /
//! `mise-tasks/verified.sh` honour them only while HEAD and the recorded
//! `origin/main` still match. An amend, a rebase, or a main that moved all
//! invalidate a receipt instead of letting it silently keep counting. Port,
//! don't redesign: this module changes where a receipt lives and what shape it
//! has, never when it is valid.
//!
//! Load-bearing choices:
//!
//! * **The receipt is an in-toto Statement v1** (CLOUD-132's captured
//!   vocabulary): subject = the commit digest (`gitCommit`), predicate = the
//!   claim `{check, recordedMain, recordedGitDir, policyDigest, recordedAt,
//!   conclusion, identity}`. The envelope shape is the standard's, never an
//!   invented format; only the predicate vocabulary is Batten's.
//! * **The canonical store is the out-of-tree state dir**
//!   ([`crate::state::repo_state_dir`] — this module is its first caller):
//!   one file per check identity at `receipts/<fingerprint>.json`, updated in
//!   place. Idempotent on identity, and the persisting file is exactly what
//!   makes `stale-head` observable after HEAD moves past it.
//! * **Receipt identity is a content-keyed fingerprint**
//!   ([`crate::identity::scope_fingerprint`] — this module is its first
//!   caller): a receipt is a whole-repo condition claim keyed by the check
//!   name, never a `path:line`. The receipt-specific scope key keeps it from
//!   aliasing a future repo-scoped *finding* for a rule of the same name, and
//!   the identity version is recorded beside the hash (CLOUD-123), never
//!   inside it.
//! * **The predicate records the absolute git dir**, and validity requires it
//!   to match the current one. This ports the bash property that receipts are
//!   per-checkout facts — a receipt taken in one clone or worktree cannot
//!   authorise another; elsewhere it reads as [`Validity::Missing`]. Known
//!   residual corner: a reclone at the same path to the same HEAD revives the
//!   state-dir record while the grandfathered readers see nothing — the
//!   operative gate still denies, so the divergence is only ever conservative,
//!   and it ends when the readers migrate onto this predicate (CLOUD-202).
//! * **The grandfathered compatibility layout is also written**:
//!   `$GIT_DIR/batten-receipts/<check>.<head-sha>` containing the recorded
//!   main SHA, so `ready-guard`, `verified`, and `land` keep working
//!   unchanged while they exist.
//! * **Validity is a pure function** of the receipt and the refs the caller
//!   already has — this module never fetches. Agents fetch, gates decide
//!   (the `graph-check` pattern); `linear-check` is what refreshes
//!   `origin/main`. A receipt that cannot be read or parsed is
//!   [`Validity::Missing`], never valid — fail closed, the same posture as
//!   the bash readers' failed `cat`.
//! * **Git facts come from named questions in one module**
//!   ([`crate::git::git_dir`], [`crate::git::head_commit`],
//!   [`crate::git::resolve_ref`], [`crate::git::commit_count`],
//!   [`crate::git::show`]). A read-effect verb may run a fixed VCS query; what
//!   it must never reach is user-supplied code (CLOUD-170's actual invariant).
//!   The private git copies this module used to carry are gone (CLOUD-36), and
//!   the argv it used to assemble itself went with them (CLOUD-742) — a
//!   source-level gate keeps both gone.
//! * **`policyDigest` hashes the policy committed at HEAD** (`git show
//!   HEAD:batten.toml`), never working-tree bytes: the statement's subject is
//!   a commit digest, so every byte it binds must come from that commit.
//! * **`configEpoch` binds the whole governing surface at HEAD**, not only the
//!   policy (CLOUD-581). A receipt names *which check passed* and `policyDigest`
//!   names *under which rules*; neither names **which build of the tool decided
//!   it**. For a check that delegates its clause list to an external verifier —
//!   the shape CLOUD-279 verdict 2 settles for conformance checking — the
//!   standard's *edition* lives entirely in that tool's pin, so a receipt
//!   without it cannot answer "against which edition", and claiming it could
//!   would be the overclaim CLOUD-132 bounds.
//!
//!   It is [`crate::epoch::compute`] at `HEAD`, **not** a second digest of a
//!   named lockfile, because which files govern a repository is that
//!   repository's business: a toolchain manifest is `[epoch] tracked` config in
//!   the consumer's own `batten.toml`, and naming one here would put a
//!   consumer's filename in the core (non-negotiable rule 1). It also reuses one
//!   length-prefixed construction over committed bytes instead of inventing a
//!   second, and costs no new config key — which is what CLOUD-279 verdict 2
//!   asked for.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::config_check::receipt::safe_subject;
use crate::config_check::receipt::validate_check_name;
#[cfg(test)]
use crate::config_check::receipt::validate_verified_by;
use crate::config_model::ReceiptKey;
use crate::digest::sha256_hex as hex_sha256;
use crate::error::UsageError;
use crate::exit::ExitCode;
use crate::output::Mode;
use crate::surface_table::Verbosity;
use crate::{git, identity, output, state};

/// The in-toto Statement v1 type identifier (CLOUD-132: adopt the format).
///
/// Public since CLOUD-1051, because [`crate::admission`]'s override record is a
/// third statement in the same envelope. One constant rather than a second
/// spelling: an envelope identifier written twice is two things that can drift,
/// and the whole point of adopting a format is that a reader recognises it.
pub const STATEMENT_TYPE: &str = "https://in-toto.io/Statement/v1";

/// Batten's receipt predicate type. The predicate vocabulary is Batten's own;
/// the envelope is in-toto's.
const PREDICATE_TYPE: &str = "https://batten.dev/receipt/v1";

/// The agent-context predicate type (CLOUD-579): what the harness reported about
/// itself while the check ran.
///
/// A **second predicate in the same envelope**, not a second format. The
/// `CycloneDX` Agent Bill of Materials is an open specification issue, so there is
/// nothing to emit against; the envelope choice here is reversible — a third
/// `predicateType`
/// alongside these two, whenever it standardises — while a record not taken while
/// the agent was acting cannot be reconstructed afterwards, because the facts live
/// in a session rather than in the tree. Reversible against unrecoverable settles
/// it without predicting the standard.
const AGENT_PREDICATE_TYPE: &str = "https://batten.dev/agent-context/v1";

/// The surfaces an agent-context statement does **not** cover, named in the
/// statement itself.
///
/// CLOUD-279 measured the harness surface and found the exposure partial in ways
/// no amount of engineering closes from inside Batten: `.mcp.json` declared one
/// server while the session reached three, the rest injected at runtime and
/// written to no file a gate can read. A record that omitted this list would look
/// like a complete agent bill of materials, be read as one, and silently understate
/// the composition — the overclaim CLOUD-132 bounds, in the direction that flatters.
///
/// So the bound ships **inside the record**, and [`validate_agent`] refuses a
/// statement without it. A limit stated in a doc comment is a limit the artifact
/// does not carry.
const AGENT_COVERAGE: &[&str] = &[
    "mcp-servers: exercised only; the permitted set is enumerated by no file this engine can read",
    "mcp-server-identity: the host's opaque identifier, with no published name mapping",
    "permission-mode: omitted; it is per-event and changes mid-session, so no single value is true",
    "skills-and-plugins: covered only where the consumer tracks them in `[epoch] tracked`",
];

/// The scope key of a receipt's identity tuple. Receipt-specific so a receipt
/// for check `x` can never alias a repo-scoped finding for a rule named `x`.
const RECEIPT_SCOPE_KEY: &str = "verification-receipt";

/// The one conclusion `record` writes: the bash spec writes a receipt only
/// after the named check passed, and a failed check leaves none — which is the
/// whole invalidation model. The field carries the attestation vocabulary.
const CONCLUSION_PASS: &str = "pass";

/// A verification receipt: an in-toto Statement whose subject is the commit
/// digest and whose predicate is the verification claim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Statement {
    /// The in-toto statement type, always [`STATEMENT_TYPE`].
    #[serde(rename = "_type")]
    pub statement_type: String,
    /// The artifacts the claim is about: exactly one, the verified commit.
    pub subject: Vec<Subject>,
    /// The predicate type, always [`PREDICATE_TYPE`].
    #[serde(rename = "predicateType")]
    pub predicate_type: String,
    /// The verification claim itself.
    pub predicate: Predicate,
}

/// One in-toto subject: a name plus a digest set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subject {
    /// The repository's directory name, derived at runtime — never a baked-in
    /// identifier (rule 1).
    pub name: String,
    /// The subject digest — the commit, in in-toto's `gitCommit` algorithm key.
    pub digest: SubjectDigest,
}

/// The in-toto digest set for a subject; `gitCommit` is the standard key for
/// a git commit SHA.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubjectDigest {
    /// The full commit SHA the check passed against.
    #[serde(rename = "gitCommit")]
    pub git_commit: String,
}

/// The verification claim: which check passed, against which refs, under which
/// policy, from which checkout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Predicate {
    /// The named check whose conclusion this receipt records.
    pub check: String,
    /// The `origin/main` SHA the check was current against; a main that moves
    /// afterwards invalidates the receipt instead of silently still counting.
    #[serde(rename = "recordedMain")]
    pub recorded_main: String,
    /// The absolute git dir the receipt was taken in — receipts are
    /// per-checkout facts, so one clone or worktree cannot authorise another.
    #[serde(rename = "recordedGitDir")]
    pub recorded_git_dir: String,
    /// Digest of the policy (`batten.toml`) committed at the subject commit.
    #[serde(rename = "policyDigest")]
    pub policy_digest: PolicyDigest,
    /// The config epoch at the subject commit — a hash of every file the
    /// consumer declares as governing, which is what lets a receipt name the
    /// *version* of whatever external verifier decided the check (CLOUD-581).
    ///
    /// Deliberately **not** `Option` with a `serde(default)`. A receipt written
    /// before this field existed fails to deserialize, so [`load_statement`]
    /// answers [`Validity::Missing`] and the gate denies until the check is
    /// re-run. That is the module's existing fail-closed direction — a receipt
    /// that cannot be read is never valid — and a default would instead mint an
    /// epoch-shaped hole that reads as "the surface was recorded".
    #[serde(rename = "configEpoch")]
    pub config_epoch: String,
    /// When the conclusion was recorded (RFC 3339 UTC). Informational — no
    /// validity condition reads it; expiry is a git fact, never a clock.
    #[serde(rename = "recordedAt")]
    pub recorded_at: String,
    /// The recorded conclusion, always [`CONCLUSION_PASS`]: a failed check
    /// writes no receipt.
    pub conclusion: String,
    /// The receipt's content-keyed identity, with its version beside the hash
    /// (CLOUD-123: never inside it).
    pub identity: IdentityRef,
}

/// An agent-context statement: the same in-toto envelope, a different predicate.
///
/// Written **beside** the verification receipt rather than folded into it. The
/// two answer different questions — "did this check pass" and "what was acting
/// when it did" — and only the first is a verdict. Merging them would put a
/// harness-reported fact inside the object [`validity`] decides on, so a host
/// that changed how it reports would move a gate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentStatement {
    /// The in-toto statement type, always [`STATEMENT_TYPE`].
    #[serde(rename = "_type")]
    pub statement_type: String,
    /// The artifacts the claim is about: exactly one, the same commit its
    /// sibling receipt names.
    pub subject: Vec<Subject>,
    /// The predicate type, always [`AGENT_PREDICATE_TYPE`].
    #[serde(rename = "predicateType")]
    pub predicate_type: String,
    /// The agent-context claim itself.
    pub predicate: AgentPredicate,
}

/// What the harness stated about itself while the check ran.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentPredicate {
    /// The check this context accompanies — the same name its sibling records,
    /// so the pair is joinable.
    pub check: String,
    /// The host's session id, when it reported one.
    #[serde(rename = "sessionId", skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// The config epoch at the subject commit, exactly as the sibling records
    /// it — which is what covers the consumer's tracked agent config without
    /// this engine naming a single one of those files (rule 1).
    #[serde(rename = "configEpoch")]
    pub config_epoch: String,
    /// The distinct models the session recorded.
    pub models: Vec<String>,
    /// The distinct harness versions.
    #[serde(rename = "harnessVersions")]
    pub harness_versions: Vec<String>,
    /// The distinct entrypoints.
    pub entrypoints: Vec<String>,
    /// The distinct MCP servers a call was attributed to. **Exercised, not
    /// permitted** — the name is the claim's bound, and `coverage` states why.
    #[serde(rename = "exercisedMcpServers")]
    pub exercised_mcp_servers: Vec<String>,
    /// When the context was recorded (RFC 3339 UTC).
    #[serde(rename = "recordedAt")]
    pub recorded_at: String,
    /// What this statement does not cover. Never empty — [`validate_agent`]
    /// refuses a statement whose bound is missing.
    pub coverage: Vec<String>,
}

/// Refuse an agent-context statement that states no bound.
///
/// The one invariant this type has that its sibling does not, and it is a gate
/// rather than a convention: a record without `coverage` reads as a complete
/// agent bill of materials, and CLOUD-279 measured that it is not one. Enforced
/// here so removing the bound fails rather than quietly widening the claim.
///
/// # Errors
///
/// [`UsageError`] when `coverage` is empty or the envelope is not this type's.
pub fn validate_agent(statement: &AgentStatement) -> Result<()> {
    if statement.predicate_type != AGENT_PREDICATE_TYPE {
        return Err(UsageError::raise(format!(
            "an agent-context statement must carry predicateType {AGENT_PREDICATE_TYPE}"
        )));
    }
    if statement.predicate.coverage.is_empty() {
        return Err(UsageError::raise(
            "an agent-context statement with no `coverage` claims completeness it cannot have: the permitted tool set and the effective MCP composition are readable from no file, so an unbounded record understates what was in effect",
        ));
    }
    Ok(())
}

/// A digest set for the policy bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PolicyDigest {
    /// Lowercase hex SHA-256.
    pub sha256: String,
}

/// A stored fingerprint plus the identity-function version that produced it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdentityRef {
    /// The fingerprint's lowercase hex form — also the receipt's filename key.
    pub fingerprint: String,
    /// The per-kind identity version ([`crate::identity::FindingKind::identity_version`]).
    pub version: String,
}

/// The receipt-validity verdict — the SIX states of the output contract.
///
/// It said "four" for its whole life while six variants stood below it
/// (CLOUD-1091, fixed in passing). A count in prose beside the thing it counts
/// is the drift `rules/toolchain.md` records for its own tables, and the
/// two staleness variants are exactly the pair a reader would assume away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Validity {
    /// The receipt exists, was taken in this checkout, and both recorded refs
    /// still match.
    Valid,
    /// The receipt's subject commit is no longer HEAD: an amend or a rebase
    /// produced a new commit the check never ran against.
    StaleHead,
    /// `origin/main` moved since the check ran: the branch may no longer be
    /// linear on it.
    StaleMain,
    /// No usable receipt for this check in this checkout — never recorded,
    /// unreadable, unparseable, or taken in a different clone/worktree. All
    /// fail closed to the same verdict.
    Missing,
    /// The receipt is for the right subject and still matches every recorded
    /// ref, and is older than the declaring row's `max_age` allows (CLOUD-988).
    ///
    /// Distinct from [`Validity::Missing`] because the remedy is different and a
    /// pointer that names the wrong one sends the reader looking for a step they
    /// already ran: this says *run it again*, where `Missing` says *run it*. Same
    /// reason the two staleness variants are not one.
    Expired,
    /// The receipt is otherwise good, and the field the declaring row reads says
    /// something other than what that row requires (CLOUD-1100).
    ///
    /// **This is the only variant that is a statement about what was READ rather
    /// than about the read.** Every other one answers *is there a usable receipt
    /// for this subject*; this one answers *and did it record the verdict this
    /// row needs*. It is distinct from [`Validity::Missing`] and
    /// [`Validity::Expired`] because all three have different remedies, and a
    /// pointer naming the wrong one sends the reader to run a step again when
    /// what they actually owe is a change to the subject.
    ///
    /// An **absent** field never reaches here: it is could-not-look, and it
    /// answers [`Validity::Valid`]. That direction is what lets a field bound be
    /// declared over a receipt family already on disk without invalidating a
    /// single receipt already written.
    Refuted,
}

impl Validity {
    /// The stable lowercase token used in machine output.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Validity::Valid => "valid",
            Validity::StaleHead => "stale-head",
            Validity::StaleMain => "stale-main",
            Validity::Missing => "missing",
            Validity::Expired => "expired",
            Validity::Refuted => "refuted",
        }
    }
}

/// The receipt-validity predicate, a pure function of the receipt and the git
/// facts the caller resolved: exists ∧ taken here ∧ SHA matches HEAD ∧
/// recorded main matches the current ref.
///
/// Evaluation order is the bash readers' order, made total: missing (including
/// a receipt taken in another checkout) → stale-head → stale-main → valid.
/// Fetching is the caller's job — agents fetch, gates decide.
#[must_use]
pub fn validity(
    receipt: Option<&Statement>,
    expected: &str,
    head: &str,
    current_main: &str,
    git_dir: &str,
) -> Validity {
    judged(receipt, expected, head, current_main, Some(git_dir), None)
}

/// What a statement binds besides its subject: the policy and the governing
/// surface at the subject commit (CLOUD-1544).
///
/// The two facts a PUBLISHED receipt is judged on in place of the checkout that
/// minted it. Resolved by the caller from the commit, exactly as
/// [`run_record`] resolves them when it mints, so the two cannot come to
/// disagree about what a commit binds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bound {
    /// Lowercase hex SHA-256 of `batten.toml` at the subject commit.
    pub policy_digest: String,
    /// [`crate::epoch::compute`] at the subject commit.
    pub config_epoch: String,
}

/// The validity of a PUBLISHED receipt (CLOUD-1544): one pulled from the state
/// repository rather than minted in this checkout.
///
/// **The git-dir conjunct is dropped, and only for this class.** A published
/// receipt was minted in another container by construction, so [`validity`]'s
/// "taken here" arm would refuse every one of them and the transport would be an
/// archive, not a cache. In its place the receipt is held to what its statement
/// already binds: the subject commit (as [`validity`] does), the trunk it was
/// current against (as [`validity`] does), and — the two comparisons [`validity`]
/// never makes — the policy digest and config epoch, against `bound` as resolved
/// for HEAD here. A receipt minted under another policy or another governing
/// surface is `Missing`: it attests a different question, and "run it" is the
/// remedy.
///
/// A locally minted receipt never reaches this arm: it lives in the canonical
/// store, and [`run_status`] reads the published store only where that one
/// answered `Missing`.
#[must_use]
pub fn published_validity(
    receipt: Option<&Statement>,
    expected: &str,
    head: &str,
    current_main: &str,
    bound: &Bound,
) -> Validity {
    judged(receipt, expected, head, current_main, None, Some(bound))
}

/// The one predicate both arms share: `git_dir` is the local arm's conjunct and
/// `bound` the published arm's, so neither can drift from the other on the
/// subject, the trunk, the check name or the conclusion.
fn judged(
    receipt: Option<&Statement>,
    expected: &str,
    head: &str,
    current_main: &str,
    git_dir: Option<&str>,
    bound: Option<&Bound>,
) -> Validity {
    let Some(receipt) = receipt else {
        return Validity::Missing;
    };
    let Some(subject) = receipt.subject.first() else {
        return Validity::Missing;
    };
    // THE RECEIPT'S CONTENT IS BOUND TO ITS NAME, and it was not before. Every
    // caller selects a receipt by PATH — `receipt_path` derives one from a scope
    // fingerprint of the check's name — and then asked only about the checkout,
    // the head and the trunk. Which check the receipt actually claims to record,
    // and whether it records a PASS, were never compared: the type documents
    // `conclusion` as *"always `CONCLUSION_PASS`: a failed check writes no
    // receipt"*, and that invariant was asserted in prose and enforced nowhere.
    //
    // So a receipt for another check, or one carrying any other conclusion, made
    // `receipt verified` exit `0` — a gate answering about evidence it never read
    // the claim of. `Refuted` rather than `Missing`, because the file IS there and
    // the remedy is not *run the step again*: something wrote a receipt that does
    // not say what the reader needs it to say.
    if receipt.predicate.check != expected || receipt.predicate.conclusion != CONCLUSION_PASS {
        return Validity::Refuted;
    }
    if let Some(git_dir) = git_dir
        && receipt.predicate.recorded_git_dir != git_dir
    {
        return Validity::Missing;
    }
    if let Some(bound) = bound
        && (receipt.predicate.policy_digest.sha256 != bound.policy_digest
            || receipt.predicate.config_epoch != bound.config_epoch)
    {
        return Validity::Missing;
    }
    if subject.digest.git_commit != head {
        return Validity::StaleHead;
    }
    if receipt.predicate.recorded_main != current_main {
        return Validity::StaleMain;
    }
    Validity::Valid
}

/// The git facts both verbs resolve before deciding anything. Read from the
/// refs already on disk — never fetched here.
#[derive(Debug)]
struct RepoFacts {
    /// Full SHA of HEAD.
    head: String,
    /// Full SHA of the local trunk's tracking ref (`must_land_on`, else the
    /// remote's default branch).
    main: String,
    /// The absolute git dir — per-worktree by construction.
    git_dir: String,
    /// The working-tree root, from which the state dir derives.
    repo_root: String,
}

fn repo_facts(cache: &crate::run_cache::ParseCache, root: &Path) -> Result<RepoFacts> {
    let git_dir = crate::git::store_git_dir(&cache.env(), root)
        .map_err(|_| {
            UsageError::raise("not a git repository, so there is no HEAD to key a receipt to")
        })?
        .to_str()
        .ok_or_else(|| UsageError::raise("the git directory is not valid UTF-8"))?
        .to_owned();
    // Through the one repo-root primitive (CLOUD-34), never a second toplevel
    // query: a toplevel answers with the *worktree's* own root, so a receipt
    // written from a linked worktree would key itself to a different state
    // directory than the same repository's main checkout.
    let repo_root = git::repo_root(root)?
        .to_str()
        .ok_or_else(|| UsageError::raise("the repository root is not valid UTF-8"))?
        .to_owned();
    let head = git::head_commit(&cache.env(), root).map_err(|_| {
        UsageError::raise("HEAD does not resolve, so there is no commit to key a receipt to")
    })?;
    // THE DECLARED TRUNK, NEVER `origin/main` BY NAME (CLOUD-2188, CLOUD-1795):
    // a consumer whose trunk is `trunk` had every head refused here. Read from
    // the WORKING TREE's committed authority, for the reason `run_verified`
    // records at length — config is the working tree's, state the repository's.
    let authority =
        git::worktree_root(root).unwrap_or_else(|_| std::path::PathBuf::from(&repo_root));
    let trunk = crate::worktree::declared_trunk(cache, &authority)?.ok_or_else(|| {
        UsageError::raise(format!(
            "{}, so currency cannot be judged. This is a checkout problem, not a verification failure",
            crate::worktree::NO_TRUNK
        ))
    })?;
    // `resolve_ref` answers `None` for a ref that is simply not there, and this
    // caller owes that case its own reading (CLOUD-51): a missing trunk is a
    // checkout that cannot be judged, never a checkout that is current.
    let main = git::resolve_ref(&cache.env(), root, &trunk.tracking)?.ok_or_else(|| {
        UsageError::raise(format!(
            "{} does not resolve, so currency cannot be judged. This is a checkout problem, not a verification failure",
            trunk.tracking
        ))
    })?;
    Ok(RepoFacts {
        head,
        main,
        git_dir,
        repo_root,
    })
}

/// The canonical receipt path for a check: `<state>/receipts/<fingerprint>.json`.
fn receipt_path(
    cache: &crate::run_cache::ParseCache,
    repo_root: &str,
    check: &str,
) -> Result<std::path::PathBuf> {
    let fingerprint = identity::scope_fingerprint(check, RECEIPT_SCOPE_KEY);
    Ok(state::repo_state_dir_in(
        &cache.env(),
        &crate::git::state_checkout(&cache.env(), Path::new(repo_root)),
    )?
    .join("receipts")
    .join(format!("{}.json", fingerprint.to_hex())))
}

/// One (head, base) slot's row key in the `check_slot` table (CLOUD-2979):
/// the check's fingerprint, then `<head>.<base>`. A sibling of the canonical
/// receipt store, never inside it: that store is one file per check.
fn slot_key(check: &str, head: &str, base: &str) -> Vec<u8> {
    let fingerprint = identity::scope_fingerprint(check, RECEIPT_SCOPE_KEY);
    let mut key = fingerprint.to_hex().as_bytes().to_vec();
    key.push(0);
    key.extend_from_slice(format!("{head}.{base}").as_bytes());
    key
}

/// The statement filed under one (head, base) slot of `check`, or `None`.
fn load_slot(
    stores: &dyn batten_facts::unit_store::Stores,
    repo_root: &str,
    check: &str,
    head: &str,
    base: &str,
) -> Option<Statement> {
    let units = crate::record::open_units(stores, Path::new(repo_root))?;
    let bytes = units
        .get(
            batten_facts::unit_store::CHECK_SLOT,
            &slot_key(check, head, base),
        )
        .ok()??;
    let statement: Statement = batten_facts::json::from_slice(&bytes).ok()?;
    (statement.statement_type == STATEMENT_TYPE && statement.predicate_type == PREDICATE_TYPE)
        .then_some(statement)
}

/// The base the gate this receipt records actually judged (CLOUD-2253 A3):
/// the speculation's base when a lap published one (`BATTEN_SPEC_BASE`), else
/// the tracking ref. A published base that will not resolve is not a base, so
/// the tracking ref answers.
fn judged_base(cache: &crate::run_cache::ParseCache, root: &Path, facts: &RepoFacts) -> String {
    cache
        .env()
        .var(crate::speculation::PUBLISHED_AS)
        .filter(|base| !base.trim().is_empty())
        .and_then(|base| {
            git::resolve_ref(&cache.env(), root, base.trim())
                .ok()
                .flatten()
        })
        .unwrap_or_else(|| facts.main.clone())
}

/// The directory, under the canonical receipt store, that receipts pulled from
/// the state repository are materialised into (CLOUD-1544).
///
/// **The stamp is the location.** A pulled statement is byte-identical to the
/// one its producer minted, so nothing inside it can say "published" without
/// changing every reader's bytes; where it lives says it instead. A subdirectory,
/// as `overrides/` is, so every reader that lists the store's top-level files
/// reads exactly what it read before.
pub const PUBLISHED_DIR: &str = "published";

/// Where a published receipt for `check` is materialised.
fn published_path(
    cache: &crate::run_cache::ParseCache,
    repo_root: &str,
    check: &str,
) -> Result<std::path::PathBuf> {
    let fingerprint = identity::scope_fingerprint(check, RECEIPT_SCOPE_KEY);
    Ok(state::repo_state_dir_in(
        &cache.env(),
        &crate::git::state_checkout(&cache.env(), Path::new(repo_root)),
    )?
    .join("receipts")
    .join(PUBLISHED_DIR)
    .join(format!("{}.json", fingerprint.to_hex())))
}

/// The [`Bound`] HEAD carries here, resolved as [`run_record`] resolves it.
fn head_bound(cache: &crate::run_cache::ParseCache, root: &Path) -> Result<Bound> {
    let policy = git::show(&cache.env(), root, "HEAD", crate::config_model::CONFIG_FILE)
        .map_err(|_| {
            UsageError::raise(
                "batten.toml is not committed at HEAD, so there is no policy to digest",
            )
        })?
        .into_bytes();
    Ok(Bound {
        policy_digest: hex_sha256(&policy),
        config_epoch: crate::epoch::compute(cache, root, Some("HEAD"))?,
    })
}

/// A head-keyed check's verdict over THIS checkout's stores: the canonical
/// receipt, else the slot filed for this (head, trunk) pair (CLOUD-2253 A3).
///
/// THE SLOT ANSWERS ONLY A YES. The canonical receipt is the most recent and
/// says why a miss is a miss — another head, another trunk — so a missing or
/// stale slot leaves its verdict standing.
///
/// The mediated path reads this half only: it computes no config epoch, so the
/// published fallback below stays off the hot path.
fn local_head_validity(
    cache: &crate::run_cache::ParseCache,
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    facts: &RepoFacts,
    check: &str,
) -> Validity {
    let canonical = receipt_path(cache, &facts.repo_root, check)
        .ok()
        .and_then(|path| load_statement(files, &path));
    let verdict = validity(
        canonical.as_ref(),
        check,
        &facts.head,
        &facts.main,
        &facts.git_dir,
    );
    if verdict == Validity::Valid {
        return verdict;
    }
    let slot = load_slot(stores, &facts.repo_root, check, &facts.head, &facts.main);
    match validity(
        slot.as_ref(),
        check,
        &facts.head,
        &facts.main,
        &facts.git_dir,
    ) {
        Validity::Valid => Validity::Valid,
        _ => verdict,
    }
}

/// `head`-keyed validity: this checkout's stores first, the published one where
/// they answered `Missing` (CLOUD-1544).
///
/// Only `Missing` falls through. Every other local verdict is a statement about a
/// receipt THIS checkout minted, and a published one must not paper over a
/// stale or refuted local reading.
fn head_validity(
    cache: &crate::run_cache::ParseCache,
    facts: &RepoFacts,
    check: &str,
) -> Result<Validity> {
    let files = cache.files();
    let local = local_head_validity(cache, cache.stores(), files, facts, check);
    if local != Validity::Missing {
        return Ok(local);
    }
    // THE PULLED SLOT ROW FIRST (CLOUD-1544): a verify receipt minted in
    // another container crosses as a `CHECK_SLOT` row, which the local arm
    // never accepts (its `recorded_git_dir` is that container's), so it is
    // judged here, under the bound, as the branch ref's statement file was.
    let Some(published) = load_slot(
        cache.stores(),
        &facts.repo_root,
        check,
        &facts.head,
        &facts.main,
    )
    .or_else(|| {
        published_path(cache, &facts.repo_root, check)
            .ok()
            .and_then(|path| load_statement(files, &path))
    }) else {
        return Ok(local);
    };
    Ok(published_validity(
        Some(&published),
        check,
        &facts.head,
        &facts.main,
        &head_bound(cache, Path::new("."))?,
    ))
}

/// File `statement` under its (head, base) slot: one row, filed at the head it
/// judged, so the landed prune retires it and no count ever evicts one.
fn file_slot(
    stores: &dyn batten_facts::unit_store::Stores,
    repo_root: &str,
    check: &str,
    statement: &Statement,
) -> Result<()> {
    let head = statement
        .subject
        .first()
        .map_or_default(|subject| subject.digest.git_commit.as_str());
    let units = crate::record::open_units(stores, Path::new(repo_root))
        .ok_or_else(|| anyhow::anyhow!("receipt slot: the unit store will not open"))?;
    let json = batten_facts::json::to_string_pretty(statement)?;
    units
        .put(
            batten_facts::unit_store::CHECK_SLOT,
            &slot_key(check, head, &statement.predicate.recorded_main),
            format!("{json}\n").as_bytes(),
            head,
        )
        .map_err(|error| anyhow::anyhow!("receipt slot: {error}"))
}

/// Resolve the verdict for each named check, for a caller that must not do I/O.
///
/// `hook::adjudicate` is contractually pure — "no I/O, no environment, no
/// clock" — so a mediated call cannot evaluate a receipt predicate itself. This
/// is the boundary half: the hook's entry point resolves the facts once and
/// hands them in as data, exactly as it already does for the bypass hatch. The
/// predicate stays [`validity`], unchanged and total, so the `hook` surface and
/// `receipt status` cannot come to disagree about what a valid receipt is.
///
/// `None` means **could not look**, not "no receipts": outside a checkout, or
/// with an `origin/main` that does not resolve, there are no git facts to judge
/// against. A caller reads that as allow — the fail-open posture every retiring
/// guard has, and the one CLOUD-312 §5 preserves end to end. It is deliberately
/// distinct from `Some(Missing)`, which is a real verdict about a real
/// repository and denies.
/// Where each agent-sourced check's record lives on this call, resolved once
/// (CLOUD-859).
///
/// **One resolution for every check, rather than one per check.** Both readers —
/// the receipt verdict and the policy input's record set — ask about the same
/// checks on the same call, and each of them used to call [`git::git_dir`]
/// per check. The subjects a declared key resolves to are facts about the
/// checkout, so they are resolved here, at the boundary, exactly as
/// [`verdicts`] resolves them for the receipt store.
pub(crate) struct SourcedStore {
    /// The absolute git dir — per-worktree by construction, as [`RepoFacts`].
    git_dir: std::path::PathBuf,
    /// The subject each check's record files under, by check name.
    subjects: BTreeMap<String, String>,
}

impl SourcedStore {
    /// Where `check`'s record lives, or `None` if no subject resolved for it.
    fn path(&self, check: &str) -> Option<std::path::PathBuf> {
        let subject = self.subjects.get(check)?;
        Some(crate::facts::sourced_path(&self.git_dir, check, subject))
    }

    /// Read one agent-sourced fact's record, if it exists and parses
    /// (CLOUD-776).
    ///
    /// The I/O half, at the boundary — the deciding half is
    /// [`crate::facts::sourced`] and is pure. Unreadable and unparseable both
    /// answer `None`, which that function turns into
    /// [`crate::facts::Look::CouldNotLook`]: fail closed to *we do not know*,
    /// never to a fact. A record filed under a DIFFERENT subject is simply
    /// absent here, and lands on that same arm — which is the whole of
    /// CLOUD-859's fix, since the existing three-valued contract already carries
    /// it and no new verdict was needed.
    pub(crate) fn record(
        &self,
        files: &dyn crate::fsio::files::Files,
        check: &str,
    ) -> Option<crate::facts::Sourced> {
        crate::facts::Sourced::parse(&files.source_text(&self.path(check)?).ok()?)
    }

    /// Whether `check`'s record is older than the declaring row's bound
    /// (CLOUD-988).
    ///
    /// Discarded on this path until CLOUD-859: `max_ages` reached
    /// `receipt_facts` and the agent-sourced loop never read it, so neither the
    /// head nor the clock bounded the evidence. Reads the file's mtime rather
    /// than the record's own `seen_at`, because [`older_than`] is already the
    /// one spelling of *how old is a receipt* and a second one is a second thing
    /// to drift.
    pub(crate) fn expired(
        &self,
        files: &dyn crate::fsio::files::Files,
        check: &str,
        max_age: u64,
        now: std::time::SystemTime,
    ) -> bool {
        self.path(check)
            .is_some_and(|path| older_than(files, &path, max_age, now))
    }
}

/// Resolve the subject every agent-sourced check on this call files under.
///
/// `None` is **could not look** and takes the whole agent-sourced arm with it —
/// the fail-open direction [`verdicts`] documents, and for its reason: a gate
/// that cannot see the repository must not become a gate that denies everything.
/// An empty `checks` answers an empty store having done no git work at all,
/// which is the narrowing every other fact on this path applies.
pub(crate) fn sourced_store(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    checks: &[(&String, &ReceiptKey)],
    named: Option<&str>,
) -> Option<SourcedStore> {
    sourced_store_in(cache, root, checks, named)
}

/// [`sourced_store`] read from the checkout at `here`, so a case can hand it a
/// branch or a detached HEAD rather than whichever the suite's own checkout
/// happens to be (CLOUD-2475).
fn sourced_store_in(
    cache: &crate::run_cache::ParseCache,
    here: &Path,
    checks: &[(&String, &ReceiptKey)],
    named: Option<&str>,
) -> Option<SourcedStore> {
    if checks.is_empty() {
        return Some(SourcedStore {
            git_dir: std::path::PathBuf::new(),
            subjects: BTreeMap::new(),
        });
    }
    let git_dir = crate::git::store_git_dir(&cache.env(), here).ok()?;
    // Resolved once, and only where a row asked — a head-keyed caller must not
    // pay a branch lookup for a question it never asks. `current_branch` rather
    // than `branch_facts`: that one also counts this branch's own commits, which
    // `branch_validity` needs and a record filed by name does not.
    let head = if checks.iter().any(|(_, key)| **key == ReceiptKey::Head) {
        Some(git::head_commit(&cache.env(), here).ok()?)
    } else {
        None
    };
    let branch = if checks.iter().any(|(_, key)| **key == ReceiptKey::Branch) {
        Some(git::current_branch(&cache.env(), here).ok()??)
    } else {
        None
    };
    // `named` over an agent-sourced check is REFUSED AT LOAD
    // (`rules::validate_keying`), so this is reachable only from a policy
    // assembled in-process. Resolved anyway rather than left to a wildcard arm
    // below: `_ =>` would silently absorb a fourth keying, which is the shape
    // `facts.rs`'s own no-wildcard scan exists to refuse.
    let named = if checks.iter().any(|(_, key)| **key == ReceiptKey::Named) {
        Some(named.filter(|value| safe_subject(value))?.to_owned())
    } else {
        None
    };
    let mut subjects = BTreeMap::new();
    for (check, key) in checks {
        let subject = match key {
            ReceiptKey::Head => head.clone()?,
            ReceiptKey::Branch => branch.clone()?,
            ReceiptKey::Named => named.clone()?,
            // `delta` over an agent-sourced check is REFUSED AT LOAD
            // (`rules::validate_keying`) for the reason `named` is, one step
            // further along: the identity needs the row's `key_base`, and a
            // `[[fact]]` row has no such column to read one from. So this is
            // reachable only from a policy assembled in-process, and it answers
            // could-not-look rather than fabricating a subject — written out
            // rather than wildcarded, because `_ =>` would silently absorb a
            // FIFTH keying, which is what the no-wildcard rule above is for.
            ReceiptKey::Delta => return None,
        };
        subjects.insert((*check).clone(), subject);
    }
    Some(SourcedStore { git_dir, subjects })
}

/// The subject ONE agent-sourced fact's record is written under (CLOUD-859).
///
/// The write half of [`sourced_store`], and separate from it because the two
/// sides ask on different calls: the read resolves subjects for the checks a
/// mediated call requires, and the write resolves one for the fact whose command
/// just ran. That difference is exactly why
/// [`crate::config_check::rules::validate_keying`] refuses `named` for an agent-sourced
/// check — this envelope carries no subject to project — so the third arm is
/// unreachable through a loaded config and is written out rather than wildcarded.
fn sourced_subject(
    cache: &crate::run_cache::ParseCache,
    here: &Path,
    key: ReceiptKey,
    named: Option<&str>,
) -> Option<String> {
    match key {
        ReceiptKey::Head => git::head_commit(&cache.env(), here).ok(),
        ReceiptKey::Branch => git::current_branch(&cache.env(), here).ok()?,
        ReceiptKey::Named => named
            .filter(|value| safe_subject(value))
            .map(ToOwned::to_owned),
        // Refused at load for an agent-sourced check, as `named` is and for one
        // reason further on: the identity is taken against the row's `key_base`
        // and a `[[fact]]` row carries none. Could-not-look here, never a
        // fabricated subject — a write filed under a subject the reader resolves
        // differently is the confusion every keying in this enum exists to avoid.
        ReceiptKey::Delta => None,
    }
}

/// Write one agent-sourced fact's record (CLOUD-776).
///
/// The only write this channel makes, and it carries a COUNT rather than the
/// buffer it was derived from (rule 4): a command's stdout can hold anything, so
/// nothing under the state root may reproduce it.
///
/// **Filed under the key the declaring row states** (CLOUD-859), resolved here
/// because `adjudicate` may not look and the reader resolves the same subject
/// the same way. `rules::validate` refuses one check required under two keys, so
/// there is exactly one subject to file under and the two halves cannot disagree
/// about where the record is.
///
/// # Errors
///
/// Propagates a failure to locate the git dir, to resolve the key's subject, or
/// to write the record. A caller on the mediated path treats that as *could not
/// record* and allows — a hook that cannot write a fact must not become the
/// reason work stops.
pub fn record_sourced(
    cache: &crate::run_cache::ParseCache,
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    name: &str,
    key: ReceiptKey,
    named: Option<&str>,
    record: &crate::facts::Sourced,
) -> Result<()> {
    record_sourced_in(cache, files, root, name, key, named, record)
}

/// [`record_sourced`] filed in the checkout at `here`, so a case writes into its
/// own fixture repository and never into the suite's checkout (CLOUD-2904).
fn record_sourced_in(
    cache: &crate::run_cache::ParseCache,
    files: &dyn crate::fsio::files::Files,
    here: &Path,
    name: &str,
    key: ReceiptKey,
    named: Option<&str>,
    record: &crate::facts::Sourced,
) -> Result<()> {
    let git_dir = crate::git::store_git_dir(&cache.env(), here).map_err(|_| {
        UsageError::raise(
            "not a git repository, so there is nowhere an agent-sourced fact could be recorded",
        )
    })?;
    let subject = sourced_subject(cache, here, key, named).ok_or_else(|| {
        UsageError::raise(
            "the declared key's subject does not resolve in this checkout, so there is no subject to file an agent-sourced record under",
        )
    })?;
    let path = crate::facts::sourced_path(&git_dir, name, &subject);
    if let Some(parent) = path.parent() {
        files.create_dir_all(parent)?;
    }
    files.replace(&path, record.render().as_bytes())?;
    Ok(())
}

/// The subject a [`ReceiptKey::Delta`] receipt is filed under (CLOUD-1547).
///
/// **One identity, read through the function the mint writes under.**
/// [`crate::git::branch_patch_id`] is a merge-base diff over COMMITTED bytes with
/// line numbers excluded, so a rebase that changes no content resolves to the
/// same name and one changed line resolves to a different one. Re-deriving that
/// here — from a tip diff, from the path lists, from anything else — would be a
/// second notion of *the same change*, free to disagree with the mint's about
/// exactly the rebase this keying exists to survive. The mint calls the same
/// function; that shared call IS the agreement.
///
/// `None` is three things at once and they are one answer here: the base does not
/// resolve (on the hook path; `receipt status` refuses that case first), the
/// identity could not be computed, and **the diff is empty**. A
/// branch that changed nothing has no identity — `cumulative_patch_id` refuses to
/// mint one so two empty changes cannot compare equal — and the caller reads that
/// as [`Validity::Missing`] rather than as could-not-look, for the reason stated
/// at the call site.
///
/// Held to [`safe_subject`] before it is returned, because it is about to become
/// a path component and the writer refuses exactly what the reader refuses — the
/// two halves disagreeing about which filenames exist is the confusion
/// [`safe_subject`]'s own doc records.
/// **Resolved against the REPO ROOT the caller already holds, never `"."`.**
/// `batten hook` is invoked with whatever cwd the harness had, which is routinely
/// a subdirectory and can be outside the repository altogether. Opening `"."`
/// there reaches a different repository or none, `branch_patch_id` answers `None`,
/// and — because `None` is `Missing` at the call site rather than could-not-look —
/// a `delta`-keyed row would refuse EVERY call whatever receipt is on disk. That
/// is the direction that gets a guard switched off, and it is invisible from any
/// fixture that happens to run at the root. Every other arm here already reads
/// [`RepoFacts`]; this one now does too, so a single reading of "where is the
/// repository" serves them all.
fn delta_subject(
    cache: &crate::run_cache::ParseCache,
    repo_root: &str,
    base: &str,
) -> Option<String> {
    git::branch_patch_id(&cache.env(), Path::new(repo_root), base)
        .ok()
        .flatten()
        .filter(|identity| safe_subject(identity))
}

/// Where a receipt for `check` under `key` lives, so its age can be read.
///
/// One spelling per keying, taken from the four validity functions rather than
/// invented here — a second spelling of a receipt filename is a second thing to
/// drift, and the store this reads has to be the store they read.
///
/// `delta` is the already-resolved patch identity rather than a base ref this
/// would resolve itself (CLOUD-1547): the caller has it, and re-deriving it here
/// would be a second reading of the one identity the mint filed under.
fn receipt_file(
    cache: &crate::run_cache::ParseCache,
    facts: &RepoFacts,
    check: &str,
    key: ReceiptKey,
    branch: Option<&str>,
    named: Option<&str>,
    delta: Option<&str>,
) -> Option<std::path::PathBuf> {
    let store = Path::new(&facts.git_dir).join("batten-receipts");
    match key {
        ReceiptKey::Head => receipt_path(cache, &facts.repo_root, check).ok(),
        ReceiptKey::Branch => branch.map(|branch| store.join(branch_receipt_name(check, branch))),
        // One filename shape for both, deliberately: a `delta` subject is a
        // patch identity and a `named` subject is a value the call supplied, and
        // both are held to `safe_subject` before they get here, so the store has
        // one spelling for *a receipt filed under a subject* rather than two.
        ReceiptKey::Named => named.map(|subject| store.join(format!("{check}.{subject}"))),
        ReceiptKey::Delta => delta.map(|subject| store.join(format!("{check}.{subject}"))),
    }
}

/// Whether the receipt at `path` is older than `max_age` seconds at `now`.
///
/// **`false` on anything it cannot establish**, which is the fail-open direction
/// every other could-not-look in this module takes: a filesystem with no mtime, a
/// clock behind the file's timestamp, or an unreadable stat leaves the verdict
/// exactly as the validity functions decided it. An age nobody could measure must
/// not become a refusal — that would make a guard fail on a property of the
/// environment rather than of the work.
fn older_than(
    files: &dyn crate::fsio::files::Files,
    path: &Path,
    max_age: u64,
    now: std::time::SystemTime,
) -> bool {
    let Some(modified) = files.modified(path) else {
        return false;
    };
    now.duration_since(modified)
        .is_ok_and(|elapsed| elapsed.as_secs() > max_age)
}

/// The receipt verdicts for `checks`, one per check.
///
/// `max_ages` carries CLOUD-988's declared bounds, and `now` is the clock those
/// bounds are read against — **handed in rather than taken**, the waiver table's
/// precedent, so the decision this feeds stays a pure function of facts somebody
/// else resolved.
pub(crate) fn verdicts(
    cache: &crate::run_cache::ParseCache,
    checks: &BTreeMap<String, ReceiptKey>,
    subject: Option<&str>,
    key_bases: &BTreeMap<String, String>,
    max_ages: &BTreeMap<String, u64>,
    field_bounds: &BTreeMap<String, crate::config_model::FieldBound>,
    now: std::time::SystemTime,
) -> Option<BTreeMap<String, Validity>> {
    let files = cache.files();
    let facts = repo_facts(cache, Path::new(".")).ok()?;
    // Resolved once, and only when a branch-keyed row asked for it: a head-keyed
    // caller must not pay two extra git invocations for a question it never
    // asks. `None` here is "could not look" rather than a missing receipt — see
    // [`branch_facts`] for why that direction is the safe one.
    //
    // COULD-NOT-LOOK FOR THE CHECKS THAT NEEDED IT, NEVER THE WHOLE CALL
    // (CLOUD-2437). Taking the whole map to `None` here let one unresolvable
    // subject allow every other row on the call: a `named` row keyed on an
    // argument a bare `gh pr ready` does not carry switched off the `delta`-keyed
    // review rows beside it. The checks below that read this answer `Valid`, the
    // allow could-not-look already meant, and every other check is still judged.
    let branch = checks
        .values()
        .any(|key| *key == ReceiptKey::Branch)
        .then(|| branch_facts(cache, Path::new(&facts.repo_root), &facts.main))
        .flatten();
    // The same shape one line up, and the same reason (CLOUD-987): resolved only
    // when a `named`-keyed row asked, and `None` is could-not-look for the
    // `named` checks alone.
    //
    // A subject this engine will not file under is not a receipt verdict — it is
    // not having looked. Refusing on it would turn a judgement about the shape of
    // an argument into a judgement about the receipt, and `safe_subject` explains
    // why the bad value is refused rather than rewritten.
    let named = checks
        .values()
        .any(|key| *key == ReceiptKey::Named)
        .then(|| {
            subject
                .filter(|value| safe_subject(value))
                .map(ToOwned::to_owned)
        })
        .flatten();
    Some(
        checks
            .iter()
            .map(|(check, key)| {
                // RESOLVED ONCE PER CHECK, and the three readings below share it.
                //
                // Per CHECK rather than per call, which is the narrowing the arm
                // below states: the base is a property of the row, so two rows
                // keying on different bases must not answer from whichever was
                // read first. Within one check there is exactly one base and
                // therefore exactly one identity, so recomputing it was buying
                // nothing.
                //
                // It is not free to recompute: each call is a repository open
                // plus a merge-base walk and a tree diff, and the validity, the
                // `max_age` branch and the `requires_field` branch each wanted
                // it — so a row declaring both paid THREE of them on every
                // mediated call, against the ~100 ms budget `perf-assert` holds
                // this path to. `Option` is the same three-valued answer the
                // arms already read; computing it here changes no verdict.
                //
                // Only a `delta`-keyed check pays anything at all: every other
                // keying leaves this `None` without opening a repository, which
                // is the same cheap-when-irrelevant `max_age` takes below.
                let delta_identity = if *key == ReceiptKey::Delta {
                    key_bases
                        .get(check)
                        .and_then(|base| delta_subject(cache, &facts.repo_root, base))
                } else {
                    None
                };
                let verdict = match key {
                    ReceiptKey::Head => {
                        local_head_validity(cache, cache.stores(), files, &facts, check)
                    }
                    // `None` above is could-not-look for this check: allow it.
                    ReceiptKey::Branch => {
                        branch.as_ref().map_or(Validity::Valid, |(branch, own)| {
                            branch_validity(
                                (cache, files),
                                Path::new(&facts.repo_root),
                                &facts.git_dir,
                                check,
                                branch,
                                &facts.head,
                                *own,
                            )
                        })
                    }
                    ReceiptKey::Named => named.as_ref().map_or(Validity::Valid, |value| {
                        named_validity(files, &facts.git_dir, check, value)
                    }),
                    // Resolved once per CHECK rather than once per call, which is
                    // the distinction `branch` and `named` do not have to make:
                    // the base is a property of the ROW, so a call-level hoist
                    // would answer two rows keying on different bases from
                    // whichever was read first. `delta_identity` above is that
                    // per-check binding, and the `*key == ReceiptKey::Delta`
                    // guard is what keeps every other keying from paying for it.
                    //
                    // `Missing` RATHER THAN COULD-NOT-LOOK, which is the
                    // opposite of the two arms above and is the deliberate half
                    // (CLOUD-1547). An unresolvable base or an empty diff means
                    // there is no change to have reviewed; answering could-not-
                    // look would allow the call, so a branch whose base does not
                    // resolve could push anything. A branch with nothing to
                    // review is refused and says so, which is loud and cheap to
                    // clear, where the permissive direction is silent.
                    ReceiptKey::Delta => delta_identity
                        .as_ref()
                        .map_or(Validity::Missing, |identity| {
                            named_validity(files, &facts.git_dir, check, identity)
                        }),
                };
                // THE AGE IS READ LAST, AND ONLY OVER A RECEIPT THAT WAS
                // OTHERWISE GOOD (CLOUD-988). A receipt already Missing or stale
                // has a more specific answer and a different remedy; downgrading
                // it to Expired would replace a precise pointer with a vaguer
                // one. And a repository declaring no bound pays no `stat` at all
                // — CLOUD-460's cheap-when-irrelevant, applied to the column.
                let verdict = match (verdict, max_ages.get(check)) {
                    (Validity::Valid, Some(&max_age)) => receipt_file(
                        cache,
                        &facts,
                        check,
                        *key,
                        branch.as_ref().map(|(branch, _)| branch.as_str()),
                        named.as_deref(),
                        delta_identity.as_deref(),
                    )
                    .filter(|path| older_than(files, path, max_age, now))
                    .map_or(Validity::Valid, |_| Validity::Expired),
                    (verdict, _) => verdict,
                };
                // THE FIELD IS READ LAST, AND ONLY OVER A RECEIPT THAT SURVIVED
                // EVERYTHING ABOVE (CLOUD-1100) — the same ordering `max_age`
                // takes one arm up, for the same reason. A receipt that is
                // missing, stale or expired already has a more specific answer
                // and a different remedy, and reading a field out of it would
                // replace that pointer with a vaguer one. A repository declaring
                // no bound opens no receipt at all.
                let verdict = match (verdict, field_bounds.get(check)) {
                    (Validity::Valid, Some(bound)) => receipt_file(
                        cache,
                        &facts,
                        check,
                        *key,
                        branch.as_ref().map(|(branch, _)| branch.as_str()),
                        named.as_deref(),
                        delta_identity.as_deref(),
                    )
                    .map_or(Validity::Valid, |path| {
                        if field_refutes(files, &path, bound) {
                            Validity::Refuted
                        } else {
                            Validity::Valid
                        }
                    }),
                    (verdict, _) => verdict,
                };
                (check.clone(), verdict)
            })
            .collect(),
    )
}

/// The two facts a branch-keyed verdict needs beyond [`repo_facts`]: which branch
/// HEAD is on, and how many commits that branch carries of its own.
///
/// **`None` is "could not look", never a missing receipt.** A detached HEAD has
/// no branch to key a claim on, and a rebase detaches — so denying there would
/// refuse every edit during a rebase conflict resolution, the one moment the
/// workflow contract says a human decision is required. Every caller must map
/// `None` to its own "cannot answer" outcome and never to a verdict.
///
/// Extracted so the mediated row ([`verdicts`]) and the CLI ([`run_status`])
/// resolve it identically (CLOUD-741). They previously could not: a `receipt`
/// rule is pinned to `RuleScope::MediatedCall`, so `verify` had re-implemented
/// the branch-keyed question in shell as a presence test — strictly weaker than
/// this, and green on the exact restart CLOUD-516 was filed for.
fn branch_facts(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    main: &str,
) -> Option<(String, usize)> {
    let branch = crate::git::current_branch(&cache.env(), root).ok()??;
    let own = own_commit_count(cache, root, main)?;
    Some((branch, own))
}

/// How many commits this branch carries that `origin/main` does not, or `None`
/// for "could not look".
///
/// Resolved separately from [`RepoFacts`] because a head-keyed receipt never
/// needs it and it costs a git invocation on the mediated hot path. `None`
/// propagates to the fail-open posture `verdicts` documents: a gate that cannot
/// see the repository must not become a gate that denies everything.
///
/// **A range, not a reachability verdict.** CLOUD-36 forbids deciding anything
/// by ancestry — a rebased landing is invisible to it — and leaves range forms
/// legal precisely because selecting which commits to count is a different act
/// from concluding one commit contains another. This counts; it concludes
/// nothing about whether the branch landed.
fn own_commit_count(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    main: &str,
) -> Option<usize> {
    git::commit_count(&cache.env(), root, &format!("{main}..HEAD")).ok()
}

/// The filename a branch-keyed receipt takes: `<check>.<branch>`, with every
/// path separator replaced.
///
/// **A crate↔task contract, not an internal detail.** `mise-tasks/claim-check.sh`
/// mints this file and this reads it, so the two spellings must agree exactly or
/// the gate silently reports a missing receipt for one that exists — a deny on a
/// claim that was made. A slash is the one character a filename cannot carry and
/// a branch name routinely does; nothing else in a branch name needs escaping
/// here. `tests::the_branch_receipt_filename_matches_the_minting_task` is what
/// stops the two halves drifting.
fn branch_receipt_name(check: &str, branch: &str) -> String {
    format!("{check}.{}", branch.replace('/', "-"))
}

/// Whether a receipt exists for `check` against the subject the call named
/// (CLOUD-987).
///
/// **The subject is not a ref, so neither staleness verdict is reachable here.**
/// [`Validity::StaleHead`] and [`Validity::StaleMain`] both compare a recorded
/// ref against the checkout, and the subject of a `named` receipt is a row on
/// somebody's board — a commit moving says nothing about it. So this answers
/// existence, and says so rather than implying more.
///
/// **THIS FUNCTION STILL DOES NOT ESTABLISH RECENCY, AND NO LONGER HAS TO.** The
/// division is the load-bearing part: `adjudicate` reads no clock — pinned by
/// `adjudicate_reads_no_clock_even_now_that_a_waiver_can_lapse` — so a clock
/// belongs where the waiver table's does, supplied by the boundary and never
/// taken inside the decision. CLOUD-988 supplied it: a row declares `max_age`,
/// [`receipt_validity`] is handed a `now`, and a `Valid` answer from here is
/// downgraded to [`Validity::Expired`] when the receipt file is older than the
/// bound. So the answer this variant gives is still *which subject*, and *how
/// fresh* is one layer out.
///
/// Which means CLOUD-312's row 2 IS expressible now, and is configured
/// (`an-update-owes-a-recent-read`) — the sentence that said otherwise outlived
/// the column that closed it. The age read there is the receipt file's **mtime**,
/// not a field of its body: nothing here parses the receipt, so there is no
/// half-read line to mistake for a verdict.
///
/// No `replace('/', "-")` twin to [`branch_receipt_name`]: a branch name
/// legitimately contains separators and is rewritten, where a subject that
/// contains one is refused by `safe_subject` before it reaches here. Rewriting
/// would let two subjects collide onto one receipt.
fn named_validity(
    files: &dyn crate::fsio::files::Files,
    git_dir: &str,
    check: &str,
    subject: &str,
) -> Validity {
    let path = Path::new(git_dir)
        .join("batten-receipts")
        .join(format!("{check}.{subject}"));
    if files.source_text(&path).is_ok() {
        Validity::Valid
    } else {
        Validity::Missing
    }
}

/// Whether a branch-keyed receipt for `check` on `branch` still describes this
/// branch.
///
/// A new commit cannot invalidate it ([`Validity::StaleHead`] stays unreachable):
/// a branch-keyed receipt attests to a decision about the *work* rather than to a
/// set of bytes, and a SHA-keyed claim would demand a re-claim per commit — the
/// false-positive rate that gets a guard bypassed. That asymmetry is the whole
/// reason the second keying exists.
///
/// **But existence alone is not the verdict, and CLOUD-516 is why.** A branch NAME
/// outlives the branch it described: `git checkout -B <name> origin/main` is the
/// documented remedy once a PR merges, and it repoints the name at a new base and
/// discards the old commits while this file, keyed by the name, survives. Measured
/// 2026-08-13 — a receipt naming CLOUD-230 authorised every edit behind four
/// unrelated stories, and reported nothing. A gate passing on evidence that
/// expired is the silent false green this repository treats as worse than no gate.
///
/// So the receipt records the `origin/main` it was minted against, and is void
/// ([`Validity::StaleMain`]) when **both** halves hold:
///
/// ```text
/// situation                                    base moved   own   ahead   verdict
/// ---------------------------------------------------------------------------------
/// claim, then work                             no           0->n  -       valid
/// a lap rebases onto newer main                yes          >=1   -       VALID
/// main moves, branch untouched                 yes          >=1   -       valid
/// checkout -B <name> origin/main after a merge yes          0     >0      VOID
/// branch cut from an earlier main, unrebased   yes          0     0       VALID
/// ```
///
/// **The last row is CLOUD-1091 and it is the one this comparison got wrong for
/// its whole life.** `recorded != head` is symmetric and the situation is not:
/// it fires just as readily when the receipt's base is NEWER than HEAD, which is
/// an ordinary freshly-cut branch in a repository landing ~40 commits a day. The
/// receipt is then more current than the branch, and the remedy the refusal
/// prescribes — take the evidence again — appends a correct base and changes
/// nothing, because the comparison still runs against HEAD. Measured
/// 2026-08-28: three honest searches, three identical refusals, cleared only by
/// a fast-forward merge the message never mentions.
///
/// So the conjunct is the DIRECTION: void only where HEAD carries commits the
/// recorded base does not, which is the restart and nothing else.
///
/// **The own-commits half is what makes this safe to ship.** The obvious rule —
/// void it whenever the base moves — fires on every `land` lap, because a lap
/// rebases onto the current `origin/main` and that is the loop working, not a
/// fault. A restart is the one state with a moved base and nothing of its own,
/// because the restart discarded the commits that were the branch. No timestamps,
/// no reflog, no heuristics.
///
/// **"Base moved" is read off HEAD, not off a merge base**, and the two are the
/// same commit in the only case that reaches the comparison: with no commits of
/// its own the branch sits at or below `origin/main`, so where it forks *is*
/// HEAD. That equivalence is what keeps CLOUD-36 satisfied — nothing here decides
/// anything by reachability — and it drops a git invocation from the mediated hot
/// path, since HEAD is already resolved for the head-keyed rows.
///
/// A receipt carrying no `base` line is void rather than valid, so receipts
/// predating this change do not grandfather themselves in.
///
/// Read from `--git-dir` first, so a worktree's own claim answers for it; on a
/// miss, from the common git dir, where the checkout holding the branch minted
/// it (CLOUD-3013).
fn branch_validity(
    (cache, files): (
        &crate::run_cache::ParseCache,
        &dyn crate::fsio::files::Files,
    ),
    root: &Path,
    git_dir: &str,
    check: &str,
    branch: &str,
    head: &str,
    own: usize,
) -> Validity {
    let judged = branch_validity_with(files, git_dir, check, branch, head, own, |base, head| {
        moved_forward(cache, root, base, head)
    });
    // A BRANCH IS THE REPOSITORY'S, NOT THE WORKTREE'S (CLOUD-3013): a claim
    // minted in the checkout that holds the branch lives in the common git dir,
    // and a lap worktree's own git dir never carries it. Asked only on a miss,
    // so a worktree's own claim still answers first.
    if judged != Validity::Missing {
        return judged;
    }
    match crate::git::common_dir(&cache.env(), root) {
        Ok(common) if common != git_dir => {
            branch_validity_with(files, &common, check, branch, head, own, |base, head| {
                moved_forward(cache, root, base, head)
            })
        }
        _ => judged,
    }
}

/// How many commits `head` carries that `base` does not, or `None` for "could
/// not look".
///
/// A RANGE, exactly as [`own_commit_count`] is one, and legal for its reason:
/// CLOUD-36 forbids concluding that one commit CONTAINS another, and leaves
/// range forms alone because selecting which commits to count is a different act
/// from drawing that conclusion. This counts; it concludes nothing about
/// landing.
fn moved_forward(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    base: &str,
    head: &str,
) -> Option<usize> {
    git::commit_count(&cache.env(), root, &format!("{base}..{head}")).ok()
}

/// [`branch_validity`] with the range reader injected, so the direction below is
/// testable without a repository per case.
fn branch_validity_with(
    files: &dyn crate::fsio::files::Files,
    git_dir: &str,
    check: &str,
    branch: &str,
    head: &str,
    own: usize,
    ahead: impl Fn(&str, &str) -> Option<usize>,
) -> Validity {
    let path = Path::new(git_dir)
        .join("batten-receipts")
        .join(branch_receipt_name(check, branch));
    let Ok(body) = files.source_text(&path) else {
        return Validity::Missing;
    };
    let recorded = recorded_base(&body);
    // Absent, unreadable, or `-`: the claim cannot say what it was made against,
    // which is exactly as unproven as one made against something that moved.
    let Some(recorded) = recorded else {
        return Validity::StaleMain;
    };
    if own != 0 || recorded == head {
        return Validity::Valid;
    }
    // THE DIRECTION IS THE MISSING CONJUNCT (CLOUD-1091). `recorded != head` is
    // symmetric and the situation is not:
    //
    //   * CLOUD-516's RESTART — `checkout -B <name> origin/main` after a merge —
    //     moves the branch FORWARD off a base the receipt predates. `recorded`
    //     is an older main, so `head` carries commits `recorded` does not, and
    //     the receipt describes work that is gone. Void.
    //   * A branch merely BEHIND `origin/main` — cut from an earlier main and
    //     not yet rebased — has a receipt taken against the CURRENT main, so
    //     `head` carries nothing `recorded` does not. The receipt is MORE
    //     current than the branch, not less. Valid.
    //
    // Measured 2026-08-28 on `claude/stage-2-3-grooming-uqk71k`: an
    // `issue-search` receipt recording the current `origin/main` was voided, and
    // three fresh searches refused identically, because the remedy the refusal
    // prescribes appends a correct base that the comparison then ignores. The
    // loop broke only on a fast-forward merge, which the message never asks for.
    //
    // Could-not-look stays VOID rather than becoming valid: this change widens
    // what passes only where the repository can actually be read, so an
    // unreadable range cannot be the thing that admits a stale claim.
    match ahead(&recorded, head) {
        Some(0) => Validity::Valid,
        Some(_) | None => Validity::StaleMain,
    }
}

/// The `base <sha>` line a claim receipt carries, or `None` when it carries none.
///
/// Matched by KEY rather than by line number: `mise-tasks/claim-check.sh` writes the
/// id list on line 1 and has already grown two more fields under it (CLOUD-431),
/// so a positional reader would break on the next one. `-` is the task's own
/// spelling for "origin/main did not resolve when I minted this" and reads as
/// absent here, never as a base that happens to match nothing.
///
/// **The LAST such line, not the first, because every writer APPENDS**
/// (CLOUD-1057). `issue-search-check.sh` and `claim-check.sh` both open the
/// receipt with `>>`, so a branch that mints twice carries two `base` lines and
/// the newer one describes the evidence just taken.
///
/// Reading the first pinned the verdict to the oldest base a branch ever
/// recorded, and crossed with [`branch_validity`]'s `own == 0` arm that made the
/// refusal **unclearable**: a branch whose PR had merged was told its receipt was
/// stale, and running the step the refusal prescribed appended a correct base
/// that this function then ignored. Measured — three `base` lines on one receipt,
/// the first from a release two tags back, the last equal to HEAD, verdict
/// `stale-main` twice over two honest searches.
///
/// A remedy that cannot reach the state it prescribes is worse than no remedy,
/// because the author reads the gate as broken rather than the receipt as stale;
/// `mise-tasks/suite-bench.sh` records the same lesson for its own report.
///
/// **The reader is the half that was wrong, not the writers.** A receipt is
/// append-only on purpose — see the CLOUD-431 note above — so a truncating writer
/// would have to know which of the other lines to carry forward.
fn recorded_base(body: &str) -> Option<String> {
    body.lines()
        .filter_map(|line| line.strip_prefix("base "))
        .next_back()
        .map(str::trim)
        .filter(|base| !base.is_empty() && *base != "-")
        .map(str::to_owned)
}

/// Resolve `.` and `..` without touching the filesystem.
///
/// The lexical half of what `realpath -m` did for the bash guard this ports: the
/// target need not exist, so nothing here may require it to. A `..` above the
/// root is dropped rather than escaping into a prefix, which keeps the result a
/// path this containment test can compare.
fn lexically_normal(path: &Path) -> std::path::PathBuf {
    let mut normalised = std::path::PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                normalised.pop();
            }
            other => normalised.push(other),
        }
    }
    normalised
}

/// Whether a written path is one policy may judge at all (CLOUD-444).
///
/// The write-triggered receipt row's exclusion set, ported from
/// the bash guard this retires, where each exclusion is what keeps the guard's
/// false-positive rate survivable *structurally* rather than by tuning:
///
/// * **outside the repository** — not this repository's policy to enforce;
/// * **git-ignored** — the scratch-work half, closed honestly by asking git
///   rather than by guessing which paths are scratch;
/// * **inside `.git`** — receipts, hooks and index state are the machinery, not
///   the work.
///
/// An untracked-but-not-ignored path is deliberately **judged**: opening a new
/// feature file is the first edit the gate exists to catch, and exempting
/// untracked paths would leave the hole open in its commonest form.
///
/// **Every answer it cannot establish is `false`, which allows.** A path that is
/// not valid UTF-8 after canonicalisation, a repository root that does not
/// resolve, a git that will not answer — each resolves to "not judgeable", the
/// fail-open posture CLOUD-312 §5 preserves end to end.
pub(crate) fn judgeable(root: &Path, path: &str) -> bool {
    judgeable_in(root, path)
}

/// [`judgeable`], for `path` read relative to `dir` rather than to this
/// process's working directory — the one a case drives against a fixture
/// repository, so its answer is about that fixture and never about whichever
/// checkout the suite happens to run in (CLOUD-2904).
fn judgeable_in(dir: &Path, path: &str) -> bool {
    let Ok(root) = crate::git::repo_root(dir) else {
        return false;
    };
    // `absolute` rather than `canonicalize`: the file need not exist yet, which
    // is exactly the new-feature-file case, and canonicalising a missing path
    // fails. Symlink resolution is deliberately not attempted — a link out of the
    // tree reads as inside it, which over-judges, and the direction that matters
    // is that nothing inside the tree escapes.
    //
    // The `..` components are then resolved LEXICALLY, and that is not
    // housekeeping. `absolute` only prepends the working directory, so
    // `../sibling.md` becomes `<root>/../sibling.md` — a path that begins with the
    // root and is therefore judged as inside it. Measured on this suite's own
    // outside-the-repository case, which failed before the normalisation existed.
    //
    // **Note the direction is opposite to `hook::normalise`'s**, which
    // deliberately leaves `..` alone: there, an unresolved traversal misses a
    // protected path and UNDER-denies, the sanctioned direction. Here it
    // OVER-denies — it refuses a write to a path outside the repository — and an
    // over-denying claim gate is the false-positive rate that gets a guard
    // switched off.
    let Ok(absolute) =
        std::path::absolute(dir.join(path)).map(|absolute| lexically_normal(&absolute))
    else {
        return false;
    };
    if !absolute.starts_with(&root) {
        return false;
    }
    if absolute
        .strip_prefix(&root)
        .is_ok_and(|relative| relative.starts_with(".git"))
    {
        return false;
    }
    let Some(target) = absolute.to_str() else {
        return false;
    };
    !crate::git::check_ignore(dir, target).unwrap_or(true)
}

/// Load a statement, failing closed: an unreadable, unparseable, or
/// wrong-typed file is `None`, which the predicate reads as missing.
/// Whether `check`'s HEAD-keyed receipt is [`Validity::Valid`] for this checkout
/// (CLOUD-1891).
///
/// `land`'s question before it spends a whole gate re-proving a head the gate
/// already proved. The SAME predicate `receipt status` answers — [`validity`]
/// over [`repo_facts`] — so the two cannot disagree about what a valid receipt
/// is: this HEAD, this checkout, and the `origin/main` it was taken against.
///
/// Could-not-look — no checkout, an unresolvable `origin/main`, an unreadable
/// statement — is `false`, which runs the gate. That is the only safe direction
/// for a reader whose `true` SKIPS work.
#[must_use]
pub fn head_receipt_valid(cache: &crate::run_cache::ParseCache, check: &str) -> bool {
    if validate_check_name(check).is_err() {
        return false;
    }
    let Ok(facts) = repo_facts(cache, Path::new(".")) else {
        return false;
    };
    // Through the published fallback (CLOUD-1544): a lifecycle reader, never
    // the mediated path, so the epoch it may compute is off the hot path.
    head_validity(cache, &facts, check).is_ok_and(|verdict| verdict == Validity::Valid)
}

fn load_statement(files: &dyn crate::fsio::files::Files, path: &Path) -> Option<Statement> {
    let bytes = crate::fsio::stream::whole_bytes_of(files.open(path).ok()?).ok()?;
    let statement: Statement = batten_facts::json::from_slice(&bytes).ok()?;
    (statement.statement_type == STATEMENT_TYPE && statement.predicate_type == PREDICATE_TYPE)
        .then_some(statement)
}

/// Format seconds since the Unix epoch as RFC 3339 UTC (`1970-01-01T00:00:00Z`):
/// the one formatter, kept in the `clock` leaf beside the civil-date arithmetic
/// it reads (CLOUD-2789).
use crate::clock::rfc3339_utc;

/// How many paths differ from HEAD, or [`None`] when the tree matches it.
///
/// **THE ONE AUTHORITY, and both callers ask it rather than re-deriving it.**
/// [`tree_is_head`] guards the write and [`run_clean`] answers the question on
/// its own; a second count would be a second reading of `git status` that could
/// disagree with the first over an ignored path or an untracked directory.
///
/// `Err` is could-not-look and is kept distinct from `Ok(None)` — "I could not
/// read the tree" and "the tree is clean" are opposite answers, and the callers
/// take opposite arms on the difference.
///
/// # Errors
///
/// As [`crate::git::uncommitted`]: when this is not inside a repository.
fn tree_state(env: &batten_ambient::host::HostEnv, root: &Path) -> Result<Option<usize>> {
    let dirty = crate::git::uncommitted(env, root)?;
    Ok((dirty > 0).then_some(dirty))
}

/// `receipt clean`: the precondition asked on its own.
///
/// The CHEAP end of the pair [`tree_is_head`] completes. `verify:gated` asks this
/// in `depends` so a dirty tree fails in seconds rather than after the gate set's
/// full cost — and `depends` finishes before the body starts, so a tree dirtied
/// mid-run is invisible to it. That window is what the guard inside `record`
/// closes.
///
/// # Errors
///
/// An internal error (exit `3`) when the tree cannot be read at all. Asked
/// directly, could-not-look is an answer worth reporting rather than one to
/// degrade past — which is where this differs from [`tree_is_head`], whose caller
/// must not fail a lap over its own bookkeeping.
pub fn run_clean(
    env: &batten_ambient::host::HostEnv,
    root: &Path,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    let Ok(state) = tree_state(env, root) else {
        writeln!(
            err,
            "::error:: receipt clean: the working tree state cannot be read, so whether a receipt \
             would name the right bytes is unknown. That is not a clean tree."
        )?;
        return Ok(ExitCode::Internal);
    };
    // HEAD ALONE, never `repo_facts`, and the difference is a real one rather
    // than a shortcut: that helper also resolves `origin/main`, because a
    // RECORDED receipt names the trunk it was taken against. This verb compares
    // the tree to HEAD and nothing else, so requiring a remote would make it
    // refuse in a fresh clone that has none — a could-not-look manufactured out
    // of a fact the question does not use.
    let Ok(Some(head)) = crate::git::resolve_ref(env, root, "HEAD") else {
        writeln!(
            err,
            "::error:: receipt clean: HEAD does not resolve, so there is no commit for a receipt \
             to name"
        )?;
        return Ok(ExitCode::Internal);
    };
    let head = head.get(..8).unwrap_or(&head).to_owned();
    let Some(dirty) = state else {
        writeln!(out, "receipt clean: working tree matches HEAD {head}")?;
        return Ok(ExitCode::Success);
    };
    writeln!(
        err,
        "::error:: receipt clean: the working tree differs from HEAD {head} in {dirty} path(s), so \
         a receipt keyed to that commit would attest bytes no commit contains. Commit the work \
         (you are pre-authorised to), set it aside, or run the long task in a separate worktree — then \
         re-run."
    )?;
    Ok(ExitCode::Usage)
}

/// Refuse to key a receipt to HEAD when the tree is not HEAD (CLOUD-193),
/// ported off `mise-tasks/tree-clean.sh` under CLOUD-1753.
///
/// # The assumption this enforces was load-bearing and unenforced
///
/// CLOUD-193 moved `verify`'s verdict off the exit code and onto a receipt *"keyed
/// to the exact HEAD it validated"*. The mechanism is sound and it rests on an
/// assumption nothing checked: that the bytes verified ARE the bytes at HEAD.
/// They need not be. `cargo`, `hk` and `zizmor` all read the WORKING TREE, and
/// this function keys the claim to HEAD.
///
/// # The direction that matters is the SILENT one
///
/// Measured 2026-08-09: a backgrounded `land` compiled a mid-edit snapshot and
/// died on a `non-exhaustive patterns` error for code the commit did not contain.
/// That direction is loud and self-correcting. The mirror is not — a dirty tree
/// that PASSES writes a receipt for HEAD, `verified` matches it, `ready-guard`
/// accepts it, the branch is readied, and CI runs the commit alone, which was
/// never the thing that passed.
///
/// Uncommitted work is not exotic here: backgrounding the slow path is mandated,
/// so a long `verify` running while the session edits the next row in the same
/// worktree is the DESIGNED workflow.
///
/// # Why a precondition on the write rather than a `[[rule]]`
///
/// `batten.toml` twice cites *"the scoping defect CLOUD-1164 records for
/// `tree-clean`"* as the anti-pattern: a `Tree`-scoped row runs on every `batten
/// check`, and `pre-commit` runs over a tree that is dirty by definition, so a
/// row there would refuse every commit. The retiring program said the same thing
/// in its own words — *"NOT wired into the hk gate, deliberately"*.
///
/// The receipt is written HERE, by this verb, so this is the one place the
/// question is both askable and answerable. It is not `[[mint]]` either: a mint's
/// condition vocabulary is JSON paths into a tool result, and no receipt reaches
/// it.
///
/// # Untracked files are dirty, decided rather than omitted
///
/// [`crate::git::uncommitted`] counts staged, unstaged and untracked alike, and
/// the third is the one a `diff HEAD` predicate misses. The gap is not
/// theoretical: `cargo test` autodiscovers test targets and the bats suite globs
/// `tests/*.bats`, so a brand-new untracked file is compiled and run by `verify`
/// with ZERO tracked-file change. A receipt written after that attests a pass over
/// bytes no commit contains, which is the whole failure. Ignored paths are
/// excluded structurally rather than tuned out, so `target/` and the worktree
/// directories are outside the judgement by construction.
///
/// # Errors
///
/// A [`UsageError`] (exit `1`) when the tree differs from HEAD — a statement
/// about this invocation, never a policy verdict, so never exit `2`.
fn tree_is_head(
    env: &batten_ambient::host::HostEnv,
    root: &Path,
    facts: &RepoFacts,
    err: &mut dyn Write,
) -> Result<()> {
    // Could-not-look degrades to permitting the write rather than refusing it.
    // `repo_facts` has already resolved the repository, so a failure here is the
    // status read alone — and a receipt verb that refused because it could not
    // run `status` would fail the lap for its own bookkeeping. `receipt clean`
    // takes the opposite arm on the same fact, and the difference is the caller:
    // asked directly, could-not-look is an answer worth reporting.
    // THE TREE BEING RECORDED, never the process's directory: a record at a
    // root other than `.` judged whichever checkout the process stood in.
    let Ok(Some(dirty)) = tree_state(env, root) else {
        return Ok(());
    };
    // A COUNT AND THE HEAD, never a path list and never a diff (rule 4). The
    // remedy names all three routes, because "commit it" is not always the one
    // the author wants and a refusal naming one route is how a gate earns a
    // bypass.
    let head = facts.head.get(..8).unwrap_or(&facts.head);
    writeln!(
        err,
        "::error:: receipt record: the working tree differs from HEAD {head} in {dirty} path(s), \
         so a receipt keyed to that commit would attest bytes no commit contains. Commit the work \
         (you are pre-authorised to), set it aside, or run the long task in a separate worktree \
         — then re-run. No receipt is written."
    )?;
    Err(UsageError::raise(format!(
        "receipt record: {dirty} uncommitted path(s), so no receipt is written"
    )))
}

/// Record that `check` concluded pass against the current HEAD.
///
/// Writes the canonical statement into the out-of-tree state dir and the
/// grandfathered `$GIT_DIR/batten-receipts/<check>.<head>` compatibility file
/// (content: the recorded main SHA) the bash readers consume. Silent on
/// success — a clean run prints nothing (§6).
///
/// # Errors
///
/// Returns a [`UsageError`] for a bad check name or an unusable checkout (not
/// a repository, unresolvable HEAD or `origin/main`, `batten.toml` not
/// committed at HEAD), and an internal error when a write fails.
///
/// A transcript this verb cannot read is NOT among them (CLOUD-819): see
/// [`record_agent_context`].
pub fn run_record(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    check: &str,
    mode: Mode,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    validate_check_name(check)?;
    let facts = repo_facts(cache, root)?;
    tree_is_head(&cache.env(), root, &facts, err)?;
    let policy = git::show(&cache.env(), root, "HEAD", crate::config_model::CONFIG_FILE)
        .map_err(|_| {
            UsageError::raise(
                "batten.toml is not committed at HEAD, so there is no policy to digest",
            )
        })?
        .into_bytes();
    // At HEAD, never the working tree, for the same reason the policy is: the
    // subject is a commit digest, so every byte the statement binds comes from
    // that commit. `compute` resolves BOTH the tracked list and the tracked
    // bytes from the ref, so an uncommitted edit to a governing file — a pin
    // bump included — does not move this value, and the next `record` after it
    // lands does.
    let config_epoch = crate::epoch::compute(cache, root, Some("HEAD"))?;
    let fingerprint = identity::scope_fingerprint(check, RECEIPT_SCOPE_KEY);
    let now = cache
        .clock()
        .wall()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since_epoch| since_epoch.as_secs());
    let statement = Statement {
        statement_type: STATEMENT_TYPE.to_owned(),
        subject: vec![Subject {
            name: state::derive_repo_name(Path::new(&facts.repo_root))?,
            digest: SubjectDigest {
                git_commit: facts.head.clone(),
            },
        }],
        predicate_type: PREDICATE_TYPE.to_owned(),
        predicate: Predicate {
            check: check.to_owned(),
            // THE BASE THE GATE JUDGED, NOT THE ONE THE REF HAPPENS TO READ
            // (CLOUD-2253 A3). Under a speculation the gate ran over the
            // holder's head; recording the tracking ref made a won bet read
            // StaleMain and re-run a gate over byte-identical inputs.
            recorded_main: judged_base(cache, root, &facts),
            recorded_git_dir: facts.git_dir.clone(),
            policy_digest: PolicyDigest {
                sha256: hex_sha256(&policy),
            },
            config_epoch,
            recorded_at: rfc3339_utc(now),
            conclusion: CONCLUSION_PASS.to_owned(),
            identity: IdentityRef {
                fingerprint: fingerprint.to_hex(),
                version: identity::FindingKind::Scope.identity_version().to_owned(),
            },
        },
    };

    let canonical = receipt_path(cache, &facts.repo_root, check)?;
    let receipts_dir = canonical.parent().map_or_default(Path::to_path_buf);
    let files = cache.files();
    files
        .create_dir_all(&receipts_dir)
        .with_context(|| format!("create the receipt store {}", receipts_dir.display()))?;
    let json = batten_facts::json::to_string_pretty(&statement)?;
    files
        .replace(&canonical, format!("{json}\n").as_bytes())
        .with_context(|| format!("write the receipt {}", canonical.display()))?;
    // AND ITS (HEAD, BASE) SLOT, so a return to a pair already judged is a hit
    // however many receipts were written since (CLOUD-2253 A3). A speculative
    // gate files the tracking ref's slot too: the bet is still pending while
    // the trunk stands, and the receipt it replaces answered that pair.
    file_slot(cache.stores(), &facts.repo_root, check, &statement)?;
    if statement.predicate.recorded_main != facts.main {
        let mut pending = statement.clone();
        pending.predicate.recorded_main.clone_from(&facts.main);
        file_slot(cache.stores(), &facts.repo_root, check, &pending)?;
    }

    let compat_dir = Path::new(&facts.git_dir).join("batten-receipts");
    files
        .create_dir_all(&compat_dir)
        .with_context(|| format!("create the compatibility store {}", compat_dir.display()))?;
    let compat = compat_dir.join(format!("{check}.{}", facts.head));
    // The recorded main, no trailing newline — the exact bytes ready-guard
    // compares against `git rev-parse origin/main`.
    files
        .replace(&compat, facts.main.as_bytes())
        .with_context(|| format!("write the compatibility receipt {}", compat.display()))?;

    record_agent_context(
        (cache, root),
        check,
        &facts,
        &statement.subject,
        now,
        mode,
        err,
    )?;

    Ok(ExitCode::Success)
}

/// The agent-context path of [`run_record`] (CLOUD-579).
///
/// Silent and side-effect-free when no transcript is configured: a repository
/// that never named one is not missing one, and minting an empty statement would
/// read as "nothing was in effect" rather than "nothing was stated".
///
/// # A transcript this verb cannot read is REPORTED, never a refusal (CLOUD-819)
///
/// It used to raise, and `run_record` calls this last — so the receipt reached
/// disk and `batten receipt record` still exited 1. `mise-tasks/linear-check.sh`
/// ends with that command under `set -e`, so `verify`, and therefore `land`,
/// stopped on a gate that had already measured linearity correctly. The three
/// states `batten.toml`'s `[transcript]` header calls ORDINARY — a fresh
/// checkout, a non-Claude host, a gate run by hand outside a turn — are exactly
/// the three where nothing could land.
///
/// The reasoning it raised for was right about the STATEMENT and wrong about the
/// exit code: "nothing was stated" and "nothing was in effect" are different
/// claims, so no statement is written here either way. What changes is that the
/// verb reports and returns, which is what [`crate::lib`]'s message path already
/// did with the same constant. Nothing in the tree reads the agent-context file,
/// so its absence gates nothing downstream — only the exit code did.
///
/// **Two unreadable states, one verdict, and the second is not silent.** Absent
/// is a missing file; a line that does not decode is [`crate::transcript::parse`]
/// refusing the whole stream. Both are could-not-look about the ENVIRONMENT
/// rather than about this commit, and both write no statement — the second
/// carries a `<label>:<line>` pointer so the seam can be repaired.
///
/// **What this deliberately does not do**: it does not make
/// [`crate::transcript::resolve`] lenient. The policy paths that read the stream
/// — bypass detection and self-write detection — still take a decode failure as
/// a usage error and exit 1, because a rule that silently read a truncated
/// transcript as a clean one is the false green this whole module exists to
/// avoid. The narrowing is to this verb, whose subject is a receipt.
fn record_agent_context(
    (cache, root): (&crate::run_cache::ParseCache, &Path),
    check: &str,
    facts: &RepoFacts,
    subject: &[Subject],
    now: u64,
    mode: Mode,
    err: &mut dyn Write,
) -> Result<()> {
    // THE AUTHORITY FOR `root`, never `./batten.toml`: a record at another root
    // read the config of whichever checkout the process stood in.
    let authority = batten_core::roots::authority_root(root).unwrap_or_else(|_| root.to_path_buf());
    let config = crate::config::load(cache, &authority.join(crate::config_model::CONFIG_FILE))?;
    let declared = config
        .transcript()
        .as_ref()
        .and_then(|declared| declared.path.as_deref());
    let agent = match crate::transcript::resolve(
        cache.files(),
        root,
        declared,
        config
            .transcript()
            .as_ref()
            .and_then(|declared| declared.harness),
    ) {
        crate::transcript::Capability::Unconfigured => return Ok(()),
        // The two could-not-look states CLOUD-1624 adds, each with its own words
        // for the same reason the two below have theirs: a reader repairing this
        // needs to know whether the fix is a config line or a survey.
        crate::transcript::Capability::Unnamed => {
            output::message(
                mode,
                Verbosity::Normal,
                err,
                &format!(
                    "{}, so no agent-context statement was written",
                    crate::transcript::UNNAMED_NOTICE
                ),
            )?;
            return Ok(());
        }
        crate::transcript::Capability::Unsurveyed(owes) => {
            output::message(
                mode,
                Verbosity::Normal,
                err,
                &format!(
                    "{} ({owes}), so no agent-context statement was written",
                    crate::transcript::UNSURVEYED_NOTICE
                ),
            )?;
            return Ok(());
        }
        // One arm per state, beside absent rather than catching an error before
        // the match. `resolve` is total (CLOUD-819), so there is no second
        // reading of the same fact hiding in an `Err` branch.
        crate::transcript::Capability::Unreadable(pointer) => {
            output::message(
                mode,
                Verbosity::Normal,
                err,
                &format!("{} ({pointer})", crate::transcript::UNREADABLE_NOTICE),
            )?;
            return Ok(());
        }
        crate::transcript::Capability::Absent => {
            output::message(
                mode,
                Verbosity::Normal,
                err,
                &format!(
                    "{}, so no agent-context statement was written",
                    crate::transcript::ABSENT_NOTICE
                ),
            )?;
            return Ok(());
        }
        crate::transcript::Capability::Present(stream) => *stream,
    };

    let statement = AgentStatement {
        statement_type: STATEMENT_TYPE.to_owned(),
        subject: subject.to_vec(),
        predicate_type: AGENT_PREDICATE_TYPE.to_owned(),
        predicate: AgentPredicate {
            check: check.to_owned(),
            session: agent.session.clone(),
            config_epoch: crate::epoch::compute(cache, root, Some("HEAD"))?,
            models: agent.agent.models.iter().cloned().collect(),
            harness_versions: agent.agent.harness_versions.iter().cloned().collect(),
            entrypoints: agent.agent.entrypoints.iter().cloned().collect(),
            exercised_mcp_servers: agent.agent.exercised_mcp_servers.iter().cloned().collect(),
            recorded_at: rfc3339_utc(now),
            coverage: AGENT_COVERAGE
                .iter()
                .map(|note| (*note).to_owned())
                .collect(),
        },
    };
    // Refused before it is written, never after: a statement that reached disk
    // without its bound is one a reader can already act on.
    validate_agent(&statement)?;

    let path = agent_path(cache, &facts.repo_root, check)?;
    let json = batten_facts::json::to_string_pretty(&statement)?;
    crate::durable::replace(&path, format!("{json}\n"))
        .with_context(|| format!("write the agent-context statement {}", path.display()))?;
    Ok(())
}

/// The agent-context statement's path: the receipt's own, with a second
/// extension, so the pair sits together and neither can overwrite the other.
fn agent_path(
    cache: &crate::run_cache::ParseCache,
    repo_root: &str,
    check: &str,
) -> Result<std::path::PathBuf> {
    let fingerprint = identity::scope_fingerprint(check, RECEIPT_SCOPE_KEY);
    Ok(state::repo_state_dir_in(
        &cache.env(),
        &crate::git::state_checkout(&cache.env(), Path::new(repo_root)),
    )?
    .join("receipts")
    .join(format!("{}.agent-context.json", fingerprint.to_hex())))
}

/// The `receipt status -J` document: the pointer line's tokens, named.
///
/// Borrowed rather than owned, so the document is a view over the facts already
/// read and nothing is copied to be serialized.
///
/// **`key` and `subject` rather than a bare `head`** (CLOUD-741). The second
/// token is the git fact the verdict was judged against, and once `--key branch`
/// exists that is a SHA under one keying and a branch name under the other. A
/// field whose meaning silently changes with a flag is exactly what the `json`
/// arm exists to prevent, so the keying is named beside it and the field is not
/// called `head` when it is not one.
#[derive(Debug, serde::Serialize)]
struct StatusReport<'a> {
    check: &'a str,
    key: &'a str,
    subject: &'a str,
    verdict: &'a str,
}

/// Judge the recorded receipt for `check` against the git fact `key` names.
///
/// Prints the pointer line `<check> <subject> <verdict>` — byte-stable, and
/// never the receipt payload; `json` swaps it for the same tokens as a named
/// document. The subject is HEAD under [`ReceiptKey::Head`], the branch name
/// under [`ReceiptKey::Branch`], and the change's patch identity under
/// [`ReceiptKey::Delta`] — `-` when the change has none: an empty diff, no
/// shared history with the base, or an identity that could not be computed.
/// A base that does not resolve is a usage error, never a verdict.
///
/// **This is the whole point of the verb gaining a key** (CLOUD-741). A
/// `receipt` rule is pinned to `RuleScope::MediatedCall`, so `batten check`
/// cannot evaluate one and `verify` cannot reach [`branch_validity`] through the
/// engine — it had re-implemented the question in shell as a presence test,
/// which passed the exact branch restart CLOUD-516 was filed for. Exposing the
/// keying here lets the tree surface call the one implementation instead of
/// growing a second.
///
/// Exits [`ExitCode::Success`] iff the receipt is valid and
/// [`ExitCode::Violation`] otherwise.
///
/// # Errors
///
/// Returns a [`UsageError`] for a bad check name or an unusable checkout (not
/// a repository, unresolvable HEAD or `origin/main` — a checkout problem is
/// never reported as a verification verdict), and an internal error when the
/// output stream cannot be written.
///
/// A **detached HEAD under `--key branch`** is an internal error rather than a
/// verdict, for [`branch_facts`]'s reason: a rebase detaches, and answering
/// "not valid" there would make every rebase look like an unclaimed branch.
pub fn run_status(
    cache: &crate::run_cache::ParseCache,
    check: &str,
    key: ReceiptKey,
    base: Option<&str>,
    json: bool,
    out: &mut dyn Write,
) -> Result<ExitCode> {
    validate_check_name(check)?;
    // A BASE ON ANY OTHER KEYING IS READ BY NOTHING, and is refused for the
    // reason `Rule::validate_delta_base` refuses it on a row.
    if base.is_some() && key != ReceiptKey::Delta {
        return Err(UsageError::raise(
            "receipt status --base: a base is what a `delta` receipt's change identity is taken against, and no other keying reads one",
        ));
    }
    let files = cache.files();
    let facts = repo_facts(cache, Path::new("."))?;
    let (subject, verdict) = match key {
        // REFUSED FROM THIS VERB, and stated rather than left inert (CLOUD-987).
        //
        // `--key` exists for the operator question CLOUD-741 added: judge a
        // receipt against a fact of the CHECKOUT. A `named` receipt's subject is
        // an argument of a mediated call, which this verb has no way to name and
        // should not invent — a default subject would answer about a row nobody
        // asked about. The two uses of `ReceiptKey` have diverged that far, and a
        // usage error saying so is honest where a silently-wrong verdict is not.
        ReceiptKey::Named => {
            return Err(UsageError::raise(
                "receipt status --key named: a named receipt is keyed on a subject the mediated call supplies, and this verb has none to give. It is read by `batten hook` from the declaring row's `key_from` projection.",
            ));
        }
        // REFUSED WITHOUT `--base`, and for a reason one step past `named`'s
        // (CLOUD-1547). A `delta` receipt's subject is an identity taken against
        // the DECLARING ROW's `key_base`. Defaulting one would answer about a
        // base the row never named, so the caller must name it (CLOUD-2260) —
        // which is what lets `land` ask before it readies. A named base that
        // disagrees with the row's resolves another identity and reads `missing`,
        // so the two drifting refuses rather than passes.
        //
        // The identity is [`delta_subject`]'s, the one the hook path reads, and
        // an absent identity is `missing` here for the reason it is there.
        ReceiptKey::Delta => {
            let Some(base) = base else {
                return Err(UsageError::raise(
                    "receipt status --key delta: a delta receipt is keyed on the identity of this branch's change against a base ref; name the declaring row's `key_base` with `--base`",
                ));
            };
            // A BASE THAT DOES NOT RESOLVE IS THE CHECKOUT, NOT THE CHANGE: a
            // mistyped ref or an unfetched trunk would otherwise read `missing`,
            // whose remedy (review again) can never clear it.
            // A repository that cannot be read stays an error of its own: only
            // a ref that resolves to nothing is the caller's to fix.
            if git::resolve_ref(&cache.env(), Path::new(&facts.repo_root), base)?.is_none() {
                return Err(UsageError::raise(format!(
                    "receipt status --base {base}: the ref does not resolve in this checkout, so there is no change to judge; fetch it or name the declaring row's `key_base`"
                )));
            }
            match delta_subject(cache, &facts.repo_root, base) {
                Some(identity) => {
                    let verdict = named_validity(files, &facts.git_dir, check, &identity);
                    (identity, verdict)
                }
                None => ("-".to_owned(), Validity::Missing),
            }
        }
        ReceiptKey::Head => (facts.head.clone(), head_validity(cache, &facts, check)?),
        ReceiptKey::Branch => {
            let Some((branch, own)) = branch_facts(cache, Path::new(&facts.repo_root), &facts.main)
            else {
                return Err(anyhow::anyhow!(
                    "receipt status --key branch: HEAD is detached, so there is no branch to key a receipt on. This is not a verdict about the receipt — a rebase detaches, and reporting one here would read as an unclaimed branch."
                ));
            };
            let verdict = branch_validity(
                (cache, files),
                Path::new(&facts.repo_root),
                &facts.git_dir,
                check,
                &branch,
                &facts.head,
                own,
            );
            (branch, verdict)
        }
    };
    if json {
        // The same tokens the pointer line carries, named — so a caller reading
        // the verdict programmatically stops splitting on whitespace and a
        // further token could never be mistaken for the last. Emitted for a
        // valid receipt too: a document that is sometimes absent is unparseable.
        let report = StatusReport {
            check,
            key: key_token(key),
            subject: &subject,
            verdict: verdict.as_str(),
        };
        writeln!(out, "{}", batten_facts::json::to_string_pretty(&report)?)?;
    } else {
        writeln!(out, "{check} {subject} {}", verdict.as_str())?;
    }
    Ok(match verdict {
        Validity::Valid => ExitCode::Success,
        Validity::StaleHead
        | Validity::StaleMain
        | Validity::Missing
        | Validity::Expired
        | Validity::Refuted => ExitCode::Violation,
    })
}

/// `receipt status <check> --or <check>…`: any ONE of several receipts answering
/// the same question (CLOUD-843).
///
/// # The disjunction `verify` used to spell in shell
///
/// A branch is claimed by a refined issue, an allowlisted bot or a licence carry
/// — three receipt kinds attesting three different things (CLOUD-693,
/// CLOUD-1295), kept three rather than widened into one. The retired body asked
/// each in turn and refused only when none was valid; this is that walk, with
/// every kind judged by [`run_status`] and so by [`branch_validity`] — one
/// predicate, never a second spelling of it.
///
/// Each check prints its own pointer line in the order given, and the FIRST valid
/// one ends the walk at `Success`, so the output says which kind answered. None
/// valid is `Violation` with every kind's verdict printed, because `missing` and
/// `stale-main` carry different remedies and the lines are what tell them apart.
///
/// # Errors
///
/// As [`run_status`] — the first check it cannot judge ends the walk, so a
/// detached HEAD under `--key branch` is still could-not-look rather than a
/// verdict about any receipt. And a [`UsageError`] for `--json` beside more than
/// one check: the verb's document is ONE verdict, and several documents on one
/// stream are not one document.
pub fn run_status_any(
    cache: &crate::run_cache::ParseCache,
    checks: &[String],
    key: ReceiptKey,
    base: Option<&str>,
    json: bool,
    out: &mut dyn Write,
) -> Result<ExitCode> {
    if json && checks.len() > 1 {
        return Err(UsageError::raise(
            "receipt status: --json reports one receipt's verdict and --or asks about several; drop one of them",
        ));
    }
    any_valid(checks, &mut |check| {
        run_status(cache, check, key, base, json, out)
    })
}

/// The walk [`run_status_any`] takes, over a judge the caller supplies, so the
/// disjunction is decidable without a repository.
fn any_valid(
    checks: &[String],
    judge: &mut dyn FnMut(&str) -> Result<ExitCode>,
) -> Result<ExitCode> {
    let mut verdict = ExitCode::Violation;
    for check in checks {
        verdict = judge(check.as_str())?;
        if verdict == ExitCode::Success {
            break;
        }
    }
    Ok(verdict)
}

/// The checks a head must carry a valid receipt for, when a consumer declares
/// none.
///
/// **These are THIS repository's task names, and that is stated rather than
/// hidden.** `verify` says the tree passed its gate; `linear-check` says the
/// branch was linear on the trunk it was measured against, and records WHICH
/// trunk, so a moved `origin/main` expires it — a head carrying only the first
/// has been proven against a base that may no longer exist.
pub(crate) const VERIFIED_BY: [&str; 2] = ["verify", "linear-check"];

/// The checks `verified` requires, from `[receipt] verified_by` or the default.
///
/// # A DEFAULT RATHER THAN A REFUSAL, AND THE REFUSAL WAS TRIED FIRST
///
/// The set moved into config because two task names compiled into the core are a
/// different adopter's problem, and the first draft made an undeclared one a
/// usage error — nothing is unverified when nothing is required, so passing
/// would be a false clean.
///
/// That broke `tests/tree-clean.bats`, whose fixture is a throwaway repository
/// with no `batten.toml` and no interest in receipts: it asserts that a dirty
/// tree leaves HEAD unverified, and got the refusal instead of the verdict. That
/// suite's subject SURVIVES, so under `policy/shell-retirement.rego` the file
/// has exactly two landable shapes and neither is *edit the fixture* — the gate
/// is right, and a design that can only land by editing around it is the wrong
/// design.
///
/// So the default stands and config OVERRIDES it, which is strictly more general
/// than the `const` this replaces and costs an adopter nothing: our names over
/// their receipts resolve to `Missing`, so `verified` refuses loudly on their
/// first run rather than passing quietly. A wrong answer that announces itself
/// is the acceptable failure here; a silent one is not.
/// # NO CONFIG AND A CONFIG THAT WILL NOT LOAD ARE DIFFERENT ANSWERS
///
/// This was one `.ok()` over both, which is the could-not-look collapse the rest
/// of this crate refuses (review of #848). `load_site` reports an ABSENT
/// `batten.toml` as an error too, so the fixture repository that legitimately
/// has none took the same branch as a consumer whose config is malformed — and
/// the substituted default is a SUBSET of what such a consumer may have
/// declared. A `verified_by = ["verify", "linear-check", "audit"]` that failed
/// to parse would be answered by asking about the first two, and a head proven
/// on partial evidence would be reported verified. That is the one direction the
/// doc above calls unacceptable: a wrong answer that announces itself is fine,
/// a silent one is not.
///
/// Presence is asked first, so an absent site keeps the default and a present
/// one that will not load propagates.
///
/// # Errors
///
/// Propagates [`crate::config::load_site`] where the file is there and unreadable.
fn verified_by(cache: &crate::run_cache::ParseCache, root: &Path) -> Result<Vec<String>> {
    let site = crate::config::authority_site(root, None);
    let declared = if cache
        .files()
        .meta(&site.path)
        .is_ok_and(|meta| meta.kind == crate::fsio::files::Kind::File)
    {
        crate::config::load_site(cache, &site)?
            .0
            .receipt()
            .clone()
            .map(|receipt| receipt.verified_by)
    } else {
        None
    };
    Ok(declared
        .filter(|declared| !declared.is_empty())
        .unwrap_or_else(|| {
            VERIFIED_BY
                .iter()
                .map(|check| (*check).to_owned())
                .collect()
        }))
}

/// Is HEAD verified — every check in [`VERIFIED_BY`] valid against this commit?
///
/// # Why the composition is a verb rather than two calls
///
/// The predecessor was a shell gate, and it existed because a caller had read
/// the wrong thing: `mise run verify 2>&1 | tail -60` exits with the PIPE's
/// status, so a branch `linear-check` had rejected reported success and the zero
/// was acted on. A verb that answers about the SET cannot be half-asked, where
/// two [`run_status`] calls can be — one of them forgotten, and a head reported
/// verified on half its evidence.
///
/// # Exits
///
/// `0` verified. `2` not verified — a receipt is missing or expired, which is a
/// verdict about this repository's state. `1` the checkout cannot be judged at
/// all (not a repository, unresolvable HEAD or `origin/main`), which is a
/// statement about the clone and never about the work.
///
/// **The predecessor spelled those `1` and `2` the other way round**, and the
/// engine's table wins (non-negotiable rule 5): `2` is the policy verdict
/// everywhere, and `1`/`3` are the only codes a Batten failure produces. The
/// `mise` task that keeps the old name translates, so every caller reads what it
/// always read — the shape CLOUD-1170's shims already took.
///
/// # Errors
///
/// As [`run_status`]: a checkout that cannot be judged is a [`UsageError`], and
/// an unwritable stream is an internal error.
pub fn run_verified(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    out: &mut dyn Write,
) -> Result<ExitCode> {
    let facts = repo_facts(cache, root)?;
    // `[receipt] verified_by`, or this repository's own pair where a consumer
    // declares none — see `verified_by`, which records why the undeclared case
    // takes a default rather than the refusal it was first written as. Never
    // empty, so the "verified having asked about nothing" arm is unreachable by
    // construction rather than guarded here.
    //
    // **THE REPO ROOT, NOT THE PROCESS CWD** (review of #848). This read
    // `Path::new(".")` while the very next line uses `facts.repo_root`, and
    // `config::authority_site` performs no directory walk by design — so run from
    // a subdirectory it found no `batten.toml`, silently fell through to the
    // compiled default, and told a consumer who had declared
    // `verified_by = ["ci", "fmt"]` that they were "NOT verified: <head> verify
    // missing" about checks they never named, while the ones they did name were
    // never asked about. It passes in this repository only because the two sets
    // happen to coincide.
    // THE WORKING TREE'S ROOT, NOT THE REPOSITORY'S — and the difference decides
    // the answer in a linked worktree, which is where agents work (review of
    // #848). `git::repo_root` resolves to the parent of the COMMON git dir on
    // purpose, so it is the MAIN checkout; anchoring a committed config there
    // reads a different branch's `batten.toml` than the one being judged. A
    // worktree tightening `verified_by` was judged against the main checkout's
    // looser set and a head carrying half its receipts exited 0.
    //
    // `facts.repo_root` is still right for `receipt_path` below: a receipt store
    // is repository state and one store across every worktree is the property
    // CLOUD-164 bought. Config is the working tree's; state is the
    // repository's.
    //
    // This read `Path::new(".")` before either, which found no `batten.toml` at
    // all from a subdirectory — `authority_site` performs no directory walk by
    // design. `worktree_root` walks up, so both defects close together.
    //
    // **AND IT MUST WALK FROM THE CWD, NOT FROM `facts.repo_root`** (CLOUD-1586,
    // review of #848). Handing it the repo root made this a NO-OP in the one
    // case it was written for: `facts.repo_root` is already `repo_root`'s answer
    // (line 455, deliberately the main checkout, because receipt STATE is
    // repository-wide), and walking up from the main checkout's root can only
    // ever reach the main checkout. So the call resolved the very root the
    // paragraph above rules out, while reading as though it had fixed it.
    //
    // The cwd is the anchor the walk needs and it reintroduces nothing: the
    // subdirectory defect was `authority_site`'s missing walk, which
    // `worktree_root` supplies, so starting inside the worktree being judged
    // finds THAT worktree's root from any depth. The fallback stays
    // `facts.repo_root` — the previous behaviour — because a root that will not
    // resolve must not turn a judgement into a second failure.
    let authority = crate::git::worktree_root(root)
        .unwrap_or_else(|_| std::path::PathBuf::from(&facts.repo_root));
    let required = verified_by(cache, &authority)?;
    let mut unverified = Vec::new();
    for check in &required {
        // The published fallback too (CLOUD-1544), so a head a sibling container
        // verified and published reads verified here.
        let verdict = head_validity(cache, &facts, check)?;
        if verdict != Validity::Valid {
            unverified.push((check.clone(), verdict));
        }
    }
    if unverified.is_empty() {
        writeln!(
            out,
            "verified: HEAD {} carries every receipt, linear on {}",
            facts.head, facts.main
        )?;
        return Ok(ExitCode::Success);
    }
    // POINTER-ONLY: the check's name and its verdict token, never a receipt's
    // contents. And "NOT verified" is the predecessor's own wording, kept rather
    // than improved because a SURVIVING suite reads for it —
    // `tests/tree-clean.bats` proves a dirty tree leaves HEAD unverified by
    // looking for exactly this string, and that suite's subject does not retire
    // here, so the string is part of the contract this port must conserve.
    for (check, verdict) in &unverified {
        writeln!(
            out,
            "NOT verified: {} {check} {}",
            facts.head,
            verdict.as_str()
        )?;
    }
    Ok(ExitCode::Violation)
}

/// Whether the receipt at `path` records something other than what `bound`
/// requires (CLOUD-1100).
///
/// **Every could-not-look answers `false`**, and the list is deliberate rather
/// than incidental: an unreadable file, an empty one, a first line with fewer
/// fields than the bound names. Each of those is a statement about the receipt's
/// shape, and refusing on one would speak a verdict about the environment in a
/// verdict about the subject — the direction `Read::Status`'s unmapped-status
/// rule refuses one module over, and the direction that lets this column be
/// declared over receipts already on disk.
///
/// The FIRST line only. A `mode = "append"` receipt is a journal and asking which
/// of its lines carries the verdict is a different question with a different
/// answer; a `mode = "replace"` receipt has exactly one line, which is the family
/// this column is for.
fn field_refutes(
    files: &dyn crate::fsio::files::Files,
    path: &Path,
    bound: &crate::config_model::FieldBound,
) -> bool {
    let Ok(reader) = files.open(path) else {
        return false;
    };
    let text = crate::fsio::stream::lines_of(reader);
    let Some(line) = text.map_while(Result::ok).next() else {
        return false;
    };
    // `at` is 1-indexed, as every prose reader of these receipts already counts.
    // `checked_sub` rather than a subtraction the loader has already made
    // impossible: a panic on a reachable path is what the workspace lints forbid,
    // and "the loader refuses it" is a claim about a different file.
    let Some(index) = bound.at.checked_sub(1) else {
        return false;
    };
    let Some(field) = line.split_whitespace().nth(index) else {
        return false;
    };
    // THE ABSENT TOKEN IS COULD-NOT-LOOK, not a value that differs. It is this
    // crate's one spelling for *nothing to say* — [`crate::mint::ABSENT`] and
    // [`crate::recorder::ABSENT`] are the same character for the same reason — so
    // a renderer that could not judge writes it, and reading that as a refusal
    // would turn every payload the authority could not parse into a deny.
    field != crate::recorder::ABSENT && field != bound.is
}

/// The wire spelling of a [`ReceiptKey`], for the `-J` document.
///
/// Matched rather than derived from `Debug`: the token is part of the output
/// contract, and a `Debug` rename would move it without failing anything.
const fn key_token(key: ReceiptKey) -> &'static str {
    match key {
        ReceiptKey::Head => "head",
        ReceiptKey::Branch => "branch",
        ReceiptKey::Named => "named",
        ReceiptKey::Delta => "delta",
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {

    #[cfg(test)]
    /// The three-valued read, and the two arms that must ALLOW.
    ///
    /// `Refuted` is the only verdict in this module that is a statement about
    /// what a receipt RECORDED rather than about whether one exists, so it is the
    /// only one that can turn a property of the environment into a refusal about
    /// somebody's row. Both could-not-look arms are asserted here rather than
    /// left to the integration tier, because the direction is the whole design.
    #[test]
    fn a_field_bound_refutes_only_a_field_that_says_something_else() {
        use crate::fsio::files::Files as _;
        let files = crate::fsio::memory::Memory::new();
        let dir = std::path::PathBuf::from("/field-bound");
        files
            .create_dir_all(&dir)
            .expect("the store's directory is creatable");
        let bound = crate::config_model::FieldBound {
            at: 6,
            is: "ready".to_owned(),
        };
        let case = |body: &str| {
            let path = dir.join("receipt");
            files
                .replace(&path, body.as_bytes())
                .expect("the receipt is writable");
            field_refutes(&files, &path, &bound)
        };

        assert!(
            !case("CLOUD-1 t 1 - todo ready\n"),
            "the required value satisfies"
        );
        assert!(
            case("CLOUD-1 t 1 - todo unready\n"),
            "and any other value refutes"
        );
        assert!(
            !case("CLOUD-1 t 1 - todo\n"),
            "a receipt with fewer fields than the bound names is could-not-look"
        );
        assert!(
            !case("CLOUD-1 t 1 - todo -\n"),
            "and so is the absent token, which is what a renderer writes when it could not judge"
        );
        assert!(
            !case(""),
            "an empty receipt is could-not-look, never a refusal"
        );
        assert!(
            !field_refutes(&files, &dir.join("nothing-here"), &bound),
            "and so is a receipt that cannot be read at all"
        );

        // The FIRST line only: an appending receipt is a journal, and which of its
        // lines carries the verdict is a different question with a different
        // answer. Reading further would let a later line silently outrank the one
        // the replacing families write.
        assert!(
            !case("CLOUD-1 t 1 - todo ready\nCLOUD-1 t 2 - todo unready\n"),
            "the first line decides, so a later one cannot outrank it"
        );
    }
    use super::*;
    use crate::fsio::files::FilesAt as _;

    fn statement(head: &str, main: &str, git_dir: &str) -> Statement {
        Statement {
            statement_type: STATEMENT_TYPE.to_owned(),
            subject: vec![Subject {
                name: "repo".to_owned(),
                digest: SubjectDigest {
                    git_commit: head.to_owned(),
                },
            }],
            predicate_type: PREDICATE_TYPE.to_owned(),
            predicate: Predicate {
                check: "verify".to_owned(),
                recorded_main: main.to_owned(),
                recorded_git_dir: git_dir.to_owned(),
                policy_digest: PolicyDigest {
                    sha256: "00".to_owned(),
                },
                config_epoch: "epoch1".to_owned(),
                recorded_at: "1970-01-01T00:00:00Z".to_owned(),
                conclusion: CONCLUSION_PASS.to_owned(),
                identity: IdentityRef {
                    fingerprint: "00".to_owned(),
                    version: identity::FindingKind::Scope.identity_version().to_owned(),
                },
            },
        }
    }

    #[test]
    fn every_validity_has_its_stable_token() {
        for (state, token) in [
            (Validity::Valid, "valid"),
            (Validity::StaleHead, "stale-head"),
            (Validity::StaleMain, "stale-main"),
            (Validity::Missing, "missing"),
            (Validity::Expired, "expired"),
            (Validity::Refuted, "refuted"),
        ] {
            assert_eq!(state.as_str(), token);
        }
    }

    #[test]
    fn a_verified_by_name_no_receipt_can_be_written_for_is_refused() {
        assert!(validate_verified_by(&["fmt".to_owned(), "lint.v2".to_owned()]).is_ok());
        assert!(validate_verified_by(&["fmt".to_owned(), "fmt check".to_owned()]).is_err());
    }

    #[test]
    fn a_receipt_path_is_the_check_s_fingerprint_under_the_receipt_store() {
        let path = receipt_path(
            &crate::run_cache::ParseCache::off(),
            "/home/user/repo",
            "verify",
        )
        .unwrap();
        let fingerprint = identity::scope_fingerprint("verify", RECEIPT_SCOPE_KEY).to_hex();
        assert_eq!(
            path.file_name().and_then(|name| name.to_str()),
            Some(format!("{fingerprint}.json").as_str())
        );
        assert!(path.parent().is_some_and(|dir| dir.ends_with("receipts")));
    }

    /// A subject is one safe path component, refused rather than rewritten.
    #[test]
    fn only_a_single_safe_component_is_a_subject() {
        assert!(safe_subject("CLOUD-1"));
        assert!(safe_subject(&"a".repeat(128)));
        for refused in [
            String::new(),
            String::from("."),
            String::from(".."),
            String::from("a/b"),
            String::from("a\\b"),
            String::from("a\0b"),
            String::from("a\nb"),
            "a".repeat(129),
        ] {
            assert!(!safe_subject(&refused), "{refused:?}");
        }
        // A dot inside a name is still one component.
        assert!(safe_subject("..a"));
    }

    fn sourced(rows: usize) -> crate::facts::Sourced {
        crate::facts::Sourced {
            command: String::from("gh pr list"),
            seen_at: String::from("2026-01-01T00:00:00Z"),
            rows,
        }
    }

    #[test]
    fn a_store_finds_each_check_s_record_under_its_subject() {
        use crate::fsio::files::Files as _;
        let files = crate::fsio::memory::Memory::new();
        let git_dir = std::path::PathBuf::from("/repo/.git");
        let store = SourcedStore {
            git_dir: git_dir.clone(),
            subjects: BTreeMap::from([(String::from("open"), String::from("CLOUD-1"))]),
        };
        let path = crate::facts::sourced_path(&git_dir, "open", "CLOUD-1");
        assert_eq!(store.path("open"), Some(path.clone()));
        assert_eq!(store.path("other"), None);
        assert!(
            store.record(&files, "open").is_none(),
            "no record is could-not-look"
        );
        files.create_dir_all(path.parent().unwrap()).unwrap();
        files
            .replace(&path, sourced(3).render().as_bytes())
            .unwrap();
        assert_eq!(
            store.record(&files, "open").map(|record| record.rows),
            Some(3)
        );
        let written = files.modified(&path).unwrap();
        let later = written + std::time::Duration::from_secs(60);
        assert!(store.expired(&files, "open", 30, later));
        assert!(!store.expired(&files, "open", 120, later));
        assert!(
            !store.expired(&files, "other", 0, later),
            "no record is never expired"
        );
    }

    /// The store and the writer resolve a subject the same way, from this
    /// checkout: the head commit, or a named subject that is one safe component.
    #[test]
    fn the_agent_sourced_subject_is_resolved_from_the_checkout() {
        let root = crate::fixture_root::fixture_root(
            "the_agent_sourced_subject_is_resolved_from_the_checkout",
        );
        crate::gitwrite::commit_paths(&root, &[], "fixture").unwrap();
        let head =
            git::head_commit(&batten_ambient::host::current().unwrap_or_default(), &root).unwrap();
        assert_eq!(
            sourced_subject(
                &crate::run_cache::ParseCache::off(),
                &root,
                ReceiptKey::Head,
                None
            ),
            Some(head.clone())
        );
        assert_eq!(
            sourced_subject(
                &crate::run_cache::ParseCache::off(),
                &root,
                ReceiptKey::Named,
                Some("CLOUD-1")
            )
            .as_deref(),
            Some("CLOUD-1")
        );
        assert_eq!(
            sourced_subject(
                &crate::run_cache::ParseCache::off(),
                &root,
                ReceiptKey::Named,
                Some("a/b")
            ),
            None
        );
        assert_eq!(
            sourced_subject(
                &crate::run_cache::ParseCache::off(),
                &root,
                ReceiptKey::Delta,
                None
            ),
            None
        );

        let (open, closed) = (String::from("open"), String::from("closed"));
        let empty =
            sourced_store_in(&crate::run_cache::ParseCache::off(), &root, &[], None).unwrap();
        assert!(empty.subjects.is_empty());
        let by_head = sourced_store_in(
            &crate::run_cache::ParseCache::off(),
            &root,
            &[(&open, &ReceiptKey::Head)],
            None,
        )
        .unwrap();
        assert_eq!(by_head.subjects.get("open"), Some(&head));
        let by_name = sourced_store_in(
            &crate::run_cache::ParseCache::off(),
            &root,
            &[(&closed, &ReceiptKey::Named)],
            Some("CLOUD-1"),
        )
        .unwrap();
        assert_eq!(
            by_name.subjects.get("closed").map(String::as_str),
            Some("CLOUD-1")
        );
        assert!(
            sourced_store_in(
                &crate::run_cache::ParseCache::off(),
                &root,
                &[(&closed, &ReceiptKey::Named)],
                Some("../x")
            )
            .is_none()
        );
        assert!(
            sourced_store_in(
                &crate::run_cache::ParseCache::off(),
                &root,
                &[(&closed, &ReceiptKey::Delta)],
                None
            )
            .is_none()
        );
    }

    /// A branch-keyed record files under the checkout's branch, and a detached
    /// HEAD has none to file under (CLOUD-2475).
    #[test]
    fn a_branch_subject_is_the_branch_and_a_detached_head_has_none() {
        let dir = crate::scratch::scratch("receipt-sourced-branch");
        crate::gitwrite::init_on_main(&dir).unwrap();
        std::fs::write(dir.join("a"), "1").unwrap();
        crate::gitwrite::commit_paths(&dir, &[String::from("a")], "one").unwrap();
        let (open, closed) = (String::from("open"), String::from("closed"));
        let checks = [(&open, &ReceiptKey::Branch), (&closed, &ReceiptKey::Head)];
        let store =
            sourced_store_in(&crate::run_cache::ParseCache::off(), &dir, &checks, None).unwrap();
        let head =
            git::head_commit(&batten_ambient::host::current().unwrap_or_default(), &dir).unwrap();
        assert_eq!(store.subjects.get("open").map(String::as_str), Some("main"));
        assert_eq!(store.subjects.get("closed"), Some(&head));
        assert_eq!(store.subjects.len(), 2);
        let by_head = sourced_store_in(
            &crate::run_cache::ParseCache::off(),
            &dir,
            &[(&closed, &ReceiptKey::Head)],
            None,
        )
        .unwrap();
        assert_eq!(by_head.subjects.get("closed"), Some(&head));
        std::fs::write(dir.join(".git/HEAD"), format!("{head}\n")).unwrap();
        assert!(
            sourced_store_in(&crate::run_cache::ParseCache::off(), &dir, &checks, None).is_none()
        );
        assert_eq!(
            sourced_store_in(
                &crate::run_cache::ParseCache::off(),
                &dir,
                &[(&closed, &ReceiptKey::Head)],
                None
            )
            .and_then(|store| store.subjects.get("closed").cloned()),
            Some(head)
        );
    }

    /// The write files the record exactly where the store reads it.
    #[test]
    fn an_agent_sourced_record_is_written_where_the_store_reads_it() {
        let root = crate::fixture_root::fixture_root(
            "an_agent_sourced_record_is_written_where_the_store_reads_it",
        );
        crate::gitwrite::commit_paths(&root, &[], "fixture").unwrap();
        // UNIQUE TO THIS RUN, so no record an earlier run left behind can
        // answer the read-back for this one.
        let name = format!(
            "batten-unit-{}-{}",
            std::process::id(),
            batten_ambient::clock::Clock::host().unix_seconds()
        );
        let store = sourced_store_in(
            &crate::run_cache::ParseCache::off(),
            &root,
            &[(&name, &ReceiptKey::Named)],
            Some("CLOUD-1"),
        )
        .unwrap();
        // THE RECORD IS WRITTEN AND READ THROUGH THE RUN'S FILESYSTEM: an
        // in-memory store the disk does not hold, so only the seam can carry
        // the write to the read.
        let files = crate::fsio::memory::Memory::new();
        record_sourced_in(
            &crate::run_cache::ParseCache::off(),
            &files,
            &root,
            &name,
            ReceiptKey::Named,
            Some("CLOUD-1"),
            &sourced(5),
        )
        .unwrap();
        assert_eq!(
            store.record(&files, &name).map(|record| record.rows),
            Some(5)
        );
        assert!(
            !store.path(&name).unwrap().exists(),
            "nothing reached the disk"
        );
        assert!(
            record_sourced_in(
                &crate::run_cache::ParseCache::off(),
                &files,
                &root,
                &name,
                ReceiptKey::Named,
                Some("a/b"),
                &sourced(5)
            )
            .is_err()
        );
    }

    /// A PULLED RECEIPT ANSWERS A SECOND CONTAINER (CLOUD-1544, N1; moved here
    /// from `lap_scenarios` by CLOUD-2904): minted under another git dir, it is
    /// valid for the head and trunk it names under the policy and epoch bound
    /// here, and nothing published is `Missing`. Fails by: the local arm's
    /// "taken here" conjunct applied (every pulled receipt refused), or the
    /// head, trunk, policy or epoch left unread.
    #[test]
    fn a_published_receipt_answers_another_checkout_under_its_bound() {
        let minted = statement("head1", "main1", "/first-container/.git");
        let bound = Bound {
            policy_digest: "00".to_owned(),
            config_epoch: "epoch1".to_owned(),
        };
        let judge = |receipt, head, main, bound: &Bound| {
            published_validity(receipt, "verify", head, main, bound)
        };
        assert_eq!(judge(None, "head1", "main1", &bound), Validity::Missing);
        assert_eq!(
            judge(Some(&minted), "head1", "main1", &bound),
            Validity::Valid,
            "another container's receipt answers this head"
        );
        assert_eq!(
            judge(Some(&minted), "head2", "main1", &bound),
            Validity::StaleHead
        );
        assert_eq!(
            judge(Some(&minted), "head1", "main2", &bound),
            Validity::StaleMain
        );
        for other in [
            Bound {
                policy_digest: "11".to_owned(),
                ..bound.clone()
            },
            Bound {
                config_epoch: "epoch2".to_owned(),
                ..bound.clone()
            },
        ] {
            assert_eq!(
                judge(Some(&minted), "head1", "main1", &other),
                Validity::Missing,
                "another policy or epoch is another question: {other:?}"
            );
        }
    }

    // -- The predicate: all four verdicts, in the bash readers' order. --
    #[test]
    fn validity_covers_all_four_verdicts() {
        let receipt = statement("head1", "main1", "/repo/.git");
        assert_eq!(
            validity(None, "verify", "head1", "main1", "/repo/.git"),
            Validity::Missing
        );
        assert_eq!(
            validity(Some(&receipt), "verify", "head1", "main1", "/repo/.git"),
            Validity::Valid
        );
        assert_eq!(
            validity(Some(&receipt), "verify", "head2", "main1", "/repo/.git"),
            Validity::StaleHead
        );
        assert_eq!(
            validity(Some(&receipt), "verify", "head1", "main2", "/repo/.git"),
            Validity::StaleMain
        );
    }

    /// **THE RECEIPT'S CLAIM IS READ, NOT JUST ITS PATH.**
    ///
    /// Every caller selects a receipt by a path derived from the check's name and
    /// then asked only about the checkout, the head and the trunk — so a receipt
    /// recording ANOTHER check, or one carrying any conclusion at all, made
    /// `receipt verified` exit `0`. The type's own doc says `conclusion` is
    /// *"always `CONCLUSION_PASS`: a failed check writes no receipt"*; that was
    /// prose with nothing behind it.
    ///
    /// `Refuted`, not `Missing`: the file is there and the remedy is not *run the
    /// step again*.
    #[test]
    fn a_receipt_claiming_another_check_or_no_pass_is_refuted() {
        let receipt = statement("head1", "main1", "/repo/.git");
        assert_eq!(
            validity(
                Some(&receipt),
                "linear-check",
                "head1",
                "main1",
                "/repo/.git"
            ),
            Validity::Refuted,
            "this receipt records `verify`, whatever path it was found at"
        );

        let mut failed = statement("head1", "main1", "/repo/.git");
        failed.predicate.conclusion = "fail".to_owned();
        assert_eq!(
            validity(Some(&failed), "verify", "head1", "main1", "/repo/.git"),
            Validity::Refuted
        );

        // AND THE PAIR THAT MAKES IT DISCRIMINATE: the matching receipt is still
        // valid, so a binding that refused everything would not satisfy this.
        assert_eq!(
            validity(Some(&receipt), "verify", "head1", "main1", "/repo/.git"),
            Validity::Valid
        );
    }

    // -- A receipt from another checkout is missing here, before any staleness
    //    judgement: one worktree's receipt cannot authorise another. --
    #[test]
    fn a_foreign_checkouts_receipt_is_missing_not_stale() {
        let receipt = statement("head2", "main2", "/elsewhere/.git");
        assert_eq!(
            validity(Some(&receipt), "verify", "head1", "main1", "/repo/.git"),
            Validity::Missing
        );
    }

    #[test]
    fn a_subjectless_statement_is_missing() {
        let mut receipt = statement("head1", "main1", "/repo/.git");
        receipt.subject.clear();
        assert_eq!(
            validity(Some(&receipt), "verify", "head1", "main1", "/repo/.git"),
            Validity::Missing
        );
    }

    // -- Fail closed: junk bytes and foreign statement types are no receipt. --
    #[test]
    fn loading_rejects_junk_and_foreign_types() {
        use crate::fsio::files::Files as _;
        let files = crate::fsio::memory::Memory::new();
        let dir = std::path::Path::new("/receipt-statements");
        files.create_dir_all(dir).unwrap();
        let junk = dir.join("junk.json");
        files.replace(&junk, b"not json").unwrap();
        assert!(load_statement(&files, &junk).is_none());

        let foreign = dir.join("foreign.json");
        let mut wrong = statement("h", "m", "/g");
        wrong.predicate_type = "https://example.com/other/v1".to_owned();
        files
            .replace(
                &foreign,
                batten_facts::json::to_string(&wrong).unwrap().as_bytes(),
            )
            .unwrap();
        assert!(load_statement(&files, &foreign).is_none());

        assert!(load_statement(&files, &dir.join("absent.json")).is_none());

        // AND A RECEIPT THE RUN'S FILESYSTEM HOLDS IS READ FROM IT: the same
        // store answers a well-formed statement the disk never saw.
        let held = dir.join("held.json");
        let receipt = statement("h", "m", "/g");
        files
            .replace(
                &held,
                batten_facts::json::to_string(&receipt).unwrap().as_bytes(),
            )
            .unwrap();
        assert_eq!(load_statement(&files, &held), Some(receipt));
    }

    #[test]
    fn statements_round_trip_through_json() {
        let receipt = statement("head1", "main1", "/repo/.git");
        let json = batten_facts::json::to_string_pretty(&receipt).unwrap();
        let parsed: Statement = batten_facts::json::from_str(&json).unwrap();
        assert_eq!(parsed, receipt);
        // The wire names are the in-toto ones, not the Rust ones.
        assert!(json.contains("\"_type\""));
        assert!(json.contains("\"predicateType\""));
        assert!(json.contains("\"gitCommit\""));
        assert!(json.contains("\"configEpoch\""));
    }

    fn agent_statement(coverage: Vec<String>) -> AgentStatement {
        AgentStatement {
            statement_type: STATEMENT_TYPE.to_owned(),
            subject: vec![Subject {
                name: "repo".to_owned(),
                digest: SubjectDigest {
                    git_commit: "head1".to_owned(),
                },
            }],
            predicate_type: AGENT_PREDICATE_TYPE.to_owned(),
            predicate: AgentPredicate {
                check: "verify".to_owned(),
                session: Some("s-1".to_owned()),
                config_epoch: "epoch1".to_owned(),
                models: vec!["m".to_owned()],
                harness_versions: vec![],
                entrypoints: vec![],
                exercised_mcp_servers: vec![],
                recorded_at: "1970-01-01T00:00:00Z".to_owned(),
                coverage,
            },
        }
    }

    /// CLOUD-579's second acceptance bullet: the bound is enforced, not
    /// documented. A statement with no `coverage` claims a completeness
    /// CLOUD-279 measured it cannot have.
    #[test]
    fn an_agent_statement_without_its_bound_is_refused() {
        let bounded = agent_statement(vec!["mcp-servers: exercised only".to_owned()]);
        assert!(validate_agent(&bounded).is_ok());

        let unbounded = agent_statement(Vec::new());
        let err = validate_agent(&unbounded).unwrap_err();
        assert!(
            err.to_string().contains("coverage"),
            "the refusal names the missing bound"
        );
    }

    /// The bound `run_record` actually ships is one the validator accepts, so
    /// the two cannot drift into a state where every recorded statement would
    /// be refused — or, worse, where the shipped notes are blank strings that
    /// satisfy the length check and state nothing.
    #[test]
    fn the_shipped_coverage_is_one_the_validator_accepts() {
        let shipped = agent_statement(
            AGENT_COVERAGE
                .iter()
                .map(|note| (*note).to_owned())
                .collect(),
        );
        assert!(validate_agent(&shipped).is_ok());
        assert!(
            AGENT_COVERAGE.iter().all(|note| !note.is_empty()),
            "a blank note is a bound that states nothing"
        );
    }

    /// A receipt written before `configEpoch` existed must read as
    /// [`Validity::Missing`], not as a valid receipt with an empty surface
    /// (CLOUD-581). This is the whole reason the field is not
    /// `Option`+`serde(default)`: fail closed, the same posture an unreadable
    /// receipt already gets.
    #[test]
    fn a_receipt_predating_the_epoch_field_is_missing() {
        let files = crate::fsio::memory::Memory::new();
        let path = files.scratch("receipt-pre-epoch").join("legacy.json");

        // The exact shape `run_record` wrote before this field landed.
        let legacy = batten_facts::json::json!({
            "_type": STATEMENT_TYPE,
            "subject": [{ "name": "repo", "digest": { "gitCommit": "head1" } }],
            "predicateType": PREDICATE_TYPE,
            "predicate": {
                "check": "verify",
                "recordedMain": "main1",
                "recordedGitDir": "/repo/.git",
                "policyDigest": { "sha256": "00" },
                "recordedAt": "1970-01-01T00:00:00Z",
                "conclusion": CONCLUSION_PASS,
                "identity": { "fingerprint": "00", "version": "1" },
            },
        });
        crate::fsio::files::FilesAt::replace_at(
            &files,
            &path,
            batten_facts::json::to_string(&legacy).unwrap(),
        )
        .unwrap();

        let loaded = load_statement(&files, &path);
        assert!(
            loaded.is_none(),
            "a predicate missing configEpoch is unusable"
        );
        assert_eq!(
            validity(loaded.as_ref(), "verify", "head1", "main1", "/repo/.git"),
            Validity::Missing,
            "and the verdict denies rather than passing over an unrecorded surface"
        );
    }

    /// A mutant stopping at the first kind reddens here. The disjunction
    /// `verify`'s claim step asks (CLOUD-843): the second kind answering is
    /// enough, and the third is never read.
    #[test]
    fn any_one_valid_receipt_satisfies_the_walk() {
        let checks = vec!["claim".to_owned(), "bot".to_owned(), "carry".to_owned()];
        let mut asked: Vec<String> = Vec::new();
        let verdict = any_valid(&checks, &mut |check| {
            asked.push(check.to_owned());
            Ok(if check == "bot" {
                ExitCode::Success
            } else {
                ExitCode::Violation
            })
        });
        assert_eq!(verdict.ok(), Some(ExitCode::Success));
        assert_eq!(
            asked,
            vec!["claim".to_owned(), "bot".to_owned()],
            "the walk ends at the first valid receipt"
        );
    }

    /// The mirror: with no kind valid the walk is the verdict, and every kind was
    /// asked — so each one's pointer line reached the reader.
    #[test]
    fn no_valid_receipt_is_the_verdict_and_every_kind_is_asked() {
        let checks = vec!["claim".to_owned(), "bot".to_owned(), "carry".to_owned()];
        let mut asked = 0_usize;
        let verdict = any_valid(&checks, &mut |_| {
            asked += 1;
            Ok(ExitCode::Violation)
        });
        assert_eq!(verdict.ok(), Some(ExitCode::Violation));
        assert_eq!(asked, 3);
    }

    /// A kind that could not be judged ends the walk as could-not-look rather
    /// than falling through to the next kind — a detached HEAD is not "no claim".
    #[test]
    fn a_kind_that_cannot_be_judged_ends_the_walk_rather_than_passing_it_on() {
        let checks = vec!["claim".to_owned(), "bot".to_owned()];
        let mut asked = 0_usize;
        let verdict = any_valid(&checks, &mut |_| {
            asked += 1;
            Err(anyhow::anyhow!("detached"))
        });
        assert!(verdict.is_err());
        assert_eq!(asked, 1);
    }

    #[test]
    fn check_names_are_filename_safe_identifiers() {
        assert!(validate_check_name("verify").is_ok());
        assert!(validate_check_name("linear-check").is_ok());
        assert!(validate_check_name("a.b_c-9").is_ok());
        assert!(validate_check_name("").is_err());
        assert!(validate_check_name(".hidden").is_err());
        assert!(validate_check_name("-flag").is_err());
        assert!(validate_check_name("a/b").is_err());
        assert!(validate_check_name("a b").is_err());
        assert!(validate_check_name("..").is_err());
    }

    // -- The timestamp formatter, pinned against known instants. --
    #[test]
    fn rfc3339_formats_known_instants() {
        assert_eq!(rfc3339_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339_utc(1_000_000_000), "2001-09-09T01:46:40Z");
        // A leap day, and the day after it.
        assert_eq!(rfc3339_utc(1_709_164_800), "2024-02-29T00:00:00Z");
        assert_eq!(rfc3339_utc(1_709_251_199), "2024-02-29T23:59:59Z");
        assert_eq!(rfc3339_utc(1_709_251_200), "2024-03-01T00:00:00Z");
        // A century boundary that is not a leap year.
        assert_eq!(rfc3339_utc(4_102_444_800), "2100-01-01T00:00:00Z");
    }

    #[test]
    fn the_branch_receipt_filename_matches_the_minter() {
        let files = crate::fsio::memory::Memory::new();
        // The reader↔writer contract (CLOUD-444). The writer creates this file and
        // this module reads it; if the two spellings drift, the gate reports a
        // missing receipt for one that exists — a deny on a claim that was
        // actually made, which no test on either side alone could catch.
        //
        // IT ASSERTS OVER THE MINTED PATH NOW, NOT OVER A SHELL SOURCE
        // (CLOUD-1121). This was a grep of `mise-tasks/claim-check.sh` for the
        // bash substitution that built the name, which was the best available
        // while the two halves were in different languages: a text test, blind to
        // a rename that kept the literal and to a literal that stopped being
        // reached. `claim::mint` is the writer since the retirement, so the two
        // spellings can be compared as VALUES.
        let dir = tempdir("name-contract");
        let receipts = dir.join("batten-receipts");
        let issues = [crate::claim::Issue {
            id: "CLOUD-1".to_owned(),
            status: "Todo".to_owned(),
            assigned: false,
            live_prs: Vec::new(),
            description: None,
            created_at: None,
        }];
        let minted = crate::claim::mint(
            (&batten_facts::unit_store::OnDisk, &files, &receipts),
            "user/cloud-444-slug",
            &issues,
            &crate::claim::Verdict::default(),
            &crate::claim::Request::default(),
            None,
            "2026-01-01T00:00:00Z",
        )
        .expect("mint a receipt");
        assert_eq!(
            minted.file_name().and_then(|name| name.to_str()),
            Some(branch_receipt_name("claim", "user/cloud-444-slug").as_str()),
            "the minter no longer writes the filename this module reads"
        );
        assert_eq!(
            branch_receipt_name("claim", "user/cloud-444-slug"),
            "claim.user-cloud-444-slug"
        );
        // Every separator, not merely the first: a branch name may carry several.
        assert_eq!(branch_receipt_name("claim", "a/b/c"), "claim.a-b-c");
        // A name needing no substitution is unchanged.
        assert_eq!(branch_receipt_name("claim", "main"), "claim.main");
    }

    /// A receipt body in the shape `mise-tasks/claim-check.sh` mints, so the reader
    /// is exercised against the real format rather than a convenient one.
    fn minted(base: Option<&str>) -> String {
        let mut body = String::from(
            "CLOUD-516\nready-lint pass\nclaimed-at 2026-08-13T14:13:03Z\nupdated-at CLOUD-516 2026-08-13T07:37:37Z\n",
        );
        if let Some(base) = base {
            body.push_str("base ");
            body.push_str(base);
            body.push('\n');
        }
        body
    }

    /// The range reader every case supplies for itself (CLOUD-1091).
    ///
    /// Injected rather than resolved, because the DIRECTION is now the predicate
    /// and a scratch directory is not a repository — a case reading the real
    /// range would get could-not-look and pass for that reason instead of for
    /// the one it is about.
    fn judge_ahead(
        case: &str,
        body: &str,
        head: &str,
        own: usize,
        ahead: Option<usize>,
    ) -> Validity {
        use crate::fsio::files::Files as _;
        // THE CLAIM IS HELD ONLY BY THE RUN'S FILESYSTEM: a fresh in-memory
        // store per case, so only the seam can hand the claim to the judge.
        let files = crate::fsio::memory::Memory::new();
        let dir = std::path::Path::new("/receipt-branch").join(case);
        let receipts = dir.join("batten-receipts");
        files.create_dir_all(&receipts).expect("create the store");
        files
            .replace(&receipts.join("claim.branch"), body.as_bytes())
            .expect("mint");
        branch_validity_with(
            &files,
            dir.to_str().expect("utf-8 path"),
            "claim",
            "branch",
            head,
            own,
            |_, _| ahead,
        )
    }

    /// Fails by: a lap worktree reading a branch claim from its own git dir,
    /// which never holds it, so verify stops at `missing` (CLOUD-3013).
    #[test]
    fn a_linked_worktree_reads_the_branch_claim_from_the_common_dir() {
        let top = crate::scratch::scratch("receipt-common-claim");
        crate::gitwrite::init_on_main(&top).expect("init");
        std::fs::write(top.join("plain"), "one\n").expect("write");
        crate::gitwrite::commit_paths(&top, &["plain".to_owned()], "seed").expect("commit");
        let head =
            crate::git::head_commit(&batten_ambient::host::current().unwrap_or_default(), &top)
                .expect("head");
        let common =
            crate::git::git_dir(&batten_ambient::host::current().unwrap_or_default(), &top)
                .expect("git dir");
        let lap = top.with_extension("lap");
        crate::gitwrite::link_detached(
            &batten_ambient::host::current().unwrap_or_default(),
            &common,
            &lap,
            &head,
            "batten-lap-0",
        )
        .expect("link");
        let receipts = common.join("batten-receipts");
        std::fs::create_dir_all(&receipts).expect("create the store");
        std::fs::write(receipts.join("claim.branch"), minted(Some(&head))).expect("mint");
        let own = crate::git::git_dir(&batten_ambient::host::current().unwrap_or_default(), &lap)
            .expect("own git dir");
        assert_ne!(own, common);
        assert_eq!(
            branch_validity(
                (
                    &crate::run_cache::ParseCache::off(),
                    &crate::fsio::disk::Disk
                ),
                &lap,
                own.to_str().expect("utf-8"),
                "claim",
                "branch",
                &head,
                0
            ),
            Validity::Valid
        );
    }

    fn judge(case: &str, body: &str, head: &str, own: usize) -> Validity {
        let dir = tempdir(case);
        let receipts = dir.join("batten-receipts");
        std::fs::create_dir_all(&receipts).expect("create the store");
        std::fs::write(receipts.join("claim.branch"), body).expect("mint");
        branch_validity(
            (
                &crate::run_cache::ParseCache::off(),
                &crate::fsio::disk::Disk,
            ),
            &crate::fixture_root::fixture_root("receipt-branch-validity"),
            dir.to_str().expect("utf-8 scratch path"),
            "claim",
            "branch",
            head,
            own,
        )
    }

    #[test]
    fn a_restarted_branch_carries_no_usable_claim() {
        // CLOUD-516's whole point, and the row that was silently green: the base
        // moved AND the branch carries nothing of its own, which is what
        // `git checkout -B <name> origin/main` after a merge produces and what
        // nothing else produces.
        // AHEAD BY ONE is what a restart looks like: `head` carries a commit
        // the recorded base does not, because the base is the OLDER main the
        // receipt was taken against. That is the conjunct CLOUD-1091 added, and
        // this case is what keeps the widening from swallowing this row.
        assert_eq!(
            judge_ahead("restart", &minted(Some("aaa")), "bbb", 0, Some(1)),
            Validity::StaleMain
        );
    }

    #[test]
    fn a_branch_behind_its_own_receipt_keeps_it() {
        // CLOUD-1091, and RED against the predicate this replaces: `recorded !=
        // head` fired here just as readily as on the restart above, because the
        // comparison is symmetric and the situation is not.
        //
        // AHEAD BY ZERO is what "behind" looks like from the receipt's side:
        // the base is the CURRENT `origin/main`, `head` is an older commit, so
        // `head` carries nothing the base does not. The receipt is more current
        // than the branch.
        assert_eq!(
            judge_ahead("behind", &minted(Some("bbb")), "aaa", 0, Some(0)),
            Validity::Valid
        );
    }

    #[test]
    fn a_base_equal_to_head_needs_no_range_at_all() {
        // The third case, and it is the cheap one: equality short-circuits
        // before the range is read, so an unreadable repository cannot make the
        // ordinary claim-then-work state look stale.
        assert_eq!(
            judge_ahead("equal", &minted(Some("aaa")), "aaa", 0, None),
            Validity::Valid
        );
    }

    #[test]
    fn a_range_nobody_can_read_stays_void() {
        // The direction the widening must NOT take. This change admits more only
        // where the repository can actually be read; could-not-look keeps the
        // verdict it had, so an unreadable range can never be the thing that
        // admits a claim that expired.
        assert_eq!(
            judge_ahead("unreadable", &minted(Some("aaa")), "bbb", 0, None),
            Validity::StaleMain
        );
    }

    #[test]
    fn a_rebase_lap_is_never_asked_to_re_claim() {
        // THE ROW A CARELESS FIX BREAKS. `land` rebases onto the current
        // origin/main every lap, so the base moves every lap — voiding on that
        // alone would demand a re-claim per lap, which is the false-positive rate
        // that gets a guard bypassed and would be reverted within a day.
        assert_eq!(
            judge("lap", &minted(Some("aaa")), "bbb", 1),
            Validity::Valid
        );
        assert_eq!(
            judge("lap2", &minted(Some("aaa")), "ccc", 7),
            Validity::Valid
        );
    }

    #[test]
    fn an_unmoved_base_is_valid_with_or_without_work() {
        // Claim, then work: the ordinary case, before and after the first commit.
        assert_eq!(
            judge("unmoved", &minted(Some("aaa")), "aaa", 0),
            Validity::Valid
        );
        assert_eq!(
            judge("unmoved2", &minted(Some("aaa")), "aaa", 3),
            Validity::Valid
        );
    }

    #[test]
    fn a_receipt_predating_this_change_does_not_grandfather_itself_in() {
        // The fourth acceptance clause. A receipt with no `base` line cannot say
        // what it was made against, and reading that as agreement would leave
        // every receipt minted before this change permanently authoritative —
        // including the six-day-old one this branch was carrying.
        assert_eq!(
            judge("nobase", &minted(None), "bbb", 0),
            Validity::StaleMain
        );
        assert_eq!(
            judge("nobase2", "CLOUD-516\n", "bbb", 0),
            Validity::StaleMain
        );
        // `-` is the task's spelling for "origin/main did not resolve at mint
        // time" and must read as absent, never as a base that matches nothing.
        assert_eq!(
            judge("nobase3", &minted(Some("-")), "bbb", 0),
            Validity::StaleMain
        );
    }

    #[test]
    fn an_absent_receipt_is_missing_not_void() {
        let files = crate::fsio::memory::Memory::new();
        // The two verdicts carry different remedies — mint one, versus mint one
        // again — so collapsing them would cost the reader the distinction.
        let dir = tempdir("absent");
        assert_eq!(
            branch_validity(
                (&crate::run_cache::ParseCache::off(), &files),
                &crate::fixture_root::fixture_root("receipt-branch-validity"),
                dir.to_str().expect("utf-8 scratch path"),
                "claim",
                "branch",
                "aaa",
                0,
            ),
            Validity::Missing
        );
    }

    #[test]
    fn the_base_line_is_read_by_key_not_by_position() {
        // `claim-check` has already grown two fields under line 1 (CLOUD-431) and
        // will grow more; a positional reader would break on the next one, and it
        // would break toward Valid.
        assert_eq!(recorded_base("base aaa\n").as_deref(), Some("aaa"));
        assert_eq!(recorded_base(&minted(Some("aaa"))).as_deref(), Some("aaa"));
        assert_eq!(recorded_base("CLOUD-1\nbased on nothing\n"), None);
        assert_eq!(recorded_base("base \n"), None);
    }

    #[test]
    fn a_re_minted_receipt_is_read_at_its_newest_base_not_its_oldest() {
        // CLOUD-1057. THE TWO ORDERS ARE THE WHOLE TEST, and a single-`base`-line
        // fixture is why the defect shipped: every case above writes one line, and
        // one line passes under either reader. So the assertions below are the pair
        // that discriminates, not one of them plus a restatement.
        //
        // Every writer appends (`>>`), so the last line is the evidence just taken.
        assert_eq!(
            recorded_base("CLOUD-1\nbase old\nCLOUD-1\nbase new\n").as_deref(),
            Some("new"),
            "an appended receipt is read at the base it most recently recorded"
        );
        // And the mirror, so this cannot be satisfied by a reader that simply
        // prefers whichever line happens to sit later in the file for some other
        // reason: reverse the order and the answer reverses with it.
        assert_eq!(
            recorded_base("CLOUD-1\nbase new\nCLOUD-1\nbase old\n").as_deref(),
            Some("old"),
            "position decides, so the same two values in the other order swap"
        );
        // `-` keeps meaning could-not-look in last position too, rather than
        // falling back to an older line that WOULD have resolved. A mint that could
        // not see `origin/main` is the newest thing this receipt knows, and reading
        // past it to an older base would manufacture evidence the writer declined
        // to claim.
        assert_eq!(recorded_base("base aaa\nbase -\n"), None);
    }

    #[test]
    fn a_re_minted_receipt_clears_the_refusal_that_prescribed_re_minting() {
        let files = crate::fsio::memory::Memory::new();
        // CLOUD-1057's Acceptance, at the verdict rather than at the parse: the loop
        // this closes was a merged branch (`own == 0`) told its receipt was stale,
        // running the step the refusal named, and being told the same thing again
        // because the correct base it appended was never read.
        let dir = tempdir("re-minted");
        let git_dir = dir.to_str().expect("utf-8 scratch path");
        let receipts = dir.join("batten-receipts");
        files
            .create_dir_all_at(&receipts)
            .expect("create the store");

        // The state a merged branch is in after one re-mint: a stale base from
        // before the merge, then the base the fresh search recorded.
        files
            .replace_at(
                receipts.join("issue-search.feature"),
                "CLOUD-1\nbase stale\nCLOUD-1\nbase head\n",
            )
            .expect("mint twice");
        assert_eq!(
            branch_validity(
                (&crate::run_cache::ParseCache::off(), &files),
                &crate::fixture_root::fixture_root("receipt-branch-validity"),
                git_dir,
                "issue-search",
                "feature",
                "head",
                0
            ),
            Validity::Valid,
            "re-running the prescribed step must clear the refusal that prescribed it"
        );

        // And the case the `own == 0` arm exists for still voids: a branch restarted
        // after a merge carries a receipt whose NEWEST base predates the restart, so
        // there is nothing recent to vouch for it.
        files
            .replace_at(
                receipts.join("issue-search.restarted"),
                "CLOUD-1\nbase older\nCLOUD-1\nbase stale\n",
            )
            .expect("mint twice, both before the restart");
        assert_eq!(
            branch_validity(
                (&crate::run_cache::ParseCache::off(), &files),
                &crate::fixture_root::fixture_root("receipt-branch-validity"),
                git_dir,
                "issue-search",
                "restarted",
                "head",
                0
            ),
            Validity::StaleMain,
            "reading the newest base must not grandfather in a pre-restart receipt"
        );
    }

    #[test]
    fn the_base_line_matches_what_the_minter_writes() {
        // The other half of the crate↔writer contract
        // `the_branch_receipt_filename_matches_the_minting_task` pins: this reader
        // and that writer must agree on the key, or the guard reads every receipt
        // as baseless and denies every edit.
        //
        // IT READS THE MINTER'S OUTPUT NOW, NOT ITS SOURCE (CLOUD-1121). The
        // writer was `mise-tasks/claim-check.sh` and this case grepped it for the
        // line it emitted — a text test over a shell program, which was the best
        // available while the two halves were in different languages. The minter
        // is `claim::mint` since the retirement, so the contract can be asserted
        // over the BYTES it actually produces instead of over the source that
        // produces them, which is strictly stronger: a rename of the key inside
        // `mint` would pass a grep for the old literal and fail here.
        let files = crate::fsio::memory::Memory::new();
        let receipts = files.scratch("base-contract").join("batten-receipts");
        let issues = [crate::claim::Issue {
            id: "CLOUD-1".to_owned(),
            status: "Todo".to_owned(),
            assigned: false,
            live_prs: Vec::new(),
            description: None,
            created_at: None,
        }];
        let minted = crate::claim::mint(
            (&batten_facts::unit_store::OnDisk, &files, &receipts),
            "feature",
            &issues,
            &crate::claim::Verdict::default(),
            &crate::claim::Request::default(),
            Some("deadbeef"),
            "2026-01-01T00:00:00Z",
        )
        .expect("mint a receipt");
        assert!(
            !minted.exists(),
            "the receipt lives only in the run's filesystem"
        );
        let text = crate::fsio::files::Files::source_text(&files, &minted)
            .expect("read the minted receipt");
        assert_eq!(
            recorded_base(&text),
            Some("deadbeef".to_owned()),
            "the minter no longer records the base this module reads: {text}"
        );
    }

    #[test]
    fn a_traversal_is_resolved_before_the_containment_test() {
        // The defect this closes, found by the end-to-end suite rather than by
        // reading the code: `absolute` only prepends the working directory, so
        // `../sibling.md` began with the repository root and was judged as inside
        // it — a deny on a write OUTSIDE the repository, which is the
        // over-denying direction a claim gate cannot afford.
        assert_eq!(
            lexically_normal(Path::new("/repo/../sibling.md")),
            std::path::PathBuf::from("/sibling.md")
        );
        assert_eq!(
            lexically_normal(Path::new("/repo/./src/../src/x.rs")),
            std::path::PathBuf::from("/repo/src/x.rs")
        );
        // A traversal above the root stays a path rather than escaping upward.
        assert_eq!(
            lexically_normal(Path::new("/../../x")),
            std::path::PathBuf::from("/x")
        );
        // A path needing no resolution is unchanged.
        assert_eq!(
            lexically_normal(Path::new("/repo/src/x.rs")),
            std::path::PathBuf::from("/repo/src/x.rs")
        );
    }

    #[test]
    fn a_branch_keyed_receipt_answers_for_its_own_branch_and_check_only() {
        let files = crate::fsio::memory::Memory::new();
        // WAS `a_branch_keyed_verdict_is_existence_and_nothing_else`, and the old
        // name was the defect stated as a contract: it wrote a receipt with no
        // base and asserted Valid, which is exactly the state CLOUD-516 measured
        // authorising four unrelated stories. The addressing assertions below are
        // the half that was always right and are kept verbatim.
        let dir = tempdir("addressing");
        let git_dir = dir.to_str().expect("utf-8 scratch path");
        assert_eq!(
            branch_validity(
                (&crate::run_cache::ParseCache::off(), &files),
                &crate::fixture_root::fixture_root("receipt-branch-validity"),
                git_dir,
                "claim",
                "feature",
                "aaa",
                0
            ),
            Validity::Missing
        );
        let receipts = dir.join("batten-receipts");
        files
            .create_dir_all_at(&receipts)
            .expect("create the store");
        files
            .replace_at(receipts.join("claim.feature"), "CLOUD-444\nbase aaa\n")
            .expect("mint");
        assert_eq!(
            branch_validity(
                (&crate::run_cache::ParseCache::off(), &files),
                &crate::fixture_root::fixture_root("receipt-branch-validity"),
                git_dir,
                "claim",
                "feature",
                "aaa",
                0
            ),
            Validity::Valid
        );
        // A new commit still cannot invalidate it — the asymmetry the second
        // keying exists for, and the one thing CLOUD-516 did not change.
        assert_eq!(
            branch_validity(
                (&crate::run_cache::ParseCache::off(), &files),
                &crate::fixture_root::fixture_root("receipt-branch-validity"),
                git_dir,
                "claim",
                "feature",
                "aaa",
                12
            ),
            Validity::Valid
        );
        // A receipt for another branch does not vouch for this one.
        assert_eq!(
            branch_validity(
                (&crate::run_cache::ParseCache::off(), &files),
                &crate::fixture_root::fixture_root("receipt-branch-validity"),
                git_dir,
                "claim",
                "other",
                "aaa",
                0
            ),
            Validity::Missing
        );
        // Nor does another check's receipt on the same branch.
        assert_eq!(
            branch_validity(
                (&crate::run_cache::ParseCache::off(), &files),
                &crate::fixture_root::fixture_root("receipt-branch-validity"),
                git_dir,
                "verify",
                "feature",
                "aaa",
                0
            ),
            Validity::Missing
        );
        // A directory at the path is not a receipt: reading it fails, which is
        // what makes the store's own parent unable to answer for a check called
        // nothing.
        files
            .create_dir_all_at(receipts.join("claim.dir"))
            .expect("create a directory");
        assert_eq!(
            branch_validity(
                (&crate::run_cache::ParseCache::off(), &files),
                &crate::fixture_root::fixture_root("receipt-branch-validity"),
                git_dir,
                "claim",
                "dir",
                "aaa",
                0
            ),
            Validity::Missing
        );
    }

    /// A per-process, per-CASE scratch directory, in this crate's unit-test idiom
    /// (`drain`, `findings`): `CARGO_TARGET_TMPDIR` is integration-only, and a
    /// pid-suffixed name keeps concurrent test binaries from sharing one.
    ///
    /// **`case` is not decoration.** This wipes the directory on entry, and the
    /// harness runs cases in parallel threads of one process — so a pid alone had
    /// every case in this module sharing one path, and a second case calling it
    /// deleted the first's receipt mid-assertion. That was survivable while
    /// exactly one case used it and became a flake the moment CLOUD-516 added
    /// more: it fails as `Missing`, which is the direction that reads as a real
    /// verdict rather than as a broken fixture.
    fn tempdir(case: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "batten-branch-receipt-{}-{case}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create the scratch dir");
        dir
    }

    #[test]
    fn receipt_identity_is_content_keyed_per_check() {
        // Two checks are two identities; the same check is one, wherever the
        // receipt is judged from — content-keyed, never path-keyed.
        let verify = identity::scope_fingerprint("verify", RECEIPT_SCOPE_KEY);
        let linear = identity::scope_fingerprint("linear-check", RECEIPT_SCOPE_KEY);
        assert_ne!(verify, linear);
        assert_eq!(
            verify,
            identity::scope_fingerprint("verify", RECEIPT_SCOPE_KEY)
        );
    }

    /// NO CONFIG AND A CONFIG THAT WILL NOT LOAD ARE DIFFERENT ANSWERS.
    ///
    /// One `.ok()` covered both, and the substituted default is a SUBSET of what
    /// a consumer may have declared — so a `verified_by` that failed to parse
    /// was answered by asking about our two names, and a head proven on partial
    /// evidence reported verified.
    #[test]
    fn an_unreadable_config_is_could_not_look_and_an_absent_one_takes_the_default() {
        use crate::fsio::files::Files as _;
        // THE CONFIG IS HELD ONLY BY THE RUN'S FILESYSTEM: a fresh in-memory
        // store the cache reads through, on no disk.
        let files = std::sync::Arc::new(crate::fsio::memory::Memory::new());
        let cache = crate::run_cache::ParseCache::off().with_files(files.clone());
        let dir = std::path::PathBuf::from("/verified-by");
        files.create_dir_all(&dir).expect("the store's directory");

        // ABSENT: the fixture repository with no `batten.toml` at all, which is
        // the case the default exists for.
        assert_eq!(
            verified_by(&cache, &dir).expect("an absent config is not a failure"),
            VERIFIED_BY.map(str::to_owned).to_vec()
        );

        // PRESENT AND UNREADABLE: could-not-look, reported rather than defaulted.
        files
            .replace(&dir.join("batten.toml"), b"this is not toml [[[")
            .expect("write");
        assert!(
            verified_by(&cache, &dir).is_err(),
            "a config that will not load must not be answered with the compiled default"
        );
    }

    /// Older is strictly older: a receipt exactly at its bound is still fresh,
    /// and an age nobody could measure is never a refusal.
    #[test]
    fn a_receipt_is_older_than_its_bound_only_strictly_past_it() {
        use crate::fsio::files::Files as _;
        let files = crate::fsio::memory::Memory::new();
        let path = Path::new("/receipt");
        files.replace(path, b"x").unwrap();
        let written = files.modified(path).unwrap();
        let at = |seconds: u64| written + std::time::Duration::from_secs(seconds);
        assert!(older_than(&files, path, 30, at(60)));
        assert!(!older_than(&files, path, 60, at(60)));
        assert!(!older_than(&files, path, 90, at(60)));
        assert!(!older_than(
            &files,
            path,
            0,
            written - std::time::Duration::from_secs(5)
        ));
        assert!(!older_than(&files, Path::new("/absent"), 0, at(60)));
    }

    #[test]
    fn a_receipt_file_is_the_store_s_one_spelling_per_keying() {
        let facts = RepoFacts {
            head: String::from("h"),
            main: String::from("m"),
            git_dir: String::from("/repo/.git"),
            repo_root: String::from("/repo"),
        };
        let store = Path::new("/repo/.git/batten-receipts");
        assert_eq!(
            receipt_file(
                &crate::run_cache::ParseCache::off(),
                &facts,
                "fmt",
                ReceiptKey::Head,
                None,
                None,
                None
            ),
            receipt_path(&crate::run_cache::ParseCache::off(), "/repo", "fmt").ok()
        );
        assert_eq!(
            receipt_file(
                &crate::run_cache::ParseCache::off(),
                &facts,
                "fmt",
                ReceiptKey::Branch,
                Some("a/b"),
                None,
                None
            ),
            Some(store.join("fmt.a-b"))
        );
        assert_eq!(
            receipt_file(
                &crate::run_cache::ParseCache::off(),
                &facts,
                "fmt",
                ReceiptKey::Named,
                None,
                Some("CLOUD-1"),
                None
            ),
            Some(store.join("fmt.CLOUD-1"))
        );
        assert_eq!(
            receipt_file(
                &crate::run_cache::ParseCache::off(),
                &facts,
                "fmt",
                ReceiptKey::Delta,
                None,
                None,
                Some("abc")
            ),
            Some(store.join("fmt.abc"))
        );
        assert_eq!(
            receipt_file(
                &crate::run_cache::ParseCache::off(),
                &facts,
                "fmt",
                ReceiptKey::Named,
                None,
                None,
                None
            ),
            None
        );
    }

    /// Judged is the work in the tree: never a path outside it, inside `.git`,
    /// or ignored. The case runs in the crate directory, inside this checkout.
    #[test]
    fn only_a_path_of_the_work_in_this_tree_is_judgeable() {
        // A FIXTURE REPOSITORY, never the checkout the suite runs in (CLOUD-2904):
        // read from a linked worktree, the checkout's root is the MAIN one, so
        // the same assertions failed there and passed in the main checkout.
        let repo = crate::scratch::scratch("receipt-judgeable");
        crate::gitwrite::init_on_main(&repo).expect("init");
        std::fs::write(repo.join(".gitignore"), "/target\n").expect("ignore");
        std::fs::create_dir_all(repo.join("crate")).expect("crate");
        std::fs::write(repo.join("crate/Cargo.toml"), "").expect("manifest");
        let at = repo.join("crate");
        assert!(judgeable_in(&at, "Cargo.toml"));
        assert!(
            judgeable_in(&at, "src/no-such-new-file.rs"),
            "a new file is the work"
        );
        assert!(!judgeable_in(&at, "../.git/HEAD"));
        assert!(!judgeable_in(&at, "../../outside-the-repository.md"));
        assert!(!judgeable_in(&at, "../target/debug/anything"), "ignored");
    }

    /// A BRANCH'S OWN COMMITS ARE COUNTED UNDER THE RUN'S CEILING (26 Dec, ring
    /// RC1, CLOUD-2904): the repository a receipt's branch facts are read from
    /// is found by the run's own environment, whatever the process's holds.
    ///
    /// Fails by: `own_commit_count` handing git the process slot instead of
    /// `cache.env()` — the fenced run then walks past its ceiling and counts a
    /// branch its run cannot see.
    #[test]
    fn a_branchs_own_commits_are_counted_under_the_runs_ceiling() {
        let root = crate::scratch::scratch("receipt-count-ceiling");
        crate::gitwrite::init_on_main(&root).expect("a repository");
        crate::gitwrite::commit_paths(&root, &[], "fixture").expect("a commit");
        let nested = root.join("a").join("b");
        std::fs::create_dir_all(&nested).expect("a nested directory");
        let env = batten_ambient::host::HostEnv::default().sealed();
        let open = crate::run_cache::ParseCache::off().with_host_env(env.clone());
        let fenced = crate::run_cache::ParseCache::off().with_host_env(env.set(
            "GIT_CEILING_DIRECTORIES",
            root.join("a").display().to_string(),
        ));
        assert_eq!(
            own_commit_count(&open, &nested, "HEAD"),
            Some(0),
            "the premise: an unfenced run counts the branch"
        );
        assert_eq!(
            own_commit_count(&fenced, &nested, "HEAD"),
            None,
            "the run's own ceiling fences the repository"
        );
    }

    /// A range from HEAD to itself is empty, whatever the checkout.
    #[test]
    fn a_range_from_head_to_itself_counts_nothing() {
        let root = crate::fixture_root::fixture_root("a_range_from_head_to_itself_counts_nothing");
        crate::gitwrite::commit_paths(&root, &[], "fixture").unwrap();
        assert_eq!(
            own_commit_count(&crate::run_cache::ParseCache::off(), &root, "HEAD"),
            Some(0)
        );
        assert_eq!(
            moved_forward(&crate::run_cache::ParseCache::off(), &root, "HEAD", "HEAD"),
            Some(0)
        );
        assert_eq!(
            branch_facts(&crate::run_cache::ParseCache::off(), &root, "HEAD"),
            git::current_branch(&batten_ambient::host::current().unwrap_or_default(), &root)
                .unwrap()
                .map(|branch| (branch, 0))
        );
    }

    #[test]
    fn a_check_with_no_receipt_is_never_a_valid_head() {
        assert!(!head_receipt_valid(
            &crate::run_cache::ParseCache::off(),
            "batten-unit-never-minted"
        ));
        assert!(!head_receipt_valid(
            &crate::run_cache::ParseCache::off(),
            "not a check name"
        ));
    }

    /// The delta subject is the branch's patch identity, and an empty change
    /// has none.
    #[test]
    fn a_delta_subject_is_the_branch_patch_identity() {
        let root = crate::scratch::scratch("delta");
        crate::gitwrite::init_on_main(&root).unwrap();
        let head = || {
            git::resolve_ref(
                &batten_ambient::host::current().unwrap_or_default(),
                &root,
                "HEAD",
            )
            .unwrap()
            .unwrap()
        };
        crate::gitwrite::commit_paths(&root, &[], "base").unwrap();
        let base = head();
        let text = root.to_str().unwrap();
        assert_eq!(
            delta_subject(&crate::run_cache::ParseCache::off(), text, &base),
            None,
            "nothing changed"
        );
        std::fs::write(root.join("a.txt"), "a\n").unwrap();
        crate::gitwrite::commit_paths(&root, &[String::from("a.txt")], "change").unwrap();
        let identity = delta_subject(&crate::run_cache::ParseCache::off(), text, &base)
            .expect("a change has an identity");
        assert_eq!(
            Some(identity),
            git::branch_patch_id(
                &batten_ambient::host::current().unwrap_or_default(),
                &root,
                &base
            )
            .unwrap(),
            "the mint's own identity"
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}

// The receipt verbs and the hook's receipt verdicts read the checkout they run
// in, so the compiled-binary tier is what judges them.
