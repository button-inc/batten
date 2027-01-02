//! The lib cases' own root (CLOUD-2904, D3): a fresh empty directory OUTSIDE
//! this checkout, so a case handed it answers about its fixture and never about
//! whichever repository the test process stands in. `Path::new(".")` in a lib
//! case is the cwd, and the cwd of `cargo test` is the crate inside the
//! checkout, so discovery from it reads the checkout's `.git`.

use crate::fsio::disk::Disk;
use crate::fsio::files::{Files as _, FilesAt as _};
use std::path::PathBuf;

/// A new, empty directory on tmpfs where there is one, else under the system temp
/// dir, unique to `name` and this
/// process, never inside a repository.
///
/// # Panics
///
/// When the directory cannot be created: setup failing is the case failing.
#[must_use]
#[expect(
    clippy::expect_used,
    reason = "test setup: failing loudly is the point"
)]
pub(crate) fn fixture_root(name: &str) -> PathBuf {
    // ON TMPFS WHERE THE MACHINE HAS ONE (CLOUD-2904, owner ruling 12 Dec):
    // no case asserts anything of fsync, so a fixture's durable writes on a
    // disk measured the disk, never the code (a 4-call wrapper case: 17-40 ms
    // on ext4, 8-12 ms on tmpfs). Chosen here, never by a setup script, which
    // the suite does not declare (`scratch_hygiene`); fsync is asserted
    // directly (`durable::tests::a_replace_syncs_its_file_and_its_directory`).
    let base = std::path::Path::new("/dev/shm");
    let base = if Disk.is_dir(base) {
        base.to_path_buf()
    } else {
        std::env::temp_dir()
    };
    let dir = base.join(format!(
        "batten-lib-root-{name}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    Disk.create_dir_all_at(&dir)
        .expect("create the fixture root");
    dir
}
