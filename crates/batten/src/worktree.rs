//! At-risk work detection (CLOUD-51) — `batten worktree status`.
//!
//! Three ways work can exist and not be safe, as one read-effect gate:
//!
//! * **uncommitted** — the working tree is not porcelain-clean.
//! * **unpushed** — the branch carries commits with no patch-equivalent on its
//!   upstream.
//! * **no-upstream** — the branch tracks nothing, *and* the landing target
//!   cannot account for its work. Its own category rather than a flavour of
//!   `unpushed` (§5 names the line): the two have different fixes, and a reader
//!   told only "unpushed" runs `git push` and gets an error. It is conditioned
//!   on the unlanded verdict because absence of an upstream is not safety but is
//!   not danger on its own either — a branch already landed on the trunk has
//!   nothing to lose by tracking nothing, and raising it there would flag every
//!   finished local branch forever.
//! * **unlanded** — no patch-equivalent on the ref work must land on.
//!
//! ## The target, and the third answer
//!
//! [`crate::config_model::Config::must_land_on`] names the target; absent, the
//! engine resolves the remote's recorded default branch, because work lands on
//! the trunk unless told otherwise. Where **no** target resolves, the verdict is
//! [`Unlanded::NotComputable`] — a third answer an `Option` cannot express,
//! since it could not tell "asked and clean" from "never asked".
//!
//! Not-computable is at-risk work and **never suppresses the facts beside it**.
//! This was a usage error until CLOUD-51's `DoD` audit, which meant a repository
//! with no target got no report at all — not the dirty tree, not the branch
//! tracking nothing. The configuration most likely to be a fresh, at-risk
//! checkout was the one the gate stayed silent about. A target the author *named
//! and got wrong* is still exit 1: that is a config error, a different mistake
//! from naming none.
//!
//! ## Merged-ness is content, never ancestry
//!
//! Every verdict here comes from [`crate::git::landing`], which decides by patch
//! identity. That is the whole point rather than an implementation detail: the
//! consumers this gate exists for land by rebase and fast-forward, so a branch
//! that landed perfectly is **never** an ancestor of the default branch, and an
//! ancestry test reports it as outstanding forever. The landed primitive also
//! covers the squash-merge shape through range-level content comparison, which
//! per-commit patch identity alone under-detects. This module re-derives none of
//! that — it selects the refs and reads the verdict.
//!
//! ## A negative says how far it looked
//!
//! [`crate::git::Verdict::NotLandedWithinWindow`] is a bounded negative, not a
//! proven absence. When the scan filled its window, the rendered line carries
//! [`TRUNCATED`] so a reader can tell "we looked and it is not there" from "we
//! stopped looking". A gate that printed a bare verdict over a truncated scan
//! would be asserting something it did not establish.

use std::path::Path;

use anyhow::Result;
use serde::Serialize;

use crate::error::UsageError;
use crate::git;

/// The marker a rendered verdict carries when the scan filled its window, so an
/// unproven absence never reads as a proven one. One spelling, here, so both
/// output channels and every test agree on it.
pub const TRUNCATED: &str = "(window truncated)";

/// The name a detached `HEAD` is reported under.
///
/// Not a branch, and named rather than left blank: a pointer with an empty
/// branch field reads as a bug, and one naming a branch that does not exist is
/// worse.
const DETACHED: &str = "(detached)";

/// One at-risk category's pointer: which branch state, and the commit that
/// identifies it. Never a diff, never file content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct Pointer {
    /// The branch the work is on, or [`DETACHED`].
    pub branch: String,
    /// The full SHA of the branch's head — the state this verdict is about.
    pub sha: String,
    /// Whether the scan that produced this verdict filled its window, making the
    /// negative unproven rather than proven.
    pub truncated: bool,
}

impl Pointer {
    /// The rendered pointer, with the truncation marker when the scan was
    /// bounded.
    #[must_use]
    pub fn render(&self) -> String {
        if self.truncated {
            format!("{}@{} {TRUNCATED}", self.branch, self.sha)
        } else {
            format!("{}@{}", self.branch, self.sha)
        }
    }
}

/// The unlanded verdict, which has **three** answers rather than two.
///
/// The third is the load-bearing one: when no landing target resolves, the
/// question was never asked, and an `Option` cannot tell "asked and clean" from
/// "never asked" — collapsing them is exactly the silent pass this gate exists
/// to refuse.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "kebab-case")]
#[non_exhaustive]
pub enum Unlanded {
    /// A target resolved and the branch's work is on it.
    Landed,
    /// A target resolved and the branch carries work it does not have.
    Outstanding {
        /// Where the outstanding work is.
        pointer: Pointer,
        /// The ref it was judged against.
        target: String,
    },
    /// No target resolved, so landedness is **unknown** — never clean.
    NotComputable {
        /// Why, as a pointer-only reason.
        reason: String,
    },
}

impl Unlanded {
    /// Whether this verdict is at-risk work.
    ///
    /// `NotComputable` counts. Work whose landedness nobody can establish is not
    /// work anyone has shown to be safe, and the Ready block is explicit:
    /// not-computable must never read as clean.
    #[must_use]
    pub const fn is_at_risk(&self) -> bool {
        matches!(
            self,
            Unlanded::Outstanding { .. } | Unlanded::NotComputable { .. }
        )
    }
}

/// What [`status`] found. Byte-stable for identical repository state: every
/// field is derived from refs and content, none from the clock or the
/// environment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub struct AtRisk {
    /// How many working-tree entries are not committed.
    pub uncommitted: usize,
    /// Set when the branch carries work its upstream does not have.
    ///
    /// Only ever about a **real upstream**. A branch with none is
    /// [`AtRisk::no_upstream`], its own fact — see that field.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unpushed: Option<Pointer>,
    /// Set when the branch tracks nothing.
    ///
    /// Its **own** category rather than a flavour of `unpushed` (§5 names the
    /// line `no-upstream <branch>`). The two are different problems with
    /// different fixes — `unpushed` says push, `no-upstream` says set a tracking
    /// branch first — and a reader told only "unpushed" would run `git push` and
    /// get an error rather than a fix.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub no_upstream: Option<String>,
    /// Set when the branch tracks an upstream but the clone is too shallow to
    /// say whether its work is there (CLOUD-2655). Its own fact, never
    /// `unpushed`'s absence: "could not look" must not read as "pushed".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upstream_not_computable: Option<String>,
    /// Whether the branch's work is on the landing target, or whether that could
    /// be established at all.
    pub unlanded: Unlanded,
}

impl AtRisk {
    /// Whether any category fired.
    #[must_use]
    pub fn any(&self) -> bool {
        self.uncommitted > 0
            || self.unpushed.is_some()
            || self.no_upstream.is_some()
            || self.upstream_not_computable.is_some()
            || self.unlanded.is_at_risk()
    }

    /// The report lines, in a fixed order. Counts and pointers only.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        if self.uncommitted > 0 {
            lines.push(format!("uncommitted: {} paths", self.uncommitted));
        }
        if let Some(pointer) = &self.unpushed {
            lines.push(format!("unpushed: {}", pointer.render()));
        }
        if let Some(branch) = &self.no_upstream {
            lines.push(format!("no-upstream: {branch}"));
        }
        if self.upstream_not_computable.is_some() {
            lines.push(format!("unpushed: not-computable ({SHALLOW})"));
        }
        match &self.unlanded {
            Unlanded::Landed => {}
            Unlanded::Outstanding { pointer, target } => {
                lines.push(format!("unlanded: {} vs {target}", pointer.render()));
            }
            Unlanded::NotComputable { reason } => {
                lines.push(format!("unlanded: not-computable ({reason})"));
            }
        }
        lines
    }
}

/// The ref work in `repo` is expected to land on: the declared `must_land_on`,
/// else the remote's own recorded default branch.
///
/// Absent config is not an error — work lands on the trunk unless told otherwise,
/// and charging every consumer a config line for that buys nothing. `None` is the
/// honest third answer, and what it must never become is a *pass*: a caller that
/// cannot name a target has not shown work landed, it has failed to look.
///
/// Extracted so the resolution is written once (CLOUD-67). [`status`] reads it,
/// and so does [`crate::baseline`]'s minting predicate; two spellings of "which
/// ref is the trunk" is exactly the second answer this crate refuses elsewhere.
/// The remote default is *read*, never guessed — a hardcoded `main` that happens
/// to exist answers against the wrong trunk silently.
///
/// # Errors
///
/// Propagates a `git` failure. Not being inside a repository raises a
/// [`crate::UsageError`] (→ exit `1`).
pub fn land_target(
    env: &batten_ambient::host::HostEnv,
    repo: &Path,
    must_land_on: Option<&str>,
) -> Result<Option<String>> {
    // THE DECLARED ARM IS VERBATIM, and that is what keeps this wrapper's
    // callers untouched (CLOUD-2188): landedness compares content against
    // whatever rev the consumer named, and a local `main` is a rev a landing
    // check can answer about. Only the undeclared arm goes through the trunk.
    match must_land_on {
        Some(declared) => Ok(Some(declared.to_owned())),
        None => Ok(land_trunk(env, repo, None)?.map(|trunk| trunk.tracking)),
    }
}

/// The one line every caller prints when [`land_trunk`] answers `None`.
///
/// One spelling, because the remedy is the same wherever the trunk was needed:
/// the consumer names it, or the clone records the remote's default. What it
/// never says is `main` — a guess that resolves would answer about the wrong
/// trunk silently (CLOUD-2188).
/// Why landedness could not be computed on a shallow clone (CLOUD-2655): the
/// walk reached the boundary's missing parent. Fixed text, naming the repair.
pub const SHALLOW: &str = "the clone is shallow; `git fetch --unshallow` deepens it";

/// [`git::landing`] of `HEAD` against `target`, or `None` where `shallow` and
/// the walk failed (CLOUD-2655).
///
/// On a shallow clone every walk that reaches the boundary errs, so an `Ok`
/// means no walk crossed it and is kept as given. Only the error is mapped, and
/// only a non-usage one: an unresolvable target is still the config error it
/// is, and a non-shallow failure still propagates.
///
/// # Errors
///
/// Propagates a usage error, and any error on a full clone.
pub fn landing_or_shallow(
    env: &batten_ambient::host::HostEnv,
    repo: &Path,
    target: &str,
    shallow: bool,
) -> Result<Option<git::Landing>> {
    match git::landing(env, repo, target, "HEAD", git::Window::DEFAULT) {
        Ok(landing) => Ok(Some(landing)),
        Err(err) if shallow && err.downcast_ref::<UsageError>().is_none() => Ok(None),
        Err(err) => Err(err),
    }
}

pub const NO_TRUNK: &str = "no trunk: set `must_land_on`, or set the remote's HEAD \
                            (`git remote set-head origin --auto`)";

/// The trunk, in each spelling a reader needs (CLOUD-2188).
///
/// `land` fetches by the SHORT name, a receipt resolves the TRACKING ref, and a
/// forge endpoint names the short one again. Each reader deriving these from one
/// string of its own is how `main` came to be hardcoded in six places, so they
/// are derived once, here.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Trunk {
    /// The remote the trunk lives on — `origin` unless a declaration names another.
    pub remote: String,
    /// `refs/remotes/<remote>/<short>`, the ref a local read resolves.
    pub tracking: String,
    /// The branch name on the remote, slashes included: `trunk`, `release/1.x`.
    pub short: String,
}

/// The trunk work in `repo` lands on: the declared `must_land_on`, else the
/// remote's recorded default branch — [`land_target`]'s ladder, in [`Trunk`]'s
/// three spellings.
///
/// `None` is could-not-look, and every caller keeps the could-not-look path it
/// already had, printing [`NO_TRUNK`]. It is never `main`: a repository whose
/// trunk is `trunk` and which happens to carry a stale `origin/main` would
/// otherwise be judged against the wrong branch with nothing said.
///
/// # Errors
///
/// Propagates a `git` failure reading the remotes or the remote's HEAD.
pub fn land_trunk(
    env: &batten_ambient::host::HostEnv,
    repo: &Path,
    must_land_on: Option<&str>,
) -> Result<Option<Trunk>> {
    let declared = match must_land_on {
        Some(declared) => declared.to_owned(),
        None => match git::remote_default_branch(env, repo)? {
            Some(found) => found,
            None => return Ok(None),
        },
    };
    let remotes: Vec<String> = git::remotes(env, repo)?
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    Ok(normalise(&declared, &remotes))
}

/// [`land_trunk`] with `must_land_on` read from the committed authority at
/// `root` — for a verb that has no resolved config in hand.
///
/// Through [`crate::config::authority_site`] rather than a walk: `must_land_on`
/// is an authority-only key, so no override layer could change the answer, and
/// an absent `batten.toml` is the undeclared case rather than an error.
///
/// # Errors
///
/// Propagates a present `batten.toml` that will not load, and [`land_trunk`]'s.
pub fn declared_trunk(cache: &crate::run_cache::ParseCache, root: &Path) -> Result<Option<Trunk>> {
    // THE AUTHORITY FOR `root`, not `root` itself (CLOUD-2532): a caller standing
    // in a worktree subdirectory passes `.`, which carries no `batten.toml`, and
    // `must_land_on` must come from the worktree's file rather than read as
    // undeclared. The git reads below stay on `root`.
    let authority = batten_core::roots::authority_root(root).unwrap_or_else(|_| root.to_path_buf());
    let site = crate::config::authority_site(&authority, None);
    let declared = if cache
        .files()
        .meta(&site.path)
        .is_ok_and(|meta| meta.kind == crate::fsio::files::Kind::File)
    {
        crate::config::load_site(cache, &site)?
            .0
            .must_land_on()
            .clone()
    } else {
        None
    };
    land_trunk(&cache.env(), root, declared.as_deref())
}

/// The trunk `claim check` records, read as lazily as it can be (CLOUD-2697):
/// `must_land_on` alone from the `batten.toml` at `authority`, which the caller
/// already resolved, and the remotes' names off `repo`'s own `config` file. The
/// receipt needs one ref; [`declared_trunk`] loaded and validated the whole
/// config and opened the repository for it.
///
/// # Errors
///
/// A present `batten.toml` that does not parse as TOML, or whose `must_land_on`
/// is not a string, and [`land_trunk`]'s.
pub fn claim_trunk(
    cache: &crate::run_cache::ParseCache,
    authority: &Path,
    repo: &Path,
) -> Result<Option<Trunk>> {
    let file = authority.join(crate::config_model::CONFIG_FILE);
    let declared = match cache.files().source_text(&file) {
        Ok(text) => match text.parse::<toml::Table>()?.get("must_land_on") {
            None => None,
            Some(toml::Value::String(declared)) => Some(declared.clone()),
            Some(_) => {
                return Err(crate::UsageError::raise(format!(
                    "{}: `must_land_on` is not a string",
                    file.display()
                )));
            }
        },
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => return Err(err.into()),
    };
    let Some(declared) = declared else {
        return land_trunk(&cache.env(), repo, None);
    };
    let remotes = match git::remote_names_off_files(repo) {
        Some(names) => names,
        None => git::remotes(&cache.env(), repo)?
            .into_iter()
            .map(|(name, _)| name)
            .collect(),
    };
    Ok(normalise(&declared, &remotes))
}

/// [`declared_trunk`], read from the authority the run's overrides name.
///
/// UNDER `--config-from`, THE REF'S `must_land_on`, NEVER THE WORKING TREE'S
/// (CLOUD-2549). The release predicate runs the trunk's engine over a release
/// head whose `batten.toml` pins the release its own cut creates, and loading
/// that file refuses the pin before anything is graded. The ref is the policy
/// the run asked to be judged by, and it pins the engine that is running.
///
/// # Errors
///
/// As [`declared_trunk`], and [`crate::resolve::committed`]'s for a ref.
pub fn committed_trunk(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    overrides: &crate::resolve::Overrides,
) -> Result<Option<Trunk>> {
    if overrides.config_from.is_none() && overrides.config_in.is_none() {
        return declared_trunk(cache, root);
    }
    let declared = crate::resolve::committed(cache, root, overrides)?
        .must_land_on()
        .clone();
    land_trunk(&cache.env(), root, declared.as_deref())
}

/// One spelling of a trunk, in any of the four forms a consumer writes, as a
/// [`Trunk`].
///
/// `b`, `<remote>/b`, `refs/remotes/<remote>/b` and `refs/heads/b`. The remote
/// is the one named, else `origin` when it is configured, else the first
/// configured remote — the order [`git::remote_default_branch`] reads in — else
/// `origin`, so a clone with no remotes still names a ref that then fails to
/// resolve, which is its caller's could-not-look. `land::short_ref` strips only
/// `refs/heads/`, which is why this is a function of its own.
///
/// `None` only for a spelling that names no branch at all (`origin/`).
fn normalise(declared: &str, remotes: &[String]) -> Option<Trunk> {
    let fallback = match remotes.first() {
        Some(first) if !remotes.iter().any(|name| name == "origin") => first.as_str(),
        _ => "origin",
    };
    // A configured remote's prefix, longest first, so `up/stream` beats `up`.
    let mut candidates: Vec<&str> = remotes.iter().map(String::as_str).collect();
    candidates.push(fallback);
    candidates.sort_by_key(|name| std::cmp::Reverse(name.len()));
    let named = |rest: &str| {
        candidates.iter().find_map(|remote| {
            rest.strip_prefix(remote)
                .and_then(|tail| tail.strip_prefix('/'))
                .map(|short| ((*remote).to_owned(), short.to_owned()))
        })
    };
    let (remote, short) = if let Some(rest) = declared.strip_prefix("refs/remotes/") {
        named(rest)?
    } else if let Some(short) = declared.strip_prefix("refs/heads/") {
        (fallback.to_owned(), short.to_owned())
    } else {
        named(declared).unwrap_or_else(|| (fallback.to_owned(), declared.to_owned()))
    };
    if short.is_empty() {
        return None;
    }
    Some(Trunk {
        tracking: format!("refs/remotes/{remote}/{short}"),
        remote,
        short,
    })
}

/// Judge the work in `repo` against `must_land_on`.
///
/// # Errors
///
/// Raises a [`crate::UsageError`] (→ exit `1`) when `repo` is not inside a
/// repository or `must_land_on` resolves to no commit — a target nobody can
/// resolve is a config error, and answering `0` over it would be a vacuous pass.
/// An I/O or `git` failure propagates as an internal error (→ exit `3`).
pub fn status(
    env: &batten_ambient::host::HostEnv,
    repo: &Path,
    must_land_on: Option<&str>,
) -> Result<AtRisk> {
    let uncommitted = git::uncommitted(env, repo)?;
    let branch = git::current_branch(env, repo)?;
    let label = branch.clone().unwrap_or_else(|| DETACHED.to_owned());

    // The landing target, resolved by the one resolver. What it must never
    // become is a *pass*, which is what the third arm below is for.
    let target = land_target(env, repo, must_land_on)?;
    // Read once: both halves map a failed walk the same way on a shallow clone.
    let shallow = git::is_shallow(env, repo)?;

    // Computed first, because the upstream half consults it: a branch with no
    // upstream is judged against the target instead.
    let unlanded = match target {
        Some(target) => match landing_or_shallow(env, repo, &target, shallow)? {
            Some(landing) => match pointer_if_outstanding(&landing, &label) {
                Some(pointer) => Unlanded::Outstanding { pointer, target },
                None => Unlanded::Landed,
            },
            None => Unlanded::NotComputable {
                reason: SHALLOW.to_owned(),
            },
        },
        // The honest third answer. Every other fact still reports — losing them
        // because *this* one could not be computed is precisely the "report
        // nothing at all" failure this gate was demoted for.
        None => Unlanded::NotComputable {
            reason: "no `must_land_on` declared and the remote has no recorded default branch"
                .to_owned(),
        },
    };

    // The upstream half, now two distinct facts. A branch that tracks nothing is
    // not "unpushed" — there is nowhere to have pushed it to — and saying so
    // sends a reader to `git push`, which fails. It is its own category.
    let upstream = git::upstream_of_head(env, repo)?;
    let (unpushed, no_upstream, upstream_not_computable) = match upstream {
        Some(ref upstream) => match landing_or_shallow(env, repo, upstream, shallow)? {
            Some(landing) => (pointer_if_outstanding(&landing, &label), None, None),
            // Could-not-look, never "pushed" (CLOUD-2655).
            None => (None, None, Some(label.clone())),
        },
        // No upstream, for a branch and a detached HEAD alike. Absence of an
        // upstream is not safety — but it is not *danger* either, on its own.
        // What is at risk is work that exists in only one place, so this fires
        // exactly when the target cannot account for the work: a branch whose
        // commits are already landed has nothing to lose by tracking nothing,
        // and raising it there would flag every finished local branch forever.
        // When landedness is not computable the fact fires too, because then
        // nothing can show the work is anywhere else.
        None => (None, unlanded.is_at_risk().then(|| label.clone()), None),
    };

    Ok(AtRisk {
        uncommitted,
        unpushed,
        no_upstream,
        upstream_not_computable,
        unlanded,
    })
}

/// A pointer when `landing` leaves work outstanding, `None` when it does not.
///
/// [`git::Landing::is_landed`] is the test rather than `Verdict::Landed` alone:
/// a branch with nothing to land — an empty commit, a change and its revert, a
/// branch the target already absorbed — is not outstanding work, and matching
/// only `Landed` would report it as at risk forever.
fn pointer_if_outstanding(landing: &git::Landing, branch: &str) -> Option<Pointer> {
    (!landing.is_landed()).then(|| Pointer {
        branch: branch.to_owned(),
        sha: landing.scanned.head_commit.clone(),
        // Only the target side bounds the answer: the head side filling its
        // window means the branch is long, not that the search was incomplete.
        truncated: landing.scanned.target_truncated,
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    #[cfg(test)]
    fn pointer(truncated: bool) -> Pointer {
        Pointer {
            branch: "feature".to_owned(),
            sha: "a".repeat(40),
            truncated,
        }
    }

    fn names(remotes: &[&str]) -> Vec<String> {
        remotes.iter().map(|name| (*name).to_owned()).collect()
    }

    /// All four spellings of one trunk name the same three refs — the
    /// discriminating half is `release/1.x`, whose LEAF is not the branch.
    #[test]
    fn every_spelling_of_a_trunk_normalises_to_one_trunk() {
        let remotes = names(&["origin", "upstream"]);
        for spelling in [
            "trunk",
            "origin/trunk",
            "refs/remotes/origin/trunk",
            "refs/heads/trunk",
        ] {
            let trunk = normalise(spelling, &remotes).expect(spelling);
            assert_eq!(trunk.remote, "origin", "{spelling}");
            assert_eq!(trunk.short, "trunk", "{spelling}");
            assert_eq!(trunk.tracking, "refs/remotes/origin/trunk", "{spelling}");
        }
        let slashed = normalise("origin/release/1.x", &remotes).expect("slashed");
        assert_eq!(slashed.short, "release/1.x");
        let other = normalise("upstream/trunk", &remotes).expect("named remote");
        assert_eq!(other.tracking, "refs/remotes/upstream/trunk");
    }

    /// No `origin` configured: the first remote is the default, as
    /// `remote_default_branch` reads it; no remote at all still names `origin`.
    #[test]
    fn the_remote_falls_back_to_origin_then_the_first_configured() {
        let trunk = normalise("trunk", &names(&["fork"])).expect("first remote");
        assert_eq!(trunk.tracking, "refs/remotes/fork/trunk");
        let bare = normalise("origin/trunk", &[]).expect("no remotes");
        assert_eq!(bare.tracking, "refs/remotes/origin/trunk");
        assert_eq!(normalise("origin/", &names(&["origin"])), None);
    }

    /// `origin` wins over a first remote that is not it, wherever it is listed.
    #[test]
    fn a_configured_origin_is_the_remote_however_the_remotes_are_ordered() {
        let trunk = normalise("trunk", &names(&["fork", "origin"])).expect("origin listed second");
        assert_eq!(trunk.tracking, "refs/remotes/origin/trunk");
    }

    /// A declared target is answered verbatim, whatever the repository says.
    #[test]
    fn a_declared_land_target_is_verbatim() {
        let declared = land_target(
            &batten_ambient::host::current().unwrap_or_default(),
            &crate::fixture_root::fixture_root("a_declared_land_target_is_verbatim"),
            Some("refs/heads/trunk"),
        )
        .unwrap();
        assert_eq!(declared.as_deref(), Some("refs/heads/trunk"));
    }

    fn landing(verdict: git::Verdict, target_truncated: bool) -> git::Landing {
        git::Landing {
            verdict,
            commits: Vec::new(),
            cumulative: None,
            cumulative_evidence: None,
            scanned: git::Scan {
                target_commit: "b".repeat(40),
                head_commit: "a".repeat(40),
                target_commits_scanned: 1,
                target_truncated,
                head_truncated: false,
                window: git::Window::DEFAULT,
            },
        }
    }

    #[test]
    fn only_outstanding_work_is_pointed_at() {
        assert_eq!(
            pointer_if_outstanding(
                &landing(git::Verdict::NotLandedWithinWindow, true),
                "feature"
            ),
            Some(pointer(true))
        );
        assert_eq!(
            pointer_if_outstanding(&landing(git::Verdict::PartiallyLanded, false), "feature"),
            Some(pointer(false))
        );
        assert_eq!(
            pointer_if_outstanding(&landing(git::Verdict::Landed, false), "feature"),
            None
        );
        assert_eq!(
            pointer_if_outstanding(&landing(git::Verdict::NothingToLand, false), "feature"),
            None
        );
    }

    #[test]
    fn a_bounded_negative_says_so_and_a_proven_one_does_not() {
        assert!(pointer(true).render().ends_with(TRUNCATED));
        assert!(!pointer(false).render().contains(TRUNCATED));
        assert!(pointer(false).render().starts_with("feature@aaa"));
    }

    fn outstanding(truncated: bool) -> Unlanded {
        Unlanded::Outstanding {
            pointer: pointer(truncated),
            target: "refs/remotes/origin/main".to_owned(),
        }
    }

    #[test]
    fn any_is_the_disjunction_and_clean_is_silent() {
        let clean = AtRisk {
            uncommitted: 0,
            unpushed: None,
            no_upstream: None,
            upstream_not_computable: None,
            unlanded: Unlanded::Landed,
        };
        assert!(!clean.any());
        assert!(clean.lines().is_empty(), "a clean run has nothing to say");

        for at_risk in [
            AtRisk {
                uncommitted: 1,
                ..clean.clone()
            },
            AtRisk {
                unpushed: Some(pointer(false)),
                ..clean.clone()
            },
            AtRisk {
                no_upstream: Some("feature".to_owned()),
                ..clean.clone()
            },
            AtRisk {
                unlanded: outstanding(false),
                ..clean.clone()
            },
            AtRisk {
                unlanded: Unlanded::NotComputable {
                    reason: "no target".to_owned(),
                },
                ..clean.clone()
            },
        ] {
            assert!(at_risk.any(), "each category alone is at-risk work");
            assert_eq!(at_risk.lines().len(), 1);
        }
    }

    #[test]
    fn not_computable_is_at_risk_and_never_clean() {
        // The load-bearing third answer. `Option` cannot tell "asked and clean"
        // from "never asked", and collapsing them is the silent pass this gate
        // exists to refuse.
        let unknown = Unlanded::NotComputable {
            reason: "no target".to_owned(),
        };
        assert!(unknown.is_at_risk());
        assert!(!Unlanded::Landed.is_at_risk());
        assert!(outstanding(false).is_at_risk());

        let at_risk = AtRisk {
            uncommitted: 0,
            unpushed: None,
            no_upstream: None,
            upstream_not_computable: None,
            unlanded: unknown,
        };
        assert!(at_risk.any(), "unknown landedness is not safety");
        assert_eq!(
            at_risk.lines(),
            vec!["unlanded: not-computable (no target)".to_owned()],
            "and it says so, rather than printing nothing"
        );
    }

    #[test]
    fn no_upstream_is_its_own_fact_not_a_flavour_of_unpushed() {
        // §5 names the line `no-upstream <branch>`. Folding it into `unpushed`
        // sends a reader to `git push`, which fails — the two problems have
        // different fixes, so they are different lines.
        let tracking_nothing = AtRisk {
            uncommitted: 0,
            unpushed: None,
            no_upstream: Some("feature".to_owned()),
            upstream_not_computable: None,
            unlanded: Unlanded::Landed,
        };
        assert_eq!(
            tracking_nothing.lines(),
            vec!["no-upstream: feature".to_owned()]
        );
        assert!(
            !tracking_nothing.lines()[0].contains("unpushed"),
            "the two facts never share a line"
        );
    }

    #[test]
    fn the_report_order_is_fixed() {
        let all = AtRisk {
            uncommitted: 3,
            unpushed: Some(pointer(false)),
            no_upstream: None,
            upstream_not_computable: None,
            unlanded: outstanding(true),
        };
        assert_eq!(
            all.lines(),
            vec![
                "uncommitted: 3 paths".to_string(),
                format!("unpushed: feature@{}", "a".repeat(40)),
                format!(
                    "unlanded: feature@{} {TRUNCATED} vs refs/remotes/origin/main",
                    "a".repeat(40)
                ),
            ]
        );
    }
}
