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
    let bytes = std::fs::read(path)?;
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    /// An ELF object of `text` as its code, `debug` as its debug info and
    /// `id` as its build id.
    fn elf(text: &[u8], debug: &[u8], id: &[u8]) -> Vec<u8> {
        use object::write::{Object, StandardSection};
        use object::{Architecture, BinaryFormat, Endianness, SectionKind};
        let mut built = Object::new(BinaryFormat::Elf, Architecture::X86_64, Endianness::Little);
        let code = built.section_id(StandardSection::Text);
        built.append_section_data(code, text, 1);
        let info = built.add_section(Vec::new(), b".debug_info".to_vec(), SectionKind::Debug);
        built.append_section_data(info, debug, 1);
        let note = built.add_section(
            Vec::new(),
            b".note.gnu.build-id".to_vec(),
            SectionKind::Note,
        );
        built.append_section_data(note, id, 1);
        built.write().unwrap()
    }

    /// AN EDIT THAT REACHES NO CODE KEEPS THE DIGEST (CLOUD-2784): a comment
    /// moves a binary's debug info and build id, never its loaded sections.
    ///
    /// IN PROCESS (CLOUD-2904): the case built a toy crate, edited a comment
    /// and built it again, 2.2 s; the digest over the two objects is the
    /// decision.
    ///
    /// Fails by: debug info or the build id read into the digest, so a
    /// comment reruns every case; or the code left out, so an edit to it
    /// keeps a stale pass; or a file that is not ELF digested as one.
    #[test]
    fn only_the_loaded_sections_move_the_digest() {
        let held = super::loaded_digest(&elf(b"code", b"debug one", b"id-1"));
        assert_eq!(
            held,
            super::loaded_digest(&elf(b"code", b"debug two", b"id-2")),
            "a comment's rebuild"
        );
        assert_ne!(
            held,
            super::loaded_digest(&elf(b"other code", b"debug one", b"id-1")),
            "a code edit"
        );
        assert_ne!(
            super::loaded_digest(b"not elf"),
            super::loaded_digest(b"not elf either"),
            "a file that is not ELF is digested whole"
        );
    }
}
