//! The digest of a built artifact, below every module that keys on one
//! (`step`, `perf`), so naming it reaches nothing else.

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
pub fn artifact_digest(path: &Path) -> std::io::Result<String> {
    let bytes = crate::fsio::stream::source_bytes(path)?;
    Ok(loaded_digest(&bytes))
}

/// [`artifact_digest`] over bytes already read.
pub(crate) fn loaded_digest(bytes: &[u8]) -> String {
    use object::{Object as _, ObjectSection as _, SectionFlags};
    const SHF_ALLOC: u64 = 0x2;
    let mut hasher = sha2::Sha256::new();
    match object::File::parse(bytes) {
        Ok(file) if file.format() == object::BinaryFormat::Elf => {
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
        }
        _ => {
            hasher.update(b"raw\0");
            hasher.update(bytes);
        }
    }
    let mut hex = String::with_capacity(64);
    for byte in &hasher.finalize() {
        use std::fmt::Write as _;
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}
