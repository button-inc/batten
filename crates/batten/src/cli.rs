//! Parsing the command surface into the typed values `run` dispatches on.
//!
//! The surface itself is *not* defined here — it is one declaration in
//! [`crate::surface`], from which the live [`clap::Command`] tree is built
//! (house-style §11). This module owns the other half: turning the parsed
//! [`clap::ArgMatches`] into a typed [`Cli`], so dispatch stays an exhaustive
//! `match` over enums rather than a lookup on strings.
//!
//! The split is what keeps the tree honest. A verb's path, summary, effect, and
//! flags exist once, as data; adding one is adding a [`crate::surface_table::SURFACE`]
//! row plus the arm here that gives it a typed shape.
//! [`tests::every_leaf_verb_dispatches`] fails if a row ever ships without its
//! arm, so a declared command can never parse into `None` and silently succeed.

use clap::ArgMatches;

use crate::config_model::ReceiptKey;
use crate::config_model::Strictness;
use crate::config_model::{Field as HookFieldName, Harness};
use crate::surface;
use crate::surface_table::{SchemaSurface, SpecFormat};

/// The parsed invocation: the global flags plus the chosen command.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Cli {
    /// `--strictness`, when passed.
    ///
    /// `BATTEN_STRICTNESS` is the env equivalent, resolved by
    /// [`crate::resolve`] as its own layer rather than by `clap`, so `config
    /// show` can attribute the value to `env` or `flag` and not conflate them.
    pub strictness: Option<Strictness>,
    /// `--fail-on-warning`, promoting a warn-severity finding to a violation.
    ///
    /// One setting, not a per-verb flag: `BATTEN_FAIL_ON_WARNING` and the
    /// `fail_on_warning` key are the same setting, layered by
    /// [`crate::resolve`]. Raise-only and with no negative form, so a committed
    /// `true` cannot be turned off for a run.
    pub fail_on_warning: bool,
    /// `--config-from <ref>`, when passed: read the committed authority from
    /// this git ref instead of the working tree (CLOUD-31).
    pub config_from: Option<String>,
    /// `--config-in <dir>`, when passed: read the committed authority from this
    /// directory instead of the one being judged (CLOUD-1228).
    ///
    /// `BATTEN_CONFIG_IN` is the env equivalent, read by `clap` exactly as
    /// `BATTEN_CONFIG_FROM` is — both select a *source* rather than a value, so
    /// neither joins the layered chain [`crate::resolve`] attributes.
    pub config_in: Option<String>,
    /// The chosen command, or `None` for a bare invocation.
    pub command: Option<Command>,
}

/// `check`'s flags, which travel together because they narrow one run.
///
/// A payload struct rather than four fields on the variant: `check` is the verb
/// with the most flags, and grouping them keeps every dispatch site one line.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct CheckFlags {
    /// Emit findings as byte-stable JSON instead of pointer lines.
    pub json: bool,
    /// Run only the declared rows with these ids (CLOUD-1051, repeatable since
    /// CLOUD-1358).
    ///
    /// EMPTY is every applicable row, which is what `check` has always meant. An
    /// id naming no declared row is a usage error rather than a clean run over
    /// nothing, and that refusal is PER ID — see `select_rules`, where a typo
    /// riding along with a valid sibling is the case the arity opened.
    pub rule: Vec<String>,
    /// `--staged`: judge only what the git index holds differently from `HEAD`
    /// (CLOUD-519).
    pub staged: bool,
    /// `--since <rev>`: judge only what changed against this rev.
    ///
    /// Carried raw beside `staged` rather than pre-resolved into one scope,
    /// because the two are mutually exclusive and this module has no channel to
    /// refuse with — it maps `ArgMatches` to types and nothing else. The refusal,
    /// and the git read that turns either into a path set, both live where a
    /// `Result` and the repository root do.
    pub since: Option<String>,
}

/// `enforce`'s flags, which travel together for `CheckFlags`'s reason.
///
/// A payload struct rather than fields on the variant, and the shape is a
/// REPAIR rather than symmetry for its own sake. `Enforce` carried its flags
/// inline, so adding `--rule` to it was `enum_struct_variant_field_added` — a
/// major break `semver` refused, on a verb whose flag set is the one most likely
/// to grow again. `#[non_exhaustive]` on the enum does not reach a variant's
/// fields; only a named struct does. Paying the break once here is what stops
/// the next flag paying it again.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct EnforceFlags {
    /// Emit findings as byte-stable JSON instead of pointer lines.
    pub json: bool,
    /// Run only the declared row with this id, or every applicable row.
    ///
    /// The narrowing `check` has carried since CLOUD-1051, extended to the
    /// spawning verb for the one caller `check` cannot serve: a case whose
    /// SUBJECT is a `kind = "command"` row, and repeatable since CLOUD-1358.
    /// See `crate::surface_table::ENFORCE_RULE`.
    pub rule: Vec<String>,
    /// Judge only one half of the rows (step 13a): the tree half, receipted on
    /// the index, or the live half, run every time. `None` judges every row.
    /// See `crate::surface_table::ENFORCE_HALF`.
    pub half: Option<crate::surface_table::Half>,
    /// The refs whose merge base the tree half's receipt keys, which admits a
    /// `ratchet` row against one of them to the tree half (repeatable). See
    /// `crate::surface_table::ENFORCE_KEYED_BASE`.
    pub keyed_base: Vec<String>,
    /// Print the digest of the out-of-tree state the tree half reads, and judge
    /// nothing (step 13a). Only under `--half tree`. See
    /// `crate::surface_table::ENFORCE_INPUTS_DIGEST`.
    pub inputs_digest: bool,
}

/// The top-level subcommands.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Command {
    /// Run the applicable read-only gates against the repository.
    Check(CheckFlags),
    /// Run every configured rule, including kinds that execute a configured command.
    Enforce(EnforceFlags),
    /// Inspect configuration.
    Config {
        /// The chosen sub-verb.
        command: ConfigCommand,
    },
    /// Print the tool's own command spec.
    Spec {
        /// The output format for the spec.
        format: SpecFormat,
    },
    /// Fold a run's findings and blind spots into this tool's exit code
    /// (CLOUD-1718).
    Verdict {
        /// How many blocking findings the caller's run produced.
        findings: usize,
        /// How many subjects the caller could not read.
        unjudgeable: usize,
    },
    /// Report what an agent may do in this repository (CLOUD-1180).
    ShowAgent {
        /// Emit the data document rather than pointer lines.
        json: bool,
    },
    /// Diagnose whether Batten can run in this repository.
    Doctor {
        /// The chosen diagnosis: the bare report, or a focused sub-diagnostic.
        command: DoctorCommand,
    },
    /// Emit an artifact derived from the command spec.
    Generate {
        /// The chosen sub-verb.
        command: GenerateCommand,
    },
    /// Run a command — or a `:::` bundle — and report a pointer to what it wrote.
    Exec(ExecRequest),
    /// The recipes enabled presets ship and `[[codemod]]` rows declare.
    Codemod {
        /// The chosen sub-verb.
        command: CodemodCommand,
    },
    /// Captured command output, and the verbs that navigate it.
    Capture {
        /// The chosen sub-verb.
        command: CaptureCommand,
    },
    /// Dispatch a declared MCP call and hand back a reduction.
    Mcp {
        /// The chosen sub-verb.
        command: McpCommand,
    },
    /// Inspect and reclaim this repository's build tree.
    Target {
        /// The chosen sub-verb.
        command: TargetCommand,
    },
    /// Adjudicate a mediated tool call read from stdin.
    Hook {
        /// The harness whose payload to decode and whose decision channel to answer in.
        harness: Harness,
        /// `--instant <epoch>`: the clock a declared `max_age` is read against
        /// (CLOUD-1170), carried raw for `CheckFlags::since`'s reason — this
        /// module maps `ArgMatches` to types and has no channel to refuse with.
        ///
        /// `None` means the boundary reads its own clock, which is what it has
        /// always done, so no committed row changes meaning by this arriving.
        instant: Option<String>,
        /// `--show-input`: store the exact policy input this call produced and
        /// print its pointer (CLOUD-2696).
        show_input: bool,
        /// `--event <name>`: the host's event name, for a payload that names
        /// none (CLOUD-2700).
        event: Option<String>,
    },
    /// Print one allowlisted field of a hook payload read from stdin.
    HookField {
        /// The harness whose payload dialect to decode.
        harness: Harness,
        /// Which field to print.
        field: HookFieldName,
    },
    /// Verification receipts, keyed by SHA.
    Receipt {
        /// The chosen sub-verb.
        command: ReceiptCommand,
    },
    /// Inspect the thresholds and path sets this repository holds itself to.
    Policy {
        /// The chosen sub-verb.
        command: PolicyCommand,
    },
    /// What produced commits may carry about the tooling that made them.
    Attribution {
        /// The chosen sub-verb.
        command: AttributionCommand,
    },
    /// Worktrees and the work in them.
    Worktree {
        /// The chosen sub-verb.
        command: WorktreeCommand,
    },
    /// The out-of-tree findings store.
    State {
        /// The chosen sub-verb.
        command: StateCommand,
    },
    /// The out-of-tree verdict stores' write half (CLOUD-1265).
    Record {
        /// The chosen sub-verb.
        command: RecordCommand,
    },
    /// The append-only defect ledger.
    Defects {
        /// The chosen sub-verb.
        command: DefectsCommand,
    },
    /// Pinned tools this repository provisions.
    Provision {
        /// The chosen sub-verb.
        command: ProvisionCommand,
    },
    /// Lint an artifact against a declared schema.
    Lint {
        /// The chosen kind.
        command: LintCommand,
    },
    /// Take a vendored preset's modules into this repository (CLOUD-2290).
    Preset {
        /// The chosen sub-verb.
        command: PresetCommand,
    },
    /// Design-evidence claims and the integrity of the record behind them.
    Design {
        /// The chosen sub-verb.
        command: DesignCommand,
    },
    /// Write a starter `batten.toml` into the working directory.
    ///
    /// Appended rather than placed beside `generate`, where the surface groups
    /// it: this enum carries no `repr`, so a variant inserted in the middle
    /// shifts every later discriminant and `mise run semver` reads that as a
    /// break the crate would have to declare. Declaration order here is not a
    /// contract with anything — dispatch is an exhaustive match and the surface
    /// is `surface.rs`'s — so appending is free and declaring a breaking change
    /// for a cosmetic ordering would not be.
    Init {
        /// Report what would be written, writing nothing.
        dry_run: bool,
    },
    /// Record the findings that already exist, so only new ones fail.
    Baseline {
        /// Drop entries whose finding no longer exists, and ratchet reduced
        /// counts down. Two verbs' worth of behaviour behind one flag because
        /// both write the same artifact — see `crate::surface_table::PRUNE`.
        prune: bool,
        /// Report what would be recorded, writing nothing.
        dry_run: bool,
    },
    /// The shape a commit must take here.
    ///
    /// Appended rather than placed beside `attribution`, where the surface
    /// groups it, for the reason `Init` above states: this enum carries no
    /// `repr`, so a variant inserted in the middle shifts every later
    /// discriminant and `mise run semver` reads that as a break the crate would
    /// have to declare. Declaration order here is not a contract with anything —
    /// dispatch is an exhaustive match and the surface is `surface.rs`'s.
    Commit {
        /// The chosen sub-verb.
        command: CommitCommand,
    },
    /// Issued admissions — an override that is a record, not knowledge.
    ///
    /// Appended for the reason `Init` above states, and it is the same one every
    /// new variant here answers to: this enum carries no `repr`, so a variant
    /// placed beside its neighbours in the surface would shift every later
    /// discriminant and `mise run semver` would read that as a break the crate
    /// has to declare.
    Override {
        /// The chosen sub-verb.
        command: OverrideCommand,
    },
    /// The API-compatibility gate (CLOUD-1050), ported off `mise-tasks/semver.sh`.
    ///
    /// Appended for the reason `Override` above states, which this variant is the
    /// first to be judged by: `mise run semver` reads a shifted discriminant as a
    /// break the crate has to declare.
    Semver {
        /// The chosen sub-verb.
        command: SemverCommand,
    },
    /// The paired latency measurement (CLOUD-875), ported off
    /// `mise-tasks/perf-pair.sh` under CLOUD-1059's retirement campaign.
    ///
    /// Appended for the reason `Override` states and `Semver` was first judged
    /// by: a shifted discriminant reads as a break the crate has to declare.
    Perf {
        /// The chosen sub-verb.
        command: PerfCommand,
    },
    /// Repair a host's hook registrations.
    ///
    /// Appended AFTER `Perf`, for the reason `Semver` is the first to state and
    /// the first to be judged by: this enum carries no `repr`, so a variant
    /// placed beside its neighbours shifts every later discriminant and the
    /// compatibility gate reads that as a break the crate has to declare.
    ///
    /// `Perf` and this arrived on separate branches, each appended after
    /// `Semver`, which is the one shape that conflicts textually while both
    /// sides are individually correct. Resolved by ORDER OF LANDING — `Perf` is
    /// already on `main`, so it keeps the discriminant it landed with and this
    /// one takes the next.
    Wiring {
        /// The chosen sub-verb.
        command: WiringCommand,
    },
    /// The refinement gate over an issue's Ready block (CLOUD-1121), ported off
    /// `mise-tasks/ready-lint.sh`.
    ///
    /// Appended for the reason `Override` states: a shifted discriminant is a
    /// break the crate has to declare.
    Ready {
        /// The chosen sub-verb.
        command: ReadyCommand,
    },
    /// The pull-time claim gate (CLOUD-1121), ported off
    /// `mise-tasks/claim-check.sh`.
    Claim {
        /// The chosen sub-verb.
        command: ClaimCommand,
    },
    /// Other agent sessions this one dispatched (CLOUD-2826).
    Session {
        /// The chosen sub-verb.
        command: SessionCommand,
    },
    /// The green-verdict gate (CLOUD-1143), ported off
    /// `mise-tasks/checks-green.sh`.
    ///
    /// Appended for the reason `Override` states: a shifted discriminant is a
    /// break the crate has to declare.
    Checks {
        /// The chosen sub-verb.
        command: ChecksCommand,
    },
    /// The conditional poll (CLOUD-1143), ported off `mise-tasks/ci-wait.sh`.
    ///
    /// Appended for the same reason `Checks` is.
    Pr {
        /// The chosen sub-verb.
        command: PrCommand,
    },
    /// Mutation coverage over the declared gate set (CLOUD-1267), ported off
    /// `mise-tasks/mutant.sh` and `mise-tasks/mutant-census.sh`.
    ///
    /// Appended for the same reason `Checks` is: a shifted discriminant is a
    /// break the crate has to declare.
    Mutate {
        /// The chosen sub-verb.
        command: MutateCommand,
        /// `sweep --gate`: the gates this run judges, empty for the whole set.
        gates: Vec<String>,
    },
    /// The landing lease (CLOUD-1274), ported off `mise-tasks/land-lock.sh`.
    ///
    /// Appended for the same reason `Mutate` is: this enum carries no `repr`, so
    /// a variant placed beside its neighbours in the surface shifts every later
    /// discriminant and the compatibility gate reads that as a break the crate
    /// has to declare.
    Lease {
        /// The chosen sub-verb.
        command: LeaseCommand,
    },
    /// Whether this container matches what the repository declares (CLOUD-1324).
    ///
    /// Appended for the reason `Lease` above states, which every new variant
    /// here answers to: this enum carries no `repr`, so a variant placed beside
    /// its neighbours in the surface would shift every later discriminant and
    /// `mise run semver` would read that as a break the crate has to declare. It
    /// was written beside `Provision` first, which is where a reader looks for
    /// it, and `semver` said so.
    Startup {
        /// Run each failing row's declared repair, then re-decide its check.
        repair: bool,
        /// Run the session's setup task (CLOUD-2840).
        session: bool,
        /// Whether the data channel was asked for.
        json: bool,
    },
    /// The landing lap (CLOUD-1335, CLOUD-1338), beside `mise-tasks/land.sh`
    /// rather than replacing it.
    ///
    /// Appended for the reason `Lease` records: this enum carries no `repr`, so a
    /// variant placed beside its neighbours shifts every later discriminant and
    /// the compatibility gate reads that as a break the crate has to declare.
    ///
    /// AFTER `Startup` RATHER THAN BEFORE IT, and that ordering was decided by a
    /// rebase rather than chosen: both variants were written as the last one, and
    /// `Startup` is the one already on the landing target. Placing `Land` ahead of
    /// it would shift a discriminant that has already shipped, which is the exact
    /// break the paragraph above exists to avoid.
    Land {
        /// The chosen sub-verb.
        command: LandCommand,
    },
    /// The long-running-task registry (CLOUD-425), ported off
    /// `mise-tasks/task-registry.sh` and `mise-tasks/alive.sh`.
    ///
    /// Appended AFTER `Land` for the same reason every variant above it was
    /// appended at all: a shifted discriminant is a break the crate has to
    /// declare, and each of them is already on the landing target.
    Task {
        /// The chosen sub-verb.
        command: TaskCommand,
    },
    /// One task per clone (CLOUD-428), ported off `mise-tasks/singleton.sh`.
    ///
    /// Appended for the same reason `Checks` is.
    Singleton {
        /// The chosen sub-verb.
        command: SingletonCommand,
    },
    /// A subagent's filed-row review, on a host whose subagent event does not
    /// carry it (CLOUD-3003).
    Review {
        /// The chosen sub-verb.
        command: ReviewCommand,
    },
    /// The board sweep (CLOUD-186, CLOUD-1127), ported off
    /// `mise-tasks/landed-check.sh`.
    ///
    /// Appended for the same reason `Checks` is: a shifted discriminant is a
    /// break the crate has to declare, and every variant above is already on
    /// the landing target.
    Landed {
        /// The chosen sub-verb.
        command: LandedCommand,
    },
    /// The adopted gate runner's surface contract (CLOUD-947).
    ///
    /// Appended for the reason `Override` states: a shifted discriminant is a
    /// break the crate has to declare, and every variant above is already on
    /// the landing target.
    Hk {
        /// The chosen sub-verb.
        command: HkCommand,
    },
    /// What continuous integration needs of a change (CLOUD-398).
    ///
    /// APPENDED LAST, for the reason every enum here records: no `repr`, so a
    /// variant beside its siblings shifts every later discriminant and
    /// `mise run semver` reads that as a break the crate has to declare.
    Ci {
        /// The sub-verb selected.
        command: CiCommand,
    },
    /// Whether a release is installable as it says it is (CLOUD-65).
    ///
    /// APPENDED LAST, for the reason above.
    Release {
        /// The sub-verb selected.
        command: ReleaseCommand,
    },
    /// What a capability costs an agent's context (CLOUD-119).
    ///
    /// APPENDED LAST, for the reason above.
    Bench {
        /// The sub-verb selected.
        command: BenchCommand,
    },
    /// The step cache (CLOUD-424), retiring `[tasks.step-receipt]` (CLOUD-843).
    ///
    /// This and the four below are APPENDED LAST, for the reason above.
    Step {
        /// The sub-verb selected.
        command: StepCommand,
    },
    /// The SPDX and `CycloneDX` inventories, retiring `[tasks.sbom]` (CLOUD-843).
    Sbom(SbomRequest),
    /// The release build and archive, retiring `mise-tasks/dist.sh` (CLOUD-843).
    Dist(DistRequest),
    /// The board discipline, retiring `mise-tasks/graph-check.sh` and its two
    /// citation siblings (CLOUD-843, CLOUD-1221).
    Board {
        /// The sub-verb selected.
        command: BoardCommand,
    },
    /// What this repository declares it is retiring, counted (CLOUD-843).
    Census {
        /// The sub-verb selected.
        command: CensusCommand,
    },
    /// Write the committed derivations of the command surface (CLOUD-1991).
    ///
    /// APPENDED LAST, for the reason above.
    Artifacts {
        /// The sub-verb selected.
        command: ArtifactsCommand,
    },
    /// This binary's identity against a config's engine pin (CLOUD-2061).
    ///
    /// APPENDED LAST, for the reason above.
    Engine {
        /// The sub-verb selected.
        command: EngineCommand,
    },
    /// Tests judged against their base revision (CLOUD-2090).
    ///
    /// APPENDED LAST, for the reason above.
    Test {
        /// The sub-verb selected.
        command: TestCommand,
    },
    /// Forge events into the hook surface (CLOUD-2690).
    ///
    /// APPENDED LAST, for the reason above.
    Forge {
        /// The sub-verb selected.
        command: ForgeCommand,
    },
    /// The crate's module graph (CLOUD-2789): the size of its largest cycle.
    ///
    /// APPENDED LAST, for the reason above.
    Modules {
        /// The sub-verb selected.
        command: ModulesCommand,
    },
}

/// The `modules` sub-verbs (CLOUD-2789).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ModulesCommand {
    /// Print every module-graph metric of `root` as one record line
    /// (CLOUD-2821).
    Metrics {
        /// The source root, the directory holding `lib.rs`.
        root: String,
    },
    /// Move a closed set of crate-root modules into a new sibling package
    /// (CLOUD-2812).
    Cut {
        /// The package directory cut from.
        from: String,
        /// The new package's name.
        name: String,
        /// The crate-root modules that move.
        modules: Vec<String>,
        /// Print the plan and write nothing.
        dry_run: bool,
    },
    /// Hold every root the record names to its recorded metrics, tightening
    /// the record on improvement (CLOUD-2821).
    Ratchet {
        /// The record file, one `<root> <metrics>` line per root.
        record: String,
        /// Never write: a record looser than the tree is refused too.
        check: bool,
    },
}

/// `batten forge`'s sub-verbs.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ForgeCommand {
    /// One forge event payload on stdin, normalized, deduplicated and run
    /// through the same handlers and rules as a harness hook (CLOUD-2690).
    Intake {
        /// The `X-GitHub-Event` name a webhook body arrived under.
        event: Option<String>,
        /// `wake`: stdin is a harness user-prompt-submit payload.
        from: Option<String>,
    },
    /// One round from the first available `[[forge.source]]`, or a loop every
    /// N seconds registered with `task` (CLOUD-2693).
    Poll {
        /// The interval, in whole seconds above 0.
        every: Option<String>,
    },
}

/// Subcommands of `test` (CLOUD-2090).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum TestCommand {
    /// Run each modified test's base form against HEAD.
    Replay {
        /// The revision the branch is judged against.
        base: String,
        /// Emit the findings as one JSON document.
        json: bool,
        /// Judge only removed tests, without building (CLOUD-2789).
        structural: bool,
    },
    /// Print the nextest filter of every case a diff can affect (CLOUD-2904).
    Select {
        /// The revision the working tree is diffed against.
        base: String,
        /// Emit the filter as one JSON document.
        json: bool,
    },
}

/// Subcommands of `engine` (CLOUD-2061).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum EngineCommand {
    /// Print this tree's source digest.
    Digest,
    /// Record this tree's source digest beside the running binary.
    Stamp,
    /// Print the release pin's cached binary, fetching it on a miss
    /// (CLOUD-2983).
    Path,
    /// Move the config's release pin forward to the latest release, then
    /// install it (CLOUD-2287).
    Update,
    /// Set or refresh the config's pin (CLOUD-2063).
    Pin {
        /// A release tag, `source`, or `version`; `None` refreshes a source pin.
        value: Option<String>,
        /// Report whether the pin would change, writing nothing.
        check: bool,
        /// Refuse a release pin, writing nothing: the guard ahead of a tree
        /// build (CLOUD-2840).
        require_source: bool,
    },
    /// The landing gate over the pin (CLOUD-2063).
    Gate {
        /// Workflows whose command lines run the released binary.
        lanes: Vec<String>,
        /// The lap that lands: a dev pin is refused as a source pin is
        /// (CLOUD-2903).
        landing: bool,
    },
    /// Install the engine the pin names: the generated bootstrap's last step,
    /// and an installed engine's repair (CLOUD-2203, CLOUD-2287).
    Install,
    /// The pin against the latest published release (CLOUD-2279).
    Outdated {
        /// The session's notice: once per TTL, always exit 0.
        notice: bool,
        /// The record family to write the freshness line into.
        record: Option<String>,
        /// More releases behind than this is stale.
        max_releases: Option<String>,
        /// More days behind than this is stale.
        max_days: Option<String>,
    },
    /// `[tools]` against each tool's latest release, through `mise outdated`
    /// (CLOUD-2980).
    ToolsOutdated {
        /// Comma-separated tool names, spelled as `[tools]` spells them, that
        /// are held back on purpose.
        held: String,
    },
}

/// Subcommands of `artifacts` (CLOUD-1991).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ArtifactsCommand {
    /// Write each derivation the caller names, into the path it names.
    Write(ArtifactsWrite),
}

/// Where `artifacts write` puts each derivation.
///
/// Every field is optional and `None` writes none of that kind; a request naming
/// none is a usage error rather than a quiet success. The PATHS are the caller's,
/// never the engine's: where a consumer commits its completions, pages and
/// schemas is that consumer's fact (non-negotiable rule 1).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct ArtifactsWrite {
    /// The directory the three completion scripts are written into.
    pub completions: Option<String>,
    /// The directory the man pages are written into, cleared of stale pages.
    pub man: Option<String>,
    /// The directory the four JSON Schemas are written into.
    pub schema: Option<String>,
    /// The file the markdown CLI reference is written to.
    pub reference: Option<String>,
}

/// Subcommands of `step` (CLOUD-424, CLOUD-843).
///
/// Three arms over one key: `check` and `record` are the pair a caller brackets a
/// step with, `run` is that bracket composed so the caller writes no shell around
/// it. The step's inputs and tools are the consumer's step table, never an
/// argument — a caller that could hand over its own input list could key a
/// receipt to files the step never read.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum StepCommand {
    /// Say `hit` or `miss`, and remember the key a `record` must match.
    Check {
        /// The step's declared name.
        step: String,
        /// The extra values the key depends on, in the order written.
        args: Vec<String>,
    },
    /// Record the step's receipt, refusing when the inputs moved since `check`.
    Record {
        /// The step's declared name.
        step: String,
        /// The extra values the key depends on, in the order written.
        args: Vec<String>,
    },
    /// Run the step's command on a miss, and record on a zero exit.
    Run {
        /// The step's declared name.
        step: String,
        /// The extra values the key depends on, in the order written.
        args: Vec<String>,
        /// How many partitions a journaled nextest miss runs in (CLOUD-2843),
        /// as written; the verb parses it, so a bad value is its usage error.
        shards: Option<String>,
        /// A nextest filterset: run only these cases of a journaled row,
        /// sealing their passes and minting no step receipt (plan step 1).
        select: Option<String>,
        /// What follows `--`, verbatim: the command for a row with no `run`,
        /// the paths for a `${FILES}` row, or empty to run the row's `run`.
        command: Vec<String>,
    },
    /// Say whether every required CI check passed locally at `HEAD` or is
    /// exempt (CLOUD-2788).
    Cover,
    /// Say whether any receipted step's recorded run cost is below its recorded
    /// key cost (CLOUD-3044, A9b).
    Costs,
    /// Print one `base <path> <id>` line per pathspec, or the commit log, at
    /// the lap's base (CLOUD-2787, CLOUD-2973): a two-tree step's base half.
    Base {
        /// Whether the commit log over the lap's range is asked, not paths.
        log: bool,
        /// The pathspecs whose content ids at the lap's base are printed.
        paths: Vec<String>,
    },
    /// Print the lap's base commit (CLOUD-2973).
    LapBase,
    /// Print the sorted `env` lines a declared environment keys (CLOUD-2786):
    /// a step's environment half, declared as a `tools` entry.
    Env {
        /// Names the patterns match that are never keyed, in the order written.
        exclude: Vec<String>,
        /// The names, or `PREFIX*` patterns, whose variables are keyed.
        patterns: Vec<String>,
    },
    /// Print the presence lines a step's probed pathspecs select (CLOUD-2835):
    /// what a step only probes, declared as a `tools` entry.
    Exists {
        /// The pathspecs whose index paths are printed, never their bytes.
        specs: Vec<String>,
    },
    /// Print the digests of the config parts a step reads (CLOUD-2960): how
    /// the config reaches a key, declared as a `tools` entry.
    Config {
        /// The parts, by top-level name; empty for every part.
        parts: Vec<String>,
    },
    /// Run groups' rows as graphs, one group after another (CLOUD-2785).
    Graph {
        /// The groups, in order, each `NAME` or `NAME=N` (CLOUD-2789).
        groups: Vec<String>,
        /// At most this many rows at once, as written; `None` is no bound. The
        /// verb parses it, so a bad value is its usage error with a reason.
        jobs: Option<String>,
        /// Run over the index's bytes, not the working tree's (CLOUD-2974).
        staged: bool,
        /// Run as a git hook: only the first group counts (CLOUD-2974).
        hook: bool,
    },
}

/// `sbom`'s flags, as a payload struct for `CheckFlags`' reason: a flag added
/// later is a field on a `#[non_exhaustive]` struct rather than a break.
///
/// `sbom` never imports it: `lib.rs` hands the fields to [`crate::sbom::Options`],
/// so the verb's module reaches nothing `cli` reaches (`module_closure`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct SbomRequest {
    /// Print the asset names and scan nothing.
    pub names: bool,
    /// Inventory this built binary instead of the tree.
    pub binary: Option<String>,
    /// The triple the binary was built for, which names its asset.
    pub target: Option<String>,
    /// Where to write the documents, instead of the declared directory.
    pub out_dir: Option<String>,
    /// Derive twice into scratch and record the reduction (CLOUD-843).
    pub record: bool,
    /// Derive into scratch and record the checker's answers (CLOUD-843).
    pub conformance: bool,
}

/// `dist`'s arguments, as a payload struct for [`SbomRequest`]'s reason.
///
/// `dist` never imports it: `lib.rs` passes the three fields, so the verb's
/// module reaches nothing `cli` reaches (`module_closure`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct DistRequest {
    /// The target triple to build.
    pub target: String,
    /// Print the asset stem and build nothing.
    pub stem: bool,
    /// `cargo`, `cross` or `zigbuild`; absent is `cargo`.
    pub build_tool: Option<String>,
}

/// Subcommands of `board` (CLOUD-843).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum BoardCommand {
    /// Refuse a lying board and print the ready frontier.
    Check {
        /// Issue keys to read out of the capture store; empty reads stdin.
        issues: Vec<String>,
        /// Judge the payloads' Ready-block citations against the tree instead
        /// of the graph (retiring `mise-tasks/ready-cites-check.sh`).
        cites: bool,
        /// Judge the tree's clause citations against the payloads instead of
        /// the graph (retiring `mise-tasks/spec-ref-check.sh`).
        refs: bool,
    },
    /// Run every declared board gate over one payload set and report the set
    /// (CLOUD-825), retiring `[tasks.board-sweep]` (CLOUD-843).
    Sweep {
        /// Issue keys to read out of the capture store; empty reads stdin.
        issues: Vec<String>,
    },
}

/// Subcommands of `census` (CLOUD-843).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CensusCommand {
    /// Count every shell line in the declared homes.
    Shell {
        /// Emit the census as byte-stable JSON instead of pointer lines.
        json: bool,
    },
}

/// Subcommands of `record census` (CLOUD-451, retiring `[tasks.reclaim-census]`).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum RecordCensusCommand {
    /// Append a landing's beat (`h`) or its deliberate stop (`x`).
    Note {
        /// `h` or `x`, as the caller wrote it; the verb refuses anything else.
        kind: String,
        /// Why the loop stopped, beside an `x`.
        reason: Option<String>,
    },
    /// Record this container's boot, once.
    RecordBoot,
    /// Say whether the previous container was replaced mid-landing.
    Report {
        /// Record that this boot's verdict was read, and stay silent after.
        once: bool,
    },
    /// Count every recorded replacement by what it interrupted.
    Tally,
}

/// Subcommands of `hk`.
///
/// Two verbs and two effects, which is the row's own specification: the
/// generator WRITES the committed projection and the gate READS it. A single
/// verb with a `--check` flag would have made the effect an argument, and
/// house-style §5 declares an effect per command rather than per invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum HkCommand {
    /// Regenerate the committed projection from the pinned binary.
    Contract,
    /// Record what this session resolved, once per contract digest.
    Observe {
        /// The host's session identifier, where it supplies one.
        session: Option<String>,
    },
    /// Print the runner's plan for one surface (CLOUD-2904): the bytes a
    /// fixture of the runner's own answer is captured from.
    Plan {
        /// `check`, `fix` or `pre-commit`.
        surface: String,
    },
    /// Report how the committed projection and the live plan differ.
    ///
    /// No data channel: the answer is a pointer per drifted step, one per line,
    /// which is `landed`'s shape and for `landed`'s reason — a `-J` document
    /// must be emitted unconditionally, and the arms that cannot look have no
    /// document to emit.
    Drift,
}

/// Subcommands of `singleton`.
///
/// No `hold`: this process cannot hold anything, because it exits immediately.
/// `acquire` and `release` act on the CALLER's behalf and the caller's exit trap
/// owns the release, exactly as `land-lock`'s verbs act for the `land` that
/// invoked them. There is no `detach`: a process started past the harness is
/// invisible to it and dies with the container (CLOUD-1731's per-turn run,
/// retired).
/// `batten review`'s leaves (CLOUD-3003).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReviewCommand {
    /// Record the reviewer's JSON document from stdin.
    Submit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SingletonCommand {
    /// Take a task's lock for a pid, or report who holds it.
    Acquire {
        /// The task's name, which is what the lock is keyed by.
        task: String,
        /// The process the lock is being taken FOR — the caller, never this one.
        pid: String,
        /// Milliseconds between the two sightings a reclaim requires.
        recheck_ms: Option<String>,
    },
    /// Drop a task's lock, whether or not it was ever taken.
    Release {
        /// The task's name.
        task: String,
    },
}

/// Subcommands of `land`.
///
/// THE LAP IS fetch → replay → verify → push → wait → fast-forward, and four of
/// those are here. The fast-forward comment stays in the consumer's lander until
/// it lands beside these, so this is a parallel capability rather than a
/// cut-over. A bare verb with no sub-command would have to be widened into this
/// shape later, which is a surface break for a change that adds a capability.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum LandCommand {
    /// Advance the base and replay this branch onto it, recording the outcome.
    Replay {
        /// The remote reference to replay onto; `None` is the declared trunk.
        reference: Option<String>,
        /// Paths whose conflict is resolved in the WORKTREE (CLOUD-1586).
        ///
        /// **On this verb and never on `lap`.** A lap runs unattended, so a
        /// resolution it could apply would be one nobody looked at — the
        /// auto-resolution `gitwrite`'s header refuses. Naming a path here is a
        /// person saying *I merged this by hand*, which is the loop's one human
        /// stop being taken rather than skipped.
        resolve: Vec<String>,
        /// Write a candidate per conflicted path a known shape covers
        /// (CLOUD-1956). Never applied: `--resolve` stays the only act that is.
        propose: bool,
    },
    /// Ask whether this head is green and whether its base still holds, and act
    /// on whichever answers first.
    Wait {
        /// The remote reference whose movement makes this head stale; `None` is
        /// the declared trunk.
        reference: Option<String>,
    },
    /// Push this branch to its own ref under receive-pack's compare-and-swap.
    ///
    /// NO POSITIONAL, because the ref is not a choice: a lap pushes the branch
    /// it is on, and a reference argument here would let a caller push this
    /// head somewhere the rest of the lap is not looking.
    Push,
    /// Run the consumer's own gate over this head and record what it said.
    ///
    /// NO POSITIONAL EITHER, and for a sharper reason than `push`'s: the
    /// command is the CONSUMER's — `mise run verify` here, something else
    /// elsewhere — so it arrives from the environment rather than from argv.
    /// A flag would put a second spelling of one name on the surface, and the
    /// two would drift.
    Verify,
    /// Advise a gate run outside the lap on a committed, pushed head that `land`
    /// is the next step and reuses this run's receipt (CLOUD-2707). Never
    /// refuses: verifying without landing is legitimate. A consumer's gate names
    /// this as an early step.
    Placed,
    /// Ask the fast-forward bot to land this head, and read the answer keyed to
    /// that request.
    ///
    /// NO POSITIONAL, for `verify`'s reason one step further out: the pull
    /// request is a fact about this branch that the forge already holds, and the
    /// workflow whose runs carry the verdict is the CONSUMER's — so both are
    /// resolved rather than typed. A number on argv would let a lap ask one pull
    /// request to land while every other step is looking at another.
    FastForward,
    /// Whether `$HEAD_SHA` is the commit `$COMMENT_BODY`'s directive names.
    HeadIs,
    /// Drive the whole lap — replay, verify, push, wait, fast-forward — and lap
    /// again on every refusal that a rebase would clear.
    ///
    /// **THE LOOP IS A SUB-VERB RATHER THAN THE BARE NOUN**, on the reason the
    /// enum's own header gives: a bare `batten land` would have to be widened
    /// into this shape later, and that is a surface break for a change that adds
    /// a capability. It is also the honest spelling — the five steps above are
    /// reachable individually on purpose, and the loop is one more thing you can
    /// ask for rather than the only thing.
    ///
    /// **A CALLER WHO HAND-STEPS THIS BURNS LAPS EVERY GATE PASSES.** The loop
    /// re-verifies and re-waits per lap because a rebase mints a new SHA and the
    /// receipts keyed to the old one are gone; stepping it yourself pays that
    /// cost without the rebase that earns it. Measured on the predecessor, trunk
    /// advanced 27 commits during one hand-run `verify`.
    Lap {
        /// The remote reference this lap lands onto; `None` is the declared trunk.
        reference: Option<String>,
        /// Stop at the first final verify, never leasing, pushing or readying
        /// (CLOUD-2783).
        hold: bool,
    },
    /// Is this head built on the CURRENT tip of the reference, so its pull
    /// request can fast-forward-land (CLOUD-1991)?
    ///
    /// APPENDED LAST, for the reason every enum here records. The question the
    /// `linear-check` task body asked in shell — fetch the trunk, compare the
    /// merge base — asked through the fetch a lap already makes.
    Linear {
        /// The remote reference the head must be built on; `None` is the declared
        /// trunk.
        reference: Option<String>,
    },
    /// Hold this lap's per-stage metrics to their ratchets; a lap worse than
    /// one is checked against the real conformance fixtures (CLOUD-3123).
    /// APPENDED LAST, for the reason every enum here records.
    Corpus {
        /// Commit this lap's metrics, tightening each ratchet.
        write: bool,
        /// The consumer's conformance cases file.
        cases: Option<String>,
        /// The trunk reference a ratchet may not loosen against.
        against: Option<String>,
        /// The consumer's fixture runner.
        runner: Vec<String>,
    },
}

/// Subcommands of `mutate`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum MutateCommand {
    /// Apply every declared mutation and report the ones its suite did not
    /// catch.
    Sweep,
    /// Report every gate that is neither enforced nor carrying a filed
    /// exemption, in both directions.
    Census,
    /// Run cargo-mutants over the change, on as many jobs as this machine holds.
    Cargo,
}

/// Subcommands of `task`.
///
/// The three push verbs are separate rather than one verb with a `--kind`:
/// `phase`, `tick` and `sig` answer different questions (CLOUD-499), and a
/// caller that can name the wrong one in a string can push the wrong one
/// silently.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum TaskCommand {
    /// Wait five seconds and exit: a backgrounded call that outlives the turn.
    Wake,
    /// Record that a task has started.
    Register {
        /// The task's name, as its callers know it.
        task: String,
        /// The process the record is keyed by.
        pid: String,
        /// What it is doing. `None` is `starting`.
        phase: Option<String>,
    },
    /// Record what a registered task is now doing.
    Phase {
        /// The process the record is keyed by.
        pid: String,
        /// The phase word.
        value: String,
    },
    /// Record that a task's loop went round.
    Tick {
        /// The process the record is keyed by.
        pid: String,
        /// The iteration token.
        value: String,
    },
    /// Record that the world a task is watching moved.
    Sig {
        /// The process the record is keyed by.
        pid: String,
        /// The reading token.
        value: String,
    },
    /// Print one field of one record.
    Read {
        /// The process the record is keyed by.
        pid: String,
        /// The field to print.
        field: String,
    },
    /// Drop a task's record.
    Unregister {
        /// The process the record is keyed by.
        pid: String,
    },
    /// Report what is running and what crashed, deleting nothing.
    Alive {
        /// Where this consumer keeps its task programs, where the config's
        /// `[task] program_root` declares none (CLOUD-2370, transitional).
        program_root: Option<String>,
        /// The epoch second ages are measured against. `None` reads the
        /// boundary clock, which is today's behaviour exactly.
        instant: Option<String>,
    },
}

/// Subcommands of `pr`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PrCommand {
    /// Poll a head's check runs until the required set answers.
    Watch {
        /// The commit whose checks are read.
        sha: String,
        /// The repository, in whatever spelling the forge's client resolves.
        repo: Option<String>,
        /// Seconds between requests — a floor the server may raise. Carried as
        /// written, because a value that is not a number is a usage error and
        /// parsing it here would have to spell that as `None`, which is the
        /// spelling for "not given".
        interval: Option<String>,
        /// The program that records the two progress signals.
        progress: Option<String>,
        /// The identity that recorder keys on.
        progress_id: Option<String>,
        /// The names that carry a verdict about this repository.
        required: String,
        /// The names for which no run at all is a legitimate reading.
        absent_ok: Option<String>,
        /// The conclusions that constitute an answer.
        answered: String,
        /// The fan-in whose failure a cancelled sibling can manufacture.
        fanin: Option<String>,
    },
    /// The tracker row a bot's pull request implies, written nowhere.
    Derive {
        /// The pull request to describe.
        pr: String,
    },
    /// Open the mirror issue that row is filed as.
    File {
        /// The pull request to file for.
        pr: String,
    },
    /// Write the closing key into the pull request's body.
    Link {
        /// The pull request whose body is rewritten.
        pr: String,
        /// The tracker key it should close.
        key: String,
    },
    /// File and link, doing whatever this tick can.
    Ensure {
        /// The pull request this tick is about.
        pr: String,
    },
    /// Whether the body still closes a key, asked at the last moment.
    Closes {
        /// The pull request to re-read.
        pr: String,
    },
    /// Drop, attest, or record the reading of this session's webhook
    /// subscription to a pull request (CLOUD-843).
    Unsubscribed(UnsubscribedRequest),
}

/// Subcommands of `checks`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ChecksCommand {
    /// Decide whether a reading says this head is green.
    Green {
        /// The names that carry a verdict about this repository.
        required: String,
        /// The names for which no run at all is a legitimate reading. Absent is
        /// the STRICT direction — every roster name must be present.
        absent_ok: Option<String>,
        /// The conclusions that constitute an answer.
        answered: String,
        /// The fan-in whose failure a cancelled sibling can manufacture. Absent
        /// leaves every failure manufacturable, which is the safe default.
        fanin: Option<String>,
        /// The commit whose check runs are read from the forge. Absent means the
        /// reading comes on stdin, the verb's original shape (CLOUD-843).
        sha: Option<String>,
        /// The repository to read, in the forge client's own spelling; only
        /// meaningful beside `sha`.
        repo: Option<String>,
        /// Emit the verdict on the structured channel.
        json: bool,
    },
}

/// Subcommands of `landed`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum LandedCommand {
    /// Sweep a board for columns that contradict git and the forge.
    Check {
        /// `<CLOUD-id>` lines a commit on the trunk CLOSES.
        ///
        /// The first arm of the landedness disjunction, and the one this verb
        /// shipped unable to receive (CLOUD-1458). The caller runs
        /// `claimed-keys --closing-only` over `main`'s log and hands the answer
        /// over; the engine never re-decides claim-versus-mention, because a
        /// second copy of that predicate is what CLOUD-378 was filed for.
        ///
        /// Absent-is-empty rather than could-not-look, and the asymmetry with
        /// `merged_prs` is deliberate: this arm is the 3% one, so a caller with
        /// no closing-key reading still has the majority arm, while a caller
        /// with no merged-PR reading has almost nothing and must be refused.
        claimed: Option<String>,
        /// `<CLOUD-id><TAB><pr-number>` lines for MERGED pull requests.
        ///
        /// Absent is exit 2 rather than an empty set, and the direction is the
        /// whole reliability of the gate: only 3% of this repository's commits
        /// carry a closing keyword, because fast-forward landing puts it in the
        /// PR body — so deciding on commits alone would report a clean column
        /// it never checked.
        merged_prs: Option<String>,
        /// `<CLOUD-id><TAB><ref>` lines the caller ASSERTS carry the work.
        ///
        /// Optional and absent-is-empty, unlike `merged_prs`: absent there
        /// silently halves a disjunction, absent here is "no assertions", which
        /// is the ordinary case and cannot manufacture a false green.
        landed_by: Option<String>,
        /// `<CLOUD-id>` lines a PR body declined with `DO-NOT-CLOSE`.
        declined: Option<String>,
    },
    /// Sweep a board for claims nobody is serving (CLOUD-1513).
    ///
    /// Appended rather than inserted, for the reason the parent enum's own
    /// comment gives: the crate has no `repr`, so a shifted discriminant is a
    /// break `batten semver check` reads as one.
    Abandoned {
        /// `<CLOUD-id>` lines a commit on the trunk CLOSES.
        claimed: Option<String>,
        /// `<CLOUD-id><TAB><pr-number>` lines, one per key a MERGED PR closed.
        merged_prs: Option<String>,
        /// `<CLOUD-id><TAB><ref>` lines the caller ASSERTS carry the work.
        landed_by: Option<String>,
        /// Branch names the remote carries, one per line.
        ///
        /// Evidence rather than a spawn, which is what keeps this arm on the
        /// read-only allowlist.
        refs: Option<String>,
        /// The instant the idle bound is measured against, ISO-8601.
        ///
        /// Absent is now. Supplied so the same board at the same instant yields
        /// the same bytes, which a clock READ can never do.
        instant: Option<String>,
        /// Days a claim may be idle before it reads as abandoned.
        max_idle_days: Option<String>,
        /// Acquire every evidence arm no file was named for: the keys the
        /// trunk's history closes, the keys merged pull requests close, and the
        /// branches the remote carries (CLOUD-843, retiring
        /// `[tasks.in-progress-drain]`'s gather).
        gather: bool,
    },
}

/// Subcommands of `ready`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReadyCommand {
    /// Lint one issue's Ready block.
    Lint {
        /// Resolve the payload from the capture store under this key instead of
        /// reading stdin. **Never a fallback**: a resolve that fails is
        /// could-not-look, because dropping through to an empty stdin would
        /// report a refined issue as carrying no block at all.
        issue: Option<String>,
        /// Emit the findings on the structured channel.
        json: bool,
    },
}

/// Subcommands of `session`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SessionCommand {
    /// Wait until a child is done, dead or never started (CLOUD-2826).
    Watch {
        /// The declared MCP server the session toolbox answers on.
        server: String,
        /// The sessions to watch; empty watches the unarchived children.
        sessions: Vec<String>,
    },
    /// Run a child's recorded goal Check at its branch tip and record the
    /// receipt the archive gate reads (CLOUD-3140).
    Verify {
        /// The dispatched session whose goal Check runs.
        session: String,
    },
}

/// Subcommands of `claim`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ClaimCommand {
    /// The issue keys this branch CLAIMS, as distinct from those it mentions.
    Keys {
        /// The head branch, standing in for source 2.
        branch: Option<String>,
        /// The pull request title, also source 2.
        title: Option<String>,
        /// Commit messages, standing in for sources 1 and 3.
        log: Option<String>,
        /// Answer from a closing keyword alone.
        closing_only: bool,
        /// Answer from the first key of each `Refs:` trailer alone.
        refs_first_only: bool,
    },
    /// The keys merged pull request bodies CLOSE, as `<key>\t<number>` rows.
    Merged {
        /// The most pull requests to read before the answer is truncated.
        limit: Option<String>,
    },
    /// Judge a set of payloads and mint the receipt when they are pullable.
    Check {
        /// Claim over the competitor refusals, recording what was overridden.
        takeover: bool,
        /// Skip the refinement-sequence rules, recorded as a bypass.
        bypass_sequence: bool,
        /// Re-key an orphaned receipt onto this branch instead of judging.
        adopt: bool,
        /// Which orphan to adopt, where more than one is stranded.
        adopt_from: Option<String>,
        /// Resolve the payload from the capture store under this key.
        issue: Option<String>,
        /// Emit the refusals on the structured channel.
        json: bool,
    },
    /// Attest a bot branch from the lane's public facts.
    ///
    /// No payload and no flags at all, for `Carry`'s reason below: the subject is
    /// the branch this checkout is on and the pull request the forge says is open
    /// for it, so there is nothing for a caller to supply.
    Bot,
    /// Refuse a claim a different open pull request already carries.
    ///
    /// No flags, for `Bot`'s reason above: the subject is this checkout's HEAD
    /// and the pull requests the forge says are open, so there is nothing for a
    /// caller to supply. That is load-bearing here rather than merely tidy — the
    /// program this replaces let the SUBJECT go unresolved (`gh pr view` with no
    /// branch to read) and carried on with an empty self, which is how a branch
    /// came to race its own pull request.
    Race,
    /// Attest that this branch only carries licence rows forward.
    ///
    /// No payload and no flags but `--json`: the subject is the branch's own diff
    /// against its merge base, so there is nothing for a caller to supply and
    /// nothing it could choose. That is the point — a caller that could name its
    /// own subject could name one that is derivable while changing another.
    Carry {
        /// Emit the refusal on the structured channel.
        json: bool,
    },
}

/// Subcommands of `semver`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum SemverCommand {
    /// Compare this branch's public API against a baseline.
    Check {
        /// The rev to measure against. `None` is the declared trunk.
        baseline: Option<String>,
        /// The bump being claimed. `None` is `patch`, which is the honest claim
        /// below `0.1.0` because release-plz bumps the patch whatever the commit
        /// type says.
        release_type: Option<String>,
        /// The package compared. `None` is `batten`.
        package: Option<String>,
    },
}

/// Subcommands of `perf`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum PerfCommand {
    /// Measure this branch and its merge base back to back on one machine.
    Pair {
        /// Measure HEAD against itself, so the ratio is the noise floor rather
        /// than a comparison. It is how `perf-compare`'s threshold was derived,
        /// and the flag exists so that floor stays re-measurable.
        null: bool,
    },
    /// Measure this binary's invocation cost on every path, absolutely
    /// (CLOUD-207, ported off `mise-tasks/perf.sh`).
    ///
    /// **Appended rather than placed beside `Pair`**, for the reason `Semver`
    /// states on the parent enum: this enum carries no `repr`, so a variant
    /// inserted among its neighbours shifts every later discriminant.
    Measure,
    /// Append a measurement to the trunk's series in git notes (CLOUD-172,
    /// ported off `mise-tasks/perf-record.sh`).
    ///
    /// **Appended rather than placed beside `Measure`**, for the reason the
    /// parent enum states: no `repr`, so a variant inserted among its
    /// neighbours shifts every later discriminant.
    Record,
    /// Decide the ratio over a paired measurement read on stdin (CLOUD-1163
    /// unit 10, ported off `mise-tasks/perf-compare.sh`).
    ///
    /// **Appended rather than placed beside `Pair`**, for the reason `Semver`
    /// states on the parent enum: this enum carries no `repr`, so a variant
    /// inserted among its neighbours shifts every later discriminant.
    Compare,
    /// Measure the pair and decide it — the one name `verify` and CI call
    /// (ported off `mise-tasks/perf-gate.sh`).
    Gate {
        /// Passed through to the pair, so the null floor stays re-measurable
        /// through the composed name as well as the bare one.
        null: bool,
    },
    /// Time the command `[perf.latency]` declares against its budget
    /// (CLOUD-843, retiring `hook-latency-drift.yml`'s inline body).
    ///
    /// **Appended**, for the reason the parent enum states.
    Latency,
}

/// Everything `batten exec` was asked for, as one value.
///
/// A struct rather than six variant fields, and the reason is a readability one
/// a lint happens to enforce: [`crate::run`]'s dispatch is a table of one line
/// per verb, and a verb whose arm is eighteen lines of field-shuffling stops
/// being readable as a table. The fields are the same either way.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ExecRequest {
    /// The command and its arguments, exactly as the caller wrote them,
    /// including any `:::` separators (CLOUD-430).
    pub command: Vec<String>,
    /// Store the child's streams and report their handles instead of passing
    /// the bytes through.
    ///
    /// Kept, and now what happens by DEFAULT rather than the opt-in it was
    /// (CLOUD-429): it survives as the inverse spelling of `--tee`, so a caller
    /// who learned it is not told a flag disappeared. Both may be typed; `--tee`
    /// wins, because asking for the bytes is the specific request.
    pub capture_only: bool,
    /// Whether to copy the child's streams onto Batten's own (CLOUD-429).
    pub tee: bool,
    /// How Batten's own record is encoded — hk's axis.
    ///
    /// `None` means the caller did not ask, which is **not** the same as asking
    /// for the default: the `[exec]` table sets the default, and a flag that
    /// always answered would overwrite it on every call.
    pub format: Option<crate::config_model::OutputFormat>,
    /// How a teed child's bytes are presented — mise's axis. `None` as above.
    pub style: Option<crate::config_model::OutputStyle>,
    /// How many of a `:::` bundle's commands run at once, as the caller typed
    /// it. Unparsed on purpose: a bad value must reach a `UsageError` naming
    /// what was wrong, and silently reading it as the default would run a bundle
    /// at a width nobody asked for.
    pub jobs: Option<String>,
    /// Whether a bundle keeps going past a failure. `false` when unasked, which
    /// the committed table may still turn on.
    pub continue_on_error: bool,
    /// The key of this clone's singleton lock to hold for the child's lifetime
    /// (CLOUD-1710). `None` is the ordinary unlocked run.
    pub lock: Option<String>,
    /// A lock path, for a resource the clone does not own. Mutually exclusive
    /// with `lock`; naming both is a usage refusal rather than a precedence
    /// rule, because the two answer "where should the queue form" differently
    /// and silently picking one would serialize the wrong thing.
    pub lock_path: Option<String>,
    /// How many times to ask for that lock before reporting it held, as the
    /// caller typed it. Unparsed for `jobs`' reason: a bad value owes a
    /// `UsageError` naming it, and reading it as the default would queue for a
    /// length nobody asked for.
    pub lock_attempts: Option<String>,
    /// What the wait is FOR, for the refusal line. A lock key is a pointer to a
    /// file; "the toolchain lock (aarch64-apple-darwin)" is a pointer to the
    /// thing a reader has to reason about.
    pub lock_label: Option<String>,
    /// Pathspecs whose TRACKED paths are appended to the child's argv
    /// (CLOUD-1991) — `git ls-files -z <spec> | xargs -0 -r`, without the shell.
    /// Empty is the ordinary run.
    pub tracked: Vec<String>,
    /// Globs removing paths from what `tracked` selected — the `:!:` exclusions a
    /// magic pathspec would carry, which `tracked` refuses rather than misreads.
    pub except: Vec<String>,
}

/// Subcommands of `lint` — one arm per *kind* of artifact, which is what the
/// house-style `lint <kind>` shape names (CLOUD-84).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum LintCommand {
    /// Check a delegation brief against the handoff schema.
    Brief {
        /// The brief to read. `None` or `-` reads stdin, so a brief can be piped
        /// straight from whatever composed it without a temporary file.
        path: Option<String>,
        /// Emit the report as byte-stable JSON instead of pointer lines.
        json: bool,
    },
}

/// Subcommands of `preset` (CLOUD-2290).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PresetCommand {
    /// Copy a module and its call closure out of the binary.
    Eject {
        /// `<preset>/<module>`.
        target: String,
    },
}

/// Subcommands of `design`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DesignCommand {
    /// Audit a JSONL claim stream read on stdin.
    Audit {
        /// Emit the problems as byte-stable JSON instead of pointer lines.
        json: bool,
    },
}

/// Subcommands of `defects`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DefectsCommand {
    /// List recorded defects as pointers.
    Query {
        /// Emit the records as byte-stable JSON instead of pointer lines.
        json: bool,
        /// Only records in this taxonomy class.
        class: Option<String>,
        /// Only the record with this id.
        id: Option<String>,
        /// Only records nothing gates yet.
        ungated: bool,
    },
    /// Append records read as JSONL on stdin.
    Add {
        /// Validate and report the would-append count without writing.
        dry_run: bool,
    },
}

/// Subcommands of `provision`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProvisionCommand {
    /// Report which provisioned tools do not match the manifest.
    Status {
        /// Emit the report as byte-stable JSON instead of pointer lines.
        json: bool,
    },
    /// Fetch, verify, and install into the out-of-tree cache.
    Apply {
        /// Preview what would be applied, writing nothing.
        dry_run: bool,
    },
}

/// Subcommands of `lease` (CLOUD-1274).
///
/// **Nine arms, and only three of them write.** The split is what the surface's
/// effect column already records per row; it is repeated here as a type so a
/// caller pattern-matching on this enum sees the same partition the allowlist is
/// derived from.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum LeaseCommand {
    /// May this branch spend a matrix right now? The one question a runner asks.
    Authorises {
        /// The branch asking.
        branch: String,
    },
    /// Does this head carry the landing mechanism trunk has (CLOUD-1148 §2)?
    ///
    /// The staleness half of the CI-side precondition, and a READ: it asks the
    /// forge two questions and answers, writing nothing.
    Carries {
        /// The head being judged. On a `pull_request` event this must be
        /// `github.event.pull_request.head.sha` and NEVER `GITHUB_SHA` — that is
        /// the merge commit, which carries trunk's landing mechanism whenever the
        /// head did not touch it, so every stale head would read as current.
        head: String,
    },
    /// The runner's step-0 guard: may this branch spend a matrix right now
    /// (CLOUD-420, CLOUD-1148)?
    ///
    /// A WRITE, and the only reason it is: on a stop it CANCELS the run it is
    /// standing in. Composing `carries` and `authorises` rather than letting a
    /// workflow do it is what keeps the cancel-and-wait one authority instead of
    /// sixteen copies of the subtlest failure mode in the loop.
    Guard {
        /// The head being judged. `github.event.pull_request.head.sha`, NEVER
        /// `GITHUB_SHA` — on a `pull_request` event that is the merge commit,
        /// which carries trunk's landing mechanism whenever the head did not
        /// touch it, so every stale head would read as current.
        head: String,
        /// The branch asking for the lease.
        branch: String,
        /// The run to cancel on a stop.
        run: String,
    },
    /// Is the lease ref free, or a live and well-formed hold?
    Check,
    /// Who holds it, for how long, and who is admitted behind them.
    Status {
        /// Emit the report as byte-stable JSON instead of a pointer line.
        json: bool,
    },
    /// Print one advisory field of the held lease, or nothing.
    Peek {
        /// Which field: `branch`, `head` or `next`.
        field: String,
    },
    /// Is this clone's lease still held, with a beat of margin to act on?
    Held,
    /// Take the lease, waiting out a live holder and reaping a dead one.
    Acquire {
        /// The branch the lease will authorise.
        branch: String,
    },
    /// Extend this clone's lease by one term.
    Renew,
    /// Renew every beat until the lease is lost or the hold ends.
    Hold,
    /// Hand the lease back, leaving a tombstone.
    Release,
    /// Take the one slot behind the current holder.
    Reserve {
        /// The branch reserving.
        branch: String,
    },
}

/// Subcommands of `override` (CLOUD-1051).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum OverrideCommand {
    /// Answer a class's declared precondition and receive an admission.
    Request {
        /// The rule whose refusal is being overridden.
        rule: String,
        /// The declared class that refusal carries.
        verdict: String,
        /// The gate's canonical subject.
        subject: String,
    },
    /// Spend an issued admission against the situation it was issued for.
    ///
    /// Appended rather than placed beside its sibling, for the reason this
    /// enum's own `Override` variant records: no `repr`, so a variant in the
    /// middle re-numbers every later discriminant and `semver` reads that as a
    /// break the crate has to declare.
    ///
    /// **The write half, and it is a separate verb rather than a flag on a gate
    /// for the reason house-style §5 draws.** `check` is `read`: a read-effect
    /// verb that left a record behind would be a verb that changes what it is
    /// judging. Consuming an admission is a WRITE — it moves a record from
    /// issued to spent — so it is its own verb, called by the gate's task after
    /// the refusal rather than folded into the thing that refused.
    Spend {
        /// The admission address to consume.
        admission: String,
        /// The rule whose refusal it was issued against.
        rule: String,
        /// The declared class that refusal carries.
        verdict: String,
        /// The gate's canonical subject.
        subject: String,
    },
}

/// Subcommands of `wiring`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum WiringCommand {
    /// Remove non-batten hook registrations from this host's merged surfaces.
    Reclaim {
        /// The global `-y --yes`, which this verb requires: it never prompts.
        yes: bool,
        /// Report what would be removed and remove nothing.
        dry_run: bool,
        /// Decide whether a repair is owed, and remove nothing.
        check: bool,
    },
    /// Link every git hook in this clone to the running batten binary
    /// (CLOUD-2339), or, given a body, the two commit hooks to that hook body
    /// the repository checks in (CLOUD-1991).
    Gate {
        /// The hook body, relative to the repository root; absent links the
        /// binary itself.
        body: Option<String>,
        /// Decide whether a link is owed, and write nothing.
        check: bool,
    },
    /// Register batten on the session root when a session is rooted above this
    /// repository (CLOUD-2111). Last, so no existing variant's discriminant moves.
    Register {
        /// Decide whether a registration is owed, and write nothing.
        check: bool,
        /// Also register on every harness's committed surface (CLOUD-2676).
        all: bool,
    },
}

/// Subcommands of `worktree`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum WorktreeCommand {
    /// Report work that is uncommitted, unpushed, or not landed.
    Status {
        /// Emit the report as byte-stable JSON instead of pointer lines.
        json: bool,
    },
}

/// Subcommands of `policy`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PolicyCommand {
    /// Judge the always-loaded instruction set against its token budget.
    Budget {
        /// Emit the measurement as byte-stable JSON instead of pointer lines.
        json: bool,
    },
    /// Run each registered module's own `test_` rules (CLOUD-835).
    ///
    /// Appended rather than placed alphabetically: this enum carries no `repr`,
    /// so a variant inserted in the middle re-numbers every later discriminant
    /// and `semver` reads that as `enum_no_repr_variant_discriminant_changed`.
    Test {
        /// Emit the suite as byte-stable JSON instead of pointer lines.
        json: bool,
    },
    /// Print the tool names the `mediated_call` rows decide (CLOUD-312 row 4).
    ///
    /// Appended for the reason `Test` states above.
    Tools {
        /// Emit the names as byte-stable JSON instead of one per line.
        json: bool,
    },
    /// Resolve every name a finding line prints — rule, class, engine id — in
    /// one lookup (CLOUD-1053, CLOUD-2142).
    ///
    /// Appended for [`PolicyCommand::Test`]'s reason: a variant inserted in the
    /// middle re-numbers every later discriminant and `semver` reads that as
    /// `enum_no_repr_variant_discriminant_changed`.
    Explain {
        /// The names to resolve, e.g. `task name undefined`, in print order.
        tokens: Vec<String>,
        /// Emit every section as one byte-stable JSON array.
        json: bool,
        /// Print each named row's history rather than its definition
        /// (CLOUD-2144).
        history: bool,
    },
    /// Judge this session's hook output against its budget (CLOUD-417).
    ///
    /// Appended for [`PolicyCommand::Test`]'s reason.
    Hooks {
        /// Emit the measurement as byte-stable JSON instead of the one line.
        json: bool,
    },
    /// Resolve a rule id to the remedy its row declares (CLOUD-1637).
    ///
    /// Appended for [`PolicyCommand::Test`]'s reason.
    Rule {
        /// The rule id to resolve, e.g. `no-raw-issue-read`.
        id: String,
        /// Emit the row as byte-stable JSON instead of pointer lines.
        json: bool,
    },
}

/// Subcommands of `attribution`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum AttributionCommand {
    /// Judge commit metadata against the `[attribution]` policy.
    Check {
        /// Emit the findings as byte-stable JSON instead of pointer lines.
        json: bool,
        /// The commit range to judge. Mutually exclusive with `message`;
        /// exactly one must be given, and neither is a usage error rather than
        /// a vacuous pass over nothing.
        range: Option<String>,
        /// The pending commit-message file to judge.
        message: Option<String>,
        /// The host whose attribution capabilities the emitted document reports,
        /// and at whose declared fidelity a caller field may be captured
        /// (CLOUD-276).
        ///
        /// `None` is "no host was named" and stays distinguishable from every
        /// host's row: it declares nothing rather than borrowing a default's
        /// declarations. It changes no verdict either way — enforcement is
        /// git-native and host-independent.
        harness: Option<Harness>,
    },
    /// Judge who cut a tag against the `[attribution]` policy.
    ///
    /// A separate verb from `Check` rather than another of its inputs: `Check`
    /// judges a COMMIT's metadata against three pattern lists, and this judges a
    /// TAG OBJECT's tagger against the declared identity. Different object,
    /// different question, and folding them together would give one verb two
    /// answer shapes.
    Tagger {
        /// The tag to judge, as a short name — `v0.0.162`, not a full ref.
        tag: String,
        /// Emit the findings as byte-stable JSON instead of pointer lines.
        json: bool,
    },
    /// Set this clone's repo-local git identity when it is unset or denied.
    Identity,
    /// Switch signing off in this checkout when its signer cannot be verified
    /// or reproduced (CLOUD-669, retiring `[tasks.signing-posture-repair]`
    /// under CLOUD-843). The SIGNATURE surface beside `Identity`'s identity one.
    ///
    /// APPENDED LAST, for the reason every enum here records.
    Signing,
}

/// Subcommands of `codemod` (CLOUD-3135).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CodemodCommand {
    /// Each available recipe and its pending rewrite count, with nothing written.
    List,
    /// Apply one recipe to this tree.
    Run {
        /// `<preset>/<name>`, or a `[[codemod]]` row's name.
        name: String,
    },
}

/// Subcommands of `capture` (CLOUD-121).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CaptureCommand {
    /// Read a frozen capture, with no second run of the command that made it.
    Show {
        /// The `<stream>:<digest>` handle to read.
        handle: String,
        /// A 1-indexed inclusive `FROM:TO` window, clamped to the capture.
        lines: Option<String>,
        /// A case-sensitive literal substring; only lines containing it.
        grep: Option<String>,
        /// An RFC 6901 JSON Pointer naming one field of a stored JSON document.
        field: Option<String>,
        /// Write the selected bytes to stdout verbatim, with no decode.
        raw: bool,
        /// A 0-indexed half-open `FROM:TO` byte range, clamped to the capture.
        bytes: Option<String>,
        /// Emit the selection as byte-stable JSON instead of pointer lines.
        json: bool,
    },
    /// List this repository's captures as handles.
    List {
        /// Only captures of this stream.
        stream: Option<String>,
        /// List recorded calls instead of stored captures.
        calls: bool,
        /// Emit the listing as byte-stable JSON instead of pointer lines.
        json: bool,
    },
    /// Remove this repository's captures. The one removal path.
    Prune {
        /// The global `-y --yes`, which this verb requires: it never prompts.
        yes: bool,
        /// Report what would be removed and remove nothing.
        dry_run: bool,
    },
    /// Resolve a stored tool response by the key it carries (CLOUD-1121).
    ///
    /// APPENDED rather than placed beside `show`, where the surface groups it,
    /// for the reason `Command::Init` states one level up: this enum carries no
    /// `repr`, so a variant inserted in the middle shifts every later
    /// discriminant and `mise run semver` reads that as a break the crate would
    /// have to declare. Measured — it did, as
    /// `enum_no_repr_variant_discriminant_changed`. Declaration order here is a
    /// contract with nothing: dispatch is an exhaustive match and the verb order
    /// a reader sees is `surface.rs`'s.
    Find {
        /// The key the response must carry.
        key: String,
        /// Tool selectors; a response matching any of them is eligible.
        tools: Vec<String>,
        /// The dotted path the key sits at. `None` means the default, `id`.
        key_at: Option<String>,
        /// Write the resolved bytes to stdout verbatim, with no decode.
        raw: bool,
        /// Emit the pointer as byte-stable JSON instead of a pointer line.
        json: bool,
    },
}

/// Subcommands of `mcp` (CLOUD-1260).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum McpCommand {
    /// Dispatch one declared method and print a pointer plus the reduction.
    Call {
        /// The server to dispatch to, as a `[[mcp.source]]` names it.
        server: String,
        /// The method to call.
        method: String,
        /// The method's arguments as a JSON object. `None` is an empty object.
        params: Option<String>,
    },
    /// Record that a client spawned this server, then exec the launch line.
    Spawn {
        /// The server this launch is for, as the ledger names it.
        server: String,
        /// The launch line, verbatim. Never empty — the surface requires it.
        command: Vec<String>,
    },
    /// Apply the committed permissions to a server the host renamed (CLOUD-843,
    /// retiring `connector-allow-resolve`).
    Grant {
        /// The tool name to resolve; absent under `guard` or `aliases`.
        tool: Option<String>,
        /// Read a hook payload on stdin and refuse a denied call.
        guard: bool,
        /// List each live server's portable alias.
        aliases: bool,
        /// The host-injected MCP config to resolve through.
        config: Option<String>,
        /// The permission settings to judge, instead of the declared file.
        settings: Option<String>,
    },
    /// Whether this session's servers are granted and attached (CLOUD-843,
    /// retiring `mcp-attach-check` and `mcp-allow-check --session`).
    Posture {
        /// The permission settings to judge, instead of the declared file.
        settings: Option<String>,
        /// The host-injected MCP config to resolve through.
        config: Option<String>,
        /// The host's MCP connection log tree.
        logs: Option<String>,
        /// The spawn ledger `mcp spawn` appends to.
        spawns: Option<String>,
    },
}

/// Subcommands of `target` (CLOUD-1030).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum TargetCommand {
    /// Collect superseded, then least recently used, units toward `max_free_mb`.
    Prune {
        /// The global `-y --yes`, which this verb requires: it never prompts.
        yes: bool,
        /// Report what would be removed and remove nothing.
        dry_run: bool,
        /// The build directory to prune, instead of the configured one.
        root: Option<String>,
    },
}

/// Subcommands of `commit`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CommitCommand {
    /// Judge commit subjects against the `[commit]` convention.
    Check {
        /// Emit the findings as byte-stable JSON instead of pointer lines.
        json: bool,
        /// The commit range to judge. Mutually exclusive with `message`;
        /// exactly one must be given, and neither is a usage error rather than
        /// a vacuous pass over nothing.
        range: Option<String>,
        /// The pending commit-message file to judge.
        message: Option<String>,
    },
}

/// Subcommands of `state`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum StateCommand {
    /// Bind this checkout to its findings store.
    Adopt {
        /// The store id to bind. `None` binds whatever resolution found, which
        /// is the ordinary case; naming one is how an operator overrides a
        /// resolution that refused to decide for itself.
        store: Option<String>,
    },
    /// Record this ref's findings into the store.
    Record,
    /// Upgrade the store's record version. The only upgrade path.
    Migrate,
    /// Answer a stored finding (CLOUD-587).
    Settle {
        /// The stored finding's identity, as the hex fingerprint `state list`
        /// prints. The identity rather than a rule id, because a rule can have
        /// many findings and settling all of them is not what an agent means.
        identity: String,
        /// What was decided, as a [`crate::findings::Disposition`] token.
        disposition: String,
    },
    /// List stored findings.
    List {
        /// Only findings of this rule (CLOUD-2175).
        rule: Option<String>,
        /// Only findings observed in this file (CLOUD-2175).
        path: Option<String>,
        /// Emit the listing as byte-stable JSON instead of pointer lines.
        json: bool,
    },
}

/// Subcommands of `record` (CLOUD-1265).
///
/// Two leaves rather than one verb with a mode flag: the two stores share the
/// record's line shape and nothing else, and a flag deciding which KEY gets
/// composed would be a second authority over one byte format.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum RecordCommand {
    /// Derive what each bats suite costs and record it where an author reads it.
    Suites {
        /// Write the corpus to its committed path instead of printing it.
        write: bool,
    },
    /// Record a declared tool row's verdict.
    Tool {
        /// The `[[rule.tools]]` id whose verdict is being recorded.
        ///
        /// The only argument, and that is the anti-staleness property: the tool,
        /// its pin and the input path all come from the committed config, so no
        /// caller can hand over a digest at all.
        id: String,
    },
    /// Run a declared tool row's `run` argv and record its exit code
    /// (CLOUD-843).
    Validate {
        /// The `[[rule.tools]]` id whose argv runs and whose key is written.
        id: String,
    },
    /// Record the forge's check verdicts for one commit.
    Forge {
        /// The ref or sha the verdict was taken against.
        reference: String,
        /// Read the check-runs from the forge instead of stdin (CLOUD-843).
        fetch: bool,
        /// The fan-in check whose answer gates writing at all.
        fanin: Option<String>,
        /// The conclusions that constitute an answer, comma-separated.
        answered: Option<String>,
    },
    /// Record one named family under this branch, for a module to read.
    ///
    /// The POLICY-readable store, unlike [`RecordCommand::Keyed`] and
    /// [`RecordCommand::Journal`] below, which are task stores: this writes
    /// through `recorder::record_path`, which is what `Fact::Records` projects
    /// onto `input.tree.records.<family>`.
    ///
    /// No key positional: the BRANCH is the key and the engine resolves it, so a
    /// caller cannot record against a branch it is not on — `record plan`'s
    /// anti-staleness argument, applied to a family the caller names.
    Named {
        /// The record family, which is the key a module reads it under.
        family: String,
    },
    /// Derive one named family's record from its input and write it.
    ///
    /// [`RecordCommand::Named`]'s sibling, and the difference is WHERE the
    /// reading lives. `Named` takes a verdict a producer already computed, so
    /// the reading is whatever wrote to the pipe; this takes the producer's raw
    /// input and applies a reading the engine owns and tests.
    ///
    /// The effects stay in the task: the document arrives on stdin (house-style
    /// §5). The one exception is a graph-reading family handed
    /// `--input resolve=<triple|any>`, which resolves its own `cargo metadata`
    /// document through the placed `exec` adapter (CLOUD-1991).
    Derive {
        /// The record family, which selects the reading and is the key a module
        /// reads the result under.
        family: String,
        /// The non-document inputs, as `<key>=<value>`, in the order written.
        ///
        /// Which keys are accepted is the family's own contract; a key no
        /// family declares is a usage error rather than a silent default.
        inputs: Vec<String>,
    },
    /// Put one value into a keyed store family (CLOUD-1713).
    Keyed {
        /// The store family the record belongs to.
        family: String,
        /// The key the record is filed under.
        key: String,
    },
    /// Append one record to an append-and-fold store family (CLOUD-1713).
    Journal {
        /// The store family the record belongs to.
        family: String,
    },
    /// Read one keyed record back: `hit` and the value, or `miss`.
    Show {
        /// The store family to read.
        family: String,
        /// The key to look under.
        key: String,
    },
    /// Fold a journal family: `nothing`, its records, or `unreadable <path>`.
    Fold {
        /// The store family to fold.
        family: String,
    },
    /// Record this branch's plan: `<id> <status>` per line, on stdin.
    ///
    /// No argument, for [`RecordCommand::Tool`]'s reason one layer over: the
    /// branch is the key and the engine reads it, so a caller cannot record
    /// against a branch it is not on.
    Plan {
        /// Replace the whole store rather than merge by id (CLOUD-2807).
        replace: bool,
    },
    /// Record which rows this branch's pull request body closes, read on stdin.
    ///
    /// The same record a `[[recorder]]` row mints from an observed `gh pr view`
    /// envelope, written by a verb for [`RecordCommand::Plan`]'s reason: the
    /// envelope route depends on the agent happening to make that call through a
    /// mediated tool on a harness whose spelling is surveyed, and its failure
    /// produces NOTHING — so the exemption it feeds silently cannot fire.
    Closes,
    /// Run a declared `[[forge.query]]` read and record its reduction as the
    /// family the query names (CLOUD-843).
    ///
    /// [`RecordCommand::Named`]'s sibling with the producer moved IN: where that
    /// leaf takes a body some task already fetched and projected, this one
    /// fetches, walks and reduces from the committed row, so the pagination and
    /// the projection are engine code with tests rather than a pipeline beside a
    /// task.
    Query {
        /// The `[[forge.query]]` id, which is also the family written.
        id: String,
        /// `<name>=<value>` bindings for the row's own placeholders.
        inputs: Vec<String>,
    },
    /// Record how far the landing loop diverged from linear over a window
    /// (CLOUD-843, retiring `[tasks.land-divergence-record]`).
    Divergence {
        /// The workflow whose runs are the graded CI runs; absent reads
        /// `$LAND_CI_WORKFLOW`.
        ci_workflow: Option<String>,
        /// The workflow whose runs are the landing bot's answers; absent reads
        /// `$LAND_WORKFLOW`.
        land_workflow: Option<String>,
        /// The window's start, ISO-8601; absent is 24 hours before now.
        since: Option<String>,
        /// Pages to read per workflow before the window reads as truncated.
        max_pages: Option<String>,
    },
    /// Record which recent required-check failures never reached a verdict
    /// (CLOUD-843, retiring `[tasks.nonverdict-record]`).
    Nonverdict {
        /// How many recent failed runs to read; absent is 30.
        window: Option<String>,
        /// The required jobs, by exact name; none reads `$CI_REQUIRED_CHECKS`.
        required_checks: Vec<String>,
        /// Jobs excluded by name, such as a fan-in whose failure its siblings
        /// manufacture; none reads `$CI_FANIN_CHECK`.
        exclude_jobs: Vec<String>,
        /// Step-name prefixes that mark a failed step as verdict-bearing; none
        /// reads `$CI_VERDICT_STEPS`.
        verdict_steps: Vec<String>,
    },
    /// The reclaim census (CLOUD-843, retiring `[tasks.reclaim-census]`).
    Census {
        /// The sub-verb selected.
        command: RecordCensusCommand,
    },
    /// [`RecordCommand::Tool`] over `key=value` measurement lines, reduced by the
    /// writer (CLOUD-1991, retiring `[tasks.record-perf]`'s `awk` reduction).
    ///
    /// `record tool <id> --pick <name>=<token>` parses to this. A VARIANT rather
    /// than a field on `Tool`, and APPENDED, so the public enum gains no field
    /// and no existing discriminant moves.
    ToolPicked {
        /// The `[[rule.tools]]` id whose verdict is being recorded.
        id: String,
        /// `<name-key>=<token-key>`: which field of a measurement line names the
        /// record line and which carries its token.
        pick: String,
    },
    /// Record what a published release carries and what its checksum manifest
    /// says about it (CLOUD-258/278, retiring `[tasks.release-assets-record]`).
    ///
    /// APPENDED LAST, for the reason every enum here records.
    Release {
        /// The release; empty or absent is the latest.
        tag: Option<String>,
        /// The manifest's file name — the consumer's, never a literal here.
        manifest: String,
    },
    /// Record a release's attestation posture and each archive's verifier
    /// verdict (CLOUD-583, retiring `[tasks.attestation-record]` under
    /// CLOUD-843).
    ///
    /// APPENDED LAST, for the reason every enum here records.
    Attestation {
        /// The release; empty or absent is the latest.
        tag: Option<String>,
        /// The binary's file name inside each archive — the consumer's.
        binary: String,
        /// The verifier program; absent is the forge's own client.
        verifier: Option<String>,
    },
    /// Run a probe command and derive a family's reading from its exit status
    /// and output (CLOUD-843, retiring `[tasks.evaluator-io-record]`).
    ///
    /// [`RecordCommand::Derive`] with the producer moved in: the command's exit
    /// is the `status` input and its combined output the document.
    Probe {
        /// The record family, which selects the reading.
        family: String,
        /// The non-document inputs, as `<key>=<value>`; never `status`.
        inputs: Vec<String>,
        /// The probe command, after `--`.
        command: Vec<String>,
    },
    /// Derive a family's reading, write it silently, and decide over it with
    /// the named rules (CLOUD-843, retiring `[tasks.finding-sink-check]`).
    Decide {
        /// The record family, which selects the reading.
        family: String,
        /// The non-document inputs, as `<key>=<value>`.
        inputs: Vec<String>,
        /// The rule ids that decide over the record, as `check --rule` takes.
        rules: Vec<String>,
    },
}

/// `pr unsubscribed`'s arguments (CLOUD-843, retiring `[tasks.pr-unsubscribed]`).
///
/// A struct for [`ExecRequest`]'s reason: eight fields on a variant would be a
/// break every time one more is added.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[non_exhaustive]
pub struct UnsubscribedRequest {
    /// `drop`, `record` or `check`.
    pub verb: String,
    /// The pull request number.
    pub pr: String,
    /// The NAME of the environment variable holding this host's session id.
    pub session_env: String,
    /// The NAME of the environment variable holding the credential file's path.
    pub token_env: Option<String>,
    /// The endpoint, with `{session}` where the session id goes.
    pub endpoint: Option<String>,
    /// The tool the endpoint is asked to call.
    pub tool: Option<String>,
    /// The tool's arguments, as a JSON object template.
    pub arguments: Option<String>,
    /// The record family, and the receipts' filename prefix.
    pub family: String,
    /// The rule `check` decides with.
    pub rule: Option<String>,
}

/// Subcommands of `receipt`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReceiptCommand {
    /// Is the working tree the bytes at HEAD, so a receipt could name them?
    ///
    /// The cheap end of a pair `record` completes: this is asked before a long
    /// gate set runs, and `record`'s own guard closes the window a tree dirtied
    /// mid-run opens.
    Clean,
    /// Record that the named check concluded pass against the current HEAD.
    Record {
        /// The check whose conclusion is being recorded.
        check: String,
    },
    /// Judge the named check's recorded receipt against HEAD and the trunk.
    Status {
        /// The check whose receipt is judged.
        check: String,
        /// Further checks, any ONE of whose receipts satisfies the question
        /// (CLOUD-843) — empty for the single-check reading every earlier
        /// caller makes.
        or: Vec<String>,
        /// Which git fact the receipt is judged against (CLOUD-741).
        ///
        /// Defaults to [`ReceiptKey::Head`], the only keying this verb had
        /// before, so every caller predating the flag is unchanged.
        key: ReceiptKey,
        /// The ref a [`ReceiptKey::Delta`] receipt's identity is taken against
        /// (CLOUD-2260); refused on any other keying.
        base: Option<String>,
        /// Emit the verdict as byte-stable JSON instead of a pointer line.
        json: bool,
    },
    /// Is HEAD verified — every declared check's receipt valid against this
    /// exact commit and the trunk it was taken against?
    ///
    /// **The composition is the point, and it is why this is a verb rather than
    /// two calls.** A caller asking `status` twice has to remember both names
    /// and to AND the answers, and the failure that shape produces is silent:
    /// one call, one green, and a head reported verified on half the evidence.
    /// The predecessor existed because that had happened — a `verify` piped into
    /// `tail` exits with the pipe's status, so a branch `linear-check` had
    /// rejected reported success and the zero was acted on.
    Verified,
    /// Publish this checkout's receipts to the private state repository
    /// (CLOUD-1544).
    Publish,
    /// Remove every receipt one engine build minted (CLOUD-1544 V2).
    Revoke {
        /// The engine build, as each receipt's minter names it.
        build: Option<String>,
        /// The step whose stored failures are revoked instead (`--failures-of`).
        failures_of: Option<String>,
    },
    /// Pull this branch's published receipts into this checkout (CLOUD-1544).
    Pull {
        /// Advisory (`--advisory`): say one line and exit `0` whatever the
        /// state repository answered — the session-start route, which must
        /// never stop a session whose environment names a repository it
        /// cannot reach.
        advisory: bool,
    },
}

/// Subcommands of `config`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ConfigCommand {
    /// Print the effective configuration.
    Show {
        /// Emit the full `{value, source}` document instead of pointer lines.
        json: bool,
    },
    /// Report policy smells in `batten.toml`.
    Lint {
        /// Emit the smells as byte-stable JSON instead of pointer lines.
        json: bool,
        /// Where to read the host ruleset payload from, when the caller asked
        /// for the drift comparison. `-` is stdin.
        host_rules: Option<String>,
        /// Judge only the rows the loader dropped (CLOUD-2999): no base, no
        /// admission, and refused beside `json` or `host_rules`.
        unresolved: bool,
    },
    /// Report schema keys removed since a published release with no window.
    Deprecations {
        /// Emit the findings as byte-stable JSON instead of pointer lines.
        json: bool,
        /// The git ref whose published schema is the baseline.
        against: String,
    },
    /// Print the content hash of the governing config surface.
    Epoch {
        /// Emit the epoch and the surface it covers as byte-stable JSON.
        json: bool,
        /// Ignore the cached value and rehash the tracked files' bytes.
        no_cache: bool,
    },
}

/// The `bench` sub-verbs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum BenchCommand {
    /// Measure the token economics of the wrapped path against the raw tool.
    Tokens {
        /// Compare a fresh run against the committed table instead of writing
        /// it.
        check: bool,
    },
}

/// The `release` sub-verbs.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReleaseCommand {
    /// Whether the install path resolves the assets a release publishes.
    Install,
    /// Hash a release's own assets into a checksum manifest (CLOUD-278,
    /// retiring `[tasks.checksums]` under CLOUD-843).
    ///
    /// APPENDED LAST, for the reason every enum here records.
    Sums {
        /// The release; empty or absent is the latest.
        tag: Option<String>,
        /// The manifest's file name — the consumer's, never a literal here.
        manifest: String,
        /// Where the manifest is written.
        out_dir: Option<String>,
        /// Print the manifest's path and exit, with no network.
        names: bool,
    },
    /// Dispatch a backfill workflow once per release tag, oldest first, waiting
    /// on each run (CLOUD-618, retiring `[tasks.release-backfill]`).
    Backfill {
        /// Tags named on the command line; empty is every tag the glob selects.
        tags: Vec<String>,
        /// The workflow file to dispatch.
        workflow: String,
        /// The branch the dispatched runs execute on.
        reference: String,
        /// The glob a release tag matches, as `git tag --list` matches it.
        pattern: String,
        /// Print the plan and dispatch nothing.
        dry_run: bool,
        /// Seconds between polls, as written; the verb reads the number.
        poll_interval: Option<String>,
        /// The poll COUNT per tag before a run reads as never finishing.
        max_polls: Option<String>,
    },
    /// Whether a release is fully and correctly published (CLOUD-2033 G1).
    ///
    /// APPENDED LAST, for the reason every enum here records.
    Verify {
        /// The release's tag; required, never "latest".
        tag: String,
        /// Verify a draft rather than a published, immutable release.
        draft: bool,
    },
    /// The one predicate a write of `main` is graded by (CLOUD-2033 G2).
    ///
    /// APPENDED LAST, for the reason every enum here records.
    Path {
        /// The head graded, never `HEAD` of a merge ref.
        sha: String,
        /// Post the verdict as the `release-path` commit status.
        post: bool,
        /// Exit 1 under the pre-B2 seal `final` runs, reading the settings
        /// from the last run of this release-guard workflow.
        seal: Option<String>,
        /// Exit 1 on a failure verdict: the landers' refusal.
        strict: bool,
    },
    /// Delete a draft and its tag; never a published release (CLOUD-2033).
    Discard {
        /// The release's tag.
        tag: String,
    },
    /// Whether a release is in flight, the landers' freeze (CLOUD-2033).
    InFlight {
        /// The build and land workflows' files, whose runs are titled by their
        /// tag (CLOUD-2287: the land moved into its own workflow).
        workflows: Vec<String>,
    },
    /// `land`'s branch for a release, as one line (CLOUD-2033).
    LandState {
        /// The release's tag.
        tag: String,
        /// The commit the build was dispatched with.
        sha: String,
    },
    /// Move an unusable version to the next one (CLOUD-2033).
    BumpUnusable {
        /// The release's tag.
        tag: String,
        /// The release branch the bump is committed onto.
        branch: String,
        /// The changelog whose heading moves with the version.
        changelog: String,
    },
    /// Whether a build may upload into a release (CLOUD-2033).
    Guard {
        /// The release's tag.
        tag: String,
        /// The commit the build checked out.
        sha: String,
    },
    /// Draft a release at its head and dispatch its build (CLOUD-2033).
    Cut {
        /// The release's tag.
        tag: String,
        /// The release head the draft targets.
        sha: String,
        /// The changelog whose section is the release's notes.
        changelog: String,
        /// The build workflow's file.
        workflow: String,
        /// The land workflow a baked head is dispatched to (CLOUD-2287).
        land_workflow: Option<String>,
    },
    /// The release a `batten.toml` pins (CLOUD-2033).
    Pin {
        /// Read the pin at this revision rather than the working tree.
        at: Option<String>,
    },
    /// Whether the server gate the release path rests on holds (CLOUD-2033 G4).
    Settings {
        /// Answer instead from the last completed run of this guard workflow.
        last_run: Option<String>,
    },
    /// Bake a release into `install.lock` and `install.sh` (CLOUD-2287).
    ///
    /// APPENDED LAST, for the reason every enum here records.
    Bake {
        /// The release's tag.
        tag: String,
        /// The release head the bake is committed onto.
        sha: Option<String>,
        /// The release branch moved to the bake commit.
        branch: Option<String>,
        /// Write the two files and commit nothing.
        write_only: bool,
    },
    /// The nearest ancestor release before a release tag, under a glob
    /// (CLOUD-2906): the one predecessor reader a workflow calls instead of
    /// describing over every tag.
    ///
    /// APPENDED LAST, for the reason every enum here records.
    Previous {
        /// The release tag whose predecessor is asked for.
        tag: String,
        /// The glob a release tag matches; its literal prefix is stripped once
        /// before the version is parsed.
        pattern: String,
    },
    /// Render `install.sh` from the committed `install.lock`, offline: the
    /// regenerate command `[land.generated]` declares for it.
    ///
    /// APPENDED LAST, for the reason every enum here records.
    Render,
}

/// The `ci` sub-verbs.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum CiCommand {
    /// Whether a diff can move the hk slow tier.
    SlowNeeded {
        /// The revision this checkout is diffed against.
        base: String,
    },
    /// Which bats suites a diff can move (CLOUD-1716).
    ///
    /// APPENDED LAST, for the reason every enum here records: no `repr`, so a
    /// variant beside its siblings shifts every later discriminant and
    /// `mise run semver` reads that as a break the crate has to declare.
    Suites {
        /// The revision this checkout is diffed against.
        base: String,
    },
    /// [`CiCommand::SlowNeeded`], asked by a caller naming the head it believes
    /// the checkout carries (CLOUD-1991).
    ///
    /// A VARIANT RATHER THAN A FIELD on `SlowNeeded`, for the reason every enum
    /// here records: a field added to an existing variant is a break
    /// `mise run semver` makes the crate declare, and an appended variant is not.
    /// The parse selects this one exactly when `--head` is given.
    SlowNeededAt {
        /// The revision this checkout is diffed against.
        base: String,
        /// The revision whose tree must equal the checkout's.
        head: String,
    },
    /// Run one command and do the runner-file glue a workflow step used a
    /// shell for (CLOUD-843, Phase 4). APPENDED LAST, for the reason above.
    Step(crate::ci_step::StepRequest),
}

/// Diagnoses of `doctor` (house style §2: the verb nests focused
/// sub-diagnostics).
///
/// [`DoctorCommand::Diagnose`] is what a bare `batten doctor` selects, so adding
/// a sub-verb did not turn the parent into a noun that refuses to answer — house
/// style §8 promises bare `doctor` validates the resolved config, and
/// `surface::is_noun` is what keeps that promise structural.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum DoctorCommand {
    /// The bare report: config, git repository, command programs.
    Diagnose {
        /// Emit the diagnosis as byte-stable JSON instead of pointer lines.
        json: bool,
    },
    /// Whether batten is wired on every hook surface of every harness.
    Hooks {
        /// Emit the per-harness diagnosis as byte-stable JSON.
        json: bool,
    },
    /// Whether the engine the registrations reach was built from this tree.
    ///
    /// A sub-verb rather than a check in the bare report, because whether an
    /// install is current is a property of the world and bare `doctor` answers a
    /// property of the commit — see [`crate::doctor::Mediator`].
    Mediator {
        /// Emit the comparison as byte-stable JSON.
        json: bool,
    },
    /// Whether this session has declared work it has not finished.
    Session {
        /// Emit the count and the open ids as byte-stable JSON.
        json: bool,
    },
    /// Whether the agent proxy would carry this container's requests.
    ///
    /// APPENDED LAST, for the reason [`Command::Startup`] records: this enum
    /// carries no `repr`, so a variant placed beside its neighbours shifts every
    /// later discriminant and `mise run semver` reads that as a break the crate
    /// has to declare.
    ///
    /// A sub-verb rather than a check in the bare report, because whether a
    /// proxy fronts the network is a property of the world and bare `doctor`
    /// answers a property of the commit — see [`crate::doctor::Egress`].
    Egress {
        /// Emit the classification as byte-stable JSON.
        json: bool,
    },
    /// Whether this checkout's commit path runs the gate (CLOUD-1398).
    ///
    /// APPENDED LAST, for the reason [`DoctorCommand::Egress`] above it records:
    /// this enum carries no `repr`, so a variant placed beside its neighbours
    /// shifts every later discriminant and `mise run semver` reads that as a
    /// break the crate has to declare.
    ///
    /// **A sub-verb AND a row in the bare report, which its two neighbours are
    /// not** — and the difference is what it is for. `mediator` and `egress` sit
    /// outside the report because they answer properties of the WORLD; this
    /// answers a property of the CHECKOUT, so it belongs in the report too. The
    /// sub-verb exists so a `[[startup]]` row can ask this question ALONE: a
    /// startup row decides on an exit status, and bare `doctor` would fail it for
    /// an unrelated unreachable program and then run a repair that cannot fix
    /// that — `repair-failed`, forever, over a gate that is installed.
    /// [`crate::doctor::diagnose_commit_gate`] is the one predicate both reach.
    CommitGate {
        /// Emit the diagnosis as byte-stable JSON.
        json: bool,
    },
    /// Whether every tool the manifest declares is actually installed (CLOUD-1683).
    ///
    /// APPENDED LAST, for the reason [`DoctorCommand::Egress`] records: this enum
    /// carries no `repr`, so a variant placed beside its neighbours shifts every
    /// later discriminant and `mise run semver` reads that as a break the crate
    /// has to declare.
    ///
    /// A sub-verb rather than a row in the bare report, because whether a tool is
    /// installed on this machine is a property of the world and bare `doctor`
    /// answers a property of the commit — see [`crate::doctor::Toolchain`].
    Toolchain {
        /// The manifest whose declared tool table to read.
        ///
        /// An operand rather than a constant in the engine: the manifest's path
        /// is a consumer artifact, and naming it in `crates/batten/src` is
        /// non-negotiable rule 1's plainest violation.
        manifest: String,
        /// Emit the classification as byte-stable JSON.
        json: bool,
    },
    /// Make one rustup target installed (CLOUD-1753).
    ///
    /// APPENDED LAST, for the reason its two neighbours above record: this enum
    /// carries no `repr`, so a variant placed beside its siblings shifts every
    /// later discriminant and `mise run semver` reads that as a break the crate
    /// has to declare.
    ///
    /// **The one `doctor` sub-verb that WRITES**, and it is here rather than
    /// under `target` because a rustup target is a property of the toolchain —
    /// which is what every other `doctor` sub-verb answers about — where `target`
    /// is this repository's build tree. See [`crate::doctor::run_target`] for why
    /// the lock is the point rather than a precaution.
    Target {
        /// The target triple to install, as `rustup target list` spells it.
        target: String,
    },
    /// Whether the forge credential carries the claims this repository's tasks
    /// declare (CLOUD-843, retiring `gh-preflight`).
    ///
    /// APPENDED LAST, for the reason its neighbours above record: this enum
    /// carries no `repr`, so a variant placed beside its siblings shifts every
    /// later discriminant and `mise run semver` reads that as a break the crate
    /// has to declare.
    Forge,
    /// Whether this build resolves every row of the committed config, asked alone.
    ///
    /// APPENDED LAST, for the reason [`DoctorCommand::Egress`] records.
    ///
    /// **The bare report's `config` check, as a sub-verb for a `[[startup]]` row**,
    /// on [`DoctorCommand::CommitGate`]'s reason: a startup row decides on an exit
    /// status. The skew it catches is an installed engine OLDER than the tree —
    /// both can report one version — which loads the committed config and drops
    /// every row naming a key it does not know (`config-rows-dropped`). `config
    /// show` exits `0` over that by design, so no startup row could see it.
    /// [`crate::doctor::diagnose_config`] is the one predicate both reach.
    Config {
        /// Emit the diagnosis as byte-stable JSON.
        json: bool,
    },
    /// The refusals a rule marks counted, by rule and subject (CLOUD-2292).
    ///
    /// APPENDED LAST, for the reason [`DoctorCommand::Egress`] records.
    Gaps,
}

/// Subcommands of `generate`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum GenerateCommand {
    /// Emit the completion script for one shell.
    Completions {
        /// The shell whose completion script to emit.
        shell: clap_complete::Shell,
    },
    /// Emit the JSON Schema for a config surface.
    Schema {
        /// Which surface to describe: a config surface (the committed authority
        /// or the raise-only override layer), or a policy-input document.
        surface: SchemaSurface,
    },
    // APPENDED, never inserted (CLOUD-69). A variant's implicit discriminant is
    // its position, so adding one above `Schema` renumbers it — which
    // `cargo-semver-checks` reports as `enum_no_repr_variant_discriminant_changed`,
    // a break this change has no reason to be. `#[non_exhaustive]` permits the
    // addition; it does not permit the renumbering.
    /// Emit the roff man page for one command.
    Man {
        /// The root-relative path of the command to document (`config show`),
        /// or `None` for the root page. Optional rather than required because
        /// the root page is the one a caller asks for by default.
        command: Option<String>,
    },
    /// Emit the whole surface as one markdown reference.
    Markdown,
    /// Emit one harness's hook registrations (CLOUD-62).
    Hooks {
        /// The harness whose wiring to emit.
        harness: crate::config_model::Harness,
    },
}

/// The proof [`try_parse`] takes that the pin follow was decided (CLOUD-2840).
///
/// DEFINED HERE, NOT AT THE CRATE ROOT: a parameter naming `crate::Entry`
/// joined `cli`, which reaches nearly every module, to the root's cycle
/// (modules-ratchet, cycle 84 -> 114). Its constructor is crate-private and
/// only [`crate::enter`] calls it, so a caller outside the crate still cannot
/// make one.
#[derive(Debug)]
pub struct Followed(());

impl Followed {
    /// Only [`crate::enter`] calls this, once it has decided the follow.
    #[doc(hidden)]
    #[must_use]
    pub const fn decided() -> Self {
        Self(())
    }
}

/// Parse the process arguments into a [`Cli`].
///
/// # Errors
///
/// Returns `clap`'s error for a malformed invocation, and for `--help` and
/// `--version`, which `clap` reports through the same channel. The binary
/// distinguishes them with [`clap::Error::use_stderr`] so a help request is not
/// charged as a usage error.
///
/// `_followed` is the proof the pin follow was decided first (CLOUD-2840):
/// only [`crate::enter`] makes one, carried in the entry it returns, so no
/// caller outside this crate can parse argv under a stale pin without having
/// followed it.
pub fn try_parse(
    env: &batten_ambient::host::HostEnv,
    _followed: &Followed,
    args: &[std::ffi::OsString],
) -> Result<Cli, clap::Error> {
    // NARROWED TO THE VERB NAMED, when argv[1] is exactly one (CLOUD-2315); see
    // `surface::command_for` for why every other first argument builds it whole.
    // OS strings, never `String`s: a first argument that is not UTF-8 names no
    // verb, so it builds the whole tree, and clap turns it into a usage error.
    // THE ARGV GIVEN, NEVER THE PROCESS'S (5 Dec): a git hook runs its declared
    // `batten` argv in process, and reading `args_os` parsed git's arguments.
    let verb = args.get(1);
    // THE TREE IS NEVER DROPPED (CLOUD-3129). It is dead once the matches are
    // read, and dropping it was the largest single cost of a parse: 3.7M of a
    // 9.9M-instruction parse set (callgrind, five in-process `record` parses),
    // every node's args and strings freed one by one. A parse runs once per
    // process, which returns the memory at exit; `ManuallyDrop` leaves it there.
    let mut command =
        std::mem::ManuallyDrop::new(surface::command_for(verb.and_then(|verb| verb.to_str())));
    let mut cli = from_matches(&command.try_get_matches_from_mut(args)?);
    // AN ENVIRONMENT-BACKED FLAG IS FILLED FROM THE ENVIRONMENT HANDED, never
    // the process's (CLOUD-2904 AU30): argv first, then `env`, empty as unset —
    // the order `raw_args` scans in.
    let set = |name: &str| env.var(name).filter(|value| !value.is_empty());
    cli.config_from = cli.config_from.or_else(|| set("BATTEN_CONFIG_FROM"));
    cli.config_in = cli.config_in.or_else(|| set("BATTEN_CONFIG_IN"));
    Ok(cli)
}

/// Give the parsed matches their typed shape.
///
/// Total by construction: an unrecognised subcommand yields `None`, which `run`
/// treats as the bare invocation. `clap` has already refused anything the
/// surface does not declare, so `None` here is unreachable for a declared verb —
/// and [`tests::every_leaf_verb_dispatches`] is what keeps that true as the
/// surface grows.
fn from_matches(matches: &ArgMatches) -> Cli {
    Cli {
        // `--strictness` is global, so `clap` records it on the root regardless
        // of where on the command line it appeared.
        strictness: matches.get_one::<Strictness>("strictness").copied(),
        fail_on_warning: matches.get_flag("fail_on_warning"),
        config_from: matches.get_one::<String>("config_from").cloned(),
        config_in: matches.get_one::<String>("config_in").cloned(),
        command: matches.subcommand().and_then(command_of),
    }
}

/// Read a boolean flag that `clap` records on the subcommand it was passed to.
fn flag(matches: &ArgMatches, id: &str) -> bool {
    matches.try_get_one::<bool>(id).ok().flatten() == Some(&true)
}

/// A value the caller actually typed, as distinct from one `clap` filled in.
///
/// [`FlagDecl::defaulted_enum`] hands `clap` a default, so `get_one` answers on
/// every call and cannot tell "the caller chose `human`" from "nobody chose".
/// Where a committed `[exec]` table sets the default, that difference is the
/// whole §8 precedence chain — a flag nobody typed must not outrank the file.
///
/// [`FlagDecl::defaulted_enum`]: crate::surface_table::FlagDecl
fn supplied<'a, T>(matches: &'a ArgMatches, id: &str) -> Option<&'a T>
where
    T: Clone + Send + Sync + 'static,
{
    match matches.value_source(id) {
        Some(clap::parser::ValueSource::CommandLine) => matches.get_one::<T>(id),
        _ => None,
    }
}

/// The nesting nouns, each mapping its own sub-verb.
///
/// Split out of [`command_of`] one function per noun rather than inlined as
/// closures: the flat match grew past `clippy::too_many_lines` when `provision`
/// landed, and a noun's sub-verbs are the natural seam. Each stays total —
/// an unrecognised sub-verb is `None`, which `clap` has already made
/// unreachable for a declared surface.
fn config_of(matches: &ArgMatches) -> Option<ConfigCommand> {
    match matches.subcommand()? {
        ("show", matches) => Some(ConfigCommand::Show {
            json: flag(matches, "json"),
        }),
        ("lint", matches) => Some(ConfigCommand::Lint {
            json: flag(matches, "json"),
            host_rules: matches
                .get_one::<String>("host_rules")
                .map(ToOwned::to_owned),
            unresolved: flag(matches, "unresolved"),
        }),
        ("deprecations", matches) => Some(ConfigCommand::Deprecations {
            json: flag(matches, "json"),
            // `--against` is declared `required`, so clap has already refused an
            // invocation without it; the default is unreachable and exists only
            // because `get_one` is total.
            against: matches
                .get_one::<String>("against")
                .cloned()
                .unwrap_or_default(),
        }),
        ("epoch", matches) => Some(ConfigCommand::Epoch {
            json: flag(matches, "json"),
            no_cache: flag(matches, "no_cache"),
        }),
        _ => None,
    }
}

/// The positional is optional and belongs to one kind, so it is read inside the
/// arm — the shape [`state_of`] uses for `state adopt`.
fn lint_of(matches: &ArgMatches) -> Option<LintCommand> {
    match matches.subcommand()? {
        ("brief", matches) => Some(LintCommand::Brief {
            path: matches.get_one::<String>("brief").cloned(),
            json: flag(matches, "json"),
        }),
        _ => None,
    }
}

fn policy_of(matches: &ArgMatches) -> Option<PolicyCommand> {
    match matches.subcommand()? {
        ("budget", matches) => Some(PolicyCommand::Budget {
            json: flag(matches, "json"),
        }),
        ("test", matches) => Some(PolicyCommand::Test {
            json: flag(matches, "json"),
        }),
        ("hooks", matches) => Some(PolicyCommand::Hooks {
            json: flag(matches, "json"),
        }),
        ("tools", matches) => Some(PolicyCommand::Tools {
            json: flag(matches, "json"),
        }),
        ("explain", matches) => Some(PolicyCommand::Explain {
            // `clap` already refuses the absent case — the declaration is
            // `required` — so this default is unreachable rather than a silent
            // empty query.
            tokens: matches
                .get_many::<String>("token")
                .map_or_default(|names| names.cloned().collect()),
            json: flag(matches, "json"),
            history: flag(matches, "history"),
        }),
        ("rule", matches) => Some(PolicyCommand::Rule {
            // Unreachable for the reason `explain`'s own default is: the
            // declaration is `required`, so `clap` refuses the absent case first.
            id: matches.get_one::<String>("id").cloned().unwrap_or_default(),
            json: flag(matches, "json"),
        }),
        _ => None,
    }
}

fn preset_of(matches: &ArgMatches) -> Option<PresetCommand> {
    match matches.subcommand()? {
        ("eject", matches) => Some(PresetCommand::Eject {
            // Required by the declaration, so `clap` refuses the absent case.
            target: matches.get_one::<String>("target").cloned()?,
        }),
        _ => None,
    }
}

fn attribution_of(matches: &ArgMatches) -> Option<AttributionCommand> {
    match matches.subcommand()? {
        ("check", matches) => Some(AttributionCommand::Check {
            json: flag(matches, "json"),
            range: matches.get_one::<String>("range").cloned(),
            message: matches.get_one::<String>("message").cloned(),
            harness: matches.get_one::<Harness>("harness").copied(),
        }),
        ("tagger", matches) => Some(AttributionCommand::Tagger {
            tag: matches.get_one::<String>("tag").cloned()?,
            json: flag(matches, "json"),
        }),
        ("identity", _) => Some(AttributionCommand::Identity),
        ("signing", _) => Some(AttributionCommand::Signing),
        _ => None,
    }
}

fn commit_of(matches: &ArgMatches) -> Option<CommitCommand> {
    match matches.subcommand()? {
        ("check", matches) => Some(CommitCommand::Check {
            json: flag(matches, "json"),
            range: matches.get_one::<String>("range").cloned(),
            message: matches.get_one::<String>("message").cloned(),
        }),
        _ => None,
    }
}

fn semver_of(matches: &ArgMatches) -> Option<SemverCommand> {
    match matches.subcommand()? {
        ("check", matches) => Some(SemverCommand::Check {
            baseline: matches.get_one::<String>("baseline").cloned(),
            release_type: matches.get_one::<String>("release_type").cloned(),
            package: matches.get_one::<String>("package").cloned(),
        }),
        _ => None,
    }
}

fn mutate_of(matches: &ArgMatches) -> Option<MutateCommand> {
    match matches.subcommand()? {
        ("sweep", _) => Some(MutateCommand::Sweep),
        ("census", _) => Some(MutateCommand::Census),
        ("cargo", _) => Some(MutateCommand::Cargo),
        _ => None,
    }
}

fn perf_of(matches: &ArgMatches) -> Option<PerfCommand> {
    match matches.subcommand()? {
        ("pair", matches) => Some(PerfCommand::Pair {
            null: flag(matches, "null"),
        }),
        ("measure", _) => Some(PerfCommand::Measure),
        ("record", _) => Some(PerfCommand::Record),
        ("compare", _) => Some(PerfCommand::Compare),
        ("gate", matches) => Some(PerfCommand::Gate {
            null: flag(matches, "null"),
        }),
        ("latency", _) => Some(PerfCommand::Latency),
        _ => None,
    }
}

fn provision_of(matches: &ArgMatches) -> Option<ProvisionCommand> {
    match matches.subcommand()? {
        ("status", matches) => Some(ProvisionCommand::Status {
            json: flag(matches, "json"),
        }),
        ("apply", matches) => Some(ProvisionCommand::Apply {
            dry_run: flag(matches, "dry_run"),
        }),
        _ => None,
    }
}

fn wiring_of(matches: &ArgMatches) -> Option<WiringCommand> {
    match matches.subcommand()? {
        ("reclaim", matches) => Some(WiringCommand::Reclaim {
            yes: flag(matches, "yes"),
            dry_run: flag(matches, "dry_run"),
            check: flag(matches, "check"),
        }),
        ("register", matches) => Some(WiringCommand::Register {
            check: flag(matches, "check"),
            all: flag(matches, "all"),
        }),
        ("gate", matches) => Some(WiringCommand::Gate {
            body: matches.get_one::<String>("body").cloned(),
            check: flag(matches, "check"),
        }),
        _ => None,
    }
}

fn defects_of(matches: &ArgMatches) -> Option<DefectsCommand> {
    match matches.subcommand()? {
        ("query", matches) => Some(DefectsCommand::Query {
            json: flag(matches, "json"),
            class: matches.get_one::<String>("class").cloned(),
            id: matches.get_one::<String>("id").cloned(),
            ungated: flag(matches, "ungated"),
        }),
        ("add", matches) => Some(DefectsCommand::Add {
            dry_run: flag(matches, "dry_run"),
        }),
        _ => None,
    }
}

fn design_of(matches: &ArgMatches) -> Option<DesignCommand> {
    match matches.subcommand()? {
        ("audit", matches) => Some(DesignCommand::Audit {
            json: flag(matches, "json"),
        }),
        _ => None,
    }
}

/// **Infallible, unlike every other `*_of`**, and that is the whole difference
/// between a verb that nests and a noun. The others return `None` for an absent
/// subcommand because clap has already refused it (`subcommand_required`); here
/// an absent one is the ordinary bare invocation and selects the report.
fn doctor_of(matches: &ArgMatches) -> DoctorCommand {
    match matches.subcommand() {
        Some(("hooks", matches)) => DoctorCommand::Hooks {
            json: flag(matches, "json"),
        },
        Some(("mediator", matches)) => DoctorCommand::Mediator {
            json: flag(matches, "json"),
        },
        Some(("session", matches)) => DoctorCommand::Session {
            json: flag(matches, "json"),
        },
        Some(("egress", matches)) => DoctorCommand::Egress {
            json: flag(matches, "json"),
        },
        Some(("gate", matches)) => DoctorCommand::CommitGate {
            json: flag(matches, "json"),
        },
        Some(("forge", _)) => DoctorCommand::Forge,
        Some(("gaps", _)) => DoctorCommand::Gaps,
        Some(("config", matches)) => DoctorCommand::Config {
            json: flag(matches, "json"),
        },
        Some(("toolchain", matches)) => DoctorCommand::Toolchain {
            manifest: matches
                .get_one::<String>("manifest")
                .cloned()
                .unwrap_or_default(),
            json: flag(matches, "json"),
        },
        // The positional is REQUIRED, so clap rejects a bare `doctor target`
        // before this runs and the `None` arm is unreachable. It falls back to the
        // bare report rather than panicking because the lints forbid panicking on
        // any path — and because answering a smaller question is the safe
        // direction for a branch that cannot be reached.
        Some(("target", matches)) => matches
            .get_one::<String>("target")
            .cloned()
            .map_or(DoctorCommand::Diagnose { json: false }, |target| {
                DoctorCommand::Target { target }
            }),
        // The bare verb reads `-J` from its OWN matches, which is where clap put
        // it when no subcommand was given.
        _ => DoctorCommand::Diagnose {
            json: flag(matches, "json"),
        },
    }
}

/// The `bench` sub-verb a parse resolved to.
fn bench_of(matches: &ArgMatches) -> Option<BenchCommand> {
    match matches.subcommand()? {
        ("tokens", matches) => Some(BenchCommand::Tokens {
            check: flag(matches, "check"),
        }),
        _ => None,
    }
}

/// The `release` sub-verb a parse resolved to.
fn release_of(matches: &ArgMatches) -> Option<ReleaseCommand> {
    match matches.subcommand()? {
        ("install", _) => Some(ReleaseCommand::Install),
        // `--manifest` is required by the surface, so clap has refused an argv
        // without it before this runs.
        ("sums", matches) => Some(ReleaseCommand::Sums {
            tag: matches.get_one::<String>("tag").cloned(),
            manifest: matches.get_one::<String>("manifest")?.clone(),
            out_dir: matches.get_one::<String>("out_dir").cloned(),
            names: flag(matches, "names"),
        }),
        ("backfill", matches) => Some(ReleaseCommand::Backfill {
            tags: matches
                .get_many::<String>("tag")
                .map_or_default(|values| values.cloned().collect()),
            workflow: matches.get_one::<String>("workflow")?.clone(),
            reference: matches.get_one::<String>("ref")?.clone(),
            pattern: matches.get_one::<String>("pattern")?.clone(),
            dry_run: flag(matches, "dry_run"),
            poll_interval: matches.get_one::<String>("poll_interval").cloned(),
            max_polls: matches.get_one::<String>("max_polls").cloned(),
        }),
        ("verify", matches) => Some(ReleaseCommand::Verify {
            tag: matches.get_one::<String>("tag")?.clone(),
            draft: flag(matches, "draft"),
        }),
        ("path", matches) => Some(ReleaseCommand::Path {
            sha: matches.get_one::<String>("sha")?.clone(),
            post: flag(matches, "post"),
            seal: matches.get_one::<String>("seal").cloned(),
            strict: flag(matches, "strict"),
        }),
        ("discard", matches) => Some(ReleaseCommand::Discard {
            tag: matches.get_one::<String>("tag")?.clone(),
        }),
        ("in-flight", matches) => Some(ReleaseCommand::InFlight {
            workflows: matches
                .get_many::<String>("workflow")
                .map_or_default(|values| values.cloned().collect()),
        }),
        ("land-state", matches) => Some(ReleaseCommand::LandState {
            tag: matches.get_one::<String>("tag")?.clone(),
            sha: matches.get_one::<String>("sha")?.clone(),
        }),
        ("bump-unusable", matches) => Some(ReleaseCommand::BumpUnusable {
            tag: matches.get_one::<String>("tag")?.clone(),
            branch: matches.get_one::<String>("branch")?.clone(),
            changelog: matches.get_one::<String>("changelog")?.clone(),
        }),
        ("guard", matches) => Some(ReleaseCommand::Guard {
            tag: matches.get_one::<String>("tag")?.clone(),
            sha: matches.get_one::<String>("sha")?.clone(),
        }),
        ("cut", matches) => Some(ReleaseCommand::Cut {
            tag: matches.get_one::<String>("tag")?.clone(),
            sha: matches.get_one::<String>("sha")?.clone(),
            changelog: matches.get_one::<String>("changelog")?.clone(),
            workflow: matches.get_one::<String>("workflow")?.clone(),
            land_workflow: matches.get_one::<String>("land_workflow").cloned(),
        }),
        ("pin", matches) => Some(ReleaseCommand::Pin {
            at: matches.get_one::<String>("at").cloned(),
        }),
        ("settings", matches) => Some(ReleaseCommand::Settings {
            last_run: matches.get_one::<String>("last_run").cloned(),
        }),
        ("bake", matches) => Some(ReleaseCommand::Bake {
            tag: matches.get_one::<String>("tag")?.clone(),
            sha: matches.get_one::<String>("sha").cloned(),
            branch: matches.get_one::<String>("branch").cloned(),
            write_only: flag(matches, "write_only"),
        }),
        ("previous", matches) => Some(ReleaseCommand::Previous {
            tag: matches.get_one::<String>("tag")?.clone(),
            pattern: matches.get_one::<String>("pattern")?.clone(),
        }),
        ("render", _) => Some(ReleaseCommand::Render),
        _ => None,
    }
}

/// The `ci` sub-verb a parse resolved to.
fn ci_of(matches: &ArgMatches) -> Option<CiCommand> {
    match matches.subcommand()? {
        ("slow-needed", matches) => {
            let base = matches.get_one::<String>("base").cloned()?;
            // `--head` is optional, so its absence selects the plain question
            // rather than failing the parse.
            Some(match matches.get_one::<String>("head").cloned() {
                Some(head) => CiCommand::SlowNeededAt { base, head },
                None => CiCommand::SlowNeeded { base },
            })
        }
        ("suites", matches) => Some(CiCommand::Suites {
            base: matches.get_one::<String>("base").cloned()?,
        }),
        ("step", matches) => {
            let text = |id: &str| matches.get_one::<String>(id).cloned();
            let many = |id: &str| {
                matches
                    .get_many::<String>(id)
                    .map_or_default(|values| values.cloned().collect::<Vec<_>>())
            };
            let request = crate::ci_step::StepRequest {
                outputs: flag(matches, "outputs"),
                summary: text("summary"),
                save: text("save"),
                stdin: text("stdin"),
                verdict: text("verdict"),
                on: many("on"),
                arg_env: many("arg_env"),
                capture: text("capture"),
                require_env: many("require_env"),
                command: matches.get_many::<String>("command")?.cloned().collect(),
            };
            Some(CiCommand::Step(request))
        }
        _ => None,
    }
}

fn worktree_of(matches: &ArgMatches) -> Option<WorktreeCommand> {
    match matches.subcommand()? {
        ("status", matches) => Some(WorktreeCommand::Status {
            json: flag(matches, "json"),
        }),
        _ => None,
    }
}

/// `land`'s four sub-verbs, read the way [`lease_of`] reads its own.
///
/// The reference is OPTIONAL since CLOUD-2188: absent, the verb lands onto the
/// declared trunk (`must_land_on`, else the remote's default branch), so a
/// consumer's task carries no `main` to copy. An EMPTY reference is `None` too —
/// a task that forwards an unset argument hands over `""`, and an empty
/// reference would be replayed against rather than resolved.
///
/// `push` and `verify` take none, each for its own reason recorded on the
/// variant.
fn land_of(matches: &ArgMatches) -> Option<LandCommand> {
    let reference_of = |matches: &ArgMatches| {
        matches
            .get_one::<String>("reference")
            .filter(|named| !named.is_empty())
            .cloned()
    };
    match matches.subcommand()? {
        ("replay", matches) => Some(LandCommand::Replay {
            reference: reference_of(matches),
            resolve: matches
                .get_many::<String>("resolve")
                .map_or_default(|found| found.cloned().collect()),
            propose: matches.get_flag("propose"),
        }),
        ("wait", matches) => Some(LandCommand::Wait {
            reference: reference_of(matches),
        }),
        ("push", _) => Some(LandCommand::Push),
        ("verify", _) => Some(LandCommand::Verify),
        ("placed", _) => Some(LandCommand::Placed),
        ("fast-forward", _) => Some(LandCommand::FastForward),
        ("head-is", _) => Some(LandCommand::HeadIs),
        ("lap", matches) => Some(LandCommand::Lap {
            reference: reference_of(matches),
            hold: matches.get_flag("hold"),
        }),
        ("linear", matches) => Some(LandCommand::Linear {
            reference: reference_of(matches),
        }),
        ("corpus", matches) => Some(LandCommand::Corpus {
            write: matches.get_flag("write"),
            cases: matches.get_one::<String>("cases").cloned(),
            against: matches.get_one::<String>("against").cloned(),
            runner: matches
                .get_many::<String>("runner")
                .map_or_default(|found| found.cloned().collect()),
        }),
        _ => None,
    }
}

/// `lease`'s nine arms (CLOUD-1274).
///
/// Every positional here is `required` on its surface row, so `clap` refuses an
/// absent one before this runs and the defaults below are unreachable rather than
/// a silent empty binding — which for `authorises` would be the difference between
/// a verb that says it cannot answer and one that answers about the empty branch.
fn lease_of(matches: &ArgMatches) -> Option<LeaseCommand> {
    let branch_of = |matches: &ArgMatches| {
        matches
            .get_one::<String>("branch")
            .cloned()
            .unwrap_or_default()
    };
    match matches.subcommand()? {
        ("authorises", matches) => Some(LeaseCommand::Authorises {
            branch: branch_of(matches),
        }),
        ("carries", matches) => Some(LeaseCommand::Carries {
            // EMPTY RATHER THAN ABSENT, for `authorises`' reason one arm up: the
            // verb must be able to say it cannot answer, and a missing head is
            // exactly that rather than a usage error — this gate fails open.
            head: matches
                .get_one::<String>("head")
                .cloned()
                .unwrap_or_default(),
        }),
        ("guard", matches) => Some(LeaseCommand::Guard {
            // EMPTY RATHER THAN ABSENT on all three, for `authorises`' reason:
            // this verb must be able to say it could not look, and a missing
            // operand is exactly that rather than a usage error. It fails open.
            head: matches
                .get_one::<String>("head")
                .cloned()
                .unwrap_or_default(),
            branch: matches
                .get_one::<String>("branch")
                .cloned()
                .unwrap_or_default(),
            run: matches
                .get_one::<String>("run")
                .cloned()
                .unwrap_or_default(),
        }),
        ("check", _) => Some(LeaseCommand::Check),
        ("status", matches) => Some(LeaseCommand::Status {
            json: matches.get_flag("json"),
        }),
        ("peek", matches) => Some(LeaseCommand::Peek {
            field: matches
                .get_one::<String>("field")
                .cloned()
                .unwrap_or_default(),
        }),
        ("held", _) => Some(LeaseCommand::Held),
        ("acquire", matches) => Some(LeaseCommand::Acquire {
            branch: branch_of(matches),
        }),
        ("renew", _) => Some(LeaseCommand::Renew),
        ("hold", _) => Some(LeaseCommand::Hold),
        ("release", _) => Some(LeaseCommand::Release),
        ("reserve", matches) => Some(LeaseCommand::Reserve {
            branch: branch_of(matches),
        }),
        _ => None,
    }
}

/// `override request`'s three binding fields (CLOUD-1051).
///
/// The answers are NOT here: they arrive on stdin, for the reason `surface.rs`
/// records on the row — argv reaches every mediated hook's input document, and
/// the answers are the one payload this surface deliberately carries.
///
/// `clap` already refuses each absent case (all three are `required`), so the
/// defaults below are unreachable rather than a silent empty binding.
fn override_of(matches: &ArgMatches) -> Option<OverrideCommand> {
    match matches.subcommand()? {
        ("request", matches) => Some(OverrideCommand::Request {
            rule: matches
                .get_one::<String>("rule")
                .cloned()
                .unwrap_or_default(),
            verdict: matches
                .get_one::<String>("verdict")
                .cloned()
                .unwrap_or_default(),
            subject: matches
                .get_one::<String>("subject")
                .cloned()
                .unwrap_or_default(),
        }),
        ("spend", matches) => Some(OverrideCommand::Spend {
            admission: matches
                .get_one::<String>("admission")
                .cloned()
                .unwrap_or_default(),
            rule: matches
                .get_one::<String>("rule")
                .cloned()
                .unwrap_or_default(),
            verdict: matches
                .get_one::<String>("verdict")
                .cloned()
                .unwrap_or_default(),
            subject: matches
                .get_one::<String>("subject")
                .cloned()
                .unwrap_or_default(),
        }),
        _ => None,
    }
}

fn generate_of(matches: &ArgMatches) -> Option<GenerateCommand> {
    match matches.subcommand()? {
        ("completions", matches) => matches
            .get_one::<clap_complete::Shell>("shell")
            .map(|shell| GenerateCommand::Completions { shell: *shell }),
        ("man", matches) => Some(GenerateCommand::Man {
            command: matches.get_one::<String>("command").cloned(),
        }),
        ("markdown", _) => Some(GenerateCommand::Markdown),
        ("hooks", matches) => matches
            .get_one::<crate::config_model::Harness>("harness")
            .map(|harness| GenerateCommand::Hooks { harness: *harness }),
        ("schema", matches) => Some(GenerateCommand::Schema {
            surface: matches
                .get_one::<SchemaSurface>("surface")
                .copied()
                .unwrap_or(SchemaSurface::Authority),
        }),
        _ => None,
    }
}

fn receipt_of(matches: &ArgMatches) -> Option<ReceiptCommand> {
    let (name, matches) = matches.subcommand()?;
    // THE CHECK IS READ PER ARM, not once above the match. `verified` names no
    // check — it asks about the declared SET — so hoisting the positional would
    // make this whole function answer `None` for it, and a sub-verb that parses
    // to nothing is a verb that silently does not exist.
    match name {
        // Takes no positional, like `verified` below and for its reason: the
        // subject is the tree, which the verb resolves for itself.
        "clean" => Some(ReceiptCommand::Clean),
        "record" => Some(ReceiptCommand::Record {
            check: matches.get_one::<String>("check")?.clone(),
        }),
        // `unwrap_or_default` rather than `?`: the flag is declared with a
        // default, so an absent value is the ordinary case, not a parse failure.
        "status" => Some(ReceiptCommand::Status {
            check: matches.get_one::<String>("check")?.clone(),
            // Every occurrence, in the order written: the verdict lines come
            // out in that order, so a reader sees which kind answered.
            or: matches
                .get_many::<String>("or")
                .map_or_default(|found| found.cloned().collect()),
            key: matches
                .get_one::<ReceiptKey>("key")
                .copied()
                .unwrap_or_default(),
            base: matches.get_one::<String>("base").cloned(),
            json: flag(matches, "json"),
        }),
        "verified" => Some(ReceiptCommand::Verified),
        "publish" => Some(ReceiptCommand::Publish),
        "revoke" => Some(ReceiptCommand::Revoke {
            build: matches.get_one::<String>("build").cloned(),
            failures_of: matches.get_one::<String>("failures_of").cloned(),
        }),
        "pull" => Some(ReceiptCommand::Pull {
            advisory: flag(matches, "advisory"),
        }),
        _ => None,
    }
}

fn landed_of(matches: &ArgMatches) -> Option<LandedCommand> {
    match matches.subcommand()? {
        ("check", matches) => Some(LandedCommand::Check {
            claimed: matches.get_one::<String>("claimed").cloned(),
            merged_prs: matches.get_one::<String>("merged_prs").cloned(),
            landed_by: matches.get_one::<String>("landed_by").cloned(),
            declined: matches.get_one::<String>("declined").cloned(),
        }),
        ("abandoned", matches) => Some(LandedCommand::Abandoned {
            claimed: matches.get_one::<String>("claimed").cloned(),
            merged_prs: matches.get_one::<String>("merged_prs").cloned(),
            landed_by: matches.get_one::<String>("landed_by").cloned(),
            refs: matches.get_one::<String>("refs").cloned(),
            instant: matches.get_one::<String>("instant").cloned(),
            max_idle_days: matches.get_one::<String>("max_idle_days").cloned(),
            gather: flag(matches, "gather"),
        }),
        _ => None,
    }
}

/// The positionals and selectors differ per sub-verb, so each is read inside its
/// own arm — the shape [`state_of`] uses.
fn ready_of(matches: &ArgMatches) -> Option<ReadyCommand> {
    match matches.subcommand()? {
        ("lint", matches) => Some(ReadyCommand::Lint {
            issue: matches.get_one::<String>("issue").cloned(),
            json: flag(matches, "json"),
        }),
        _ => None,
    }
}

fn session_of(matches: &ArgMatches) -> Option<SessionCommand> {
    match matches.subcommand()? {
        ("watch", matches) => Some(SessionCommand::Watch {
            // Required by the surface, so clap refused an argv without it.
            server: matches.get_one::<String>("server").cloned()?,
            sessions: matches
                .get_many::<String>("session")
                .map_or_default(|values| values.cloned().collect()),
        }),
        ("verify", matches) => Some(SessionCommand::Verify {
            // Required by the surface, so clap refused an argv without it.
            session: matches.get_one::<String>("session").cloned()?,
        }),
        _ => None,
    }
}

fn claim_of(matches: &ArgMatches) -> Option<ClaimCommand> {
    match matches.subcommand()? {
        ("check", matches) => Some(ClaimCommand::Check {
            takeover: flag(matches, "takeover"),
            bypass_sequence: flag(matches, "bypass_sequence"),
            // `--adopt-from` implies `--adopt`: naming the orphan is a stronger
            // statement than asking for one, and requiring both would make the
            // longer spelling silently do nothing.
            adopt: flag(matches, "adopt") || matches.get_one::<String>("adopt_from").is_some(),
            adopt_from: matches.get_one::<String>("adopt_from").cloned(),
            issue: matches.get_one::<String>("issue").cloned(),
            json: flag(matches, "json"),
        }),
        ("bot", _) => Some(ClaimCommand::Bot),
        ("race", _) => Some(ClaimCommand::Race),
        ("merged", matches) => Some(ClaimCommand::Merged {
            limit: matches.get_one::<String>("limit").cloned(),
        }),
        ("keys", matches) => Some(ClaimCommand::Keys {
            branch: matches.get_one::<String>("branch").cloned(),
            title: matches.get_one::<String>("title").cloned(),
            log: matches.get_one::<String>("log").cloned(),
            closing_only: flag(matches, "closing_only"),
            refs_first_only: flag(matches, "refs_first_only"),
        }),
        ("carry", matches) => Some(ClaimCommand::Carry {
            json: flag(matches, "json"),
        }),
        _ => None,
    }
}

/// The `hk` noun's arm, if one was given (CLOUD-947).
///
/// Undocumented siblings surround this one, and that is the file's convention
/// rather than an oversight: each `*_of` is a mechanical `ArgMatches` fold whose
/// arms name themselves. This carries a line only because the noun is new.
fn hk_of(matches: &ArgMatches) -> Option<HkCommand> {
    match matches.subcommand()? {
        ("contract", _) => Some(HkCommand::Contract),
        ("observe", matches) => Some(HkCommand::Observe {
            session: matches.get_one::<String>("session").cloned(),
        }),
        ("drift", _) => Some(HkCommand::Drift),
        ("plan", matches) => Some(HkCommand::Plan {
            surface: matches.get_one::<String>("surface").cloned()?,
        }),
        _ => None,
    }
}

fn checks_of(matches: &ArgMatches) -> Option<ChecksCommand> {
    match matches.subcommand()? {
        ("green", matches) => Some(ChecksCommand::Green {
            // Both are required by the surface, so clap has already refused an
            // argv without them; `None` here is unreachable and maps to a
            // refusal rather than to an empty set, which would make every check
            // unrequired — the false green this verb exists to stop.
            required: matches.get_one::<String>("required").cloned()?,
            absent_ok: matches.get_one::<String>("absent_ok").cloned(),
            answered: matches.get_one::<String>("answered").cloned()?,
            fanin: matches.get_one::<String>("fanin").cloned(),
            sha: matches.get_one::<String>("sha").cloned(),
            repo: matches.get_one::<String>("repo").cloned(),
            json: flag(matches, "json"),
        }),
        _ => None,
    }
}

fn task_of(matches: &ArgMatches) -> Option<TaskCommand> {
    // Every positional is required by the surface, so clap has already refused
    // an argv without it; `None` here is unreachable and maps to a refusal
    // rather than to a default. A defaulted pid would key a record on a process
    // nobody named, which is the class of guess the registry replaced.
    match matches.subcommand()? {
        ("register", matches) => Some(TaskCommand::Register {
            task: matches.get_one::<String>("task").cloned()?,
            pid: matches.get_one::<String>("pid").cloned()?,
            phase: matches.get_one::<String>("phase").cloned(),
        }),
        ("phase", matches) => Some(TaskCommand::Phase {
            pid: matches.get_one::<String>("pid").cloned()?,
            value: matches.get_one::<String>("value").cloned()?,
        }),
        ("tick", matches) => Some(TaskCommand::Tick {
            pid: matches.get_one::<String>("pid").cloned()?,
            value: matches.get_one::<String>("value").cloned()?,
        }),
        ("sig", matches) => Some(TaskCommand::Sig {
            pid: matches.get_one::<String>("pid").cloned()?,
            value: matches.get_one::<String>("value").cloned()?,
        }),
        ("read", matches) => Some(TaskCommand::Read {
            pid: matches.get_one::<String>("pid").cloned()?,
            field: matches.get_one::<String>("field").cloned()?,
        }),
        ("unregister", matches) => Some(TaskCommand::Unregister {
            pid: matches.get_one::<String>("pid").cloned()?,
        }),
        // `program_root` is optional since CLOUD-2370: the config's `[task]`
        // table is the authority and the flag its transitional fallback. Absent
        // both, the verb answers could-not-look rather than defaulting a root.
        ("wake", _) => Some(TaskCommand::Wake),
        ("alive", matches) => Some(TaskCommand::Alive {
            program_root: matches.get_one::<String>("program_root").cloned(),
            instant: matches.get_one::<String>("instant").cloned(),
        }),
        _ => None,
    }
}

fn singleton_of(matches: &ArgMatches) -> Option<SingletonCommand> {
    // Both positionals are required by the surface, so clap has already refused
    // an argv without them; `None` is unreachable and maps to a refusal rather
    // than to a default. A defaulted pid would stamp the lock with a process
    // nobody named, and the refusal it later produces would point at nothing.
    match matches.subcommand()? {
        ("acquire", matches) => Some(SingletonCommand::Acquire {
            task: matches.get_one::<String>("task").cloned()?,
            pid: matches.get_one::<String>("pid").cloned()?,
            recheck_ms: matches.get_one::<String>("recheck_ms").cloned(),
        }),
        ("release", matches) => Some(SingletonCommand::Release {
            task: matches.get_one::<String>("task").cloned()?,
        }),
        _ => None,
    }
}

fn pr_of(matches: &ArgMatches) -> Option<PrCommand> {
    match matches.subcommand()? {
        ("watch", matches) => Some(PrCommand::Watch {
            // Required by the surface, so clap has already refused an argv
            // without them; `None` is unreachable and maps to a refusal rather
            // than to a default, which for the roster would make every check
            // unrequired and for the sha would poll a commit nobody named.
            sha: matches.get_one::<String>("sha").cloned()?,
            repo: matches.get_one::<String>("repo").cloned(),
            interval: matches.get_one::<String>("interval").cloned(),
            progress: matches.get_one::<String>("progress").cloned(),
            progress_id: matches.get_one::<String>("progress_id").cloned(),
            required: matches.get_one::<String>("required").cloned()?,
            absent_ok: matches.get_one::<String>("absent_ok").cloned(),
            answered: matches.get_one::<String>("answered").cloned()?,
            fanin: matches.get_one::<String>("fanin").cloned(),
        }),
        // Every one of these is required by the surface, so clap has already
        // refused an argv without it; `None` is unreachable and maps to a refusal
        // rather than to a default, which here would be a verb acting on a pull
        // request nobody named.
        ("derive", matches) => Some(PrCommand::Derive {
            pr: matches.get_one::<String>("pr").cloned()?,
        }),
        ("file", matches) => Some(PrCommand::File {
            pr: matches.get_one::<String>("pr").cloned()?,
        }),
        ("link", matches) => Some(PrCommand::Link {
            pr: matches.get_one::<String>("pr").cloned()?,
            key: matches.get_one::<String>("key").cloned()?,
        }),
        ("ensure", matches) => Some(PrCommand::Ensure {
            pr: matches.get_one::<String>("pr").cloned()?,
        }),
        ("closes", matches) => Some(PrCommand::Closes {
            pr: matches.get_one::<String>("pr").cloned()?,
        }),
        ("unsubscribed", matches) => Some(PrCommand::Unsubscribed(UnsubscribedRequest {
            verb: matches.get_one::<String>("verb").cloned()?,
            pr: matches.get_one::<String>("pr").cloned()?,
            session_env: matches.get_one::<String>("session_env").cloned()?,
            token_env: matches.get_one::<String>("token_env").cloned(),
            endpoint: matches.get_one::<String>("endpoint").cloned(),
            tool: matches.get_one::<String>("tool").cloned(),
            arguments: matches.get_one::<String>("arguments").cloned(),
            family: matches.get_one::<String>("family").cloned()?,
            rule: matches.get_one::<String>("rule").cloned(),
        })),
        _ => None,
    }
}

/// The `exec` arm, lifted out of [`command_of`] so that stays a table.
///
/// One line per verb is what makes `command_of` readable, and `exec` carries
/// nine flags — the same reason [`ExecRequest`] is a struct rather than nine
/// variant fields, applied one level up.
fn exec_of(matches: &ArgMatches) -> Option<Command> {
    let command: Vec<String> = matches
        .get_many::<String>("command")
        .map_or_default(|values| values.cloned().collect());
    if command.is_empty() {
        return None;
    }
    Some(Command::Exec(ExecRequest {
        command,
        capture_only: flag(matches, "capture_only"),
        tee: matches.get_flag("tee"),
        // Read through the VALUE SOURCE, not the value: clap fills
        // `defaulted_enum`'s default in, so `get_one` always answers and a
        // config-set default would be overwritten on every call by a flag
        // nobody typed.
        format: supplied(matches, "format").copied(),
        style: supplied(matches, "style").copied(),
        jobs: matches.get_one::<String>("jobs").cloned(),
        continue_on_error: matches.get_flag("continue_on_error"),
        lock: matches.get_one::<String>("lock").cloned(),
        lock_path: matches.get_one::<String>("lock_path").cloned(),
        lock_attempts: matches.get_one::<String>("lock_attempts").cloned(),
        lock_label: matches.get_one::<String>("lock_label").cloned(),
        // `unwrap_or_default` for `record derive`'s reason: an absent repeatable
        // flag is an empty selection rather than a parse failure.
        tracked: matches
            .get_many::<String>("tracked")
            .map_or_default(|values| values.cloned().collect()),
        except: matches
            .get_many::<String>("except")
            .map_or_default(|values| values.cloned().collect()),
    }))
}

fn capture_of(matches: &ArgMatches) -> Option<CaptureCommand> {
    match matches.subcommand()? {
        ("show", matches) => Some(CaptureCommand::Show {
            // Required by the surface, so clap has already refused an argv
            // without it; `None` here would be unreachable and is mapped to a
            // refusal rather than a default handle nobody named.
            handle: matches.get_one::<String>("handle").cloned()?,
            lines: matches.get_one::<String>("lines").cloned(),
            grep: matches.get_one::<String>("grep").cloned(),
            field: matches.get_one::<String>("field").cloned(),
            raw: flag(matches, "raw"),
            bytes: matches.get_one::<String>("bytes").cloned(),
            json: flag(matches, "json"),
        }),
        ("find", matches) => Some(CaptureCommand::Find {
            // Both are required by the surface, so clap has refused an argv
            // without them before this runs; `None` is unreachable and maps to a
            // refusal rather than a selector nobody named.
            key: matches.get_one::<String>("key").cloned()?,
            tools: matches
                .get_many::<String>("tool")
                .map(|values| values.cloned().collect())?,
            key_at: matches.get_one::<String>("key_at").cloned(),
            raw: flag(matches, "raw"),
            json: flag(matches, "json"),
        }),
        ("list", matches) => Some(CaptureCommand::List {
            stream: matches.get_one::<String>("stream").cloned(),
            calls: flag(matches, "calls"),
            json: flag(matches, "json"),
        }),
        ("prune", matches) => Some(CaptureCommand::Prune {
            yes: flag(matches, "yes"),
            dry_run: flag(matches, "dry_run"),
        }),
        _ => None,
    }
}

/// The `show` sub-verb a parse resolved to.
///
/// Its own function rather than an arm in [`command_of`], on `mcp_of`'s and
/// `policy_of`'s precedent: the dispatch stays one line per subtree, which is
/// what keeps that match readable as a census of the surface rather than as a
/// parser.
///
/// `show` is a noun over one leaf today, so an absent subcommand is a usage
/// error rather than a default action — `surface::is_noun` marks it and clap
/// refuses the bare invocation before this runs.
/// A non-negative count off the command line, absent reading as zero.
///
/// A value that is not a whole number reads as zero too, and deliberately: this
/// verb's whole job is to be callable from a shell epilogue, where an unset
/// variable expands to the empty string. Refusing that would put the caller back
/// to hand-folding the very case it came here to avoid — and the safe direction
/// is the one that reports LESS, since a miscounted finding is still reported by
/// the caller's own stderr while a usage error replaces the verdict entirely.
fn count_of(matches: &ArgMatches, id: &str) -> usize {
    matches
        .get_one::<String>(id)
        .and_then(|raw| raw.trim().parse::<usize>().ok())
        .unwrap_or(0)
}

fn show_of(matches: &ArgMatches) -> Option<Command> {
    match matches.subcommand()? {
        ("agent", matches) => Some(Command::ShowAgent {
            json: flag(matches, "json"),
        }),
        _ => None,
    }
}

/// The `mcp` sub-verb a parse resolved to.
fn mcp_of(matches: &ArgMatches) -> Option<McpCommand> {
    match matches.subcommand()? {
        ("call", matches) => Some(McpCommand::Call {
            // Both are required by the surface, so clap has refused an argv
            // without them before this runs; `None` is unreachable and maps to a
            // refusal rather than a call nobody named.
            server: matches.get_one::<String>("server").cloned()?,
            method: matches.get_one::<String>("method").cloned()?,
            params: matches.get_one::<String>("params").cloned(),
        }),
        // The trailing argv is `num_args(1..)` in the surface, so clap has
        // already refused an empty launch line: a spawn verb with nothing to
        // exec would record a launch that never happened, which is the exact
        // false reading CLOUD-714's ledger exists to make impossible.
        ("spawn", matches) => Some(McpCommand::Spawn {
            server: matches.get_one::<String>("server").cloned()?,
            command: matches
                .get_many::<String>("command")?
                .cloned()
                .collect::<Vec<_>>(),
        }),
        ("grant", matches) => Some(McpCommand::Grant {
            tool: matches.get_one::<String>("tool").cloned(),
            guard: flag(matches, "guard"),
            aliases: flag(matches, "aliases"),
            config: matches.get_one::<String>("config").cloned(),
            settings: matches.get_one::<String>("settings").cloned(),
        }),
        ("posture", matches) => Some(McpCommand::Posture {
            settings: matches.get_one::<String>("settings").cloned(),
            config: matches.get_one::<String>("config").cloned(),
            logs: matches.get_one::<String>("logs").cloned(),
            spawns: matches.get_one::<String>("spawns").cloned(),
        }),
        _ => None,
    }
}

/// Every `--arg` in the order written. `get_many`, never `get_one`: the flag is
/// an `Append` action, and keeping only the last would key two runs alike.
fn step_args(matches: &ArgMatches) -> Vec<String> {
    matches
        .get_many::<String>("arg")
        .map_or_default(|values| values.cloned().collect())
}

/// The `step` sub-verb a parse resolved to (CLOUD-843).
fn step_of(matches: &ArgMatches) -> Option<StepCommand> {
    match matches.subcommand()? {
        ("check", matches) => Some(StepCommand::Check {
            step: matches.get_one::<String>("step").cloned()?,
            args: step_args(matches),
        }),
        ("record", matches) => Some(StepCommand::Record {
            step: matches.get_one::<String>("step").cloned()?,
            args: step_args(matches),
        }),
        // The trailing argv is `num_args(1..)`, so clap has already refused an
        // empty command: a run with nothing to run would record a pass nothing
        // earned.
        ("run", matches) => Some(StepCommand::Run {
            step: matches.get_one::<String>("step").cloned()?,
            args: step_args(matches),
            shards: matches.get_one::<String>("shards").cloned(),
            select: matches.get_one::<String>("select").cloned(),
            command: matches
                .get_many::<String>("command")
                .map_or_default(|values| values.cloned().collect()),
        }),
        ("cover", _) => Some(StepCommand::Cover),
        ("costs", _) => Some(StepCommand::Costs),
        ("env", matches) => Some(StepCommand::Env {
            exclude: matches
                .get_many::<String>("exclude")
                .map_or_default(|values| values.cloned().collect()),
            patterns: matches
                .get_many::<String>("patterns")?
                .cloned()
                .collect::<Vec<_>>(),
        }),
        ("exists", matches) => Some(StepCommand::Exists {
            specs: matches
                .get_many::<String>("specs")?
                .cloned()
                .collect::<Vec<_>>(),
        }),
        ("config", matches) => Some(StepCommand::Config {
            parts: matches
                .get_many::<String>("parts")
                .map_or_default(|values| values.cloned().collect()),
        }),
        ("base", matches) => Some(StepCommand::Base {
            log: matches.get_flag("log"),
            paths: matches
                .get_many::<String>("paths")
                .map_or_default(|values| values.cloned().collect()),
        }),
        ("lap-base", _) => Some(StepCommand::LapBase),
        ("graph", matches) => match matches.subcommand()? {
            ("run", matches) => Some(StepCommand::Graph {
                groups: matches.get_many::<String>("group")?.cloned().collect(),
                jobs: matches.get_one::<String>("jobs").cloned(),
                staged: matches.get_flag("staged"),
                hook: matches.get_flag("hook"),
            }),
            _ => None,
        },
        _ => None,
    }
}

/// `sbom`'s flags (CLOUD-843). Total: every flag is optional.
fn sbom_of(matches: &ArgMatches) -> SbomRequest {
    SbomRequest {
        names: flag(matches, "names"),
        binary: matches.get_one::<String>("binary").cloned(),
        target: matches.get_one::<String>("target").cloned(),
        out_dir: matches.get_one::<String>("out_dir").cloned(),
        record: flag(matches, "record"),
        conformance: flag(matches, "conformance"),
    }
}

/// `dist`'s arguments (CLOUD-843). The positional is required, so clap has
/// refused a bare `dist` and `None` is unreachable.
fn dist_of(matches: &ArgMatches) -> Option<DistRequest> {
    Some(DistRequest {
        target: matches.get_one::<String>("target").cloned()?,
        stem: flag(matches, "stem"),
        build_tool: matches.get_one::<String>("build_tool").cloned(),
    })
}

/// The `board` sub-verb a parse resolved to (CLOUD-843).
fn board_of(matches: &ArgMatches) -> Option<BoardCommand> {
    match matches.subcommand()? {
        ("check", matches) => Some(BoardCommand::Check {
            issues: matches
                .get_many::<String>("issue")
                .map_or_default(|values| values.cloned().collect()),
            cites: flag(matches, "cites"),
            refs: flag(matches, "refs"),
        }),
        ("sweep", matches) => Some(BoardCommand::Sweep {
            issues: matches
                .get_many::<String>("issue")
                .map_or_default(|values| values.cloned().collect()),
        }),
        _ => None,
    }
}

/// The `census` sub-verb a parse resolved to (CLOUD-843).
/// The `artifacts` sub-verb a parse resolved to (CLOUD-1991).
fn artifacts_of(matches: &ArgMatches) -> Option<ArtifactsCommand> {
    match matches.subcommand()? {
        ("write", matches) => Some(ArtifactsCommand::Write(ArtifactsWrite {
            completions: matches.get_one::<String>("completions").cloned(),
            man: matches.get_one::<String>("man").cloned(),
            schema: matches.get_one::<String>("schema").cloned(),
            reference: matches.get_one::<String>("reference").cloned(),
        })),
        _ => None,
    }
}

fn engine_of(matches: &ArgMatches) -> Option<EngineCommand> {
    match matches.subcommand()? {
        ("digest", _) => Some(EngineCommand::Digest),
        ("stamp", _) => Some(EngineCommand::Stamp),
        ("update", _) => Some(EngineCommand::Update),
        ("install", _) => Some(EngineCommand::Install),
        ("path", _) => Some(EngineCommand::Path),
        ("outdated", matches) => Some(EngineCommand::Outdated {
            notice: flag(matches, "notice"),
            record: matches.get_one::<String>("record").cloned(),
            max_releases: matches.get_one::<String>("max_releases").cloned(),
            max_days: matches.get_one::<String>("max_days").cloned(),
        }),
        ("tools-outdated", matches) => Some(EngineCommand::ToolsOutdated {
            held: matches
                .get_one::<String>("held")
                .cloned()
                .unwrap_or_default(),
        }),
        ("pin", matches) => Some(EngineCommand::Pin {
            value: matches.get_one::<String>("value").cloned(),
            check: flag(matches, "check"),
            require_source: flag(matches, "require_source"),
        }),
        ("gate", matches) => Some(EngineCommand::Gate {
            lanes: matches
                .get_many::<String>("lane")
                .map_or_default(|values| values.cloned().collect()),
            landing: flag(matches, "landing"),
        }),
        _ => None,
    }
}

fn census_of(matches: &ArgMatches) -> Option<CensusCommand> {
    match matches.subcommand()? {
        ("shell", matches) => Some(CensusCommand::Shell {
            json: flag(matches, "json"),
        }),
        _ => None,
    }
}

/// The `record census` sub-verb a parse resolved to (CLOUD-843).
fn record_census_of(matches: &ArgMatches) -> Option<RecordCensusCommand> {
    match matches.subcommand()? {
        ("note", matches) => Some(RecordCensusCommand::Note {
            kind: matches.get_one::<String>("kind").cloned()?,
            reason: matches.get_one::<String>("reason").cloned(),
        }),
        ("record-boot", _) => Some(RecordCensusCommand::RecordBoot),
        ("report", matches) => Some(RecordCensusCommand::Report {
            once: flag(matches, "once"),
        }),
        ("tally", _) => Some(RecordCensusCommand::Tally),
        _ => None,
    }
}

/// The `target` sub-verb a parse resolved to.
fn target_of(matches: &ArgMatches) -> Option<TargetCommand> {
    match matches.subcommand()? {
        ("prune", matches) => Some(TargetCommand::Prune {
            yes: flag(matches, "yes"),
            dry_run: flag(matches, "dry_run"),
            root: matches.get_one::<String>("root").cloned(),
        }),
        _ => None,
    }
}

/// Unlike [`receipt_of`], the positional is optional and belongs to one
/// sub-verb, so it is read inside the arm rather than ahead of the match.
fn state_of(matches: &ArgMatches) -> Option<StateCommand> {
    match matches.subcommand()? {
        ("adopt", matches) => Some(StateCommand::Adopt {
            store: matches.get_one::<String>("store").cloned(),
        }),
        ("record", _) => Some(StateCommand::Record),
        ("migrate", _) => Some(StateCommand::Migrate),
        ("settle", matches) => Some(StateCommand::Settle {
            identity: matches.get_one::<String>("identity").cloned()?,
            disposition: matches.get_one::<String>("disposition").cloned()?,
        }),
        ("list", matches) => Some(StateCommand::List {
            rule: matches.get_one::<String>("rule").cloned(),
            path: matches.get_one::<String>("path").cloned(),
            json: flag(matches, "json"),
        }),
        _ => None,
    }
}

/// Each sub-verb owns its own positional under a different name, so both are read
/// inside their arms — [`state_of`]'s shape rather than [`receipt_of`]'s.
fn record_of(matches: &ArgMatches) -> Option<RecordCommand> {
    match matches.subcommand()? {
        ("suites", matches) => Some(RecordCommand::Suites {
            write: flag(matches, "write"),
        }),
        ("tool", matches) => {
            let id = matches.get_one::<String>("id")?.clone();
            // `--pick` selects the reducing writer; absent, the lines are
            // already `<name> <token>` and are recorded as they came.
            Some(match matches.get_one::<String>("pick") {
                Some(pick) => RecordCommand::ToolPicked {
                    id,
                    pick: pick.clone(),
                },
                None => RecordCommand::Tool { id },
            })
        }
        ("validate", matches) => Some(RecordCommand::Validate {
            id: matches.get_one::<String>("id")?.clone(),
        }),
        ("forge", matches) => Some(RecordCommand::Forge {
            reference: matches.get_one::<String>("ref")?.clone(),
            fetch: flag(matches, "fetch"),
            fanin: matches.get_one::<String>("fanin").cloned(),
            answered: matches.get_one::<String>("answered").cloned(),
        }),
        ("named", matches) => Some(RecordCommand::Named {
            family: matches.get_one::<String>("family")?.clone(),
        }),
        ("derive", matches) => Some(RecordCommand::Derive {
            family: matches.get_one::<String>("family")?.clone(),
            // `unwrap_or_default` rather than `?`: a family needing no input
            // beyond stdin passes the flag never, and an absent repeatable flag
            // is an empty selection rather than a parse failure.
            inputs: matches
                .get_many::<String>("input")
                .map_or_default(|values| values.cloned().collect()),
        }),
        ("keyed", matches) => Some(RecordCommand::Keyed {
            family: matches.get_one::<String>("family")?.clone(),
            key: matches.get_one::<String>("key")?.clone(),
        }),
        ("journal", matches) => Some(RecordCommand::Journal {
            family: matches.get_one::<String>("family")?.clone(),
        }),
        ("show", matches) => Some(RecordCommand::Show {
            family: matches.get_one::<String>("family")?.clone(),
            key: matches.get_one::<String>("key")?.clone(),
        }),
        ("fold", matches) => Some(RecordCommand::Fold {
            family: matches.get_one::<String>("family")?.clone(),
        }),
        // No positional to read: the branch is the key and the engine resolves
        // it, so this arm takes the sub-verb and nothing else.
        ("plan", matches) => Some(RecordCommand::Plan {
            replace: matches.get_flag("replace"),
        }),
        ("closes", _) => Some(RecordCommand::Closes),
        (name, matches) => record_producer_of(name, matches),
    }
}

/// `record`'s producer sub-verbs (CLOUD-843): the forge and probe readers the
/// shell retirement moved into the engine, split out of [`record_of`] at the
/// seam [`config_of`] records, so each function stays under
/// `clippy::too_many_lines`. Total like its parent: an unrecognised sub-verb is
/// `None`, which `clap` has already made unreachable.
fn record_producer_of(name: &str, matches: &ArgMatches) -> Option<RecordCommand> {
    match (name, matches) {
        ("query", matches) => Some(RecordCommand::Query {
            id: matches.get_one::<String>("id")?.clone(),
            // `derive`'s reason: a query binding no placeholder of its own passes
            // the flag never, and an absent repeatable flag is an empty selection.
            inputs: matches
                .get_many::<String>("input")
                .map_or_default(|values| values.cloned().collect()),
        }),
        ("divergence", matches) => Some(RecordCommand::Divergence {
            // Optional on the surface: the verb falls back to the environment the
            // lander already reads, and refuses when neither names a workflow.
            ci_workflow: matches.get_one::<String>("ci_workflow").cloned(),
            land_workflow: matches.get_one::<String>("land_workflow").cloned(),
            since: matches.get_one::<String>("since").cloned(),
            max_pages: matches.get_one::<String>("max_pages").cloned(),
        }),
        ("nonverdict", matches) => Some(RecordCommand::Nonverdict {
            window: matches.get_one::<String>("window").cloned(),
            required_checks: matches
                .get_many::<String>("required_check")
                .map_or_default(|values| values.cloned().collect()),
            exclude_jobs: matches
                .get_many::<String>("exclude_job")
                .map_or_default(|values| values.cloned().collect()),
            verdict_steps: matches
                .get_many::<String>("verdict_step")
                .map_or_default(|values| values.cloned().collect()),
        }),
        ("census", matches) => {
            record_census_of(matches).map(|command| RecordCommand::Census { command })
        }
        ("release", matches) => Some(RecordCommand::Release {
            tag: matches.get_one::<String>("tag").cloned(),
            manifest: matches.get_one::<String>("manifest")?.clone(),
        }),
        // `--binary` is required by the surface, so clap has refused an argv
        // without it before this runs.
        ("attestation", matches) => Some(RecordCommand::Attestation {
            tag: matches.get_one::<String>("tag").cloned(),
            binary: matches.get_one::<String>("binary")?.clone(),
            verifier: matches.get_one::<String>("verifier").cloned(),
        }),
        // The trailing argv is required by the surface, so clap has already
        // refused a probe with nothing to run.
        ("probe", matches) => Some(RecordCommand::Probe {
            family: matches.get_one::<String>("family")?.clone(),
            inputs: matches
                .get_many::<String>("input")
                .map_or_default(|values| values.cloned().collect()),
            command: matches
                .get_many::<String>("command")?
                .cloned()
                .collect::<Vec<_>>(),
        }),
        // `--rule` is required by the surface: a decision needs a rule to make it.
        ("decide", matches) => Some(RecordCommand::Decide {
            family: matches.get_one::<String>("family")?.clone(),
            inputs: matches
                .get_many::<String>("input")
                .map_or_default(|values| values.cloned().collect()),
            rules: matches
                .get_many::<String>("rule")?
                .cloned()
                .collect::<Vec<_>>(),
        }),
        _ => None,
    }
}

/// `check`'s flags, out of [`command_of`] as the other verbs' `*_of` are.
fn check_of(matches: &ArgMatches) -> Command {
    Command::Check(CheckFlags {
        json: flag(matches, "json"),
        // `get_many`, not `get_one`: the flag is an `Append` action, so
        // `get_one` would keep only the LAST `--rule` and silently narrow a
        // selection the caller widened — `ValueDecl::StrMany`'s own hazard.
        rule: matches
            .get_many::<String>("rule")
            .map_or_default(|values| values.cloned().collect()),
        staged: flag(matches, "staged"),
        since: matches.get_one::<String>("since").cloned(),
    })
}

/// `enforce`'s flags, out of [`command_of`] for the same reason.
fn enforce_of(matches: &ArgMatches) -> Command {
    Command::Enforce(EnforceFlags {
        json: flag(matches, "json"),
        rule: matches
            .get_many::<String>("rule")
            .map_or_default(|values| values.cloned().collect()),
        half: matches
            .get_one::<crate::surface_table::Half>("half")
            .copied(),
        keyed_base: matches
            .get_many::<String>("keyed_base")
            .map_or_default(|values| values.cloned().collect()),
        inputs_digest: flag(matches, "inputs_digest"),
    })
}

fn command_of((name, matches): (&str, &ArgMatches)) -> Option<Command> {
    match name {
        "check" => Some(check_of(matches)),
        "enforce" => Some(enforce_of(matches)),
        "config" => config_of(matches).map(|command| Command::Config { command }),
        "lint" => lint_of(matches).map(|command| Command::Lint { command }),
        "spec" => matches
            .get_one::<SpecFormat>("format")
            .map(|format| Command::Spec { format: *format }),
        // The one parent that still ACTS bare (house style §2 nests
        // sub-diagnostics under `doctor`, §8 promises what bare `doctor` does),
        // so an absent subcommand is the diagnosis rather than a usage error.
        // `surface::is_noun` is the other half of that decision.
        "doctor" => Some(Command::Doctor {
            command: doctor_of(matches),
        }),
        "init" => Some(Command::Init {
            dry_run: flag(matches, "dry_run"),
        }),
        "baseline" => Some(Command::Baseline {
            prune: flag(matches, "prune"),
            dry_run: flag(matches, "dry_run"),
        }),
        "policy" => policy_of(matches).map(|command| Command::Policy { command }),
        "preset" => preset_of(matches).map(|command| Command::Preset { command }),
        "startup" => Some(Command::Startup {
            repair: flag(matches, "repair"),
            session: flag(matches, "session"),
            json: flag(matches, "json"),
        }),
        "provision" => provision_of(matches).map(|command| Command::Provision { command }),
        "defects" => defects_of(matches).map(|command| Command::Defects { command }),
        "design" => design_of(matches).map(|command| Command::Design { command }),
        "attribution" => attribution_of(matches).map(|command| Command::Attribution { command }),
        "commit" => commit_of(matches).map(|command| Command::Commit { command }),
        "semver" => semver_of(matches).map(|command| Command::Semver { command }),
        "perf" => perf_of(matches).map(|command| Command::Perf { command }),
        "mutate" => mutate_of(matches).map(|command| Command::Mutate {
            command,
            gates: matches
                .subcommand_matches("sweep")
                .and_then(|sweep| sweep.get_many::<String>("gate"))
                .map_or_default(|gates| gates.cloned().collect()),
        }),
        "ready" => ready_of(matches).map(|command| Command::Ready { command }),
        "landed" => landed_of(matches).map(|command| Command::Landed { command }),
        "hk" => hk_of(matches).map(|command| Command::Hk { command }),
        "claim" => claim_of(matches).map(|command| Command::Claim { command }),
        "session" => session_of(matches).map(|command| Command::Session { command }),
        "checks" => checks_of(matches).map(|command| Command::Checks { command }),
        "pr" => pr_of(matches).map(|command| Command::Pr { command }),
        "task" => task_of(matches).map(|command| Command::Task { command }),
        "singleton" => singleton_of(matches).map(|command| Command::Singleton { command }),
        "review" => match matches.subcommand()? {
            ("submit", _) => Some(Command::Review {
                command: ReviewCommand::Submit,
            }),
            _ => None,
        },
        "worktree" => worktree_of(matches).map(|command| Command::Worktree { command }),
        "lease" => lease_of(matches).map(|command| Command::Lease { command }),
        "land" => land_of(matches).map(|command| Command::Land { command }),
        "override" => override_of(matches).map(|command| Command::Override { command }),
        "wiring" => wiring_of(matches).map(|command| Command::Wiring { command }),
        "generate" => generate_of(matches).map(|command| Command::Generate { command }),
        // `get_many`, not `get_one`: the tail is an `Append` action, so every
        // token after `--` is a separate value and the child's argv is the whole
        // list. An empty list is unreachable — clap enforces `num_args(1..)` —
        // and is mapped to `None` rather than an empty exec.
        "exec" => exec_of(matches),
        "capture" => capture_of(matches).map(|command| Command::Capture { command }),
        "codemod" => match matches.subcommand()? {
            ("list", _) => Some(Command::Codemod {
                command: CodemodCommand::List,
            }),
            ("run", matches) => Some(Command::Codemod {
                command: CodemodCommand::Run {
                    name: matches.get_one::<String>("name").cloned()?,
                },
            }),
            _ => None,
        },
        "mcp" => mcp_of(matches).map(|command| Command::Mcp { command }),
        // Two integers off the command line and a code back: no file, no tree,
        // no spawn. A missing count is ZERO rather than a usage error, because
        // the caller that has only findings to report should not have to say it
        // saw no blind spots — and zero is the honest reading of an absent count,
        // not a default standing in for one.
        "verdict" => Some(Command::Verdict {
            findings: count_of(matches, "findings"),
            unjudgeable: count_of(matches, "unjudgeable"),
        }),
        "show" => show_of(matches),
        "target" => target_of(matches).map(|command| Command::Target { command }),
        "adjudicate" => adjudicate_of(matches),
        "payload" => payload_of(matches),
        "receipt" => receipt_of(matches).map(|command| Command::Receipt { command }),
        "state" => state_of(matches).map(|command| Command::State { command }),
        "record" => record_of(matches).map(|command| Command::Record { command }),
        "ci" => ci_of(matches).map(|command| Command::Ci { command }),
        "release" => release_of(matches).map(|command| Command::Release { command }),
        "bench" => bench_of(matches).map(|command| Command::Bench { command }),
        "step" => step_of(matches).map(|command| Command::Step { command }),
        "sbom" => Some(Command::Sbom(sbom_of(matches))),
        "dist" => dist_of(matches).map(Command::Dist),
        "board" => board_of(matches).map(|command| Command::Board { command }),
        "census" => census_of(matches).map(|command| Command::Census { command }),
        "artifacts" => artifacts_of(matches).map(|command| Command::Artifacts { command }),
        "engine" => engine_of(matches).map(|command| Command::Engine { command }),
        "test" => test_of(matches).map(|command| Command::Test { command }),
        "forge" => forge_of(matches).map(|command| Command::Forge { command }),
        "modules" => modules_of(matches).map(|command| Command::Modules { command }),
        _ => None,
    }
}

/// The `modules` sub-verb a parse resolved to (CLOUD-2789).
fn modules_of(matches: &ArgMatches) -> Option<ModulesCommand> {
    match matches.subcommand()? {
        ("metrics", matches) => Some(ModulesCommand::Metrics {
            root: matches.get_one::<String>("root").cloned()?,
        }),
        ("cut", matches) => Some(ModulesCommand::Cut {
            from: matches.get_one::<String>("from").cloned()?,
            name: matches.get_one::<String>("name").cloned()?,
            modules: matches.get_many::<String>("modules")?.cloned().collect(),
            dry_run: matches.get_flag("dry_run"),
        }),
        ("ratchet", matches) => Some(ModulesCommand::Ratchet {
            record: matches.get_one::<String>("record").cloned()?,
            check: matches.get_flag("check"),
        }),
        _ => None,
    }
}

fn adjudicate_of(matches: &ArgMatches) -> Option<Command> {
    matches
        .get_one::<Harness>("harness")
        .map(|harness| Command::Hook {
            harness: *harness,
            instant: matches.get_one::<String>("instant").cloned(),
            show_input: flag(matches, "show_input"),
            event: matches.get_one::<String>("event").cloned(),
        })
}

fn payload_of(matches: &ArgMatches) -> Option<Command> {
    match matches.subcommand()? {
        ("field", inner) => Some(Command::HookField {
            harness: *inner.get_one::<Harness>("harness")?,
            field: *inner.get_one::<HookFieldName>("name")?,
        }),
        _ => None,
    }
}

fn forge_of(matches: &ArgMatches) -> Option<ForgeCommand> {
    match matches.subcommand()? {
        ("intake", matches) => Some(ForgeCommand::Intake {
            event: matches.get_one::<String>("event").cloned(),
            from: matches.get_one::<String>("from").cloned(),
        }),
        ("poll", matches) => Some(ForgeCommand::Poll {
            every: matches.get_one::<String>("every").cloned(),
        }),
        _ => None,
    }
}

fn test_of(matches: &ArgMatches) -> Option<TestCommand> {
    match matches.subcommand()? {
        ("replay", matches) => Some(TestCommand::Replay {
            base: matches.get_one::<String>("base")?.clone(),
            json: matches.get_flag("json"),
            structural: matches.get_flag("structural"),
        }),
        ("select", matches) => Some(TestCommand::Select {
            base: matches.get_one::<String>("base")?.clone(),
            json: matches.get_flag("json"),
        }),
        _ => None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    #[cfg(test)]
    use crate::surface_table::{SURFACE, ValueDecl};

    /// Parse an argv the way the binary does, through the built tree.
    fn parse(argv: &[&str]) -> Cli {
        let matches = surface::command()
            .try_get_matches_from(std::iter::once("batten").chain(argv.iter().copied()))
            .expect("argv parses");
        from_matches(&matches)
    }

    /// THE PARSE'S ENVIRONMENT (CLOUD-2904 AU30): an environment-backed flag is
    /// filled from the environment the parse is handed — argv first, an empty
    /// value unset. Fails by: the process read (clap's own, or the slot's),
    /// where neither ref is set.
    #[test]
    fn an_environment_backed_flag_is_filled_from_the_environment_handed() {
        let argv = |words: &[&str]| -> Vec<std::ffi::OsString> {
            std::iter::once("batten")
                .chain(words.iter().copied())
                .map(std::ffi::OsString::from)
                .collect()
        };
        let env = |value: &str| {
            batten_ambient::host::HostEnv::default()
                .sealed()
                .set("BATTEN_CONFIG_FROM", value)
        };
        let parsed = |env: &batten_ambient::host::HostEnv, words: &[&str]| {
            try_parse(env, &Followed::decided(), &argv(words)).expect("argv parses")
        };
        assert_eq!(
            parsed(&env("origin/au30"), &["spec"])
                .config_from
                .as_deref(),
            Some("origin/au30")
        );
        assert_eq!(
            parsed(
                &env("origin/au30"),
                &["--config-from", "origin/argv", "spec"]
            )
            .config_from
            .as_deref(),
            Some("origin/argv")
        );
        assert_eq!(parsed(&env(""), &["spec"]).config_from, None);
    }

    /// The smallest argv that satisfies a declared command's required arguments.
    ///
    /// Values come from the declaration itself — a `ValueEnum` flag is given its
    /// first accepted token — so a new required flag needs no edit here.
    fn argv_for(path: &str) -> Vec<String> {
        let mut argv: Vec<String> = path.split(' ').map(ToOwned::to_owned).collect();
        let decl = SURFACE
            .iter()
            .find(|decl| decl.path == path)
            .expect("path is declared");
        for flag in decl.flags {
            let value = match flag.value {
                // A counted flag consumes nothing, so it never contributes a
                // token to the minimal argv — and it is never required.
                ValueDecl::Count => continue,
                // A trailing variadic is required and positional, so the minimal
                // argv needs `--` plus one token for the child.
                ValueDecl::Trailing => {
                    argv.push("--".to_owned());
                    argv.push("true".to_owned());
                    continue;
                }
                ValueDecl::Bool => {
                    if flag.required {
                        argv.push(format!("--{}", flag.long.expect("a bool flag has a long")));
                    }
                    continue;
                }
                ValueDecl::Str | ValueDecl::StrMany => "placeholder".to_owned(),
                ValueDecl::Enum { parser, default } => match default {
                    Some(_) => continue,
                    None => parser()
                        .possible_values()
                        .and_then(|mut values| values.next())
                        .map(|value| value.get_name().to_owned())
                        .expect("a ValueEnum flag offers at least one token"),
                },
            };
            if !flag.required {
                continue;
            }
            if let Some(long) = flag.long {
                argv.push(format!("--{long}"));
            }
            argv.push(value);
        }
        argv
    }

    /// The parsed command for a declared path's minimal argv plus `extra`, as
    /// its `Debug` rendering.
    fn dispatched(path: &str, extra: &[&str]) -> String {
        let mut argv = argv_for(path);
        argv.extend(extra.iter().map(|word| (*word).to_owned()));
        let borrowed: Vec<&str> = argv.iter().map(String::as_str).collect();
        format!("{:?}", parse(&borrowed).command)
    }

    /// Fails by: a doctor sub-verb falling through to the bare report, which
    /// every-leaf-dispatches cannot see because the bare report is a command.
    #[test]
    fn every_doctor_sub_verb_selects_its_own_report() {
        for (path, variant) in [
            ("doctor hooks", "Hooks"),
            ("doctor mediator", "Mediator"),
            ("doctor session", "Session"),
            ("doctor egress", "Egress"),
            ("doctor gate", "CommitGate"),
            ("doctor forge", "Forge"),
            ("doctor gaps", "Gaps"),
            ("doctor config", "Config"),
            ("doctor toolchain", "Toolchain"),
            ("doctor target", "Target"),
        ] {
            let shown = dispatched(path, &[]);
            assert!(
                shown.starts_with(&format!("Some(Doctor {{ command: {variant}")),
                "{path}: {shown}"
            );
        }
        assert!(dispatched("doctor hooks", &["--json"]).contains("json: true"));
    }

    /// Fails by: a typed `--adopt-from` not implying `--adopt`.
    #[test]
    fn naming_an_orphan_implies_adopting_one() {
        assert!(dispatched("claim check", &["--adopt-from", "x"]).contains("adopt: true"));
        assert!(dispatched("claim check", &[]).contains("adopt: false"));
    }

    /// Fails by: an `--arg` dropped, or a count read as a constant.
    #[test]
    fn every_step_arg_and_every_count_is_read_as_typed() {
        let shown = dispatched("step check", &["--arg", "a", "--arg", "b"]);
        assert!(shown.contains(r#"args: ["a", "b"]"#), "{shown}");
        let shown = dispatched("verdict", &["--findings", "3", "--unjudgeable", "2"]);
        assert!(shown.contains("findings: 3, unjudgeable: 2"), "{shown}");
    }

    #[test]
    fn every_leaf_verb_dispatches() {
        // The other half of the derivation gate. `surface.rs` pins that every
        // declared path reaches the parser; this pins that every *leaf* path
        // reaches a typed arm. Without it a new row parses fine and then falls
        // through `command_of` to `None`, which `run` reads as a bare
        // invocation — a declared verb silently exiting 0 having done nothing.
        for decl in SURFACE {
            if SURFACE
                .iter()
                .any(|other| other.path.starts_with(&format!("{} ", decl.path)))
            {
                continue; // a noun; its leaves carry the dispatch
            }
            let argv = argv_for(decl.path);
            let borrowed: Vec<&str> = argv.iter().map(String::as_str).collect();
            assert!(
                parse(&borrowed).command.is_some(),
                "{} parses but does not dispatch",
                decl.path
            );
        }
    }

    #[test]
    fn a_bare_invocation_chooses_no_command() {
        let matches = surface::command()
            .try_get_matches_from(["batten"].iter())
            .expect_err("a bare invocation is clap's help path");
        assert!(matches.use_stderr(), "the listing is a usage error, exit 1");
    }

    #[test]
    fn the_global_flag_is_read_after_a_subcommand() {
        // `--strictness` is global, so it must resolve identically whether it
        // precedes or follows the verb — otherwise a flag would apply to one
        // verb and not another, which §8's precedence chain forbids.
        let before = parse(&["--strictness", "strict", "check"]);
        let after = parse(&["check", "--strictness", "strict"]);
        assert_eq!(before, after);
        assert_eq!(before.strictness, Some(Strictness::Strict));
    }

    #[test]
    fn spec_format_defaults_to_json() {
        assert_eq!(
            parse(&["spec"]).command,
            Some(Command::Spec {
                format: SpecFormat::Json
            })
        );
    }

    #[test]
    fn a_positional_reaches_its_typed_arm() {
        assert_eq!(
            parse(&["receipt", "status", "verify"]).command,
            Some(Command::Receipt {
                command: ReceiptCommand::Status {
                    check: "verify".to_owned(),
                    or: Vec::new(),
                    key: ReceiptKey::Head,
                    base: None,
                    json: false,
                }
            })
        );
    }

    /// The default is the contract, not a convenience (CLOUD-741). `--key` was
    /// added to an existing verb, so every caller predating it supplies nothing
    /// — and any default but `head` would silently re-point them at a receipt
    /// they never asked about. Asserted rather than left to `ReceiptKey`'s
    /// `#[default]`, which a future variant could move without failing anything
    /// here.
    #[test]
    fn an_absent_key_is_the_sha_keying_every_earlier_caller_meant() {
        let Some(Command::Receipt {
            command: ReceiptCommand::Status { key, .. },
        }) = parse(&["receipt", "status", "verify"]).command
        else {
            panic!("receipt status parses to its own arm")
        };
        assert_eq!(key, ReceiptKey::Head);
    }

    #[test]
    fn the_branch_keying_is_selectable() {
        assert_eq!(
            parse(&["receipt", "status", "claim", "--key", "branch"]).command,
            Some(Command::Receipt {
                command: ReceiptCommand::Status {
                    check: "claim".to_owned(),
                    or: Vec::new(),
                    key: ReceiptKey::Branch,
                    base: None,
                    json: false,
                }
            })
        );
    }

    /// `--or` is repeatable and ORDERED (CLOUD-843): `verify`'s claim step names
    /// three receipt kinds, and each occurrence must survive rather than the last
    /// one winning — `ArgAction::Set` would have kept only `carry`.
    #[test]
    fn every_alternative_check_survives_in_the_order_written() {
        assert_eq!(
            parse(&[
                "receipt", "status", "claim", "--or", "bot", "--or", "carry", "--key", "branch",
            ])
            .command,
            Some(Command::Receipt {
                command: ReceiptCommand::Status {
                    check: "claim".to_owned(),
                    or: vec!["bot".to_owned(), "carry".to_owned()],
                    key: ReceiptKey::Branch,
                    base: None,
                    json: false,
                }
            })
        );
    }

    /// The spelling the config uses, byte for byte. A `[[rule]]`'s `key` column
    /// deserializes `head`/`branch`, and `ReceiptKey` carries an explicit
    /// `clap(rename_all)` so the two cannot drift — a variant accepted here under
    /// a spelling the config rejects would mean the surfaces disagree about what
    /// was asked for.
    ///
    /// Asserted at the clap layer rather than through `parse`, which panics on a
    /// rejected argv by design: the refusal *is* the behaviour under test.
    #[test]
    fn the_cli_and_the_config_name_the_keying_alike() {
        for token in ["Branch", "BRANCH", "branches"] {
            assert!(
                surface::command()
                    .try_get_matches_from(["batten", "receipt", "status", "claim", "--key", token])
                    .is_err(),
                "`--key {token}` is not a spelling the config would accept"
            );
        }
        for token in ["head", "branch"] {
            assert!(
                surface::command()
                    .try_get_matches_from(["batten", "receipt", "status", "claim", "--key", token])
                    .is_ok(),
                "`--key {token}` is the config's own spelling"
            );
        }
    }

    /// Fails by: a defaulted enum read as typed when nobody typed it, or a
    /// typed one dropped.
    #[test]
    fn only_a_typed_exec_format_reaches_the_request() {
        let exec = |argv: &[&str]| match parse(argv).command {
            Some(Command::Exec(request)) => request,
            other => panic!("exec parses to its own arm: {other:?}"),
        };
        let typed = exec(&["exec", "--format", "json", "--", "true"]);
        assert_eq!(typed.format, Some(crate::config_model::OutputFormat::Json));
        assert_eq!(exec(&["exec", "--", "true"]).format, None);
    }

    /// Fails by: `step env`'s `--exclude` taking one value, so a second
    /// exclusion is refused or replaces the first rather than joining it.
    #[test]
    fn step_env_excludes_every_name_it_is_given() {
        let Some(Command::Step {
            command: StepCommand::Env { exclude, patterns },
        }) = parse(&[
            "step",
            "env",
            "--exclude",
            "A_PID",
            "--exclude",
            "B_PID",
            "--",
            "A*",
        ])
        .command
        else {
            panic!("step env parses to its own arm");
        };
        assert_eq!(exclude, ["A_PID", "B_PID"]);
        assert_eq!(patterns, ["A*"]);
    }

    /// Fails by: an empty reference read as one to replay against.
    #[test]
    fn an_empty_land_reference_is_the_declared_trunk() {
        let reference = |argv: &[&str]| match parse(argv).command {
            Some(Command::Land {
                command: LandCommand::Replay { reference, .. },
            }) => reference,
            other => panic!("land replay parses to its own arm: {other:?}"),
        };
        assert_eq!(
            reference(&["land", "replay", "main"]),
            Some("main".to_owned())
        );
        assert_eq!(reference(&["land", "replay", ""]), None);
    }

    #[test]
    fn sbom_and_dist_carry_the_flags_they_were_given() {
        let Some(Command::Sbom(sbom)) = parse(&["sbom", "--binary", "b", "--names"]).command else {
            panic!("sbom parses to its own arm")
        };
        assert_eq!(sbom.binary.as_deref(), Some("b"));
        assert!(sbom.names);
        let Some(Command::Dist(dist)) = parse(&["dist", "x86_64-unknown-linux-gnu"]).command else {
            panic!("dist parses to its own arm")
        };
        assert_eq!(dist.target, "x86_64-unknown-linux-gnu");
        assert!(!dist.stem);
    }
}
