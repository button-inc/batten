//! The binary this engine runs as: the one a declared `batten` row and a sweep's
//! wrapper both spawn.
//!
//! A LEAF, DEPENDING ON NOTHING IN THE CRATE (CLOUD-2904): `rules` (a declared
//! `batten` row) and `mutate` (a sweep's wrapper and recorder) both ask it, and
//! held in `mutate` the `rules` question closed a nine-module cycle (52 to 61).

use std::path::Path;

// PROCESS-WIDE: the test process's containment: the one built batten binary every in-process case names in place of the test binary, set once, as `testing::contain_state` is
/// The batten binary an in-process case named as this engine's own image
/// ([`run_as`]).
static IMAGE: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Name `image` as the binary this engine wraps and records cases with, from
/// now on in this process: a case that runs a sweep in-process is a test
/// binary, not batten, and a case run through it would run the test binary.
/// Set once per process, first value wins; like
/// [`crate::testing::contain_state`] it reads no environment variable and the
/// binary never calls it.
#[doc(hidden)]
pub fn run_as(image: &Path) {
    let _ = IMAGE.set(image.to_path_buf());
}

/// The image this process runs, named so it still reads after cargo replaced
/// the file it was started from (CLOUD-2886): on Linux the kernel's own
/// `/proc/self/exe`, which opens the running inode even once `current_exe()`
/// names `… (deleted)`; elsewhere `current_exe()`.
///
/// MEASURED ON #1276: a sweep started from `target/debug/batten`, a concurrent
/// build relinked it three minutes in, and the copy of `current_exe()` that
/// made the reach run's recorder failed `No such file or directory` after a
/// whole schema build.
///
/// # Errors
///
/// Neither name can be had for the running image.
pub(crate) fn running_image() -> std::io::Result<std::path::PathBuf> {
    if let Some(named) = IMAGE.get() {
        return Ok(named.clone());
    }
    let own = Path::new("/proc/self/exe");
    if own.exists() {
        Ok(own.to_path_buf())
    } else {
        std::env::current_exe()
    }
}

/// The running image BY A NAME ANOTHER PROCESS CAN READ (CLOUD-2904): the one
/// a case named with [`run_as`], else this binary's own path. For a path that
/// is written down for later — a launcher, a hook link, `BATTEN_BIN` — where
/// [`running_image`]'s `/proc/self/exe` would name whichever program reads it.
///
/// # Errors
///
/// No path can be had for the running binary.
pub(crate) fn named_image() -> std::io::Result<std::path::PathBuf> {
    IMAGE
        .get()
        .map_or_else(std::env::current_exe, |named| Ok(named.clone()))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    /// A path written down for another process names a file it can run,
    /// never `/proc/self/exe`, which in the reader names the reader
    /// (CLOUD-2904).
    ///
    /// Fails by: `named_image` answering `running_image`'s `/proc` path.
    #[test]
    fn a_named_image_is_never_the_proc_link() {
        let named = named_image().expect("a path for this binary");
        assert!(!named.starts_with("/proc"), "{}", named.display());
        assert!(named.is_file(), "{}", named.display());
    }
}
