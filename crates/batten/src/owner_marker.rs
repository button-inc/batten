//! A quoted owner answer in prose, `> owner (asked <at>): <answer>` (CLOUD-2968).
//!
//! A LEAF, with nothing of this crate in it (modules-ratchet): `mint` digests
//! these markers and `asked` matches them against the ledger, and `mint`
//! reaching `asked` for the parse joined `asked` to the crate's main cycle.

/// The line prefix that opens a quoted owner answer (CLOUD-2968).
const MARKER_OPEN: &str = "> owner (asked ";

/// One quoted owner answer: the ledger second it cites and the answer it quotes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marker {
    /// The ledger entry's `at` the quote cites.
    pub at: u64,
    /// The quoted answer, continuation lines joined with `\n`.
    pub answer: String,
}

/// Every quoted owner answer in `text` (CLOUD-2968).
///
/// A marker starts at a line beginning `> owner (asked <at>): `; each directly
/// following line that begins `> ` and does not open a marker continues it,
/// `> ` stripped, joined with `\n`. A line whose `at` does not parse still
/// counts, citing `u64::MAX`, so a malformed citation is unfound rather than
/// invisible.
#[must_use]
pub fn markers(text: &str) -> Vec<Marker> {
    let mut found: Vec<Marker> = Vec::new();
    let mut open = false;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix(MARKER_OPEN) {
            let (at, answer) = rest
                .split_once("): ")
                .map_or((u64::MAX, ""), |(at, answer)| {
                    (at.parse().unwrap_or(u64::MAX), answer)
                });
            found.push(Marker {
                at,
                answer: answer.to_owned(),
            });
            open = true;
        } else if open && let Some(more) = line.strip_prefix("> ") {
            if let Some(last) = found.last_mut() {
                last.answer.push('\n');
                last.answer.push_str(more);
            }
        } else {
            open = false;
        }
    }
    found
}
