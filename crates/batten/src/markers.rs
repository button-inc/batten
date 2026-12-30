//! Counted suppression markers (CLOUD-36): how many times has policy been
//! waved through, and where?
//!
//! A suppression marker is an in-source comment that switches a rule off for
//! one place — the "this line is exempt" shape every linter eventually grows,
//! spelled differently by each one.
//! Batten's interest in them is not the switching, which belongs to whatever
//! rule they suppress; it is the **count**. A suppression is a policy decision
//! recorded in the tree, and a count that only ever rises is the observable
//! form of a gate quietly being abandoned. So the primitive that lands here
//! answers "how many, and where", and leaves the ratchet to the advisory
//! subsystem that owns dispositions.
//!
//! Load-bearing choices:
//!
//! * **The tokens are config, never crate constants** (non-negotiable rule 1).
//!   A marker's spelling is a property of the repository being gated, not of
//!   Batten, so `crates/batten` contains no marker literal and a grep for one
//!   returns zero hits (verified-by: batten-check — the rule-1 `forbid` rows over `crates/**` in this repository's own `batten.toml`, which run on every gate invocation).
//!   Batten's own markers live in Batten's own
//!   `batten.toml`, as consumer #1.
//! * **Output is a pointer, never the payload** (rule 4): a [`Hit`] carries the
//!   marker id and `path:line`, never the line's bytes. A suppression comment
//!   is exactly the kind of text that quotes the thing being suppressed.
//! * **Identical markers in one file are one identity with a count**, matching
//!   [`crate::identity::count_occurrences`]: [`counts`] is a multiset, so a
//!   file that suppresses the same rule twice reads as two occurrences of one
//!   marker rather than two unrelated findings.
//! * **The tree walk is [`crate::git::tree_files`]**, not a second walker.
//!   Two answers to "what does Batten look at" is the divergence this module
//!   would otherwise introduce.
//!
//! Scanning is inspection-only and byte-stable: for identical config and
//! identical tree bytes it returns the identical, sorted hit list.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use anyhow::Result;
use serde::Serialize;

use crate::config_model::Marker;

/// One occurrence of a marker: the pointer, never the line.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[non_exhaustive]
pub struct Hit {
    /// The repo-relative, `/`-separated path.
    pub path: String,
    /// The 1-based line the marker appears on.
    pub line: usize,
    /// The [`Marker::id`] that matched.
    pub marker: String,
}

/// What an attempted read of a candidate file means.
///
/// `Ok(Some(text))` is text to scan, `Ok(None)` is a file legitimately skipped,
/// and `Err` is a read that failed and must not be reported as zero markers.
///
/// The two `Err` cases are the whole point, and collapsing them is what this
/// module's doc contract forbids in as many words:
///
/// * **Not UTF-8** is a skip. A repository legitimately holds binaries, and a
///   marker is by definition text an author typed, so there is nothing to look
///   for and nothing to complain about.
/// * **Anything else** — a permission denial, an I/O failure, a path that raced
///   away — propagates. Counting zero markers in a file nobody could open is the
///   false-clean answer this module exists not to give.
///
/// A separate function rather than a `match` inside the walk because the
/// classification *is* the thing that was wrong, and inline it could only be
/// tested by producing a genuinely unreadable file — which a suite running as
/// root cannot do, since root ignores the permission bits. As a function taking
/// the `io::Result`, every branch is reachable from a synthesized error
/// (CLOUD-241).
///
/// # Errors
///
/// Returns an internal error (→ exit `3`) when the read failed for any reason
/// other than the bytes not being UTF-8 — an I/O failure is Batten's own
/// failure, not bad input, so it may not claim `1` and never `2`.
fn scannable<T>(read: io::Result<T>, path: &str) -> Result<Option<T>> {
    match read {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == io::ErrorKind::InvalidData => Ok(None),
        Err(err) => {
            Err(anyhow::Error::new(err)
                .context(format!("cannot read {path} for suppression markers")))
        }
    }
}

/// Find every occurrence of every marker under `root`.
///
/// Hits come back sorted by `(path, line, marker)` — the same pointer tuple the
/// rule engine sorts findings by — so identical input yields identical output
/// whatever order the filesystem enumerated in.
///
/// THE TABLE ARRIVES VALIDATED: `config::parse` refuses a malformed or
/// duplicated marker at load (`config_check::markers::validate`, CLOUD-253),
/// which is the one place it is checked. Checking it again here reached the
/// whole config-check module for a refusal no loaded table can reach
/// (CLOUD-2789).
///
/// A file whose bytes are not UTF-8 is skipped rather than refused: a
/// repository legitimately contains binaries, and a marker is by definition
/// text an author typed. A file that cannot be *read* is a different matter and
/// propagates, because silently counting zero markers in a file nobody could
/// open is the false-clean answer this module must not give.
///
/// Each file's bytes are read through `files`, the run's filesystem; the walk
/// that lists them is git's.
///
/// # Errors
///
/// Returns an internal error (→ exit `3`) when the tree cannot be walked or a
/// file cannot be read.
pub fn find(
    env: &batten_ambient::host::HostEnv,
    files: &dyn crate::fsio::files::Files,
    root: &Path,
    markers: &[Marker],
) -> Result<Vec<Hit>> {
    // Cheap when irrelevant (house-style §4): no markers configured means no
    // tree walk at all.
    if markers.is_empty() {
        return Ok(Vec::new());
    }
    let mut hits = Vec::new();
    for path in crate::git::tree_files_in(env, files, root)? {
        let selecting: Vec<&Marker> = markers
            .iter()
            .filter(|marker| marker.selects(&path))
            .collect();
        if selecting.is_empty() {
            continue;
        }
        // STREAMED (S1), HELD PER FILE: a file found not UTF-8 part way is
        // skipped whole, as the whole read skipped it, so its hits so far wait
        // in `found` until the file reads to its end.
        let opened = files
            .open(&root.join(&path))
            .map(crate::fsio::stream::lines_of);
        let Some(lines) = scannable(opened, &path)? else {
            continue;
        };
        let mut found = Vec::new();
        let mut text = true;
        for (index, line) in lines.enumerate() {
            let Some(line) = scannable(line, &path)? else {
                text = false;
                break;
            };
            for marker in &selecting {
                if line.contains(&marker.token) {
                    found.push(Hit {
                        path: path.clone(),
                        line: index + 1,
                        marker: marker.id.clone(),
                    });
                }
            }
        }
        if text {
            hits.extend(found);
        }
    }
    hits.sort();
    Ok(hits)
}

/// Fold hits into the multiset a budget or ratchet reads: one entry per marker
/// id, valued by how many times it occurs.
///
/// Every configured marker appears, including at zero — an absent key and a
/// zero count are different claims, and a consumer comparing against a recorded
/// anchor must be able to tell "none now" from "not measured".
#[must_use]
pub fn counts(markers: &[Marker], hits: &[Hit]) -> BTreeMap<String, u64> {
    let mut counts: BTreeMap<String, u64> = markers
        .iter()
        .map(|marker| (marker.id.clone(), 0))
        .collect();
    for hit in hits {
        *counts.entry(hit.marker.clone()).or_insert(0) += 1;
    }
    counts
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    #[cfg(test)]
    use crate::error::UsageError;
    use crate::fsio::files::FilesAt as _;
    use std::fs;

    fn marker(id: &str, token: &str) -> Marker {
        Marker {
            id: id.to_owned(),
            token: token.to_owned(),
            glob: None,
        }
    }

    #[test]
    fn a_marker_that_cannot_be_counted_is_a_usage_error() {
        for broken in [
            marker("", "x"),
            marker("m", ""),
            Marker {
                id: "m".to_owned(),
                token: "x".to_owned(),
                glob: Some(String::new()),
            },
        ] {
            let err = broken.validate().unwrap_err();
            assert!(
                err.downcast_ref::<UsageError>().is_some(),
                "a malformed marker is bad config, not an internal failure"
            );
        }
    }

    /// A scratch tree in the system temp dir, cleared first so a stray file from
    /// an earlier run cannot decide a verdict.
    ///
    /// `CARGO_TARGET_TMPDIR` is only set for integration targets, and the pid
    /// keys the path so a concurrent run of this suite cannot collide with it.
    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = crate::scratch::scratch(&format!("markers-{name}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create scratch dir");
        dir
    }

    /// THE MARKER SCAN WALKS UNDER THE RUN'S CEILING (26 Dec, CLOUD-2904).
    ///
    /// Fails by: `find` handing the walk the process slot instead of the
    /// environment it is handed. A lap tree's listing is its owner's index, so
    /// an untracked file in the lap is unseen; with the owner fenced off by the
    /// run's ceiling the lap is walked as a plain directory and the file is
    /// found.
    #[test]
    fn the_marker_scan_walks_under_the_runs_ceiling() {
        let open = batten_ambient::host::HostEnv::default().sealed();
        let top = crate::scratch::scratch("markers-ceiling");
        let lap_tree = || -> anyhow::Result<std::path::PathBuf> {
            crate::gitwrite::init_on_main(&top)?;
            fs::write(top.join("seed"), "seed\n")?;
            crate::gitwrite::commit_paths(&top, &["seed".to_owned()], "seed")?;
            let head = crate::git::head_commit(&open, &top)?;
            let common = crate::git::git_dir(&open, &top)?;
            let lap = top.with_extension("lap");
            crate::gitwrite::link_detached(&open, &common, &lap, &head, "batten-lap-0")?;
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
            )?;
            fs::create_dir_all(lap.join("sub").join("deep"))?;
            fs::write(lap.join("sub").join("deep").join("untracked.rs"), "A\n")?;
            Ok(lap)
        };
        let Ok(lap) = lap_tree() else {
            panic!("premise: a lap tree is made");
        };
        let fenced = open.clone().set(
            "GIT_CEILING_DIRECTORIES",
            lap.join("sub").display().to_string(),
        );
        let hits_under = |env: &batten_ambient::host::HostEnv| {
            find(
                env,
                &crate::fsio::disk::Disk,
                &lap.join("sub").join("deep"),
                &[marker("m", "A")],
            )
            .expect("scan")
            .len()
        };
        assert_eq!(
            hits_under(&open),
            0,
            "the premise: an unfenced run lists the owner's index"
        );
        assert_eq!(
            hits_under(&fenced),
            1,
            "the run's own ceiling leaves the lap walked as a directory"
        );
    }

    #[test]
    fn bytes_that_are_not_utf8_are_skipped_not_refused() {
        let memory = batten_fsio::memory::Memory::new();
        // The half that must NOT change: a repository legitimately holds
        // binaries, and a marker is text an author typed, so there is nothing to
        // look for and nothing to complain about.
        let dir = memory.scratch("markers-not-utf8");
        memory
            .write_at(dir.join("binary.bin"), [0xff_u8, 0xfe, 0x00, 0x01])
            .expect("write binary");
        memory
            .write_at(dir.join("code.rs"), "A\n")
            .expect("write text");
        let hits = find(
            &batten_ambient::host::HostEnv::default(),
            &memory,
            &dir,
            &[marker("m", "A")],
        )
        .expect("a binary file is not an error");
        assert_eq!(
            hits.len(),
            1,
            "the marker in the readable file is still found"
        );
        assert_eq!(hits[0].path, "code.rs");
    }

    #[test]
    fn each_file_is_read_through_the_run_s_filesystem() {
        // The walk lists `code.rs` from the tree; its bytes come from the run's
        // filesystem. The disk copy holds no marker and the in-memory one does,
        // so a scan reading the disk behind the run's back finds nothing.
        use crate::fsio::files::Files as _;
        let dir = scratch("markers-through-files");
        fs::write(dir.join("code.rs"), "nothing here\n").expect("write disk copy");
        let files = crate::fsio::memory::Memory::new();
        files.create_dir_all(&dir).expect("seed the directory");
        files
            .replace(&dir.join("code.rs"), b"A\n")
            .expect("seed the run's copy");
        let hits = find(
            &batten_ambient::host::HostEnv::default(),
            &files,
            &dir,
            &[marker("m", "A")],
        )
        .expect("scan");
        assert_eq!(hits.len(), 1, "the run's copy is the one scanned");
        assert_eq!((hits[0].path.as_str(), hits[0].line), ("code.rs", 1));
    }

    #[test]
    fn the_two_read_failures_are_classified_apart() {
        // The decision that was wrong, tested where every branch is reachable.
        // Not UTF-8 is a skip:
        let skipped = scannable::<String>(
            Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "stream did not contain valid UTF-8",
            )),
            "binary.bin",
        )
        .expect("not UTF-8 is a skip, not an error");
        assert!(skipped.is_none());

        // Everything else propagates, and names the path it could not read.
        for kind in [
            io::ErrorKind::PermissionDenied,
            io::ErrorKind::NotFound,
            io::ErrorKind::Other,
        ] {
            let err = scannable::<String>(Err(io::Error::new(kind, "nope")), "locked.rs")
                .expect_err("an unreadable file is not a zero count");
            assert!(
                err.downcast_ref::<UsageError>().is_none(),
                "an I/O failure is Batten's own failure (exit 3), not bad input (exit 1)"
            );
            assert!(
                format!("{err:#}").contains("locked.rs"),
                "the error names the path: {err:#}"
            );
        }

        // And readable text is scanned.
        let text = scannable(Ok("A\n".to_owned()), "code.rs").expect("readable");
        assert_eq!(text.as_deref(), Some("A\n"));
    }

    #[test]
    fn an_unreadable_file_propagates_through_the_walk() {
        // The end-to-end companion to the classifier test, and the site
        // CLOUD-249 exists for: a permission drop is a *premise*, and this test
        // asserts it rather than assuming it. The order below is the whole
        // discipline — prove the setup landed, then ask whether it bites, and
        // only then assert the conclusion.
        let dir = scratch("markers-unreadable");
        let unreadable = dir.join("locked.rs");
        fs::write(&unreadable, "A\n").expect("write file");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o000))
                .expect("drop the permission bits");
            // The premise, asserted: the drop must at minimum have landed on
            // disk. This holds for every caller including root, so a setup that
            // silently did nothing fails here instead of downstream.
            assert_eq!(
                fs::metadata(&unreadable)
                    .expect("stat the file whose bits were just dropped")
                    .permissions()
                    .mode()
                    & 0o777,
                0,
                "the permission drop did not land: the premise this test needs was never created"
            );
        }
        // Whether those bits *bite* is a property of the caller, not the file.
        // Root ignores them, so on a root-run suite the branch below is
        // unreachable and this test is inert — which is why the root-proof
        // coverage of the same decision lives in
        // `the_two_read_failures_are_classified_apart`, over synthesized
        // `io::Error`s. Asserting the conclusion here regardless would be the
        // false-clean answer this module's own doc forbids.
        //
        // So BOTH arms assert, and neither returns early (CLOUD-2059): where the
        // bits do not bite, the walk reads the file like any other and reports its
        // marker, so the case still says what the walk does with what it can read.
        let found = find(
            &batten_ambient::host::HostEnv::default(),
            &crate::fsio::disk::Disk,
            &dir,
            &[marker("m", "A")],
        );
        if crate::fsio::stream::source_text(&unreadable).is_ok() {
            let hits = found.expect("a file the caller can read walks clean");
            assert_eq!(hits.len(), 1, "its one marker is found: {hits:?}");
        } else {
            let err = found.expect_err("an unreadable file is not clean");
            assert!(format!("{err:#}").contains("locked.rs"), "got: {err:#}");
        }
    }

    #[test]
    fn counts_report_every_configured_marker_including_zero() {
        // An absent key and a zero count are different claims: "none now" must
        // be distinguishable from "not measured".
        let markers = [marker("seen", "A"), marker("unseen", "B")];
        let hits = vec![Hit {
            path: "a.rs".to_owned(),
            line: 1,
            marker: "seen".to_owned(),
        }];
        let counts = counts(&markers, &hits);
        assert_eq!(counts.get("seen"), Some(&1));
        assert_eq!(counts.get("unseen"), Some(&0));
    }

    #[test]
    fn repeated_occurrences_are_one_identity_with_a_count() {
        let markers = [marker("m", "A")];
        let hits = vec![
            Hit {
                path: "a.rs".to_owned(),
                line: 1,
                marker: "m".to_owned(),
            },
            Hit {
                path: "a.rs".to_owned(),
                line: 7,
                marker: "m".to_owned(),
            },
        ];
        assert_eq!(counts(&markers, &hits).get("m"), Some(&2));
    }

    #[test]
    fn the_source_bakes_in_no_marker_token() {
        // Non-negotiable rule 1, as a grep over this module's own source: the
        // tokens are config, so the only marker text here is a test fixture's.
        // Anything that looks like a real-world suppression spelling would mean
        // a consumer's vocabulary had leaked into the core.
        let source = include_str!("markers.rs");
        for baked in [
            ["no", "qa"].concat(),
            ["no", "lint"].concat(),
            ["batten", ":allow"].concat(),
            ["batten", "-ignore"].concat(),
        ] {
            assert!(
                !source.contains(&baked),
                "markers source hardcodes {baked:?}; marker tokens come from batten.toml"
            );
        }
    }

    /// Fails by: a marker's glob ignored, or a hit's line numbered from zero,
    /// so a count reaches files the consumer scoped out and points one line off.
    #[test]
    fn a_glob_scopes_the_scan_and_lines_are_one_based() {
        let memory = batten_fsio::memory::Memory::new();
        let dir = memory.scratch("markers-glob");
        memory
            .write_at(dir.join("in.rs"), "x\ny\nA\n")
            .expect("write scoped");
        memory
            .write_at(dir.join("out.md"), "A\n")
            .expect("write unscoped");
        let scoped = Marker {
            glob: Some("*.rs".to_owned()),
            ..marker("m", "A")
        };
        assert_eq!(
            find(
                &batten_ambient::host::HostEnv::default(),
                &memory,
                &dir,
                &[scoped]
            )
            .unwrap(),
            vec![Hit {
                path: "in.rs".to_owned(),
                line: 3,
                marker: "m".to_owned(),
            }]
        );
    }
}
