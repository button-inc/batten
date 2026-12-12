//! Test scratch space outside the tree, owned in one place and reaped by
//! liveness.
//!
//! # The defect this closes, measured rather than argued
//!
//! 269 leaked `batten-*` directories in `/tmp` after two suite runs, and the
//! count only ever grows. The cause is one line repeated across ~76 call sites:
//!
//! ```text
//! std::env::temp_dir().join(format!("batten-branch-receipt-{pid}-{name}"))
//! ```
//!
//! **The pid is in the NAME.** `cargo nextest` runs every case in its own
//! process, so each case in each run mints a directory whose name no successor
//! will ever compute again — and the `remove_dir_all` those sites open with is
//! therefore a wipe of a path that was already empty. Nothing removes it.
//!
//! The sites that leave the pid OUT do not leak, which is what makes this the
//! cause rather than a correlate: `batten-startup-{name}` and
//! `batten-doctor-tests/{name}` are a fixed working set of 12 and 2, because a
//! stable path means the next run's `remove_dir_all` collects the last run's.
//!
//! # Why the pid stays, and moves one level up
//!
//! Two concurrent runs covering one binary DO collide on a stable path, which is
//! what the pid was defending against. So it is kept and made a path SEGMENT
//! rather than part of a leaf name:
//!
//! ```text
//! /tmp/batten-scratch/<pid>/<name>
//! ```
//!
//! That is the whole fix. A segment is something a reaper can decide about — it
//! parses as a pid or it does not — where a pid spliced into `batten-<x>-<pid>-<y>`
//! can only be recovered by guessing at 76 different name shapes, which is the
//! second-authority class `[[pattern]]` exists to make unwritable.
//!
//! It also matches the discipline this repository already chose one directory
//! over. `tests/it/common`'s `in_lane` adds the pid only under
//! `BATTEN_TEST_SCRATCH_LANE`, because CLOUD-1252 measured that a per-run path on
//! every scratch moved the journal's fingerprint ordering and silently switched
//! off an emission budget. Nothing here reaches the journal — these are fixtures
//! outside the tree — so the pid may ride every path, and the reaper is what pays
//! for it.
//!
//! # Crash-only, because that is the only state this container is ever in
//!
//! A run here is killed constantly: a lap stops, a container is reclaimed, an
//! operator interrupts. Cleanup on the happy path is therefore not a mechanism,
//! and a `Drop` would be tidiness rather than the answer. This reaps on
//! **acquire** — a caller asking for scratch first sweeps every sibling whose pid
//! is gone. Recovery is the only path, which is the reasoning
//! [`crate::task::singleton_acquire`] already uses to reclaim a lock from a dead
//! holder.
//!
//! **Liveness, never age.** An mtime bound would reap a long-running suite's own
//! corpora out from under it, which is the direction that breaks a passing run.
//! A pid that does not exist cannot be using anything.

use std::path::{Path, PathBuf};

/// The one directory every out-of-tree scratch lives under.
///
/// A single parent rather than 39 prefixes loose in `/tmp`, so the reaper has one
/// place to look and an operator has one path to delete.
const SCRATCH_ROOT: &str = "batten-scratch";

/// This process's scratch root, with dead processes' subtrees reaped first.
///
/// Test-support rather than product surface, and `#[doc(hidden)]` says so. It is
/// `pub` because the leaking call sites live in three scopes that cannot share a
/// `#[cfg(test)]` helper: this crate's own unit tests, the `it` integration
/// binary, and the standalone `tests/*.rs` binaries.
#[doc(hidden)]
#[must_use]
pub fn root() -> PathBuf {
    root_in(&std::env::temp_dir().join(SCRATCH_ROOT))
}

/// [`root`] over a parent the caller names — all of what `root` does once the
/// shared parent is chosen.
///
/// **Split out so the reap-on-acquire wiring has a witness** (CLOUD-2496). The
/// case that asserts it cannot seed its corpse under the shared parent:
/// `i32::MAX` is the one name every concurrent process can prove dead, so a
/// sibling reaps it mid-seed. Given a parent of its own the case asserts both
/// the collection and the returned path, and deleting the reap below reddens
/// it — which calling `reap_the_dead` from the case directly did not.
///
/// THIS PROCESS'S OWN ROOT IS MADE BEFORE THE REAP (CLOUD-2904), so the reap
/// always reads at least one pid and asks whether it lives. Made after, whether
/// the probe ran was whether some other process had left a root behind, and a
/// case's executed functions moved with what else had run on the host.
fn root_in(parent: &Path) -> PathBuf {
    let (own, claimed) = acquire(parent);
    // THE DELETE IS OFF EVERY CASE'S CLOCK (CLOUD-3129): another run's dead
    // tree — 1,166 entries, measured — was removed inside whichever case
    // touched scratch first, which then missed the trophy budget for work it
    // never did. The tree is claimed by a rename on the path and removed by a
    // thread the case never waits on.
    if !claimed.is_empty() {
        let _ = std::thread::Builder::new()
            .name(String::from("scratch-reaper"))
            .spawn(move || collect(&claimed));
    }
    own
}

/// Where a reaper moves the trees it claims, out of every process's
/// namespace: `<parent>/.reaping/<reaper pid>-<dead pid>`.
const REAPING: &str = ".reaping";

/// This process's root under `parent`, and the dead trees it claimed for
/// removal — renamed into [`REAPING`], never deleted here, and claimed at most
/// once per parent per process (CLOUD-3129).
///
/// A claimed tree whose reaper also died (its thread never finished) is
/// adopted the same way, so nothing is left for good.
fn acquire(parent: &Path) -> (PathBuf, Vec<PathBuf>) {
    static CLAIMED: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
    let me = std::process::id();
    let own = parent.join(me.to_string());
    let _ = std::fs::create_dir_all(&own);
    {
        let Ok(mut seen) = CLAIMED.lock() else {
            return (own, Vec::new());
        };
        if seen.iter().any(|done| done == parent) {
            return (own, Vec::new());
        }
        seen.push(parent.to_path_buf());
    }
    let reaping = parent.join(REAPING);
    let mut claimed = Vec::new();
    let mut claim = |from: &Path, dead: &str| {
        let _ = std::fs::create_dir_all(&reaping);
        let to = reaping.join(format!("{me}-{dead}"));
        if std::fs::rename(from, &to).is_ok() {
            claimed.push(to);
        }
    };
    for entry in std::fs::read_dir(parent).into_iter().flatten().flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if let Ok(pid) = name.parse::<i32>()
            && !pid_is_live(pid)
        {
            claim(&entry.path(), &name);
        }
    }
    for entry in std::fs::read_dir(&reaping).into_iter().flatten().flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Some((reaper, dead)) = name.split_once('-') else {
            continue;
        };
        if reaper.parse::<i32>().is_ok_and(|pid| !pid_is_live(pid)) {
            claim(&entry.path(), dead);
        }
    }
    (own, claimed)
}

/// Remove trees [`acquire`] claimed; best effort, as the reap always was.
fn collect(claimed: &[PathBuf]) {
    for tree in claimed {
        let _ = std::fs::remove_dir_all(tree);
    }
}

/// An EMPTY scratch directory named `name`, under this process's root.
///
/// The wipe is kept because callers relied on it: every site this replaces opened
/// with `remove_dir_all`, and a case that finds a previous case's bytes is a
/// different test from the one that was written.
#[doc(hidden)]
#[must_use]
pub fn scratch(name: &str) -> PathBuf {
    let dir = root().join(name);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Remove every subtree whose owning process is gone.
///
/// Best effort in every direction, and each arm is the could-not-look side on
/// purpose: an unreadable root reaps nothing rather than guessing, a name that is
/// not a pid is left alone rather than parsed loosely, and a directory that will
/// not remove is left for the next caller. This deletes what it can prove is
/// dead and nothing else.
fn reap_the_dead(root: &Path) -> (usize, u64) {
    let Ok(listing) = std::fs::read_dir(root) else {
        return (0, 0);
    };
    let mut reaped = (0, 0);
    for entry in listing.flatten() {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Ok(pid) = name.parse::<i32>() else {
            continue;
        };
        if !pid_is_live(pid) {
            let bytes = bytes_under(&entry.path());
            if std::fs::remove_dir_all(entry.path()).is_ok() {
                reaped = (reaped.0 + 1, reaped.1 + bytes);
            }
        }
    }
    // A CLAIMED TREE WHOSE REAPER DIED (CLOUD-3129): [`acquire`] renamed it
    // here and its thread never finished, so the collector frees it too.
    for entry in std::fs::read_dir(root.join(REAPING))
        .into_iter()
        .flatten()
        .flatten()
    {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let reaper_dead = name
            .split_once('-')
            .and_then(|(reaper, _)| reaper.parse::<i32>().ok())
            .is_some_and(|pid| !pid_is_live(pid));
        if reaper_dead {
            let bytes = bytes_under(&entry.path());
            if std::fs::remove_dir_all(entry.path()).is_ok() {
                reaped = (reaped.0 + 1, reaped.1 + bytes);
            }
        }
    }
    reaped
}

/// Every dead process's subtree under the shared scratch parent, removed:
/// how many, and the bytes they held.
///
/// FOR A DISK COLLECTOR (9 Dec): the reap otherwise runs only when some
/// process next ACQUIRES scratch, so a stopped suite's roots stand until the
/// next test does — 46 of them, 17 GB, stopped a lap at its disk floor with
/// its collector "unable to free more" (#1276). Proven dead by pid, as above.
#[must_use]
pub fn reap_dead_roots() -> (usize, u64) {
    reap_dead_roots_in(&std::env::temp_dir())
}

/// [`reap_dead_roots`] under `temp` standing in for the process's temp
/// directory, so a collector case reaps only its own directory, never the
/// roots of sibling tests that have just exited.
#[must_use]
pub fn reap_dead_roots_in(temp: &Path) -> (usize, u64) {
    reap_the_dead(&temp.join(SCRATCH_ROOT))
}

/// The bytes the files under `dir` hold, links not followed; what cannot be
/// read counts nothing.
fn bytes_under(dir: &Path) -> u64 {
    let mut total = 0;
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(&next).into_iter().flatten().flatten() {
            let Ok(meta) = entry.path().symlink_metadata() else {
                continue;
            };
            if meta.is_dir() {
                pending.push(entry.path());
            } else {
                total += meta.len();
            }
        }
    }
    total
}

/// Is a process with this pid running?
///
/// `kill(pid, 0)`: **EPERM means it exists** and this uid may not signal it,
/// which is LIFE — reading it as death is what would delete a live sibling's
/// corpora mid-run. Only ESRCH is death. The same asymmetry
/// [`crate::task`]'s own probe argues for, and for the same reason.
///
/// Off unix there is no `kill -0` in this closure at all — `rustix` is declared
/// under `[target.'cfg(unix)'.dependencies]` — so nothing is reaped. That is the
/// could-not-look direction, which never deletes a live run's scratch. Only the
/// probe is under `cfg` (CLOUD-2509).
fn pid_is_live(pid: i32) -> bool {
    #[cfg(unix)]
    {
        let Some(target) = rustix::process::Pid::from_raw(pid) else {
            return true;
        };
        !matches!(
            rustix::process::test_kill_process(target),
            Err(rustix::io::Errno::SRCH)
        )
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        true
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    /// A DEAD ROOT IS REAPED WITH ITS BYTES COUNTED, and a live one stands.
    ///
    /// Fails by: the reap not returning what it removed, so a disk collector
    /// reads a 17 GB reap as nothing freed.
    #[cfg(unix)]
    #[test]
    fn a_dead_root_is_reaped_with_its_bytes_and_a_live_one_stands() {
        let parent =
            std::env::temp_dir().join(format!("batten-scratch-reap-bytes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&parent);
        let dead = parent.join(i32::MAX.to_string()).join("deep");
        std::fs::create_dir_all(&dead).unwrap();
        std::fs::write(dead.join("f"), b"abc").unwrap();
        let live = parent.join(std::process::id().to_string());
        std::fs::create_dir_all(&live).unwrap();
        assert_eq!(reap_the_dead(&parent), (1, 3));
        assert!(live.exists(), "this process's own root stands");
        let _ = std::fs::remove_dir_all(&parent);
    }

    /// The whole point, asserted over the mechanism rather than over a name: a
    /// subtree owned by a pid that cannot exist is collected, and this process's
    /// own is not.
    ///
    /// **A CORPSE IS UNREACHABLE OFF UNIX, AND BOTH ARMS ARE ASSERTED**
    /// (CLOUD-1148). `pid_is_live` is two functions, not one: `rustix` is
    /// declared under `[target.'cfg(unix)'.dependencies]`, so off unix there is
    /// no `kill -0` in this closure at all and the module abstains by
    /// construction — which is the safe direction, since a platform that cannot
    /// tell life from death must not delete a live run's corpora. This case
    /// asserted collection unconditionally and so demanded, on Windows,
    /// behaviour the module deliberately does not have; the `windows` job found
    /// it while every other leg was green.
    ///
    /// `cfg!` RATHER THAN AN ATTRIBUTE, for the reason
    /// `crates/batten/tests/it/task_registry.rs` records beside the same
    /// asymmetry: it keeps BOTH arms compiled on every target, so `cross-check`
    /// type-checks the off-unix branch instead of skipping over it unparsed.
    /// A `#[cfg(unix)]` over the whole case — which this fix first used — leaves
    /// the Windows contract unstated and one arm never compiled locally, which is
    /// how the class stayed invisible.
    ///
    /// The second assertion is the one both arms share: whatever the platform
    /// decides about corpses, this process's own scratch survives its own reap,
    /// so neither arm can pass by reaping everything.
    ///
    /// **THE CORPSE IS SEEDED UNDER A PARENT THIS PROCESS OWNS** (CLOUD-2496).
    /// It was seeded under the shared root, where `i32::MAX` is by construction
    /// the one name every concurrent process can prove dead — so a sibling
    /// starting between this case's `mkdir <root>/2147483647` and its
    /// `mkdir .../left-behind` reaped the parent and the second call answered
    /// `ENOENT`. Measured on `#1196` head `33a3ed00`, where `create_dir_all`
    /// panicked with `NotFound` — a thing it can only report when something
    /// removed a component underneath it. A retry or a different sentinel pid
    /// would keep the case in the shared root and keep the race; [`scratch`] is
    /// keyed by this live pid, so nothing else reaps inside it, and the reaper
    /// is then asked about a corpus only this case can reach — which is also
    /// what lets the live arm be a pid rather than a file.
    ///
    /// It goes through [`root_in`] rather than calling [`reap_the_dead`]
    /// itself, so the reap-on-acquire wiring still has a witness: asking the
    /// reaper directly would leave `root` free to stop calling it with this
    /// case green.
    ///
    /// Fails by: dropping the `pid_is_live` guard in [`reap_the_dead`], which
    /// takes the live directory with it, or dropping the reap from
    /// [`root_in`], which leaves the corpse.
    #[test]
    fn a_dead_processes_scratch_is_collected_and_a_live_ones_is_not() {
        let parent = scratch("reaper-corpus");

        // A pid nothing can own. `i32::MAX` is above every `pid_max` this runs
        // on, so the probe answers ESRCH rather than depending on a pid that
        // happens to be free right now.
        let dead = parent.join(i32::MAX.to_string());
        std::fs::create_dir_all(dead.join("left-behind")).expect("seed the dead subtree");
        let mine = parent.join(std::process::id().to_string());
        std::fs::create_dir_all(&mine).expect("seed the live subtree");
        std::fs::write(mine.join("corpus"), "bytes").expect("seed the live corpus");

        assert_eq!(
            root_in(&parent),
            mine,
            "the root is this process's subtree of the parent it reaps"
        );

        if cfg!(unix) {
            assert!(
                !dead.exists(),
                "a subtree whose pid is gone must be collected"
            );
        } else {
            assert!(
                dead.exists(),
                "with no liveness probe the reaper must abstain, never guess"
            );
        }
        assert!(
            mine.join("corpus").exists(),
            "this process's own scratch must survive its own reap"
        );
    }

    /// A CASE NEVER PAYS FOR ANOTHER RUN'S LEFTOVERS (CLOUD-3129). A dead
    /// pid's tree of 1,000 entries is claimed on the acquire path by one
    /// rename, out of the scratch namespace, with every entry still there: no
    /// deletion ran on the path. A second acquire in the same process claims
    /// nothing. [`collect`], the off-path half, then removes it.
    ///
    /// Fails by: the acquire path deleting the tree inline (the claimed tree is
    /// empty or gone), reaping on every acquire, or leaving the corpse in the
    /// namespace.
    #[test]
    fn scratch_acquire_does_no_reaping_work_on_its_path() {
        if !cfg!(unix) {
            return;
        }
        // A FRESH DIRECTORY, NEVER WIPED: `scratch()` would `remove_dir_all`
        // the last run's claimed thousand on this path. This one sits under
        // this process's root, which a later process reaps off its own path.
        let parent = root().join(format!(
            "reaper-thousand-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_nanos())
        ));
        let dead = parent.join(i32::MAX.to_string());
        std::fs::create_dir_all(&dead).expect("the dead tree");
        // One file, 1,000 links to it: one syscall per entry, so seeding the
        // corpse stays inside the case's own budget.
        let seed = parent.join("seed");
        std::fs::write(&seed, "").expect("the seed file");
        for n in 0..1_000 {
            std::fs::hard_link(&seed, dead.join(n.to_string())).expect("a leftover entry");
        }
        let (own, claimed) = acquire(&parent);
        assert_eq!(own, parent.join(std::process::id().to_string()));
        assert!(!dead.exists(), "the corpse leaves the namespace");
        assert_eq!(claimed.len(), 1, "{claimed:?}");
        // Every entry is a link to the seed, so its link count is the tree's
        // entry count plus one: one `stat` instead of reading a thousand back.
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            assert_eq!(
                std::fs::metadata(&seed).expect("the seed").nlink(),
                1_001,
                "nothing was deleted on the acquire path"
            );
        }
        assert!(acquire(&parent).1.is_empty(), "claimed once per process");
    }

    /// The off-path half: [`collect`] removes what [`acquire`] claimed.
    ///
    /// Fails by: a claimed tree left on disk for good.
    #[test]
    fn scratch_collect_removes_a_claimed_tree() {
        let claimed = scratch("reaper-collect").join("claimed");
        std::fs::create_dir_all(claimed.join("inner")).expect("a claimed tree");
        collect(std::slice::from_ref(&claimed));
        assert!(!claimed.exists());
    }

    /// [`root`]'s own half of the split: WHICH parent every caller shares.
    /// [`root_in`] is asserted over a parent the case owns, which says nothing
    /// about the one the product picks — so without this a `root` returning any
    /// path at all passes.
    ///
    /// Asserted as a path rather than by seeding a corpse under the shared
    /// parent, because that is the race `root_in` exists to keep out of the
    /// case above.
    ///
    /// Fails by: returning anything but this process's subtree of
    /// `<temp>/batten-scratch` — a different parent, or the parent itself.
    #[test]
    fn root_is_this_processs_subtree_of_the_one_shared_parent() {
        assert_eq!(
            root(),
            std::env::temp_dir()
                .join(SCRATCH_ROOT)
                .join(std::process::id().to_string()),
            "every caller shares one parent and owns one subtree of it"
        );
    }

    /// A name that is not a pid is not a corpse. Deleting one would make this
    /// reaper a `rm -rf` over whatever else ends up under the root.
    ///
    /// Fails by: replacing the `parse::<i32>()` guard with an unconditional
    /// remove.
    #[test]
    fn a_subtree_that_is_not_a_pid_is_left_alone() {
        let root = std::env::temp_dir().join(SCRATCH_ROOT);
        let stray = root.join("not-a-pid");
        std::fs::create_dir_all(&stray).expect("seed a stray");

        reap_the_dead(&root);

        assert!(stray.exists(), "a name that is not a pid is not decidable");
        let _ = std::fs::remove_dir_all(&stray);
    }

    /// COULD NOT LOOK IS NOT AN EMPTY ANSWER. An unreadable root reaps nothing
    /// and says nothing, rather than reporting a clean sweep it never performed.
    ///
    /// Fails by: `expect`ing the `read_dir`, which panics instead of abstaining.
    #[test]
    fn an_unreadable_root_reaps_nothing() {
        reap_the_dead(&std::env::temp_dir().join("batten-scratch-absent-entirely"));
    }

    /// Fails by: a scratch directory that is not this process's own, empty, or
    /// there at all.
    #[test]
    fn a_scratch_is_an_empty_directory_under_this_processes_root() {
        let dir = scratch("emptied");
        std::fs::write(dir.join("stale"), "bytes").expect("seed");
        let again = scratch("emptied");
        assert_eq!(again, root().join("emptied"));
        assert!(again.is_dir());
        assert_eq!(std::fs::read_dir(&again).expect("listable").count(), 0);
    }

    /// Fails by: this process read as dead, which is what would reap a live
    /// run's corpora. Both arms answer life for a pid that is running.
    #[test]
    fn a_running_process_is_live() {
        let pid = i32::try_from(std::process::id()).expect("a pid fits i32");
        assert!(pid_is_live(pid));
    }
}
