//! A landing's entry publish over a smart-HTTP stand-in (CLOUD-1353): a raced
//! push is replayed onto the branch's own remote and pushed again, at most
//! `ENTRY_PUSH_ATTEMPTS` times.
//!
//! The stand-in is git's own `upload-pack` and `receive-pack` over a local bare
//! repository, as `receipt_publish.rs` drives it: a file remote cannot exercise
//! the raced arm, because `advance` fetches over smart-HTTP only.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::common::{git_in, init_repo, scratch};
use batten::capture::StreamedChild as _;
use batten::land::{self, EntryPublish};

const REMOTE: &str = "https://forge.invalid/owner/repo";

const BRANCH: &str = "feat";

#[expect(
    clippy::disallowed_types,
    reason = "stays, and test-only: the stand-in IS git's own server half over a local bare repository, which is what makes the CAS under test git's rather than a mock's"
)]
pub(crate) fn git_with(dir: &Path, args: &[&str], input: &[u8]) -> Vec<u8> {
    use std::io::Write as _;
    use std::process::{Command, Stdio};

    let mut child = Command::new("git")
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start git");
    child.stdin.take().unwrap().write_all(input).unwrap();
    let output = child.streamed_wait().unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn pkt(line: &str) -> Vec<u8> {
    format!("{:04x}{line}", line.len() + 4).into_bytes()
}

/// What `git http-backend` answers at `url` with request `input`.
fn answer(bare: &Path, url: &str, input: &[u8]) -> Vec<u8> {
    if let Some((_, service)) = url.split_once("/info/refs?service=") {
        let verb = service.trim_start_matches("git-");
        let mut body = pkt(&format!("# service={service}\n"));
        body.extend_from_slice(b"0000");
        body.extend(git_with(
            bare,
            &[verb, "--stateless-rpc", "--advertise-refs", "."],
            b"",
        ));
        body
    } else {
        let service = url.rsplit('/').next().unwrap();
        let verb = service.trim_start_matches("git-");
        git_with(bare, &[verb, "--stateless-rpc", "."], input)
    }
}

/// The receive-pack advertisement GETs and POSTs the stand-in served.
#[derive(Default)]
pub(crate) struct Counts {
    gets: Cell<u32>,
    posts: Cell<u32>,
}

/// Stand `bare` up as this thread's remote. `rival` is called at each
/// receive-pack advertisement GET, with its 1-based index, before it answers.
pub(crate) fn stand_up(bare: PathBuf, rival: impl Fn(u32) + 'static) -> Rc<Counts> {
    let counts = Rc::new(Counts::default());
    let seen = Rc::clone(&counts);
    batten::fetch::stand_in(Box::new(move |calls| {
        Ok(calls
            .iter()
            .map(|call| {
                if call.url.ends_with("/info/refs?service=git-receive-pack") {
                    seen.gets.set(seen.gets.get() + 1);
                    rival(seen.gets.get());
                } else if call.url.ends_with("/git-receive-pack") {
                    seen.posts.set(seen.posts.get() + 1);
                }
                batten::fetch::Response {
                    status: 200,
                    body: answer(&bare, call.url, call.body.unwrap_or_default()),
                    headers: Vec::new(),
                }
            })
            .collect())
    }));
    counts
}

/// A bare remote with `feat` at C0, and a clone on `feat` with C1 on C0.
pub(crate) fn fixture(case: &str) -> (PathBuf, PathBuf) {
    let dir = scratch(case);
    let bare = dir.join("remote.git");
    let work = dir.join("work");
    std::fs::create_dir_all(&bare).unwrap();
    std::fs::create_dir_all(&work).unwrap();
    git_in(&bare, &["init", "--bare", "-q"]);
    init_repo(&work);
    git_in(
        &work,
        &["symbolic-ref", "HEAD", &format!("refs/heads/{BRANCH}")],
    );
    git_in(&work, &["config", "user.name", "clone"]);
    git_in(&work, &["config", "user.email", "clone@localhost"]);
    std::fs::write(work.join("base.txt"), "c0\n").unwrap();
    git_in(&work, &["add", "base.txt"]);
    git_in(&work, &["commit", "-q", "-m", "C0"]);
    let remote = bare.to_str().unwrap().to_owned();
    git_in(&work, &["push", "-q", &remote, "HEAD:refs/heads/feat"]);
    std::fs::write(work.join("c1.txt"), "c1\n").unwrap();
    git_in(&work, &["add", "c1.txt"]);
    git_in(&work, &["commit", "-q", "-m", "C1"]);
    (bare, work)
}

/// Land a sibling commit on the bare remote's `feat`, touching its own file.
pub(crate) fn sibling_push(bare: &Path, n: u32) {
    let tip = String::from_utf8(git_with(bare, &["rev-parse", "refs/heads/feat"], b""))
        .unwrap()
        .trim()
        .to_owned();
    let tree = String::from_utf8(git_with(
        bare,
        &["rev-parse", &format!("{tip}^{{tree}}")],
        b"",
    ))
    .unwrap()
    .trim()
    .to_owned();
    let blob = String::from_utf8(git_with(
        bare,
        &["hash-object", "-w", "--stdin"],
        format!("sibling {n}\n").as_bytes(),
    ))
    .unwrap()
    .trim()
    .to_owned();
    let listing = String::from_utf8(git_with(bare, &["ls-tree", &tree], b"")).unwrap();
    let entries = format!("{listing}100644 blob {blob}\tsibling-{n}.txt\n");
    let tree = String::from_utf8(git_with(bare, &["mktree"], entries.as_bytes()))
        .unwrap()
        .trim()
        .to_owned();
    let commit = String::from_utf8(git_with(
        bare,
        &[
            "-c",
            "user.name=sibling",
            "-c",
            "user.email=sibling@localhost",
            "commit-tree",
            &tree,
            "-p",
            &tip,
            "-m",
            &format!("sibling {n}"),
        ],
        b"",
    ))
    .unwrap();
    git_with(bare, &["update-ref", "refs/heads/feat", commit.trim()], b"");
}

/// **A SIBLING'S PUSH BEFORE ENTRY IS REPLAYED ONTO, AND THE COMMIT REACHES THE
/// REMOTE** (CLOUD-1353). The sibling lands at the first advertisement, so
/// `admit` refuses the first push: the shared-branch case.
///
/// Fails by: `raced-entry-push-not-replayed`, which leaves the remote at the
/// sibling without C1.
#[test]
fn a_sibling_push_before_entry_is_replayed_onto_and_the_commit_is_on_the_remote() {
    let (bare, work) = fixture("land-entry-publish-sibling");
    let rival_bare = bare.clone();
    let counts = stand_up(bare.clone(), move |get| {
        if get == 1 {
            sibling_push(&rival_bare, 1);
        }
    });
    let sibling =
        String::from_utf8(git_with(&bare, &["rev-parse", "refs/heads/feat"], b"")).unwrap();
    let published = land::publish_at_entry(&work, REMOTE, BRANCH).unwrap();

    let EntryPublish::Pushed(head) = published else {
        panic!("the entry publish answered {published:?}");
    };
    let remote_head =
        String::from_utf8(git_with(&bare, &["rev-parse", "refs/heads/feat"], b"")).unwrap();
    assert_eq!(
        remote_head.trim(),
        head,
        "the remote reads the published head"
    );
    // The sibling commit is minted inside the hook, so read it off the remote.
    let first_parent_chain = String::from_utf8(git_with(
        &bare,
        &["log", "--format=%s", "refs/heads/feat"],
        b"",
    ))
    .unwrap();
    assert!(
        first_parent_chain.starts_with("C1\nsibling 1\nC0"),
        "C1 replayed onto the sibling: {first_parent_chain}; pre-sibling tip {sibling}"
    );
    assert_eq!(counts.gets.get(), 2, "one raced attempt, one landed");
}

/// **A PUSH RACED ON EVERY ATTEMPT STOPS AT THE BOUND AND SAYS SO**
/// (CLOUD-1353): a new sibling at every advertisement, so `admit` refuses each.
///
/// Fails by: `entry-race-bound-unbounded`, which makes a fifth attempt.
#[test]
fn an_entry_push_raced_past_its_bound_stops_and_says_so() {
    let (bare, work) = fixture("land-entry-publish-bound");
    let rival_bare = bare.clone();
    let counts = stand_up(bare, move |get| sibling_push(&rival_bare, get));

    let published = land::publish_at_entry(&work, REMOTE, BRANCH).unwrap();

    assert_eq!(published, EntryPublish::Raced(land::ENTRY_PUSH_ATTEMPTS));
    assert_eq!(published, EntryPublish::Raced(4));
    assert_eq!(counts.gets.get(), 4, "exactly four advertisement GETs");
    assert_eq!(counts.posts.get(), 0, "no POST: admit refused every one");
}

/// **A HEAD BEHIND THE REMOTE IS REFUSED AND THE REMOTE IS UNCHANGED**
/// (CLOUD-1353): this clone pushed C1, so its record reads `push landed C1`,
/// and its head is then frozen back at C0. The record arm admitted the remote
/// as this clone's own, and the push rewound the shared branch to C0.
///
/// Fails by: `behind-head-rewinds-remote`, which leaves the remote at C0.
#[test]
fn a_head_the_remote_already_contains_is_never_pushed_over_it() {
    let (bare, work) = fixture("land-entry-publish-behind");
    let counts = stand_up(bare.clone(), |_| {});
    let landed = land::push(&work, REMOTE, BRANCH).unwrap();
    let land::Pushed::Landed(c1) = landed else {
        panic!("the first push answered {landed:?}");
    };
    git_in(&work, &["reset", "-q", "--hard", "HEAD~1"]);

    let published = land::publish_at_entry(&work, REMOTE, BRANCH).unwrap();

    // A replay onto the remote may bring the head up to C1, and pushing C1 is
    // no rewind; pushing anything else over C1 is.
    if let EntryPublish::Pushed(head) = &published {
        assert_eq!(head, &c1, "a head behind the remote was pushed over it");
    }
    let remote_head =
        String::from_utf8(git_with(&bare, &["rev-parse", "refs/heads/feat"], b"")).unwrap();
    assert_eq!(remote_head.trim(), c1, "the remote still reads C1");
    assert_eq!(counts.posts.get(), 1, "only the first push wrote");
}
