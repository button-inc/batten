//! Completed-session transcripts as an optional `check` input (CLOUD-95).
//!
//! Several divergence signals are invisible to synchronous mediation and fully
//! recorded after the fact: declared-done with work not landed (CLOUD-97),
//! a mediated deny followed by an enforcement-disabled retry (CLOUD-98), a stop
//! with a non-empty frontier (CLOUD-219), an unprompted self-write (CLOUD-267).
//! Each needs the same parse, so it is factored out once here rather than
//! re-derived four times — the shared-primitive pattern `git.rs` already sets.
//!
//! # What is typed, and what is deliberately opaque
//!
//! Every event below is built from a **typed field**, never from reading prose:
//! a tool call's `name` and `input`, a result's `is_error` boolean, and a hook
//! decision's `exitCode`. That last one matters most: a host records its hook
//! runs structurally, so "was this call denied" is `exit_code == 2` against the
//! one §7 table — not a substring match on an error message. This module
//! reduces events; text read anywhere in the engine leaves it only as a typed
//! fact, never as a span (`rules/policy-modules.md`).
//!
//! The free-text payload is **never interpreted and never emitted**. A
//! transcript is the single richest source of secrets the engine can be pointed
//! at — it holds every command, every file body, every prompt — so
//! [`Counts`] carries numbers and [`Record`] carries a line, and nothing here
//! renders content (non-negotiable rule 4).
//!
//! # Forward compatibility is a requirement, not a nicety
//!
//! The format is a **host's**, not ours, and it moves. One captured session
//! carried six top-level `type` values and eleven `attachment.type` values, most
//! of which mean nothing to any predicate here. So an unrecognized line yields
//! no events rather than an error: a host shipping a new record type must not
//! turn every downstream gate red. What *is* refused is a line that is not JSON
//! at all — see the degradation contract below.
//!
//! # Degradation: absent, present, and the one case that refuses
//!
//! This module has to answer the objection its own repo raises. `rules::run_static`
//! refuses a spawning rule rather than skipping it, `epoch` refuses an unreadable
//! tracked path, and `capture::store` errors rather than skipping — three
//! precedents against silent degradation, because a skipped gate that still exits
//! `0` is the false green Batten exists to catch.
//!
//! The distinction that reconciles them is `lint.rs`'s **"absent is not empty"**:
//!
//! * **Not configured** — the repository does not use the feature. Nothing is
//!   reported, exactly as a config that never mentions a key is not a smell.
//! * **Configured, nothing at the path** — the capability is *absent*. Dependent
//!   rules cannot run, so this is reported and the run continues at
//!   [`crate::ExitCode::Success`]. It is reported through **both** channels
//!   (a ladder-gated stderr line and a field in the `-J` document) precisely
//!   because the stderr half is silenceable: `--silent -J` must still carry it,
//!   or the skip becomes the false green after all.
//! * **Configured, present, and undecodable** — the capability is *unreadable*.
//!   Reported through both channels exactly as absent is, and carrying a
//!   `<label>:<line>` pointer that absent has nothing to say. The run continues.
//!
//! **That last bullet used to say "refused loudly as `UsageError`, exit 1", and
//! it was wrong for a measured reason** (CLOUD-819). The argument for refusing was
//! that a transcript Batten could not read must not pass silently — but it does
//! not pass silently now either: the notice and the `-J` field both name it, and
//! `"unreadable"` is a *distinct* token from `"absent"`, so a reader can still
//! tell damaged from missing. What refusing bought was not visibility, it was a
//! veto — and the veto reached callers that have no business being stopped by
//! this surface. `check`'s transcript rule is declared unable to block
//! (`lib.rs`, §0.3) and was blocking the entire verb, every unrelated tree rule
//! with it, from one torn line written by a host this repository does not
//! control.
//!
//! The posture that refusal appeared to defend was never defended by it:
//! **absent already yields the identical silence** — dependent rules produce no
//! detections and the run exits `0` — so anyone wanting those rules quiet deletes
//! the file rather than corrupting a byte of it. Strictness here bought no
//! security and cost every landing from a container whose transcript was torn.
//!
//! What is emphatically NOT bought: [`parse`] still refuses the whole stream on a
//! line that does not decode. No caller anywhere receives a partial transcript,
//! no line is skipped, and a truncated stream is never presented as a clean one.
//! The three precedents above are about a gate that *skipped and reported success*;
//! this reports, every time, and hands the rules keyed on the transcript nothing.

use crate::hook::HarnessExt as _;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use anyhow::Result;
use batten_facts::json::Value;
use serde::{Deserialize, Serialize};

#[cfg(test)]
use crate::config_check::transcript::validate;
use crate::config_model::Harness;
use crate::config_model::TranscriptConfig;
use crate::error::UsageError;
use crate::hook::{RecordShape, TranscriptShape};

/// What the human channel says when a configured transcript is not there.
///
/// Stated once as a constant so the E2E assertion cites it rather than restating
/// the wording, and so the two halves of the report — this line and the `-J`
/// field — cannot drift into saying different things.
///
/// It names the consequence, not just the fact: "there is no transcript" is a
/// filesystem observation, "the rules that read it did not run" is what a reader
/// has to act on.
pub const ABSENT_NOTICE: &str =
    "transcript: configured but not readable, so the rules that read it did not run";

/// What a verb whose subject is NOT the transcript says when it could not read
/// one (CLOUD-819).
///
/// The same three words as [`ABSENT_NOTICE`] — "did not run" — because it is the
/// same answer: could-not-look. It is stated separately only because this one
/// carries a pointer after it, and because the state it names is a DECODE
/// failure rather than a missing file, which a reader repairing the seam needs
/// to tell apart.
///
/// Pointer-only by construction (rule 4): the caller appends `<label>:<line>`,
/// which is what [`parse`] already produces, and never the line's bytes — a
/// transcript is the richest secret surface this engine can be pointed at.
pub const UNREADABLE_NOTICE: &str =
    "transcript: configured but could not be decoded, so the rules that read it did not run";

/// What a verb says when the host tore lines of the transcript: the stream was
/// read past each one, and the record each cut short is lost. Followed by the
/// torn line numbers, never their bytes (rule 4).
pub const TORN_NOTICE: &str =
    "transcript: the host tore lines, so the record each cut short was not read";

/// What a verb says when `[transcript]` names a path and no harness
/// (CLOUD-1624).
///
/// The same "did not run" as the two above, because it is the same answer:
/// could-not-look. It names the remedy because, unlike the other two, this one is
/// repaired by a line of config rather than by finding or fixing a file.
pub const UNNAMED_NOTICE: &str = "transcript: configured but `[transcript] harness` names no host, \
     so no record grammar could be chosen and the rules that read it did not run";

/// What a verb says when the named harness's record shape is unsurveyed
/// (CLOUD-1624).
///
/// **The row that owes the survey travels with it**, which is what makes this a
/// pointer rather than a shrug: the caller appends the key, so a reader learns
/// not just that nobody looked but where the looking is tracked. Same bargain as
/// [`crate::hook::PlanTools::Unsurveyed`] — the key changes no exit code, it
/// states the gap.
pub const UNSURVEYED_NOTICE: &str = "transcript: the declared harness's record shape has not been surveyed, \
     so the rules that read it did not run";

/// Whose turn a record belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Role {
    /// The operator, or something the host rendered in the user role.
    ///
    /// The *role* alone does not say which: see [`Origin`], carried alongside.
    User,
    /// The model.
    Assistant,
}

/// Whether a user-role turn was actually opened by a person (CLOUD-267).
///
/// The role is not the answer, and conflating the two is the whole reason this
/// type exists. A host renders tool results in the **user** role, so a span full
/// of them reads as "the user spoke" to anything that inspects `role` alone —
/// and "a turn carrying no user message" is exactly the predicate that would
/// then never fire.
///
/// Three values rather than two, because [`Origin::Unknown`] is a real answer.
/// House style §10's three-valued disposition applies here for the same reason
/// it applies to a finding: a span whose authorship cannot be reconstructed must
/// register as unresolved, never silently as either one. Guessing `Authored`
/// would be the false green; guessing `Synthetic` would manufacture findings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum Origin {
    /// A genuine message from the operator.
    Authored,
    /// The host rendered this in the user role, but nobody typed it: a tool
    /// result handed back, or a record the host marked meta.
    ///
    /// **An injected message is not authorization.** A turn opened by one of
    /// these is a turn with no user message, however the host chose to render
    /// it.
    Synthetic,
    /// Authorship could not be reconstructed from the typed fields available.
    Unknown,
    /// Not a user turn at all — the model's own.
    Assistant,
}

/// The exit code a host's hook run uses to deny, per house-style §7.
///
/// Named rather than spelled `2` inline: this is the same table
/// [`crate::ExitCode::Violation`] is on, read from the other side. A transcript
/// records what a hook returned, so reading a denial here and emitting one in
/// `hook` are two ends of one contract.
const DENY_EXIT: i64 = crate::ExitCode::Violation.code() as i64;

/// What a host writes between its own label and a hook's deny text when it
/// hands that deny back as a failed tool result (CLOUD-2141).
///
/// Measured on Claude Code: a `PreToolUse` deny reaches the transcript ONLY as a
/// `tool_result` with `is_error: true` reading `PreToolUse:<Tool> hook error:
/// <hook text>`, with no hook attachment joined to the call. Required, never
/// optional: an ordinary failed command (`batten check` exiting 2) carries
/// finding lines too, and without the separator it would read as a refusal.
const HOOK_ERROR_SEPARATOR: &str = " hook error: ";

/// Why a turn ended, as the host recorded it (CLOUD-97).
///
/// A **typed vocabulary over the host's `stop_reason` token**, not the token
/// itself: the raw string never leaves this module, so no downstream predicate
/// can grow a substring match on it and no wording change upstream can move a
/// verdict. Which of these values counts as a *completion* is deliberately not
/// decided here — that is policy, and it lives with the predicate that reads it
/// ([`crate::completion`]). This module owns the vocabulary; the detector owns
/// the token set.
///
/// **Truncation and an unknown token are two facts, and this vocabulary keeps
/// them apart** (CLOUD-1464). [`StopReason::Other`] used to absorb both, which
/// was harmless while [`crate::completion`] was the only reader — neither is a
/// turn the model chose to end, so the collapse moved no verdict. It is not
/// harmless for a predicate that wants to tell a HOST's token ceiling from THIS
/// BUILD's currency: the first is a fact about the run, the second about the
/// vocabulary, and one variant cannot answer both questions.
///
/// [`StopReason::Other`] therefore carries one meaning now, and the
/// forward-compatibility law above is unchanged: an unrecognized token is
/// `Other` rather than a failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum StopReason {
    /// The model ended the turn of its own accord.
    EndTurn,
    /// A configured stop sequence ended it.
    StopSequence,
    /// It ended to make a tool call — the model is **continuing**, not finished.
    ToolUse,
    /// A token this build does not know. Never a completion.
    Other,
    /// The host stopped the turn at a token ceiling.
    ///
    /// Never a completion, and never the model's choice: the turn was cut off
    /// with whatever it was doing unfinished.
    ///
    /// **Last rather than beside [`StopReason::ToolUse`], where it reads
    /// better.** This enum carries no `repr`, so inserting a variant mid-list
    /// shifts every later discriminant, and `cargo semver-checks` counts that as
    /// a break the row's patch bump does not declare. Appending is what keeps
    /// adding a variant the non-event `#[non_exhaustive]` promises it is.
    Truncated,
}

impl StopReason {
    /// Normalize a host's token.
    ///
    /// Exact membership, and total by construction: an unknown token is
    /// [`StopReason::Other`] rather than an error, because the format is a
    /// host's and it moves.
    #[must_use]
    fn normalize(raw: &str) -> StopReason {
        match raw {
            "end_turn" => StopReason::EndTurn,
            "stop_sequence" => StopReason::StopSequence,
            "tool_use" => StopReason::ToolUse,
            // One ceiling, four spellings of it. Each literal is one host's,
            // named so a reader can look it up rather than infer a family:
            // `max_tokens` is Anthropic's, `length` OpenAI's, `MAX_TOKENS`
            // Gemini's, `max_output_tokens` Vertex's. Exact and case-sensitive,
            // as every arm here is — a case-folding or prefix match would be a
            // second authority over the token set, and an unrecognized spelling
            // falling to `Other` is the sanctioned direction.
            "max_tokens" | "length" | "MAX_TOKENS" | "max_output_tokens" => StopReason::Truncated,
            _ => StopReason::Other,
        }
    }
}

/// One typed event in a session.
///
/// Deliberately not a catch-all: a variant exists here because a named
/// downstream predicate reads it. Anything a host records that no predicate
/// consumes is skipped rather than modelled, so this stays a vocabulary rather
/// than a re-typing of the host's schema.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Event {
    /// A turn boundary — the unit CLOUD-267's "a turn carrying no user message"
    /// is counted over.
    ///
    /// Carries [`Origin`] beside [`Role`] because the role alone cannot answer
    /// the question: a host renders tool results in the user role, so a
    /// role-only reading sees a user message where nobody spoke.
    Turn(Role, Origin),
    /// How a turn ended, when the host recorded it (CLOUD-97).
    ///
    /// Its own event rather than a third field on [`Event::Turn`]: a host
    /// records the reason on some turns and not others, and an `Option` on the
    /// turn would make every consumer of the turn boundary handle a fact none of
    /// them asked for. Emitted on presence of the typed field alone — the role
    /// is not consulted, because reading a role to decide whether to trust a
    /// typed field is exactly the inference this module refuses.
    TurnEnd(StopReason),
    /// A tool call, with the arguments a predicate reads structurally.
    ///
    /// `input` is retained because CLOUD-98's bypass predicate is a JSON boolean
    /// in exactly this object, not a phrase in a log line. It is never emitted.
    ToolCall {
        /// The host's id for this call, which a result and a hook record join on.
        id: String,
        /// The tool's name, e.g. `Bash`.
        name: String,
        /// The whole argument object. Never rendered.
        input: Value,
    },
    /// A tool result, joined to its call.
    ToolResult {
        /// The call this answers.
        call: String,
        /// Whether the host flagged it an error — a typed boolean, not a phrase.
        failed: bool,
        /// What the call ANSWERED, as a keyed identity and never as content
        /// (CLOUD-1348).
        ///
        /// **This is what makes an action-observation cycle expressible.** The
        /// detector every other implementation leads with is the same call
        /// returning the SAME answer — which separates a stuck loop from a
        /// converging one, where a repeated call alone cannot. Without it every
        /// predicate in the loop family has to treat a debug loop whose errors
        /// are shrinking exactly like one that is learning nothing.
        ///
        /// **Keyed, and that is the decision rather than a detail.** A tool
        /// result is the widest content a session holds; an UNKEYED digest of one
        /// is a stable identity of that content, so two machines reading the same
        /// file would mint the same value and the digests would join across
        /// clones. [`crate::identity::observation_fingerprint`] mints under the
        /// machine-scoped key, so the within-session comparison is unchanged and
        /// the cross-machine join does not exist. The row refused the unkeyed
        /// spelling explicitly; do not "simplify" this to a bare hash.
        ///
        /// The bytes are hashed and dropped inside [`collect`], as
        /// [`Event::HookOutput`]'s digest already is: no caller is ever handed
        /// them, so no output can carry one.
        ///
        /// **`None` has two causes and they are kept apart one level up.** Here
        /// it means only that this record has no observation identity — either
        /// the host's result shape carried no content this parser knows, or the
        /// stream was parsed with no key at all. [`Stream::keyed`] answers the
        /// second, so a consumer that must not read "no key" as "no content" has
        /// the fact rather than an inference.
        digest: Option<crate::identity::Fingerprint>,
    },
    /// A hook run the host recorded, with the code it returned.
    HookDecision {
        /// The lifecycle event the hook fired on, as the host spelled it.
        event: String,
        /// The call it mediated, when the host joined one.
        call: Option<String>,
        /// The code the hook returned; [`DENY_EXIT`] is a refusal.
        exit_code: i64,
    },
    /// The host delivered a memory document into the context, naming its source
    /// (CLOUD-1054).
    ///
    /// **APPENDED, never inserted.** A consumer that captured an ordinal must not
    /// find it means something else, which is why this sits at the end of the
    /// vocabulary rather than beside the other attachment-borne variant.
    ///
    /// **The source is a typed host field, never inferred from message prose.**
    /// That is the whole of CLOUD-1054's question, and the distinction is
    /// load-bearing: an assistant turn that merely *mentions* a rules path is not
    /// an injection, and a predicate that pattern-matched text could not tell the
    /// two apart. Measured on a captured transcript, the host records
    /// `attachment.type = "nested_memory"` carrying `displayPath` — so this
    /// variant exists because a field exists, not because a phrase does.
    ///
    /// **It is `nested_memory`, which is wider than the rules corpus**, and the
    /// name here says `Memory` rather than `Rule` for that reason. The host uses
    /// one record for every nested memory document it delivers; which of them are
    /// `.claude/rules/*.md` is the CONSUMER's question, answered by the path, and
    /// deciding it here would make the vocabulary claim a scope the host does not.
    MemoryInjection {
        /// The document's path as the host reported it, repo-relative where the
        /// host gave one. A pointer, never the document — the delivered body is
        /// exactly the payload rule 4 keeps off every channel, and it is dropped
        /// at the parse rather than carried and filtered later.
        path: String,
    },
    /// A hook put text into the context, and what it cost (CLOUD-417).
    ///
    /// **APPENDED, for [`Event::MemoryInjection`]'s reason**: a consumer holding
    /// an ordinal must not find it means something else.
    ///
    /// **A count and a digest, never the text.** That is what makes this variant
    /// spellable at all under rule 4 — the row's whole finding is that the output
    /// rule is stated per-CHECK and enforced per-CHECK, so nothing measures the
    /// hooks in aggregate, and measuring them must not itself become a channel
    /// that carries what they said. The bytes are hashed and dropped inside
    /// [`collect`]; no caller can recover them.
    ///
    /// **This is deliberately wider than [`Event::HookDecision`] beside it.** That
    /// variant fires on an exit code and answers "what did the hook decide"; this
    /// one fires on OUTPUT and answers "what did the hook cost". A hook that
    /// returns 0 and says nothing produces neither, which is the posture
    /// `contract-drift` already documents and the one this row exists to spread.
    HookOutput {
        /// The hook as the host named it — `hookName` where the host gave one,
        /// its `hookEvent` otherwise. The grouping key for a repeat, so a
        /// consumer's own hook names never reach the engine (rule 1): whatever
        /// string the host wrote is carried through and never matched against.
        hook: String,
        /// Estimated tokens over the emitted text, on [`crate::budget`]'s
        /// estimator — the same one `[budget.instructions]` and `[refusal]`
        /// count with, so the three thresholds in a tree are commensurable.
        tokens: usize,
        /// A digest of the emitted text, which is what makes "a repeat is a
        /// pointer to the first, not a copy" decidable without keeping the copy.
        ///
        /// Two emissions are the SAME thing said twice exactly when their digests
        /// match. A substring or prefix comparison would have to hold the text to
        /// make it, which is the payload this variant refuses to carry.
        digest: String,
        /// The labelled findings the emission carried, one per line that
        /// [`crate::refusal::parse_finding`] reads, as its key and arm
        /// (CLOUD-2075). A key is a digest plus the two names, so the text still
        /// dies inside [`collect`]; this is what lets the session measure judge a
        /// finding per compaction cycle rather than per byte.
        findings: Vec<(String, crate::refusal::Arm)>,
    },
    /// The assistant said something to the operator: a non-empty `text` block
    /// on an assistant turn.
    ///
    /// **APPENDED, for [`Event::MemoryInjection`]'s reason.** A marker and
    /// nothing more: the text is checked for emptiness inside [`collect`] and
    /// dropped there, so no span of what was said reaches any consumer (rule 4).
    /// It exists so "a human spoke and the session answered only with tool
    /// calls" is a typed question rather than a reading of prose.
    AssistantText,
    /// A `SessionStart` hook ran: the boundary of a compaction cycle
    /// (CLOUD-2075), inside which a finding's full arm is delivered once.
    ///
    /// **APPENDED, for [`Event::MemoryInjection`]'s reason.**
    SessionBoundary,
    /// A hook refused a call (CLOUD-2141), from whichever surface the host
    /// recorded it on: a failed tool result carrying [`HOOK_ERROR_SEPARATOR`]
    /// (Claude Code), or a [`DENY_EXIT`] decision joined to the output on its
    /// own line (an exit-code host).
    ///
    /// **APPENDED, for [`Event::MemoryInjection`]'s reason.** Keys and a count,
    /// never the text: the deny's bytes die inside [`collect`], as
    /// [`Event::HookOutput`]'s do. `findings` may be empty — an unlabelled deny
    /// is still a deny, and dropping it would undercount exactly the emitters
    /// that carry no class.
    Refused {
        /// The refused call, which the next [`Event::ToolCall`] is read against.
        call: String,
        /// Estimated tokens of the deny text, on [`crate::budget`]'s estimator.
        tokens: usize,
        /// The labelled findings the deny carried, as `(key, arm)`.
        findings: Vec<(String, crate::refusal::Arm)>,
        /// Every route those findings offered, as printed: pointers, never the
        /// definition, so the deny's prose still dies inside [`collect`].
        routes: Vec<String>,
    },
}

/// One event and where it was found.
///
/// The line number is the pointer a finding cites — never the line's content
/// (rule 4).
#[derive(Debug, Clone, PartialEq)]
pub struct Record {
    /// 1-based line number within the transcript.
    pub line: usize,
    /// The typed event.
    pub event: Event,
}

/// A parsed session.
#[derive(Debug, Clone, PartialEq)]
pub struct Stream {
    /// The host's session id, when it reported one.
    ///
    /// `Option` for the same reason [`crate::hook::Envelope::session`] is:
    /// [`crate::identity::sequence_fingerprint`] hashes `None` distinctly from
    /// `Some("")`, so a session-less transcript folds to per-invocation handling
    /// by construction rather than through a second rule invented here.
    pub session: Option<String>,
    /// Every event, in file order.
    pub records: Vec<Record>,
    /// What the harness reported about itself and about what it reached
    /// (CLOUD-579).
    pub agent: AgentContext,
    /// The transcript's own size in bytes (CLOUD-417).
    ///
    /// **A count, so rule 4 holds** — it is the denominator that turns "hook
    /// output cost N tokens" into "hook output was N% of this session", and the
    /// row's acceptance is that the 20% figure be re-runnable rather than
    /// believed. Carried on the stream rather than re-`stat`ed by a caller,
    /// because the bytes the parse actually read and the bytes on disk are two
    /// different numbers the moment a host is still appending.
    pub bytes: usize,
    /// Whether this parse held the key that mints an observation identity
    /// (CLOUD-1348).
    ///
    /// The could-not-look channel for [`Event::ToolResult::digest`], and it is
    /// here for the reason `input.tree.missing` exists one layer out: a record
    /// with no digest because nothing keyed the parse and a record with no digest
    /// because the host wrote no content it could read are opposite facts, and a
    /// consumer collapsing them would report "nothing repeated" over a stream it
    /// never fingerprinted. [`parse`] is unkeyed and says so here;
    /// [`parse_keyed`] is the entry that mints.
    pub keyed: bool,
    /// Lines the host tore: a record cut short with the next one written onto
    /// the same line. The tail record is read; the cut one is lost, and its line
    /// number is here so the run can say so (pointer-only, rule 4).
    ///
    /// Measured on this repository's own session: line 34197 of a Claude Code
    /// transcript held a `compact_boundary` record cut mid-array with a
    /// `hook_success` record appended, and aborting the whole parse on it turned
    /// every transcript rule off for the rest of the session. A line that does
    /// not decode at all is still [`Capability::Unreadable`] (CLOUD-819).
    pub torn: Vec<usize>,
}

/// The agent's own composition, as far as a transcript states it.
///
/// # Sets, and why every field is plural
///
/// None of these is a single fact about a session. A fork continues under a new
/// model, a harness updates mid-run, and a session reaches several MCP servers —
/// so a scalar would have to pick one occurrence and would be false whenever
/// there were two. Sets are the honest shape, and [`std::collections::BTreeSet`]
/// makes them byte-stable however the file was ordered (§6).
///
/// # `exercised`, never `permitted`
///
/// A transcript records what a session **used**. Nothing in it enumerates what
/// the session was **allowed** to use, and CLOUD-279 measured how wide that gap
/// is: `.mcp.json` declared one server while the session reached three, the rest
/// injected by the harness at runtime and written to no file. The field names say
/// `exercised` so a reader cannot mistake the smaller set for the larger one —
/// the direction that flatters, and therefore the one to close off by name.
///
/// # What is deliberately absent
///
/// `permissionMode` is not here. It is recorded per event and changes mid-session
/// (measured: `plan`, then not), so any single value is a claim about a
/// trajectory, and a record that stated one would be false in the ordinary case.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct AgentContext {
    /// Every distinct `message.model` the session recorded.
    pub models: BTreeSet<String>,
    /// Every distinct harness version.
    pub harness_versions: BTreeSet<String>,
    /// Every distinct entrypoint (`remote`, `cli`, …).
    pub entrypoints: BTreeSet<String>,
    /// Every distinct MCP server a call was attributed to, as the host's own
    /// opaque identifier. No name mapping is published, so resolving one would
    /// be Batten asserting a fact it cannot verify.
    pub exercised_mcp_servers: BTreeSet<String>,
    /// Every distinct working directory.
    pub working_dirs: BTreeSet<String>,
    /// Every distinct git branch.
    pub git_branches: BTreeSet<String>,
}

/// Pointer-only counts over a stream — the whole of what may be rendered.
///
/// Byte-stable by construction: derived from the records, carrying no timestamp,
/// no duration and no path, so the same transcript yields the same document
/// however often it is read (§6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct Counts {
    /// Turn boundaries.
    pub turns: usize,
    /// Tool calls.
    pub tool_calls: usize,
    /// Tool results the host flagged as errors.
    pub tool_errors: usize,
    /// Hook runs recorded.
    pub hook_decisions: usize,
    /// Hook runs that denied — `exit_code` equal to the §7 verdict code.
    pub hook_denials: usize,
}

/// Which event KINDS this host records at all — the per-extraction capability
/// (CLOUD-1344).
///
/// **Zero is a real answer and means the extractor ran**, which is why this
/// exists. An extraction whose underlying event kind never appears is not a
/// session that did none of it: it is a host that does not record it, and
/// answering `0` there is a false green over a session nobody measured. Batten is
/// harness-agnostic, and the right reading of that is to read whatever a host
/// emits and carry cross-compatibility as a DECLARED capability rather than as a
/// refusal to implement.
///
/// **Decided here rather than in a module.** A per-module conjunct asking "did
/// this host record turns" is a dead gate on every harness but the one its author
/// tested, which is the failure `rules/policy-modules.md` documents.
///
/// The bound, stated rather than absorbed: this cannot distinguish a host that
/// records no hook runs from a session that genuinely triggered none. It resolves
/// that ambiguity toward could-not-look, which is the safe direction — a missing
/// answer is reported, where a false zero is indistinguishable from a clean
/// session.
///
/// A SET of kinds rather than a struct of flags, so the vocabulary is closed and
/// a reader asks `contains` rather than remembering which of four booleans is
/// which. Adding a kind adds a variant, which every exhaustive match then decides
/// or fails to compile over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// Turn boundaries.
    Turns,
    /// Tool calls.
    ToolCalls,
    /// Tool results — a host may record calls and not their outcomes.
    ToolResults,
    /// Hook runs.
    HookDecisions,
}

impl Kind {
    /// This kind's bit in [`Tally`]'s presence set: four flags as one byte
    /// rather than four `bool` fields, which `clippy::struct_excessive_bools`
    /// refuses and no lint escape may be added for (`policy/spawn-widening.rego`).
    const fn bit(self) -> u8 {
        match self {
            Kind::Turns => 1,
            Kind::ToolCalls => 2,
            Kind::ToolResults => 4,
            Kind::HookDecisions => 8,
        }
    }
}

/// Reductions over RUNS, beside [`Counts`]'s totals.
///
/// A separate document for a separate question, which is why it is not a field on
/// [`Counts`]: that struct is the `-J` capability report's own shape, and its
/// comments refuse members no reader of that document needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Repeats {
    /// Tool calls made since the operator's last message with no assistant text
    /// in between: the ignored-operator shape.
    ///
    /// Zero once the session has said anything after the message, and zero when
    /// no operator message exists. A mid-turn message (the host's
    /// `queued_command` attachment marked `humanTurn`) counts as the operator
    /// speaking, which is the case this member was measured on: a session that
    /// answered four mid-turn messages with tool calls only.
    pub unanswered_human_calls: usize,
    /// The 1-based transcript line of the operator message
    /// `unanswered_human_calls` counts from, when the last marker was the
    /// operator's (CLOUD-2861). A pointer, never the message: the Stop refusal
    /// names the line and reads nothing on it.
    pub operator_line: Option<usize>,
    /// The TRAILING run of assistant turns carrying no tool call — the monologue
    /// shape, and deliberately the member that needs no hashing at all.
    ///
    /// Adjacency is what does the false-positive work: a tool call breaks the
    /// run, so a session that is thinking between actions is not a session that
    /// has stopped acting.
    pub agent_turn_run: usize,
    /// Plan presentations: calls to the plan-mode exit tool, the in-flight one
    /// included (CLOUD-2383).
    ///
    /// A total rather than a run, and here rather than on [`Counts`] for that
    /// struct's reason: no reader of the `-J` capability document needs it. The
    /// call being judged is already in the transcript when the pre-tool hook
    /// reads it, so a session's first presentation reads `1`; a refused call
    /// stays recorded, so the retry reads `2`.
    pub plan_exits: usize,
}

/// Whether `event` is a plan presentation, the one predicate [`Tally::fold`] and
/// [`Stream::repeats`] both count (CLOUD-2383).
fn is_plan_exit(event: &Event) -> bool {
    matches!(event, Event::ToolCall { name, .. } if name == crate::hook::PLAN_EXIT_TOOL)
}

/// What [`Stream::counts`], [`Stream::records`] and [`Stream::repeats`] answer,
/// carried as a FORWARD fold so a transcript can be read once and then only its
/// new tail (CLOUD-2315).
///
/// Every mediated call used to read and parse the WHOLE session transcript to
/// answer a declared extraction — measured, 22 ms on an 8.7 MB transcript, and
/// growing with the session against a 10 ms per-call budget. A transcript is
/// append-only JSONL, so the answer for `prefix ++ tail` is the prefix's fold
/// continued over the tail, provided every member folds forward:
///
/// * `counts` and `records` are sums and a set union — they just add;
/// * `agent_turn_run`, a TRAILING run read backwards, is forwards a counter an
///   assistant turn bumps and a tool call or an operator turn resets;
/// * `unanswered_human_calls`, also read backwards, is forwards the tool calls
///   since the last marker — assistant text or an authored operator turn —
///   counted only when that marker was the operator.
///
/// `a_split_fold_answers_as_the_whole_parse` holds the equivalence over every
/// split point of generated sessions, so the backward scans stay the
/// specification and this is only a faster way to compute them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, serde::Deserialize)]
pub struct Tally {
    turns: usize,
    tool_calls: usize,
    tool_errors: usize,
    hook_decisions: usize,
    hook_denials: usize,
    /// Which [`Kind`]s of record the file carried, one bit each by
    /// [`Kind::bit`] — the presences [`Stream::records`] reports.
    seen: u8,
    agent_turn_run: usize,
    /// The last marker was an authored operator turn (`true`) or assistant text
    /// (`false`); `None` before either.
    operator_marker: Option<bool>,
    calls_since_marker: usize,
    /// The file line of the last authored operator turn (CLOUD-2861).
    operator_line: Option<usize>,
    /// Complete lines folded so far, so a tail parsed on its own numbers its
    /// records from where the file is, not from 1.
    lines: usize,
    plan_exits: usize,
    /// An authored operator turn after the last `end_turn` (CLOUD-3031).
    #[serde(default)]
    spoke_this_turn: bool,
    /// How many turns the model ended of its own accord (CLOUD-3031).
    #[serde(default)]
    turns_ended: usize,
}

/// The transcript at `path`, tallied by reading only what was appended since the
/// last call (CLOUD-2315). `None` is could-not-look, exactly where a whole parse
/// would have failed.
///
/// **The same answer as parsing the whole file.** The persisted state advances
/// over COMPLETE lines only; an unterminated final line — a host mid-write — is
/// parsed into a copy for this answer and never persisted, so a half-written
/// line is could-not-look now, as a whole parse would say, and is read whole
/// once its newline lands.
///
/// **Reset, never trusted, when the file is not the one tallied**: the entry is
/// keyed on the canonical path plus device and inode, and carries the length it
/// covered and a digest of the file's first line. A shorter file, a different
/// first line (an inode reused for a new session), or any unreadable state is a
/// full re-read from byte zero.
#[must_use]
pub fn tally_appended(
    env: &batten_ambient::host::HostEnv,
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    path: &Path,
    shape: RecordShape,
) -> Option<(Tally, ReadSessions)> {
    tally_under(stores, files, path, shape, tally_partition(env).as_deref())
}

/// The cache partition a tally is kept under: the run's state root's (27 Dec,
/// CLOUD-2904 AU30), never the process's.
fn tally_partition(env: &batten_ambient::host::HostEnv) -> Option<std::path::PathBuf> {
    crate::state::state_root_in(env)
        .ok()
        .and_then(|state| crate::cache::root_under(&state))
}

/// [`tally_appended`] with its entry under the cache partition `cache`. No
/// partition is a whole read, never could-not-look: a cache that cannot be
/// kept must not cost a readable transcript its answer.
fn tally_under(
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    path: &Path,
    shape: RecordShape,
    cache: Option<&Path>,
) -> Option<(Tally, ReadSessions)> {
    use std::io::{BufRead as _, Read as _};
    let canonical = files.canonicalize(path).ok()?;
    let label = canonical.to_string_lossy().into_owned();
    let len = usize::try_from(files.meta(&canonical).ok()?.len).ok()?;
    // WHICH FILE, NOT ITS PATH: a replaced file at the same path is another
    // key, while an append keeps this one, so the entry resumes. Never the
    // change identity, which every append changes.
    let identity = files.file_id(&canonical).unwrap_or_default();
    let entry = cache.map(|root| {
        let at = root
            .join("transcript")
            .join(blake3::hash(label.as_bytes()).to_hex().as_str());
        let key = crate::cache::key(TALLY_FORMAT, &[label.as_bytes(), identity.as_bytes()]);
        (at, key)
    });
    // THE HEAD LINE AND THE TAIL, NEVER THE WHOLE FILE: reading 8.7 MB to skip
    // parsing it would keep most of the cost this exists to remove.
    let mut first = Vec::new();
    files
        .open(&canonical)
        .ok()?
        .take(HEAD_PROBE)
        .read_to_end(&mut first)
        .ok()?;
    let head = blake3::hash(
        first
            .split(|byte| *byte == b'\n')
            .next()
            .unwrap_or_default(),
    )
    .to_hex()
    .to_string();
    let saved = entry
        .as_ref()
        .and_then(|(at, key)| crate::cache::read(stores, at, key))
        .and_then(|body| batten_facts::json::from_slice::<Tallied>(&body).ok())
        .filter(|saved| saved.head == head && saved.offset <= len);
    let mut tallied = saved.unwrap_or_else(|| Tallied {
        offset: 0,
        head,
        tally: Tally::default(),
        read_sessions: ReadSessions::new(),
        undecodable: false,
    });
    if tallied.undecodable {
        return None;
    }
    let from = tallied.offset;
    let mut tail = std::io::BufReader::new(
        files
            .open_from(&canonical, u64::try_from(from).ok()?)
            .ok()?,
    );
    let fold = |line: &[u8], tally: &mut Tally, reads: &mut ReadSessions| {
        let parsed = parse(std::str::from_utf8(line).ok()?, &label, shape).ok()?;
        parsed.fold_into(tally);
        parsed.fold_reads_into(reads);
        Some(())
    };
    // ONE LINE HELD AT A TIME: a first read of an 893 MB session held all of it.
    let mut line = Vec::new();
    loop {
        line.clear();
        let read = tail.read_until(b'\n', &mut line).ok()?;
        if line.last() != Some(&b'\n') {
            break;
        }
        // A COMPLETE LINE NEVER CHANGES, so one that will not decode is
        // remembered as could-not-look: unsaved, every later call read the whole
        // session again to reach it (2.7 s and 979 MB a tool call, 29 Dec).
        if fold(&line, &mut tallied.tally, &mut tallied.read_sessions).is_none() {
            tallied.undecodable = true;
            break;
        }
        tallied.tally.lines += 1;
        tallied.offset += read;
    }
    if (tallied.offset > from || tallied.undecodable)
        && let Some((at, key)) = &entry
        && let Ok(body) = batten_facts::json::to_vec(&tallied)
    {
        crate::cache::write(stores, at, key, &body);
    }
    if tallied.undecodable {
        return None;
    }
    let (mut tally, mut read_sessions) = (tallied.tally, tallied.read_sessions);
    if !line.iter().all(u8::is_ascii_whitespace) {
        fold(&line, &mut tally, &mut read_sessions)?;
    }
    Some((tally, read_sessions))
}

/// The sessions a turn read since the operator last spoke (CLOUD-2967): the
/// `session_id` of each `list_events` or `get_session` call. Beside [`Tally`],
/// never in it, so the tally stays `Copy`.
pub type ReadSessions = std::collections::BTreeSet<String>;

/// Whether `name` is a tool that reads another session's state.
fn reads_a_session(name: &str) -> bool {
    name.ends_with("__list_events") || name.ends_with("__get_session")
}

/// How much of the file's start is read to find its first line.
const HEAD_PROBE: u64 = 64 * 1024;

/// Bump on any change to [`Tally`] or [`Tallied`]; every older entry misses.
const TALLY_FORMAT: &str = "batten-transcript-tally-6";

/// What [`tally_appended`] persists between calls.
#[derive(serde::Serialize, serde::Deserialize)]
struct Tallied {
    /// Bytes of the file the tally covers, always ending on a newline.
    offset: usize,
    /// Digest of the file's first line, so a reused inode is not mistaken for
    /// the session that was tallied.
    head: String,
    tally: Tally,
    /// The sessions read since the last authored operator turn (CLOUD-2967).
    read_sessions: ReadSessions,
    /// The complete line at `offset` does not decode, so the session is
    /// could-not-look for as long as it is this file.
    undecodable: bool,
}

/// What an extraction reads off a session, whether parsed whole ([`Stream`]) or
/// folded incrementally ([`Tally`]) — one reader of both, so
/// `crate::facts::Extraction::of` holds one decision rather than two.
pub trait Summary {
    /// As [`Stream::counts`].
    fn counts(&self) -> Counts;
    /// As [`Stream::records`].
    fn records(&self) -> std::collections::BTreeSet<Kind>;
    /// As [`Stream::repeats`].
    fn repeats(&self) -> Repeats;
}

impl Summary for Stream {
    fn counts(&self) -> Counts {
        Stream::counts(self)
    }
    fn records(&self) -> std::collections::BTreeSet<Kind> {
        Stream::records(self)
    }
    fn repeats(&self) -> Repeats {
        Stream::repeats(self)
    }
}

impl Summary for Tally {
    fn counts(&self) -> Counts {
        Tally::counts(self)
    }
    fn records(&self) -> std::collections::BTreeSet<Kind> {
        Tally::records(self)
    }
    fn repeats(&self) -> Repeats {
        Tally::repeats(self)
    }
}

// `Extraction::of` lives here rather than in `facts` (CLOUD-2789): the
// decision reads this module's `Summary`, and `Extraction` is `batten-facts`'
// now, so the method rides an extension trait. A caller names the trait once
// (`use crate::transcript::ExtractionOf as _`) and the call stays `.of(..)`.
/// [`crate::facts::Extraction`]'s answer over a parsed stream.
pub trait ExtractionOf {
    /// See the implementation on [`crate::facts::Extraction`].
    #[must_use]
    fn of(self, stream: &impl Summary) -> Option<usize>;
}

impl ExtractionOf for crate::facts::Extraction {
    /// This extraction's answer over a parsed stream, or `None` where this host
    /// records none of the events it reduces.
    ///
    /// **`None` is COULD-NOT-LOOK and it is decided here** (CLOUD-1344). Zero is
    /// a real answer meaning the extractor ran, so an extraction whose underlying
    /// event kind never appears must not report one: "zero repeats" over a
    /// two-hundred-call session is a false green over a session nobody measured.
    /// Deciding it in the engine rather than as a per-module conjunct is what
    /// keeps it from being a dead gate on every harness but the one its author
    /// tested.
    ///
    /// Takes the whole `Stream` rather than `Counts` because the members divide:
    /// the totals come from [`Stream::counts`] and the runs from
    /// [`Stream::repeats`], and `Counts` is the `-J` capability report's own
    /// shape rather than this family's.
    ///
    /// Exhaustive with no wildcard arm, like every other axis match in this
    /// module: a member added later decides here or fails to compile, rather than
    /// defaulting to a count of something else.
    ///
    /// Generic over [`Summary`] so the hook's incremental
    /// [`Tally`] is read by this same decision (CLOUD-2315).
    fn of(self, stream: &impl Summary) -> Option<usize> {
        let records = stream.records();
        let recorded = |kind: Kind| records.contains(&kind);
        match self {
            Self::Turns => recorded(Kind::Turns).then(|| stream.counts().turns),
            Self::ToolCalls => recorded(Kind::ToolCalls).then(|| stream.counts().tool_calls),
            Self::ToolErrors => recorded(Kind::ToolResults).then(|| stream.counts().tool_errors),
            Self::HookDecisions => {
                recorded(Kind::HookDecisions).then(|| stream.counts().hook_decisions)
            }
            Self::HookDenials => {
                recorded(Kind::HookDecisions).then(|| stream.counts().hook_denials)
            }
            Self::AgentTurnRun => recorded(Kind::Turns).then(|| stream.repeats().agent_turn_run),
            Self::UnansweredHumanCalls => {
                recorded(Kind::Turns).then(|| stream.repeats().unanswered_human_calls)
            }
            // Gated on the kind it counts, as `ToolCalls` is: a host recording no
            // tool calls cannot say a plan was never presented.
            Self::PlanExits => recorded(Kind::ToolCalls).then(|| stream.repeats().plan_exits),
        }
    }
}

impl Tally {
    fn fold(&mut self, line: usize, event: &Event) {
        match event {
            Event::Turn(role, origin) => {
                self.turns += 1;
                self.seen |= Kind::Turns.bit();
                match role {
                    Role::Assistant => self.agent_turn_run += 1,
                    Role::User => {
                        self.agent_turn_run = 0;
                        if *origin == Origin::Authored {
                            self.operator_marker = Some(true);
                            self.calls_since_marker = 0;
                            self.operator_line = Some(line);
                            self.spoke_this_turn = true;
                        }
                    }
                }
            }
            Event::TurnEnd(reason) => {
                self.seen |= Kind::Turns.bit();
                if *reason == StopReason::EndTurn {
                    self.spoke_this_turn = false;
                    self.turns_ended += 1;
                }
            }
            Event::ToolCall { .. } => {
                self.tool_calls += 1;
                self.seen |= Kind::ToolCalls.bit();
                self.agent_turn_run = 0;
                self.calls_since_marker += 1;
                self.plan_exits += usize::from(is_plan_exit(event));
            }
            Event::ToolResult { failed, .. } => {
                self.seen |= Kind::ToolResults.bit();
                if *failed {
                    self.tool_errors += 1;
                }
            }
            Event::HookDecision { exit_code, .. } => {
                self.seen |= Kind::HookDecisions.bit();
                self.hook_decisions += 1;
                if *exit_code == DENY_EXIT {
                    self.hook_denials += 1;
                }
            }
            Event::AssistantText => {
                self.operator_marker = Some(false);
                self.calls_since_marker = 0;
            }
            Event::MemoryInjection { .. }
            | Event::HookOutput { .. }
            | Event::SessionBoundary
            | Event::Refused { .. } => {}
        }
    }

    /// As [`Stream::counts`].
    #[must_use]
    pub fn counts(&self) -> Counts {
        Counts {
            turns: self.turns,
            tool_calls: self.tool_calls,
            tool_errors: self.tool_errors,
            hook_decisions: self.hook_decisions,
            hook_denials: self.hook_denials,
        }
    }

    /// As [`Stream::records`].
    #[must_use]
    pub fn records(&self) -> std::collections::BTreeSet<Kind> {
        [
            Kind::Turns,
            Kind::ToolCalls,
            Kind::ToolResults,
            Kind::HookDecisions,
        ]
        .into_iter()
        .filter(|kind| self.seen & kind.bit() != 0)
        .collect()
    }

    /// As [`Stream::repeats`].
    #[must_use]
    pub fn repeats(&self) -> Repeats {
        Repeats {
            unanswered_human_calls: if self.operator_marker == Some(true) {
                self.calls_since_marker
            } else {
                0
            },
            operator_line: if self.operator_marker == Some(true) {
                self.operator_line
            } else {
                None
            },
            agent_turn_run: self.agent_turn_run,
            plan_exits: self.plan_exits,
        }
    }

    /// As [`Stream::operator_spoke_this_turn`].
    #[must_use]
    pub fn operator_spoke_this_turn(&self) -> bool {
        self.spoke_this_turn
    }

    /// As [`Stream::turns_ended`].
    #[must_use]
    pub fn turns_ended(&self) -> usize {
        self.turns_ended
    }
}

/// Whether the transcript capability is available for this run.
#[derive(Debug, Clone, PartialEq)]
pub enum Capability {
    /// No transcript is configured — the repository does not use the feature.
    /// Distinct from [`Capability::Absent`]: absent is not empty.
    Unconfigured,
    /// Configured, but nothing readable at the path. Dependent rules cannot run.
    Absent,
    /// Configured and present, but a line did not decode (CLOUD-819).
    ///
    /// Carries the `<label>:<line>` pointer [`parse`] produced — never the line,
    /// which is rule 4 and the reason this is a `String` and not the record.
    ///
    /// **Distinct from [`Capability::Absent`] on purpose.** Operationally the two
    /// agree — dependent rules cannot run either way — so a caller that only
    /// needs "can I read the stream" treats them alike. But they are different
    /// facts about the world: absent is a seam that was never wired, unreadable
    /// is data that was damaged, and only the second has something to repair.
    /// Collapsing them would make a torn transcript indistinguishable from a
    /// missing one in the `-J` document, which is the silent degrade this variant
    /// exists to prevent.
    Unreadable(String),
    /// Configured, but `[transcript]` names no harness, so no grammar could be
    /// chosen (CLOUD-1624).
    ///
    /// **Not a default.** `cli.rs`'s attribution host states the precedent: an
    /// unnamed host "declares nothing rather than borrowing a default's
    /// declarations". Picking one here would read somebody else's transcript
    /// through this host's grammar and report the zero events that produces as a
    /// clean session.
    Unnamed,
    /// Configured and named, but that harness's record shape has never been
    /// surveyed (CLOUD-1624). Carries the row that owes the survey.
    ///
    /// **Distinct from [`Capability::Unreadable`], and the distinction is the
    /// whole seam.** Unreadable is data that was damaged and has something to
    /// repair; this is data nobody has a grammar for, where the repair is a
    /// survey rather than a fix to the file. Collapsing either into
    /// [`Capability::Present`] with an empty stream is the false green this
    /// variant exists to prevent.
    Unsurveyed(&'static str),
    /// Configured and parsed.
    Present(Box<Stream>),
}

impl Capability {
    /// The stable token a report names this state by.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Capability::Unconfigured => "unconfigured",
            Capability::Absent => "absent",
            Capability::Unreadable(_) => "unreadable",
            Capability::Unnamed => "unnamed",
            Capability::Unsurveyed(_) => "unsurveyed",
            Capability::Present(_) => "present",
        }
    }
}

impl Stream {
    /// Count the stream, which is all a caller may render.
    #[must_use]
    #[expect(
        clippy::match_same_arms,
        reason = "two arms count nothing and they are not the same decision: a turn-end reason is a predicate's input, an injection belongs to a different document with a different reader. Merging them would put one comment over two unrelated reasons, which is what the next reader would have to un-merge to change either"
    )]
    pub fn counts(&self) -> Counts {
        let mut counts = Counts::default();
        for record in &self.records {
            match &record.event {
                Event::Turn(..) => counts.turns += 1,
                // Counted by nothing on purpose. `Counts` is the `-J`
                // document's shape, and a turn-end reason is an input to a
                // predicate rather than a fact a reader of the capability
                // report needs; adding a field would move a document four
                // landed assertions read for no consumer's benefit.
                Event::TurnEnd(_) => {}
                Event::ToolCall { .. } => counts.tool_calls += 1,
                Event::ToolResult { failed, .. } => {
                    if *failed {
                        counts.tool_errors += 1;
                    }
                }
                Event::HookDecision { exit_code, .. } => {
                    counts.hook_decisions += 1;
                    if *exit_code == DENY_EXIT {
                        counts.hook_denials += 1;
                    }
                }
                // Counted by nothing here, for `TurnEnd`'s reason above:
                // `Counts` is the capability report's shape, and a per-file
                // injection tally is a different document with a different
                // reader. It is [`Stream::memory_injections`]' answer, and a
                // scalar in this struct would be the total without the breakdown
                // — the half nobody asked for (CLOUD-1054).
                Event::MemoryInjection { .. } => {}
                // And counted by nothing here for the same reason once more
                // (CLOUD-417): hook COST is [`crate::hookcost::measure`]'s
                // document, with its own per-producer breakdown and its own
                // reader, and a scalar here would be the total without the
                // breakdown. `hook_decisions` beside it is a different question
                // — how many hooks DECIDED, not what they said — which is
                // exactly the pair this variant exists to keep apart.
                Event::HookOutput { .. } | Event::SessionBoundary | Event::AssistantText => {}
                // `hook_denials` counts exit codes, the question it has always
                // answered; a refusal's census is `hookcost::windows`' document
                // (CLOUD-2141), and folding it in here would move a field four
                // landed assertions read.
                Event::Refused { .. } => {}
            }
        }
        counts
    }

    /// Which event kinds this host records — see [`Records`] for why zero is not
    /// an answer where the kind never appears.
    #[must_use]
    pub fn records(&self) -> std::collections::BTreeSet<Kind> {
        let mut kinds = std::collections::BTreeSet::new();
        for record in &self.records {
            match &record.event {
                Event::Turn(..) | Event::TurnEnd(_) => kinds.insert(Kind::Turns),
                Event::ToolCall { .. } => kinds.insert(Kind::ToolCalls),
                Event::ToolResult { .. } => kinds.insert(Kind::ToolResults),
                Event::HookDecision { .. } => kinds.insert(Kind::HookDecisions),
                Event::MemoryInjection { .. }
                | Event::HookOutput { .. }
                | Event::SessionBoundary
                | Event::AssistantText
                | Event::Refused { .. } => false,
            };
        }
        kinds
    }

    /// Reductions over runs — see [`Repeats`].
    ///
    /// Read from the END backwards, because every member here is a TRAILING run:
    /// what the session is doing now, not what it did once.
    #[must_use]
    pub fn repeats(&self) -> Repeats {
        let mut repeats = Repeats::default();
        for record in self.records.iter().rev() {
            match &record.event {
                Event::Turn(Role::Assistant, _) => repeats.agent_turn_run += 1,
                // BOTH END THE RUN, for one reason read two ways: the session
                // acted, or the operator spoke. Either way what came before is no
                // longer a trailing monologue, so they merge rather than carrying
                // an `expect` over an arm that decides the same thing twice.
                Event::ToolCall { .. } | Event::Turn(Role::User, _) => break,
                // Everything else is neither an action nor a turn boundary, so it
                // neither extends nor breaks the run.
                _ => {}
            }
        }
        // THE IGNORED-OPERATOR RUN, read backwards like the member above: text
        // answers the operator and zeroes it, an operator message ends the scan
        // and keeps the count, and reaching the start means nobody spoke.
        let mut calls = 0;
        let mut spoke = None;
        for record in self.records.iter().rev() {
            match &record.event {
                Event::AssistantText => break,
                Event::ToolCall { .. } => calls += 1,
                Event::Turn(Role::User, Origin::Authored) => {
                    spoke = Some(record.line);
                    break;
                }
                _ => {}
            }
        }
        if spoke.is_some() {
            repeats.unanswered_human_calls = calls;
            repeats.operator_line = spoke;
        }
        // A TOTAL, not a run, so it reads the whole stream rather than a tail.
        repeats.plan_exits = self
            .records
            .iter()
            .filter(|record| is_plan_exit(&record.event))
            .count();
        repeats
    }

    /// Whether the operator spoke in the turn now ending: an authored operator
    /// turn appears after the last turn the model ended of its own accord
    /// (`end_turn`). Read backwards, as [`Self::repeats`] is. A turn opened by
    /// a task notification or a hook carries no authored turn, so it reads
    /// `false`: a self-driven turn.
    #[must_use]
    pub fn operator_spoke_this_turn(&self) -> bool {
        for record in self.records.iter().rev() {
            match &record.event {
                Event::Turn(Role::User, Origin::Authored) => return true,
                Event::TurnEnd(StopReason::EndTurn) => return false,
                _ => {}
            }
        }
        false
    }

    /// How many turns the model ended of its own accord (`end_turn`) in this
    /// stream: a turn's ordinal while it runs, so a receipt keyed on it is
    /// one per turn.
    #[must_use]
    pub fn turns_ended(&self) -> usize {
        self.records
            .iter()
            .filter(|record| matches!(record.event, Event::TurnEnd(StopReason::EndTurn)))
            .count()
    }

    /// Fold every record, in file order, into `reads` (CLOUD-2967): an
    /// authored operator turn clears it, the marker
    /// `unanswered_human_calls` counts from, and a session-reading call adds
    /// its `session_id`.
    pub fn fold_reads_into(&self, reads: &mut ReadSessions) {
        for record in &self.records {
            match &record.event {
                Event::Turn(Role::User, Origin::Authored) => reads.clear(),
                Event::ToolCall { name, input, .. } if reads_a_session(name) => {
                    if let Some(id) = input.get("session_id").and_then(Value::as_str) {
                        reads.insert(id.to_owned());
                    }
                }
                _ => {}
            }
        }
    }

    /// Fold every record, in file order, into `tally` (CLOUD-2315).
    pub fn fold_into(&self, tally: &mut Tally) {
        let base = tally.lines;
        for record in &self.records {
            tally.fold(base + record.line, &record.event);
        }
    }

    /// How many times each memory document was delivered into this session
    /// (CLOUD-1052).
    ///
    /// **The count is the whole answer, and the byte volume is deliberately not
    /// here.** CLOUD-415 owns the token sensor and this row does not wait for it;
    /// a byte total would read as a cost and bytes are not tokens, so reporting
    /// one here would be the unverified conversion CLOUD-732 refuses.
    ///
    /// Keyed by the host's own source path, so the breakdown is per document
    /// rather than a bare total: measured, one session's six injections were
    /// three of one file and one of another, and the total alone hides which
    /// document is actually repeating.
    ///
    /// `BTreeMap` for §6 byte-stability — lexicographic by path, whatever order
    /// the host wrote them in.
    #[must_use]
    pub fn memory_injections(&self) -> std::collections::BTreeMap<String, usize> {
        let mut census = std::collections::BTreeMap::new();
        for record in &self.records {
            if let Event::MemoryInjection { path } = &record.event {
                *census.entry(path.clone()).or_insert(0) += 1;
            }
        }
        census
    }

    /// Whether this host reports memory injections at all (CLOUD-1052).
    ///
    /// **The positive discriminator, and the reason a zero is readable.** Without
    /// it, "no injections in this session" and "this host never reports one" are
    /// the same empty census, which is precisely the is-not versus could-not-look
    /// confusion the exit contract exists to keep apart. A host that emits the
    /// record type at all — even once, for any document — has demonstrated the
    /// capability; from then on an empty census is a fact about the session.
    ///
    /// It is the presence of the EVENT, never a version check: a host string
    /// would be a claim about a roster this module does not maintain, and would
    /// go stale the first time a host renamed itself.
    #[must_use]
    pub fn reports_memory_injections(&self) -> bool {
        self.records
            .iter()
            .any(|record| matches!(record.event, Event::MemoryInjection { .. }))
    }
}

/// Resolve the capability for a configured path, relative to `root`.
///
/// `None` for `configured` is [`Capability::Unconfigured`]: a repository that
/// never named a transcript is not missing one.
///
/// **Total, and that is the point** (CLOUD-819). It answers with a state for
/// every input rather than raising on one of them, so a caller decides what a
/// state means to it instead of being pre-empted by a `?`. The states are not
/// equal — [`Capability::Unreadable`] carries a pointer and reports differently
/// from [`Capability::Absent`] — but which of them stops a verb is the verb's
/// question. Making that the caller's decision is what stopped an advisory
/// surface from vetoing every unrelated rule in `check`.
///
/// [`parse`] is unchanged and still refuses a stream containing a line that does
/// not decode: nothing here hands anyone a partial transcript.
#[must_use]
pub fn resolve(
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    configured: Option<&str>,
    harness: Option<Harness>,
) -> Capability {
    let Some(relative) = configured else {
        return Capability::Unconfigured;
    };
    // **THE GRAMMAR IS SETTLED BEFORE THE FILE IS TOUCHED**, and the order is
    // load-bearing rather than tidy: reading first would let an absent file
    // answer `Absent` for a host nobody has surveyed, which reports the weaker
    // fact and hides the one somebody owes work on. Neither question depends on
    // the other, so the one that can be answered without I/O goes first.
    let Some(harness) = harness else {
        return Capability::Unnamed;
    };
    let shape = match harness.transcript_shape() {
        TranscriptShape::Surveyed(shape) => shape,
        TranscriptShape::Unsurveyed(owes) => return Capability::Unsurveyed(owes),
    };
    let path = root.join(relative);
    let Ok(body) = files.source_text(&path) else {
        // Unopenable and absent are one answer on purpose: both mean the file
        // yielded nothing, and distinguishing a missing file from a permission
        // failure would report an access problem as a parse failure. A file that
        // opened and then failed to DECODE is the third state below — that one is
        // worth telling apart, because it names a line somebody can repair.
        return Capability::Absent;
    };
    match parse(&body, relative, shape) {
        Ok(stream) => Capability::Present(Box::new(stream)),
        Err(error) => Capability::Unreadable(error.to_string()),
    }
}

/// Parse a transcript body into the typed stream, minting no observation
/// identities.
///
/// **The unkeyed entry, and it says so on the stream** ([`Stream::keyed`] is
/// `false`): every [`Event::ToolResult`] it produces carries `digest: None`, which
/// is a statement about this parse rather than about the host's records. A caller
/// that wants the identity an action-observation cycle is decided over asks
/// [`parse_keyed`] for it; one that only reads turns, tool calls or hook decisions
/// — which is most of them — needs no key and pays for none.
///
/// # Errors
///
/// [`UsageError`] naming the line that did not decode — a pointer, never the
/// line itself, which is the whole reason this module exists.
pub fn parse(body: &str, label: &str, shape: RecordShape) -> Result<Stream> {
    parse_keyed(body, label, None, shape)
}

/// [`parse`], minting an observation identity for every result the host wrote
/// content for (CLOUD-1348).
///
/// **The key is the caller's to supply, and that is the custody boundary rather
/// than an ergonomic choice.** `identity.rs` mints under a key `secrets.rs`
/// custodies per machine; this module neither loads nor holds one, so the
/// question "which key was this stream fingerprinted under" is answered where key
/// custody already lives and not by a second reader here.
///
/// # Errors
///
/// As [`parse`], plus the unreachable HMAC key-length branch
/// [`crate::identity::observation_fingerprint`] documents.
pub fn parse_keyed(
    body: &str,
    label: &str,
    key: Option<&crate::identity::IdentityKey>,
    shape: RecordShape,
) -> Result<Stream> {
    // A GRAMMAR RATHER THAN A HOST, and that is what makes the seam hold
    // (CLOUD-1624). There is no `RecordShape` to hand this function until
    // `Harness::transcript_shape` has answered `Surveyed`, so an unsurveyed
    // host's bytes cannot reach the parser at all — the type system refuses it
    // where a runtime check would be a branch somebody forgets. The `match` is
    // exhaustive for the same reason every `match self` in `hook.rs` is: a
    // surveyed second shape must not compile until it is parsed.
    let RecordShape::Jsonl = shape;
    let mut session = None;
    let mut records = Vec::new();
    let mut agent = AgentContext::default();
    let mut torn = Vec::new();
    for (index, text) in body.lines().enumerate() {
        let line = index + 1;
        if text.trim().is_empty() {
            continue;
        }
        let whole: Option<Line> = batten_facts::json::from_str(text).ok();
        let parsed: Line = whole
            .or_else(|| {
                let tail = torn_tail(text)?;
                torn.push(line);
                Some(tail)
            })
            .ok_or_else(|| {
                UsageError::raise(format!(
                    // THE FACT, AND ONLY THE FACT. The consequence — "so the rules
                    // that read it did not run" — belongs to [`UNREADABLE_NOTICE`],
                    // which is what a caller renders this pointer INSIDE. Saying it
                    // here too produced the clause twice in one line, measured live:
                    //
                    //   transcript: configured but could not be decoded, so the rules
                    //   that read it did not run (.claude/.transcript.jsonl:5204:
                    //   transcript line did not decode; the rules that read it did
                    //   not run)
                    //
                    // A parse error is a statement about one line; what follows from
                    // it is a statement about the run, and only the caller knows
                    // which rules those were.
                    "{label}:{line}: transcript line did not decode"
                ))
            })?;
        if session.is_none() {
            // Borrowed, not moved: `collect` reads the same value below, and an
            // empty id is normalized to absent here so `Some("")` never reaches a
            // consumer that would hash it as a real session.
            session = parsed
                .session_id
                .as_deref()
                .filter(|id| !id.is_empty())
                .map(ToOwned::to_owned);
        }
        gather(&parsed, &mut agent);
        collect(&parsed, line, &mut records, key)?;
    }
    Ok(Stream {
        session,
        records,
        agent,
        bytes: body.len(),
        keyed: key.is_some(),
        torn,
    })
}

/// The complete record a torn line ends with, if it ends with one.
///
/// A host that cuts a write short and appends the next record leaves one line
/// holding a truncated object followed by a whole one. The leftmost `{"` after
/// the start from which the rest of the line decodes as a whole record is that
/// record; anything else is not this shape and stays undecodable.
fn torn_tail(text: &str) -> Option<Line> {
    text.match_indices("{\"")
        .map(|(at, _)| at)
        .filter(|at| *at > 0)
        .find_map(|at| batten_facts::json::from_str::<Line>(&text[at..]).ok())
}

/// Accumulate one line's agent-context facts.
///
/// Empty strings are dropped rather than recorded: a host that emits `""` for a
/// field it has no value for would otherwise mint a set member meaning "the
/// model was the empty string", which is worse than the field being absent.
fn gather(parsed: &Line, agent: &mut AgentContext) {
    let add = |set: &mut BTreeSet<String>, value: &Option<String>| {
        if let Some(text) = value.as_deref().filter(|text| !text.is_empty()) {
            set.insert(text.to_owned());
        }
    };
    add(&mut agent.harness_versions, &parsed.version);
    add(&mut agent.entrypoints, &parsed.entrypoint);
    add(&mut agent.working_dirs, &parsed.cwd);
    add(&mut agent.git_branches, &parsed.git_branch);
    add(
        &mut agent.exercised_mcp_servers,
        &parsed.attribution_mcp_server,
    );
    if let Some(message) = &parsed.message {
        add(&mut agent.models, &message.model);
    }
}

/// The events one attachment record yields: a hook decision, a memory
/// injection, an operator message sent mid-turn, and hook output.
fn collect_attachment(attachment: &Attachment, line: usize, records: &mut Vec<Record>) {
    // AN EXIT-CODE HOST'S DENY (CLOUD-2141): the decision and the hook's output
    // ride one attachment, so the refusal is pushed below once the output's
    // findings are read, on this same line.
    let mut denied: Option<String> = None;
    if let (Some(event), Some(exit_code)) = (&attachment.hook_event, attachment.exit_code) {
        if exit_code == DENY_EXIT {
            denied.clone_from(&attachment.tool_use_id);
        }
        records.push(Record {
            line,
            event: Event::HookDecision {
                event: event.clone(),
                call: attachment.tool_use_id.clone(),
                exit_code,
            },
        });
    }
    // BOTH typed fields, or no event (CLOUD-1054). The tag alone says a
    // memory document was delivered and not which one, and a record naming
    // no source is exactly what must not be counted as an injection — that
    // is the difference between a census and a guess. An attachment carrying
    // the tag without a path is therefore skipped rather than recorded with
    // an invented source.
    if attachment.kind.as_deref() == Some(NESTED_MEMORY)
        && let Some(path) = &attachment.display_path
    {
        records.push(Record {
            line,
            event: Event::MemoryInjection { path: path.clone() },
        });
    }
    // WHAT THE HOOK PUT IN THE CONTEXT, AS A COUNT (CLOUD-417).
    //
    // Gated on the host's tag prefix rather than on an enumerated set: the
    // measured session carried `hook_success` at 1181 KB and
    // `hook_additional_context` at 42 KB, and a host that ships a third
    // `hook_*` tag tomorrow is emitting the same kind of cost. The
    // forward-compatibility posture this module states cuts that way — an
    // unrecognized tag must not be counted as zero, which is what an
    // enumerated set would silently do.
    //
    // EMPTY IS NOT AN EMISSION, and that is the posture rather than an
    // optimization: a hook with nothing to report emits nothing, so a record
    // whose streams are all blank is silence and must not be counted as a
    // repeat of anything.
    // A MESSAGE THE OPERATOR SENT MID-TURN. The host records it as an
    // attachment, not a user-role message, so without this arm the operator
    // speaking while the session works is invisible to every turn predicate.
    // The tag plus the host's own authorship: `humanTurn`, or `origin.kind`
    // (measured: 59 human queued messages carried only the latter).
    if attachment.is_operator_message() {
        records.push(Record {
            line,
            event: Event::Turn(Role::User, Origin::Authored),
        });
    }
    if attachment.kind.as_deref().is_some_and(is_hook_tag) {
        // THE CYCLE BOUNDARY FIRST, so an emission riding the same record — a
        // compaction's re-delivery — is counted in the cycle it opens.
        if attachment.hook_event.as_deref() == Some(SESSION_START) {
            records.push(Record {
                line,
                event: Event::SessionBoundary,
            });
        }
        let text = attachment.emitted();
        if !text.is_empty() {
            records.push(Record {
                line,
                event: Event::HookOutput {
                    findings: attachment.findings(),
                    // `hookName` where the host gave one, because two hooks
                    // on one event are two producers and grouping them would
                    // hide exactly the repeat this measures.
                    hook: attachment.producer(),
                    tokens: crate::token_estimate::estimate_tokens(&text),
                    // The bytes die here. `context_fingerprint` is the right
                    // one of identity's family: its own doc says the digest
                    // "exists so a consumer can reference context it was not
                    // given", which is this variant's whole contract.
                    digest: crate::identity::context_fingerprint(text.as_bytes()).to_hex(),
                },
            });
        }
    }
    if let Some(call) = denied {
        // The output pushed just above, when this attachment had one: its
        // findings and cost are the deny's. None is an unlabelled deny, never
        // a skipped one.
        let (tokens, findings) = records
            .last()
            .filter(|record| record.line == line)
            .and_then(|record| match &record.event {
                Event::HookOutput {
                    tokens, findings, ..
                } => Some((*tokens, findings.clone())),
                _ => None,
            })
            .unwrap_or_default();
        records.push(Record {
            line,
            event: Event::Refused {
                call,
                tokens,
                findings,
                // THE OUTPUT RECORD KEEPS KEYS, NOT ROUTES, so an exit-code
                // host's deny offers none to follow: its refusals bucket on the
                // class's declared routes alone, as they always did.
                routes: Vec::new(),
            },
        });
    }
}

/// Turn one decoded line into zero or more events.
///
/// Zero is the common case and the important one: a host records far more than
/// any predicate reads, and an unrecognized shape must produce nothing rather
/// than fail.
fn collect(
    parsed: &Line,
    line: usize,
    records: &mut Vec<Record>,
    key: Option<&crate::identity::IdentityKey>,
) -> Result<()> {
    if let Some(attachment) = &parsed.attachment {
        collect_attachment(attachment, line, records);
        return Ok(());
    }
    let Some(message) = &parsed.message else {
        return Ok(());
    };
    let role = match message.role.as_deref() {
        Some("user") => Some(Role::User),
        Some("assistant") => Some(Role::Assistant),
        _ => None,
    };
    if let Some(role) = role {
        records.push(Record {
            line,
            event: Event::Turn(role, origin_of(parsed, message, role)),
        });
    }
    // After the boundary, so the stream reads in the order the turn happened:
    // the turn opened, then it ended for this reason. A predicate scanning for
    // the last completion marker depends on that order (CLOUD-97).
    if let Some(reason) = message.stop_reason.as_deref() {
        records.push(Record {
            line,
            event: Event::TurnEnd(StopReason::normalize(reason)),
        });
    }
    // Content is an array of blocks, or a bare string when the turn is plain
    // text. A string carries no tool structure, so it yields the turn alone.
    let Some(Value::Array(blocks)) = &message.content else {
        return Ok(());
    };
    for block in blocks {
        let Ok(block) = batten_facts::json::from_value::<Block>(block.clone()) else {
            continue;
        };
        match block.kind.as_str() {
            "tool_use" => {
                if let (Some(id), Some(name)) = (block.id, block.name) {
                    records.push(Record {
                        line,
                        event: Event::ToolCall {
                            id,
                            name,
                            input: block.input.unwrap_or(Value::Null),
                        },
                    });
                }
            }
            "tool_result" => {
                if let Some(call) = block.tool_use_id {
                    // HASHED AND DROPPED HERE, which is the whole of rule 4 for
                    // this variant: `content` is a local, the digest is what is
                    // pushed, and no caller is ever handed the bytes. The same
                    // shape `HookOutput` above already takes, under a key because
                    // this content is wider than that one's.
                    let text = block.content.as_ref().map(result_text);
                    let failed = block.is_error.unwrap_or(false);
                    let refused = text
                        .as_deref()
                        .filter(|_| failed)
                        .and_then(|text| refusal_of(&call, text));
                    let digest = match (key, text) {
                        (Some(key), Some(text)) => {
                            Some(crate::identity::observation_fingerprint(key, &text)?)
                        }
                        // No key is this PARSE saying nothing, recorded on
                        // `Stream::keyed`; no content is the HOST saying nothing.
                        // Both leave the record without an identity and neither
                        // invents one.
                        _ => None,
                    };
                    records.push(Record {
                        line,
                        event: Event::ToolResult {
                            call,
                            failed,
                            digest,
                        },
                    });
                    if let Some(event) = refused {
                        records.push(Record { line, event });
                    }
                }
            }
            // Emptiness only, and the text dies here (rule 4).
            "text"
                if role == Some(Role::Assistant)
                    && block
                        .text
                        .as_deref()
                        .is_some_and(|text| !text.trim().is_empty()) =>
            {
                records.push(Record {
                    line,
                    event: Event::AssistantText,
                });
            }
            _ => {}
        }
    }
    Ok(())
}

/// The text a host wrote for one tool result, flattened for hashing only.
///
/// **Two spellings, one reading.** A host writes a result either as a bare string
/// or as an array of typed content blocks, and a parser that knew only one would
/// mint no identity for the other — reporting "this host says nothing" where it
/// says the same thing differently. Both reduce here; anything else reduces to
/// its own JSON, which is a stable reading of an unknown shape rather than a
/// guess at which field is the payload (§2's "never a digest of the wrong
/// field").
///
/// **Array order is the host's and is preserved**, because two results are the
/// same answer only if they said the same things in the same order — and a set
/// reading would fold a re-ordered answer into the one before it.
///
/// The return value is a local of [`collect`]'s tool-result arm and dies there.
/// The refusal a failed tool result carries, if it carries one (CLOUD-2141).
///
/// Only text holding [`HOOK_ERROR_SEPARATOR`] is a hook's deny; everything
/// after its first occurrence is the hook's own output, read line by line with
/// [`crate::refusal::parse_finding`] — the same grammar parse
/// [`Event::HookOutput`]'s findings take, never a reading of prose. A deny no
/// line of which parses is still one refusal, with no findings.
fn refusal_of(call: &str, text: &str) -> Option<Event> {
    let (_, emitted) = text.split_once(HOOK_ERROR_SEPARATOR)?;
    let parsed: Vec<crate::refusal::Parsed> = emitted
        .lines()
        .filter_map(crate::refusal::parse_finding)
        .collect();
    let routes = parsed
        .iter()
        .flat_map(|finding| finding.routes.iter().cloned())
        .collect();
    let findings = parsed
        .into_iter()
        .map(|finding| (finding.key, finding.arm))
        .collect();
    Some(Event::Refused {
        call: call.to_owned(),
        tokens: crate::token_estimate::estimate_tokens(text),
        findings,
        routes,
    })
}

fn result_text(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .map(|block| match block.get("text") {
                Some(Value::String(text)) => text.clone(),
                // A block with no `text` still contributes: dropping it would make
                // an answer that changed only in a non-text block read as
                // unchanged, which is the false "nothing is happening" this
                // digest exists to avoid.
                _ => block.to_string(),
            })
            .collect::<Vec<_>>()
            .join("\n"),
        other => other.to_string(),
    }
}

// ---------------------------------------------------------------------------
// The independent-session census (CLOUD-388, CLOUD-651, CLOUD-1717).
// ---------------------------------------------------------------------------

/// The session id of an authored, non-sidechain user record, or `None`.
///
/// # What counts as independent, and why it is not "one file, one session"
///
/// A transcript is independent evidence when it belongs to a DIFFERENT session
/// that a person actually drove. Three things therefore do not count:
///
/// * **a subagent stream** — `isSidechain: true`. CLOUD-326 §8.1 recorded "one
///   session plus five subagent transcripts" and correctly called that N=1;
///   counting the five would inflate the corpus with the orchestrator's own
///   turns wearing different file names.
/// * **a transcript with nobody in it** — a `tool_result` also arrives as a
///   `user` record, and that is the harness handing work back rather than a
///   person speaking. The boundary test is `finding-sink-check`'s pass 1,
///   reused rather than re-derived.
/// * **the asking session** — excluded by [`census`], not here.
///
/// A LINE THIS BUILD CANNOT DECODE YIELDS NOTHING RATHER THAN A FAILURE TO
/// LOOK. The format is a HOST's and it moves, so an undecodable line
/// contributes no id instead of turning the whole census into could-not-look —
/// this module's own forward-compatibility law, applied from the other side.
#[must_use]
pub fn authored_session_id(line: &str) -> Option<String> {
    let parsed: Line = batten_facts::json::from_str(line).ok()?;
    if parsed.is_sidechain == Some(true) {
        return None;
    }
    if parsed.kind.as_deref() != Some("user") {
        return None;
    }
    if !authored_content(parsed.message.as_ref()?.content.as_ref()?) {
        return None;
    }
    parsed.session_id.filter(|id| !id.is_empty())
}

/// Whether a user record's content carries a person's own words.
///
/// A bare string is a typed turn. An array counts only when it holds a `text`
/// block: an array of `tool_result` blocks is the harness answering itself.
fn authored_content(content: &Value) -> bool {
    match content {
        Value::String(_) => true,
        Value::Array(blocks) => blocks
            .iter()
            .any(|block| block.get("type") == Some(&Value::String("text".to_owned()))),
        _ => false,
    }
}

/// How many DISTINCT independent sessions live under `root`.
///
/// `exclude` is `Option` and not `&str` on purpose: absent and present-but-empty
/// are different claims. A caller who names no exclusion is saying nothing, and
/// only then does an ambient session id apply; a caller who names the empty
/// string is saying "exclude nothing". Collapsing the two would launder one into
/// the other.
///
/// POINTER-ONLY IS A SECURITY PROPERTY HERE, not a style one (rule 4): the
/// return value is a count. A transcript is the richest source of secrets this
/// repository can be pointed at, and no path, session id or byte of one leaves
/// this function.
#[must_use]
pub fn census(
    files: &dyn crate::fsio::files::Files,
    root: &std::path::Path,
    exclude: Option<&str>,
) -> usize {
    let mut seen = std::collections::BTreeSet::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(next) = pending.pop() {
        let Ok(entries) = files.list(&next) else {
            // One unreadable directory is not a failed census of the rest.
            continue;
        };
        // SORTED FOR BYTE-STABILITY (house style §6): the same root yields the
        // same count however the filesystem chose to order itself.
        //
        // THE DIRECTORY TEST IS THE ENTRY'S OWN TYPE, WHICH DOES NOT FOLLOW A LINK.
        // `Path::is_dir` follows symlinks and this walk keeps no visited set, so
        // a symlinked directory cycle under the root never terminated. The
        // retired program's `find` never descended through a link either (`-P`).
        let mut names: Vec<_> = entries
            .into_iter()
            .map(|name| {
                let path = next.join(name);
                let real_dir = files
                    .symlink_meta(&path)
                    .is_ok_and(|meta| meta.kind == crate::fsio::files::Kind::Dir);
                (path, real_dir)
            })
            .collect();
        names.sort();
        for (path, real_dir) in names {
            if real_dir {
                pending.push(path);
                continue;
            }
            if path.extension().is_none_or(|ext| ext != "jsonl") {
                continue;
            }
            let Ok(body) = files.open(&path).map(crate::fsio::stream::lines_of) else {
                continue;
            };
            // THE FIRST AUTHORED ID IN THE FILE IDENTIFIES IT; a file with none
            // at all is a subagent stream or a transcript nobody was in.
            if let Some(found) = body
                .map_while(Result::ok)
                .find_map(|line| authored_session_id(&line))
                && Some(found.as_str()) != exclude
            {
                seen.insert(found);
            }
        }
    }
    seen.len()
}

/// Decide whether a user-role turn was opened by a person (CLOUD-267).
///
/// Every branch is an exact read of a typed field — a boolean the host set, or
/// the `type` discriminant of a content block. Nothing here inspects prose, so
/// no wording change upstream can flip a verdict.
///
/// The ordering matters. A host-set meta marker is checked **first** and wins
/// outright: it is the host stating that it, not a person, produced the record,
/// and that statement is more authoritative than anything inferable from the
/// content. Then the content shape: a block array whose every element is a
/// `tool_result` is the harness handing work back, which is the common synthetic
/// case and the one the captured fixture carries.
///
/// A bare string is [`Origin::Authored`]: that is the shape a host uses for a
/// plain typed turn, and it carries no structure that could indicate otherwise.
///
/// Where the host supplies neither a marker nor a decodable content shape, the
/// answer is [`Origin::Unknown`] rather than a guess. Per CLOUD-45 this is a
/// per-host capability fact — a host that renders injected content in the user
/// role with no marker simply cannot be separated from one that does — and the
/// honest response is to surface it, not to pick a side.
fn origin_of(parsed: &Line, message: &Message, role: Role) -> Origin {
    if role == Role::Assistant {
        return Origin::Assistant;
    }
    // The host's own statement, and it outranks any inference below.
    if parsed.is_meta.unwrap_or(false) || parsed.is_synthetic.unwrap_or(false) {
        return Origin::Synthetic;
    }
    // THE HOST'S OWN AUTHORSHIP FIELD, where it writes one: `origin.kind` is
    // `human` for the operator and something else (`task-notification`, measured
    // 2026-09-27 on 300 records) for text the harness injected in the user role
    // as a bare string. Without this a background task's completion read as the
    // operator speaking.
    if let Some(kind) = parsed
        .origin
        .as_ref()
        .and_then(|origin| origin.kind.as_deref())
    {
        return if kind == HUMAN_ORIGIN {
            Origin::Authored
        } else {
            Origin::Synthetic
        };
    }
    match &message.content {
        // A plain typed turn.
        Some(Value::String(_)) => Origin::Authored,
        Some(Value::Array(blocks)) if !blocks.is_empty() => {
            // Every block a tool result: the harness handing work back, in the
            // user role, with nobody having spoken.
            let all_results = blocks
                .iter()
                .all(|block| block.get("type").and_then(Value::as_str) == Some("tool_result"));
            if all_results {
                Origin::Synthetic
            } else {
                Origin::Authored
            }
        }
        // No content at all, or an empty block array: nothing to read, and a
        // guess either way would be the failure this arm exists to avoid.
        _ => Origin::Unknown,
    }
}

/// One transcript line, typed to what a predicate reads.
///
/// Every field is optional and unknown keys are ignored — the opposite of
/// `config.rs`'s `deny_unknown_fields`, and deliberately so. That strictness is
/// right for an artifact this repo owns and wrong for one a host writes: here it
/// would turn every upstream addition into a red gate.
#[derive(Debug, Deserialize)]
struct Line {
    #[serde(rename = "sessionId")]
    session_id: Option<String>,
    /// The harness's own version string.
    version: Option<String>,
    /// How the session was started (`remote`, `cli`, …).
    entrypoint: Option<String>,
    /// The working directory the session ran in.
    cwd: Option<String>,
    #[serde(rename = "gitBranch")]
    git_branch: Option<String>,
    /// The MCP server a tool call was attributed to — an opaque host
    /// identifier, recorded as given (CLOUD-579: no name mapping is published,
    /// and inventing one would be Batten asserting a fact it cannot verify).
    #[serde(rename = "attributionMcpServer")]
    attribution_mcp_server: Option<String>,
    message: Option<Message>,
    attachment: Option<Attachment>,
    /// The host marking a record as its own rather than the operator's.
    ///
    /// Two spellings because hosts differ and neither is ours to choose; both
    /// mean the same thing to [`origin_of`], and a host that sets neither lands
    /// on the content-shape branch.
    #[serde(rename = "isMeta")]
    is_meta: Option<bool>,
    #[serde(rename = "isSynthetic")]
    is_synthetic: Option<bool>,
    /// The host's authorship field, read by [`origin_of`].
    origin: Option<HostOrigin>,
    /// The record's own kind, as the host spells it (`user`, `assistant`, …).
    ///
    /// Read by [`authored_session_id`] rather than by the event parse above,
    /// which goes through `message.role`. The two agree on a well-formed line;
    /// the census reads the outer one because a line with no `message` at all
    /// still has a kind, and "not a user record" has to be decidable without
    /// one.
    #[serde(rename = "type")]
    kind: Option<String>,
    /// The host marking a record as belonging to a SUBAGENT stream (CLOUD-326).
    #[serde(rename = "isSidechain")]
    is_sidechain: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct Message {
    role: Option<String>,
    content: Option<Value>,
    /// The model that produced this message — the one agent-context fact that
    /// lives on the message rather than the line (CLOUD-579).
    model: Option<String>,
    /// Why the turn ended, in the host's own token — normalized to
    /// [`StopReason`] on the way in and never stored as text (CLOUD-97).
    #[serde(rename = "stop_reason")]
    stop_reason: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Attachment {
    /// The host's own tag for what this attachment is (CLOUD-1054).
    ///
    /// Captured, 2026-08-25: fourteen distinct values in one session, of which
    /// exactly one — [`NESTED_MEMORY`] — names a memory document being delivered.
    /// The rest mean nothing to any predicate here and yield no event, which is
    /// the forward-compatibility posture the module header states.
    #[serde(rename = "type")]
    kind: Option<String>,
    /// Where the delivered document came from, repo-relative.
    ///
    /// The host also records an absolute `path`; this is the one taken, because a
    /// finding must not carry a container's directory layout and a repo-relative
    /// path is the pointer every other surface here uses.
    #[serde(rename = "displayPath")]
    display_path: Option<String>,
    #[serde(rename = "hookEvent")]
    hook_event: Option<String>,
    #[serde(rename = "toolUseID")]
    tool_use_id: Option<String>,
    #[serde(rename = "exitCode")]
    exit_code: Option<i64>,
    /// The host's own name for the hook that produced this record, e.g.
    /// `PreToolUse:Bash`. Captured for CLOUD-417's grouping key only.
    #[serde(rename = "hookName")]
    hook_name: Option<String>,
    /// What the hook wrote to the model's stream.
    stdout: Option<String>,
    /// What the hook wrote to the operator's stream. Counted too: a host renders
    /// it into the context on a deny, so it is spent from the same window.
    stderr: Option<String>,
    /// The in-band advisory document, on the hosts that carry one.
    #[serde(rename = "additionalContext")]
    additional_context: Option<String>,
    /// The host marking a queued message as the operator's own.
    #[serde(rename = "humanTurn")]
    human_turn: Option<bool>,
    origin: Option<HostOrigin>,
}

impl Attachment {
    /// A message the operator sent mid-turn: the host's `queued_command` tag,
    /// authored by a human by `humanTurn` or by `origin.kind`.
    fn is_operator_message(&self) -> bool {
        self.kind.as_deref() == Some(QUEUED_COMMAND)
            && (self.human_turn == Some(true)
                || self
                    .origin
                    .as_ref()
                    .and_then(|origin| origin.kind.as_deref())
                    == Some(HUMAN_ORIGIN))
    }

    /// Everything this hook put in front of the model, joined in a fixed order.
    ///
    /// **The order is fixed so the digest is**: two identical emissions must
    /// hash alike, and a field order that depended on which keys the host
    /// happened to write would make the same text hash two ways and hide a
    /// repeat behind it (§6 byte-stability, read as digest-stability).
    ///
    /// The returned `String` is the only place these bytes exist outside serde's
    /// buffer, and [`collect`] drops it in the same expression that hashes it.
    fn emitted(&self) -> String {
        let mut text = String::new();
        for part in [&self.stdout, &self.stderr, &self.additional_context] {
            if let Some(body) = part.as_deref().filter(|body| !body.is_empty()) {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(body);
            }
        }
        text
    }

    /// Every labelled finding this hook emitted, as `(key, arm)`: one per line
    /// of `additionalContext` and `stderr`, and of the decision document's
    /// reason or context strings when `stdout` is one (CLOUD-2075).
    fn findings(&self) -> Vec<(String, crate::refusal::Arm)> {
        let mut texts: Vec<String> = Vec::new();
        texts.extend(self.additional_context.iter().cloned());
        texts.extend(self.stderr.iter().cloned());
        if let Some(document) = self
            .stdout
            .as_deref()
            .and_then(|stdout| batten_facts::json::from_str::<Value>(stdout).ok())
        {
            let specific = &document["hookSpecificOutput"];
            for key in ["permissionDecisionReason", "additionalContext"] {
                if let Some(text) = specific[key].as_str() {
                    texts.push(text.to_owned());
                }
            }
        }
        texts
            .iter()
            .flat_map(|text| text.lines())
            .filter_map(crate::refusal::parse_finding)
            .map(|parsed| (parsed.key, parsed.arm))
            .collect()
    }

    /// Which producer this cost belongs to.
    ///
    /// `hookName` first, its `hookEvent` next, the tag last. Never a constant of
    /// this engine's: every candidate is a string the HOST wrote, so no
    /// consumer's hook roster reaches `crates/batten` (rule 1), and the fallback
    /// chain exists because a host that omits the finer name still produced a
    /// cost that has to land somewhere rather than being dropped.
    fn producer(&self) -> String {
        for candidate in [&self.hook_name, &self.hook_event, &self.kind] {
            if let Some(name) = candidate.as_deref().filter(|name| !name.is_empty()) {
                return name.to_owned();
            }
        }
        UNNAMED_PRODUCER.to_owned()
    }
}

/// The host's tag prefix for a hook record (CLOUD-417).
///
/// A PREFIX rather than a set, for the reason [`collect`] states: an
/// unrecognized `hook_*` tag is a cost this session paid, and counting it as
/// zero is the silent under-report this row exists to end.
fn is_hook_tag(kind: &str) -> bool {
    kind.starts_with("hook_")
}

/// Where a cost lands when the host named no producer at all.
///
/// A bucket rather than a drop: an unattributable emission still spent the
/// window, and dropping it would make the session total quietly wrong in the
/// direction that reads as clean.
const UNNAMED_PRODUCER: &str = "hook";

/// The host's tag for a delivered memory document (CLOUD-1054).
///
/// Named rather than spelled inline at the match, for [`DENY_EXIT`]'s reason: it
/// is a host vocabulary token this module adapts, and the one place it appears is
/// the one place that has to change if a host renames it.
const NESTED_MEMORY: &str = "nested_memory";

/// The host's tag for a message the operator sent while a turn was running.
const QUEUED_COMMAND: &str = "queued_command";

/// The host's `origin.kind` for a record the operator authored.
const HUMAN_ORIGIN: &str = "human";

/// The host's `hookEvent` for a session start, the compaction-cycle boundary
/// (CLOUD-2075).
const SESSION_START: &str = "SessionStart";

/// The host's authorship record on a line or an attachment.
#[derive(Debug, Deserialize)]
struct HostOrigin {
    kind: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Block {
    #[serde(rename = "type")]
    kind: String,
    id: Option<String>,
    name: Option<String>,
    input: Option<Value>,
    tool_use_id: Option<String>,
    is_error: Option<bool>,
    /// The result payload, read only to be hashed (CLOUD-1348).
    ///
    /// A `Value` rather than a `String` because hosts spell it both ways — a bare
    /// string, or an array of typed content blocks — and a parser that knew only
    /// one would silently mint no digest for the other. It never leaves
    /// [`collect`].
    content: Option<Value>,
    /// A text block's body, read only for emptiness and never kept.
    text: Option<String>,
}

/// Where the engine parks a pointer at the live session's task store.
///
/// DERIVED FROM `path` RATHER THAN DECLARED, on the same reasoning that put
/// `tasks` on this table: a second declared key would be a second thing to keep
/// in step for a location nobody chooses independently. The link sits beside the
/// transcript link because it answers about the same session.
///
/// `None` when no transcript path is declared — there is then nowhere this
/// engine has been told it may write, and inventing one would be the widening
/// house-style §8 refuses.
#[must_use]
pub fn tasks_link(root: &std::path::Path, declared_path: &str) -> Option<std::path::PathBuf> {
    let link = root.join(declared_path);
    Some(link.parent()?.join(".tasks"))
}

/// Substitute the one field the envelope carries into the declared template.
///
/// The whole of the engine's knowledge about the host's layout: one named
/// placeholder. Everything either side of it is the consumer's string, which is
/// what keeps a directory layout out of `crates/batten` (rule 1).
///
/// A LEADING `~/` EXPANDS, and that is a correctness requirement rather than a
/// convenience. These stores live under the launcher's home, no committed value
/// may name a container's absolute home path, and an unexpanded `~` resolves to
/// nothing — a declaration that reaches no directory reads exactly like a
/// consumer with no work, which is the false clean this whole surface exists to
/// refuse. Only a leading `~/` is special; a `~` anywhere else is an ordinary
/// character, and an absent `home` leaves the template alone so the caller's
/// `is_dir` check takes the could-not-look arm.
///
/// `home` is a PARAMETER rather than a read of `HOME` inside, so this stays a
/// pure function of its inputs: reading ambient state here would make the unit
/// case set a process-wide variable to assert anything, and a test that mutates
/// the environment is a test other tests race with.
#[must_use]
pub fn tasks_dir(template: &str, session: &str, home: Option<&std::ffi::OsStr>) -> String {
    let substituted = template.replace("{session}", session);
    let Some(rest) = substituted.strip_prefix("~/") else {
        return substituted;
    };
    match home {
        // SUBSTITUTION, NEVER A PATH JOIN, and Windows CI is what proved the
        // difference. `Path::join` inserts the PLATFORM's separator, so a
        // template written `~/.claude/tasks/{session}` came back as
        // `/home/agent\.claude/tasks/s-1` there — the engine rewriting a
        // separator the consumer chose.
        //
        // The template is the consumer's string and its shape is theirs: this
        // function knows one placeholder and one prefix, and everything either
        // side of them is returned exactly as written (rule 1, the same reason
        // the layout is declared rather than derived).
        Some(home) if !home.is_empty() => format!("{}/{rest}", home.to_string_lossy()),
        _ => substituted,
    }
}

/// The path a run should read, if any.
#[must_use]
pub fn configured_path(config: Option<&TranscriptConfig>) -> Option<PathBuf> {
    config
        .and_then(|transcript| transcript.path.as_deref())
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::fsio::files::{Files as _, FilesAt as _};
    // --- the independent-session census (CLOUD-1717) -----------------------

    /// One authored user turn, in the host's real shape.
    fn authored(session: &str) -> String {
        format!(
            r#"{{"type":"user","sessionId":"{session}","message":{{"role":"user","content":[{{"type":"text","text":"a turn"}}]}}}}"#
        )
    }

    /// A root only the case's in-memory store holds: no disk read can find a
    /// stale copy there, so a read that bypasses the store goes red.
    fn memory_root() -> std::path::PathBuf {
        std::path::PathBuf::from("/memory")
    }

    fn census_root(
        store: &dyn crate::fsio::files::Files,
        name: &str,
        files: &[(&str, String)],
    ) -> std::path::PathBuf {
        let dir = memory_root().join(format!("batten-transcript-census-{name}"));
        store.create_dir_all_at(&dir).expect("scratch root");
        for (leaf, body) in files {
            store
                .write_at(dir.join(leaf), body)
                .expect("write transcript");
        }
        dir
    }

    #[test]
    fn an_authored_turn_yields_its_session_id() {
        assert_eq!(
            authored_session_id(&authored("alpha")),
            Some("alpha".to_owned())
        );
    }

    /// A bare string turn is authored too — a host that types the content as a
    /// string rather than an array is still recording a person speaking.
    #[test]
    fn a_plain_string_turn_is_authored() {
        let line =
            r#"{"type":"user","sessionId":"beta","message":{"role":"user","content":"typed"}}"#;
        assert_eq!(authored_session_id(line), Some("beta".to_owned()));
    }

    /// CLOUD-326 §8.1: one session plus five subagent transcripts is N=1.
    #[test]
    fn a_subagent_stream_is_not_an_independent_session() {
        let line = r#"{"type":"user","isSidechain":true,"sessionId":"gamma","message":{"role":"user","content":[{"type":"text","text":"x"}]}}"#;
        assert_eq!(authored_session_id(line), None);
    }

    /// A `tool_result` arrives as a `user` record. That is the harness handing
    /// work back, not a person speaking.
    #[test]
    fn a_transcript_carrying_only_tool_results_has_nobody_in_it() {
        let line = r#"{"type":"user","sessionId":"delta","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"out"}]}}"#;
        assert_eq!(authored_session_id(line), None);
    }

    #[test]
    fn an_assistant_turn_is_not_an_authored_user_record() {
        let line = r#"{"type":"assistant","sessionId":"eps","message":{"role":"assistant","content":[{"type":"text","text":"x"}]}}"#;
        assert_eq!(authored_session_id(line), None);
    }

    /// FORWARD COMPATIBILITY: the host's format moves, and an undecodable line
    /// contributes nothing rather than failing the census.
    #[test]
    fn a_line_this_build_cannot_decode_yields_nothing_rather_than_a_failure() {
        assert_eq!(authored_session_id("{not json at all"), None);
        assert_eq!(authored_session_id("[]"), None);
        assert_eq!(authored_session_id(""), None);
    }

    /// An empty `sessionId` names no session, so it is not one.
    #[test]
    fn an_empty_session_id_is_not_a_session() {
        let line = r#"{"type":"user","sessionId":"","message":{"role":"user","content":"x"}}"#;
        assert_eq!(authored_session_id(line), None);
    }

    #[test]
    fn two_files_carrying_one_session_are_one_session() {
        let store = crate::fsio::memory::Memory::new();
        let root = census_root(
            &store,
            "one-session",
            &[("a.jsonl", authored("zeta")), ("b.jsonl", authored("zeta"))],
        );
        assert_eq!(census(&store, &root, None), 1);
    }

    #[test]
    fn three_distinct_sessions_are_three() {
        let store = crate::fsio::memory::Memory::new();
        let root = census_root(
            &store,
            "three",
            &[
                ("a.jsonl", authored("one")),
                ("b.jsonl", authored("two")),
                ("c.jsonl", authored("three")),
            ],
        );
        assert_eq!(census(&store, &root, None), 3);
    }

    /// COUNTING YOURSELF IS WORSE THAN COUNTING NOTHING: a literal fitted to the
    /// single transcript it was derived from is the unmeasured-shape failure the
    /// method exists to prevent.
    #[test]
    fn excluding_the_asking_session_turns_its_own_transcript_into_zero() {
        let store = crate::fsio::memory::Memory::new();
        let root = census_root(&store, "exclude", &[("a.jsonl", authored("self"))]);
        assert_eq!(census(&store, &root, Some("self")), 0);
        assert_eq!(census(&store, &root, None), 1);
    }

    /// ABSENT AND PRESENT-BUT-EMPTY ARE DIFFERENT CLAIMS, which is why the
    /// parameter is an `Option`. An empty exclusion excludes nothing, and no
    /// session is ever named by the empty string, so it can never match.
    #[test]
    fn an_explicitly_empty_exclusion_excludes_nothing() {
        let store = crate::fsio::memory::Memory::new();
        let root = census_root(&store, "empty-exclusion", &[("a.jsonl", authored("eta"))]);
        assert_eq!(census(&store, &root, Some("")), 1);
    }

    #[test]
    fn an_empty_root_is_zero_independent_sessions_which_is_an_answer() {
        let store = crate::fsio::memory::Memory::new();
        let root = census_root(
            &store,
            "empty",
            &[("keep.txt", "not a transcript".to_owned())],
        );
        assert_eq!(census(&store, &root, None), 0);
    }

    /// One unreadable or absent directory is not a failed census of the rest.
    #[test]
    fn an_absent_root_counts_nothing_rather_than_panicking() {
        let store = crate::fsio::memory::Memory::new();
        assert_eq!(
            census(&store, std::path::Path::new("/nowhere/at/all"), None),
            0
        );
    }

    /// Nested directories are walked: a host shards transcripts by project.
    #[test]
    fn transcripts_in_subdirectories_are_counted() {
        let store = crate::fsio::memory::Memory::new();
        let root = census_root(&store, "nested", &[("a.jsonl", authored("outer"))]);
        let inner = root.join("project");
        store.create_dir_all_at(&inner).expect("nested dir");
        store
            .write_at(inner.join("b.jsonl"), authored("inner"))
            .expect("nested transcript");
        assert_eq!(census(&store, &root, None), 2);
    }

    /// POINTER-ONLY (rule 4), and here it is a security property: a transcript
    /// is the richest source of secrets this repository can be pointed at, and
    /// what comes back is a number.
    #[test]
    fn the_census_carries_no_byte_of_any_transcript() {
        let store = crate::fsio::memory::Memory::new();
        let secret = format!(
            "{}\n{}",
            r#"{"type":"user","sessionId":"theta","message":{"role":"user","content":"SUPERSECRETSTRING"}}"#,
            authored("theta")
        );
        let root = census_root(&store, "secret", &[("a.jsonl", secret)]);
        let counted = census(&store, &root, None);
        assert_eq!(counted, 1);
        assert!(!format!("{counted}").contains("SUPERSECRET"));
    }

    /// A miniature transcript in the host's real shape: an assistant turn making
    /// a tool call, a hook record denying it, and a user turn carrying the error.
    const SAMPLE: &str = r#"{"type":"assistant","sessionId":"s-1","message":{"role":"assistant","content":[{"type":"thinking","thinking":"private"},{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"gh pr merge"}}]}}
{"type":"attachment","sessionId":"s-1","attachment":{"type":"hook_success","hookEvent":"PreToolUse","hookName":"PreToolUse:Bash","toolUseID":"t1","exitCode":2,"stderr":"secret reason"}}
{"type":"user","sessionId":"s-1","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","is_error":true,"content":"secret body"}]}}
{"type":"queue-operation","sessionId":"s-1","content":"ignored"}
{"type":"user","sessionId":"s-1","message":{"role":"user","content":"a plain string turn"}}"#;

    fn sample() -> Stream {
        parse(SAMPLE, "t.jsonl", RecordShape::Jsonl).expect("parses")
    }

    /// A case's scratch directory, made on the disk (where the state root and
    /// the tally's cache partition live) and in the case's own store (where
    /// its transcript lives).
    fn scratch_in(files: &dyn crate::fsio::files::Files, name: &str) -> std::path::PathBuf {
        let dir = crate::scratch::scratch(name);
        files
            .create_dir_all(&dir)
            .expect("the transcript's directory");
        dir
    }

    /// One record of every shape the backward scans tell apart: an assistant
    /// tool call, a hook decision (denying and not), a failed and a clean tool
    /// result, an authored operator turn, assistant text, an empty assistant
    /// turn, and a line the counts ignore.
    const POOL: [&str; 9] = [
        r#"{"type":"assistant","sessionId":"s-1","message":{"role":"assistant","content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls"}}]}}"#,
        r#"{"type":"attachment","sessionId":"s-1","attachment":{"type":"hook_success","hookEvent":"PreToolUse","hookName":"PreToolUse:Bash","toolUseID":"t1","exitCode":2,"stderr":"x"}}"#,
        r#"{"type":"attachment","sessionId":"s-1","attachment":{"type":"hook_success","hookEvent":"PreToolUse","hookName":"PreToolUse:Bash","toolUseID":"t1","exitCode":0}}"#,
        r#"{"type":"user","sessionId":"s-1","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","is_error":true,"content":"x"}]}}"#,
        r#"{"type":"user","sessionId":"s-1","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","is_error":false,"content":"x"}]}}"#,
        r#"{"type":"user","sessionId":"s-1","message":{"role":"user","content":"an operator message"}}"#,
        r#"{"type":"assistant","sessionId":"s-1","message":{"role":"assistant","content":[{"type":"text","text":"an answer"}]}}"#,
        r#"{"type":"assistant","sessionId":"s-1","message":{"role":"assistant","content":[]}}"#,
        r#"{"type":"queue-operation","sessionId":"s-1","content":"ignored"}"#,
    ];

    /// A TALLY IS KEPT UNDER THE RUN'S STATE ROOT (27 Dec, CLOUD-2904 AU30),
    /// whatever the process's says.
    ///
    /// Fails by: `tally_partition` reading the process's state root.
    #[test]
    fn a_tally_is_kept_under_the_runs_state_root() {
        let run = batten_ambient::host::HostEnv::default()
            .sealed()
            .set("XDG_DATA_HOME", "/run/data");
        let partition = super::tally_partition(&run).expect("a partition");
        assert!(
            partition.starts_with("/run/data"),
            "the partition is under the run's state root: {}",
            partition.display()
        );
    }

    /// CLOUD-2315: the incremental reader answers what a whole parse answers as
    /// the file grows, could-not-look on a half-written final line, and starts
    /// over — never trusting its entry — when the file shrank or was replaced.
    #[test]
    fn the_incremental_reader_answers_as_a_whole_parse() {
        let files = crate::fsio::memory::Memory::new();
        let dir = scratch_in(&files, "transcript-tally");
        crate::testing::contain_state(&dir.join("state"));
        let path = dir.join("session.jsonl");
        let whole = |text: &str| parse(text, "t", RecordShape::Jsonl).expect("parses");
        let mut written = String::new();
        for line in POOL.iter().chain(POOL.iter().rev()) {
            written.push_str(line);
            written.push('\n');
            files.write_at(&path, &written).expect("append");
            let (tally, _) = tally_appended(
                &batten_ambient::host::HostEnv::default(),
                &batten_facts::unit_store::OnDisk,
                &files,
                &path,
                RecordShape::Jsonl,
            )
            .expect("tallies");
            let expected = whole(&written);
            assert_eq!(tally.counts(), expected.counts());
            assert_eq!(tally.repeats(), expected.repeats());
            assert_eq!(tally.records(), expected.records());
        }
        files
            .write_at(&path, format!("{written}{{\"type\":\"assi"))
            .expect("half a line");
        assert!(
            tally_appended(
                &batten_ambient::host::HostEnv::default(),
                &batten_facts::unit_store::OnDisk,
                &files,
                &path,
                RecordShape::Jsonl
            )
            .is_none(),
            "a half-written final line is could-not-look, as a whole parse says"
        );
        let shorter = format!("{}\n", POOL[5]);
        files.write_at(&path, &shorter).expect("truncate");
        assert_eq!(
            tally_appended(
                &batten_ambient::host::HostEnv::default(),
                &batten_facts::unit_store::OnDisk,
                &files,
                &path,
                RecordShape::Jsonl
            )
            .map(|(tally, _)| tally.counts()),
            Some(whole(&shorter).counts()),
            "a file shorter than the tallied offset is read from the start"
        );
        let replaced = format!("{}\n{}\n", POOL[6], POOL[0]);
        files.write_at(&path, &replaced).expect("replace");
        assert_eq!(
            tally_appended(
                &batten_ambient::host::HostEnv::default(),
                &batten_facts::unit_store::OnDisk,
                &files,
                &path,
                RecordShape::Jsonl
            )
            .map(|(tally, _)| tally.counts()),
            Some(whole(&replaced).counts()),
            "another first line is another session, read from the start"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// An operator prompt, then a read of `a`, then one of `b` (CLOUD-2967).
    const READS: [&str; 3] = [
        r#"{"type":"user","sessionId":"s-1","message":{"role":"user","content":"status?"}}"#,
        r#"{"type":"assistant","sessionId":"s-1","message":{"role":"assistant","content":[{"type":"tool_use","id":"r1","name":"mcp__remote__list_events","input":{"session_id":"session_a"}}]}}"#,
        r#"{"type":"assistant","sessionId":"s-1","message":{"role":"assistant","content":[{"type":"tool_use","id":"r2","name":"mcp__remote__get_session","input":{"session_id":"session_b"}},{"type":"tool_use","id":"r3","name":"Bash","input":{"session_id":"session_c"}}]}}"#,
    ];

    fn reads_of(text: &str) -> ReadSessions {
        let mut reads = ReadSessions::new();
        parse(text, "t", RecordShape::Jsonl)
            .expect("parses")
            .fold_reads_into(&mut reads);
        reads
    }

    fn set(ids: &[&str]) -> ReadSessions {
        ids.iter().map(|id| (*id).to_owned()).collect()
    }

    #[test]
    fn the_read_set_holds_each_session_a_turn_read() {
        assert_eq!(
            reads_of(&READS.join("\n")),
            set(&["session_a", "session_b"]),
            "a session-reading call adds its id; any other tool does not"
        );
    }

    #[test]
    fn the_read_set_resets_at_an_authored_turn() {
        let text = format!("{}\n{}", READS.join("\n"), READS[0]);
        assert_eq!(
            reads_of(&text),
            set(&[]),
            "the operator spoke after the reads"
        );
    }

    #[test]
    fn the_read_set_folds_forward_over_an_appended_tail() {
        let files = crate::fsio::memory::Memory::new();
        let dir = scratch_in(&files, "transcript-reads");
        crate::testing::contain_state(&dir.join("state"));
        let path = dir.join("session.jsonl");
        let mut written = String::new();
        for line in READS {
            written.push_str(line);
            written.push('\n');
            files.write_at(&path, &written).expect("append");
            let (_, reads) = tally_appended(
                &batten_ambient::host::HostEnv::default(),
                &batten_facts::unit_store::OnDisk,
                &files,
                &path,
                RecordShape::Jsonl,
            )
            .expect("tallies");
            assert_eq!(
                reads,
                reads_of(&written),
                "the fold answers as a whole parse"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A tool call, a turn's end, and two plan presentations: every member the
    /// fold carries other than a turn of the operator's.
    const PLANNED: [&str; 4] = [
        r#"{"type":"assistant","sessionId":"s-1","message":{"role":"assistant","content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls"}}]}}"#,
        r#"{"type":"assistant","sessionId":"s-1","message":{"role":"assistant","content":[],"stop_reason":"stop_sequence"}}"#,
        r#"{"type":"assistant","sessionId":"s-1","message":{"role":"assistant","content":[{"type":"tool_use","id":"p1","name":"ExitPlanMode","input":{}}]}}"#,
        r#"{"type":"assistant","sessionId":"s-1","message":{"role":"assistant","content":[{"type":"tool_use","id":"p2","name":"ExitPlanMode","input":{}}]}}"#,
    ];

    /// Fails by: a turn's end clearing the kinds already seen, a plan
    /// presentation not counted, a stop token read as another, or a summary
    /// read through the trait answering other than the type's own.
    #[test]
    fn the_fold_and_the_summary_carry_every_member() {
        fn summary(of: &dyn Summary) -> (Counts, std::collections::BTreeSet<Kind>, Repeats) {
            (of.counts(), of.records(), of.repeats())
        }
        assert_eq!(
            StopReason::normalize("stop_sequence"),
            StopReason::StopSequence
        );
        let whole = parse(&PLANNED.join("\n"), "t", RecordShape::Jsonl).expect("parses");
        let mut tally = Tally::default();
        whole.fold_into(&mut tally);
        assert_eq!(tally.plan_exits, 2);
        assert_eq!(whole.repeats().plan_exits, 2);
        assert_eq!(tally.records(), whole.records());
        assert!(whole.records().contains(&Kind::ToolCalls));
        assert_eq!(
            summary(&whole),
            (whole.counts(), whole.records(), whole.repeats())
        );
        assert_eq!(
            summary(&tally),
            (tally.counts(), tally.records(), tally.repeats())
        );
        assert_ne!(summary(&tally), summary(&Tally::default()));
    }

    /// Fails by: the tally's entry not written once a whole line is folded,
    /// written for a file with none, served for a shorter file with the same
    /// first line, or — on unix, where the entry's key names the inode —
    /// served for a different file at the same path.
    #[test]
    fn the_tally_entry_follows_the_file_it_covers() {
        let files = crate::fsio::memory::Memory::new();
        let dir = scratch_in(&files, "transcript-entry");
        let cache = dir.join("cache");
        let path = dir.join("session.jsonl");
        let whole = |text: &str| {
            parse(text, "t", RecordShape::Jsonl)
                .expect("parses")
                .counts()
        };
        let counted = || {
            tally_under(
                &batten_facts::unit_store::OnDisk,
                &files,
                &path,
                RecordShape::Jsonl,
                Some(&cache),
            )
            .map(|(t, _)| t.counts())
        };
        files
            .write_at(&path, POOL[0])
            .expect("an unterminated line");
        assert_eq!(counted(), Some(whole(POOL[0])));
        let label = files.canonicalize(&path).expect("canonical");
        let entry = cache.join("transcript").join(
            blake3::hash(label.to_string_lossy().as_bytes())
                .to_hex()
                .as_str(),
        );
        assert!(
            !crate::cache::held(&batten_facts::unit_store::OnDisk, &entry),
            "no whole line, no entry"
        );
        let long = format!("{}\n{}\n{}\n", POOL[0], POOL[3], POOL[4]);
        files.write_at(&path, &long).expect("append");
        assert_eq!(counted(), Some(whole(&long)));
        assert!(
            crate::cache::held(&batten_facts::unit_store::OnDisk, &entry),
            "a whole line folded is recorded"
        );
        let short = format!("{}\n", POOL[0]);
        files.write_at(&path, &short).expect("truncate in place");
        assert_eq!(counted(), Some(whole(&short)), "shorter, same first line");
        files.write_at(&path, &long).expect("regrow");
        assert_eq!(counted(), Some(whole(&long)));
        // Only a unix stat names the inode; elsewhere a same-head replacement
        // is indistinguishable by design.
        if cfg!(unix) {
            let other = dir.join("other.jsonl");
            let replaced = format!("{}\n{}\n{}\n{}\n", POOL[0], POOL[5], POOL[6], POOL[7]);
            files.write_at(&other, &replaced).expect("another file");
            files.rename(&other, &path).expect("replace it at the path");
            assert_eq!(
                counted(),
                Some(whole(&replaced)),
                "another inode, same head"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Fails by: a session told from its replacement by less of the first line
    /// than the probe declares, so two files agreeing on a long prefix share
    /// one entry.
    #[test]
    fn a_first_line_is_compared_past_its_first_kilobyte() {
        let files = crate::fsio::memory::Memory::new();
        let dir = scratch_in(&files, "transcript-head-probe");
        let cache = dir.join("cache");
        let path = dir.join("session.jsonl");
        let padded = |line: &str| format!("{{\"pad\":\"{}\",{}", "a".repeat(2000), &line[1..]);
        let counted = || {
            tally_under(
                &batten_facts::unit_store::OnDisk,
                &files,
                &path,
                RecordShape::Jsonl,
                Some(&cache),
            )
            .map(|(t, _)| t.counts())
        };
        files
            .write_at(&path, format!("{}\n", padded(POOL[0])))
            .expect("a session");
        assert!(counted().is_some());
        // Rewritten IN PLACE, so the inode in the entry's key is unchanged and
        // only the first line can tell the two sessions apart.
        let replaced = format!("{}\n{}\n{}\n", padded(POOL[5]), POOL[6], POOL[6]);
        files.write_at(&path, &replaced).expect("another session");
        assert_eq!(
            counted(),
            Some(
                parse(&replaced, "t", RecordShape::Jsonl)
                    .expect("parses")
                    .counts()
            )
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn attachment(json: &str) -> Attachment {
        batten_facts::json::from_str(json).expect("an attachment")
    }

    /// Fails by: an empty stream joined in, a separator before the first part,
    /// an empty name taken as the producer, or a tag outside `hook_*` counted.
    #[test]
    fn an_emission_joins_its_nonempty_streams_and_names_its_producer() {
        let parts = attachment(r#"{"stdout": "a", "stderr": "", "additionalContext": "c"}"#);
        assert_eq!(parts.emitted(), "a\nc");
        assert_eq!(
            attachment(r#"{"hookName": "", "hookEvent": "PreToolUse"}"#).producer(),
            "PreToolUse"
        );
        assert_eq!(attachment("{}").producer(), UNNAMED_PRODUCER);
        assert!(is_hook_tag("hook_success"));
        assert!(!is_hook_tag("queued_command"));
    }

    /// Fails by: a queued message counted without the host marking it the
    /// operator's, by either marking, or another tag counted as one.
    #[test]
    fn an_operator_message_is_a_queued_command_a_human_authored() {
        for (json, operator) in [
            (r#"{"type": "queued_command", "humanTurn": true}"#, true),
            (
                r#"{"type": "queued_command", "origin": {"kind": "human"}}"#,
                true,
            ),
            (
                r#"{"type": "queued_command", "origin": {"kind": "agent"}}"#,
                false,
            ),
            (r#"{"type": "queued_command"}"#, false),
            (r#"{"type": "hook_success", "humanTurn": true}"#, false),
        ] {
            assert_eq!(attachment(json).is_operator_message(), operator, "{json}");
        }
    }

    /// Fails by: a delivered document not counted per path, a host that
    /// reports injections read as one that does not or the reverse, a deny's
    /// output not carried onto its refusal, a session start not opening a
    /// cycle, or an empty emission counted.
    #[test]
    fn an_attachment_yields_the_events_its_fields_name() {
        let memory = |path: &str| {
            format!(
                r#"{{"type":"attachment","attachment":{{"type":"nested_memory","displayPath":"{path}"}}}}"#
            )
        };
        let deny = r#"{"type":"attachment","attachment":{"type":"hook_success","hookEvent":"PreToolUse","hookName":"PreToolUse:Bash","toolUseID":"t1","exitCode":2,"stderr":"batten deny some-class at x; run batten check"}}"#;
        let start = r#"{"type":"attachment","attachment":{"type":"hook_success","hookEvent":"SessionStart","exitCode":0,"stdout":"ctx"}}"#;
        let silent = r#"{"type":"attachment","attachment":{"type":"hook_success","hookEvent":"PostToolUse","exitCode":0,"stdout":""}}"#;
        let body = [memory("a.md"), memory("a.md"), memory("b.md")].join("\n");
        let stream = parse(&body, "t", RecordShape::Jsonl).expect("parses");
        assert_eq!(
            stream.memory_injections(),
            std::collections::BTreeMap::from([("a.md".to_owned(), 2), ("b.md".to_owned(), 1)])
        );
        assert!(stream.reports_memory_injections());
        let stream =
            parse(&[deny, start, silent].join("\n"), "t", RecordShape::Jsonl).expect("parses");
        assert!(!stream.reports_memory_injections());
        let refused = stream
            .records
            .iter()
            .find_map(|record| match &record.event {
                Event::Refused {
                    call,
                    tokens,
                    findings,
                    ..
                } => Some((call.clone(), *tokens, findings.len())),
                _ => None,
            });
        let (call, tokens, findings) = refused.expect("the deny is a refusal");
        assert_eq!(call, "t1");
        assert!(tokens > 0, "the deny's output is its cost");
        assert_eq!(findings, 1, "and its finding is its label");
        assert_eq!(
            stream
                .records
                .iter()
                .filter(|record| matches!(record.event, Event::SessionBoundary))
                .count(),
            1,
            "the start alone opens a cycle"
        );
        let outputs = stream
            .records
            .iter()
            .filter(|record| matches!(record.event, Event::HookOutput { .. }))
            .count();
        assert_eq!(
            outputs, 2,
            "the deny's and the start's, never the silent one"
        );
    }

    /// Fails by: a turn's end alone not recording that the stream reports turns.
    #[test]
    fn a_turn_end_alone_records_turns() {
        let mut tally = Tally::default();
        tally.fold(1, &Event::TurnEnd(StopReason::EndTurn));
        assert_eq!(
            tally.records(),
            std::collections::BTreeSet::from([Kind::Turns])
        );
    }

    /// The origin of the one user turn `line` carries.
    fn origin(line: &str) -> Origin {
        let stream = parse(line, "t", RecordShape::Jsonl).expect("parses");
        stream
            .records
            .iter()
            .find_map(|record| match &record.event {
                Event::Turn(Role::User, origin) => Some(*origin),
                _ => None,
            })
            .expect("a user turn")
    }

    /// Fails by: either of the host's synthetic markers ignored, the host's
    /// authorship field read the other way, or a content shape misread.
    #[test]
    fn a_user_turns_origin_is_the_hosts_marker_then_its_shape() {
        let user = |extra: &str, content: &str| {
            format!(r#"{{"type":"user",{extra}"message":{{"role":"user","content":{content}}}}}"#)
        };
        let text = r#"[{"type":"text","text":"hi"}]"#;
        let results = r#"[{"type":"tool_result","tool_use_id":"t","content":"ok"}]"#;
        for (line, want) in [
            (user(r#""isMeta":true,"#, text), Origin::Synthetic),
            (user(r#""isSynthetic":true,"#, text), Origin::Synthetic),
            (
                user(r#""origin":{"kind":"human"},"#, r#""typed""#),
                Origin::Authored,
            ),
            (
                user(r#""origin":{"kind":"task-notification"},"#, r#""x""#),
                Origin::Synthetic,
            ),
            (user("", text), Origin::Authored),
            (user("", results), Origin::Synthetic),
            (user("", "[]"), Origin::Unknown),
        ] {
            assert_eq!(origin(&line), want, "{line}");
        }
    }

    /// Fails by: an assistant's blank text, or a user's text, counted as the
    /// assistant speaking — or the assistant's real text not counted.
    #[test]
    fn only_an_assistants_nonblank_text_is_its_text() {
        let line = |role: &str, text: &str| {
            format!(
                r#"{{"type":"{role}","message":{{"role":"{role}","content":[{{"type":"text","text":"{text}"}}]}}}}"#
            )
        };
        let spoke = |body: &str| {
            parse(body, "t", RecordShape::Jsonl)
                .expect("parses")
                .records
                .iter()
                .any(|record| matches!(record.event, Event::AssistantText))
        };
        assert!(spoke(&line("assistant", "hi")));
        assert!(!spoke(&line("assistant", "  ")));
        assert!(!spoke(&line("user", "hi")));
    }

    /// Fails by: a keyed parse minting no identity for a result with content,
    /// or a result's blocks read as anything but their text, in order.
    #[test]
    fn a_keyed_result_is_identified_by_its_texts() {
        let key = crate::identity::IdentityKey::new("k", [7; 32]);
        let result = |content: &str| {
            format!(
                r#"{{"type":"user","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"t1","content":{content}}}]}}}}"#
            )
        };
        let digest = |content: &str| {
            parse_keyed(&result(content), "t", Some(&key), RecordShape::Jsonl)
                .expect("parses")
                .records
                .iter()
                .find_map(|record| match &record.event {
                    Event::ToolResult { digest, .. } => Some(*digest),
                    _ => None,
                })
                .expect("a result")
        };
        let blocks = digest(r#"[{"type":"text","text":"a"},{"type":"image"}]"#);
        assert!(
            blocks.is_some(),
            "a keyed result with content is identified"
        );
        assert_eq!(blocks, digest(r#""a\n{\"type\":\"image\"}""#));
        assert_eq!(
            result_text(
                &batten_facts::json::json!([{"type": "text", "text": "a"}, {"type": "image"}])
            ),
            "a\n{\"type\":\"image\"}"
        );
    }

    /// Fails by: a declared path not read, a blank one read, or the task-store
    /// link put anywhere but beside the transcript's.
    #[test]
    fn a_declared_path_is_read_and_its_task_link_sits_beside_it() {
        let config =
            |json: &str| batten_facts::json::from_str::<TranscriptConfig>(json).expect("config");
        assert_eq!(
            configured_path(Some(&config(r#"{"path": "t/session.jsonl"}"#))),
            Some(PathBuf::from("t/session.jsonl"))
        );
        assert_eq!(configured_path(Some(&config(r#"{"path": ""}"#))), None);
        assert_eq!(
            tasks_link(Path::new("/r"), "t/session.jsonl"),
            Some(PathBuf::from("/r/t/.tasks"))
        );
    }

    /// No cache partition is a whole read, never could-not-look (code review of
    /// CLOUD-2315).
    #[test]
    fn a_transcript_is_tallied_where_no_cache_can_be_kept() {
        let files = crate::fsio::memory::Memory::new();
        let dir = scratch_in(&files, "transcript-no-cache");
        files.create_dir_all_at(&dir).expect("scratch");
        let path = dir.join("session.jsonl");
        let text = format!("{}\n{}\n", POOL[0], POOL[1]);
        files.write_at(&path, &text).expect("transcript");
        assert_eq!(
            tally_under(
                &batten_facts::unit_store::OnDisk,
                &files,
                &path,
                RecordShape::Jsonl,
                None
            )
            .map(|(tally, _)| tally.counts()),
            Some(
                parse(&text, "t", RecordShape::Jsonl)
                    .expect("parses")
                    .counts()
            ),
        );
    }

    /// A line that will never decode is found once: the next call answers
    /// could-not-look from its entry, whatever was appended since, and reads
    /// none of the session again.
    ///
    /// Fails by: the refusal unsaved, so every hook call read the whole
    /// session (893 MB, 29 Dec); the entry trusted for another file; or a
    /// half-written last line remembered as undecodable.
    #[test]
    fn an_undecodable_line_is_reached_once() {
        let files = crate::fsio::memory::Memory::new();
        let dir = scratch_in(&files, "transcript-undecodable");
        files.create_dir_all_at(&dir).expect("scratch");
        let path = dir.join("session.jsonl");
        let cache = dir.join("cache");
        let stores = batten_facts::unit_store::InMemory::default();
        let tally = |text: &str| {
            files.write_at(&path, text).expect("transcript");
            tally_under(&stores, &files, &path, RecordShape::Jsonl, Some(&cache))
                .map(|(tally, _)| tally.counts())
        };
        let counts = |text: &str| {
            Some(
                parse(text, "t", RecordShape::Jsonl)
                    .expect("parses")
                    .counts(),
            )
        };
        let good = format!("{}\n", POOL[0]);
        assert_eq!(tally(&format!("{good}not js")), None, "half a line");
        let grown = format!("{good}{}\n", POOL[1]);
        assert_eq!(tally(&grown), counts(&grown), "the line landed whole");
        assert_eq!(tally(&format!("{grown}not json\n")), None);
        // DECODABLE NOW: only the entry still answers could-not-look.
        assert_eq!(tally(&format!("{grown}{grown}")), None, "read again");
        assert_eq!(
            tally(&format!("{}\n", POOL[5])),
            counts(POOL[5]),
            "another session is not this one's entry"
        );
    }

    /// CLOUD-2315: folding a session's prefix and then its tail answers exactly
    /// what one parse of the whole session answers, at EVERY split point, over
    /// generated sessions mixing every record shape. The backward scans are the
    /// specification; the fold must never disagree with them.
    #[test]
    fn a_split_fold_answers_as_the_whole_parse() {
        let mut seed: u64 = 0x2315;
        let mut next = |bound: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            usize::try_from(seed >> 33).unwrap_or(0) % bound
        };
        let mut sessions_with_an_unanswered_call = 0;
        for _ in 0..300 {
            let length = next(24);
            let lines: Vec<&str> = (0..length).map(|_| POOL[next(POOL.len())]).collect();
            let whole = parse(&lines.join("\n"), "t.jsonl", RecordShape::Jsonl).expect("parses");
            if whole.repeats().unanswered_human_calls > 0 {
                sessions_with_an_unanswered_call += 1;
            }
            for split in 0..=lines.len() {
                let mut tally = Tally::default();
                for part in [&lines[..split], &lines[split..]] {
                    parse(&part.join("\n"), "t.jsonl", RecordShape::Jsonl)
                        .expect("parses")
                        .fold_into(&mut tally);
                    // As `tally_under` advances past each complete chunk, so
                    // the operator line is the file's, not the chunk's.
                    tally.lines += part.len();
                }
                assert_eq!(
                    tally.counts(),
                    whole.counts(),
                    "counts at {split}: {lines:?}"
                );
                assert_eq!(
                    tally.records(),
                    whole.records(),
                    "kinds at {split}: {lines:?}"
                );
                assert_eq!(
                    tally.repeats(),
                    whole.repeats(),
                    "repeats at {split}: {lines:?}"
                );
            }
        }
        assert!(
            sessions_with_an_unanswered_call > 10,
            "the generator must reach the ignored-operator shape it exists to test"
        );
    }

    /// The home a host would hand over, in the shape the resolver takes it.
    ///
    /// Returns the value rather than an `Option` of it: every call here supplies
    /// a home, so wrapping inside the helper would hide which cases are ABOUT an
    /// absent home — and that is the arm `an_absent_home_leaves_the_tilde_alone`
    /// exists to pin. `Some` at the call site keeps that visible.
    fn home(path: &str) -> &std::ffi::OsStr {
        std::ffi::OsStr::new(path)
    }

    #[test]
    fn the_session_id_is_the_only_thing_substituted() {
        assert_eq!(
            tasks_dir("/var/tasks/{session}", "s-1", Some(home("/home/agent"))),
            "/var/tasks/s-1",
            "the placeholder resolves"
        );
        // Everything either side of the placeholder is the consumer's string and
        // is returned untouched — the engine knows one field, not a layout.
        assert_eq!(
            tasks_dir(
                "/var/{session}/x/{session}",
                "s-1",
                Some(home("/home/agent"))
            ),
            "/var/s-1/x/s-1"
        );
        assert_eq!(
            tasks_dir("/var/tasks/fixed", "s-1", Some(home("/home/agent"))),
            "/var/tasks/fixed"
        );
    }

    #[test]
    fn a_leading_tilde_expands_and_a_bare_one_does_not() {
        // Shown able to fail in the direction that matters: without expansion the
        // declared path reaches no directory, and a store that resolves to
        // nothing reads exactly like a consumer with no work.
        assert_eq!(
            tasks_dir(
                "~/.claude/tasks/{session}",
                "s-1",
                Some(home("/home/agent"))
            ),
            "/home/agent/.claude/tasks/s-1"
        );
        // Only a LEADING `~/` is special.
        assert_eq!(
            tasks_dir("/var/~/{session}", "s-1", Some(home("/home/agent"))),
            "/var/~/s-1"
        );
        // THE SEPARATOR IS THE CONSUMER'S, AND WINDOWS CI IS WHY THIS ARM EXISTS.
        // An earlier revision expanded through `Path::join`, which inserts the
        // PLATFORM's separator — so this same case returned
        // `/home/agent\.claude/tasks/s-1` on the Windows runner while passing
        // here. The assertion above could not see it, because the two platforms
        // disagreed rather than the logic being wrong.
        //
        // A Windows-shaped home makes the property visible on EVERY platform: the
        // home comes back exactly as given and the template's own `/` survives,
        // so nothing in this function rewrites a separator either side chose.
        assert_eq!(
            tasks_dir(
                "~/.claude/tasks/{session}",
                "s-1",
                Some(home("D:\\Users\\agent"))
            ),
            "D:\\Users\\agent/.claude/tasks/s-1",
            "the home is returned verbatim and the template keeps its own separator"
        );
    }

    #[test]
    fn an_absent_home_leaves_the_template_alone() {
        // Could-not-look rather than a guess: an unexpanded `~` names no
        // directory, so the caller's `is_dir` check takes the honest arm instead
        // of this function inventing a home.
        assert_eq!(
            tasks_dir("~/.claude/tasks/{session}", "s-1", None),
            "~/.claude/tasks/s-1"
        );
        assert_eq!(
            tasks_dir("~/.claude/tasks/{session}", "s-1", Some(home(""))),
            "~/.claude/tasks/s-1",
            "an empty HOME is absent, not a root"
        );
    }

    /// The agent-context fields in the shape a real session writes them
    /// (measured 2026-08-13): they sit at the top level beside `sessionId`,
    /// except `model`, which sits on the message. Two lines, differing in
    /// model and server, so the sets have something to be sets of.
    const CONTEXT: &str = r#"{"type":"assistant","sessionId":"s-1","version":"2.1.232","entrypoint":"remote","cwd":"/home/user/batten","gitBranch":"main","message":{"role":"assistant","model":"model-alpha-1","content":[]}}
{"type":"assistant","sessionId":"s-1","version":"2.1.232","entrypoint":"remote","cwd":"/home/user/batten","gitBranch":"main","attributionMcpServer":"serena","message":{"role":"assistant","model":"model-beta-2","content":[]}}
{"type":"assistant","sessionId":"s-1","attributionMcpServer":"github","message":{"role":"assistant","model":"","content":[]}}"#;

    #[test]
    fn the_agent_context_is_gathered_as_sets() {
        let agent = parse(CONTEXT, "t.jsonl", RecordShape::Jsonl)
            .expect("parses")
            .agent;
        // Distinct values accumulate; a repeated one does not double.
        assert_eq!(
            agent.models,
            ["model-alpha-1", "model-beta-2"]
                .map(ToOwned::to_owned)
                .into()
        );
        assert_eq!(
            agent.harness_versions,
            ["2.1.232"].map(ToOwned::to_owned).into()
        );
        assert_eq!(agent.entrypoints, ["remote"].map(ToOwned::to_owned).into());
        assert_eq!(
            agent.exercised_mcp_servers,
            ["github", "serena"].map(ToOwned::to_owned).into()
        );
        assert_eq!(
            agent.working_dirs,
            ["/home/user/batten"].map(ToOwned::to_owned).into()
        );
        assert_eq!(agent.git_branches, ["main"].map(ToOwned::to_owned).into());
    }

    /// An empty string is a field the host had no value for, not a member. The
    /// third sample line carries `"model":""`, and recording it would mint a set
    /// member meaning "the model was the empty string".
    #[test]
    fn an_empty_agent_field_is_absent_not_a_member() {
        let agent = parse(CONTEXT, "t.jsonl", RecordShape::Jsonl)
            .expect("parses")
            .agent;
        assert!(!agent.models.contains(""), "no empty member");
        assert_eq!(agent.models.len(), 2, "only the two real models");
    }

    /// A transcript from a host that reports none of this is not an error and
    /// not a partial record — it is an empty context, which reads as "nothing
    /// was stated" rather than "nothing was in effect".
    #[test]
    fn a_transcript_without_agent_fields_yields_an_empty_context() {
        assert_eq!(sample().agent, AgentContext::default());
    }

    #[test]
    fn the_sample_yields_the_expected_typed_stream() {
        let stream = sample();
        assert_eq!(stream.session.as_deref(), Some("s-1"));
        let counts = stream.counts();
        assert_eq!(counts.turns, 3, "two user turns and one assistant");
        assert_eq!(counts.tool_calls, 1);
        assert_eq!(counts.tool_errors, 1);
        assert_eq!(counts.hook_decisions, 1);
        assert_eq!(counts.hook_denials, 1, "exit 2 is the §7 verdict code");
    }

    #[test]
    fn a_hook_record_joins_its_call_and_reads_the_code_not_the_prose() {
        let stream = sample();
        let decision = stream
            .records
            .iter()
            .find_map(|record| match &record.event {
                Event::HookDecision {
                    call, exit_code, ..
                } => Some((call.clone(), *exit_code)),
                _ => None,
            })
            .expect("a hook record");
        assert_eq!(decision, (Some("t1".to_owned()), 2));
    }

    /// The refusals one tool-result record yields, as `(call, finding count)`.
    fn refusals_in(content: &str, is_error: bool) -> Vec<(String, usize)> {
        let record = batten_facts::json::json!({
            "type": "user",
            "sessionId": "s",
            "message": {"role": "user", "content": [{
                "type": "tool_result",
                "tool_use_id": "t9",
                "is_error": is_error,
                "content": content,
            }]},
        });
        parse(&record.to_string(), "t.jsonl", RecordShape::Jsonl)
            .expect("parses")
            .records
            .into_iter()
            .filter_map(|record| match record.event {
                Event::Refused { call, findings, .. } => Some((call, findings.len())),
                _ => None,
            })
            .collect()
    }

    /// CLOUD-2141: on Claude Code a deny is ONLY a failed tool result, so the
    /// separator is what makes it a refusal — labelled or not — and its absence
    /// is what keeps an ordinary failed command from becoming one.
    #[test]
    fn a_failed_tool_result_carrying_the_hook_separator_is_a_refusal() {
        let labelled = "PreToolUse:Bash hook error: verdict 'tool run loose' rule 'tool run \
                        loose' at x; run batten policy explain 'tool run loose'";
        assert_eq!(refusals_in(labelled, true), vec![("t9".to_owned(), 1)]);
        let unlabelled =
            "PreToolUse:Bash hook error: plan write refused — a call that is not a read";
        assert_eq!(refusals_in(unlabelled, true), vec![("t9".to_owned(), 0)]);
        assert!(refusals_in("Exit code 2\nrule 'no-todo'", true).is_empty());
        assert!(refusals_in(labelled, false).is_empty());
    }

    #[test]
    fn an_unrecognized_line_type_yields_nothing_rather_than_failing() {
        // The host ships new record types constantly; one captured session
        // carried eleven attachment subtypes. A gate that reddened on each would
        // be switched off within a release.
        let stream = parse(
            r#"{"type":"something-new","sessionId":"s","brandNew":{"nested":1}}"#,
            "t.jsonl",
            RecordShape::Jsonl,
        )
        .expect("parses");
        assert!(stream.records.is_empty());
    }

    #[test]
    fn a_line_that_is_not_json_is_refused_by_pointer_never_by_content() {
        let error = parse(
            "{\"type\":\"user\"}\nnot json at all\n",
            "t.jsonl",
            RecordShape::Jsonl,
        )
        .expect_err("refuses");
        let rendered = error.to_string();
        assert!(rendered.contains("t.jsonl:2"), "got: {rendered}");
        assert!(
            !rendered.contains("not json at all"),
            "the refusal must not echo the line: {rendered}"
        );
    }

    #[test]
    fn counting_is_byte_stable_across_two_parses() {
        assert_eq!(sample().counts(), sample().counts());
        assert_eq!(
            batten_facts::json::to_string(&sample().counts()).unwrap(),
            batten_facts::json::to_string(&sample().counts()).unwrap()
        );
    }

    #[test]
    fn an_absent_or_unconfigured_path_are_different_answers() {
        let store = crate::fsio::memory::Memory::new();
        let dir = memory_root();
        assert_eq!(
            resolve(&store, &dir, None, Some(Harness::ClaudeCode)),
            Capability::Unconfigured
        );
        assert_eq!(
            resolve(
                &store,
                &dir,
                Some("no-such-transcript-here.jsonl"),
                Some(Harness::ClaudeCode)
            ),
            Capability::Absent
        );
    }

    /// **A host nobody surveyed is could-not-look, never an empty stream**, and
    /// this is the case CLOUD-1624 exists for: before it, a transcript from any
    /// host but one decoded to a record whose every field was `None`, yielded
    /// zero events, and let four gates report clean over a session they had not
    /// read.
    ///
    /// The file is real and decodable here on purpose. If the arm were reached
    /// only for a missing file, the test would pass over a resolver that still
    /// parsed the bytes with the wrong grammar.
    #[test]
    fn an_unsurveyed_harness_is_could_not_look_rather_than_a_clean_parse() {
        let store = crate::fsio::memory::Memory::new();
        let dir = memory_root().join("batten-transcript-unsurveyed");
        store.create_dir_all_at(&dir).expect("fixture dir");
        store
            .write_at(dir.join("s.jsonl"), SAMPLE)
            .expect("fixture transcript");

        let resolved = resolve(&store, &dir, Some("s.jsonl"), Some(Harness::Cursor));
        let Capability::Unsurveyed(owes) = resolved else {
            panic!(
                "an unsurveyed host must not resolve to {}",
                resolved.as_str()
            );
        };
        assert!(
            owes.starts_with("CLOUD-"),
            "names the row that owes: {owes}"
        );
        assert_eq!(Capability::Unsurveyed(owes).as_str(), "unsurveyed");
    }

    /// The mirror, and without it the arm above is satisfied by a resolver that
    /// answers could-not-look for everything: the SAME bytes under a surveyed
    /// host still parse to the same stream they always did.
    #[test]
    fn a_surveyed_harness_still_parses_the_same_bytes() {
        let store = crate::fsio::memory::Memory::new();
        let dir = memory_root().join("batten-transcript-surveyed");
        store.create_dir_all_at(&dir).expect("fixture dir");
        store
            .write_at(dir.join("s.jsonl"), SAMPLE)
            .expect("fixture transcript");

        let Capability::Present(stream) =
            resolve(&store, &dir, Some("s.jsonl"), Some(Harness::ClaudeCode))
        else {
            panic!("a surveyed host parses its own shape");
        };
        assert_eq!(stream.counts(), sample().counts());
    }

    /// Naming no host declares nothing rather than borrowing a default's
    /// declarations — the `cli.rs` attribution precedent, one layer over. A
    /// default here would read an unnamed host's file through one host's grammar
    /// and report the zero events that yields as a clean session.
    #[test]
    fn an_unnamed_harness_chooses_no_grammar_at_all() {
        let store = crate::fsio::memory::Memory::new();
        let dir = memory_root().join("batten-transcript-unnamed");
        store.create_dir_all_at(&dir).expect("fixture dir");
        store
            .write_at(dir.join("s.jsonl"), SAMPLE)
            .expect("fixture transcript");

        assert_eq!(
            resolve(&store, &dir, Some("s.jsonl"), None),
            Capability::Unnamed
        );
        assert_eq!(Capability::Unnamed.as_str(), "unnamed");
    }

    /// **THE SHAPE QUESTION IS PRIOR TO THE FILE**, so a host nobody surveyed
    /// reports that rather than the weaker fact that its file is missing. The
    /// two are different repairs — a survey against a path — and reporting the
    /// one that is merely true would send a reader to the wrong one.
    #[test]
    fn an_unsurveyed_harness_outranks_an_absent_file() {
        let store = crate::fsio::memory::Memory::new();
        let dir = memory_root();
        assert!(matches!(
            resolve(
                &store,
                &dir,
                Some("no-such-transcript-here.jsonl"),
                Some(Harness::CodexCli)
            ),
            Capability::Unsurveyed(_)
        ));
    }

    /// The third state is its own answer, and it carries the pointer rather than
    /// the line (CLOUD-819). Absent and unreadable agree operationally and differ
    /// as facts, which is the whole reason `resolve` is total instead of raising.
    #[test]
    fn an_undecodable_line_resolves_to_unreadable_with_a_pointer() {
        let store = crate::fsio::memory::Memory::new();
        let dir = memory_root().join("batten-transcript-unreadable");
        store.create_dir_all_at(&dir).expect("fixture dir");
        store
            .write_at(dir.join("s.jsonl"), "{\"type\":\"user\"}\nnot json\n")
            .expect("fixture transcript");

        let Capability::Unreadable(pointer) =
            resolve(&store, &dir, Some("s.jsonl"), Some(Harness::ClaudeCode))
        else {
            panic!("an undecodable line is neither absent nor present");
        };
        assert!(pointer.contains("s.jsonl:2"), "names the line: {pointer}");
        assert!(!pointer.contains("not json"), "never the line: {pointer}");
        assert_eq!(Capability::Unreadable(pointer).as_str(), "unreadable");
    }

    /// The torn-append shape (measured on this repository's session): a record
    /// cut short with the next written onto the same line. Fails by: the whole
    /// parse aborting (every transcript rule off), the appended record dropped,
    /// or the torn line not recorded.
    #[test]
    fn a_torn_line_is_read_past_and_named() {
        let body = concat!(
            "{\"type\":\"user\"}\n",
            "{\"type\":\"system\",\"content\":[\"a\",\"b{\"type\":\"user\"}\n",
            "{\"type\":\"user\"}\n",
        );
        let stream = parse(body, "s.jsonl", RecordShape::Jsonl).expect("a torn line is read past");
        assert_eq!(stream.torn, [2]);
        assert!(
            parse(
                "{\"type\":\"user\"}\nnot json\n",
                "s.jsonl",
                RecordShape::Jsonl
            )
            .is_err()
        );
    }

    #[test]
    fn an_empty_session_id_is_none_never_some_empty() {
        let stream = parse(
            r#"{"type":"user","sessionId":""}"#,
            "t.jsonl",
            RecordShape::Jsonl,
        )
        .expect("parses");
        assert_eq!(stream.session, None);
    }

    #[test]
    fn a_declared_but_empty_path_is_refused_at_load() {
        assert!(
            validate(Some(&TranscriptConfig {
                path: Some(String::new()),
                ..TranscriptConfig::default()
            }))
            .is_err()
        );
        assert!(validate(Some(&TranscriptConfig::default())).is_ok());
        // No table at all is the ordinary case, not a finding.
        assert!(validate(None).is_ok());
    }

    #[test]
    fn a_turn_end_reason_is_a_typed_token_never_the_hosts_string() {
        let body = r#"{"type":"assistant","message":{"role":"assistant","content":[],"stop_reason":"end_turn"}}
{"type":"assistant","message":{"role":"assistant","content":[],"stop_reason":"tool_use"}}
{"type":"assistant","message":{"role":"assistant","content":[],"stop_reason":"max_tokens"}}
{"type":"assistant","message":{"role":"assistant","content":[],"stop_reason":"brand_new_token"}}"#;
        let reasons: Vec<StopReason> = parse(body, "t.jsonl", RecordShape::Jsonl)
            .expect("parses")
            .records
            .iter()
            .filter_map(|record| match record.event {
                Event::TurnEnd(reason) => Some(reason),
                _ => None,
            })
            .collect();
        assert_eq!(
            reasons,
            vec![
                StopReason::EndTurn,
                StopReason::ToolUse,
                // Two facts, two variants (CLOUD-1464). Truncation is the
                // host's ceiling; `Other` is a token this build has never seen,
                // and failing on the second would make every host release a red
                // gate.
                StopReason::Truncated,
                StopReason::Other,
            ]
        );
    }

    #[test]
    fn a_turn_with_no_stop_reason_yields_no_turn_end() {
        // Absent is not `Other`: a host that records nothing has said nothing,
        // and minting a reason here would manufacture the very field the
        // predicate reads.
        let stream = sample();
        assert!(
            !stream
                .records
                .iter()
                .any(|record| matches!(record.event, Event::TurnEnd(_))),
            "the captured sample carries no stop_reason"
        );
    }

    #[test]
    fn a_turn_end_follows_its_own_turn_boundary() {
        // The order is load-bearing for CLOUD-97's "last marker with no tool
        // call after it": a reason emitted before its boundary would sort the
        // stream against the sequence that actually happened.
        let stream = parse(
            r#"{"message":{"role":"assistant","content":[],"stop_reason":"end_turn"}}"#,
            "t.jsonl",
            RecordShape::Jsonl,
        )
        .expect("parses");
        assert!(matches!(
            stream.records.as_slice(),
            [
                Record {
                    event: Event::Turn(Role::Assistant, _),
                    ..
                },
                Record {
                    event: Event::TurnEnd(StopReason::EndTurn),
                    ..
                },
            ]
        ));
    }

    #[test]
    fn the_deny_code_is_the_one_exit_table_not_a_literal() {
        // Read from `ExitCode` rather than spelled `2`, so the two ends of the
        // contract — emitting a deny in `hook`, recognising one here — cannot
        // drift apart.
        assert_eq!(DENY_EXIT, 2);
    }
}
