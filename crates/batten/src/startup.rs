//! Repo-committed rules governing what a container must be, and how it is
//! repaired (CLOUD-1324).
//!
//! # The gap this closes
//!
//! Everything about a session's environment that was checkable lived in one of
//! two places, and neither was a rule. `doctor` carried a hardcoded list of
//! engine-level checks, and one repair — putting the merged hook surfaces back —
//! was a `bool` in the `[hook]` table. So a consumer could not say what ITS
//! container needs, and every new precondition meant an engine change.
//!
//! The container these rules exist for is provisioned by a single **Setup
//! script** field and a single **Environment variables** field on a hosting
//! platform. Nothing in a repository writes those fields and nothing in a
//! repository can read them back. What a repository CAN do is state, in its
//! committed authority, what the RESULT has to look like — and then check it,
//! and repair it. That is what a `[[startup]]` row is.
//!
//! # Sibling to `[[provision]]`, and the split is the subject
//!
//! [`crate::provision`] is CLOUD-90's binary manifest: a pinned version, a URL
//! and a checksum for one fetched tool, with `provision status` deciding and
//! `provision apply` fixing. It answers *is this artifact the one we pinned*.
//! This table answers *is this container the one we declared* — a question whose
//! subject is the machine rather than a file, and whose repairs are commands
//! rather than downloads.
//!
//! **The check/fix duality is `provision`'s, deliberately reused rather than
//! reinvented.** House-style §9 states it, `provision status`/`provision apply`
//! established it here first, and `batten startup` / `batten startup --repair`
//! is the same shape one noun over. What is new is only the subject.
//!
//! # Harness-agnostic by construction, which is the point of the table
//!
//! A row names a command and an exit code. It does not know which agent harness
//! is running, which platform provisioned the box, or what the setup script
//! said. Even the one repair the engine itself owns — putting the merged hook
//! surfaces back — is declared as an ordinary row whose repair is a `batten`
//! invocation, and that verb is ranged over every adapter rather than keyed to
//! one, so a seventh harness is covered the day it lands.
//!
//! That is deliberately the opposite of what this replaced. `[hook]
//! reclaim_at_session_start` was a boolean about one harness-shaped repair,
//! living in a table about hook events; a second repair would have meant a
//! second boolean, and a consumer with a repair of its own had nowhere to put
//! it.
//!
//! # Gates decide, never estimate (non-negotiable rule 3)
//!
//! A row's `check` resolves to a command and an exit code over a real object.
//! There is no gated-model verdict, no heuristic, and no "looks fine". A check that
//! could not be SPAWNED is a could-not-look and is reported as such — never as
//! passing, which would be the false green this whole tool exists to refuse, and
//! never as a reason to repair, which would make an unreadable check into a
//! licence to mutate.
//!
//! # Report by default; repair when asked, or when the rule already said so
//!
//! [`evaluate`] runs the checks and nothing else. [`repair`] additionally runs
//! each failing row's repair and **re-runs its check**. A repair whose own check
//! still fails afterwards is reported as `repair-failed` rather than assumed to
//! have worked: a repair that reports success without re-deciding is a sensor
//! wearing a gate's clothes, and it is the difference between this and a script.
//!
//! At session start the repairs run without anyone passing a flag, and the
//! reason is not convenience: **declaring a repair in the committed authority IS
//! the consumer's authorisation to run it.** The flag exists because a verb that
//! mutates must say so on its own surface, and because a person or a setup
//! script invoking this out of band should have to name what they are asking
//! for.
//!
//! # Output is a pointer (non-negotiable rule 4)
//!
//! A row renders as its own declared `id` and a verdict token. The command it
//! ran, that command's output, and any path it touched are never emitted — the
//! id is a token out of the reader's own committed config, and what it means is
//! written down there, once, in the row's `gloss`.

use crate::capture::Streamed as _;
use crate::hook::HarnessExt as _;
use std::path::Path;

use serde::Serialize;

#[cfg(test)]
use crate::config_check::startup::validate;
use crate::config_model::{Decided, Startup};

/// What one row decided, in the §6 pointer shape.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Outcome {
    /// The row's declared id.
    pub id: String,
    /// Whether the environment is right, after any repair this run performed.
    pub ok: bool,
    /// The verdict token, absent when the row passed on the first look.
    ///
    /// Omitted rather than nulled on a plain pass, matching
    /// [`crate::doctor::Check`]'s rendering: a key whose only value is null is a
    /// field every reader has to learn to ignore.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<&'static str>,
}

/// The check failed on the first look and passed after this run's repair.
pub const REPAIRED: &str = "repaired";
/// The check failed and the row declares no repair.
pub const NOT_PROVISIONED: &str = "not-provisioned";
/// The check failed, the repair ran, and the check still fails.
pub const REPAIR_FAILED: &str = "repair-failed";
/// The repair itself could not be spawned.
pub const REPAIR_UNRUNNABLE: &str = "repair-unrunnable";
/// The check itself could not be spawned — a could-not-look, never a pass.
pub const CHECK_UNRUNNABLE: &str = "check-unrunnable";

impl Outcome {
    /// The pointer line this outcome renders as (§6), without a trailing newline.
    ///
    /// A repaired row renders `ok` **and says so**: a reader who ran `--repair`
    /// should be able to see which rows it actually moved, because a repair that
    /// runs every time is a repair whose check is wrong.
    #[must_use]
    pub fn line(&self) -> String {
        match (self.ok, self.reason) {
            (true, Some(reason)) => format!("{} ok {reason}", self.id),
            (true, None) => format!("{} ok", self.id),
            (false, Some(reason)) => format!("{} failed {reason}", self.id),
            // Unreachable through the constructors below, and rendered rather
            // than panicked on for the reason library code never panics here: a
            // startup report that aborted the session would be a diagnostic
            // taking the run down with it.
            (false, None) => format!("{} failed", self.id),
        }
    }

    /// This row as the class a failing one belongs to, or `None` when it
    /// passed (CLOUD-2078).
    #[must_use]
    pub fn finding(&self) -> Option<crate::refusal::Refusal> {
        if self.ok {
            return None;
        }
        let subjects =
            crate::doctor::finding_subjects(&self.id, self.reason.unwrap_or("failed"), &[]);
        Some(crate::doctor::workspace_refusal(
            &subjects,
            crate::refusal::Fix::None,
        ))
    }

    fn passed(id: &str) -> Self {
        Self {
            id: id.to_owned(),
            ok: true,
            reason: None,
        }
    }

    fn repaired(id: &str) -> Self {
        Self {
            id: id.to_owned(),
            ok: true,
            reason: Some(REPAIRED),
        }
    }

    fn failed(id: &str, reason: &'static str) -> Self {
        Self {
            id: id.to_owned(),
            ok: false,
            reason: Some(reason),
        }
    }
}

/// The built-in step's id: harness registration, run before any declared row
/// and with or without a `batten.toml` (CLOUD-2953).
pub const HARNESS_REGISTRATION: &str = "harness-registration";

/// The built-in harness-registration step, first in every run of the rows
/// (CLOUD-2953), and the warnings it owes stderr.
///
/// A step rather than a `[[startup]]` row because the row needs a `batten.toml`
/// and the repair must not: the setup script runs from the home, in no
/// repository, and found `0 row(s)` there while the session it set up loaded no
/// batten hook at all.
///
/// The user level is [`crate::wiring::register_user`]'s; inside a repository the
/// committed surfaces are [`crate::wiring::register_committed`]'s, in both
/// postures. `repair` false is the check mode: nothing is written and an owed
/// write fails the step `not-provisioned`. A machine's user-level conflicts are
/// warnings only — the step stays `ok` and the exit code does not move.
#[must_use]
pub fn registration(
    cache: &crate::run_cache::ParseCache,
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    repair: bool,
) -> (Outcome, Vec<String>) {
    let Some(home) = crate::hook::home_dir(cache) else {
        return (
            Outcome::failed(HARNESS_REGISTRATION, CHECK_UNRUNNABLE),
            Vec::new(),
        );
    };
    let repo = crate::git::worktree_root(root).ok();
    let user = crate::wiring::register_user(cache, files, &home, repo.as_deref(), !repair);
    let committed = repo
        .as_deref()
        .map(|repo| crate::wiring::register_committed(files, repo, !repair))
        .transpose();
    let (Ok(user), Ok(committed)) = (user, committed) else {
        return (
            Outcome::failed(HARNESS_REGISTRATION, REPAIR_FAILED),
            Vec::new(),
        );
    };
    let warnings = user
        .conflicts
        .iter()
        .map(|conflict| {
            format!(
                "startup: {HARNESS_REGISTRATION}: {} {} holds {} hook registration(s) that are not batten's",
                conflict.harness.as_str(),
                conflict.surface,
                conflict.count
            )
        })
        .collect();
    let owed = !user.owed.is_empty()
        || committed
            .iter()
            .flatten()
            .any(|(_, events)| !events.is_empty());
    let outcome = match (owed, repair) {
        (false, _) => Outcome::passed(HARNESS_REGISTRATION),
        (true, true) => Outcome::repaired(HARNESS_REGISTRATION),
        (true, false) => Outcome::failed(HARNESS_REGISTRATION, NOT_PROVISIONED),
    };
    (outcome, warnings)
}

/// `startup`'s human arm, EVERY row rather than only the failing ones: a silent
/// pass over a row whose check never ran is indistinguishable from a row that
/// was never declared.
///
/// Forwards to [`Outcome::line`] rather than restating it: CLOUD-371 unifies
/// which types may reach the data channel, never what any of them renders, so
/// the bytes here are the bytes this type already emitted.
impl crate::output::Line for Outcome {
    fn line(&self) -> String {
        Outcome::line(self)
    }
}

/// Run one declared argv under `root` and report whether it exited zero.
///
/// `None` is could-not-look: the program could not be spawned at all, which is
/// a different answer from "it ran and said no" and must not be spelled the
/// same way.
///
/// Resolved through [`crate::rules::spawn_resolving`], which is what lets a row
/// name a program the project's pin provides rather than one that happens to be
/// on bare `PATH`. A second spawn path here would be a second authority over
/// that question, and the pinned program would be reached around the pin.
///
/// The child's streams are discarded, which is rule 4 holding at the boundary
/// rather than by convention: there is no path by which a check's output can
/// reach a report. Under [`Decided::SilentExit`] stdout is read rather than
/// discarded, and the bound is unchanged — the only thing that leaves this
/// function is still a `bool`.
fn ran_clean(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    argv: &[String],
    decided_by: Decided,
) -> Option<bool> {
    let (program, operands) = argv.split_first()?;
    let rest: Vec<&str> = operands.iter().map(String::as_str).collect();
    crate::rules::spawn_resolving(cache, Some(root), program, |program, extra| {
        let mut command = batten_ambient::process::declared_in(&cache.env(), program);
        command
            .args(extra)
            .args(&rest)
            .current_dir(root)
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        match decided_by {
            Decided::ExitStatus => command
                .stdout(std::process::Stdio::null())
                .status()
                .map(|status| status.success()),
            // `output()` rather than a piped `status()`: a check that writes more
            // than a pipe buffer and is never drained deadlocks, and a gate that
            // hangs is worse than one that answers wrong.
            Decided::SilentExit => command
                .streamed_output_keeping(crate::capture::Keep {
                    stdin: true,
                    stdout: false,
                    stderr: true,
                })
                .map(|out| out.status.success() && out.stdout.iter().all(u8::is_ascii_whitespace)),
        }
    })
    .ok()
}

/// A derived row listing an environment the repository configures nothing for
/// (CLOUD-2633). Never repaired: an install of an environment with no
/// configuration installs nothing and would then report the row satisfied.
pub const ENVIRONMENT_UNCONFIGURED: &str = "environment-unconfigured";

/// Decide every row without repairing anything.
///
/// This is what bare `batten startup` does. It SPAWNS — a row's check is a
/// command the operator declared — so the verb is classified the way `enforce`
/// is rather than the way `check` is, and §5's reading of that is unchanged
/// here. What it does not do is mutate, which is the whole of `--repair`.
#[must_use]
pub fn evaluate(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    rows: &[Startup],
) -> Vec<Outcome> {
    rows.iter()
        .map(|row| match ran_unless_unconfigured(cache, root, row) {
            Err(unconfigured) => unconfigured,
            Ok(Some(true)) => Outcome::passed(&row.id),
            // `not-provisioned` WHETHER OR NOT A REPAIR IS DECLARED, because
            // that is what is true: this path ran no repair, so it cannot report
            // one as having failed. An earlier draft said `repair-failed` here
            // whenever a repair existed, which reads as "we tried and could not"
            // over a run that never tried — and it made the token useless for
            // the case it is actually for, a repair that runs and does not
            // satisfy its own check.
            Ok(Some(false)) => Outcome::failed(&row.id, NOT_PROVISIONED),
            Ok(None) => Outcome::failed(&row.id, CHECK_UNRUNNABLE),
        })
        .collect()
}

/// The row's check, or the [`ENVIRONMENT_UNCONFIGURED`] outcome when the row
/// installs an environment nothing configures — decided before anything runs.
fn ran_unless_unconfigured(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    row: &Startup,
) -> Result<Option<bool>, Outcome> {
    ran_unless_unconfigured_with(cache, root, row, &mut |root, argv, decided_by| {
        ran_clean(cache, root, argv, decided_by)
    })
}

/// How a row's argv is run: [`ran_clean`] in production, a case's in-process
/// dispatch in a test (CLOUD-2904).
pub(crate) type Runner<'a> = dyn FnMut(&Path, &[String], Decided) -> Option<bool> + 'a;

/// [`ran_unless_unconfigured`] through `run`.
fn ran_unless_unconfigured_with(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    row: &Startup,
    run: &mut Runner<'_>,
) -> Result<Option<bool>, Outcome> {
    if unconfigured(cache, root, row) {
        return Err(Outcome::failed(&row.id, ENVIRONMENT_UNCONFIGURED));
    }
    Ok(run(root, &row.check, row.decided_by))
}

/// Decide every row, repairing the ones that fail and declare a repair.
///
/// **The check is re-run after the repair**, and that is the property that makes
/// this a rule rather than a script. A repair reports what it did; a rule
/// reports what is now true. So `repair-failed` is a real outcome rather than an
/// unreachable branch — it is the one that tells a reader the repair does not
/// address its own check.
///
/// A row whose check could not be spawned is NOT repaired: the engine has no
/// evidence anything is wrong, and mutating on a could-not-look is the inverse
/// of the direction every other fact in this tree fails in.
#[must_use]
pub fn repair(cache: &crate::run_cache::ParseCache, root: &Path, rows: &[Startup]) -> Vec<Outcome> {
    repair_with(cache, root, rows, &mut |root, argv, decided_by| {
        ran_clean(cache, root, argv, decided_by)
    })
}

/// [`repair`], each argv run through `run` (CLOUD-2904).
pub fn repair_with(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    rows: &[Startup],
    run: &mut Runner<'_>,
) -> Vec<Outcome> {
    rows.iter()
        .map(|row| {
            let first = match ran_unless_unconfigured_with(cache, root, row, run) {
                Ok(first) => first,
                Err(unconfigured) => return unconfigured,
            };
            if first == Some(true) {
                return Outcome::passed(&row.id);
            }
            let (Some(false), Some(fix)) = (first, row.repair.as_ref()) else {
                return Outcome::failed(
                    &row.id,
                    if first.is_none() {
                        CHECK_UNRUNNABLE
                    } else {
                        NOT_PROVISIONED
                    },
                );
            };
            // A REPAIR IS ALWAYS READ BY ITS EXIT STATUS, whatever the row says
            // about its check. `decided_by` is a statement about a program that
            // reports rather than gates, and only the check has to gate; a repair
            // that legitimately narrates what it installed would otherwise be
            // read as having failed for having spoken.
            if run(root, fix, Decided::ExitStatus).is_none() {
                return Outcome::failed(&row.id, REPAIR_UNRUNNABLE);
            }
            // THE REPAIR'S OWN EXIT CODE IS DELIBERATELY NOT THE ANSWER. A repair
            // that exits zero having fixed nothing is exactly the false green a
            // rule exists to catch, and one that exits non-zero having fixed the
            // thing anyway is not a failure worth reporting. The check decides,
            // both times.
            if run(root, &row.check, row.decided_by) == Some(true) {
                Outcome::repaired(&row.id)
            } else {
                Outcome::failed(&row.id, REPAIR_FAILED)
            }
        })
        .collect()
}

/// Whether a derived row lists an environment no entry of `root` configures.
///
/// Read off the selector assignment [`crate::config_model::install_argv`] wrote, so the list decided
/// is the list that runs. Configured means some entry of `root` carries the
/// name as an inner `.`-separated segment of its own name — the tool's
/// spelling read off the tree, never written down here (non-negotiable rule
/// 1). A name configured only under a subdirectory reads as unconfigured: the
/// loud direction.
fn unconfigured(cache: &crate::run_cache::ParseCache, root: &Path, row: &Startup) -> bool {
    let Some(install) = row
        .preset
        .as_deref()
        .and_then(crate::config_model::install_of)
    else {
        return false;
    };
    let assignment = format!("{}=", install.selector);
    let Some(listed) = row
        .check
        .iter()
        .find_map(|arg| arg.strip_prefix(assignment.as_str()))
    else {
        return false;
    };
    let named: Vec<String> = cache.files().list(root).unwrap_or_default();
    listed
        .split(install.separator)
        .any(|environment| !configured(&named, environment))
}

/// Whether some name in `names` carries `environment` as an inner segment.
fn configured(names: &[String], environment: &str) -> bool {
    names.iter().any(|name| {
        let segments: Vec<&str> = name.trim_start_matches('.').split('.').collect();
        segments.len() > 2 && segments[1..segments.len() - 1].contains(&environment)
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    #[cfg(test)]
    fn row(id: &str, check: &[&str], repair: Option<&[&str]>) -> Startup {
        Startup {
            id: id.to_owned(),
            gloss: "a fixture row".to_owned(),
            check: check.iter().map(|s| (*s).to_owned()).collect(),
            decided_by: Decided::ExitStatus,
            repair: repair.map(|argv| argv.iter().map(|s| (*s).to_owned()).collect()),
            preset: None,
        }
    }

    /// A scratch directory this case owns, wiped first.
    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("batten-startup-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_passing_check_is_left_alone_and_its_repair_never_runs() {
        let dir = scratch("clean");
        let marker = dir.join("would-have-run");
        let rows = [row(
            "clean",
            &["true"],
            Some(&["touch", marker.to_str().unwrap()]),
        )];
        let out = repair(&crate::run_cache::ParseCache::off(), &dir, &rows);
        assert_eq!(out[0].line(), "clean ok");
        // The load-bearing half: without it this passes over a build that runs
        // every repair unconditionally and reports the check afterwards.
        assert!(!marker.exists(), "a passing row's repair must not run");
    }

    /// A reporter that says something and exits `0` is what
    /// [`Decided::SilentExit`] exists for, and this is the case the shipped
    /// `toolchain-is-provisioned` row was failing in production: `echo` here
    /// stands for `mise ls --current`, which names every missing tool and still
    /// exits zero.
    #[test]
    fn a_check_that_speaks_and_exits_zero_is_a_pass_by_status_and_a_failure_by_silence() {
        let dir = scratch("speaks");
        let mut talkative = row("speaks", &["echo", "aqua:some/tool (missing)"], None);

        assert_eq!(
            evaluate(
                &crate::run_cache::ParseCache::off(),
                &dir,
                std::slice::from_ref(&talkative)
            )[0]
            .line(),
            "speaks ok",
            "read by exit status alone, a reporter is indistinguishable from a gate"
        );

        talkative.decided_by = Decided::SilentExit;
        assert_eq!(
            evaluate(
                &crate::run_cache::ParseCache::off(),
                &dir,
                std::slice::from_ref(&talkative)
            )[0]
            .line(),
            "speaks failed not-provisioned"
        );
    }

    /// The other arm, so the mode is not merely "always fails": a command that
    /// exits `0` and says nothing still passes under it.
    #[test]
    fn silence_and_a_zero_exit_is_still_provisioned() {
        let rows = [Startup {
            decided_by: Decided::SilentExit,
            ..row("quiet", &["true"], None)
        }];
        assert_eq!(
            evaluate(
                &crate::run_cache::ParseCache::off(),
                &scratch("quiet"),
                &rows
            )[0]
            .line(),
            "quiet ok"
        );
    }

    /// Trailing whitespace is not speech. `mise ls --current --missing` writes a
    /// bare newline on some builds, and a row that failed on it would report a
    /// provisioned container as broken and then repair it every session.
    #[test]
    fn a_check_writing_only_whitespace_is_silent() {
        let rows = [Startup {
            decided_by: Decided::SilentExit,
            ..row("blank", &["echo", ""], None)
        }];
        assert_eq!(
            evaluate(
                &crate::run_cache::ParseCache::off(),
                &scratch("blank"),
                &rows
            )[0]
            .line(),
            "blank ok"
        );
    }

    /// A NON-ZERO EXIT IS STILL A FAILURE UNDER `SilentExit`, silence or not.
    /// The mode ADDS a way to fail; reading it as "only stdout decides" would
    /// turn a check that crashed before printing anything into a pass, which is
    /// the could-not-look-as-green direction the whole module refuses.
    #[test]
    fn silence_does_not_rescue_a_non_zero_exit() {
        let rows = [Startup {
            decided_by: Decided::SilentExit,
            ..row("failed-quietly", &["false"], None)
        }];
        assert_eq!(
            evaluate(
                &crate::run_cache::ParseCache::off(),
                &scratch("failed-quietly"),
                &rows
            )[0]
            .line(),
            "failed-quietly failed not-provisioned"
        );
    }

    /// A REPAIR IS READ BY ITS EXIT STATUS EVEN ON A `SilentExit` ROW. Installers
    /// narrate; `mise install --yes` prints a line per tool. A build that carried
    /// the row's mode into the repair would call every successful install a
    /// failure.
    #[test]
    fn a_talkative_repair_still_satisfies_a_silent_exit_row() {
        let dir = scratch("talkative-repair");
        // `ls` over a directory is the same shape as the row this is for: it
        // names what is outstanding, says nothing once nothing is, and exits `0`
        // either way. `rm -v` is the narrating repair.
        let staging = dir.join("outstanding");
        std::fs::create_dir_all(&staging).unwrap();
        let outstanding = staging.join("absent-tool");
        std::fs::write(&outstanding, b"").unwrap();
        let (staging, outstanding) = (
            staging.to_str().unwrap().to_owned(),
            outstanding.to_str().unwrap().to_owned(),
        );

        let rows = [Startup {
            decided_by: Decided::SilentExit,
            ..row(
                "installs",
                &["ls", staging.as_str()],
                Some(&["rm", "-v", outstanding.as_str()]),
            )
        }];
        assert_eq!(
            repair(&crate::run_cache::ParseCache::off(), &dir, &rows)[0].line(),
            "installs ok repaired"
        );
    }

    #[test]
    fn a_failing_check_with_no_repair_says_so_rather_than_pretending() {
        let rows = [row("bare", &["false"], None)];
        let out = evaluate(
            &crate::run_cache::ParseCache::off(),
            &scratch("bare"),
            &rows,
        );
        assert_eq!(out[0].line(), "bare failed not-provisioned");
        assert!(!out[0].ok);
    }

    /// A CHECK THAT COULD NOT BE SPAWNED IS NOT A PASS, and it is not a repair
    /// trigger either.
    ///
    /// Both halves are load-bearing. Reading could-not-look as ok is the false
    /// green the fact model refuses everywhere; reading it as "broken, fix it"
    /// would turn an unreadable check into a licence to mutate, which is the one
    /// direction a repair must never fail in.
    #[test]
    fn an_unspawnable_check_is_could_not_look_and_repairs_nothing() {
        let dir = scratch("unspawnable");
        let marker = dir.join("would-have-run");
        let rows = [row(
            "gone",
            &["batten-no-such-program-exists-here"],
            Some(&["touch", marker.to_str().unwrap()]),
        )];
        let out = repair(&crate::run_cache::ParseCache::off(), &dir, &rows);
        assert_eq!(out[0].line(), "gone failed check-unrunnable");
        assert!(
            !marker.exists(),
            "could-not-look is not a licence to mutate"
        );
    }

    /// THE PROPERTY THAT MAKES THIS A RULE RATHER THAN A SCRIPT: the check is
    /// re-run, so a repair that exits zero having fixed nothing is caught.
    #[test]
    fn a_repair_that_does_not_satisfy_its_own_check_is_reported() {
        let rows = [row("stuck", &["false"], Some(&["true"]))];
        let out = repair(
            &crate::run_cache::ParseCache::off(),
            &scratch("stuck"),
            &rows,
        );
        assert_eq!(out[0].line(), "stuck failed repair-failed");
    }

    /// THE MIRROR, and without it the case above is satisfied by a build that
    /// never reports a repair as working.
    ///
    /// The check is a file test and the repair creates the file, so the second
    /// reading genuinely differs from the first — which a pair of constant
    /// commands could not demonstrate.
    #[test]
    fn a_repair_that_satisfies_its_check_is_reported_as_repaired() {
        let dir = scratch("repaired");
        let target = dir.join("marker");
        let path = target.to_str().unwrap().to_owned();
        let rows = [row(
            "makes-it",
            &["test", "-f", &path],
            Some(&["touch", &path]),
        )];
        let out = repair(&crate::run_cache::ParseCache::off(), &dir, &rows);
        assert_eq!(
            out[0].line(),
            "makes-it ok repaired",
            "a reader running --repair should see which rows it moved"
        );
        assert!(target.exists(), "the repair actually ran");
    }

    #[test]
    fn evaluate_never_repairs_even_when_a_repair_is_declared() {
        let dir = scratch("readonly");
        let target = dir.join("marker");
        let path = target.to_str().unwrap().to_owned();
        let rows = [row(
            "untouched",
            &["test", "-f", &path],
            Some(&["touch", &path]),
        )];
        let out = evaluate(&crate::run_cache::ParseCache::off(), &dir, &rows);
        assert_eq!(
            out[0].line(),
            "untouched failed not-provisioned",
            "the read path ran no repair, so it may not report one as failed"
        );
        assert!(
            !target.exists(),
            "the read path must not mutate — that is the whole of `--repair`"
        );
    }

    #[test]
    fn an_unspawnable_repair_is_named_apart_from_one_that_ran_and_failed() {
        let rows = [row(
            "no-fixer",
            &["false"],
            Some(&["batten-no-such-program-exists-here"]),
        )];
        let out = repair(
            &crate::run_cache::ParseCache::off(),
            &scratch("no-fixer"),
            &rows,
        );
        assert_eq!(out[0].line(), "no-fixer failed repair-unrunnable");
    }

    #[test]
    fn a_row_that_could_never_decide_is_refused_at_load() {
        let rows = [row("empty", &[], None)];
        let err = validate(&rows).expect_err("an empty check is unusable");
        assert!(format!("{err}").contains("empty"), "{err}");
    }

    #[test]
    fn one_id_means_one_row() {
        let rows = [row("same", &["true"], None), row("same", &["false"], None)];
        assert!(validate(&rows).is_err());
    }

    #[test]
    fn a_row_with_no_gloss_is_refused_because_the_report_cannot_carry_one() {
        let mut rows = [row("mute", &["true"], None)];
        rows[0].gloss = "   ".to_owned();
        assert!(validate(&rows).is_err());
    }

    #[test]
    fn distinct_well_formed_rows_load() {
        let rows = [
            row("one", &["true"], None),
            row("two", &["true"], Some(&["true"])),
        ];
        assert!(validate(&rows).is_ok());
    }

    /// Fails by: the serialized row naming its default reading, or omitting a
    /// declared one.
    #[test]
    fn only_the_exit_status_reading_is_the_default() {
        assert!(Decided::ExitStatus.is_default());
        assert!(!Decided::SilentExit.is_default());
    }

    /// Fails by: a failing row carrying no class, a passing one carrying one,
    /// or the data channel's line diverging from the row's own.
    #[test]
    fn only_a_failing_row_is_a_finding_and_its_line_is_its_own() {
        assert!(
            Outcome::failed("broken", NOT_PROVISIONED)
                .finding()
                .is_some()
        );
        assert!(Outcome::passed("fine").finding().is_none());
        let repaired = Outcome::repaired("moved");
        assert_eq!(crate::output::Line::line(&repaired), "moved ok repaired");
    }

    // --- A preset's derived install (CLOUD-2633) -------------------------

    /// This repository's own flags, as a consumer passes them.
    const LOCKED: [&str; 3] = [
        "MISE_LOCKFILE=true",
        "MISE_LOCKED=1",
        "MISE_AQUA_GITHUB_ATTESTATIONS=false",
    ];

    /// A config enabling `mise` for `environments`, placed by one row.
    fn placed(environments: &str) -> crate::config_model::Config {
        let flags: Vec<String> = LOCKED.iter().map(|flag| format!("\"{flag}\"")).collect();
        crate::config::parse(
            &crate::run_cache::ParseCache::off(),
            &format!(
                "version = 1\n\n[[rule]]\nid = \"task reach loose\"\nkind = \"policy\"\n\
                 scope = \"mediated_call\"\npreset = \"mise\"\nseverity = \"warn\"\n\
                 environments = {environments}\ninstall_env = [{}]\n\n\
                 [[startup]]\nid = \"toolchain\"\ngloss = \"the listed environments are installed\"\n\
                 preset = \"mise\"\n",
                flags.join(", ")
            ),
            "test",
        )
        .unwrap()
    }

    /// A root holding a configuration file for each of `environments`.
    fn configured_root(name: &str, environments: &[&str]) -> std::path::PathBuf {
        let dir = scratch(name);
        for env in environments {
            std::fs::write(dir.join(format!("tool.{env}.toml")), "").unwrap();
        }
        dir
    }

    fn owned(argv: &[&str]) -> Vec<String> {
        argv.iter().map(|s| (*s).to_owned()).collect()
    }

    /// Fails by: the selector naming any environment but `agent`, a flag
    /// dropped or added, or the check and repair running under different
    /// environments.
    #[test]
    fn the_agent_install_sets_the_agent_env_and_the_locked_flags_and_nothing_else() {
        let config = placed("[\"agent\"]");
        let rows = crate::config_model::derive_startup(config.startup(), config.rules());
        let prefix = [
            "env",
            "MISE_ENV=agent",
            LOCKED[0],
            LOCKED[1],
            LOCKED[2],
            "mise",
        ];
        assert_eq!(
            rows[0].check,
            owned(&[&prefix[..], &["ls", "--current", "--missing"]].concat())
        );
        assert_eq!(
            rows[0].repair.as_deref(),
            Some(&owned(&[&prefix[..], &["install", "--yes"]].concat())[..])
        );
        assert_eq!(rows[0].decided_by, Decided::SilentExit);
        assert_eq!(
            (rows[0].id.as_str(), rows[0].preset.as_deref()),
            ("toolchain", Some("mise"))
        );
    }

    /// Fails by: a listed env missing from the selector, or an unlisted one
    /// present though the tree configures it.
    #[test]
    fn an_env_not_listed_is_not_installed() {
        let config = placed("[\"agent\", \"dev\"]");
        let rows = crate::config_model::derive_startup(config.startup(), config.rules());
        let repair = rows[0].repair.clone().unwrap();
        assert!(
            repair.contains(&String::from("MISE_ENV=agent,dev")),
            "{repair:?}"
        );
        assert!(
            !repair
                .iter()
                .any(|arg| arg.split(['=', ',']).any(|part| part == "ci")),
            "{repair:?}"
        );
    }

    /// Fails by: an environment the repository configures nothing for being
    /// checked or installed — an install of it installs nothing, and the row
    /// would then report the toolset present.
    #[test]
    fn an_unknown_environment_is_refused_and_never_repaired() {
        let root = configured_root("derive-unknown", &["agent"]);
        let config = placed("[\"agent\", \"prod\"]");
        let marker = root.join("repaired");
        let rows: Vec<Startup> =
            crate::config_model::derive_startup(config.startup(), config.rules())
                .into_iter()
                .map(|row| Startup {
                    // The derived selector kept, the tool swapped for one that
                    // passes, so only the configuration question can fail the row.
                    check: owned(&["env", "MISE_ENV=agent,prod", "true"]),
                    repair: Some(owned(&["touch", marker.to_str().unwrap()])),
                    ..row
                })
                .collect();
        assert_eq!(
            repair(&crate::run_cache::ParseCache::off(), &root, &rows)[0].line(),
            "toolchain failed environment-unconfigured"
        );
        assert!(!marker.exists(), "an unconfigured environment was repaired");
        // A segment at the edge of a name is the stem or the extension, never
        // an environment.
        std::fs::write(root.join("prod.toml"), "").unwrap();
        assert_eq!(
            evaluate(&crate::run_cache::ParseCache::off(), &root, &rows)[0].line(),
            "toolchain failed environment-unconfigured"
        );
        // The anti-vacuity half: configured, the row is decided by its check.
        std::fs::write(root.join("tool.prod.toml"), "").unwrap();
        assert_eq!(
            evaluate(&crate::run_cache::ParseCache::off(), &root, &rows)[0].line(),
            "toolchain ok"
        );
    }

    /// Fails by: the tree listed from the process's disk instead of the run's
    /// filesystem — the in-memory root then lists nothing, and an environment
    /// it configures reads as unconfigured.
    #[test]
    fn the_root_is_listed_through_the_run_s_filesystem() {
        use crate::fsio::files::Files as _;
        let files = std::sync::Arc::new(crate::fsio::memory::Memory::new());
        let cache = crate::run_cache::ParseCache::off().with_files(files.clone());
        let root = Path::new("/repo");
        files.create_dir_all(root).unwrap();
        files.replace(&root.join("tool.agent.toml"), b"").unwrap();
        let config = placed("[\"agent\", \"prod\"]");
        let row = crate::config_model::derive_startup(config.startup(), config.rules())
            .into_iter()
            .next()
            .unwrap();
        assert!(
            unconfigured(&cache, root, &row),
            "prod is configured nowhere"
        );
        files.replace(&root.join("tool.prod.toml"), b"").unwrap();
        assert!(!unconfigured(&cache, root, &row), "both are configured");
    }

    /// Fails by: a rule of the row's preset that lists no environments read
    /// as the one parameterising it (`&&` for `||`), so the row is derived
    /// with an empty selector instead of passing through unchanged.
    #[test]
    fn a_preset_rule_listing_no_environments_derives_nothing() {
        let config = placed("[\"agent\"]");
        let mut rule = config.rules()[0].clone();
        rule.environments = None;
        assert_eq!(
            crate::config_model::derive_startup(config.startup(), &[rule]),
            config.startup().clone()
        );
    }

    /// Fails by: a name's last segment, its extension, read as an inner
    /// segment (`len - 1` for `len / 1`), so `tool.x.prod` configures `prod`.
    #[test]
    fn an_environment_named_only_by_an_extension_is_not_configured() {
        let names = [String::from("tool.x.prod")];
        assert!(!configured(&names, "prod"));
        assert!(configured(&names, "x"), "the inner segment is configured");
    }

    /// Fails by: a name of one or two segments sliced for its inner segments
    /// anyway (`||` for `&&`), which panics on a dotless directory entry
    /// such as `src` rather than reading it as configuring nothing (CLOUD-2789).
    #[test]
    fn a_name_without_inner_segments_configures_nothing() {
        let names = [String::from("src"), String::from("tool.toml")];
        assert!(!configured(&names, "src"));
        assert!(!configured(&names, "toml"));
    }

    /// Hand-written rows pass through untouched and in order.
    #[test]
    fn a_config_with_no_preset_row_derives_nothing() {
        let rows = [row("one", &["true"], None)];
        assert_eq!(
            crate::config_model::derive_startup(&rows, &[]),
            rows.to_vec()
        );
    }

    /// A fixture standing in for the tool, run by `sh`: `ls` names each env in
    /// the selector with no install marker, `install` writes one per env and
    /// records the lock flag it ran under. No network, no real install.
    const FIXTURE_TOOL: &str = "here=$(dirname \"$0\")\nIFS=,\nfor env in $MISE_ENV; do\n\
         case \"$1\" in\n\
         ls) [ -e \"$here/installed.$env\" ] || echo \"$env (missing)\" ;;\n\
         install) touch \"$here/installed.$env\"; echo \"$MISE_LOCKED\" > \"$here/locked\" ;;\n\
         esac\ndone\n";

    /// The derived argv with its program replaced by `sh <fixture>`, and
    /// nothing else touched.
    fn through_fixture(argv: &[String], fixture: &std::path::Path) -> Vec<String> {
        argv.iter()
            .flat_map(|arg| {
                if arg == "mise" {
                    vec![String::from("sh"), fixture.to_str().unwrap().to_owned()]
                } else {
                    vec![arg.clone()]
                }
            })
            .collect()
    }

    /// Fails by: an absent toolset reported as provisioned, the repair not
    /// installing it, the repair installing an env the tree configures but
    /// nobody listed, or the install running without the consumer's lock flag.
    #[test]
    fn the_absent_agent_toolset_is_reported_and_the_repair_installs_only_it() {
        if !cfg!(unix) {
            return;
        }
        let dir = configured_root("derive-fixture", &["agent", "ci"]);
        let fixture = dir.join("tool");
        std::fs::write(&fixture, FIXTURE_TOOL).unwrap();
        let config = placed("[\"agent\"]");
        let derived = crate::config_model::derive_startup(config.startup(), config.rules());
        let rows = [Startup {
            check: through_fixture(&derived[0].check, &fixture),
            repair: derived[0]
                .repair
                .as_deref()
                .map(|argv| through_fixture(argv, &fixture)),
            ..derived[0].clone()
        }];
        assert_eq!(
            evaluate(&crate::run_cache::ParseCache::off(), &dir, &rows)[0].line(),
            "toolchain failed not-provisioned"
        );
        assert!(
            !dir.join("installed.agent").exists(),
            "evaluate must not install"
        );
        assert_eq!(
            repair(&crate::run_cache::ParseCache::off(), &dir, &rows)[0].line(),
            "toolchain ok repaired"
        );
        assert!(dir.join("installed.agent").exists());
        assert!(
            !dir.join("installed.ci").exists(),
            "an unlisted env was installed"
        );
        assert_eq!(
            crate::fsio::stream::source_text(dir.join("locked"))
                .unwrap()
                .trim(),
            "1"
        );
        assert_eq!(
            evaluate(&crate::run_cache::ParseCache::off(), &dir, &rows)[0].line(),
            "toolchain ok"
        );
    }
}
