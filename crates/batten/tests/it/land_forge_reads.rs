//! What the lap actually ASKS the forge, over the compiled binary (CLOUD-1338).
//!
//! # Why this tier exists rather than another `with input as` case
//!
//! Every read in the landing family used to be a spawn of the forge's own client,
//! and that client performed two substitutions on the caller's behalf before the
//! request left the process: it expanded `{owner}/{repo}` from the checkout, and
//! it was the only thing that ever saw the endpoint string. Moving those reads
//! in-process (`crate::rest`) inherits neither for free — and a request that goes
//! out malformed comes back as a `404`, which every caller here is written to read
//! as *could not look* and therefore to survive quietly.
//!
//! That is the class this file drives: a defect visible ONLY in the bytes of the
//! request, invisible to any test that constructs the answer. `rest`'s fixture
//! seam records each URL to `args`, so the request is the assertion.
//!
//! Both cases below were live in this branch when it was written, and both were
//! green under every other tier in the crate.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

/// The repository a case names. Two segments, and deliberately not this
/// repository's own: a placeholder that leaked through would be a literal
/// `{owner}` rather than a plausible-looking slug.
const REPO: &str = "acme/widgets";

/// An empty pull-request list, in the response shape the fixture reads.
const NO_PULL_REQUESTS: &str = "HTTP/2 200\ncontent-type: application/json\n\n[]\n";

/// A repository on a branch, with the fixture wired and one canned answer.
fn fixture(name: &str) -> std::path::PathBuf {
    let dir = common::scratch(name);
    common::init_repo(&dir);
    crate::common::branch_here(&dir, "topic");
    std::fs::write(dir.join("resp.last"), NO_PULL_REQUESTS).expect("write the canned answer");
    dir
}

/// Everything the fixture recorded about the requests that went out.
fn requests(dir: &std::path::Path) -> String {
    batten::fsio::stream::source_text(dir.join("args")).unwrap_or_default()
}

/// Run `batten land fast-forward` against the fixture.
fn fast_forward(dir: &std::path::Path) -> std::process::Output {
    crate::common::in_process()
        .arg("land")
        .arg("fast-forward")
        .env("GH_REPO", REPO)
        .env("LAND_WORKFLOW", "land.yml")
        .env("BATTEN_REST_FIXTURE", dir)
        .current_dir(dir)
        .streamed_output()
        .expect("the compiled binary runs")
}

/// **THE LOOKUP ASKS ABOUT THE CONFIGURED REPOSITORY, NOT ABOUT A PLACEHOLDER.**
///
/// `pr_watch::REPO_PLACEHOLDER` is the literal `{owner}/{repo}` — the FORGE
/// CLIENT's substitution, performed in the process that no longer runs. This step
/// sent it as the path, so the forge answered `404`, `open_pull_request` answered
/// `None`, and every `land fast-forward` — the lap's commit point included —
/// stopped with *"no open pull request"*. It is the one site in the family that
/// did not read `GH_REPO`; the assertion is over the bytes that went out, because
/// the exit code is identical either way.
#[test]
fn the_fast_forward_lookup_names_the_configured_repository() {
    let dir = fixture("land-forge-reads-repo");
    let _ = fast_forward(&dir);

    let asked = requests(&dir);
    assert!(
        asked.contains(&format!("repos/{REPO}/pulls")),
        "the lookup should name the configured repository; it asked: {asked}"
    );
    // THE MIRROR, and it is what makes this discriminate: an assertion that only
    // looked for the slug would pass over a request that carried both, which is
    // exactly what a partial fix produces.
    assert!(
        !asked.contains("{owner}"),
        "the client's own substitution reached the endpoint: {asked}"
    );
}

/// **THE HEAD FILTER CARRIES THE OWNER, because the forge documents it as
/// `user:ref-name` and IGNORES anything else.**
///
/// An ignored filter is not an error: the endpoint answers with the newest open
/// pull request of ANY branch, so the lap can comment `/fast-forward` on — and
/// ready, and re-draft — a pull request that is not this branch's. The failure is
/// silent in both directions, which is why the request is the subject here.
#[test]
fn the_head_filter_is_owner_qualified_rather_than_a_bare_branch() {
    let dir = fixture("land-forge-reads-head");
    let _ = fast_forward(&dir);

    let asked = requests(&dir);
    let owner = REPO.split('/').next().expect("the slug has an owner");
    assert!(
        asked.contains(&format!("head={owner}:topic")),
        "the head filter should be owner-qualified; it asked: {asked}"
    );
    assert!(
        !asked.contains("head=topic"),
        "a bare branch is silently ignored by the forge: {asked}"
    );
}

/// Every line under `dir`'s git dir that starts `wait fast-forward `: the lap
/// record's poll entries, read wherever the record keeps them.
fn poll_entries(dir: &std::path::Path) -> usize {
    entry_lines(dir, "wait fast-forward ")
}

/// Every line under `dir`'s git dir that starts with `prefix`.
fn entry_lines(dir: &std::path::Path, prefix: &str) -> usize {
    fn walk(path: &std::path::Path, prefix: &str, found: &mut usize) {
        let Ok(entries) = std::fs::read_dir(path) else {
            if let Ok(text) = batten::fsio::stream::source_text(path) {
                *found += text.lines().filter(|line| line.starts_with(prefix)).count();
            }
            return;
        };
        for entry in entries.flatten() {
            walk(&entry.path(), prefix, found);
        }
    }
    let mut found = 0;
    walk(&dir.join(".git"), prefix, &mut found);
    found
}

/// **A LAP KILLED IN THE FAST-FORWARD POLL RESUMES THE POLL** (CLOUD-2970
/// part 9). The poll is entered, its entry line written, and the process
/// killed with `SIGKILL` while the bot has no answer; the next start writes
/// the same entry again and polls again, nothing torn between.
///
/// Fails by: a poll with no entry line, or a killed poll leaving state that
/// stops the next one before it asks.
#[test]
fn a_lap_killed_in_the_fast_forward_poll_resumes_the_poll() {
    use std::io::BufRead as _;
    let dir = fixture("land-ff-killed-poll");
    common::git_in(
        &dir,
        &["commit", "-q", "--allow-empty", "-m", "a head to grade"],
    );
    let json = |body: &str| format!("HTTP/2 200\ncontent-type: application/json\n\n{body}\n");
    std::fs::write(dir.join("pulls"), json(r#"[{"number":7}]"#)).unwrap();
    std::fs::write(
        dir.join("comment"),
        "HTTP/2 201\ncontent-type: application/json\n\n{\"id\":1001}\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("runs"),
        json(r#"{"total_count":0,"workflow_runs":[]}"#),
    )
    .unwrap();
    std::fs::write(
        dir.join("routes"),
        "pulls?head=\tpulls\nPOST \tcomment\nactions/\truns\n",
    )
    .unwrap();
    // PROCESS-BOUNDARY: the live child is the subject: it is signalled, or watched while it runs
    let poll = || {
        common::spawned_batten()
            .args(["land", "fast-forward"])
            .env("GH_REPO", REPO)
            .env("LAND_WORKFLOW", "land.yml")
            .env("BATTEN_REST_FIXTURE", &dir)
            .current_dir(&dir)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("spawn land fast-forward")
    };
    for round in 1..=2 {
        let mut child = poll();
        let asked = std::io::BufReader::new(child.stdout.take().expect("stdout"))
            .lines()
            .map_while(Result::ok)
            .any(|line| line.contains("to fast-forward as comment 1001"));
        if !asked {
            let _ = child.wait();
            let mut said = String::new();
            let _ =
                std::io::Read::read_to_string(&mut child.stderr.take().expect("stderr"), &mut said);
            panic!(
                "round {round}: the poll was never entered\n{said}\n{}",
                requests(&dir)
            );
        }
        child.kill().expect("SIGKILL the poll");
        let _ = child.wait();
        assert_eq!(
            poll_entries(&dir),
            round,
            "round {round}: one entry per start"
        );
    }
}

#[cfg(target_os = "linux")]
/// Wait, on inotify and never a clock, until the fixture at `dir` has
/// recorded a request containing `needle`; `false` if `child` exits first.
fn await_request(dir: &std::path::Path, needle: &str, child: &mut std::process::Child) -> bool {
    use rustix::fs::inotify;
    let watch = inotify::init(inotify::CreateFlags::CLOEXEC).expect("inotify");
    inotify::add_watch(
        &watch,
        dir,
        inotify::WatchFlags::CREATE
            | inotify::WatchFlags::MODIFY
            | inotify::WatchFlags::CLOSE_WRITE,
    )
    .expect("watch the fixture");
    let mut events = [0_u8; 4096];
    loop {
        if requests(dir).contains(needle) {
            return true;
        }
        if child.try_wait().ok().flatten().is_some() {
            return requests(dir).contains(needle);
        }
        let mut fds = [rustix::event::PollFd::new(
            &watch,
            rustix::event::PollFlags::IN,
        )];
        let _ = rustix::event::poll(&mut fds, None);
        let _ = rustix::io::read(&watch, &mut events);
    }
}

/// **A LAP KILLED IN THE CI WAIT RESUMES THE WAIT** (CLOUD-2970 part 9).
/// The wait is entered, its check-runs read while the required check is
/// still running, and the process killed with `SIGKILL`; the next start
/// writes the same entry line and reads the checks again.
///
/// Fails by: a wait with no entry line, or a killed wait leaving state that
/// stops the next one before it reads.
#[test]
fn a_lap_killed_in_the_ci_wait_resumes_the_wait() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let dir = fixture("land-ci-killed-wait");
    common::git_in(
        &dir,
        &["commit", "-q", "--allow-empty", "-m", "a head to wait on"],
    );
    crate::common::set_ref(&dir, "refs/remotes/origin/main", "HEAD");
    let json = |body: &str| format!("HTTP/2 200\ncontent-type: application/json\n\n{body}\n");
    std::fs::write(
        dir.join("checks"),
        json(r#"{"total_count":1,"check_runs":[{"name":"build","status":"in_progress","conclusion":null}]}"#),
    )
    .unwrap();
    std::fs::write(dir.join("routes"), "check-runs\tchecks\n").unwrap();
    for round in 1..=2 {
        let _ = std::fs::remove_file(dir.join("args"));
        // PROCESS-BOUNDARY: the live child is the subject: it is signalled, or watched while it runs
        let mut child = common::spawned_batten()
            .args(["land", "wait", "refs/heads/main"])
            .env("GH_REPO", REPO)
            .env("CI_REQUIRED_CHECKS", "build")
            .env("BATTEN_REST_FIXTURE", &dir)
            .current_dir(&dir)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("spawn land wait");
        if !await_request(&dir, "check-runs", &mut child) {
            let out = crate::common::finished(child).expect("its output");
            panic!(
                "round {round}: the wait never read the checks\n{}\n{}\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr),
                requests(&dir)
            );
        }
        child.kill().expect("SIGKILL the wait");
        let _ = child.wait();
        assert_eq!(
            entry_lines(&dir, "wait ci "),
            round,
            "round {round}: one entry per start"
        );
    }
}

/// Off Linux there is no inotify; the case that calls this returns first.
#[cfg(not(target_os = "linux"))]
fn await_request(_: &std::path::Path, _: &str, _: &mut std::process::Child) -> bool {
    unreachable!("a Linux-only case calls this")
}
