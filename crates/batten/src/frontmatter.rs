//! A document's leading frontmatter, read without its body.
//!
//! Bounded by construction, which is what lets it run on the mediated path
//! (CLOUD-856 kept whole-document parses off it): a block not closed inside
//! the first 16 KiB answers `None`, and no byte past them is read.

use std::io::Read;
use std::path::Path;

use batten_facts::facts::{Format, Look, split_frontmatter};
use batten_facts::json::Value;

use crate::fsio::files::Files;

/// How far into a document [`of`] reads for its block.
const CAP: u64 = 16 * 1024;

/// The block leading the document at `path` in `files`, the run's filesystem,
/// parsed; `None` where there is no closed, parsing block.
#[must_use]
pub fn at(files: &dyn Files, path: &Path) -> Option<Value> {
    of(files.open(path).ok()?)
}

/// The block leading what `source` streams, parsed.
pub fn of(source: impl Read) -> Option<Value> {
    let mut prefix = Vec::new();
    source.take(CAP).read_to_end(&mut prefix).ok()?;
    // A cut inside a multi-byte character is past any block that closed
    // before it, so the valid prefix is all a closed block can need.
    let text = match std::str::from_utf8(&prefix) {
        Ok(text) => text,
        Err(error) => std::str::from_utf8(prefix.get(..error.valid_up_to())?).ok()?,
    };
    // THE FENCE MUST CLOSE INSIDE THE PREFIX: `split_frontmatter` answers
    // `None` for an unclosed one, so a block cut by the cap never parses.
    split_frontmatter(text)?;
    match Format::Markdown.read(text) {
        Look::Is(node) => Some(node.to_json()),
        Look::IsNot | Look::CouldNotLook => None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{CAP, at, of};
    use crate::fsio::files::Files as _;
    use crate::fsio::memory::Memory;
    use std::path::Path;

    /// Fails by: the block not reached through the run's filesystem, or a
    /// missing document answered with a block.
    #[test]
    fn a_documents_block_is_read_from_the_runs_files() {
        let files = Memory::new();
        files
            .replace(Path::new("/doc.md"), b"---\ntitle: one\n---\nbody\n")
            .unwrap();
        let block = at(&files, Path::new("/doc.md")).unwrap();
        assert_eq!(block["title"], "one");
        assert_eq!(at(&files, Path::new("/absent.md")), None);
    }

    /// Fails by: the cap widened or dropped (a block closing past it parses),
    /// or a multi-byte character the cap cuts losing a block that closed
    /// before it.
    #[test]
    fn a_block_is_read_only_up_to_the_cap() {
        let cap = usize::try_from(CAP).unwrap();
        let unclosed = format!("---\ntitle: {}\n---\n", "x".repeat(cap));
        assert_eq!(of(unclosed.as_bytes()), None);
        let head = "---\ntitle: one\n---\n";
        let cut = format!("{head}{}é", "x".repeat(cap - head.len() - 1));
        assert_eq!(of(cut.as_bytes()).unwrap()["title"], "one");
    }

    /// Fails by: prose with no block, or a block never closed, answered.
    #[test]
    fn a_document_without_a_closed_block_has_none() {
        assert_eq!(of("# title\n".as_bytes()), None);
        assert_eq!(of("---\ntitle: one\n".as_bytes()), None);
    }
}
