//! The capture adapter (`batten::capture::Streamed`, #1276) over real children:
//! `output`'s contract, with every stream pumped as it is written.
//!
//! Here rather than beside the adapter: each case IS a spawn, and the engine's
//! source admits exactly one capture spawn, the adapter itself.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use batten::capture::{Keep, Streamed as _};

/// Fails by: a stream lost or crossed, the status dropped, stdin left open
/// (the child hangs reading it), or a stream past one pipe's 64 KiB
/// deadlocking against the wait.
#[test]
fn streamed_output_is_output_with_every_stream_pumped() {
    if !cfg!(unix) {
        return;
    }
    // The producer echoes its stdin (closed, so nothing), floods each stream
    // past a pipe's 64 KiB, and exits 3; its flood is what follows the last
    // newline of each stream, after libtest's own lines.
    let ran = crate::common::flooding_producer()
        .streamed_output()
        .expect("the producer runs");
    let flood = |stream: &[u8]| {
        let at = stream
            .iter()
            .rposition(|byte| *byte == b'\n')
            .map_or(0, |at| at + 1);
        stream[at..].to_vec()
    };
    assert_eq!(ran.status.code(), Some(3));
    assert_eq!(flood(&ran.stdout), vec![b'o'; 200_000]);
    assert_eq!(flood(&ran.stderr), vec![b'e'; 200_000]);
}

/// Fails by: a stream the caller set overwritten (here a stdin read from a
/// file becomes closed, and the child reads nothing), or a stream the caller
/// did not name left without `output`'s default.
#[test]
fn a_kept_stream_is_left_as_the_caller_set_it() {
    if !cfg!(unix) {
        return;
    }
    let dir = crate::common::scratch("exec-streamed-keep");
    let input = dir.join("in");
    std::fs::write(&input, "from the file").unwrap();
    // The reader child's stdout also carries libtest's own lines, so each
    // case asks whether the input arrived, not for the stream byte for byte.
    let arrived = |out: &[u8]| String::from_utf8_lossy(out).contains("from the file");
    let kept = crate::common::reader()
        .streamed_output_from(std::fs::File::open(&input).unwrap().into())
        .unwrap();
    assert!(arrived(&kept.stdout), "the named stdin is read");
    let defaulted = crate::common::reader()
        .streamed_output_keeping(Keep::NONE)
        .unwrap();
    assert!(!arrived(&defaulted.stdout), "an unnamed stdin is closed");
}
