//! The engine pin: which batten a config needs, read before the config is
//! parsed (CLOUD-2061).
//!
//! # Why a pin and not the floor
//!
//! `min_batten_version` is a minimum, and it is read only once a load has already
//! failed. Measured: a reclaimed container installed the latest release over a
//! branch build, the release refused a config key the branch had added, and every
//! mediated rule failed open for the session. A floor cannot say "this exact
//! engine", and nothing recorded which SOURCE an installed binary came from.
//!
//! # The two identities
//!
//! - **A release** is `v{PACKAGE_VERSION}`, which a build carries as its
//!   identity only when the release marker is set (CLOUD-2903); every other
//!   build reports a dev pre-release of the next patch, so it never claims a
//!   release it is not. A DEV PRE-RELEASE is published under the `dev/` tag
//!   namespace ([`forge_tag`]), so no `v*` reader takes one for a release.
//! - **A source** is the SHA-256 of every tracked engine input — each path under
//!   `crates/`, plus the root `Cargo.toml` and `Cargo.lock` — as path, NUL, bytes,
//!   NUL, in sorted order. Tracked, so `target/` and scratch never enter; the
//!   bytes on disk, so an uncommitted edit to a tracked file does. `batten engine
//!   stamp` writes it beside the running binary as `<binary>.source` once a
//!   source pin's build is installed. A release pin is never built: `batten
//!   engine install` places the release (CLOUD-2840).
//!
//! # Before the parse, and on every load
//!
//! [`check`] runs at the top of [`crate::config::parse`], over the raw text, so a
//! stale engine is named before a key it cannot read can fail the parse. It scans
//! top-level lines up to the first `[` header and parses only the one beginning
//! `engine`, so a config without a pin pays one line scan. A mismatch is a
//! [`UsageError`]; on the hook path that is the `engine-cannot-adjudicate` deny,
//! which names the update — a stale engine refuses rather than deciding silently.
//!
//! **A missing or unreadable stamp is a mismatch.** Could-not-look never buys a
//! pass: a source pin exists to say "this exact build", and a binary that cannot
//! say what it was built from has not said it.

use crate::fsio::files::FilesAt as _;
use crate::fsio::reads::ReadsAt as _;
use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::error::UsageError;

// The section's declaration lives with the model (CLOUD-2789).
use crate::config_model::Pin;

/// What a [`Pin`] names, decided once (CLOUD-2418): a verb that matches this
/// rather than the two fields reads a malformed pin as every other such verb
/// does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PinKind {
    /// A published release, by tag.
    Release(String),
    /// A source build, by digest.
    Source(String),
    /// Both fields, or neither.
    Malformed,
}

/// What every verb says of a [`PinKind::Malformed`] pin.
pub const MALFORMED_PIN: &str =
    "`engine` names exactly one of `release` (a release tag, `v0.0.217`) or `source`";

/// `Pin` behaviour that belongs to this module's layer, not the type's (CLOUD-2793).
pub trait PinExt: Sized {
    /// What this pin names.
    ///
    /// **A RELEASE IS A RELEASE TAG OR IT IS MALFORMED (CLOUD-2644).** The tag is
    /// joined into the engine cache's path, and a binary found there is run
    /// without a re-check, so `"../../x"` must never reach the join: it is
    /// refused here, by the one reader every caller asks.
    #[must_use]
    fn kind(self) -> PinKind;
}

impl PinExt for Pin {
    fn kind(self) -> PinKind {
        match (self.release, self.source) {
            (Some(tag), None) if release_version(&tag).is_ok() => PinKind::Release(tag),
            (None, Some(digest)) => PinKind::Source(digest),
            _ => PinKind::Malformed,
        }
    }
}

/// The suffix of the stamp written beside an installed binary.
pub const STAMP_SUFFIX: &str = "source";

/// This binary's identity as a tag: `v` plus the build identity (CLOUD-2903),
/// which is the release only for the marked release build.
#[must_use]
pub fn release() -> String {
    format!("v{}", crate::config::VERSION)
}

/// The release this source is, or will be cut as: `v{PACKAGE_VERSION}`.
#[must_use]
pub fn declared_release() -> String {
    format!("v{}", crate::config::PACKAGE_VERSION)
}

/// The tag namespace a dev pre-release is published under (CLOUD-2903).
///
/// **OUTSIDE `v*`, ON PURPOSE.** Every reader of this repository's releases
/// selects `v*` — `git::newest_version_tag`, the `release-tags` history glob
/// `tag mint wrong` judges, the release guard's tag ruleset, release-plz's
/// `git_only` baseline — so a dev tag under `v*` would be read as a release by
/// each of them. Under `dev/` none of them sees it.
pub const DEV_TAG_PREFIX: &str = "dev/";

/// The forge tag a release pin is published under: the pin itself for a
/// release, `dev/` plus the pin LESS its build metadata for a dev pre-release.
///
/// The metadata (the source digest) is identity, never precedence (semver
/// §10), and `+` is not safe in a tag a URL path carries, so the forge tag
/// drops it. The pin keeps it, and the pinned binary proves it: its own
/// [`release`] must equal the pin for it to load the config at all.
#[must_use]
pub fn forge_tag(tag: &str) -> String {
    dev_prerelease(tag).map_or_else(|| tag.to_owned(), |dev| format!("{DEV_TAG_PREFIX}v{dev}"))
}

/// THE OPEN OWNER QUESTION (CLOUD-2903), as one switch: under a release pin,
/// is a STAMPED checkout build installed outside its tree admitted as the
/// pinned release?
///
/// **No**, the conservative answer and the behaviour before this row: such a
/// build is judged by its identity, which is not the release, so the hook
/// follows the cached release. Flip it to `true` and a running binary carrying
/// a stamp is its tree's own build in [`check`] and [`stale`] alike, which is
/// what CLOUD-2871's engine phase needs on a release-pinned branch, at the cost
/// of the measured failure this row exists for staying reachable for every
/// stamped build.
pub const STAMPED_BUILD_ANSWERS_ITS_RELEASE: bool = false;

/// Whether this binary answers a release pin as its tree's own build: built
/// inside the tree, or — only if the owner says yes ([`STAMPED_BUILD_ANSWERS_ITS_RELEASE`]) — carrying a stamp.
/// `stamped` is asked only then, so the hook path never reads a stamp for it.
#[must_use]
pub fn own_build_for_release(in_tree: bool, stamped: impl FnOnce() -> bool) -> bool {
    in_tree || (STAMPED_BUILD_ANSWERS_ITS_RELEASE && stamped())
}

/// The `engine` pin of the worktree at `root`, when there is one. Here, not at
/// the crate root, so `doctor` reading it reaches no root item (#1276).
#[must_use]
pub fn worktree_pin(
    files: &dyn crate::fsio::files::Files,
    root: Option<&Path>,
) -> Option<crate::config_model::Pin> {
    declared_file(files, root?.join(crate::config_model::CONFIG_FILE)).ok()?
}

/// Whether a release pin `tag` is met by a binary whose identity is `running`
/// and whose source declares the release `declared` (CLOUD-2903): it IS the
/// release, or it is the tree's own build and either the pin names the release
/// that tree will be cut as, or the pin is a DEV pre-release that build
/// descends from ([`dev_pin_answered`]). Compared as parsed versions, build
/// metadata included, so any OTHER binary meets a dev pin only by being that
/// build, digest and all.
#[must_use]
pub fn release_satisfied(tag: &str, running: &str, declared: &str, own_build: bool) -> bool {
    let (Ok(pin), Ok(running)) = (release_version(tag), release_version(running)) else {
        return false;
    };
    if pin == running || same_dev_build(&pin, &running) {
        return true;
    }
    own_build
        && (release_version(declared).is_ok_and(|declared| declared == pin)
            || dev_pin_answered(&pin, &running))
}

/// Whether `running` is the DEV build `pin` names under another label or build
/// time (#1276, 10 Dec): both dev pre-releases with one source digest as their
/// build metadata. The digest is what the build read, so the engine is the
/// same wherever the binary sits. A lap tree's HEAD is detached and its suites
/// run from an extracted archive, outside the tree and `lap-target`, so
/// `…dev.detached.<second>+cc77b768f2a4` was refused the pin
/// `…dev.pr1276.<second>+cc77b768f2a4` it was built from (`test:traced`).
fn same_dev_build(pin: &semver::Version, running: &semver::Version) -> bool {
    !pin.build.is_empty()
        && pin.build == running.build
        && crate::version::is_dev_prerelease(pin)
        && crate::version::is_dev_prerelease(running)
}

/// Whether the tree's OWN build `running` answers the DEV pin `pin` (CLOUD-2903,
/// the review of #1291's HIGH 1): both are dev pre-releases, `running` was
/// committed at or after the pinned build, and its version is the pinned one's
/// or later — never earlier.
///
/// LATER, NOT ONLY THE SAME PATCH (CLOUD-2903, "Two defects of a dev pin",
/// defect 2): when `main` takes a release and the branch is replayed onto it,
/// the branch's own next build is the NEXT patch's dev identity, so a
/// same-patch rule refused the branch's own later build and stopped every lap.
/// An earlier version is still refused: it cannot be a later commit of the
/// pinned line.
///
/// WHY: a branch pins the dev pre-release CI published for one of its own
/// heads, and every later commit on it builds a later identity (a later commit
/// second, another digest), so without this arm every config load on the
/// branch that carries the pin refuses — `config::parse` runs [`check`], and an
/// in-tree build is never handed to the pinned engine. A RELEASE pin is never
/// answered this way: it stays the release or the package version's own build,
/// and the stamped-build question stays No ([`STAMPED_BUILD_ANSWERS_ITS_RELEASE`]).
///
/// The pin carries no commit, so descent is read from the identity's commit
/// second (`<line>.<YYYYMMDDhhmmss>`): an equal-width digit string, ordered as
/// text. An identity with no commit second (`dev.unknown`) answers nothing.
#[must_use]
pub fn dev_pin_answered(pin: &semver::Version, running: &semver::Version) -> bool {
    let not_earlier =
        (running.major, running.minor, running.patch) >= (pin.major, pin.minor, pin.patch);
    let dev = crate::version::is_dev_prerelease(pin) && crate::version::is_dev_prerelease(running);
    match (committed_second(pin), committed_second(running)) {
        (Some(pinned), Some(built)) => not_earlier && dev && built >= pinned,
        _ => false,
    }
}

/// The commit second a dev identity carries: its last pre-release identifier,
/// when that is the 14-digit `YYYYMMDDhhmmss` [`crate::build_identity`] renders.
fn committed_second(version: &semver::Version) -> Option<&str> {
    let second = version.pre.as_str().rsplit('.').next()?;
    (second.len() == 14 && second.bytes().all(|byte| byte.is_ascii_digit())).then_some(second)
}

/// Why `engine stamp` must refuse to attest the tree whose source digest is
/// `digest` for a binary whose build identity is `identity` (CLOUD-2903, the
/// measured 14:45 provenance defect), or `None` when it may.
///
/// A stamp attests "this binary was built from this tree". The identity
/// carries the source digest the build itself read (its semver build
/// metadata, a prefix of the full digest), so the stamp is refused unless
/// that prefix names this tree: a binary built before an edit, or from
/// another tree entirely, can no longer be stamped as this one. A build whose
/// identity carries no digest (the release build, `dev.unknown`) attests
/// nothing about any tree, so it is refused too.
#[must_use]
pub fn stamp_refusal(identity: &str, digest: &str) -> Option<String> {
    let built = crate::version::parse(identity).map_or_default(|version| version.build.to_string());
    if built.is_empty() {
        return Some(format!(
            "this binary ({identity}) carries no source digest, so it attests no tree; build it from \
             this checkout and stamp that build"
        ));
    }
    (!digest.starts_with(&built)).then(|| {
        format!(
            "this binary was built from source {built}, and this tree is {}; rebuild, then stamp",
            digest.get(..built.len()).unwrap_or(digest)
        )
    })
}

/// The stamp file beside `binary`.
#[must_use]
pub fn stamp_path(binary: &Path) -> PathBuf {
    let mut name = binary.file_name().unwrap_or_default().to_os_string();
    name.push(".");
    name.push(STAMP_SUFFIX);
    binary.with_file_name(name)
}

/// Whether a tracked path is an engine input. NOT the sed oracle (#1276): it
/// is derived from `batten.toml`, whose pin line is this digest's own output,
/// so counting it made the pin and the oracle chase each other forever.
fn is_input(path: &str) -> bool {
    (path.starts_with("crates/") || path == "Cargo.toml" || path == "Cargo.lock")
        && path != crate::build_identity::DERIVED_FROM_PIN
}

/// The source digest of the tree at `root`.
///
/// # Errors
///
/// A tree that is not a repository, a tracked input that will not read, or a
/// tree holding no engine input at all.
///
/// NO INPUTS IS COULD-NOT-LOOK, NEVER A DIGEST (CLOUD-2230). Hashing nothing is
/// SHA-256's empty value, `e3b0c442…`, which names no source; measured on #1132,
/// a debug binary carried exactly that stamp and every `cargo run -p batten`
/// task refused under a source pin.
pub fn digest(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    root: &Path,
) -> Result<String> {
    use sha2::Digest as _;
    let mut hasher = sha2::Sha256::new();
    let mut inputs = 0_usize;
    for path in crate::git::tracked_paths(env, root)?
        .iter()
        .filter(|path| is_input(path))
    {
        hasher.update(path.as_bytes());
        hasher.update([0]);
        files.each_chunk_at(root.join(path), |chunk| hasher.update(chunk))?;
        hasher.update([0]);
        inputs += 1;
    }
    if inputs == 0 {
        return Err(UsageError::raise(format!(
            "engine digest: {} tracks no engine input (crates/, Cargo.toml, Cargo.lock), so it names no source",
            root.display()
        )));
    }
    Ok(hex(&hasher.finalize()))
}

/// The engine inputs in `changed` that `tracked` does not hold, in path order.
///
/// The source digest folds TRACKED inputs only, so an input present in the
/// tree but untracked is left out of a pin taken now, and the commit that adds
/// it digests to something else: a pin no committed tree matches.
#[must_use]
pub fn untracked_among(
    tracked: &std::collections::BTreeSet<String>,
    changed: &std::collections::BTreeSet<String>,
) -> Vec<String> {
    changed
        .iter()
        .filter(|path| is_input(path) && !tracked.contains(*path))
        .cloned()
        .collect()
}

/// The engine inputs present under `root` and not tracked there.
///
/// # Errors
///
/// When `root` is not inside a repository.
pub fn untracked_inputs(env: &batten_ambient::host::HostEnv, root: &Path) -> Result<Vec<String>> {
    Ok(untracked_among(
        &crate::git::tracked_paths(env, root)?,
        &crate::git::changed_paths(env, root)?,
    ))
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// Where a source-pinned build is installed: `running`, and the first `batten`
/// on `path` outside the checkout at `root` (CLOUD-2226) — the installed engine
/// a hook registered as a bare `batten` runs.
///
/// THE FIRST ON `PATH`, NEVER EVERY ONE. A shadowed `batten` further down is not
/// what any hook runs, and replacing it reaches binaries nothing asked for:
/// measured while building this, a test whose `PATH` ended in the caller's own
/// overwrote the session's installed engine with a stub.
///
/// OUTSIDE THE CHECKOUT, for [`crate`]'s `follow_pin` reason (CLOUD-2063): a
/// binary under `root` is cargo's output, not an installed engine. Under
/// `mise exec` that output is first on `PATH`, and the one past it is what the
/// hook runs — the case #1132 measured.
#[must_use]
pub fn install_targets(
    files: &dyn crate::fsio::files::Files,
    running: &Path,
    path: Option<&std::ffi::OsStr>,
    root: &Path,
) -> Vec<PathBuf> {
    let mut targets = vec![running.to_path_buf()];
    let resolved = path
        .map(std::env::split_paths)
        .into_iter()
        .flatten()
        .map(|dir| crate::git::canonical(&dir.join("batten")))
        .find(|candidate| {
            files.is_file(candidate) && !candidate.starts_with(crate::git::canonical(root))
        });
    if let Some(resolved) = resolved
        && resolved != crate::git::canonical(running)
    {
        targets.push(resolved);
    }
    targets
}

/// Whether `running` is an installed engine rather than the bootstrap's
/// download (CLOUD-2287): it is the first `batten` on `path`, or it lies under
/// the worktree at `root`, where `mise exec` puts the checkout's build first.
///
/// An installed engine is repaired in place over [`install_targets`]; anything
/// else is a fresh binary to place where `install::destination` says.
#[must_use]
pub fn is_installed(
    files: &dyn crate::fsio::files::Files,
    running: &Path,
    path: Option<&std::ffi::OsStr>,
    root: Option<&Path>,
) -> bool {
    let running = crate::git::canonical(running);
    let in_tree = root.is_some_and(|root| running.starts_with(crate::git::canonical(root)));
    let first = path
        .map(std::env::split_paths)
        .into_iter()
        .flatten()
        .map(|dir| dir.join("batten"))
        .find(|candidate| files.is_file(candidate))
        .map(|candidate| crate::git::canonical(&candidate));
    in_tree || first.as_deref() == Some(running.as_path())
}

/// Whether release `latest` is newer than release `current`, both `v`-prefixed
/// tags (CLOUD-2287): `engine update` only ever moves a pin forward. Semver
/// precedence, so build metadata never makes a release newer (CLOUD-2906).
///
/// # Errors
///
/// A [`UsageError`] naming a tag that is not a version.
pub fn is_newer(latest: &str, current: &str) -> Result<bool> {
    Ok(crate::version::precedence(&release_version(latest)?, &release_version(current)?).is_gt())
}

/// The version a release tag names (CLOUD-2279): exactly one `v`, then semver
/// (CLOUD-2906), through [`crate::version::Tag::parse`] — the one reading of the
/// tag grammar every engine verb shares.
///
/// # Errors
///
/// A [`UsageError`] naming a tag that is not a version.
pub fn release_version(tag: &str) -> Result<semver::Version> {
    crate::version::Tag::parse(tag)
        .map(|tag| tag.version)
        .ok_or_else(|| UsageError::raise(format!("engine: {tag} is not a release tag (v0.0.201)")))
}

/// Write `digest` as the stamp beside `binary`.
///
/// # Errors
///
/// The stamp will not write.
pub fn stamp(files: &dyn crate::fsio::files::Files, binary: &Path, digest: &str) -> Result<()> {
    files.replace_at(stamp_path(binary), format!("{digest}\n"))?;
    Ok(())
}

/// The pin a config declares: the top-level `engine` key, read from the raw
/// text as a stream and never parsed as a whole (CLOUD-2279).
///
/// The scan stops at the key, or at the first table header — top-level keys
/// precede every table in TOML, so an `engine` line past one belongs to that
/// table and is not the pin. A valid config puts the key at its head, after only
/// `version` ([`pin_out_of_order`]), so a load reads a handful of lines here
/// whatever the file's size. Read syntactically, never validated: a later
/// release's new check (the prose cap, CLOUD-1642) must not be able to stop the
/// pin from being read, because following the pin is how that release gets out
/// of the way.
#[must_use]
pub fn declared(text: &str) -> Option<Pin> {
    top_level(text, "engine")?.try_into().ok()
}

/// The 1-based line of an `engine` pin some top-level key other than `version`
/// precedes, or `None` for a pin at the head or no pin at all.
///
/// **A pin out of order is invalid, never unreadable**: [`declared`] still finds
/// it, so the engine follows the pin, and `config lint` refuses the file until
/// the key is moved up. The order is what keeps the hot path's read short, so a
/// file that buries its pin is a config to rewrite, not one to scan further for.
#[must_use]
pub fn pin_out_of_order(text: &str) -> Option<usize> {
    let mut buried = false;
    for (index, line) in text.lines().enumerate() {
        let code = line.trim_start();
        if code.starts_with('[') {
            return None;
        }
        let Some((key, _)) = code.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if key.is_empty() || key.starts_with('#') {
            continue;
        }
        if key == "engine" {
            return buried.then_some(index + 1);
        }
        // A line continuing a multi-line value is not a key: it never begins
        // with a bare key, so only a bare-key spelling counts.
        if key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            buried |= key != "version";
        }
    }
    None
}

/// `text` with the `engine` key pinning release `tag`, for a config that pins
/// nothing at all; `None` for one that already pins (CLOUD-2595 §2c).
///
/// **The Gradle Wrapper's move.** "Any later version of batten that finds a
/// toml without a pin should just add it after the parse succeeds" (the owner,
/// 2026-11-04): the engine that loaded the file writes its own release in, so the
/// file is read only by the release it pins from then on. [`rewrite`] places the
/// key at the head, after `version`, where [`pin_out_of_order`] wants it.
#[must_use]
pub fn adopted(text: &str, tag: &str) -> Option<String> {
    if declared(text).is_some() {
        return None;
    }
    let pin = Pin {
        release: Some(tag.to_owned()),
        source: None,
    };
    Some(rewrite(text, &pin))
}

/// The remedy for a declaration [`ahead_of`] the pin, which `engine update`
/// never moves back.
const PIN_UP: &str = "pin a release at or above it, or lower it";

/// The batten declarations in `text` that disagree with release pin `tag`
/// (CLOUD-2279): a `[[provision]] name = "batten"` row whose `version` is not
/// the pin, and a `min_batten_version` above it. Each is its 1-based line, what
/// it says, and the remedy that clears it: `engine update` moves a provision row
/// to the pin, but never lowers a floor, so a floor above the pin names the two
/// moves that can.
///
/// The document is parsed once, so a row is found however it is spelled, by
/// the same [`is_batten_row`] `engine update` rewrites by; a config that will
/// not parse is the load's to refuse, and has no findings here.
#[must_use]
pub fn disagreements(text: &str, tag: &str) -> Vec<(usize, String, &'static str)> {
    let (Ok(pin), Ok(doc)) = (release_version(tag), toml_edit::Document::parse(text)) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    if let Some(item) = doc.get("min_batten_version")
        && let Some(floor) = item.as_str()
        && semver::Version::parse(floor).is_ok_and(|floor| ahead_of(&floor, &pin))
    {
        found.push((
            item_line(text, item),
            format!("min_batten_version {floor}"),
            PIN_UP,
        ));
    }
    let rows = doc
        .get("provision")
        .and_then(toml_edit::Item::as_array_of_tables)
        .into_iter()
        .flat_map(toml_edit::ArrayOfTables::iter);
    for row in rows.filter(|row| is_batten_row(*row)) {
        let Some(item) = row.get("version") else {
            continue;
        };
        let Some(version) = item.as_str() else {
            continue;
        };
        // A provision row's `version` is written with or without its `v`.
        let parsed = crate::version::parse_lenient(version);
        if parsed.as_ref() == Some(&pin) {
            continue;
        }
        let remedy = if parsed.is_some_and(|have| ahead_of(&have, &pin)) {
            PIN_UP
        } else {
            "run `batten engine update`"
        };
        found.push((
            item_line(text, item),
            format!("provision batten {version}"),
            remedy,
        ));
    }
    found.sort();
    found
}

// The rows below are judged by the install suite, as before this block.

/// One top-level key of a config, read from its raw text without parsing the
/// rest (CLOUD-2279): the scan [`declared`] makes, for any key.
///
/// It survives a file that does not parse as a whole, which is what a reader
/// running before the load needs; a key past the first table header is that
/// table's, not the top level's.
#[must_use]
pub fn top_level(text: &str, key: &str) -> Option<toml::Value> {
    top_level_of(text.lines(), key)
}

/// [`top_level`] over the file at `path`, streamed: the read stops at the key
/// or at the first table header, so a config's pin costs its first lines and
/// never the whole file (S1, the 1,427 ms whole-config read).
///
/// # Errors
///
/// The file will not open. A read that fails part way ends the scan there.
pub fn top_level_file(
    files: &dyn crate::fsio::files::Files,
    path: impl AsRef<Path>,
    key: &str,
) -> std::io::Result<Option<toml::Value>> {
    Ok(top_level_in(files.open_at(path)?, key))
}

/// [`top_level`] over any byte source, read line by line only as far as the
/// key or the first table header.
pub fn top_level_in(source: impl std::io::Read, key: &str) -> Option<toml::Value> {
    top_level_of(
        crate::fsio::stream::lines_of(source).map_while(Result::ok),
        key,
    )
}

/// [`declared`] over the file at `path`, streamed ([`declared_in`]).
///
/// # Errors
///
/// The file will not open.
pub fn declared_file(
    files: &dyn crate::fsio::files::Files,
    path: impl AsRef<Path>,
) -> std::io::Result<Option<Pin>> {
    Ok(declared_in(files.open_at(path)?))
}

/// [`declared`] over any byte source, read only as far as the pin.
pub fn declared_in(source: impl std::io::Read) -> Option<Pin> {
    top_level_in(source, "engine")?.try_into().ok()
}

/// The one scan behind [`top_level`] and [`top_level_file`].
fn top_level_of<L: AsRef<str>>(lines: impl Iterator<Item = L>, key: &str) -> Option<toml::Value> {
    let line = lines
        .take_while(|line| !line.as_ref().trim_start().starts_with('['))
        .find(|line| {
            line.as_ref()
                .trim_start()
                .strip_prefix(key)
                .is_some_and(|rest| rest.trim_start().starts_with('='))
        })?;
    let mut table: toml::Table = toml::from_str(line.as_ref()).ok()?;
    table.remove(key)
}

/// The engine's own repair for a pin this build does not satisfy (CLOUD-2116).
///
/// One spelling for both halves: [`check`]'s refusal names it, and the hook's
/// floor over an unloadable config admits exactly it. A remedy naming a
/// consumer's installer was one the floor refused, so a skewed container could
/// run nothing at all, including the line its own refusal printed.
pub const REPAIR: &str = "batten engine install";

/// [`REPAIR`] run under the project's pinned toolchain (CLOUD-2172).
///
/// A SOURCE pin is repaired by a build, and a bare `cargo` resolves whatever
/// toolchain is ambient: measured, a container whose ambient rustup default was
/// older than the workspace's failed the build and could run nothing else. The
/// floor admits this spelling too, as one whole string for [`REPAIR`]'s reason,
/// so the build can be given the pin's environment without opening a shell to
/// composition.
pub const REPAIR_PINNED: &str = "mise exec -- batten engine install";

/// [`REPAIR_PINNED`] with the build's toolchain installed from the lockfile
/// first, and nothing else installed (CLOUD-2881).
///
/// `mise exec` installs EVERY missing tool before it runs the command, and one
/// failure stops it before the command starts. Measured cold on mise 2026.9.1:
/// unlocked, 25 tools were refused 403 by the proxy; locked, `mise exec` still
/// fetched `aqua:ossf/scorecard`'s SLSA provenance through
/// `api.github.com/…/releases/tags`, refused, while a locked `mise install` of
/// the same tool verified it from the lock's own URL and exited 0. The
/// attestation settings changed neither result, and `MISE_AQUA_SLSA=false`
/// made mise refuse the lock as a downgrade. So the install is `mise install`,
/// held to the lock (its URLs and checksums), and of `rust` alone — the
/// toolchain `install_source`'s `cargo` comes from — and the `exec` after it
/// installs nothing. Naming the tool to `exec` instead does not work: with auto-install off,
/// `mise exec rust --` ran the ambient `cargo` (1.97 where 1.98 was pinned).
///
/// One whole string, as [`REPAIR_PINNED`] is: the `&&` inside it is this
/// engine's, and equality means no other composition rides it.
/// `engine_install.rs`'s `the_floor_admits_only_the_whole_repair_spellings`
/// holds the floor's admission of it; what mise does with it is mise's.
pub const REPAIR_LOCKED: &str = "env MISE_LOCKFILE=true MISE_LOCKED=true mise install rust \
     && env MISE_LOCKFILE=true MISE_LOCKED=true MISE_EXEC_AUTO_INSTALL=false \
     mise exec -- batten engine install";

/// The repair's whole spellings: the floor admits exactly these, bare or
/// rooted at the authority.
pub const REPAIRS: [&str; 3] = [REPAIR, REPAIR_PINNED, REPAIR_LOCKED];

/// Whether `command` is one of the repair's whole spellings: equality, so no
/// shell composition rides any of them.
#[must_use]
pub fn is_repair(command: &str) -> bool {
    REPAIRS.contains(&command)
}

/// [`REPAIR`] spelled to run from wherever the shell stands (CLOUD-2218).
///
/// The hook judges by the session's recorded authority when the shell stands
/// outside it (CLOUD-2204), but the verb anchors on its cwd. Measured
/// 2026-10-11: the shell snapped back to the checkouts' parent, the refusal
/// named the bare verb as the one command admitted, and that verb answered
/// "not inside a git repository" — a floor whose only exit could not run.
/// So the refusal names the repair prefixed with the `cd` into the authority
/// it judged by, which also leaves the shell there for the calls after it.
#[must_use]
pub fn repair_at(root: &std::path::Path, repair: &str) -> String {
    format!("cd {} && {repair}", shell_word(&root.to_string_lossy()))
}

/// Whether `command` is a repair spelled whole, bare or rooted at `root`:
/// equality against strings built from the authority, so the `&&` admitted is
/// the one this engine wrote and no other composition rides it.
#[must_use]
pub fn is_repair_at(command: &str, root: &std::path::Path) -> bool {
    is_repair(command)
        || REPAIRS
            .iter()
            .any(|repair| command == repair_at(root, repair))
}

/// `word` as one POSIX shell word: bare where it carries nothing the shell
/// reads, single-quoted otherwise.
pub(crate) fn shell_word(word: &str) -> String {
    if !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+@%:,".contains(c))
    {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

/// Whether the running binary lives inside the tree holding `source`, the
/// config it was refused over — that tree's own build, not an installed engine.
fn built_in(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    source: &str,
) -> bool {
    crate::own_image::named_image().is_ok_and(|exe| built_in_at(files, env, &exe, source))
}

/// [`built_in`] for the running binary's path as the OS reports it, `exe`.
///
/// A BINARY REPLACED WHILE IT RUNS IS STILL JUDGED BY ITS PATH (CLOUD-2789):
/// Linux reports it as `<path> (deleted)`, which does not canonicalize, so the
/// suffix is dropped and the path's directory is canonicalized instead. A tree
/// build relinked by a sibling gate's `cargo run` is still that tree's build.
fn built_in_at(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    exe: &Path,
    source: &str,
) -> bool {
    let Some(exe) = canonical_exe(files, exe) else {
        return false;
    };
    let Some(root) = files
        .canonicalize(Path::new(source))
        .ok()
        .and_then(|source| source.parent().map(Path::to_path_buf))
    else {
        return false;
    };
    if exe.starts_with(&root) {
        return true;
    }
    // THE LAP'S ENGINE IS THE BUILD OF THE TREE IT JUDGES (CLOUD-2971): a lap
    // copies the tree's own build into its store's LAP_ENGINE_DIR, which lives
    // in the owner checkout's git dir, outside the lap worktree's path. Only
    // that directory is admitted, and only for the store `root` resolves to.
    let lap_engine = crate::git::store_git_dir(env, &root)
        .ok()
        .and_then(|git_dir| files.canonicalize(&git_dir.join(LAP_ENGINE_DIR)).ok())
        .is_some_and(|engines| exe.starts_with(engines));
    // A LAP TREE'S BUILD LIVES IN ITS OWNER'S `target/` (CLOUD-2904), so the
    // test binaries a lap builds there are that tree's own build too. Before
    // this arm every test that loads the lap tree's authority was refused the
    // dev pin it carries, the lap tree's HEAD being detached: `test:cargo`
    // failed ten such cases in lap 4 on 5994007d9.
    lap_engine
        || crate::git::git_dir(env, &root)
            .ok()
            .and_then(|own| crate::git::marker_in(&own))
            .is_some_and(|marker| {
                // UNDER THE OS DATA DIR TOO (#1276): a case that contained its
                // state moved `lap_target`, not where the lap put its build.
                let contained = crate::lap_tree::lap_target(&marker.owner);
                let real = crate::state::os_data_dir()
                    .ok()
                    .and_then(|data| crate::state::repo_state_dir_under(&data, &marker.owner).ok());
                std::iter::once(contained)
                    .chain(real.map(|state| state.join("lap-target")))
                    .filter_map(|target| files.canonicalize(&target).ok())
                    .any(|target| exe.starts_with(target))
            })
}

/// Where a lap places its copy of the tree's own build, under the store's git
/// dir (CLOUD-2971, CLOUD-2329).
pub const LAP_ENGINE_DIR: &str = "batten-lap-engine";

/// `exe` canonicalized, or, for a binary replaced on disk while it runs
/// (`<path> (deleted)`), its directory canonicalized and its name kept.
fn canonical_exe(files: &dyn crate::fsio::files::Files, exe: &Path) -> Option<PathBuf> {
    if let Ok(found) = files.canonicalize(exe) {
        return Some(found);
    }
    let name = exe.file_name()?.to_str()?.strip_suffix(" (deleted)")?;
    Some(files.canonicalize(exe.parent()?).ok()?.join(name))
}

/// The checkout's own release build: the engine a source pin is followed to
/// (CLOUD-2232), rustup's `path` toolchain. ANY DIGEST, for the reason
/// [`check`]'s in-tree arm states: the pin moves with every edit under
/// `crates/`, and following only an exact stamp stranded the hook on every
/// refresh until a release build finished. Whether the pin is current is
/// `engine-pin:check`'s question. One `stat`, so the hook path can take it.
///
/// # IT READS NO `CARGO_TARGET_DIR`, BECAUSE `root` MAY NOT BE THIS TREE
///
/// `CARGO_TARGET_DIR` is a fact about where THIS process's cargo writes, so it
/// speaks only for the tree this process would build. Both of this function's
/// callers ask about another one: the hook's load-fault hand-off asks about the
/// envelope's authority, a DIFFERENT checkout in exactly the case it exists for
/// (CLOUD-2204), and `collect` asks so the pruner spares the binary the hook
/// execs. Applying the variable to them would answer about a tree nobody asked
/// about — the hook following a source pin into a stranger's engine.
///
/// So this is the conventional path and nothing else. A caller asking about the
/// tree this process would run cargo in wants [`own_build`], which honours the
/// redirect because for that caller it is true.
///
/// Containment was tried first — honour the redirect while it lands inside
/// `root` — and it was wrong in BOTH directions, which is why the distinction
/// is drawn by caller rather than by path shape: an absolute redirect out of
/// the tree stopped `follow_pin` finding its own build, reinstating the drift
/// CLOUD-2376 closed, while a RELATIVE one resolved under the authority and was
/// honoured for a tree this process never built.
#[must_use]
pub fn checkout_build(root: &Path) -> Option<PathBuf> {
    let build = root
        .join("target")
        .join("release")
        .join(crate::surface::BINARY);
    existing(build)
}

/// A named build, or `None` where nothing is there.
///
/// **ONE LINE, BECAUSE TWO WERE INDISTINGUISHABLE.** Both lookups ended
/// `build.is_file().then_some(build)`, and `source-pin-unfollowed` anchored on
/// that text — but `mutate::substitute` applies a script per LINE across the
/// whole file, so the row rewrote BOTH functions and isolated neither. The gate
/// stayed green while proving less than it read as proving, which is the defect
/// `hand_off` collapsed two hand-offs to fix. Same answer here: one existence
/// rule, one line, one row over it.
fn existing(build: PathBuf) -> Option<PathBuf> {
    build.is_file().then_some(build)
}

/// [`checkout_build`] for the tree THIS PROCESS would run cargo in, which is
/// the one `CARGO_TARGET_DIR` speaks for (CLOUD-2376).
///
/// `follow_pin`'s source arm is the caller: it resolves its root from the
/// working directory and is the sibling of `install_source`, which builds in
/// that same root with this process's environment inherited. The two ends of
/// one file therefore agree for every value of the variable, absolute or
/// relative — which is the agreement this issue exists to restore.
#[must_use]
pub fn own_build(cache: &crate::run_cache::ParseCache, root: &Path) -> Option<PathBuf> {
    existing(release_build(cache, root))
}

/// [`own_build`] over the target directory named outright (CLOUD-2904 AU30):
/// a collector handed the run's [`crate::collect::Settings`] resolves the
/// build without reading an environment.
#[must_use]
pub fn own_build_in(root: &Path, target: Option<&std::ffi::OsStr>) -> Option<PathBuf> {
    existing(release_build_in(root, target))
}

/// Where this checkout's release build LIVES — the one place that names it
/// (CLOUD-2376).
///
/// Two call sites spelled it: the lookup above and the install that produces
/// it. The install honoured `CARGO_TARGET_DIR` and the lookup did not, so with
/// that variable set a source pin was followed to a stale build at
/// `target/release`, or to nothing at all, while the build `engine install`
/// had just written sat somewhere else. A path two functions agree on only by
/// coincidence is the drift this repository refuses everywhere else.
///
/// `CARGO_TARGET_DIR` is resolved AGAINST `root`, because that is how cargo
/// resolves it: the build runs with `root` as its working directory, so a
/// relative value names a directory inside the checkout. An absolute value is
/// taken as it is, which is what [`Path::join`] already does.
///
/// It reads THIS PROCESS's environment, which the signature does not show, and
/// that is right only for the tree this process would run cargo in — which is
/// what `install_source` asks about, its cargo child inheriting the same
/// value. Asking about ANOTHER tree is [`checkout_build`]'s question, which it
/// answers by reading no environment at all; a caller that publishes a target
/// directory to a child instead, as `replay`, `perf` and `mutate` each do for
/// their own spawns, would have to pass it in.
#[must_use]
pub fn release_build(cache: &crate::run_cache::ParseCache, root: &Path) -> PathBuf {
    release_build_in(
        root,
        cache
            .env()
            .var("CARGO_TARGET_DIR")
            .map(std::ffi::OsString::from)
            .as_deref(),
    )
}

/// [`release_build`] over the target directory named outright, so a caller
/// whose environment is not the build's can resolve without reading it.
#[must_use]
pub fn release_build_in(root: &Path, target: Option<&std::ffi::OsStr>) -> PathBuf {
    root.join(
        target
            .filter(|dir| !dir.is_empty())
            .unwrap_or("target".as_ref()),
    )
    .join("release")
    .join(crate::surface::BINARY)
}

/// Refuse a config whose pin this engine does not satisfy.
///
/// `stamp` yields this binary's recorded source digest, or `None` when it has
/// none. It is asked only for a source pin, so a config pinning a release — or
/// nothing — never touches the disk for it.
///
/// # Errors
///
/// A [`UsageError`] naming both identities and the update, when the pin names
/// another release or another source, names both or neither, or names a source
/// this binary carries no stamp for.
pub fn check(
    files: &dyn crate::fsio::files::Files,
    env: &batten_ambient::host::HostEnv,
    text: &str,
    source: &str,
    stamp: impl FnOnce() -> Option<String>,
) -> Result<()> {
    let Some(pin) = declared(text) else {
        return Ok(());
    };
    match pin.kind() {
        PinKind::Release(tag) => {
            let running = release();
            // THE TREE'S OWN BUILD ANSWERS THE RELEASE ITS PACKAGE VERSION NAMES
            // (CLOUD-2903), by that name, while its identity says it is not that
            // release: `main` pins a release and every task and CI step is a
            // `cargo run` inside the tree, so without this arm every
            // config-loading verb on `main` would refuse. An installed build
            // outside the tree is judged by its identity alone.
            let satisfied = release_satisfied(
                &tag,
                &running,
                &declared_release(),
                own_build_for_release(built_in(files, env, source), || running_stamp().is_some()),
            );
            if !satisfied {
                // A RELEASE PIN IS REPAIRED BY THE RELEASE, NEVER BY A BUILD.
                // CLOUD-2220 named `cargo build` here for a stale in-tree binary,
                // and that build answers only the release its OWN package
                // version names, never another. The install puts the pinned release over the running
                // binary, in-tree included — measured 2026-10-14, the repair
                // (then spelled `engine update`, CLOUD-2287) replaced
                // `target/release` at 0.0.215 with the published 0.0.216. In-tree, the pinned spelling, so
                // it runs as the binary `_.path` resolves.
                let repair = if built_in(files, env, source) {
                    REPAIR_PINNED
                } else {
                    REPAIR
                };
                return Err(UsageError::raise(format!(
                    "{source} pins batten {tag} and this engine is {running}: install the pin \
                     with `{repair}`"
                )));
            }
            Ok(())
        }
        PinKind::Source(digest) => {
            // THE CHECKOUT'S OWN BUILD ANSWERS FOR THE CHECKOUT'S OWN PIN
            // (CLOUD-2232), rustup's `path` toolchain: a source pin names this
            // tree, and a binary cargo built inside it IS that tree's engine —
            // so `cargo test`, `cargo run` and `target/release` load a branch's
            // source-pinned config without a separate stamp step.
            //
            // NO DIGEST COMPARISON HERE, and the reason is measured: the pin is
            // the digest the tree had when it was written, and every edit under
            // `crates/` moves the tree's — so comparing them refused the tree's
            // own build mid-edit and blamed the binary for a stale PIN. Pin
            // freshness is `engine-pin:check`'s question, asked at commit and in
            // CI. An installed copy outside the checkout still proves itself by
            // its stamp. Stated limit: an in-tree build older than the tree
            // passes until rebuilt, the exposure a release pin's in-tree build
            // already carries.
            //
            // BATTEN PINS BATTEN (#1276): no variable exempts a binary from
            // its stamp. A source pin is frozen, so a tree build is the pinned
            // engine only by its stamp; a run that means the tree's own build
            // stamps it first (`batten engine stamp`, the suite's harness).
            let stamp = stamp();
            if stamp.as_deref() != Some(digest.as_str()) {
                let running = stamp.as_deref().unwrap_or("unstamped");
                return Err(UsageError::raise(format!(
                    "{source} pins the engine built from source {digest} and this engine is \
                     {running}: build and stamp it with `{REPAIR}`"
                )));
            }
            Ok(())
        }
        PinKind::Malformed => Err(UsageError::raise(format!("{source}: {MALFORMED_PIN}"))),
    }
}

/// Under a SOURCE pin, the binary that is the pinned engine: the one stamped
/// with its digest, wherever [`source_engine`] finds it (8 Dec, G3: "the pin
/// decides the engine"; 9 Dec: whichever `batten` asks). `None` under any
/// other pin, or where no candidate proves itself by its stamp.
///
/// A judge row's `batten-pin` (CLOUD-2983) launches "the pinned engine, never
/// the tree's"; it was written for release pins alone, so under a source pin
/// it named no binary and refused every push with a remedy (`batten engine
/// path`) a source pin cannot answer.
#[must_use]
pub fn source_pinned(cache: &crate::run_cache::ParseCache, root: &Path) -> Option<PathBuf> {
    let authority = batten_core::roots::authority_root(root).unwrap_or_else(|_| root.to_path_buf());
    let text = pin_text(&authority, &crate::resolve::Overrides::default())?;
    source_pinned_in(&text, |digest| source_engine(cache, root, digest))
}

/// [`source_pinned`] over the config `text` and a resolver from digest to
/// stamped engine.
fn source_pinned_in(text: &str, resolve: impl FnOnce(&str) -> Option<PathBuf>) -> Option<PathBuf> {
    match declared(text)?.kind() {
        PinKind::Source(digest) => resolve(&digest),
        _ => None,
    }
}

/// The engine a source pin `digest` runs under `root`: the first of the
/// running binary, the first `batten` on PATH outside the tree (where
/// `batten engine install` puts it) and this tree's own release build that is
/// STAMPED with `digest` (9 Dec). An unstamped or other-stamped binary is never
/// that engine, wherever it lies; `None` when no candidate is.
#[must_use]
pub fn source_engine(
    cache: &crate::run_cache::ParseCache,
    root: &Path,
    digest: &str,
) -> Option<PathBuf> {
    let mut candidates = crate::own_image::named_image().map_or_else(
        |_| Vec::new(),
        |exe| {
            install_targets(
                cache.files(),
                &exe,
                cache
                    .env()
                    .var("PATH")
                    .map(std::ffi::OsString::from)
                    .as_deref(),
                root,
            )
        },
    );
    candidates.extend(own_build(cache, root));
    stamped_engine(cache.files(), digest, candidates)
}

/// The first of `candidates` that is a file stamped with `digest`.
#[must_use]
pub fn stamped_engine(
    files: &dyn crate::fsio::files::Files,
    digest: &str,
    candidates: impl IntoIterator<Item = PathBuf>,
) -> Option<PathBuf> {
    candidates.into_iter().find(|candidate| {
        files.is_file(candidate) && stamp_of(candidate).as_deref() == Some(digest)
    })
}

/// This running binary's stamp, or `None` when it carries none.
///
/// THEN THE SOURCE IT WAS BUILT FROM (#1276, batten pins batten): a sidecar is
/// written only on purpose (`engine stamp`, an install) and answers first;
/// without one, a build of a tree carries that tree's whole digest
/// ([`built_digest`]), so it answers the source pin naming its own source with
/// nothing written beside it and no exempting variable.
#[must_use]
pub fn running_stamp() -> Option<String> {
    crate::own_image::named_image()
        .ok()
        .and_then(|exe| stamp_of(&exe))
        .or_else(|| built_digest().map(str::to_owned))
}

/// The whole source digest this binary was built from, when its build read
/// one (`build.rs`); `None` for a build with no git and no tracked source.
#[must_use]
pub fn built_digest() -> Option<&'static str> {
    option_env!("BATTEN_SOURCE_DIGEST").filter(|digest| !digest.is_empty())
}

/// `binary`'s stamp, or `None` when it carries none.
#[must_use]
pub fn stamp_of(binary: &Path) -> Option<String> {
    // BOUNDED (S1): a stamp is one digest and its line end.
    let text = crate::fsio::stream::whole_text(stamp_path(binary)).ok()?;
    let digest = text.trim();
    (!digest.is_empty()).then(|| digest.to_owned())
}

/// What `mise outdated --bump --local --json` says about `[tools]`, the held
/// list already taken out of both sets (CLOUD-2980).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ToolsReading {
    /// Tools a newer release exists for, spelled as `[tools]` spells them.
    pub behind: std::collections::BTreeSet<String>,
    /// Tools mise could not look up, which it leaves out of the JSON silently.
    pub unlooked: std::collections::BTreeSet<String>,
}

/// The stderr phrase mise writes for a tool it could not look up.
const UNLOOKED: &str = "Error getting latest version for ";

/// `--held`'s names: comma-separated, each trimmed, empty names dropped, so
/// `''` holds nothing rather than one empty name.
#[must_use]
pub fn held_names(held: &str) -> std::collections::BTreeSet<String> {
    held.split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Read mise's stdout object, then its stderr, from one string where stdout
/// comes first ([`crate::exec::Diagnostics::Keep`]'s order).
///
/// Every key of the object is a tool that is behind. A stderr line naming a
/// failed lookup is a tool nobody looked at: mise exits 0 and drops it from the
/// JSON, so without this a blocked lookup reads as current. `None` when stdout
/// is not a JSON object.
#[must_use]
pub fn tools_reading(output: &str, held: &str) -> Option<ToolsReading> {
    let mut values =
        batten_facts::json::Deserializer::from_str(output).into_iter::<batten_facts::json::Value>();
    let first = values.next()?.ok()?;
    let behind_keys = first.as_object()?;
    let stderr = output.get(values.byte_offset()..).unwrap_or_default();
    let held = held_names(held);
    let behind = behind_keys
        .keys()
        .filter(|name| !held.contains(name.as_str()))
        .cloned()
        .collect();
    let unlooked = stderr
        .lines()
        .filter_map(|line| line.split_once(UNLOOKED).map(|(_, rest)| rest))
        .filter_map(|rest| rest.split_whitespace().next())
        .map(|name| name.trim_end_matches(':').to_owned())
        .filter(|name| !name.is_empty() && !held.contains(name))
        .collect();
    Some(ToolsReading { behind, unlooked })
}

impl ToolsReading {
    /// The one pointer line: counts, and the names when there are any — never
    /// a version or the payload (house-style §6).
    #[must_use]
    pub fn line(&self) -> String {
        let field = |key: &str, names: &std::collections::BTreeSet<String>| {
            if names.is_empty() {
                format!("{key}=0")
            } else {
                let joined = names
                    .iter()
                    .map(String::as_str)
                    .collect::<Vec<_>>()
                    .join(",");
                format!("{key}={} {joined}", names.len())
            }
        };
        format!(
            "{} {}",
            field("behind", &self.behind),
            field("unlooked", &self.unlooked)
        )
    }

    /// Behind outranks unlooked: a tool known to be behind is a verdict, and a
    /// lookup that failed is only a could-not-look.
    #[must_use]
    pub fn code(&self) -> crate::ExitCode {
        if !self.behind.is_empty() {
            crate::ExitCode::Violation
        } else if !self.unlooked.is_empty() {
            crate::ExitCode::Internal
        } else {
            crate::ExitCode::Success
        }
    }
}

/// The pin, when one is declared and this engine does not satisfy it.
///
/// [`check`]'s question without its refusal, for the caller that would rather
/// update than refuse (CLOUD-2062). `None` covers both "no pin" and "satisfied";
/// a malformed pin is left to [`check`] to name.
#[must_use]
pub fn stale(text: &str, stamp: impl FnOnce() -> Option<String>) -> Option<Pin> {
    stale_as(text, stamp)
}

/// [`stale`], with the stamp passed in rather than read, so the decision is
/// a function of its arguments.
fn stale_as(text: &str, stamp: impl FnOnce() -> Option<String>) -> Option<Pin> {
    let pin = declared(text)?;
    let satisfied = match (pin.release.as_deref(), pin.source.as_deref()) {
        // An in-tree binary never reaches the follow, so only the owner's open
        // question makes this the tree's own build here.
        (Some(tag), None) => release_satisfied(
            tag,
            &release(),
            &declared_release(),
            own_build_for_release(false, || stamp().is_some()),
        ),
        // One answer to "is this the engine", the stamp, as in [`check`].
        (None, Some(digest)) => stamp().as_deref() == Some(digest),
        _ => true,
    };
    (!satisfied).then_some(pin)
}

/// The target triple this binary was built for, from its own compile-time `cfg`.
///
/// The triple the release matrix names (`dist::archive_stem`), so a release
/// update installs the same platform it replaces. Derived from the build itself
/// rather than probed from the host, which is the question a self-update asks:
/// "the release of ME".
#[must_use]
pub fn running_target() -> String {
    target_triple(
        std::env::consts::ARCH,
        std::env::consts::OS,
        cfg!(target_env = "musl"),
        cfg!(target_env = "gnu"),
    )
}

/// [`running_target`]'s decision over its build facts, so every arm — the
/// Windows ones included — is compiled and tested on every leg (CLOUD-2509): read
/// inline, a `cfg!` guard is a constant on the host, and its mutants survive any
/// sweep run anywhere but the target it names.
fn target_triple(arch: &str, os: &str, musl: bool, gnu: bool) -> String {
    match os {
        "linux" if musl => format!("{arch}-unknown-linux-musl"),
        "linux" => format!("{arch}-unknown-linux-gnu"),
        "macos" => format!("{arch}-apple-darwin"),
        "windows" if gnu => format!("{arch}-pc-windows-gnu"),
        "windows" => format!("{arch}-pc-windows-msvc"),
        os => format!("{arch}-unknown-{os}"),
    }
}

/// The release archive's asset name for `tag` on `target`.
#[must_use]
pub fn release_asset(tag: &str, target: &str) -> String {
    // A dev pre-release's archive carries its forge tag's version, build
    // metadata dropped (CLOUD-2978); any other tag's carries the tag's version
    // (CLOUD-2906). A tag that is not one names no published asset; its text is
    // kept so the fetch that follows names what it could not find.
    let version = dev_prerelease(tag)
        .or_else(|| crate::version::Tag::parse(tag).map(|tag| tag.version))
        .map_or_else(|| tag.to_owned(), |version| version.to_string());
    format!(
        "{}{}",
        crate::dist::archive_stem("batten", &version, target),
        crate::dist::archive_ext(target)
    )
}

/// Where `tag`'s `file` is published, under the engine's own repository.
#[must_use]
pub fn release_url(repository: &str, tag: &str, file: &str) -> String {
    format!(
        "{}/releases/download/{}/{file}",
        repository.trim_end_matches('/'),
        forge_tag(tag)
    )
}

/// `tag` as a dev pre-release, its build metadata dropped, or `None` for a
/// release, a release candidate, or text that is no tag: the one rule both the
/// forge tag and the asset name follow.
fn dev_prerelease(tag: &str) -> Option<semver::Version> {
    let mut version = release_version(tag).ok()?;
    if !version.pre.as_str().starts_with("dev") {
        return None;
    }
    version.build = semver::BuildMetadata::EMPTY;
    Some(version)
}

/// Every `(digest, asset)` entry of a `SHA256SUMS` body: the one reading of the
/// manifest's line grammar, the digest lowercased and the asset less its `*`
/// binary-mode marker.
fn sums_entries(sums: &str) -> impl Iterator<Item = (String, &str)> {
    sums.lines().filter_map(|line| {
        let mut fields = line.split_whitespace();
        let digest = fields.next()?;
        let name = fields.next()?.trim_start_matches('*');
        Some((digest.to_ascii_lowercase(), name))
    })
}

/// The digest `sums` (a `SHA256SUMS` body) publishes for `asset`.
#[must_use]
pub fn published_digest(sums: &str, asset: &str) -> Option<String> {
    sums_entries(sums).find_map(|(digest, name)| (name == asset).then_some(digest))
}

/// Refuse an archive whose SHA-256 is not the one its release published.
///
/// # Errors
///
/// A [`UsageError`] when `sums` names no digest for `asset`, or names another
/// one: the downloaded bytes are not the release's, and nothing is installed.
pub fn verify(archive: &[u8], sums: &str, asset: &str) -> Result<()> {
    let want = published_digest(sums, asset).ok_or_else(|| {
        UsageError::raise(format!(
            "engine install: the release publishes no digest for {asset}, so it cannot be verified"
        ))
    })?;
    let got = crate::digest::sha256_hex(archive);
    if got != want {
        return Err(UsageError::raise(format!(
            "engine install: {asset} hashes {got}, not the {want} its release published; nothing was installed"
        )));
    }
    Ok(())
}

// The rows below are judged by this module's own unit suite, as before.

/// The engine binary of release `tag`, fetched from `repository` for this build's
/// own target and checked against that release's `SHA256SUMS` (CLOUD-2062).
///
/// The one network door this module opens, and only `batten engine install`
/// (with `engine update` in front of it) and the startup follow off the hook
/// path reach it.
///
/// # Errors
///
/// Either download answering other than 200, a digest that disagrees, or an
/// archive with no binary at its root — in every case nothing is installed.
pub fn fetch_release(
    answering: &crate::fetch::Answering,
    repository: &str,
    tag: &str,
) -> Result<Vec<u8>> {
    fetch_release_for(answering, repository, tag, &running_target())
}

/// [`fetch_release`] for `target`'s asset rather than this engine's: how
/// `engine install` fetches the same tag's gnu build to try it here.
///
/// # Errors
///
/// As [`fetch_release`].
pub fn fetch_release_for(
    answering: &crate::fetch::Answering,
    repository: &str,
    tag: &str,
    target: &str,
) -> Result<Vec<u8>> {
    let asset = release_asset(tag, target);
    let archive = crate::fetch::get(answering, &release_url(repository, tag, &asset), &[])?;
    let sums = crate::fetch::get(answering, &release_url(repository, tag, "SHA256SUMS"), &[])?;
    if archive.status != 200 || sums.status != 200 {
        return Err(UsageError::raise(format!(
            "engine install: {tag} answered {} for {asset} and {} for SHA256SUMS; nothing was installed",
            archive.status, sums.status
        )));
    }
    verify(&archive.body, &String::from_utf8_lossy(&sums.body), &asset)?;
    extract(&archive.body, &crate::dist::binary_file("batten", target))
}

// The rows below are judged by this module's own unit suite, as before.

/// The gnu build of a musl Linux `target`'s platform, or `None` for any other.
#[must_use]
fn gnu_twin(target: &str) -> Option<String> {
    target
        .strip_suffix("-unknown-linux-musl")
        .map(|arch| format!("{arch}-unknown-linux-gnu"))
}

/// Which build `engine install` places: `(target, bytes)` (CLOUD-2595).
///
/// **gnu where it RUNS, musl everywhere else.** The bootstrap always fetches
/// the static musl build, because it runs on every Linux and the script cannot
/// know more. gnu is about 15× faster per hook (`mallocng` returning freed
/// memory on every free, measured in CLOUD-1859), so a musl engine fetches its
/// tag's gnu build — verified as any download is — and keeps it only when
/// `runs` says it answered on this host. Not by guessing from a loader: a host
/// with no libc, or a glibc older than the build, fails `runs` and keeps musl.
/// Anything else — no gnu build for the platform, an unpublished tag, a fetch
/// that failed — keeps the musl bytes, silently, since they already run.
pub fn chosen_build(
    running: &str,
    musl: Vec<u8>,
    fetch: impl FnOnce(&str) -> Option<Vec<u8>>,
    runs: impl FnOnce(&[u8]) -> bool,
) -> (String, Vec<u8>) {
    let Some(gnu) = gnu_twin(running) else {
        return (running.to_owned(), musl);
    };
    match fetch(&gnu) {
        Some(candidate) if runs(&candidate) => (gnu, candidate),
        _ => (running.to_owned(), musl),
    }
}

/// The release `reference`'s `batten.toml` pins, read off the repository's
/// raw-file host — never the API, whose anonymous budget a shared egress
/// address spends (CLOUD-2203).
///
/// **The pin, never the manifest's version (CLOUD-2033).** The workspace
/// version names a release that may not be published yet — release-plz bumps
/// it first — while `main`'s pin only ever names one that is published,
/// immutable, complete and verified. A ref pinning no release is refused rather
/// than answered with the latest one.
///
/// # Errors
///
/// A `batten.toml` that does not answer `200`, or pins no release. An operator
/// who named a ref asked for THAT release, so a ref that cannot be read is a
/// refusal rather than a quiet install of whatever binary is running.
pub fn ref_release(
    answering: &crate::fetch::Answering,
    repository: &str,
    reference: &str,
) -> Result<String> {
    ref_release_by(repository, reference, &|url| {
        crate::fetch::get(answering, url, &[])
    })
}

/// One release document at `url`, for a caller that composes the `_by`
/// readings: `lib.rs` names no network call of its own.
///
/// # Errors
///
/// The request could not be made or answered.
pub fn read(answering: &crate::fetch::Answering, url: &str) -> Result<crate::fetch::Response> {
    crate::fetch::get(answering, url, &[])
}

/// [`read`], dropped once `left` has passed.
///
/// # Errors
///
/// As [`read`], or no answer within `left`.
pub fn read_within(
    answering: &crate::fetch::Answering,
    url: &str,
    left: std::time::Duration,
) -> Result<crate::fetch::Response> {
    crate::fetch::get_within(answering, url, &[], left)
}

/// [`ref_release`] read through `get`: a caller bounding its lookup hands its
/// bounded read in as a value (CLOUD-2692).
///
/// # Errors
///
/// As [`ref_release`].
pub fn ref_release_by(
    repository: &str,
    reference: &str,
    get: &dyn Fn(&str) -> Result<crate::fetch::Response>,
) -> Result<String> {
    let url = raw_url(repository, reference, "batten.toml");
    let answer = get(&url)?;
    if answer.status != 200 {
        return Err(UsageError::raise(format!(
            "engine install: {url} answered {}, so the release ref {reference} pins is unknown; nothing was installed",
            answer.status
        )));
    }
    declared(&String::from_utf8_lossy(&answer.body))
        .and_then(|pin| pin.release)
        .ok_or_else(|| {
            UsageError::raise(format!(
                "engine install: {url} pins no release, and engine install never installs the \
                 latest one; set BATTEN_VERSION to install a named release"
            ))
        })
}

/// `repository`'s raw-file URL for `path` at `reference`: the host
/// [`ref_release`] reads, never the API.
fn raw_url(repository: &str, reference: &str, path: &str) -> String {
    let raw = repository.trim_end_matches('/').replacen(
        "https://github.com/",
        "https://raw.githubusercontent.com/",
        1,
    );
    format!("{raw}/{reference}/{path}")
}

/// Where the engine's own repository keeps its changelog (CLOUD-2279).
pub const CHANGELOG: &str = "crates/batten/CHANGELOG.md";

/// One release a changelog heading names: `## [x.y.z](…) - YYYY-MM-DD`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heading {
    /// The release's version, without the tag's `v`.
    pub version: semver::Version,
    /// The release's date, when the heading carries one.
    pub date: Option<String>,
    /// How many of its entries are marked breaking (CLOUD-2660); `None` for a
    /// release no changelog carries.
    pub breaking: Option<usize>,
    /// Its section's lines, 1-based, heading to last non-blank line; `None` for
    /// a release no changelog carries.
    pub span: Option<(usize, usize)>,
}

/// The marker release-plz puts on a breaking entry.
pub const BREAKING: &str = "[**breaking**]";

/// The version and date a `## [x.y.z](…) - YYYY-MM-DD` line names, or `None`
/// for any other line.
fn heading_of(line: &str) -> Option<(semver::Version, Option<String>)> {
    let (version, tail) = line.strip_prefix("## [")?.split_once(']')?;
    let version = semver::Version::parse(version).ok()?;
    let date = tail
        .rsplit_once(" - ")
        .map(|(_, date)| date.trim())
        .filter(|date| crate::waiver::Date::parse(date).is_ok())
        .map(str::to_owned);
    Some((version, date))
}

/// The version a changelog line's `## [X]` heading names, parsed (CLOUD-2906):
/// how a reader finds a release's section by its version rather than its text.
#[must_use]
pub fn heading_version(line: &str) -> Option<semver::Version> {
    heading_of(line).map(|(version, _)| version)
}

/// Every release section in a changelog body, in the order it lists them, each
/// with its breaking count and line span (CLOUD-2660).
///
/// A line that is not a version heading — `## [Unreleased]`, prose, a deeper
/// heading — is not a release. ANY `## ` line, parsed or not, closes the open
/// section, so an unparsed heading never merges its entries into the release
/// above it.
#[must_use]
pub fn changelog_sections(text: &str) -> Vec<Heading> {
    let mut sections = Vec::new();
    let mut open: Option<Heading> = None;
    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        if line.starts_with("## ") {
            sections.extend(open.take());
            open = heading_of(line).map(|(version, date)| Heading {
                version,
                date,
                breaking: Some(0),
                span: Some((number, number)),
            });
            continue;
        }
        if let Some(heading) = open.as_mut() {
            if line.contains(BREAKING) {
                heading.breaking = heading.breaking.map(|count| count + 1);
            }
            if !line.trim().is_empty() {
                heading.span = heading.span.map(|(start, _)| (start, number));
            }
        }
    }
    sections.extend(open);
    sections
}

/// Where a reader finds the listed releases' sections (CLOUD-2660): the
/// changelog at `reference`, the ref whose text was read, spanning the
/// smallest heading line to the largest section end. `?plain=1` because a
/// rendered `.md` blob ignores `#L` anchors.
#[must_use]
pub fn notes_url(repository: &str, reference: &str, newer: &[Heading]) -> String {
    let base = format!(
        "{}/blob/{reference}/{CHANGELOG}?plain=1",
        repository.trim_end_matches('/')
    );
    let spans: Vec<(usize, usize)> = newer.iter().filter_map(|heading| heading.span).collect();
    let first = spans.iter().map(|span| span.0).min();
    let last = spans.iter().map(|span| span.1).max();
    match (first, last) {
        (Some(first), Some(last)) => format!("{base}#L{first}-L{last}"),
        _ => base,
    }
}

/// The changelog headings `reference` carries, read off the raw-file host
/// beside its pin (CLOUD-2279).
///
/// # Errors
///
/// A changelog that does not answer `200`: the distance from a pin to the
/// latest release cannot be counted without it.
pub fn ref_changelog(
    answering: &crate::fetch::Answering,
    repository: &str,
    reference: &str,
) -> Result<Vec<Heading>> {
    ref_changelog_by(repository, reference, &|url| {
        crate::fetch::get(answering, url, &[])
    })
}

/// [`ref_changelog`] read through `get`, as [`ref_release_by`].
///
/// # Errors
///
/// As [`ref_changelog`].
pub fn ref_changelog_by(
    repository: &str,
    reference: &str,
    get: &dyn Fn(&str) -> Result<crate::fetch::Response>,
) -> Result<Vec<Heading>> {
    let url = raw_url(repository, reference, CHANGELOG);
    let answer = get(&url)?;
    if answer.status != 200 {
        return Err(anyhow::anyhow!(
            "engine outdated: {url} answered {}, so the releases since the pin are unknown",
            answer.status
        ));
    }
    Ok(changelog_sections(&String::from_utf8_lossy(&answer.body)))
}

/// The releases newer than `pin` and no newer than `latest`, oldest first.
///
/// A changelog that lags `latest` still counts it: being behind is never
/// answered as current because a heading is missing.
///
/// # Errors
///
/// A [`UsageError`] naming a tag that is not a version.
pub fn releases_between(headings: &[Heading], pin: &str, latest: &str) -> Result<Vec<Heading>> {
    let (pin, latest) = (release_version(pin)?, release_version(latest)?);
    let mut newer: Vec<Heading> = headings
        .iter()
        .filter(|heading| {
            crate::version::precedence(&heading.version, &pin).is_gt()
                && crate::version::precedence(&heading.version, &latest).is_le()
        })
        .cloned()
        .collect();
    newer.sort_by(|left, right| crate::version::precedence(&left.version, &right.version));
    newer.dedup_by(|left, right| left.version == right.version);
    if crate::version::precedence(&latest, &pin).is_gt()
        && newer
            .last()
            .is_none_or(|heading| crate::version::precedence(&heading.version, &latest).is_lt())
    {
        newer.push(Heading {
            version: latest,
            date: None,
            breaking: None,
            span: None,
        });
    }
    Ok(newer)
}

/// Whole days from `date` (`YYYY-MM-DD`, UTC midnight) to `now` (Unix
/// seconds), never below zero; `None` for a date that will not parse.
#[must_use]
pub fn days_since(date: &str, now: u64) -> Option<u64> {
    let then = crate::landed::day_of(date)?;
    let today = i64::try_from(now / 86_400).ok()?;
    Some(u64::try_from(today.saturating_sub(then)).unwrap_or(0))
}

/// Every digest a `SHA256SUMS` body publishes, lowercased: the set
/// [`published_digest`] looks one name up in.
#[must_use]
pub fn published_digests(sums: &str) -> std::collections::BTreeSet<String> {
    sums_entries(sums).map(|(digest, _)| digest).collect()
}

/// Whether a `[[provision]]` row provisions batten itself (CLOUD-2279): the one
/// test `engine update` rewrites by and `engine gate` refuses by.
#[must_use]
pub fn is_batten_row(row: &dyn toml_edit::TableLike) -> bool {
    row.get("name").and_then(toml_edit::Item::as_str) == Some("batten")
}

/// The `SHA256SUMS` body release `tag` publishes (CLOUD-2279).
///
/// # Errors
///
/// A manifest that does not answer `200`: nothing can be pinned to a digest
/// the release does not publish.
pub fn release_sums(
    answering: &crate::fetch::Answering,
    repository: &str,
    tag: &str,
) -> Result<String> {
    let url = release_url(repository, tag, "SHA256SUMS");
    let answer = crate::fetch::get(answering, &url, &[])?;
    if answer.status != 200 {
        return Err(UsageError::raise(format!(
            "engine: {url} answered {}, so {tag}'s digests are unknown",
            answer.status
        )));
    }
    Ok(String::from_utf8_lossy(&answer.body).into_owned())
}

/// A release asked for by tag: its verified binary, or the fact that the tag is
/// not published yet.
#[derive(Debug, PartialEq, Eq)]
pub enum Release {
    /// The binary, fetched and checked against the release's `SHA256SUMS`.
    Published(Vec<u8>),
    /// The release host answered `404` for the tag's `SHA256SUMS`.
    Unpublished,
}

/// [`fetch_release`], except that a tag the host does not publish is an answer
/// rather than an error.
///
/// **ONLY A `404` IS "UNPUBLISHED".** release-plz bumps the manifest before it
/// tags, so trunk routinely names a release that does not exist yet, and that is
/// the one case a caller may fall back from. A timeout, a 5xx or a digest that
/// disagrees is the host failing to answer or answering wrongly, and is
/// propagated: falling back from those would install a binary nobody asked for.
///
/// # Errors
///
/// As [`fetch_release`], for any answer but a `404` on `SHA256SUMS`.
pub fn fetch_published(
    answering: &crate::fetch::Answering,
    repository: &str,
    tag: &str,
) -> Result<Release> {
    let sums = crate::fetch::get(answering, &release_url(repository, tag, "SHA256SUMS"), &[])?;
    if sums.status == 404 {
        return Ok(Release::Unpublished);
    }
    fetch_release(answering, repository, tag).map(Release::Published)
}

/// The `bin` entry at the root of a `.tar.gz` release archive.
///
/// # Errors
///
/// An archive that will not read, or one with no `bin` at its root.
pub fn extract(archive: &[u8], bin: &str) -> Result<Vec<u8>> {
    use std::io::Read as _;
    let mut entries = tar::Archive::new(flate2::read::GzDecoder::new(archive));
    for entry in entries.entries()? {
        let mut entry = entry?;
        let path = entry.path()?.into_owned();
        let at_root = path
            .to_str()
            .is_some_and(|name| name.trim_start_matches("./") == bin);
        if at_root {
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes)?;
            return Ok(bytes);
        }
    }
    Err(UsageError::raise(format!(
        "engine install: the release archive carries no {bin} at its root"
    )))
}

/// The one config line that declares `pin`.
#[must_use]
pub fn line(pin: &Pin) -> String {
    match (pin.release.as_deref(), pin.source.as_deref()) {
        (Some(tag), _) => format!("engine = {{ release = \"{tag}\" }}"),
        (None, Some(digest)) => format!("engine = {{ source = \"{digest}\" }}"),
        (None, None) => String::from("engine = {}"),
    }
}

/// Whether `line` is the top-level `engine` key.
fn is_pin_line(line: &str) -> bool {
    line.trim_start()
        .strip_prefix("engine")
        .is_some_and(|rest| rest.trim_start().starts_with('='))
}

/// `text` with its top-level pin set to `pin` (CLOUD-2063).
///
/// The pin line goes directly after `version`, or before the first top-level
/// key where there is no `version`: the head of the file, where [`declared`]
/// reads it in a few lines and [`pin_out_of_order`] wants it. An existing line
/// is moved there, so a rewrite also repairs a buried pin, and a pin already in
/// place is rewritten where it stands. Every other byte is kept.
#[must_use]
pub fn rewrite(text: &str, pin: &Pin) -> String {
    let wanted = line(pin);
    let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let header = lines
        .iter()
        .position(|line| line.trim_start().starts_with('['))
        .unwrap_or(lines.len());
    // THE PIN GOES AT THE HEAD, after only `version` ([`pin_out_of_order`]): an
    // existing line is lifted out and set back in its place, so a pin already
    // there is rewritten where it stands and a buried one is moved up.
    let mut header = header;
    if let Some(at) = lines[..header].iter().position(|line| is_pin_line(line)) {
        lines.remove(at);
        header -= 1;
    }
    let version = lines[..header].iter().position(|line| {
        line.trim_start()
            .strip_prefix("version")
            .is_some_and(|rest| rest.trim_start().starts_with('='))
    });
    let at = version.map_or_else(
        || {
            lines[..header]
                .iter()
                .position(|line| {
                    let trimmed = line.trim_start();
                    !trimmed.is_empty() && !trimmed.starts_with('#')
                })
                .unwrap_or(header)
        },
        |at| at + 1,
    );
    lines.insert(at, wanted);
    let mut out = lines.join("\n");
    if text.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// The 1-based line `item` starts on in `text`, the document it was parsed
/// from; 0 for an item that carries no span.
fn item_line(text: &str, item: &toml_edit::Item) -> usize {
    item.span()
        .map_or(0, |span| crate::findings::line_of(text, span.start))
}

/// `url` moved to release `new` (bare, `9.9.9`), or `None` when it names no
/// release download (CLOUD-2418).
///
/// **ONLY THE TWO PLACES A RELEASE URL CARRIES ITS VERSION MOVE:** the download
/// segment (`…/download/v8.8.8/`), whose `v` is kept as written, and the asset
/// name after it. A host, an org or a mirror path that happens to contain the
/// old version is left as it is, which a substring replace was not.
#[must_use]
pub fn moved_url(url: &str, new: &str) -> Option<String> {
    let (head, asset) = url.rsplit_once('/')?;
    let (base, segment) = head.rsplit_once('/')?;
    // The segment is a release tag or a bare version; its `v` is kept as written.
    let (prefix, old) = match crate::version::Tag::parse(segment) {
        Some(tag) => ("v", tag.version),
        None => ("", crate::version::parse(segment)?),
    };
    let asset = asset.replacen(&old.to_string(), new, 1);
    Some(format!("{base}/{prefix}{new}/{asset}"))
}

/// The batten provision artifacts in `text` that are not release `tag`'s own
/// (CLOUD-2418): a `url` that is not [`moved_url`] to the pin, or a `sha256`
/// that is not the digest `sums` publishes for the asset the `url` names. Each
/// is its 1-based line and what it says. Checked whatever the row's `version`
/// says, since a row can name the pin and still carry another release's bytes.
///
/// `sums` is asked for only once an artifact is found, so a config with none
/// reaches nothing.
///
/// # Errors
///
/// Whatever `sums` answers when it cannot give the manifest.
pub fn stale_artifacts(
    text: &str,
    tag: &str,
    sums: &dyn Fn() -> Result<String>,
) -> Result<Vec<(usize, String)>> {
    let (Ok(pin), Ok(doc)) = (release_version(tag), toml_edit::Document::parse(text)) else {
        return Ok(Vec::new());
    };
    let bare = pin.to_string();
    // THE MANIFEST IS READ ONCE, at the first artifact that needs it.
    let mut manifest: Option<String> = None;
    let mut found = Vec::new();
    let mut judge = |artifact: &dyn toml_edit::TableLike| -> Result<()> {
        let Some(item) = artifact.get("url") else {
            return Ok(());
        };
        let Some(url) = item.as_str() else {
            return Ok(());
        };
        // A URL LAID OUT AS NO RELEASE DOWNLOAD is not one this can judge, so it
        // is left to its author, as `engine update` leaves it while its row
        // stays put.
        let Some(moved) = moved_url(url, &bare) else {
            return Ok(());
        };
        if moved != url {
            found.push((item_line(text, item), format!("provision batten url {url}")));
            return Ok(());
        }
        let asset = asset_of(url);
        let digest = artifact.get("sha256");
        let body = match &mut manifest {
            Some(body) => body,
            slot @ None => slot.insert(sums()?),
        };
        let pinned = digest.and_then(toml_edit::Item::as_str);
        if pinned.map(str::to_ascii_lowercase) != published_digest(body, asset) {
            found.push((
                item_line(text, digest.unwrap_or(item)),
                format!("provision batten sha256 for {asset}"),
            ));
        }
        Ok(())
    };
    let rows = doc
        .get("provision")
        .and_then(toml_edit::Item::as_array_of_tables)
        .into_iter()
        .flat_map(toml_edit::ArrayOfTables::iter);
    for row in rows.filter(|row| is_batten_row(*row)) {
        judge(row)?;
        // Inline tables too: `engine update` rewrites either spelling.
        let platforms = row
            .get("platforms")
            .and_then(toml_edit::Item::as_table_like)
            .into_iter()
            .flat_map(toml_edit::TableLike::iter);
        for (_, artifact) in platforms {
            if let Some(artifact) = artifact.as_table_like() {
                judge(artifact)?;
            }
        }
    }
    found.sort();
    Ok(found)
}

/// The asset a release download `url` names: its last path segment.
#[must_use]
pub fn asset_of(url: &str) -> &str {
    url.rsplit('/').next().unwrap_or_default()
}

/// The `SHA256SUMS` release `tag` publishes, read once from `repository` and
/// cached beside its binary after (CLOUD-2418), so `engine gate` judges
/// provision digests without the network once the release is cached.
///
/// # Errors
///
/// As [`release_sums`], and an internal error when the cache cannot be written.
pub fn pinned_sums(
    files: &dyn crate::fsio::files::Files,
    answering: &crate::fetch::Answering,
    state_dir: &Path,
    repository: &str,
    tag: &str,
) -> Result<String> {
    let path = release_dir(state_dir, tag).join("SHA256SUMS");
    if let Ok(body) = files.source_text_at(&path) {
        return Ok(body);
    }
    let body = release_sums(answering, repository, tag)?;
    if let Some(parent) = path.parent() {
        files.create_dir_all_at(parent)?;
    }
    files.replace_at(&path, &body)?;
    Ok(body)
}

/// Whether a declared version is past the pin (CLOUD-2279): the one test of
/// what `engine update` leaves alone, because it moves forward only, and so of
/// which remedy `engine gate` names for it.
#[must_use]
pub fn ahead_of(declared: &semver::Version, pin: &semver::Version) -> bool {
    crate::version::precedence(declared, pin).is_gt()
}

/// `line` less a YAML comment: from the first `#` that opens the line or
/// follows whitespace, outside a quoted string. A quote opens a string only
/// where a value can start — after whitespace, `:`, `=`, `[`, `,` or at the
/// line's start — so the apostrophe in `don't` is prose, not a string.
fn yaml_code(line: &str) -> &str {
    let mut quote = None;
    let mut previous = ' ';
    for (at, c) in line.char_indices() {
        let gap = previous.is_whitespace();
        let opens = gap || matches!(previous, ':' | '=' | '[' | ',');
        match quote {
            Some(open) if c == open => quote = None,
            None if matches!(c, '"' | '\'') && opens => quote = Some(c),
            None if c == '#' && gap => return &line[..at],
            Some(_) | None => {}
        }
        previous = c;
    }
    line
}

/// The keys a workflow can carry a copy of the engine's version or digest under.
const LITERAL_KEYS: [&str; 2] = ["BATTEN_VERSION", "BATTEN_SHA256"];

/// Whether `literal`, the value of `key`, is a copy that disagrees with release
/// `want`: a version (one optional `v`, then semver) that is not it, build
/// metadata included, or a 64-hex digest not among `published`. Anything else —
/// an expression, a word — is no copy.
fn literal_differs(
    key: &str,
    literal: &str,
    want: Option<&semver::Version>,
    published: &std::collections::BTreeSet<String>,
) -> bool {
    let literal = literal.trim();
    if key == "BATTEN_VERSION" {
        crate::version::parse_lenient(literal).is_some_and(|copy| Some(&copy) != want)
    } else {
        literal.len() == 64
            && literal.chars().all(|c| c.is_ascii_hexdigit())
            && !published.contains(&literal.to_ascii_lowercase())
    }
}

/// The `KEY: value` and `KEY=value` copies on one line of text, less a
/// comment: how a shell assignment inside a `run:` scalar carries one.
fn line_literals(line: &str) -> Vec<(&'static str, String)> {
    let line = yaml_code(line);
    let mut found = Vec::new();
    for key in LITERAL_KEYS {
        for (at, _) in line.match_indices(key) {
            let before = line[..at].chars().next_back();
            if before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
                continue;
            }
            let rest = line[at + key.len()..].trim_start();
            let Some(rest) = rest.strip_prefix(':').or_else(|| rest.strip_prefix('=')) else {
                continue;
            };
            let literal: String = rest
                .trim_start()
                .trim_start_matches(['"', '\''])
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
                .collect();
            found.push((key, literal));
        }
    }
    found
}

/// Every event of `text` with the line it starts on, or `None` when it is not
/// YAML.
fn yaml_events(text: &str) -> Option<Vec<(yaml_rust2::Event, usize)>> {
    struct Events(Vec<(yaml_rust2::Event, usize)>);
    impl yaml_rust2::parser::MarkedEventReceiver for Events {
        fn on_event(&mut self, event: yaml_rust2::Event, mark: yaml_rust2::scanner::Marker) {
            self.0.push((event, mark.line()));
        }
    }
    let mut events = Events(Vec::new());
    yaml_rust2::parser::Parser::new_from_str(text)
        .load(&mut events, true)
        .ok()?;
    Some(events.0)
}

/// The literal `BATTEN_VERSION` / `BATTEN_SHA256` values in a workflow that
/// disagree with release `tag` (CLOUD-2279), as 1-based line and key.
///
/// **THE PARSER READS THE YAML (CLOUD-2418).** A mapping key is a copy's key
/// however it is quoted (`"BATTEN_VERSION": …`), its value is the scalar the
/// parser unquoted and unescaped, and a comment never reaches an event. A
/// scalar's own text is then read line by line for shell assignments
/// (`BATTEN_VERSION=v1.2.3` in a `run:` block), which no parser sees as keys.
/// A workflow that is not YAML is read line by line throughout, so it is never
/// passed as copy-free.
///
/// A value is a literal only when it is a version or a 64-hex digest; an
/// expression (`${{ … }}`) is not one, and a longer key such as
/// `BATTEN_VERSION_FROM_REF` is another key. A digest agrees when it is one of
/// `published`, the release's [`published_digests`].
#[must_use]
pub fn workflow_literals(
    text: &str,
    tag: &str,
    published: &std::collections::BTreeSet<String>,
) -> Vec<(usize, &'static str)> {
    /// Where the walk stands inside each open collection.
    #[derive(PartialEq)]
    enum Frame {
        /// A mapping whose next scalar is a key.
        Key,
        /// A mapping whose next node is a value.
        Value,
        /// A sequence.
        Item,
    }
    let want = crate::version::Tag::parse(tag).map(|tag| tag.version);
    let differs =
        |key: &str, literal: &str| literal_differs(key, literal, want.as_ref(), published);
    let mut found = Vec::new();
    let Some(events) = yaml_events(text) else {
        for (index, line) in text.lines().enumerate() {
            for (key, literal) in line_literals(line) {
                if differs(key, &literal) {
                    found.push((index + 1, key));
                }
            }
        }
        return found;
    };
    let mut stack: Vec<Frame> = Vec::new();
    // The copy key whose value comes next, with the key's line.
    let mut pending: Option<(&'static str, usize)> = None;
    // A node that completes a mapping's value turns it back to expecting a key.
    let settle = |stack: &mut Vec<Frame>| {
        if let Some(top) = stack.last_mut()
            && *top == Frame::Value
        {
            *top = Frame::Key;
        }
    };
    // A node where a mapping expects its key IS that key: the mapping now
    // expects the value. Answers whether the node was a key.
    let enter = |stack: &mut Vec<Frame>| {
        if let Some(top @ Frame::Key) = stack.last_mut() {
            *top = Frame::Value;
            true
        } else {
            false
        }
    };
    for (event, line) in events {
        match event {
            yaml_rust2::Event::MappingStart(..) => {
                enter(&mut stack);
                pending = None;
                stack.push(Frame::Key);
            }
            yaml_rust2::Event::SequenceStart(..) => {
                enter(&mut stack);
                pending = None;
                stack.push(Frame::Item);
            }
            yaml_rust2::Event::MappingEnd | yaml_rust2::Event::SequenceEnd => {
                stack.pop();
                settle(&mut stack);
            }
            yaml_rust2::Event::Scalar(value, ..) => {
                if enter(&mut stack) {
                    pending = LITERAL_KEYS
                        .into_iter()
                        .find(|key| *key == value)
                        .zip(Some(line));
                    continue;
                }
                if let Some((key, at)) = pending.take()
                    && differs(key, &value)
                {
                    found.push((at, key));
                }
                // The mark is the scalar's first line of text, a block scalar's
                // included (its `|` is on the line before), and past any blank
                // lines the value still opens with. A folded or multi-line plain
                // scalar joins its lines, so its copies point at its first line.
                let lead = value.len() - value.trim_start_matches('\n').len();
                for (offset, text_line) in value.lines().enumerate() {
                    for (key, literal) in line_literals(text_line) {
                        if differs(key, &literal) {
                            found.push((line + offset.saturating_sub(lead), key));
                        }
                    }
                }
                settle(&mut stack);
            }
            yaml_rust2::Event::Alias(_) => {
                pending = None;
                settle(&mut stack);
            }
            _ => {}
        }
    }
    found.sort_unstable();
    found.dedup();
    found
}

/// The `batten` verbs a workflow's command lines invoke (CLOUD-2063).
///
/// A command line is one whose trimmed text, less a YAML `- ` list marker and a
/// `run: `, starts `batten ` or `mise `; prose and comments that merely mention
/// a verb are not invocations. The verb is the leading lowercase words after
/// `batten`, at most two, so `batten pr ensure "$PR_NUM"` is `pr ensure`.
/// `mise run batten -- …` builds the engine from source and is not a
/// released-binary call, which the rule excludes by construction: only a bare
/// `batten` names the pinned release.
///
/// THE WRAPPED CALL TOO (CLOUD-2033): `batten ci step … -- batten release path`
/// runs the released binary twice, and reading only the line's first verb let a
/// lane call a verb its pin does not carry. Measured on #1132: three of four
/// such calls were invisible to this scan. Every `-- batten ` on a command line
/// is a released-binary call of its own.
#[must_use]
pub fn invoked_verbs(text: &str) -> std::collections::BTreeSet<String> {
    let mut verbs = std::collections::BTreeSet::new();
    for line in text.lines() {
        let trimmed = line.trim_start();
        let trimmed = trimmed.strip_prefix("- ").unwrap_or(trimmed);
        let command = trimmed.strip_prefix("run: ").unwrap_or(trimmed);
        if let Some(rest) = command.strip_prefix("batten ") {
            verbs.insert(verb(rest));
        } else if !command.starts_with("mise ") {
            continue;
        }
        for (at, _) in command.match_indices("-- batten ") {
            verbs.insert(verb(
                command.get(at + "-- batten ".len()..).unwrap_or_default(),
            ));
        }
    }
    verbs.retain(|verb| !verb.is_empty());
    verbs
}

/// The verb of a `batten` invocation's arguments: its leading lowercase words,
/// at most two, stopping at the first flag or value.
fn verb(rest: &str) -> String {
    rest.split_whitespace()
        .take_while(|word| {
            word.chars().next().is_some_and(|c| c.is_ascii_lowercase())
                && word.chars().all(|c| c.is_ascii_lowercase() || c == '-')
        })
        .take(2)
        .collect::<Vec<_>>()
        .join(" ")
}

/// Every `batten` verb this config calls ITSELF: a `[[step]]`'s `run` argv and
/// a `[[rule]]`'s `check` command whose program is `batten`.
///
/// The lanes `engine gate` was given are not the only callers of the pinned
/// engine: every step a lap runs is one, and a step naming a verb the pin lacks
/// fails in every lap. `lap:corpus` called `batten land corpus` against a pin
/// built an hour before that verb existed, and the gate, reading only the
/// workflow lanes, passed it.
pub fn config_verbs(text: &str) -> std::collections::BTreeSet<String> {
    let mut verbs = std::collections::BTreeSet::new();
    let Ok(table) = toml::from_str::<toml::Table>(text) else {
        return verbs;
    };
    let rows = |key: &str| {
        table
            .get(key)
            .and_then(toml::Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    for step in rows("step") {
        let argv: Vec<&str> = step
            .get("run")
            .and_then(toml::Value::as_array)
            .map_or_else(Vec::new, |run| {
                run.iter().filter_map(toml::Value::as_str).collect()
            });
        if argv.first() == Some(&"batten") {
            verbs.insert(verb(&argv[1..].join(" ")));
        }
    }
    for rule in rows("rule") {
        if let Some(rest) = rule
            .get("check")
            .and_then(toml::Value::as_str)
            .and_then(|check| check.strip_prefix("batten "))
        {
            verbs.insert(verb(rest));
        }
    }
    verbs.retain(|verb| !verb.is_empty());
    verbs
}

/// The directory release `tag` is cached in: its binary ([`cached_release`]) and
/// its manifest ([`pinned_sums`]).
fn release_dir(state_dir: &Path, tag: &str) -> PathBuf {
    state_dir.join("engine").join(tag)
}

/// Where the pinned release's binary is kept once fetched: under the
/// repository's STATE directory, never inside the checkout.
///
/// It was first under git's common directory, and a consumer's own SBOM scan
/// then catalogued the cached binary's embedded crates as the tree's — measured
/// here, `syft scan dir:.` walked into `.git/` and the lockfile count disagreed.
/// A cache is the engine's state, and state lives outside the tree it judges.
#[must_use]
pub fn cached_release(state_dir: &Path, tag: &str) -> PathBuf {
    release_dir(state_dir, tag).join(crate::dist::binary_file("batten", &running_target()))
}

/// The pinned release's binary, fetched and verified once and cached after.
///
/// Every followed hook call reaches here, and a cached binary was verified
/// against its release's `SHA256SUMS` before it was written, so it is never
/// re-checked and its digest never read.
///
/// # Errors
///
/// As [`fetch_release`], or a cache that will not write.
pub fn pinned_release(
    files: &dyn crate::fsio::files::Files,
    answering: &crate::fetch::Answering,
    state_dir: &Path,
    repository: &str,
    tag: &str,
) -> Result<PathBuf> {
    let path = cached_release(state_dir, tag);
    if files.is_file(&path) {
        return Ok(path);
    }
    let bytes = fetch_release(answering, repository, tag)?;
    if let Some(parent) = path.parent() {
        files.create_dir_all_at(parent)?;
    }
    files.replace_at(&path, bytes)?;
    files.make_executable(&path)?;
    Ok(path)
}

/// [`crate::durable::make_executable`], with an error this crate's callers read.
pub(crate) fn make_executable(path: &Path) -> Result<()> {
    Ok(crate::durable::make_executable(path)?)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    /// Fails by: a source pin's judge row naming no binary (every push
    /// refused, 8 Dec), or naming a binary whose stamp is another digest, none
    /// or one under a release pin, so a branch's unproven build judges it.
    #[test]
    fn a_source_pin_judges_with_the_engine_stamped_with_its_digest_only() {
        let dir = crate::scratch::scratch("stamped");
        std::fs::create_dir_all(&dir).unwrap();
        let [none, other, pinned] = ["none", "other", "pinned"].map(|name| {
            let path = dir.join(name);
            std::fs::write(&path, name).unwrap();
            path
        });
        stamp(&batten_fsio::disk::Disk, &other, "cd").unwrap();
        stamp(&batten_fsio::disk::Disk, &pinned, "ab").unwrap();
        let candidates = || {
            vec![
                dir.join("absent"),
                none.clone(),
                other.clone(),
                pinned.clone(),
            ]
        };
        assert_eq!(
            stamped_engine(&batten_fsio::disk::Disk, "ab", candidates()),
            Some(pinned.clone())
        );
        assert_eq!(
            stamped_engine(&batten_fsio::disk::Disk, "cd", candidates()),
            Some(other.clone())
        );
        assert_eq!(
            stamped_engine(&batten_fsio::disk::Disk, "ef", candidates()),
            None
        );
        let source = "engine = { source = \"ab\" }\n";
        assert_eq!(
            source_pinned_in(source, |digest| stamped_engine(
                &batten_fsio::disk::Disk,
                digest,
                candidates()
            )),
            Some(pinned.clone())
        );
        let release = "engine = { release = \"v0.0.1\" }\n";
        assert_eq!(
            source_pinned_in(release, |digest| stamped_engine(
                &batten_fsio::disk::Disk,
                digest,
                candidates()
            )),
            None
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
    #[cfg(test)]
    #[test]
    fn a_pin_is_rewritten_in_place_or_inserted_above_every_table() {
        let release = Pin {
            release: Some("v0.0.201".into()),
            source: None,
        };
        let pinned = "version = 1\nengine = { source = \"ab\" }\n\n# rows\n[x]\ny = 1\n";
        assert_eq!(
            rewrite(pinned, &release),
            "version = 1\nengine = { release = \"v0.0.201\" }\n\n# rows\n[x]\ny = 1\n"
        );
        let bare = "# head\nversion = 1\n\n# rows\n[x]\nengine = 2\n";
        let inserted = rewrite(bare, &release);
        assert_eq!(
            inserted,
            "# head\nversion = 1\nengine = { release = \"v0.0.201\" }\n\n# rows\n[x]\nengine = 2\n"
        );
        assert_eq!(declared(&inserted), Some(release));
    }

    #[test]
    fn a_buried_pin_is_moved_under_version_and_a_versionless_one_heads_the_keys() {
        let release = Pin {
            release: Some("v0.0.201".into()),
            source: None,
        };
        let buried = "version = 1\nname = \"x\"\nengine = { release = \"v0.0.1\" }\n[t]\n";
        let moved = rewrite(buried, &release);
        assert_eq!(
            moved,
            "version = 1\nengine = { release = \"v0.0.201\" }\nname = \"x\"\n[t]\n"
        );
        assert_eq!(pin_out_of_order(buried), Some(3));
        assert_eq!(pin_out_of_order(&moved), None);
        let versionless = "# head\nname = \"x\"\n";
        assert_eq!(
            rewrite(versionless, &release),
            "# head\nengine = { release = \"v0.0.201\" }\nname = \"x\"\n"
        );
    }

    /// Fails by: a bare key spelled with a hyphen or an underscore not read as
    /// a key ahead of the pin, so a pin buried under one passes as in order.
    #[test]
    fn a_pin_under_a_hyphenated_or_underscored_key_is_out_of_order() {
        let engine = "engine = { release = \"v0.0.9\" }\n";
        assert_eq!(
            pin_out_of_order(&format!("version = 1\nkey-name = 2\n{engine}")),
            Some(3)
        );
        assert_eq!(
            pin_out_of_order(&format!("version = 1\nkey_name = 2\n{engine}")),
            Some(3)
        );
    }

    #[test]
    fn a_pin_out_of_order_is_still_the_pin_and_is_named_by_its_line() {
        let buried = "version = 1\n# a note\nmin = 2\nengine = { release = \"v0.0.9\" }\n";
        assert_eq!(pin_out_of_order(buried), Some(4));
        assert_eq!(
            declared(buried).and_then(|pin| pin.release).as_deref(),
            Some("v0.0.9")
        );
        for head in [
            "engine = { release = \"v0.0.9\" }\nversion = 1\n",
            "version = 1\nengine = { release = \"v0.0.9\" }\nmin = 2\n",
            "version = 1\n\n# comment = here\nengine = { release = \"v0.0.9\" }\n",
            // No pin, or a pin only inside a table, is never out of order.
            "version = 1\nmin = 2\n",
            "version = 1\nmin = 2\n[t]\nengine = 1\n",
        ] {
            assert_eq!(pin_out_of_order(head), None, "{head}");
        }
    }

    /// Fails by: a dashed bare key not read as a key, so it buries the pin
    /// unseen; or a line continuing a multi-line value, which is no bare key,
    /// read as one that buries it.
    #[test]
    fn a_dashed_key_buries_the_pin_and_a_continuation_does_not() {
        let dashed = "version = 1\nmust-land = \"main\"\nengine = { release = \"v0.0.9\" }\n";
        assert_eq!(pin_out_of_order(dashed), Some(3));
        let continued = "version = 1\n\"quoted.key\" = 1\nengine = { release = \"v0.0.9\" }\n";
        assert_eq!(pin_out_of_order(continued), None);
    }

    #[test]
    fn the_pin_read_stops_at_the_pin_and_never_reads_the_rest() {
        // Everything past the pin is not TOML at all: a read that went on would
        // still answer, so this asserts the answer, and the order check, never
        // depend on the tail.
        let text = "version = 1\nengine = { release = \"v0.0.9\" }\n\u{0}not = [toml\n";
        assert_eq!(
            declared(text).and_then(|pin| pin.release).as_deref(),
            Some("v0.0.9")
        );
        assert_eq!(pin_out_of_order(text), None);
    }

    #[test]
    fn adoption_writes_the_key_under_version_and_never_over_a_pin() {
        let written = adopted("version = 1\nname = \"x\"\n", "v0.0.216").expect("a pin");
        assert_eq!(
            written,
            "version = 1\nengine = { release = \"v0.0.216\" }\nname = \"x\"\n"
        );
        assert_eq!(adopted(&written, "v0.0.217"), None);
    }

    #[test]
    fn only_command_lines_invoke_a_verb() {
        let workflow = "      # hands them to `batten checks green`, a pure function\n\
                        \x20       run: |\n\
                        \x20         batten pr ensure \"$PR_NUM\"\n\
                        \x20     - run: batten checks green --sha x\n\
                        \x20     - run: mise run batten -- ci step -- true\n";
        let verbs: Vec<_> = invoked_verbs(workflow).into_iter().collect();
        assert_eq!(verbs, ["checks green", "pr ensure"]);
    }

    /// The config's own callers are verbs too: a step's argv and a command
    /// rule's check, and nothing that is not a `batten` program.
    #[test]
    fn a_configs_steps_and_command_rules_invoke_their_verbs() {
        let config = r#"
version = 1
[[step]]
id = "a"
run = ["batten", "land", "corpus", "--stage", "x"]
[[step]]
id = "b"
run = ["cargo", "nextest", "run"]
[[step]]
id = "c"
run = ["batten", "check", "--rule", "y"]
[[rule]]
id = "r"
kind = "command"
check = "batten step run hk-drift"
[[rule]]
id = "s"
kind = "command"
check = "regal lint"
"#;
        let verbs: Vec<_> = config_verbs(config).into_iter().collect();
        assert_eq!(verbs, ["check", "land corpus", "step run"]);
    }

    /// A mutant reading only each line's first verb reddens here.
    #[test]
    fn a_wrapped_released_call_invokes_its_verb() {
        let workflow = "      - run: batten ci step --arg-env X -- batten release path --strict\n\
                        \x20     - run: mise run batten -- ci step -- batten release in-flight\n\
                        \x20     - run: mise run batten -- ci step -- mise run batten -- release cut\n";
        let verbs: Vec<_> = invoked_verbs(workflow).into_iter().collect();
        assert_eq!(verbs, ["ci step", "release in-flight", "release path"]);
    }

    #[test]
    fn the_release_asset_url_is_the_dist_naming() {
        let asset = release_asset("v0.0.200", "x86_64-unknown-linux-musl");
        assert_eq!(asset, "batten-v0.0.200-x86_64-unknown-linux-musl.tar.gz");
        assert_eq!(
            release_url("https://github.com/o/r/", "v0.0.200", &asset),
            "https://github.com/o/r/releases/download/v0.0.200/batten-v0.0.200-x86_64-unknown-linux-musl.tar.gz"
        );
    }

    /// An unparsed heading closes the section above it (CLOUD-2660): its
    /// breaking entry is never counted against the release before it.
    #[test]
    fn an_unparsed_heading_ends_the_section_above_it() {
        let sections = changelog_sections(
            "## [1.3.0](x) - 2020-03-01\n- fix\n## [v1.2.0]\n- [**breaking**] x\n## [1.1.0](x) - 2020-01-01\n",
        );
        let newest = sections.first().expect("1.3.0 parses");
        assert_eq!(newest.version.to_string(), "1.3.0");
        assert_eq!(newest.breaking, Some(0));
        assert_eq!(newest.span, Some((1, 2)));
    }

    /// A changelog that lags only its newest release still counts it
    /// (CLOUD-2279): three behind is never read as two.
    #[test]
    fn a_changelog_missing_its_newest_heading_still_counts_it() -> Result<()> {
        let headings = changelog_sections(
            "## [1.2.0](x) - 2026-02-01\n\n## [1.1.0](x) - 2026-01-01\n\n## [1.0.0](x) - 2025-12-01\n",
        );
        let newer = releases_between(&headings, "v1.0.0", "v1.3.0")?;
        let versions: Vec<String> = newer.iter().map(|h| h.version.to_string()).collect();
        assert_eq!(versions, ["1.1.0", "1.2.0", "1.3.0"]);
        Ok(())
    }

    /// A YAML comment is prose, and `KEY : value` is still the key.
    #[test]
    fn a_workflow_comment_is_not_a_copy_and_a_spaced_key_is() {
        let published = std::collections::BTreeSet::new();
        let found = workflow_literals(
            "# BATTEN_VERSION: 0.0.1\n  BATTEN_VERSION : \"0.0.210\"\n  run: make # BATTEN_VERSION: 0.0.2\n  run: echo don't # BATTEN_VERSION: 0.0.3\n  BATTEN_VERSION: 0.0.216\n",
            "v0.0.216",
            &published,
        );
        assert_eq!(found, [(2, "BATTEN_VERSION")]);
    }

    /// A quoted key is the same key, a quoted value is read unescaped, and a
    /// copy inside any string — a shell assignment in a `run:` block, or text
    /// that only looks like prose — is refused on its own line: a scalar cannot
    /// say which of its lines a shell will run.
    #[test]
    fn a_quoted_workflow_key_is_a_copy() {
        let published = std::collections::BTreeSet::new();
        let found = workflow_literals(
            "env:\n  \"BATTEN_VERSION\": \"v0.0.210\"\n  'BATTEN_SHA256': '{}'\n  NOTE: \"say \\\"BATTEN_VERSION: 0.0.1\\\" here\"\njobs:\n  x:\n    steps:\n      - run: |\n          echo ok\n          BATTEN_VERSION=v0.0.211 ./install.sh\n",
            "v0.0.216",
            &published,
        );
        assert_eq!(
            found,
            [
                (2, "BATTEN_VERSION"),
                (4, "BATTEN_VERSION"),
                (10, "BATTEN_VERSION")
            ]
        );
    }

    /// A block scalar that opens with a blank line still points at its copy's
    /// own line.
    #[test]
    fn a_block_scalar_opening_blank_points_at_its_copy() {
        let published = std::collections::BTreeSet::new();
        let found = workflow_literals(
            "steps:\n  - run: |\n\n      BATTEN_VERSION=v0.0.211 ./install.sh\n",
            "v0.0.216",
            &published,
        );
        assert_eq!(found, [(4, "BATTEN_VERSION")]);
    }

    /// A pre-release literal is read whole, so a copy equal to the pin agrees.
    #[test]
    fn a_pre_release_literal_equal_to_the_pin_agrees() {
        let published = std::collections::BTreeSet::new();
        let found = workflow_literals("  BATTEN_VERSION: 0.1.0-rc.1\n", "v0.1.0-rc.1", &published);
        assert!(found.is_empty(), "{found:?}");
    }

    /// The gate refuses every batten declaration off the pin: a floor ABOVE it
    /// (never one at or below), and every batten row naming another release,
    /// each at its own line; a row at the pin and another tool's row say nothing.
    #[test]
    fn every_batten_declaration_off_the_pin_is_named() {
        let text = "version = 1\nmin_batten_version = \"0.0.217\"\n\n\
                    [[provision]]\nname = \"batten\"\nversion = \"0.0.216\"\n\n\
                    [[provision]]\nname = \"other\"\nversion = \"9.0.0\"\n\n\
                    [[provision]]\nname = \"batten\"\nversion = \"0.0.210\"\n";
        assert_eq!(
            disagreements(text, "v0.0.216"),
            [
                (2, "min_batten_version 0.0.217".to_owned(), PIN_UP),
                (
                    14,
                    "provision batten 0.0.210".to_owned(),
                    "run `batten engine update`"
                ),
            ]
        );
        for floor in ["0.0.216", "0.0.100"] {
            let at = format!(
                "min_batten_version = \"{floor}\"\n\n[[provision]]\nname = \"batten\"\nversion = \"0.0.216\"\n"
            );
            assert!(disagreements(&at, "v0.0.216").is_empty(), "{floor}");
        }
    }

    #[test]
    fn a_declaration_ahead_of_the_pin_names_its_own_remedy() {
        let found = disagreements(
            "min_batten_version = \"0.0.220\"\n\n[[provision]]\nname = \"batten\"\nversion = \"0.0.218\"\n\n[[provision]]\nname = \"batten\"\nversion = \"0.0.210\"\n",
            "v0.0.216",
        );
        let remedies: Vec<&str> = found.iter().map(|(_, _, remedy)| *remedy).collect();
        assert_eq!(remedies, [PIN_UP, PIN_UP, "run `batten engine update`"]);
    }

    /// A pinned tag that is not a release never reaches a path (CLOUD-2644):
    /// from the row or from the key, it reads as malformed.
    #[test]
    fn a_tag_that_is_not_a_release_is_malformed() {
        let key = "engine = { release = \"../../x\" }\n";
        assert_eq!(declared(key).map(Pin::kind), Some(PinKind::Malformed));
        let good = "engine = { release = \"v0.0.216\" }\n";
        assert_eq!(
            declared(good).map(Pin::kind),
            Some(PinKind::Release("v0.0.216".to_owned()))
        );
        // A batten provision row is a provision, never a pin.
        let row = "[[provision]]\nname = \"batten\"\nversion = \"0.0.216\"\n";
        assert_eq!(declared(row), None);
    }

    /// A musl engine whose tag's gnu build runs here places gnu.
    #[test]
    fn a_gnu_build_that_runs_replaces_musl() {
        let (target, bytes) = chosen_build(
            "x86_64-unknown-linux-musl",
            b"musl".to_vec(),
            |gnu| (gnu == "x86_64-unknown-linux-gnu").then(|| b"gnu".to_vec()),
            |candidate| candidate == b"gnu",
        );
        assert_eq!(
            (target.as_str(), bytes.as_slice()),
            ("x86_64-unknown-linux-gnu", &b"gnu"[..])
        );
    }

    /// A gnu build that does not answer here — no libc, too old a glibc — is
    /// never placed; the musl build, which already runs, stays.
    #[test]
    fn a_gnu_build_that_does_not_run_leaves_musl() {
        let (target, bytes) = chosen_build(
            "aarch64-unknown-linux-musl",
            b"musl".to_vec(),
            |_| Some(b"gnu".to_vec()),
            |_| false,
        );
        assert_eq!(
            (target.as_str(), bytes.as_slice()),
            ("aarch64-unknown-linux-musl", &b"musl"[..])
        );
        // A fetch that failed keeps musl too.
        let (target, _) = chosen_build("x86_64-unknown-linux-musl", Vec::new(), |_| None, |_| true);
        assert_eq!(target, "x86_64-unknown-linux-musl");
    }

    /// Any engine that is not musl Linux fetches nothing and keeps itself.
    #[test]
    fn only_a_musl_linux_engine_looks_for_gnu() {
        for running in [
            "x86_64-unknown-linux-gnu",
            "aarch64-apple-darwin",
            "x86_64-pc-windows-msvc",
        ] {
            let (target, _) = chosen_build(
                running,
                Vec::new(),
                |_| panic!("{running} must not fetch a twin"),
                |_| true,
            );
            assert_eq!(target, running);
        }
        assert_eq!(gnu_twin("x86_64-unknown-linux-gnu"), None);
    }

    /// Only the download segment and the asset name move; a mirror path that
    /// carries the old version is left alone, and the segment's `v` is kept.
    #[test]
    fn a_moved_url_rewrites_only_its_release() {
        assert_eq!(
            moved_url(
                "https://example.invalid/8.8.8-mirror/releases/download/v8.8.8/batten-8.8.8-x.tar.gz",
                "9.9.9"
            )
            .as_deref(),
            Some("https://example.invalid/8.8.8-mirror/releases/download/v9.9.9/batten-9.9.9-x.tar.gz")
        );
        assert_eq!(
            moved_url("https://h/download/8.8.8/a.zip", "9.9.9").as_deref(),
            Some("https://h/download/9.9.9/a.zip")
        );
        assert_eq!(moved_url("https://h/latest/a.zip", "9.9.9"), None);
    }

    /// A row naming the pin can still carry another release's url or bytes.
    #[test]
    fn an_artifact_at_the_pinned_version_is_judged_by_its_url_and_digest() -> Result<()> {
        let sums = || Ok(format!("{}  batten-9.9.9-x.tar.gz\n", "a".repeat(64)));
        let config = |url: &str, sha: &str| {
            format!(
                "[[provision]]\nname = \"batten\"\nversion = \"9.9.9\"\n\n[provision.platforms.x]\nurl = \"{url}\"\nsha256 = \"{sha}\"\n"
            )
        };
        let url = "https://h/download/v9.9.9/batten-9.9.9-x.tar.gz";
        assert!(stale_artifacts(&config(url, &"a".repeat(64)), "v9.9.9", &sums)?.is_empty());
        assert!(
            stale_artifacts(&config(url, &"A".repeat(64)), "v9.9.9", &sums)?.is_empty(),
            "a digest's case is no disagreement"
        );
        assert_eq!(
            stale_artifacts(&config(url, &"0".repeat(64)), "v9.9.9", &sums)?,
            [(
                7,
                String::from("provision batten sha256 for batten-9.9.9-x.tar.gz")
            )]
        );
        let stale = "https://h/download/v8.8.8/batten-8.8.8-x.tar.gz";
        assert_eq!(
            stale_artifacts(&config(stale, &"a".repeat(64)), "v9.9.9", &sums)?,
            [(6, format!("provision batten url {stale}"))]
        );
        let inline = format!(
            "[[provision]]\nname = \"batten\"\nversion = \"9.9.9\"\nplatforms = {{ x = {{ url = \"{stale}\", sha256 = \"{}\" }} }}\n",
            "a".repeat(64)
        );
        assert_eq!(
            stale_artifacts(&inline, "v9.9.9", &sums)?.len(),
            1,
            "an inline table is judged too"
        );
        let mirror = "https://m/batten/linux/batten.tar.gz";
        assert!(
            stale_artifacts(&config(mirror, &"0".repeat(64)), "v9.9.9", &sums)?.is_empty(),
            "a url laid out as no release download is its author's"
        );
        Ok(())
    }

    #[test]
    fn an_archive_whose_digest_disagrees_is_refused() {
        let archive = b"the release bytes";
        let right = crate::digest::sha256_hex(archive);
        let sums = format!("{right}  a.tar.gz\n{}  b.tar.gz\n", "0".repeat(64));
        assert!(verify(archive, &sums, "a.tar.gz").is_ok());
        assert!(
            verify(archive, &sums, "b.tar.gz").is_err(),
            "a wrong digest"
        );
        assert!(
            verify(archive, &sums, "c.tar.gz").is_err(),
            "no digest at all"
        );
    }

    #[test]
    fn the_binary_is_extracted_from_a_release_archive() -> Result<()> {
        let mut tarred = tar::Builder::new(Vec::new());
        for (name, body) in [("README", &b"docs"[..]), ("batten", &b"\x7fELF engine"[..])] {
            let mut header = tar::Header::new_gnu();
            header.set_size(body.len() as u64);
            header.set_mode(0o755);
            header.set_cksum();
            tarred.append_data(&mut header, name, body)?;
        }
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        std::io::Write::write_all(&mut gz, &tarred.into_inner()?)?;
        let archive = gz.finish()?;
        assert_eq!(extract(&archive, "batten")?, b"\x7fELF engine");
        assert!(extract(&archive, "missing").is_err());
        Ok(())
    }

    #[test]
    fn a_satisfied_or_absent_pin_is_not_stale() {
        let tag = release();
        let stale = |text: &str, stamp: Option<&str>| stale_as(text, || stamp.map(str::to_owned));
        assert!(stale("version = 1\n", None).is_none());
        assert!(stale(&format!("engine = {{ release = \"{tag}\" }}\n"), None).is_none());
        assert!(stale("engine = { release = \"v0.0.1\" }\n", None).is_some());
        assert!(stale("engine = { source = \"ab\" }\n", Some("ab")).is_none());
        assert!(stale("engine = { source = \"ab\" }\n", None).is_some());
    }

    /// BATTEN PINS BATTEN (#1276): no environment answers a pin. A source pin
    /// is met by the stamp alone, and a dev build is stale under its own
    /// package's release pin, judged by its identity.
    #[test]
    fn only_the_stamp_answers_a_source_pin() {
        let own = format!("engine = {{ release = \"{}\" }}\n", declared_release());
        assert!(stale_as("engine = { source = \"ab\" }\n", || None).is_some());
        assert!(stale_as(&own, || Some(String::from("ab"))).is_some());
    }

    /// CLOUD-2903: a release pin is met by the release itself, or by its tree's
    /// own build when the pin names the release that tree declares.
    /// Fails by: a tree build whose file was rebuilt under it while it ran
    /// judged an installed engine. Linux then reports the running binary as
    /// `<path> (deleted)`, which does not canonicalize; measured on #1276's lap,
    /// `config lint` refused the branch's own dev pin while a sibling gate's
    /// `cargo run` relinked `target/debug/batten` (CLOUD-2789).
    #[test]
    fn a_tree_build_replaced_while_it_runs_is_still_the_trees_own() {
        let memory = batten_fsio::memory::Memory::new();
        let dir = memory.scratch("engine-built-in-deleted");
        let tree = dir.join("tree");
        memory.create_dir_all_at(tree.join("target/debug")).unwrap();
        memory
            .write_at(tree.join("batten.toml"), "version = 1\n")
            .unwrap();
        let source = tree.join("batten.toml");
        let exe = tree.join("target/debug/batten (deleted)");
        assert!(
            built_in_at(
                &memory,
                &batten_ambient::host::HostEnv::default(),
                &exe,
                source.to_str().unwrap()
            ),
            "{}",
            exe.display()
        );
        let outside = dir.join("elsewhere/batten (deleted)");
        assert!(
            !built_in_at(
                &memory,
                &batten_ambient::host::HostEnv::default(),
                &outside,
                source.to_str().unwrap()
            ),
            "a replaced binary outside the tree is still not its build"
        );
    }

    /// THE ENGINE SOURCE'S DIGEST IS READ UNDER THE RUN'S CEILING (26 Dec,
    /// ring EN1, CLOUD-2904): its tracked inputs are listed from the
    /// repository the run's own environment finds.
    ///
    /// Fails by: `digest` handing git the process slot instead of the
    /// environment it is handed — the fenced read then walks past its ceiling
    /// and digests a tree its run cannot see.
    #[test]
    fn the_engine_digest_is_read_under_the_runs_ceiling() {
        let root = crate::scratch::scratch("engine-digest-ceiling");
        crate::gitwrite::init_on_main(&root).unwrap_or_else(|err| panic!("{err}"));
        // An engine input, tracked at the root; the digest reads each tracked
        // path under the directory it is handed, so the nested one holds a copy.
        std::fs::write(root.join("Cargo.toml"), "[workspace]\n")
            .unwrap_or_else(|err| panic!("{err}"));
        crate::gitwrite::commit_paths(&root, &["Cargo.toml".to_owned()], "fixture")
            .unwrap_or_else(|err| panic!("{err}"));
        let nested = root.join("a").join("b");
        std::fs::create_dir_all(&nested).unwrap_or_else(|err| panic!("{err}"));
        std::fs::write(nested.join("Cargo.toml"), "[workspace]\n")
            .unwrap_or_else(|err| panic!("{err}"));
        let open = batten_ambient::host::HostEnv::default().sealed();
        let fenced = open.clone().set(
            "GIT_CEILING_DIRECTORIES",
            root.join("a").display().to_string(),
        );
        assert!(
            digest(&batten_fsio::disk::Disk, &open, &nested).is_ok(),
            "the premise: an unfenced run digests"
        );
        assert!(
            digest(&batten_fsio::disk::Disk, &fenced, &nested).is_err(),
            "the run's own ceiling fences the tree"
        );
    }

    /// A LAP ENGINE IS FOUND UNDER THE RUN'S CEILING (26 Dec, CLOUD-2904): the
    /// store whose lap-engine directory admits a binary is the one the run's
    /// own environment finds.
    ///
    /// Fails by: `built_in_at` handing git the process slot instead of the
    /// environment it is handed — the fenced run then admits a binary from a
    /// repository its run cannot see.
    #[test]
    fn a_lap_engine_is_found_under_the_runs_ceiling() {
        let top = crate::scratch::scratch("engine-lap-engine-ceiling");
        crate::gitwrite::init_on_main(&top).unwrap();
        let nested = top.join("a").join("b");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join("batten.toml"), "version = 1\n").unwrap();
        let source = nested.join("batten.toml").display().to_string();
        let engines = top.join(".git").join(LAP_ENGINE_DIR);
        std::fs::create_dir_all(&engines).unwrap();
        let exe = engines.join("batten");
        std::fs::write(&exe, b"").unwrap();
        let open = batten_ambient::host::HostEnv::default().sealed();
        let fenced = open.clone().set(
            "GIT_CEILING_DIRECTORIES",
            top.join("a").display().to_string(),
        );
        let built_under = |env: &batten_ambient::host::HostEnv| {
            built_in_at(&batten_fsio::disk::Disk, env, &exe, &source)
        };
        assert!(
            built_under(&open),
            "the premise: an unfenced run admits the store's lap engine"
        );
        assert!(
            !built_under(&fenced),
            "the run's own ceiling fences the store"
        );
    }

    /// Fails by: a lap's engine, the build of the lap tree it judges, held to
    /// the pin because its copy lives in the owner's git dir outside the lap
    /// tree's path, so every lap stopped at its first entry gate (CLOUD-2971);
    /// or any other binary outside the tree admitted with it.
    #[test]
    fn a_lap_engine_is_the_build_of_the_lap_tree_it_judges() {
        let top = crate::scratch::scratch("engine-lap-engine");
        crate::gitwrite::init_on_main(&top).unwrap();
        std::fs::write(top.join("batten.toml"), "version = 1\n").unwrap();
        crate::gitwrite::commit_paths(&top, &["batten.toml".to_owned()], "seed").unwrap();
        let head =
            crate::git::head_commit(&batten_ambient::host::HostEnv::default(), &top).unwrap();
        let common = crate::git::git_dir(&batten_ambient::host::HostEnv::default(), &top).unwrap();
        let lap = top.with_extension("lap");
        crate::gitwrite::link_detached(
            &batten_ambient::host::HostEnv::default(),
            &common,
            &lap,
            &head,
            "batten-lap-0",
        )
        .unwrap();
        let marker = crate::git::Marker {
            state: "running".to_owned(),
            commit: head,
            owner: top.clone(),
        };
        crate::durable::replace(
            common
                .join("worktrees/batten-lap-0")
                .join(crate::git::MARKER),
            marker.line(),
        )
        .unwrap();
        let engines = common.join(LAP_ENGINE_DIR);
        std::fs::create_dir_all(&engines).unwrap();
        let engine = engines.join("batten-abc");
        std::fs::write(&engine, "").unwrap();
        let source = lap.join("batten.toml");
        assert!(built_in_at(
            &batten_fsio::disk::Disk,
            &batten_ambient::host::HostEnv::default(),
            &engine,
            source.to_str().unwrap()
        ));
        let stranger = common.join("hooks/batten");
        std::fs::create_dir_all(stranger.parent().unwrap()).unwrap();
        std::fs::write(&stranger, "").unwrap();
        assert!(
            !built_in_at(
                &batten_fsio::disk::Disk,
                &batten_ambient::host::HostEnv::default(),
                &stranger,
                source.to_str().unwrap()
            ),
            "only the lap engine store is admitted"
        );
    }

    #[test]
    fn a_release_pin_is_answered_by_the_release_or_by_its_own_build_only() {
        let dev = "v0.0.221-dev.pr1282.20261124054448+3f9c2a1b7d04";
        assert!(!release_satisfied("v0.0.220", dev, "v0.0.220", false));
        assert!(release_satisfied("v0.0.220", dev, "v0.0.220", true));
        assert!(release_satisfied("v0.0.220", "v0.0.220", "v0.0.220", false));
        assert!(!release_satisfied("v0.0.1", dev, "v0.0.220", true));
        // A pin naming the dev pre-release is met by that build, digest and all.
        assert!(release_satisfied(dev, dev, "v0.0.220", false));
        assert!(!release_satisfied(
            dev,
            "v0.0.221-dev.pr1282.20261124054448+000000000000",
            "v0.0.220",
            false
        ));
        assert!(!release_satisfied(
            "not a tag",
            "not a tag",
            "v0.0.220",
            true
        ));
    }

    /// THE DEV PIN IS SATISFIABLE ON THE BRANCH THAT CARRIES IT (CLOUD-2903,
    /// review HIGH 1): the tree's own build of a later commit answers it; any
    /// other binary must BE the pinned build; and a release pin is never
    /// answered by a dev build.
    #[test]
    fn a_dev_pin_is_answered_by_its_own_trees_later_build_and_a_release_pin_is_not() {
        let pin = "v0.0.222-dev.pr1291.20261124120000+abcdef012345";
        let later = "v0.0.222-dev.pr1291.20261124130000+0123456789ab";
        let other_line = "v0.0.222-dev.claude-x.20261124130000+0123456789ab";
        let earlier = "v0.0.222-dev.pr1291.20261124110000+0123456789ab";
        let next_patch = "v0.0.223-dev.pr1291.20261124130000+0123456789ab";
        let declared = "v0.0.221";
        assert!(release_satisfied(pin, later, declared, true));
        assert!(release_satisfied(pin, other_line, declared, true));
        assert!(release_satisfied(pin, pin, declared, false));
        assert!(!release_satisfied(pin, later, declared, false));
        // The pinned build under another label and build time, from anywhere:
        // its digest is the source it read (a lap's archived suite, 10 Dec).
        assert!(release_satisfied(
            pin,
            "v0.0.222-dev.detached.20261124150000+abcdef012345",
            declared,
            false
        ));
        assert!(!release_satisfied(
            pin,
            "v0.0.222-dev.detached.20261124150000+abcdef012346",
            declared,
            false
        ));
        assert!(!release_satisfied(pin, earlier, declared, true));
        // The next patch's own later build answers (CLOUD-2903 defect 2: `main`
        // released and the branch was replayed onto it); the previous patch's
        // never does, even committed later.
        assert!(release_satisfied(pin, next_patch, declared, true));
        assert!(!release_satisfied(
            pin,
            "v0.0.221-dev.pr1291.20261124130000+0123456789ab",
            declared,
            true
        ));
        assert!(!release_satisfied(
            pin,
            "v0.0.223-dev.pr1291.20261124110000+0123456789ab",
            declared,
            true
        ));
        assert!(!release_satisfied(
            pin,
            "v0.0.222-dev.unknown",
            declared,
            true
        ));
        // A release pin: never a dev build, own or not, unless it is the
        // package version's own release.
        assert!(!release_satisfied("v0.0.222", later, declared, true));
        assert!(!release_satisfied("v0.0.220", later, declared, true));
        assert!(release_satisfied(declared, later, declared, true));
        // A non-dev pre-release pin is not answered by descent.
        assert!(!release_satisfied(
            "v0.0.222-rc.20261124120000",
            "v0.0.222-rc.20261124130000",
            declared,
            true
        ));
    }

    /// Fails by: an untracked engine input passed over (a pin that omits it),
    /// a tracked one or a non-input reported.
    #[test]
    fn an_untracked_engine_input_is_named_and_nothing_else() {
        let set = |paths: &[&str]| -> std::collections::BTreeSet<String> {
            paths.iter().map(|path| (*path).to_owned()).collect()
        };
        let tracked = set(&["crates/a/src/lib.rs", "Cargo.toml"]);
        let changed = set(&[
            "crates/a/src/lib.rs",
            "crates/a/recipes/new.toml",
            "Cargo.lock",
            "rules/notes.md",
            crate::build_identity::DERIVED_FROM_PIN,
        ]);
        assert_eq!(
            untracked_among(&tracked, &changed),
            ["Cargo.lock", "crates/a/recipes/new.toml"]
        );
        assert!(untracked_among(&tracked, &set(&["crates/a/src/lib.rs"])).is_empty());
    }

    /// `engine stamp` refuses a binary whose embedded digest is not the tree's
    /// (CLOUD-2903, the 14:45 provenance requirement), and one that embeds none.
    #[test]
    fn a_stamp_is_refused_unless_the_build_embedded_this_trees_digest() {
        let tree = "abcdef0123456789aaaabbbbccccddddeeeeffff00001111222233334444abcd";
        let built = "v0.0.222-dev.pr1291.20261124120000+abcdef012345";
        assert_eq!(stamp_refusal(&built[1..], tree), None);
        let other = "0.0.222-dev.pr1291.20261124120000+000000000000";
        assert!(stamp_refusal(other, tree).is_some_and(|why| why.contains("000000000000")));
        assert!(stamp_refusal("0.0.221", tree).is_some());
        assert!(stamp_refusal("0.0.222-dev.unknown", tree).is_some());
        assert!(stamp_refusal("not a version", tree).is_some());
    }

    /// THE OPEN QUESTION'S CURRENT ANSWER IS NO (CLOUD-2903): a stamped build
    /// outside its tree is not its release's own build, and
    /// its stamp is never even read for the question.
    #[test]
    fn a_stamped_build_outside_its_tree_is_not_its_release() {
        let read = std::cell::Cell::new(false);
        let stamped = || {
            read.set(true);
            true
        };
        assert!(!own_build_for_release(false, stamped));
        assert!(!read.get(), "the stamp is read only if the owner says yes");
        assert!(own_build_for_release(true, || true));
    }

    /// CLOUD-2978: a dev pre-release is published under `dev/`, its build
    /// metadata dropped; the asset and its URL follow.
    #[test]
    fn a_dev_prerelease_is_fetched_from_the_dev_namespace() {
        let dev = "v0.0.222-dev.pr1290.20261124120000+abcdef012345";
        assert_eq!(forge_tag(dev), "dev/v0.0.222-dev.pr1290.20261124120000");
        assert_eq!(forge_tag("not a tag"), "not a tag");
        // Only a DEV pre-release leaves `v*`: a release candidate keeps its tag.
        assert_eq!(forge_tag("v1.0.0-rc.1"), "v1.0.0-rc.1");
        assert_eq!(
            release_asset(dev, "x86_64-unknown-linux-gnu"),
            "batten-v0.0.222-dev.pr1290.20261124120000-x86_64-unknown-linux-gnu.tar.gz"
        );
        assert_eq!(
            release_url("https://h/o/r/", dev, "SHA256SUMS"),
            "https://h/o/r/releases/download/dev/v0.0.222-dev.pr1290.20261124120000/SHA256SUMS"
        );
    }

    /// CLOUD-2978: a release pin is fetched from its own tag, unchanged.
    #[test]
    fn a_release_pin_is_fetched_from_its_own_tag() {
        assert_eq!(
            release_asset("v0.0.221", "x86_64-unknown-linux-gnu"),
            "batten-v0.0.221-x86_64-unknown-linux-gnu.tar.gz"
        );
        assert_eq!(
            release_url("https://h/o/r", "v0.0.221", "SHA256SUMS"),
            "https://h/o/r/releases/download/v0.0.221/SHA256SUMS"
        );
    }

    #[test]
    fn the_engine_inputs_are_the_crates_and_the_cargo_manifests() {
        assert!(is_input("crates/batten/src/lib.rs"));
        assert!(is_input("Cargo.toml"));
        assert!(is_input("Cargo.lock"));
        assert!(!is_input("README.md"));
    }

    #[test]
    fn build_metadata_never_makes_a_release_newer() -> Result<()> {
        assert!(!is_newer("v1.0.0+b", "v1.0.0+a")?);
        assert!(!is_newer("v1.0.0+a", "v1.0.0")?);
        assert!(!is_newer(
            "v1.0.0-dev.pr1.20261124T050057Z+3f9c2a1b7d04",
            "v1.0.0"
        )?);
        assert!(is_newer("v1.0.0", "v1.0.0-rc.1")?);
        let build = semver::Version::parse("1.0.0+b")?;
        assert!(!ahead_of(&build, &semver::Version::new(1, 0, 0)));
        assert!(release_version("vv1.0.0").is_err());
        assert!(release_version("1.0.0").is_err());
        Ok(())
    }

    #[test]
    fn a_release_is_newer_only_when_strictly_above() -> Result<()> {
        assert!(is_newer("v1.0.1", "v1.0.0")?);
        assert!(!is_newer("v1.0.0", "v1.0.0")?);
        let one = semver::Version::new(1, 0, 0);
        assert!(!ahead_of(&one, &one));
        assert!(ahead_of(&semver::Version::new(1, 0, 1), &one));
        Ok(())
    }

    #[test]
    fn the_repair_is_admitted_whole_bare_or_rooted_and_nothing_else() {
        let root = Path::new("/work/my repo");
        assert!(is_repair(REPAIR));
        assert!(is_repair(REPAIR_PINNED));
        assert!(!is_repair("batten engine"));
        assert_eq!(
            repair_at(root, REPAIR),
            "cd '/work/my repo' && batten engine install"
        );
        assert!(is_repair_at(REPAIR, root));
        assert!(is_repair_at(&repair_at(root, REPAIR_PINNED), root));
        assert!(!is_repair_at(
            "cd /elsewhere && batten engine install",
            root
        ));
    }

    #[test]
    fn the_locked_repair_holds_mise_to_its_lockfile_and_is_admitted_whole() {
        // CLOUD-2881: the pinned spelling's own tool install ran unlocked and
        // was refused 403 in a cold container, so the floor admits the locked
        // spelling too — whole, bare or rooted, and nothing carrying it.
        let root = Path::new("/work/my repo");
        for setting in ["MISE_LOCKFILE=true", "MISE_LOCKED=true"] {
            let (before, _) = REPAIR_LOCKED
                .split_once(setting)
                .unwrap_or_else(|| panic!("the locked repair sets {setting}"));
            assert!(before.starts_with("env "), "{REPAIR_LOCKED}");
        }
        assert!(REPAIR_LOCKED.ends_with(REPAIR_PINNED), "{REPAIR_LOCKED}");
        // The exec installs nothing: the toolchain was installed, locked, first.
        let (install, exec) = REPAIR_LOCKED
            .split_once(" && ")
            .expect("an install, then the exec");
        assert!(install.ends_with("mise install rust"), "{REPAIR_LOCKED}");
        assert!(
            exec.contains(" MISE_EXEC_AUTO_INSTALL=false mise exec "),
            "{REPAIR_LOCKED}"
        );
        assert!(is_repair(REPAIR_LOCKED));
        assert!(is_repair_at(&repair_at(root, REPAIR_LOCKED), root));
        assert!(!is_repair(&format!("{REPAIR_LOCKED} && git push")));
        assert!(!is_repair_at(
            &repair_at(Path::new("/elsewhere"), REPAIR_LOCKED),
            root
        ));
    }

    #[test]
    fn a_shell_word_is_quoted_only_when_the_shell_would_read_it() {
        assert_eq!(shell_word("/a/b-c_d.e+f@g%h:i,j"), "/a/b-c_d.e+f@g%h:i,j");
        assert_eq!(shell_word(""), "''");
        assert_eq!(shell_word("a b"), "'a b'");
        assert_eq!(shell_word("it's"), "'it'\\''s'");
    }

    #[test]
    fn the_running_target_is_this_builds_own_triple() {
        let target = running_target();
        assert!(target.starts_with(std::env::consts::ARCH), "{target}");
        if cfg!(all(target_os = "linux", target_env = "gnu")) {
            assert!(target.ends_with("-unknown-linux-gnu"), "{target}");
        }
    }

    /// CLOUD-2509: every arm, on every leg. Fails by: a `musl` or `gnu` guard
    /// read as always or never, which the host's own `cfg!` cannot show.
    #[test]
    fn each_build_names_its_own_triple() {
        for (os, musl, gnu, triple) in [
            ("linux", true, false, "x-unknown-linux-musl"),
            ("linux", true, true, "x-unknown-linux-musl"),
            ("linux", false, true, "x-unknown-linux-gnu"),
            ("macos", true, true, "x-apple-darwin"),
            ("windows", true, true, "x-pc-windows-gnu"),
            ("windows", true, false, "x-pc-windows-msvc"),
            ("windows", false, false, "x-pc-windows-msvc"),
            ("freebsd", false, false, "x-unknown-freebsd"),
        ] {
            assert_eq!(
                target_triple("x", os, musl, gnu),
                triple,
                "{os} musl={musl} gnu={gnu}"
            );
        }
    }

    #[test]
    fn the_releases_between_exclude_the_pin_and_count_a_missing_latest_once() -> Result<()> {
        let heading = |version: &str| Heading {
            version: release_version(version).unwrap_or_else(|_| semver::Version::new(0, 0, 0)),
            date: None,
            breaking: None,
            span: None,
        };
        let versions = |found: Vec<Heading>| -> Vec<String> {
            found.iter().map(|h| h.version.to_string()).collect()
        };
        let headings = [heading("v1.1.0"), heading("v1.0.0")];
        assert_eq!(
            versions(releases_between(&headings, "v1.0.0", "v1.1.0")?),
            ["1.1.0"]
        );
        assert!(releases_between(&[], "v1.0.0", "v1.0.0")?.is_empty());
        // A pre-release of the latest orders below it, so it is between, and the
        // release itself is still counted once (CLOUD-2906).
        let headings = [heading("v1.1.0-rc.1"), heading("v1.0.0")];
        assert_eq!(
            versions(releases_between(&headings, "v1.0.0", "v1.1.0")?),
            ["1.1.0-rc.1", "1.1.0"]
        );
        Ok(())
    }

    #[test]
    fn days_are_counted_whole_from_utc_midnight() {
        assert_eq!(days_since("1970-01-01", 3 * 86_400 + 5), Some(3));
        assert_eq!(days_since("1970-01-03", 86_400), Some(0));
        assert_eq!(days_since("not a date", 0), None);
    }

    #[test]
    fn only_a_row_named_batten_is_battens() {
        let row = |name: &str| {
            let mut table = toml_edit::Table::new();
            table.insert("name", toml_edit::value(name));
            table
        };
        assert!(is_batten_row(&row("batten")));
        assert!(!is_batten_row(&row("hk")));
    }

    #[test]
    fn a_comment_starts_outside_a_string_that_opened_where_a_value_can() {
        assert_eq!(yaml_code("x: 'a # b' # c"), "x: 'a # b' ");
        assert_eq!(yaml_code("x:'a # b' # c"), "x:'a # b' ");
        assert_eq!(yaml_code("don't # c"), "don't ");
        assert_eq!(yaml_code("x # c"), "x ");
        assert_eq!(yaml_code("x#c"), "x#c");
    }

    #[test]
    fn a_copy_key_is_read_after_a_completed_value_and_never_in_a_sequence() {
        let none = std::collections::BTreeSet::new();
        assert_eq!(
            workflow_literals("a: b\nBATTEN_VERSION: v9.9.9\n", "v1.0.0", &none),
            [(2, "BATTEN_VERSION")]
        );
        assert!(
            workflow_literals(
                "list:\n  - x\n  - BATTEN_VERSION\n  - v9.9.9\n",
                "v1.0.0",
                &none
            )
            .is_empty()
        );
        assert!(workflow_literals("BATTEN_VERSION: v1.0.0\n", "v1.0.0", &none).is_empty());
    }

    #[test]
    fn a_verb_is_only_lowercase_words() {
        assert!(invoked_verbs("batten -v\n").is_empty());
        assert!(invoked_verbs("batten aB\n").is_empty());
    }

    /// Windows has no executable bit, so there the case asserts only that the
    /// call succeeds; the mode is read where the platform has one.
    #[test]
    fn a_fetched_binary_is_made_executable() -> Result<()> {
        let dir = crate::scratch::scratch("engine-make-executable");
        let path = dir.join("batten");
        std::fs::write(&path, "")?;
        make_executable(&path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let metadata = std::fs::metadata(&path)?;
            assert_eq!(metadata.permissions().mode() & 0o777, 0o755);
        }
        Ok(())
    }
}

/// Where the engine pin may sit (#1276).
#[cfg(test)]
#[allow(clippy::expect_used)]
mod pin_order_tests {
    use super::pin_out_of_order;

    /// Fails by: `version` counted as a key that buries the pin, another key
    /// not counted, or an empty key read as one.
    #[test]
    fn only_a_key_other_than_version_buries_the_pin() {
        assert_eq!(pin_out_of_order("version = 1\nengine = \"x\"\n"), None);
        assert_eq!(pin_out_of_order("other = 1\nengine = \"x\"\n"), Some(2));
        assert_eq!(pin_out_of_order("= 1\nengine = \"x\"\n"), None);
    }

    /// Bytes up to `limit`, then a panic on any read past it: a scan that
    /// asks for more than it needs trips the wire.
    struct Tripwire {
        bytes: Vec<u8>,
        at: usize,
        limit: usize,
    }

    impl std::io::Read for Tripwire {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            assert!(self.at < self.limit, "read past byte {}", self.limit);
            let end = self.limit.min(self.at + out.len()).min(self.bytes.len());
            let count = end - self.at;
            out[..count].copy_from_slice(&self.bytes[self.at..end]);
            self.at = end;
            Ok(count)
        }
    }

    /// Fails by: the streamed pin differing from the text's, or the scan
    /// reading past the first table: the head and the `[step]` header fill
    /// exactly one chunk, and any read after it panics.
    #[test]
    fn the_streamed_pin_stops_at_the_first_table() {
        let head = "version = 1\nengine = { release = \"v0.0.225\" }\n[step]\n";
        let chunk = crate::fsio::stream::CHUNK;
        let mut bytes = head.as_bytes().to_vec();
        bytes.resize(chunk, b'#');
        bytes.extend_from_slice(b"\nengine = { release = \"v9\" }\n");
        let source = Tripwire {
            bytes,
            at: 0,
            limit: chunk,
        };
        assert!(super::declared(head).is_some());
        assert_eq!(super::declared_in(source), super::declared(head));

        // NO PIN BEFORE THE TABLE: the answer is none, and the pin past the
        // wire is never read.
        let mut bytes = b"version = 1\n[step]\n".to_vec();
        bytes.resize(chunk, b'#');
        bytes.extend_from_slice(b"\nengine = { release = \"v9\" }\n");
        let source = Tripwire {
            bytes,
            at: 0,
            limit: chunk,
        };
        assert_eq!(super::declared_in(source), None);
    }
}

// MOVED FROM THE CRATE ROOT (CLOUD-2983, modules-ratchet): `step` reading the
// pin through `crate::pinned_path` joined every module `step` reaches to the
// root's cycle (61 -> 94).
/// The `batten.toml` whose pin this run follows: the named directory's under
/// `--config-in`, else the working tree's, `--config-from` or not. `None`
/// where there is none to read.
pub(crate) fn pin_text(
    root: &Path,
    overrides: &crate::resolve::Overrides,
) -> Option<std::sync::Arc<String>> {
    let dir = overrides.config_in.as_deref().map_or(root, Path::new);
    // THE WORKING TREE'S PIN, ALWAYS, `--config-from` INCLUDED (CLOUD-2904).
    // Following the ref's pin there ran `main`'s engine over a branch pinning a
    // dev prerelease, and that engine refused the branch's own pin, so
    // `config-lint:base` was red for the whole dev-pin phase. Owner, 4 Dec:
    // batten "never ignores its pin". The ref is still the policy judged by;
    // only the engine that judges it is the tree's.
    // THE HEAD ALONE: the pin is a top-level key, read off the lines before the
    // first table header (`engine::declared`), and reading the whole ~1 MB
    // authority for it was most of an invocation's prologue (2026-11-16).
    crate::config::read_head(&dir.join(crate::config_model::CONFIG_FILE))
        .ok()
        .map(std::sync::Arc::new)
}

/// The release pin's tag and the path its verified binary is cached at, or
/// `None` where `root`'s authority pins no release (CLOUD-2983).
///
/// Read as `follow_pin` reads it — the authority, then [`pin_text`] — and
/// NEVER FETCHES: the path is where [`pinned_release`] keeps the binary,
/// whether or not a file is there yet. `batten engine path` fills it; a judged
/// step only ever reads it.
///
/// # Errors
///
/// A repository state directory that cannot be named.
pub(crate) fn pinned_path(
    env: &batten_ambient::host::HostEnv,
    root: &Path,
    overrides: &crate::resolve::Overrides,
) -> Result<Option<(String, PathBuf)>> {
    let authority = batten_core::roots::authority_root(root).unwrap_or_else(|_| root.to_path_buf());
    let Some(tag) = pin_text(&authority, overrides)
        .and_then(|text| declared(&text))
        .and_then(|pin| pin.release)
    else {
        return Ok(None);
    };
    let cache = crate::state::repo_state_dir_in(env, &crate::git::state_checkout(env, root))?;
    let path = cached_release(&cache, &tag);
    Ok(Some((tag, path)))
}
