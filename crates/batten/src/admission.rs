//! Issued admissions: an override stops being knowledge and becomes a record
//! (CLOUD-1051).
//!
//! # The defect this replaces
//!
//! `BATTEN_PROSE_ONLY_OVERRIDE=1` and `BATTEN_FILED_HERE_OVERLAP=1` share one
//! property with every other bypass variable: **they are knowledge.** Read the
//! refusal — which prints the name — and you hold the bypass forever, for every
//! subject, in every session. Nothing is issued, nothing is scoped, nothing is
//! spent, so an override costs nothing to reach for. Measured 2026-08-25: an
//! agent hit `prose-only-check`, held the variable name the moment it read the
//! refusal, and put the override to a human over a change that needed no
//! override at all.
//!
//! # The protocol, and what its address does and does not prove
//!
//! ```text
//! admission = SHA-256("batten-admission-v1" ‖ JCS({rule, verdict, subject,
//!                                                  head, epoch, answers,
//!                                                  prev, author}))
//! ```
//!
//! **The serialization is canonical, not concatenation.** Raw `a ‖ b` is
//! ambiguous across field boundaries — two different field splits can hash alike
//! — so the address would not be well-defined at all. One canonical form is what
//! `v1` pins, and [`canonical`] is that form.
//!
//! **Authorization is the RECORD's existence and state, never possession of the
//! name.** The hash's property is BINDING, not unguessability: anyone holding the
//! answers can compute it, so the address is neither a secret nor evidence of who
//! created it. What it proves is that the record is internally consistent with
//! its own fields — editing the reasoning after the fact invalidates it.
//!
//! **The authority is the STORE; the address is integrity.** What restricts who
//! may create a record is the store's write path and nothing else. Under this row
//! that write path is a local filesystem store, so the boundary is: **anyone who
//! can write the store can mint an admission.** That is acceptable against a
//! threat model of honest error, and it is written here so a later reader does not
//! mistake the hash for a signature. If the trust boundary ever widens to a shared
//! or remote store, the scheme needs a MAC or a signature over the record — a
//! separate row, never an inference from this one.
//!
//! Because it authorizes nothing on its own, an admission is safe to print, log,
//! quote in a commit and leave in a transcript. That is what removes the "never
//! print a bearer capability" constraint a PR body would eventually violate.
//!
//! # What content addressing buys that a random token cannot
//!
//! * **The store is self-verifying.** Recomputing the address from the record's
//!   own fields must equal the address, so post-hoc tampering is detectable — and
//!   the corpus is the entire diagnostic point.
//! * **The ordinal disappears.** Re-articulation needs no counter: reusing the
//!   previous answers reproduces the previous address, which is already spent, so
//!   overriding the same situation again requires genuinely different text.
//! * **`prev` makes the per-`(rule, subject)` history tamper-evident** — no
//!   backdating and no reordering.
//! * **One value is capability, record key and audit reference**, so the token
//!   and its record cannot drift apart.
//!
//! # The gate never adjudicates the reason
//!
//! Non-negotiable rule 3. The predicate is **every declared question answered
//! non-emptily ⇒ issue**, never "is this justification good", which is exactly the
//! gated-model verdict a gate may not contain. The forcing function is articulation, not
//! approval — the cost is thinking, not asking.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// The protocol label inside the hash. Changing the construction changes this.
///
/// **Inside** the hashed bytes rather than beside them, deliberately and unlike
/// [`crate::identity`]'s version placement: this label is what makes two
/// constructions unable to collide, so it has to be part of what is hashed. A
/// version recorded next to a digest answers "how do I read this"; this one
/// answers "what was hashed", and only the second must be inside.
pub const PROTOCOL: &str = "batten-admission-v1";

/// The in-toto predicate type an override record carries.
pub const PREDICATE_TYPE: &str = "https://button.is/batten/override/v1";

/// The state a record is in. Two values, and there is no third.
///
/// A crash before the compare-and-set leaves the record [`State::Issued`] and
/// still consumable; a crash after leaves it [`State::Spent`]. There is no
/// intermediate state because the state lives in one record replaced by one
/// atomic rename.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Written and not yet spent.
    Issued,
    /// Consumed. A second consume is a policy refusal, never an error.
    Spent,
}

/// What an admission's answer was given ABOUT (CLOUD-1125).
///
/// **`head` was the wrong object, and it made the mechanism unusable on a moving
/// `main`.** `land`'s loop is fetch → rebase → `verify` → push: the rebase is step
/// two and the gate reading this runs inside step three, so on any lap where
/// `main` moved, every admission minted before `land` started was already dead.
/// Measured landing PR #726 — seven subjects minted and spent FOUR times, and the
/// lap that succeeded only because `main` happened not to move in the seconds
/// between. The race is not winnable: the mint has to land after the rebase and
/// before the verify, and there is no point between them a caller can reach.
///
/// **Two arms because there are two callers of [`admitted`], not for symmetry.**
/// `apply_admissions` is suppressing a stored FINDING and has its fingerprint in
/// hand; `admit_mediated` is suppressing a refusal of a CALL, where no finding
/// exists to address. Collapsing them would force one of the two to invent an
/// object it does not have.
///
/// Serialized as its [`Anchor::token`] — one tagged scalar — so the stored record
/// stays a flat map of strings and `canonical` needs no nested rendering.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub enum Anchor {
    /// A tree finding, by [`crate::identity::Fingerprint`]'s lowercase hex.
    ///
    /// Rebase-INVARIANT by construction — a fingerprint takes no commit — and it
    /// still moves when the cited span is edited, which is the expiry `head` was
    /// approximating. A `Code`-kind finding hashes its span, so editing the
    /// citation mints a different one; a `Scope`-kind finding hashes only
    /// `(rule, path)`, so an admission over one survives edits to that path. That
    /// is the same identity the findings store already dedups by, so it is this
    /// repository's own definition of "the same finding" rather than a weaker one
    /// chosen here.
    Finding(String),
    /// A mediated call, by the HEAD it was refused at.
    ///
    /// Unchanged from what every binding carried before, and deliberately: a hook
    /// refusal is answered and spent inside one call, so the rebase window the
    /// `Finding` arm exists to close never opens on this path.
    Call {
        /// The commit the call was refused at.
        head: String,
    },
    /// A mediated call, by a digest of the INPUTS its decision read
    /// (CLOUD-2779), as [`inputs_digest`] computes it.
    ///
    /// `Call { head }` bound the whole commit, so every commit voided every
    /// mediated admission whatever it touched: measured on #1276, one protected
    /// path's admission minted and spent at two HEADs an unrelated commit apart.
    /// What `path write refused` decides over is the PATH: whether it is
    /// protected, which the epoch binds, and what it holds, which this binds as
    /// the path's committed blob or its absence. A commit that leaves that blob
    /// alone leaves the admission bound; the commit that changes it voids it.
    ///
    /// The COMMITTED blob, never the working tree's: the admitted write is the
    /// thing that changes the working copy, so an anchor over it would void the
    /// admission on its own first use and refuse the second Edit of one change.
    ///
    /// A rule with no declared input reader keeps `Call { head }` — the narrower
    /// binding is earned per rule by naming what its decision reads, never
    /// assumed (`call_anchor` in `lib.rs` is that table).
    Inputs(String),
}

impl Anchor {
    /// The anchor as one tagged token, which is what the record and the address
    /// carry.
    ///
    /// A tagged string rather than a nested object because the address is a
    /// digest over a canonical rendering: a scalar keeps `canonical` a flat map
    /// of strings, and the tag is what stops a fingerprint and a sha colliding
    /// as the same value.
    #[must_use]
    pub fn token(&self) -> String {
        match self {
            Anchor::Finding(fingerprint) => format!("finding:{fingerprint}"),
            Anchor::Call { head } => format!("call:{head}"),
            Anchor::Inputs(digest) => format!("inputs:{digest}"),
        }
    }

    /// Read a token back, or `None` when it carries no known tag.
    ///
    /// An unknown tag is `None` rather than a lenient fallback: a record whose
    /// anchor this build cannot interpret must not be matched against anything,
    /// which is the fail-closed direction for a suppression.
    #[must_use]
    pub fn parse(token: &str) -> Option<Anchor> {
        if let Some(rest) = token.strip_prefix("finding:") {
            return Some(Anchor::Finding(rest.to_owned()));
        }
        if let Some(rest) = token.strip_prefix("inputs:") {
            return Some(Anchor::Inputs(rest.to_owned()));
        }
        token.strip_prefix("call:").map(|rest| Anchor::Call {
            head: rest.to_owned(),
        })
    }
}

impl From<Anchor> for String {
    fn from(anchor: Anchor) -> String {
        anchor.token()
    }
}

impl TryFrom<String> for Anchor {
    type Error = String;

    /// An unrecognised tag is an error rather than a lenient default, for
    /// [`Anchor::parse`]'s reason: a record this build cannot interpret must not
    /// be matched against anything.
    fn try_from(token: String) -> std::result::Result<Anchor, String> {
        Anchor::parse(&token).ok_or_else(|| {
            format!("`{token}` names no anchor kind; expected `finding:`, `call:` or `inputs:`")
        })
    }
}

/// Everything the address binds, and nothing else.
///
/// Field order here is the struct's; the ADDRESS does not depend on it, because
/// [`canonical`] sorts. That independence is the point — a field reordered during
/// a refactor must not change an address already issued.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Binding {
    /// The rule whose refusal is being overridden.
    pub rule: String,
    /// The declared class (CLOUD-1050) that refusal belongs to. Present in the
    /// binding so an admission minted against one class cannot be presented
    /// against another refusal of the same rule.
    pub verdict: String,
    /// The gate's canonical subject. Each gate owns its own spelling; see
    /// [`crate::admission`]'s consumers.
    pub subject: String,
    /// What the answer was given ABOUT — see [`Anchor`] (CLOUD-1125).
    pub anchor: Anchor,
    /// The config generation. An admission does not survive the policy change
    /// that would have made it unnecessary.
    pub epoch: String,
    /// The declared questions and the answers given, keyed by question id.
    pub answers: BTreeMap<String, String>,
    /// The previous admission for this `(rule, subject)`, or `None` at the head
    /// of a chain.
    pub prev: Option<String>,
    /// Who articulated it — the git identity, never a model identity
    /// (`rules/commits.md`).
    pub author: String,
}

/// One override record, as the store holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// The in-toto statement type, shared with [`crate::receipt`].
    #[serde(rename = "_type")]
    pub statement_type: String,
    /// The predicate type, always [`PREDICATE_TYPE`].
    #[serde(rename = "predicateType")]
    pub predicate_type: String,
    /// The content address: the record's key, its capability and its audit
    /// reference, which is what keeps the token and its record from drifting.
    pub admission: String,
    /// What the address binds.
    pub binding: Binding,
    /// Issued or spent.
    pub state: State,
}

impl Record {
    /// Build an issued record for `binding`.
    #[must_use]
    pub fn issue(binding: Binding) -> Record {
        Record {
            statement_type: crate::receipt::STATEMENT_TYPE.to_owned(),
            predicate_type: PREDICATE_TYPE.to_owned(),
            admission: address(&binding),
            binding,
            state: State::Issued,
        }
    }

    /// Whether the record still recomputes to its own address.
    ///
    /// This is the self-verification clause: answers edited after issuance no
    /// longer hash to the key they are filed under, so the tamper is a property
    /// of the pair rather than something a reviewer has to notice.
    #[must_use]
    pub fn recomputes(&self) -> bool {
        address(&self.binding) == self.admission
    }
}

/// Why a presented admission was refused.
///
/// Every variant is a **pointer-shaped** answer: which clause failed, never the
/// reasoning, which lives in the record and is the author's own words rather than
/// repository content (rule 4's deliberate inversion, stated on the row).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// No record at that address.
    Unknown,
    /// The record does not hash to its own key: edited after issuance.
    Tampered,
    /// Already consumed.
    Spent,
    /// Bound to a different `(rule, verdict, subject, anchor, epoch)`.
    Unbound,
    /// The `prev` chain does not terminate — it cycles, or a link is missing.
    ChainBroken,
}

impl Refused {
    /// The stable lowercase token (§6).
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Refused::Unknown => "unknown",
            Refused::Tampered => "tampered",
            Refused::Spent => "spent",
            Refused::Unbound => "unbound",
            Refused::ChainBroken => "chain-broken",
        }
    }
}

/// The content address of a binding.
///
/// SHA-256 over [`PROTOCOL`] followed by the canonical serialization. Lowercase
/// hex, so the value is a filename on every platform and is safe to quote
/// anywhere.
#[must_use]
pub fn address(binding: &Binding) -> String {
    sha256_hex(PROTOCOL, &canonical(binding))
}

/// SHA-256 over `label` then `body`, as lowercase hex.
fn sha256_hex(label: &str, body: &str) -> String {
    use sha2::{Digest as _, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(label.as_bytes());
    hasher.update(body.as_bytes());
    // Hex by hand rather than `{:x}`: the pinned `sha2` returns a `GenericArray`,
    // which does not implement `LowerHex`. Same fold `contract::snapshot_path`
    // uses, and one buffer rather than a `format!` per byte.
    hasher
        .finalize()
        .iter()
        .fold(String::with_capacity(64), |mut hex, byte| {
            use std::fmt::Write as _;
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

/// The label inside an [`Anchor::Inputs`] digest, apart from [`PROTOCOL`] so an
/// inputs digest and an admission address can never be the same bytes hashed.
pub const INPUTS_PROTOCOL: &str = "batten-admission-inputs-v1";

/// The digest of what a mediated decision read (CLOUD-2779): each input by name,
/// with its object id, or `None` where it is absent.
///
/// Canonical for the same reason [`canonical`] is: a JSON object of sorted
/// string keys, absence spelled `null` so a missing path and one named `""` are
/// different facts.
#[must_use]
pub fn inputs_digest(inputs: &[(&str, Option<&str>)]) -> String {
    let sorted: BTreeMap<&str, Option<&str>> = inputs.iter().copied().collect();
    let members: Vec<String> = sorted
        .iter()
        .map(|(name, id)| member(name, &id.map_or_else(|| "null".to_owned(), string)))
        .collect();
    sha256_hex(INPUTS_PROTOCOL, &format!("{{{}}}", members.join(",")))
}

/// The path a mediated subject names: its first word, before the program it was
/// refused under (`batten.toml Edit`, `batten.toml,Edit`, or the bare path).
#[must_use]
pub fn subject_path(subject: &str) -> &str {
    subject
        .split(|c: char| c.is_whitespace() || c == ',')
        .next()
        .unwrap_or_default()
}

/// The canonical serialization of a binding — RFC 8785 (JCS), over the subset
/// this object can contain.
///
/// # The subset is a bound, stated rather than left for a reader to discover
///
/// A [`Binding`] holds strings, string maps, and one nullable string. It holds no
/// numbers and no booleans, which matters because **number formatting is the hard
/// half of JCS** — the ECMAScript `Number::toString` shortest-round-trip rule —
/// and implementing it for fields that cannot occur would be code no test could
/// discriminate. So this canonicalizes the subset and refuses to pretend
/// otherwise; a future field carrying a number needs the number rule written and
/// tested, and `a_binding_carries_no_numeric_field` is what makes that a compile
/// failure rather than a silent wrong address.
///
/// What it does implement is the whole of the rest: object keys sorted by their
/// UTF-16 code units, no insignificant whitespace, and the JSON string escaping
/// JCS pins — the two-character forms where they exist, `\u00XX` for the rest of
/// the control range, and the literal character everywhere else.
#[must_use]
pub fn canonical(binding: &Binding) -> String {
    let mut out = String::from("{");
    out.push_str(&member("anchor", &string(&binding.anchor.token())));
    out.push(',');
    // Sorted by key, spelled out rather than derived from the struct's field
    // order: the address must not move when a field is reordered.
    out.push_str(&member("answers", &object(&binding.answers)));
    out.push(',');
    out.push_str(&member("author", &string(&binding.author)));
    out.push(',');
    out.push_str(&member("epoch", &string(&binding.epoch)));
    out.push(',');
    out.push_str(&member(
        "prev",
        &binding.prev.as_deref().map_or_else(
            // JSON `null`, never the empty string: a chain head and a chain link
            // whose predecessor is named `""` are different facts, and spelling
            // them alike would let one be presented as the other.
            || "null".to_owned(),
            string,
        ),
    ));
    out.push(',');
    out.push_str(&member("rule", &string(&binding.rule)));
    out.push(',');
    out.push_str(&member("subject", &string(&binding.subject)));
    out.push(',');
    out.push_str(&member("verdict", &string(&binding.verdict)));
    out.push('}');
    out
}

/// One canonical object member: `"key":value`.
fn member(key: &str, value: &str) -> String {
    format!("{}:{value}", string(key))
}

/// A canonical object over a sorted string map.
///
/// [`BTreeMap`] already orders by `Ord` on `String`, which is byte order over
/// UTF-8. That agrees with JCS's UTF-16 code-unit order for every code point
/// below U+10000 and disagrees above it (a supplementary character sorts before
/// U+E000..U+FFFF in UTF-16 and after in UTF-8). Question ids are the keys here
/// and they come from `[[verdict]]`'s `override.precondition`, which
/// `verdict::validate` holds to ASCII — so the disagreement is unreachable, and
/// `question_ids_are_ascii` is the assertion that keeps it so.
fn object(map: &BTreeMap<String, String>) -> String {
    let members: Vec<String> = map
        .iter()
        .map(|(key, value)| member(key, &string(value)))
        .collect();
    format!("{{{}}}", members.join(","))
}

/// A canonical JSON string, escaped as JCS pins it.
fn string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            // The rest of the C0 range has no two-character form, so it takes
            // the lowercase four-digit escape. Everything else — including every
            // non-ASCII character — is emitted literally, which is what makes the
            // output the shortest valid encoding JCS asks for.
            c if (c as u32) < 0x20 => {
                use std::fmt::Write as _;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The commit-message spelling of a record: where the articulation goes to
/// survive the store (CLOUD-1278).
///
/// # The store is the wrong and only home the scheme shipped with
///
/// `store_dir` resolves under the OS data directory, so a record lives exactly as
/// long as the machine that minted it. In this repository that is a container the
/// platform reclaims, which means the reasoning an override cost — the entire
/// diagnostic point, in this module's own words — was unreadable by anyone but the
/// session that wrote it, and unreadable by that session too once it ended. There
/// was not even a read verb: `override` offered `request` and `spend` and nothing
/// that could show a record back.
///
/// A commit message is the one destination that is durable by construction,
/// travels with the change it justifies, needs no network to read, and is already
/// in front of every reviewer and review bot per-commit. A pull request body is
/// worse on all three of the counts that matter here: it is mutable after the
/// fact, it is one blob for N commits so the per-write binding is lost, and
/// writing it is `land.sh`'s job — authored shell frozen by `shell edit refused`.
///
/// # The block, and why it is verifiable with the store deleted
///
/// ```text
/// Admits: <address>
/// Admits-rule: protected-mutation
/// Admits-verdict: path write refused
/// Admits-subject: rules/toolchain.md
/// Admits-anchor: finding:<fingerprint> | call:<sha>
/// Admits-epoch: <generation>
/// Admits-author: <git identity>
/// Admits-prev: -
/// Admits-answer-precondition: <the author's own words>
/// Admits-answer-lost: <...>
/// Admits-answer-rejected-route: <...>
/// ```
///
/// EVERY BINDING FIELD IS THERE, which is what makes the block self-verifying
/// rather than a reference: [`address`] over the parsed binding must equal the
/// address the block names, so editing the reasoning after the fact breaks the
/// pairing and no store access is needed to notice. A block carrying only the
/// address would be a pointer into a store that has already been reclaimed — the
/// exact failure this exists to end.
///
/// # One long line per answer, and no folding
///
/// A folded continuation has to be unfolded to hash, and unfolding is lossy the
/// moment an answer contains a run of spaces or the emitter breaks where the
/// author did not. That lossiness would show up as an address that does not
/// recompute over text nobody edited, which is a false tamper report — strictly
/// worse than a long line. Git does not wrap a message body, `commit-lint` here
/// judges the SUBJECT, and prettier never sees a commit message, so nothing in the
/// pipeline shortens these lines. [`request`]'s own refusal of a newline in an
/// answer is the other half: it keeps one answer to one line by construction.
///
/// [`request`]: crate::admission::issue
pub const BLOCK_PREFIX: &str = "Admits";

/// The token a `None` `prev` is written as, so an empty value and "no previous
/// link" are not the same spelling.
///
/// A bare `Admits-prev:` would round-trip to `Some("")`, an address that can never
/// resolve, and the block would then fail to recompute for a reason having nothing
/// to do with what the author wrote.
pub const NO_PREV: &str = "-";

/// A record as it appears in a commit message, before it has been checked.
///
/// Carries the address AS WRITTEN rather than as recomputed, because the whole
/// question this type exists to answer is whether those two agree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Articulation {
    /// The address the block claims.
    pub claimed: String,
    /// The binding the block spells out.
    pub binding: Binding,
}

impl Articulation {
    /// Whether the block's own fields hash to the address it claims.
    ///
    /// The offline half of [`Record::recomputes`]: same predicate, no store.
    #[must_use]
    pub fn recomputes(&self) -> bool {
        address(&self.binding) == self.claimed
    }
}

/// Render `record` as the commit-message block above.
///
/// Field order is fixed here and irrelevant to the address ([`canonical`] sorts),
/// so a reader gets a stable shape and a re-ordered block still verifies.
#[must_use]
pub fn block(record: &Record) -> String {
    // `fmt::Write`, aliased away: this module already imports `io::Write` for the
    // store's own file writes, and the two traits share a method name.
    use std::fmt::Write as _;

    let binding = &record.binding;
    let anchor_token = binding.anchor.token();
    let mut out = format!("{BLOCK_PREFIX}: {}\n", record.admission);
    for (key, value) in [
        ("rule", binding.rule.as_str()),
        ("verdict", binding.verdict.as_str()),
        ("subject", binding.subject.as_str()),
        ("anchor", anchor_token.as_str()),
        ("epoch", binding.epoch.as_str()),
        ("author", binding.author.as_str()),
        ("prev", binding.prev.as_deref().unwrap_or(NO_PREV)),
    ] {
        // Infallible on a String sink; the `_ =` is what says so.
        _ = writeln!(out, "{BLOCK_PREFIX}-{key}: {value}");
    }
    for (id, answer) in &binding.answers {
        _ = writeln!(out, "{BLOCK_PREFIX}-answer-{id}: {answer}");
    }
    out
}

/// Every block `message` carries, in the order they appear.
///
/// A block opens at an `Admits:` line and takes every `Admits-*` line that follows
/// it until the next opener. Anything else is ignored, so the block sits at the end
/// of an ordinary message without the prose above it having to be escaped or
/// fenced.
///
/// A block missing a required field yields nothing for that opener rather than a
/// partially-filled binding: a binding assembled from defaults would hash to an
/// address the author never articulated, and the caller would report a tamper where
/// the truth is an incomplete block.
#[must_use]
pub fn blocks(message: &str) -> Vec<Articulation> {
    let mut found = Vec::new();
    let mut open: Option<(String, BTreeMap<String, String>)> = None;
    for line in message.lines() {
        if let Some(address) = field(line, BLOCK_PREFIX) {
            if let Some((claimed, fields)) = open.take() {
                found.extend(assemble(&claimed, &fields));
            }
            open = Some((address, BTreeMap::new()));
            continue;
        }
        let Some((_, fields)) = open.as_mut() else {
            continue;
        };
        let Some(rest) = line
            .strip_prefix(BLOCK_PREFIX)
            .and_then(|rest| rest.strip_prefix('-'))
        else {
            continue;
        };
        if let Some((key, value)) = rest.split_once(':') {
            fields.insert(key.to_owned(), value.trim_start().to_owned());
        }
    }
    if let Some((claimed, fields)) = open {
        found.extend(assemble(&claimed, &fields));
    }
    found
}

/// One `<prefix>: <value>` line's value, or `None` when the line is something
/// else.
fn field(line: &str, prefix: &str) -> Option<String> {
    let rest = line.strip_prefix(prefix)?.strip_prefix(':')?;
    Some(rest.trim_start().to_owned())
}

/// A binding from a block's collected fields, or `None` when one is missing.
fn assemble(claimed: &str, fields: &BTreeMap<String, String>) -> Option<Articulation> {
    let take = |key: &str| fields.get(key).cloned();
    let answers: BTreeMap<String, String> = fields
        .iter()
        .filter_map(|(key, value)| Some((key.strip_prefix("answer-")?.to_owned(), value.clone())))
        .collect();
    if answers.is_empty() {
        return None;
    }
    let prev = take("prev")?;
    Some(Articulation {
        claimed: claimed.to_owned(),
        binding: Binding {
            rule: take("rule")?,
            verdict: take("verdict")?,
            subject: take("subject")?,
            anchor: Anchor::parse(&take("anchor")?)?,
            epoch: take("epoch")?,
            answers,
            prev: (prev != NO_PREV).then_some(prev),
            author: take("author")?,
        },
    })
}

/// The directory the override store lives in.
///
/// The canonical out-of-tree receipt store, beside [`crate::receipt`]'s own
/// records. `$GIT_DIR/batten-receipts/` is never an authority here — it is the
/// grandfathered compatibility path the retired shell adapters wrote to, and this
/// module does not read it.
///
/// # Errors
///
/// Returns an error when the state root cannot be resolved.
pub fn store_dir(env: &batten_ambient::host::HostEnv, repo_root: &Path) -> Result<PathBuf> {
    // CANONICALIZE FIRST, for the reason `secrets::resolve_scanner` records: the
    // anchor is a RELATIVE path (`.`) whenever the config sits in the cwd, and
    // the state directory is keyed by the repository's own directory name, which
    // `state::derive_repo_name` cannot read off `.`. Measured as a hard failure
    // — "cannot derive a repository name from ." — the first time
    // `override request` ran, because that verb anchors at `.` like every other.
    let anchored = repo_root
        .canonicalize()
        .with_context(|| format!("resolve the repository root at {}", repo_root.display()))?;
    Ok(
        crate::state::repo_state_dir_in(env, &crate::git::state_checkout(env, &anchored))?
            .join("receipts")
            .join("overrides"),
    )
}

/// Where one admission's record lives.
///
/// # Errors
///
/// Returns an error when the store directory cannot be resolved.
pub fn record_path(
    env: &batten_ambient::host::HostEnv,
    repo_root: &Path,
    admission: &str,
) -> Result<PathBuf> {
    Ok(store_dir(env, repo_root)?.join(format!("{admission}.json")))
}

/// The lock file guarding the store's state transitions.
fn lock_path(dir: &Path) -> PathBuf {
    dir.join(".lock")
}

/// Take the store's advisory lock for the duration of the returned handle.
///
/// **The std `File` lock, for the reason `rules/rust.md` records for the capture lock
/// and no other**: an OS advisory lock is released by the kernel when its holder
/// dies, so a process `SIGKILL`ed mid-write leaves the next reader a defined
/// prefix rather than a lock nobody can release. No in-process primitive offers
/// that, and the argument never depended on the dependency count.
///
/// # Errors
///
/// Returns an error when the store cannot be created or the lock cannot be taken.
fn lock(dir: &Path) -> Result<batten_ambient::lock_wait::Held> {
    std::fs::create_dir_all(dir)
        .with_context(|| format!("create the override store at {}", dir.display()))?;
    let path = lock_path(dir);
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .with_context(|| format!("open the override store lock in {}", dir.display()))?;
    // IT WAITS, not `try_lock`, and that is the difference from
    // [`crate::capture`]'s use of the same primitive. A capture that cannot take
    // the lock drops the write and says so, because a missed capture is a missing
    // record; a consume that cannot take the lock must WAIT, because the whole
    // claim is that exactly one concurrent consumer wins — and a `WouldBlock`
    // treated as a refusal would make the loser's verdict depend on scheduling.
    // The wait is on the holder's release ([`batten_ambient::lock_wait`]), never a
    // blocking `flock` (CLOUD-2789), and a store this thread already holds is
    // an error rather than a wait on itself.
    match batten_ambient::lock_wait::acquire(
        file,
        &path,
        batten_ambient::lock_wait::Mode::Exclusive,
        None,
    )
    .with_context(|| format!("lock the override store in {}", dir.display()))?
    {
        batten_ambient::lock_wait::Taken::Held(held) => Ok(held),
        batten_ambient::lock_wait::Taken::Stopped | batten_ambient::lock_wait::Taken::Reentrant => {
            Err(anyhow::anyhow!(
                "the override store in {} is already locked by this thread",
                dir.display()
            ))
        }
    }
}

/// Read one record, or `None` when there is none at that address or it will not
/// parse.
///
/// Fail-closed on an unreadable record, the same posture [`crate::receipt`] takes:
/// a record that cannot be read is never an authorization.
#[must_use]
pub fn load(
    env: &batten_ambient::host::HostEnv,
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    repo_root: &Path,
    admission: &str,
) -> Option<Record> {
    let path = record_path(env, repo_root, admission).ok()?;
    // THE FILE, ELSE THE SPENT ROW (CLOUD-1544): a record spent in another
    // container arrives as a unit-store row, and reads spent here.
    let bytes = files
        .open(&path)
        .and_then(crate::fsio::stream::whole_bytes_of)
        .ok()
        .or_else(|| {
            crate::record::open_units(stores, repo_root)?
                .get(
                    batten_facts::unit_store::OVERRIDE,
                    format!("{admission}.json").as_bytes(),
                )
                .ok()
                .flatten()
        })?;
    let record: Record = batten_facts::json::from_slice(&bytes).ok()?;
    (record.predicate_type == PREDICATE_TYPE).then_some(record)
}

/// When the admission at `admission` was issued, in seconds since the Unix
/// epoch, or `None` where no record is stored (CLOUD-2926).
///
/// The record file's modification time: `request` writes it once, and nothing
/// rewrites an issued record but its spend, which reads this first. The store
/// lives in the state directory, outside the repository.
#[must_use]
pub fn issued_at(
    env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    repo_root: &Path,
    admission: &str,
) -> Option<u64> {
    let path = record_path(env, repo_root, admission).ok()?;
    // The seam's change identity carries the modification time.
    files.identity(&path).map(|(_, since)| since.as_secs())
}

/// The rules whose refusal names an OWNER-ONLY route (CLOUD-2926): the agent's
/// own articulation records the reasoning and never authorizes the spend.
/// `protected-mutation` guards the rules an agent is judged by; `issue edit
/// dropped` guards an owner ruling recorded in a row (CLOUD-2966), whose
/// reversal is the owner's alone.
pub const OWNER_ONLY: &[&str] = &["protected-mutation", "issue edit dropped"];

/// Write `record` to the store, atomically.
///
/// One temp file and one rename, so a reader never sees a partial record. The
/// caller holds the lock.
fn store(
    env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    repo_root: &Path,
    record: &Record,
) -> Result<()> {
    let path = record_path(env, repo_root, &record.admission)?;
    let dir = path
        .parent()
        .context("the override record path has a parent")?;
    files
        .create_dir_all(dir)
        .with_context(|| format!("create the override store at {}", dir.display()))?;
    let bytes =
        batten_facts::json::to_vec_pretty(record).context("serialize the override record")?;
    files
        .replace(&path, &bytes)
        .with_context(|| format!("install {}", path.display()))
}

/// Issue an admission for `binding`, returning its address.
///
/// **Idempotent on the binding.** The same articulation yields the same address,
/// so a repeated request is one record rather than one per attempt — and an
/// address already spent stays spent, which is what makes re-articulation forced
/// by construction rather than by a counter.
///
/// # Errors
///
/// Returns an error when the store cannot be locked or written.
pub fn issue(
    env: &batten_ambient::host::HostEnv,
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    repo_root: &Path,
    binding: Binding,
) -> Result<String> {
    let dir = store_dir(env, repo_root)?;
    let _guard = lock(&dir)?;
    let record = Record::issue(binding);
    if load(env, stores, files, repo_root, &record.admission).is_some() {
        // Already articulated in exactly these words. Do not rewrite it — that
        // would reset a spent record to issued, which is the replay this scheme
        // exists to make impossible.
        return Ok(record.admission);
    }
    let admission = record.admission.clone();
    store(env, files, repo_root, &record)?;
    Ok(admission)
}

/// Consume `admission` against the situation `expected` describes.
///
/// The whole transition happens under one lock: read, check, write. Exactly one
/// concurrent consumer wins the compare-and-set; every other reads
/// [`Refused::Spent`] and is a policy refusal, never an internal error.
///
/// `expected` carries only the five binding fields — the answers, `prev` and
/// `author` are the record's, and a caller that had to reproduce them would be
/// recomputing the address rather than presenting it.
///
/// # Errors
///
/// Returns an error only for a store failure — an unlockable directory, an
/// unwritable record. A refusal is `Ok(Err(..))`-shaped through [`Refused`]
/// because a rejected capability is a verdict about the request, not a fault.
pub fn consume(
    env: &batten_ambient::host::HostEnv,
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    repo_root: &Path,
    admission: &str,
    expected: &Situation<'_>,
) -> Result<Result<Record, Refused>> {
    let dir = store_dir(env, repo_root)?;
    let _guard = lock(&dir)?;
    let Some(record) = load(env, stores, files, repo_root, admission) else {
        return Ok(Err(Refused::Unknown));
    };
    if !record.recomputes() {
        return Ok(Err(Refused::Tampered));
    }
    if !expected.matches(&record.binding) {
        return Ok(Err(Refused::Unbound));
    }
    if record.state == State::Spent {
        return Ok(Err(Refused::Spent));
    }
    if !chain_terminates(env, stores, files, repo_root, &record) {
        return Ok(Err(Refused::ChainBroken));
    }
    let spent = Record {
        state: State::Spent,
        ..record.clone()
    };
    store(env, files, repo_root, &spent)?;
    // THE SPEND IS A ROW TOO (CLOUD-1544), published as every unit row is,
    // so the next container reads it spent. No store (not a repository)
    // keeps the file alone.
    if let Some(units) = crate::record::open_units(stores, repo_root) {
        let bytes =
            batten_facts::json::to_vec_pretty(&spent).context("serialize the override record")?;
        units
            .put(
                batten_facts::unit_store::OVERRIDE,
                format!("{admission}.json").as_bytes(),
                &bytes,
                "-",
            )
            .map_err(|error| {
                anyhow::anyhow!("override: the unit store refused the spend: {error}")
            })?;
    }
    Ok(Ok(spent))
}

/// The subject a caller typed, in the spelling an admission binds (CLOUD-1997).
///
/// [`crate::verdict::bound_subject`] is the one spelling function, and the
/// binding side (`refusal::admission_bindings`) spells what a refusal prints
/// through it too (CLOUD-1826) — so a subject pasted off the line binds as the
/// refusal does. Its `/` exception exists for the tree surface, whose admission
/// is matched against `finding.path` verbatim.
#[must_use]
pub fn subject_as_bound(subject: &str) -> String {
    crate::verdict::bound_subject(subject)
}

/// The five fields a caller can know without holding the record.
#[derive(Debug, Clone, Copy)]
pub struct Situation<'a> {
    /// The rule refusing.
    pub rule: &'a str,
    /// The class it refused under.
    pub verdict: &'a str,
    /// The gate's canonical subject.
    pub subject: &'a str,
    /// The anchor being judged, as [`Anchor::token`] renders it.
    pub anchor: &'a str,
    /// The config generation.
    pub epoch: &'a str,
}

impl Situation<'_> {
    /// Whether a binding is for this situation.
    ///
    /// All five, never a subset: dropping any one of them is what would let an
    /// admission be harvested onto a different subject, a different HEAD, or a
    /// policy generation that has since changed.
    #[must_use]
    pub fn matches(&self, binding: &Binding) -> bool {
        binding.rule == self.rule
            && binding.verdict == self.verdict
            && binding.subject == self.subject
            && binding.anchor.token() == self.anchor
            && binding.epoch == self.epoch
    }
}

/// Whether `record`'s `prev` chain resolves, terminates, and does not cycle.
///
/// The same predicate [`crate::verdict`]'s tombstone successors need, and one
/// implementation serves both shapes: walk, refuse a revisit, refuse a link that
/// does not resolve. A missing link is refused rather than treated as a terminus,
/// because a chain that ends by pointing at nothing is indistinguishable from one
/// somebody deleted the middle of — which is the tamper-evidence `prev` is here to
/// provide.
///
/// **A LINK THE STORE LACKS RESOLVES FROM ITS COMMIT BLOCK** (CLOUD-2904). A
/// spent admission's block is in the commit it justified and "verifiable with
/// the store deleted" ([`blocks`]), so a store that never held a link (pulled
/// from another checkout, or carried before publish carried whole chains) reads
/// it from history, and a block that does not recompute is still a tamper. A
/// link in neither place is refused, as any other missing link: an abandoned
/// head and a deleted middle read the same from here. Publish carries every
/// link a spent record names, so a chain built from now on never needs the
/// abandoned head it would otherwise lose. History is read once, and only when
/// the store misses; a walk that cannot read it refuses.
fn chain_terminates(
    env: &batten_ambient::host::HostEnv,
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    repo_root: &Path,
    record: &Record,
) -> bool {
    let mut seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    seen.insert(record.admission.clone());
    let mut cursor = record.binding.prev.clone();
    let mut history: Option<Option<Vec<Articulation>>> = None;
    while let Some(link) = cursor.clone() {
        if !seen.insert(link.clone()) {
            return false;
        }
        if let Some(previous) = load(env, stores, files, repo_root, &link) {
            // A SPENT LINK IS A TERMINUS (CLOUD-2904): its own spend already
            // walked its chain to an end, so links older than it need not still
            // exist here (an unspent head issued in a reclaimed container never
            // reaches this store). A spent link that no longer recomputes was
            // edited after its spend and refuses as any tamper does.
            if previous.state == State::Spent {
                return previous.recomputes();
            }
            cursor.clone_from(&previous.binding.prev);
            continue;
        }
        let Some(spent) = history.get_or_insert_with(|| {
            crate::git::messages_reachable_from(env, repo_root, "HEAD").map(|log| blocks(&log))
        }) else {
            return false;
        };
        match spent.iter().find(|block| block.claimed == link) {
            Some(block) if block.recomputes() => cursor.clone_from(&block.binding.prev),
            // Tampered, or named by nothing the store or history holds: a chain
            // that ends at nothing reads the same as one with its middle
            // deleted, so neither is a terminus.
            Some(_) | None => return false,
        }
    }
    true
}

/// Every record the store holds that parses, in name order: the one reading the
/// chain head and both `admitted` lookups make. A store that cannot be listed
/// holds none; a file that will not read or parse is not a record.
///
/// # Errors
///
/// Returns an error when the store's path cannot be resolved.
fn stored(
    env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    repo_root: &Path,
) -> Result<Vec<Record>> {
    let dir = store_dir(env, repo_root)?;
    let Ok(names) = files.list(&dir) else {
        return Ok(Vec::new());
    };
    Ok(names
        .into_iter()
        .filter(|name| Path::new(name).extension().is_some_and(|ext| ext == "json"))
        .filter_map(|name| {
            files
                .open(&dir.join(name))
                .and_then(crate::fsio::stream::whole_bytes_of)
                .ok()
        })
        .filter_map(|bytes| batten_facts::json::from_slice::<Record>(&bytes).ok())
        .collect())
}

/// The head of the `(rule, subject)` chain, for a caller about to articulate a
/// new admission.
///
/// Scanning the store rather than holding a head pointer file: the store is
/// small, and a pointer file is a second authority that can disagree with the
/// records it points at. The head is the record nothing else names as `prev`.
///
/// # Errors
///
/// Returns an error when the store cannot be read.
pub fn chain_head(
    env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    repo_root: &Path,
    rule: &str,
    subject: &str,
) -> Result<Option<String>> {
    let records: Vec<Record> = stored(env, files, repo_root)?
        .into_iter()
        .filter(|record| record.binding.rule == rule && record.binding.subject == subject)
        .collect();
    let claimed: std::collections::BTreeSet<String> = records
        .iter()
        .filter_map(|record| record.binding.prev.clone())
        .collect();
    Ok(records
        .into_iter()
        .map(|record| record.admission)
        .find(|admission| !claimed.contains(admission)))
}

/// Whether the store holds any admission record at all.
///
/// [`admitted`] answers `None` for a store with none, so a caller that must
/// first resolve the HEAD and the epoch to ask it can ask this instead and skip
/// both: the same answer, without the work, on every denied call of a session
/// that has never recorded an admission (2026-11-15).
#[must_use]
pub fn holds_any(
    env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    repo_root: &Path,
) -> bool {
    let Ok(dir) = store_dir(env, repo_root) else {
        return false;
    };
    files.list(&dir).is_ok_and(|names| {
        names
            .iter()
            .any(|name| Path::new(name).extension().is_some_and(|ext| ext == "json"))
    })
}

/// The SPENT admission covering one finding, if the store holds it (CLOUD-1120).
///
/// # Why this exists at all
///
/// Issuing and spending an admission changed nothing: `admission::` was reached
/// only by the two `override` verbs, so a record could be minted, bound and
/// consumed while the gate that refused went on refusing. Measured — a `spent`
/// record whose rule, class, subject and HEAD all equalled the refusal's, and
/// four routes on `issue file same` of which none was reachable. A remedy
/// nothing consults is the defect CLOUD-1050 made unspellable one level up.
///
/// # Why the store is scanned rather than the address computed
///
/// [`address`] binds `answers`, `prev` and `author` as well, and a finding knows
/// none of them — that asymmetry is deliberate, since a caller able to compute an
/// address from the refusal alone could mint one without articulating anything.
/// So the join runs the other way: read the records, compare the five terms the
/// refusal DOES name. [`chain_head`] scans for the same reason and this mirrors
/// it rather than growing a second traversal.
///
/// # Only `Spent` admits
///
/// [`State::Issued`] does not, and that is the whole economy: articulating costs
/// thinking, and spending is the act that consumes the articulation. A mint that
/// suppressed on its own would restore the bypass-variable it replaced — hold the
/// name, pay nothing, override forever.
///
/// Returns the admission's address so the caller can report WHICH record admitted
/// the finding. A suppression nobody can trace back to its reasoning is the
/// silent bypass again, wearing a record's clothes.
///
/// # Errors
///
/// Returns an error when the store directory cannot be resolved. An unreadable
/// store, an unparseable record and an absent directory are all "no admission" —
/// a store this cannot read must not be able to ADMIT anything, which is the
/// fail-closed direction for a suppression.
pub fn admitted(
    (env, files): (
        &batten_ambient::host::HostEnv,
        &dyn crate::fsio::files::Files,
    ),
    repo_root: &Path,
    rule: &str,
    verdict: &str,
    subject: &str,
    anchor: &str,
    epoch: &str,
) -> Result<Option<String>> {
    for record in stored(env, files, repo_root)? {
        if record.state != State::Spent {
            continue;
        }
        let binding = &record.binding;
        // ALL FIVE, and each one is a different way the admission could be the
        // wrong one: another gate, another class of the same gate, another file,
        // a tree that has moved, or a policy that has changed underneath it.
        if binding.rule == rule
            && binding.verdict == verdict
            && binding.subject == subject
            && binding.anchor.token() == anchor
            && binding.epoch == epoch
        {
            return Ok(Some(record.admission));
        }
    }
    Ok(None)
}

/// The admission a commit MESSAGE carries for this situation, or `None`.
///
/// The offline half of [`admitted`] (CLOUD-1674). A spent record lives in
/// [`store_dir`] on the host that spent it and nowhere else, so a gate that also
/// runs on a runner read exit `0` locally and raised the same finding in CI on
/// the same commit — the override was spent and suppressed only where nobody
/// needed it to. The block [`block`] renders into the commit message was already
/// self-verifying by address, for exactly this reason (see the module's
/// "verifiable with the store deleted"), and nothing on the tree surface read it.
///
/// # What admits, and what does not
///
/// A block admits only when its address RECOMPUTES over its own fields
/// ([`Articulation::recomputes`]) and its five binding terms equal the
/// situation's — the same five [`admitted`] compares, for the same five
/// reasons. A block whose answers were edited after the spend no longer hashes to
/// the address it claims and admits nothing; that is the tamper check the store
/// arm gets for free by owning its records, paid here by recomputation.
///
/// `message` is HEAD's and only HEAD's, by the caller's choice rather than this
/// function's: an admission rides the commit that carries the admitted change,
/// and `land` replays exactly that commit. A walk over a range would let an old
/// block admit a later finding that happens to share its fingerprint.
///
/// No `State` check, because a block exists only once [`consume`] has run —
/// [`block`] is what `override spend` prints — and a block forged from an
/// ISSUED record still binds the same terms, which is the economy [`admitted`]
/// enforces with `State::Spent`. That gap is closed one field over: the address
/// binds `answers`, so a block with no articulation cannot recompute at all.
/// A spent admission for `rule`/`verdict` over a subject that NAMES `path` —
/// its first word, before the program it was refused under — in this
/// situation (step 14).
///
/// The post-call protected-write comparison knows the path that changed and
/// not the program that changed it: the program is what escaped the pre-call
/// gate. So the subject's path half is what binds, and the other four fields
/// bind exactly as [`admitted`]'s do.
///
/// # Errors
///
/// Propagates only a store-resolution failure, as [`admitted`] does.
pub fn admitted_path(
    (env, files): (
        &batten_ambient::host::HostEnv,
        &dyn crate::fsio::files::Files,
    ),
    repo_root: &Path,
    rule: &str,
    verdict: &str,
    path: &str,
    anchor: &str,
    epoch: &str,
) -> Result<Option<String>> {
    for record in stored(env, files, repo_root)? {
        let binding = &record.binding;
        let named = subject_path(&binding.subject) == path;
        if record.state == State::Spent
            && named
            && binding.rule == rule
            && binding.verdict == verdict
            && binding.anchor.token() == anchor
            && binding.epoch == epoch
        {
            return Ok(Some(record.admission));
        }
    }
    Ok(None)
}

#[must_use]
pub fn admitted_by_block(
    message: &str,
    rule: &str,
    verdict: &str,
    subject: &str,
    anchor: &str,
    epoch: &str,
) -> Option<String> {
    blocks(message).into_iter().find_map(|articulation| {
        // TAMPER FIRST. A block that does not recompute is not evidence of
        // anything, whatever its fields say.
        if !articulation.recomputes() {
            return None;
        }
        let binding = &articulation.binding;
        (binding.rule == rule
            && binding.verdict == verdict
            && binding.subject == subject
            && binding.anchor.token() == anchor
            && binding.epoch == epoch)
            .then_some(articulation.claimed)
    })
}

/// One question the requester must answer.
///
/// **Falsifiable to the writer, or a fluent agent performs the ritual and
/// proceeds.** These three are the ones that would have stopped the measured
/// instance, and each is answerable only by engaging with something specific:
/// the class's own declared precondition, the cost of not overriding, and the
/// routes the class already offered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    /// The answer key. Stable, ASCII, and part of what the address binds.
    pub id: &'static str,
    /// What to answer, rendered against the class.
    pub prompt: String,
}

/// The question that quotes the class's own declared precondition.
const PRECONDITION: &str = "precondition";
/// The question that prices not overriding.
const LOST: &str = "lost";
/// The question that re-presents the declined routes.
const REJECTED_ROUTE: &str = "rejected-route";

/// The questions a class's override route generates, or `None` when the class
/// declares no override route at all.
///
/// **A class declaring no override route simply cannot be overridden, and that is
/// the right default.** `verdict::validate` already refuses a class whose ONLY
/// route is an override, so the two directions compose: a class either offers a
/// real way out and may additionally be overridden, or it offers a real way out
/// and may not.
///
/// The third question is where re-presenting the declined routes happens — the
/// last cheap moment, and the one that catches the reader who never received
/// route 1. That is not decoration: CLOUD-1050's defect B was measured as exactly
/// this, an agent reaching for the override because the correct route was a
/// clause the caller's paraphrase had dropped.
#[must_use]
pub fn questions_for(entry: &crate::config_model::DeclaredVerdict) -> Option<Vec<Question>> {
    let precondition = entry.routes.iter().find_map(|route| {
        (route.kind == crate::preset_catalog::RouteKind::Override)
            .then_some(route.precondition.as_deref())
            .flatten()
    })?;
    let declined: Vec<&str> = entry
        .routes
        .iter()
        .filter(|route| route.kind != crate::preset_catalog::RouteKind::Override)
        .map(|route| route.id.as_str())
        .collect();
    Some(vec![
        Question {
            id: PRECONDITION,
            prompt: format!(
                "{} declares: \"{precondition}\". State that precondition and the fact \
                 satisfying it here.",
                entry.id
            ),
        },
        Question {
            id: LOST,
            prompt: "Name what is lost if you do not override.".to_owned(),
        },
        Question {
            id: REJECTED_ROUTE,
            prompt: format!(
                "This class declares {}. Name the one you rejected and why it does not \
                 apply.",
                declined.join(" ")
            ),
        },
    ])
}

/// Which declared questions `answers` leaves unanswered.
///
/// **The gate never adjudicates the reason** (non-negotiable rule 3): the
/// predicate is presence and well-formedness, never quality. An answer is
/// well-formed when it is not blank — anything stronger is a gated-model verdict, and a
/// gate containing one would be worse than today's password.
#[must_use]
pub fn unanswered<'a>(
    questions: &'a [Question],
    answers: &BTreeMap<String, String>,
) -> Vec<&'a str> {
    questions
        .iter()
        .filter(|question| {
            answers
                .get(question.id)
                .is_none_or(|answer| answer.trim().is_empty())
        })
        .map(|question| question.id)
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    /// Fails by: a gate's appended tool or surface read as part of the path,
    /// so the owner's answer naming the path never matches (CLOUD-2926); or
    /// `protected-mutation` dropped from the owner-only set.
    #[test]
    fn a_subjects_path_is_its_first_word() {
        assert_eq!(
            subject_path(".batten/asked.jsonl shell"),
            ".batten/asked.jsonl"
        );
        assert_eq!(subject_path("policy/x.rego Write"), "policy/x.rego");
        assert!(OWNER_ONLY.contains(&"protected-mutation"));
        assert!(OWNER_ONLY.contains(&"issue edit dropped"));
    }
    #[cfg(test)]
    fn binding() -> Binding {
        Binding {
            rule: "prose-only".to_owned(),
            verdict: "diff ship early".to_owned(),
            subject: "a.rs,b.rs".to_owned(),
            anchor: Anchor::Call {
                head: "0123456789abcdef".to_owned(),
            },
            epoch: "epoch-1".to_owned(),
            answers: BTreeMap::from([
                (
                    "precondition".to_owned(),
                    "the prose is the deliverable".to_owned(),
                ),
                (
                    "lost".to_owned(),
                    "the release notes miss the window".to_owned(),
                ),
            ]),
            prev: None,
            author: "alec@button.is".to_owned(),
        }
    }

    /// Fails by: a spent admission answering a protected write it does not
    /// bind on any one of its five terms — another rule, verdict, path,
    /// call or policy epoch — or an issued one answering at all.
    #[test]
    fn a_path_admission_binds_every_term() {
        let scratch = crate::scratch::scratch("admission-admitted-path");
        crate::testing::contain_state(&scratch.join("data"));
        let root = scratch.join("repo");
        // The repository directory anchors the store's address (`store_dir`
        // canonicalizes it); the store itself is the case's own, in memory (AU31).
        std::fs::create_dir_all(&root).unwrap();
        let files = crate::fsio::files::Memory::new();
        let spent = |binding: Binding| Record {
            state: State::Spent,
            ..Record::issue(binding)
        };
        let bound = binding();
        let anchor = bound.anchor.token();
        store(
            &batten_ambient::host::current().unwrap_or_default(),
            &files,
            &root,
            &spent(bound.clone()),
        )
        .unwrap();
        store(
            &batten_ambient::host::current().unwrap_or_default(),
            &files,
            &root,
            &Record::issue(Binding {
                subject: "c.rs".to_owned(),
                ..bound.clone()
            }),
        )
        .unwrap();
        let ask = |rule: &str, verdict: &str, path: &str, anchor: &str, epoch: &str| {
            admitted_path(
                (&batten_ambient::host::current().unwrap_or_default(), &files),
                &root,
                rule,
                verdict,
                path,
                anchor,
                epoch,
            )
            .unwrap()
        };
        let (rule, verdict, epoch) = (bound.rule.as_str(), bound.verdict.as_str(), "epoch-1");
        assert!(
            ask(rule, verdict, "a.rs", &anchor, epoch).is_some(),
            "the premise"
        );
        assert_eq!(
            admitted_path(
                (
                    &batten_ambient::host::current().unwrap_or_default(),
                    &crate::fsio::files::Disk
                ),
                &root,
                rule,
                verdict,
                "a.rs",
                &anchor,
                epoch
            )
            .unwrap(),
            None,
            "the record went to the run's filesystem, not the disk"
        );
        assert_eq!(
            ask(rule, verdict, "b.rs", &anchor, epoch),
            None,
            "not its first path"
        );
        assert_eq!(
            ask(rule, verdict, "c.rs", &anchor, epoch),
            None,
            "issued, not spent"
        );
        assert_eq!(ask("other", verdict, "a.rs", &anchor, epoch), None, "rule");
        assert_eq!(ask(rule, "other", "a.rs", &anchor, epoch), None, "verdict");
        assert_eq!(
            ask(rule, verdict, "a.rs", "call:other", epoch),
            None,
            "anchor"
        );
        assert_eq!(
            ask(rule, verdict, "a.rs", &anchor, "epoch-2"),
            None,
            "epoch"
        );
    }

    /// THE OVERRIDE STORE IS UNDER THE RUN'S STATE ROOT (26 Dec, CLOUD-2904).
    ///
    /// Fails by: `store_dir` placing the store under the process's state root
    /// instead of the environment it is handed — a run stating its own data
    /// home then reads another run's admissions.
    #[test]
    fn the_override_store_is_under_the_runs_state_root() {
        let repo = crate::scratch::scratch("admission-store-state-root");
        crate::gitwrite::init_on_main(&repo).unwrap();
        let run = batten_ambient::host::HostEnv::default()
            .sealed()
            .set("XDG_DATA_HOME", "/run/data");
        let process =
            batten_ambient::host::HostEnv::default().set("XDG_DATA_HOME", "/process/data");
        let store_under = |env: &batten_ambient::host::HostEnv| store_dir(env, &repo);
        let store = batten_ambient::host::with_env(process, || store_under(&run)).unwrap();
        assert!(
            store.starts_with("/run/data"),
            "the store is under the run's state root: {}",
            store.display()
        );
    }

    /// Fails by: a store with a record read as empty — every admission would
    /// then be skipped — or an empty one read as holding one.
    #[test]
    fn holds_any_is_whether_the_store_has_a_record() {
        use crate::fsio::files::Files as _;
        let dir = crate::scratch::scratch("admission-holds-any");
        crate::testing::contain_state(&dir.join("state"));
        let repo = dir.join("repo");
        // The repository directory anchors the store's address (`store_dir`
        // canonicalizes it); the store itself is the case's own, in memory (AU31).
        std::fs::create_dir_all(&repo).unwrap();
        let files = crate::fsio::files::Memory::new();
        assert!(
            !holds_any(
                &batten_ambient::host::current().unwrap_or_default(),
                &files,
                &repo
            ),
            "no store directory"
        );
        let store = store_dir(&batten_ambient::host::current().unwrap_or_default(), &repo).unwrap();
        files.create_dir_all(&store).unwrap();
        files.replace(&store.join(".lock"), b"").unwrap();
        assert!(
            !holds_any(
                &batten_ambient::host::current().unwrap_or_default(),
                &files,
                &repo
            ),
            "a lock is not a record"
        );
        files.replace(&store.join("a.json"), b"{}").unwrap();
        assert!(
            holds_any(
                &batten_ambient::host::current().unwrap_or_default(),
                &files,
                &repo
            ),
            "a record"
        );
        assert!(
            !holds_any(
                &batten_ambient::host::current().unwrap_or_default(),
                &crate::fsio::files::Disk,
                &repo
            ),
            "the record is the run's filesystem's, not the disk's"
        );
    }

    #[test]
    fn the_address_does_not_depend_on_map_insertion_order() {
        // The property that makes the address well-defined at all. Two maps built
        // in opposite orders are the same object, and a concatenation-based
        // scheme would hash them differently.
        let mut reversed = binding();
        reversed.answers = BTreeMap::new();
        reversed.answers.insert(
            "lost".to_owned(),
            "the release notes miss the window".to_owned(),
        );
        reversed.answers.insert(
            "precondition".to_owned(),
            "the prose is the deliverable".to_owned(),
        );
        assert_eq!(address(&binding()), address(&reversed));
    }

    #[test]
    fn a_field_boundary_cannot_be_moved_without_moving_the_address() {
        // THE DEFECT CANONICALIZATION EXISTS TO KILL. Under `a ‖ b` these two
        // bindings hash identically — `"ab" ‖ ""` and `"a" ‖ "b"` are the same
        // byte string — so an admission for one subject would authorize the
        // other. Under JCS the delimiters are in the encoding.
        let mut left = binding();
        left.rule = "ab".to_owned();
        left.verdict = String::new();
        let mut right = binding();
        right.rule = "a".to_owned();
        right.verdict = "b".to_owned();
        assert_ne!(address(&left), address(&right));
    }

    /// A LINK THE STORE LACKS RESOLVES FROM ITS COMMIT BLOCK; a link in neither
    /// place refuses; a block that does not recompute still refuses.
    ///
    /// Fails by: refusing a chain whose spent link lives only in history (every
    /// admission on a subject pulled from another checkout reads chain-broken),
    /// reading a link nothing holds as a terminus (deletion would launder a
    /// history), or accepting a link whose block was edited after the fact.
    #[test]
    fn a_link_the_store_lacks_resolves_from_its_commit_block() {
        let dir = crate::scratch::scratch("admission-chain-history");
        crate::testing::contain_state(&dir.join("state"));
        let repo = dir.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        crate::gitwrite::init_on_main(&repo).unwrap();
        let mut root = Record::issue(binding());
        root.state = State::Spent;
        let mut tampered = Record::issue(Binding {
            subject: "c.rs".to_owned(),
            ..binding()
        });
        tampered
            .binding
            .answers
            .insert("lost".to_owned(), "edited after".to_owned());
        std::fs::write(repo.join("a"), "a").unwrap();
        crate::gitwrite::commit_paths(
            &repo,
            &[String::from("a")],
            &format!("spend\n\n{}\n{}", block(&root), block(&tampered)),
        )
        .unwrap();
        let child = |prev: &str| {
            Record::issue(Binding {
                prev: Some(prev.to_owned()),
                ..binding()
            })
        };
        std::fs::create_dir_all(
            store_dir(&batten_ambient::host::current().unwrap_or_default(), &repo).unwrap(),
        )
        .unwrap();
        assert!(
            chain_terminates(
                &batten_ambient::host::current().unwrap_or_default(),
                &batten_facts::unit_store::OnDisk,
                &crate::fsio::files::Disk,
                &repo,
                &child(&root.admission)
            ),
            "a spent link in history resolves"
        );
        assert!(
            !chain_terminates(
                &batten_ambient::host::current().unwrap_or_default(),
                &batten_facts::unit_store::OnDisk,
                &crate::fsio::files::Disk,
                &repo,
                &child("never-spent-head")
            ),
            "a link in neither the store nor history refuses, as a deleted middle would"
        );
        assert!(
            !chain_terminates(
                &batten_ambient::host::current().unwrap_or_default(),
                &batten_facts::unit_store::OnDisk,
                &crate::fsio::files::Disk,
                &repo,
                &child(&tampered.admission)
            ),
            "a block that does not recompute refuses"
        );
    }

    /// A SPENT LINK IS A TERMINUS: its spend already walked the chain older
    /// than it, so a head lost behind it does not break its children.
    ///
    /// Fails by: refusing every child of a spent link whose unspent head was
    /// issued in a reclaimed container, accepting an issued link whose head is
    /// gone (a deleted middle), or accepting a spent link edited after its spend.
    #[test]
    fn a_spent_link_ends_the_chain_even_when_its_head_is_gone() {
        let dir = crate::scratch::scratch("admission-chain-spent-terminus");
        crate::testing::contain_state(&dir.join("state"));
        let repo = dir.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        let behind = |subject: &str, state: State| {
            let mut record = Record::issue(Binding {
                subject: subject.to_owned(),
                prev: Some("lost-head".to_owned()),
                ..binding()
            });
            record.state = state;
            record
        };
        let spent = behind("spent.rs", State::Spent);
        let issued = behind("issued.rs", State::Issued);
        let mut edited = behind("edited.rs", State::Spent);
        store(
            &batten_ambient::host::current().unwrap_or_default(),
            &crate::fsio::files::Disk,
            &repo,
            &spent,
        )
        .unwrap();
        store(
            &batten_ambient::host::current().unwrap_or_default(),
            &crate::fsio::files::Disk,
            &repo,
            &issued,
        )
        .unwrap();
        edited
            .binding
            .answers
            .insert("lost".to_owned(), "edited after".to_owned());
        store(
            &batten_ambient::host::current().unwrap_or_default(),
            &crate::fsio::files::Disk,
            &repo,
            &edited,
        )
        .unwrap();
        let child = |prev: &str| {
            Record::issue(Binding {
                prev: Some(prev.to_owned()),
                ..binding()
            })
        };
        assert!(
            chain_terminates(
                &batten_ambient::host::current().unwrap_or_default(),
                &batten_facts::unit_store::OnDisk,
                &crate::fsio::files::Disk,
                &repo,
                &child(&spent.admission)
            ),
            "a spent link ends the chain"
        );
        assert!(
            !chain_terminates(
                &batten_ambient::host::current().unwrap_or_default(),
                &batten_facts::unit_store::OnDisk,
                &crate::fsio::files::Disk,
                &repo,
                &child(&issued.admission)
            ),
            "an issued link whose head is gone still refuses"
        );
        assert!(
            !chain_terminates(
                &batten_ambient::host::current().unwrap_or_default(),
                &batten_facts::unit_store::OnDisk,
                &crate::fsio::files::Disk,
                &repo,
                &child(&edited.admission)
            ),
            "a spent link edited after its spend refuses"
        );
    }

    #[test]
    fn a_chain_head_and_a_link_named_empty_are_different_addresses() {
        // `prev: None` serializes as `null` rather than as `""`, so the head of a
        // chain cannot be presented as a link and vice versa.
        let mut named = binding();
        named.prev = Some(String::new());
        assert_ne!(address(&binding()), address(&named));
    }

    #[test]
    fn editing_an_answer_breaks_the_recomputation() {
        // The self-verification clause, which is what makes the corpus evidence
        // rather than a log somebody could rewrite.
        let mut record = Record::issue(binding());
        record
            .binding
            .answers
            .insert("lost".to_owned(), "actually nothing".to_owned());
        assert!(!record.recomputes());
    }

    #[test]
    fn the_canonical_form_escapes_the_control_range_and_nothing_else() {
        // JCS asks for the shortest valid encoding: two-character forms where
        // they exist, `\u00XX` for the rest of C0, and the literal character
        // everywhere else — including every non-ASCII one, which a naive
        // `\u`-everything escaper would expand and hash differently.
        assert_eq!(
            string("a\"b\\c\nd\u{1}e\u{e9}f"),
            "\"a\\\"b\\\\c\\nd\\u0001e\u{e9}f\""
        );
    }

    #[test]
    fn a_binding_carries_no_numeric_field() {
        // The bound this module's canonicalizer states, held as an assertion
        // rather than as a sentence. JCS's number rule is not implemented, so a
        // field that could carry one must fail here rather than produce a silent
        // wrong address. `serde_json` is the reader because it is the shape any
        // future field would arrive through.
        let value = batten_facts::json::to_value(binding()).unwrap();
        let object = value.as_object().expect("a binding is an object");
        for (key, field) in object {
            assert!(
                !field.is_number() && !field.is_boolean(),
                "`{key}` is neither a string, a string map nor null — write the JCS number rule first"
            );
        }
    }

    /// Fails by: a digest that ignores the object id (every blob binds alike),
    /// or one that spells absence as an id (a deleted path binds as present).
    #[test]
    fn an_inputs_digest_moves_with_each_input_and_its_absence() {
        let at = |id: Option<&str>| inputs_digest(&[("a.md", id)]);
        assert_ne!(at(Some("1111")), at(Some("2222")), "the blob binds");
        assert_ne!(at(Some("1111")), at(None), "absence is its own input");
        assert_ne!(at(Some("")), at(None), "an empty id is not absence");
        assert_ne!(
            inputs_digest(&[("a.md", None)]),
            inputs_digest(&[("b.md", None)]),
            "the path binds"
        );
        assert_eq!(
            inputs_digest(&[("a", Some("1")), ("b", Some("2"))]),
            inputs_digest(&[("b", Some("2")), ("a", Some("1"))]),
            "order-free"
        );
        let anchor = Anchor::Inputs(at(None));
        assert_eq!(Anchor::parse(&anchor.token()), Some(anchor));
        assert_eq!(
            Anchor::parse("call:0123"),
            Some(Anchor::Call {
                head: "0123".to_owned()
            }),
            "a legacy block still reads as it did"
        );
    }

    #[test]
    fn question_ids_are_ascii() {
        // What keeps `BTreeMap`'s UTF-8 byte order equal to JCS's UTF-16
        // code-unit order. The two disagree only above U+FFFF, and the ids come
        // from `[[verdict]]`'s declared preconditions.
        for id in binding().answers.keys() {
            assert!(id.is_ascii(), "{id} is not an ascii question id");
        }
    }
}
