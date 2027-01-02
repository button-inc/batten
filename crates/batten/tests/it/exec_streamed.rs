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
    // past a pipe's 64 KiB, and exits 3. Each stream's payload is framed, so
    // it is compared byte for byte, apart from libtest's own lines.
    let ran = crate::common::flooding_producer()
        .streamed_output()
        .expect("the producer runs");
    assert_eq!(ran.status.code(), Some(3));
    let (outs, errs) = (vec![b'o'; 200_000], vec![b'e'; 200_000]);
    assert_eq!(crate::common::framed(&ran.stdout), Some(outs.as_slice()));
    assert_eq!(crate::common::framed(&ran.stderr), Some(errs.as_slice()));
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
    // The reader frames what it copied, so each stream is compared byte for
    // byte, apart from libtest's own lines.
    let kept = crate::common::reader()
        .streamed_output_from(std::fs::File::open(&input).unwrap().into())
        .unwrap();
    assert_eq!(
        crate::common::framed(&kept.stdout),
        Some(&b"from the file"[..]),
        "the named stdin is read"
    );
    let defaulted = crate::common::reader()
        .streamed_output_keeping(Keep::NONE)
        .unwrap();
    assert_eq!(
        crate::common::framed(&defaulted.stdout),
        Some(&b""[..]),
        "an unnamed stdin is closed"
    );
}
