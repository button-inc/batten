//! `durable` through its public surface: what a write leaves on disk, read back
//! through the crate's own reader as any caller would.
//!
//! OUT HERE, NOT IN THE MODULE (CLOUD-2904): read back inside the crate these
//! cases were an edge from `durable` to `stream`, a coupling the module ratchet
//! counted (batten-fsio propagation 3333 to 4444). Nothing here needs a private
//! item; the cases that do stay beside the code.

#![expect(
    clippy::expect_used,
    reason = "a fixture that cannot be written is a broken test, not a reachable path"
)]

use batten_fsio::durable::{
    Persist, append, append_whole_lines, append_with_mode, append_with_mode_as, create_empty,
    create_exclusive, create_exclusive_as, replace, synced, unsynced_in_this_process,
};
use batten_fsio::stream::source_text;
use std::path::PathBuf;

/// A fresh directory for this case under the temp dir, named by this process.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("durable-it-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch");
    assert!(dir.is_dir(), "scratch");
    dir
}

/// CLOUD-2904: once a process is unsynced, a `Synced` replace asks the disk
/// nothing, and still publishes whole. Fails by: the switch ignored (a
/// scratch fixture paying its fsyncs), or a write lost under it. Its own
/// process under nextest, since the switch cannot be undone.
#[test]
fn an_unsynced_process_publishes_without_asking_the_disk() {
    let dir = scratch("unsynced");
    unsynced_in_this_process();
    let before = synced::under(&dir);
    replace(dir.join("record"), "whole").expect("the record publishes");
    assert_eq!(
        (
            synced::under(&dir),
            source_text(dir.join("record")).expect("it reads")
        ),
        (before, String::from("whole")),
        "published, no sync asked"
    );
}

/// THE GLUE CASE (CLOUD-843, round-2 review): a fragment a killed writer left
/// must not become the head of the next record. Plain `append` glues them;
/// this drops the fragment, keeps every whole line, and appends whole.
#[test]
fn a_torn_tail_is_dropped_before_the_next_append() {
    let dir = scratch("torn-tail");
    let path = dir.join("shard.jsonl");
    std::fs::write(&path, "h 1400 1500\nx 1600 1500 land-st").expect("plant a torn tail");
    append_whole_lines(&path, "h 2100 2000").expect("append");
    assert_eq!(
        source_text(&path).expect("read"),
        "h 1400 1500\nh 2100 2000\n",
        "the fragment is gone and the new record stands alone"
    );
    // A tail that is all fragment leaves nothing before the new record, and a
    // whole file is appended to untouched.
    std::fs::write(&path, "x 16").expect("plant a lone fragment");
    append_whole_lines(&path, "h 1").expect("append");
    append_whole_lines(&path, "h 2").expect("append");
    assert_eq!(source_text(&path).expect("read"), "h 1\nh 2\n");
}

/// Fails by: a first append to an empty store probing a tail it does not
/// have, or the mode-taking append writing nothing.
#[test]
fn a_first_append_writes_one_whole_line() {
    let dir = scratch("first-append");
    let lines = dir.join("lines");
    std::fs::write(&lines, "").expect("an empty store");
    append_whole_lines(&lines, "h 1").expect("append");
    assert_eq!(source_text(&lines).expect("read"), "h 1\n");
    let ledger = dir.join("ledger");
    append_with_mode(&ledger, "one", 0o600).expect("append");
    assert_eq!(source_text(&ledger).expect("read"), "one\n");
}

/// Fails by: a creation that failed for any reason but the name being
/// taken reported as "someone else created it".
#[test]
fn an_exclusive_create_that_cannot_write_is_an_error() {
    let dir = scratch("exclusive-missing");
    let refused = create_exclusive(&dir.join("absent").join("mark"), "x");
    assert!(refused.is_err(), "{refused:?}");
}

/// An empty mark is made once: a second creation is `AlreadyExists`, which a
/// caller reads as "someone else marked it" (CLOUD-2361).
#[test]
fn an_empty_mark_is_made_once() {
    let dir = scratch("empty");
    let path = dir.join("used");
    create_empty(&path).expect("the first creation");
    assert_eq!(std::fs::metadata(&path).expect("made").len(), 0);
    let again = create_empty(&path).expect_err("the name is taken");
    assert_eq!(again.kind(), std::io::ErrorKind::AlreadyExists);
}

/// A mutant that overwrites on create reddens here: of many threads racing
/// to create one name, exactly one is told it created it, and its contents
/// are what the file holds.
#[test]
fn exactly_one_of_many_concurrent_creators_wins() {
    let dir = scratch("exclusive");
    let path = dir.join("mark");
    let writers: Vec<usize> = (0..16).collect();
    let winners: usize = batten_ambient::thread::fan_out(&writers, writers.len(), &|n| {
        create_exclusive(&path, format!("writer {n}")).expect("create")
    })
    .into_iter()
    .map(|won| usize::from(won.expect("a creator ran")))
    .sum();
    assert_eq!(winners, 1, "one creator, however many raced");
    assert!(
        source_text(&path).expect("read").starts_with("writer "),
        "the winner's contents, whole"
    );
    assert!(
        !create_exclusive(&path, "late").expect("create"),
        "a later caller sees it taken"
    );
    assert_eq!(
        std::fs::read_dir(&dir).expect("list").count(),
        1,
        "no temp file survives"
    );
}

/// THE UNSYNCED TIER KEEPS EVERY PROPERTY BUT THE WAIT (CLOUD-2315): one
/// winner among racing creators, the winner's bytes whole, no temp left, and
/// an append that lands as one line. Only the disk sync is dropped.
#[test]
fn the_atomic_tier_keeps_exclusivity_and_whole_records() {
    let dir = scratch("atomic-tier");
    let path = dir.join("mark");
    let writers: Vec<usize> = (0..16).collect();
    let winners: usize = batten_ambient::thread::fan_out(&writers, writers.len(), &|n| {
        create_exclusive_as(&path, format!("writer {n}"), Persist::Atomic).expect("create")
    })
    .into_iter()
    .map(|won| usize::from(won.expect("a creator ran")))
    .sum();
    assert_eq!(winners, 1, "one creator, however many raced");
    assert!(
        source_text(&path).expect("read").starts_with("writer "),
        "the winner's contents, whole"
    );
    assert_eq!(
        std::fs::read_dir(&dir).expect("list").count(),
        1,
        "no temp file survives"
    );
    let log = dir.join("log");
    append_with_mode_as(&log, "one", 0o600, Persist::Atomic).expect("append");
    append_with_mode_as(&log, "two\n", 0o600, Persist::Atomic).expect("append");
    assert_eq!(
        source_text(&log).expect("read"),
        "one\ntwo\n",
        "each append is one terminated line"
    );
}

#[test]
fn replace_leaves_no_temp_and_the_new_contents() {
    let dir = scratch("replace");
    let path = dir.join("state");
    replace(&path, "old\n").expect("first");
    replace(&path, "new\n").expect("second");
    assert_eq!(source_text(&path).expect("read"), "new\n");
    let leftovers = std::fs::read_dir(&dir).expect("list").count();
    assert_eq!(leftovers, 1, "no temp file survives a successful replace");
}

#[test]
fn replace_keeps_the_permission_bits() {
    // Compiled everywhere; the mode assertion is unix's, since Windows has
    // no mode bits to keep.
    let dir = scratch("mode");
    let path = dir.join("secret");
    replace(&path, "a").expect("create");
    #[cfg(not(unix))]
    {
        replace(&path, "b").expect("replace");
        assert_eq!(source_text(&path).expect("read"), "b");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).expect("chmod");
        replace(&path, "b").expect("replace");
        let mode = std::fs::metadata(&path).expect("stat").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
}

#[test]
fn replace_through_a_symlink_writes_the_target_and_keeps_the_link() {
    // Compiled everywhere; creating a symlink needs privileges Windows does
    // not grant by default, so the link half runs where links are ordinary.
    let dir = scratch("link");
    let real = dir.join("real");
    replace(&real, "a").expect("create");
    #[cfg(not(unix))]
    assert_eq!(source_text(&real).expect("read"), "a");
    #[cfg(unix)]
    {
        let link = dir.join("link");
        std::os::unix::fs::symlink(&real, &link).expect("symlink");
        replace(&link, "b").expect("replace");
        assert!(
            std::fs::symlink_metadata(&link)
                .expect("lstat")
                .file_type()
                .is_symlink()
        );
        assert_eq!(source_text(&real).expect("read"), "b");
    }
}

#[test]
fn concurrent_appends_never_interleave_inside_a_line() {
    // THE DISCRIMINATING CASE. Long lines, many writers: a `writeln!` split
    // across writes tears here; one `write(2)` per record does not.
    let dir = scratch("append");
    let path = dir.join("log.jsonl");
    let line = |writer: usize, n: usize| {
        format!(
            "{{\"w\":{writer},\"n\":{n},\"pad\":\"{}\"}}",
            "x".repeat(2000)
        )
    };
    let writers: Vec<usize> = (0..8).collect();
    for wrote in batten_ambient::thread::fan_out(&writers, writers.len(), &|&writer| {
        for n in 0..50 {
            append(&path, &line(writer, n)).expect("append");
        }
    }) {
        wrote.expect("a writer ran");
    }
    let body = source_text(&path).expect("read");
    let lines: Vec<&str> = body.lines().collect();
    assert_eq!(lines.len(), 400);
    for record in lines {
        assert!(
            record.starts_with("{\"w\":")
                && record.ends_with("\"}")
                && record.matches("{\"w\":").count() == 1,
            "a torn line: {}",
            &record[..record.len().min(80)]
        );
    }
}
