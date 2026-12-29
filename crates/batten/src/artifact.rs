//! The digest of a built artifact, below every module that keys on one
//! (`step`, `perf`), so naming it reaches nothing else.

use crate::fsio::reads::ReadsAt as _;
use sha2::Digest as _;
use std::path::Path;

/// The digest of a built artifact's loaded bytes, as lowercase hex (CLOUD-2784).
///
/// For an ELF file: the name and contents of every `SHF_ALLOC` section except
/// `.note.gnu.build-id`, in section-header order — never the whole file, whose
/// offsets and debug sections move under an edit that reaches no code. A file
/// that is not ELF is hashed whole, which can only miss, never wrongly hit.
///
/// # Errors
///
/// The file cannot be read.
pub fn artifact_digest(
    files: &dyn crate::fsio::files::Files,
    path: &Path,
) -> std::io::Result<String> {
    // NEVER THE WHOLE FILE (S1): a test binary runs to hundreds of MB, nearly
    // all debug info. `ReadCache` reads only the ranges the parse asks for —
    // the headers and the loaded sections — and a file that is not ELF is
    // hashed chunk by chunk.
    let file = std::fs::File::open(path)?;
    let cache = object::read::ReadCache::new(file);
    let mut hasher = sha2::Sha256::new();
    if !elf_sections(&cache, &mut hasher) {
        hasher = sha2::Sha256::new();
        hasher.update(b"raw\0");
        files.each_chunk_at(path, |chunk| hasher.update(chunk))?;
    }
    Ok(hex_of(hasher))
}

/// [`artifact_digest`] over bytes already read: the in-memory oracle its
/// streamed form is held to.
#[cfg(test)]
pub(crate) fn loaded_digest(bytes: &[u8]) -> String {
    let mut hasher = sha2::Sha256::new();
    if !elf_sections(bytes, &mut hasher) {
        hasher = sha2::Sha256::new();
        hasher.update(b"raw\0");
        hasher.update(bytes);
    }
    hex_of(hasher)
}

/// Hash an ELF file's loaded sections into `hasher` (see
/// [`artifact_digest`]); `false`, with `hasher` untouched, for a file that is
/// not ELF.
fn elf_sections<'data, R: object::ReadRef<'data>>(data: R, hasher: &mut sha2::Sha256) -> bool {
    use object::{Object as _, ObjectSection as _, SectionFlags};
    const SHF_ALLOC: u64 = 0x2;
    let Ok(file) = object::File::parse(data) else {
        return false;
    };
    if file.format() != object::BinaryFormat::Elf {
        return false;
    }
    hasher.update(b"elf\0");
    for section in file.sections() {
        let SectionFlags::Elf { sh_flags } = section.flags() else {
            continue;
        };
        let name = section.name_bytes().unwrap_or_default();
        if sh_flags & SHF_ALLOC == 0 || name == b".note.gnu.build-id" {
            continue;
        }
        let data = section.data().unwrap_or_default();
        hasher.update((name.len() as u64).to_le_bytes());
        hasher.update(name);
        hasher.update((data.len() as u64).to_le_bytes());
        hasher.update(data);
    }
    true
}

/// The lowercase hex of `hasher`'s digest.
fn hex_of(hasher: sha2::Sha256) -> String {
    let mut hex = String::with_capacity(64);
    for byte in &hasher.finalize() {
        use std::fmt::Write as _;
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "test setup panics on failure")]
mod tests {
    /// An artifact larger than any parser's bound digests, streamed, to what
    /// the in-memory form gives for the same bytes: both a non-ELF file past
    /// `LARGE_FILE` and this test binary, a real ELF of that size class.
    ///
    /// Fails by: the artifact read refused for its size (which held
    /// `step run test:cargo` red: "a listed binary cannot be read"), or
    /// the streamed digest disagreeing with the in-memory one.
    #[test]
    fn an_artifact_past_any_source_bound_digests_as_its_bytes_do() {
        let dir = crate::scratch::scratch("artifact-large");
        let raw = dir.join("raw.bin");
        let bytes = vec![7_u8; crate::fsio::stream::LARGE_FILE + 1];
        std::fs::write(&raw, &bytes).expect("write the raw artifact");
        assert_eq!(
            super::artifact_digest(&batten_fsio::disk::Disk, &raw)
                .expect("a large raw artifact digests"),
            super::loaded_digest(&bytes)
        );
        let exe = std::env::current_exe().expect("this test binary");
        let whole = crate::fsio::stream::whole_bytes(&exe).expect("read it");
        assert_eq!(
            super::artifact_digest(&batten_fsio::disk::Disk, &exe)
                .expect("an ELF artifact digests"),
            super::loaded_digest(&whole)
        );
    }
}
