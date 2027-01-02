//! The filesystem boundary over a recorded base (CLOUD-2904 AU31, the
//! trophy's middle).
//!
//! THE RECORDING IS A REAL RUN'S FILES: [`record_an_initialised_repository`]
//! runs `init` and the committed wiring on the real disk once and commits the
//! tree they left under `tests/fixtures/files/initialised`. Every case below
//! takes a fresh copy from [`initialised`] — `vfs`'s overlay, the recording
//! read-only beneath, the case's own memory above — and varies only what its
//! scenario is about. The engine's public library runs for real over it; only
//! the filesystem is the double.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use batten::fsio::files::{Files as _, FilesAt as _};
use batten::fsio::memory::Memory;

/// The committed recording of an initialised repository.
fn recording() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/files/initialised")
}

/// THE FACTORY: a fresh filesystem whose `/` is the recorded repository, owned
/// by the one case that asked for it.
fn initialised() -> Arc<Memory> {
    Arc::new(Memory::seeded(&recording()))
}

/// RE-RECORD when `init`'s starter or a harness's wiring surface changes: the
/// diff of the committed tree names what moved. The real disk is this case's
/// subject, so it alone writes there.
#[test]
#[ignore = "a recorder: run it on purpose to re-record the base"]
fn record_an_initialised_repository() {
    let produced =
        crate::common::outside_tmp().join(format!("batten-record-init-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&produced);
    std::fs::create_dir_all(&produced).expect("a scratch repository");
    let disk = batten::fsio::disk::Disk;
    batten::init::apply(&disk, &produced, false).expect("init writes its starter");
    batten::wiring::register_committed(&disk, &produced, false).expect("init wires every host");
    let _ = std::fs::remove_dir_all(recording());
    let copied = Memory::record(&produced, &recording()).expect("the recording");
    assert!(
        copied > 1,
        "the starter and at least one surface were recorded"
    );
    let _ = std::fs::remove_dir_all(&produced);
}

/// What `files` answers about the tree under `root`: every path, what it is
/// and, for a file, its length and text.
fn walked(files: &dyn batten::fsio::files::Files, root: &Path) -> Vec<String> {
    let (mut said, mut left) = (Vec::new(), vec![root.to_path_buf()]);
    while let Some(dir) = left.pop() {
        for entry in files.read_dir_at(&dir).expect("a recorded directory") {
            let path = entry.expect("a recorded entry").path();
            let meta = files.meta(&path).expect("a recorded path");
            let name = path.strip_prefix(root).expect("under the root");
            said.push(if meta.kind.is_dir() {
                format!("{} {:?}", name.display(), meta.kind)
            } else {
                let text = files.source_text_at(&path).expect("a recorded text");
                format!("{} {meta:?} {text}", name.display())
            });
            if meta.kind.is_dir() {
                left.push(path);
            }
        }
    }
    said.sort();
    said
}

/// What a case's own rewrite, new file and removals over that tree answer.
fn overridden(files: &dyn batten::fsio::files::Files, root: &Path) -> Vec<String> {
    let removed = root.join(".codex");
    [
        files.replace_at(root.join("batten.toml"), "version = 1\n"),
        files.write_at(root.join(".github/own"), "own"),
        files.remove_dir_all_at(&removed),
        files.remove_file_at(removed.join("x")),
        files.write_at(removed.join("x"), ""),
    ]
    .into_iter()
    .map(|result| format!("{:?}", result.map_err(|why| why.kind())))
    .collect()
}

// CONTRACT: files
/// THE IN-MEMORY FILESYSTEM OVER THE RECORDING ANSWERS WHAT THE DISK HOLDING IT
/// DOES (CLOUD-2904 AU31): the same walk of `files/initialised`, and the same
/// rewrite, new file and removals over it, compared; the recording is left as
/// it was committed.
///
/// Fails by: the overlay hiding, renaming or resizing a recorded file, a
/// removed one still listed, a different error kind, or a case's write landing
/// in the committed recording.
#[test]
fn the_recorded_tree_reads_alike_in_memory_and_on_the_disk() {
    use batten::fsio::disk::Disk;
    let committed = walked(&Disk, &recording());
    let copy =
        crate::common::outside_tmp().join(format!("batten-files-contract-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&copy);
    Memory::record(&recording(), &copy).expect("a copy the real side may change");
    let (memory, root) = (Memory::seeded(&recording()), Path::new("/"));
    assert_eq!(walked(&memory, root), committed);
    assert_eq!(overridden(&memory, root), overridden(&Disk, &copy));
    assert_eq!(walked(&memory, root), walked(&Disk, &copy));
    assert_eq!(walked(&Disk, &recording()), committed);
    let _ = std::fs::remove_dir_all(&copy);
}

/// An initialised repository owes no wiring: `init` wired every host's
/// committed surface, so a check over the recording finds nothing to write.
///
/// Fails by: a surface `init` left unwired, or a check that reads the disk
/// instead of the run's filesystem (where `/` holds no repository).
#[test]
fn an_initialised_repository_owes_no_wiring() {
    let files = initialised();
    let owed = batten::wiring::register_committed(files.as_ref(), Path::new("/"), true)
        .expect("the check reads the recording");
    assert!(owed.is_empty(), "{owed:?}");
}

/// A host's surface gone from an initialised repository is owed again, and
/// only that host's.
///
/// Fails by: a missing surface read as wired, or another host's owed with it.
#[test]
fn a_surface_removed_from_the_recording_is_owed_alone() {
    let files = initialised();
    let surface = Path::new("/.claude/settings.json");
    assert!(files.exists(surface), "the recording holds the surface");
    files.remove_file(surface).expect("the case's override");
    let owed = batten::wiring::register_committed(files.as_ref(), Path::new("/"), true)
        .expect("the check reads the recording");
    assert_eq!(owed.len(), 1, "{owed:?}");
    assert_eq!(
        owed[0].0,
        batten::config_model::Harness::ClaudeCode,
        "{owed:?}"
    );
    assert!(
        initialised().exists(surface),
        "another case's copy still holds it: the override was this case's own"
    );
}

/// The starter `init` writes loads, through the run's filesystem.
///
/// Fails by: a starter the loader refuses, or a load that reads the disk.
#[test]
fn the_recorded_starter_config_loads() {
    let cache = batten::run_cache::ParseCache::off().with_files(initialised());
    let loaded = batten::loader::config::load(&cache, Path::new("/batten.toml"));
    assert!(loaded.is_ok(), "{:?}", loaded.err());
}
