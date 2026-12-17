//! The one token estimate every surface prices text by (CLOUD-925 §1).
//!
//! Moved out of `budget` (CLOUD-2904): a refusal prices its own lines by it, and
//! `budget` measures files on disk, so the estimate lives where neither needs
//! the other.

/// Bytes per estimated token. A convention-level constant, not a
/// literature-backed claim — see `budget`'s module docs for why an
/// approximation is the right shape here.
pub const BYTES_PER_TOKEN: usize = 4;

/// Estimated tokens over already-loaded content.
#[must_use]
pub fn estimate_tokens(loaded: &str) -> usize {
    loaded.len() / BYTES_PER_TOKEN
}

/// Estimated tokens over a byte count whose content is not held (CLOUD-417).
///
/// The same divisor as [`estimate_tokens`], reached from the other side: a
/// session transcript's size is known while its bytes deliberately are not, and
/// a second divisor invented at that call site would make hook cost and
/// instruction cost two incommensurable numbers over one window.
#[must_use]
pub fn estimate_tokens_over(bytes: usize) -> usize {
    bytes / BYTES_PER_TOKEN
}
