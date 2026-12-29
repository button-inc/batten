//! The shared target's build lease (CLOUD-2907): the lap worktree and the main
//! checkout build into one `target/`, one at a time.
//!
//! CARGO'S LOCK COVERS ONE INVOCATION, AND THE TWO SIDES SHARE UNITS. A
//! workspace crate's unit hash does not depend on the worktree's path, so the
//! lap's frozen `batten_fsio` and the checkout's edited one are one unit
//! directory; and cargo judges a unit fresh by timestamps, so a side whose
//! sources are older than the other side's last build reads that build as its
//! own. Measured 16 Dec: `batten-fsio-3b50a339aa3987db` in both trees.
//!
//! So the lease does two things. It SERIALISES: a side builds only while the
//! other side's holder has exited. And on a HANDOVER from one side to the other
//! it deletes the workspace crates' fingerprints, so cargo rebuilds those few
//! units from the taking side's sources; registry units are untouched and stay
//! shared. A batten entry point (a lap stage, `step run`) takes the lease before
//! cargo plans, so it waits its turn and the rebuild is silent. A raw `cargo`
//! reaches it only at `batten rustc`, after cargo planned and took its own lock,
//! so it never waits ([`attempt`]): that build fails, asking for a rerun.

use crate::fsio::files::FilesAt as _;
use std::path::{Path, PathBuf};

/// The lease record's file, in the target root.
const RECORD: &str = ".batten-build-lease";

/// Which side of the shared target a build is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// A lap stage: [`crate::lap_tree::TREE_VAR`] is set.
    Lap,
    /// Anything else: the main checkout.
    Checkout,
}

impl Side {
    /// The run's side, read from the environment it states (CLOUD-2904 AU30).
    #[must_use]
    pub fn current(env: &batten_ambient::host::HostEnv) -> Self {
        if env.var(crate::lap_tree::TREE_VAR).is_some() {
            Self::Lap
        } else {
            Self::Checkout
        }
    }

    const fn token(self) -> &'static str {
        match self {
            Self::Lap => "lap",
            Self::Checkout => "checkout",
        }
    }
}

/// What taking the lease did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taken {
    /// This process holds it now: nobody did, or this side's holder had exited.
    Kept,
    /// A live holder of this side has it, and keeps it: this caller only
    /// builds under it, and must not release it.
    Joined,
    /// The other side built last: its workspace fingerprints are gone.
    HandedOver,
}

/// The target root `from` sits in: the nearest ancestor carrying cargo's
/// `CACHEDIR.TAG`.
#[must_use]
pub fn target_root(from: &Path) -> Option<PathBuf> {
    from.ancestors()
        .find(|dir| dir.join("CACHEDIR.TAG").is_file())
        .map(Path::to_path_buf)
}

/// What one look at the lease found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub enum Attempt {
    /// The lease was free to take, or this side's already.
    Taken(Taken),
    /// The other side's live process holds it.
    Busy(u32),
}

/// Take the lease on `target` for `side`, held by process `pid`.
///
/// Waits, on the holder's exit and never a clock, while the other side's
/// holder is alive. Keeps a live holder of the same side in place, so a stage's
/// own `cargo` calls do not hand the record to a cargo that exits between them.
///
/// Only for a caller holding no cargo lock: see [`attempt`].
///
/// # Errors
///
/// The record's lock or file cannot be read or written.
pub fn take(
    files: &dyn crate::fsio::files::Files,
    target: &Path,
    side: Side,
    pid: u32,
) -> std::io::Result<Taken> {
    loop {
        match attempt(files, target, side, pid)? {
            Attempt::Taken(taken) => return Ok(taken),
            Attempt::Busy(owner) => wait_for(owner),
        }
    }
}

/// [`take`] without the wait, for a compile cargo started.
///
/// That cargo holds the target's own lock, and the lease holder's next cargo
/// waits on it: a wait here for the holder's exit is a deadlock (28 Dec: a lap
/// and a test build stood 45 minutes, until the build was stopped).
///
/// # Errors
///
/// The record's lock or file cannot be read or written.
pub fn attempt(
    files: &dyn crate::fsio::files::Files,
    target: &Path,
    side: Side,
    pid: u32,
) -> std::io::Result<Attempt> {
    let lock = target.join(format!("{RECORD}.lock"));
    let file = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock)?;
    let batten_ambient::lock_wait::Taken::Held(_held) = batten_ambient::lock_wait::acquire(
        file,
        &lock,
        batten_ambient::lock_wait::Mode::Exclusive,
        None,
    )?
    else {
        return Err(std::io::Error::other(
            "the build lease's lock was not taken",
        ));
    };
    match read(files, target) {
        Some((holder, owner)) if holder != side && crate::collect::process_alive(owner) => {
            Ok(Attempt::Busy(owner))
        }
        Some((holder, _)) if holder != side => {
            let packages = workspace_packages(files, &owner_of(files, target));
            invalidate(files, target, &packages);
            // A TARGET INSIDE THIS ONE CHANGES HANDS WITH IT (CLOUD-2904): a
            // tool that builds in a directory of its own (`trybuild`, a named
            // triple) runs under the holder of the outer lease, and asking it
            // to run again would fail the gate that started it.
            for nested in nested_targets(files, target) {
                let live = read(files, &nested).is_some_and(|(held, owner)| {
                    held != side && crate::collect::process_alive(owner)
                });
                if !live {
                    invalidate(files, &nested, &packages);
                    write(files, &nested, side, 0)?;
                }
            }
            write(files, target, side, pid)?;
            Ok(Attempt::Taken(Taken::HandedOver))
        }
        Some((_, owner)) if owner != pid && crate::collect::process_alive(owner) => {
            Ok(Attempt::Taken(Taken::Joined))
        }
        _ => {
            write(files, target, side, pid)?;
            Ok(Attempt::Taken(Taken::Kept))
        }
    }
}

/// End `side`'s hold: the record keeps the side, so the next taker from the
/// other side still hands over, and names no live holder.
///
/// # Errors
///
/// The record cannot be written.
pub fn release(
    files: &dyn crate::fsio::files::Files,
    target: &Path,
    side: Side,
) -> std::io::Result<()> {
    write(files, target, side, 0)
}

/// When the live hold on `target` began, or `None` where nobody holds it: the
/// collector's live window (CLOUD-2907), so a unit the holder's stage built and
/// will read again is never taken between two of its cargo calls.
#[must_use]
pub fn held_since(
    files: &dyn crate::fsio::files::Files,
    target: &Path,
) -> Option<std::time::SystemTime> {
    let (_, pid) = read(files, target).filter(|(_, pid)| *pid != 0)?;
    crate::collect::process_alive(pid)
        .then(|| files.modified(&target.join(RECORD)))
        .flatten()
}

/// Block until `pid` exits.
fn wait_for(pid: u32) {
    if let Some(exit) = batten_ambient::exit::of(pid) {
        let _ = exit.wait();
    }
}

fn read(files: &dyn crate::fsio::files::Files, target: &Path) -> Option<(Side, u32)> {
    let text = files.source_text_at(target.join(RECORD)).ok()?;
    let (side, pid) = text.trim().split_once(' ')?;
    let side = match side {
        "lap" => Side::Lap,
        "checkout" => Side::Checkout,
        _ => return None,
    };
    Some((side, pid.parse().ok()?))
}

fn write(
    files: &dyn crate::fsio::files::Files,
    target: &Path,
    side: Side,
    pid: u32,
) -> std::io::Result<()> {
    files.replace_at(target.join(RECORD), format!("{} {pid}\n", side.token()))
}

/// The checkout `target` belongs to: the directory holding the outermost
/// target around it, since a nested target's own parent holds no crates.
fn owner_of(files: &dyn crate::fsio::files::Files, target: &Path) -> PathBuf {
    target
        .ancestors()
        .filter(|dir| files.is_file(&dir.join("CACHEDIR.TAG")))
        .last()
        .unwrap_or(target)
        .parent()
        .map_or_else(PathBuf::new, Path::to_path_buf)
}

/// The directories directly under `dir`; none where it cannot be read.
fn directories(files: &dyn crate::fsio::files::Files, dir: &Path) -> Vec<PathBuf> {
    files
        .read_dir_at(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| files.is_dir(path))
        .collect()
}

/// Whether `dir` holds a profile's units.
fn is_profile(files: &dyn crate::fsio::files::Files, dir: &Path) -> bool {
    files.is_dir(&dir.join(".fingerprint")) || files.is_dir(&dir.join("build"))
}

/// The targets inside `target` that carry a lease of their own, to the three
/// levels `tests/trybuild/<triple>` takes; a profile's units are not searched.
fn nested_targets(files: &dyn crate::fsio::files::Files, target: &Path) -> Vec<PathBuf> {
    let mut level = vec![target.to_path_buf()];
    let mut found = Vec::new();
    for _ in 0..3 {
        level = level
            .iter()
            .flat_map(|dir| directories(files, dir))
            .filter(|dir| !is_profile(files, dir))
            .collect();
        found.extend(
            level
                .iter()
                .filter(|dir| files.is_file(&dir.join(RECORD)))
                .cloned(),
        );
    }
    found
}

/// Every one of `packages`' fingerprints under `target`, in every profile and
/// triple, in both of cargo's layouts: the units the two sides alias.
fn invalidate(files: &dyn crate::fsio::files::Files, target: &Path, packages: &[String]) {
    for profile in profiles(files, target) {
        for (package, _, fingerprint) in
            crate::prune::fingerprint_dirs(&profile.join(".fingerprint"))
        {
            if packages.contains(&package) {
                drop(files.remove_dir_all_at(fingerprint));
            }
        }
    }
}

/// Every directory under `target`, to two levels, that holds a profile's
/// units: `debug`, `release`, `<triple>/debug`.
fn profiles(files: &dyn crate::fsio::files::Files, target: &Path) -> Vec<PathBuf> {
    directories(files, target)
        .into_iter()
        .flat_map(|dir| std::iter::once(dir.clone()).chain(directories(files, &dir)))
        .filter(|dir| is_profile(files, dir))
        .collect()
}

/// The package names of `owner`'s path-sourced crates: each `crates/*` and
/// `vendor/*` manifest's `[package] name`, read from its head.
fn workspace_packages(files: &dyn crate::fsio::files::Files, owner: &Path) -> Vec<String> {
    ["crates", "vendor"]
        .iter()
        .flat_map(|dir| {
            files
                .read_dir_at(owner.join(dir))
                .into_iter()
                .flatten()
                .flatten()
        })
        .filter_map(|entry| {
            let head = files.source_text_at(entry.path().join("Cargo.toml")).ok()?;
            package_name(&head)
        })
        .collect()
}

/// `[package] name` from a manifest's head: the first `name` key after the
/// `[package]` header and before the next table.
fn package_name(head: &str) -> Option<String> {
    let mut lines = head.lines().map(str::trim);
    lines.find(|line| *line == "[package]")?;
    lines
        .take_while(|line| !line.starts_with('['))
        .find_map(|line| {
            let (key, value) = line.split_once('=')?;
            (key.trim() == "name").then(|| value.trim().trim_matches('"').to_owned())
        })
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a test's setup panics on failure")]
mod tests {
    use super::*;

    /// A run's side is the RUN'S (CLOUD-2904 AU30): a lap tree stated only on
    /// the run's environment is the lap side, and a run that unsets it is the
    /// checkout whatever the host holds.
    /// Fails by: the side read from the process's environment.
    #[test]
    fn a_runs_side_is_read_from_its_own_environment() {
        let lap = batten_ambient::host::HostEnv::default()
            .set(crate::lap_tree::TREE_VAR, "/au30/lap-tree");
        assert_eq!(Side::current(&lap), Side::Lap);
        let checkout = batten_ambient::host::HostEnv::default().unset(crate::lap_tree::TREE_VAR);
        assert_eq!(Side::current(&checkout), Side::Checkout);
    }

    fn target(case: &str) -> PathBuf {
        let owner = crate::scratch::scratch(&format!("build-lease-{case}"));
        let crate_dir = owner.join("crates/fsio");
        std::fs::create_dir_all(&crate_dir).expect("crate dir");
        std::fs::write(
            crate_dir.join("Cargo.toml"),
            "[package]\nname = \"batten-fsio\"\nversion = \"0.1.0\"\n",
        )
        .expect("manifest");
        let target = owner.join("target");
        for unit in ["batten-fsio-3b50a339aa3987db", "serde-1111111111111111"] {
            std::fs::create_dir_all(target.join("debug/.fingerprint").join(unit)).expect("unit");
        }
        std::fs::write(target.join("CACHEDIR.TAG"), "").expect("tag");
        target
    }

    /// Fails by: a handover that leaves a workspace unit's fingerprint, takes
    /// a registry unit's, or a same-side take reading as a handover.
    #[test]
    fn a_handover_drops_only_the_workspace_fingerprints() {
        let target = target("handover");
        let fingerprints = target.join("debug/.fingerprint");
        let me = std::process::id();
        assert_eq!(
            take(&batten_fsio::disk::Disk, &target, Side::Lap, me).expect("take"),
            Taken::Kept
        );
        assert_eq!(
            take(&batten_fsio::disk::Disk, &target, Side::Lap, 0).expect("join"),
            Taken::Joined
        );
        assert!(fingerprints.join("batten-fsio-3b50a339aa3987db").exists());
        release(&batten_fsio::disk::Disk, &target, Side::Lap).expect("release");
        assert_eq!(
            take(&batten_fsio::disk::Disk, &target, Side::Checkout, 0).expect("hand over"),
            Taken::HandedOver
        );
        assert!(!fingerprints.join("batten-fsio-3b50a339aa3987db").exists());
        assert!(fingerprints.join("serde-1111111111111111").exists());
        assert_eq!(target_root(&fingerprints), Some(target));
    }

    /// Fails by: a handover that leaves a nested target with the side that
    /// built it last, so the first compile there is refused and the gate that
    /// started it is red (29 Dec: `trybuild` in the lap's `tree-gates` step),
    /// that keeps the nested target's stale workspace unit, or that takes the
    /// lease from a live holder.
    #[test]
    fn a_handover_reaches_the_targets_inside_the_target() {
        let target = target("nested");
        let me = std::process::id();
        let nested = target.join("tests/trybuild/x86_64-unknown-linux-gnu");
        let unit = nested.join("debug/.fingerprint/batten-fsio-3b50a339aa3987db");
        std::fs::create_dir_all(&unit).expect("nested unit");
        std::fs::write(nested.join("CACHEDIR.TAG"), "").expect("nested tag");
        let held = target.join("x86_64-pc-windows-gnu");
        std::fs::create_dir_all(held.join("debug/build")).expect("held target");
        std::fs::write(held.join("CACHEDIR.TAG"), "").expect("held tag");

        assert_eq!(
            take(&batten_fsio::disk::Disk, &target, Side::Checkout, 0).expect("take"),
            Taken::Kept
        );
        assert_eq!(
            take(&batten_fsio::disk::Disk, &nested, Side::Checkout, 0).expect("nested"),
            Taken::Kept
        );
        assert_eq!(
            take(&batten_fsio::disk::Disk, &held, Side::Checkout, me).expect("held"),
            Taken::Kept
        );

        assert_eq!(
            take(&batten_fsio::disk::Disk, &target, Side::Lap, me).expect("hand over"),
            Taken::HandedOver
        );
        assert!(!unit.exists(), "the nested stale unit is gone");
        assert_eq!(
            attempt(&batten_fsio::disk::Disk, &nested, Side::Lap, me).expect("nested compile"),
            Attempt::Taken(Taken::Kept),
            "the nested build goes on"
        );
        assert_eq!(
            read(&batten_fsio::disk::Disk, &held),
            Some((Side::Checkout, me)),
            "a live holder keeps"
        );
    }

    /// Fails by: an attempt that waits for the other side's live holder, takes
    /// the lease from it, or drops a unit it is building.
    #[test]
    fn an_attempt_on_a_lease_the_other_side_holds_is_busy_and_changes_nothing() {
        let target = target("busy");
        let me = std::process::id();
        assert_eq!(
            take(&batten_fsio::disk::Disk, &target, Side::Lap, me).expect("take"),
            Taken::Kept
        );
        assert_eq!(
            attempt(&batten_fsio::disk::Disk, &target, Side::Checkout, 0).expect("look"),
            Attempt::Busy(me)
        );
        assert_eq!(
            read(&batten_fsio::disk::Disk, &target),
            Some((Side::Lap, me))
        );
        assert!(
            target
                .join("debug/.fingerprint/batten-fsio-3b50a339aa3987db")
                .exists()
        );
    }
}
