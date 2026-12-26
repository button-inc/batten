//! Published receipts (CLOUD-1544): publish from one clone to a state
//! repository, pull into a second, and the second answers `Valid`.
//!
//! # The remote is a real bare repository, behind the transport's one door
//!
//! `land::receipts` speaks smart-HTTP through `lease`, and every exchange goes
//! through `fetch::spend`. The stand-in below answers those exchanges with
//! `common::smart_http`'s in-process upload-pack and receive-pack over a local
//! bare repository — what `git http-backend` does — so the ref, the commit and
//! the compare-and-swap land in a real repository, and no case reaches the network. The verdicts
//! are read off the COMPILED binary's `receipt status`, so the reader under test
//! is the one a gate runs.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

use crate::common::smart_http::{commit, written};
pub(crate) use crate::common::state_host::Host;
use crate::common::state_host::answer;
use crate::common::{Fixture, StateHome as _, batten, git_in, scratch, stdout};
use batten::fsio::files::Disk;
use batten::land::receipts;
use batten::lease;
use batten_facts::unit_store::OnDisk;

/// Any URL: the stand-in answers every call, so the host is never resolved.
const REMOTE: &str = "https://state.invalid/owner/state";

/// The fixture's committed config: the receipt check, and an `[attribution]`
/// table so a publish can name its producer (row §5).
const CONFIG: &str = "version = 1\n\n[receipt]\nverified_by = [\"verify\"]\n\n\
                      [attribution]\nidentity_deny = ['@noreply\\.example>$']\n\
                      trailer_deny = ['^Fixture-Vendor:']\nbody_deny = ['fixture advert']\n";

/// The producer every library-level publish names.
const PRODUCER: &str = "Fixture Producer <producer@example.com>";

/// The branch every library-level case keys its ref and its claim on.
const BRANCH: &str = "work";

/// Answer one smart-HTTP call from the bare repository at `bare`.
fn serve(bare: &Path, call: &batten::fetch::Call<'_>) -> batten::fetch::Response {
    batten::fetch::Response {
        status: 200,
        body: answer(bare, call.url, call.body.unwrap_or_default()),
        headers: Vec::new(),
    }
}

/// The bare repository at `bare` stood up as the remote of the runs handed
/// the forge value this returns, calling `before` with each call first.
///
/// THE RUN'S, NEVER THE PROCESS'S (AU27): a process-wide stand-in answered
/// every run in the process, so two cases' stores at once were one store.
fn stand_up(
    bare: PathBuf,
    before: impl Fn(&batten::fetch::Call<'_>) + Send + Sync + 'static,
) -> batten::rest::Fixture {
    batten::rest::Fixture::live().with_answering(batten::fetch::Answering::by(Box::new(
        move |calls| {
            Ok(calls
                .iter()
                .map(|call| {
                    before(call);
                    serve(&bare, call)
                })
                .collect())
        },
    )))
}

/// The in-process door, its run reading `forge` ([`stand_up`]'s, AU27).
fn door(forge: &batten::rest::Fixture) -> crate::common::Batten {
    let mut door = batten();
    door.forge(forge);
    door
}

/// An empty bare repository standing in for the state repository.
pub(crate) fn state_repo(case: &str) -> PathBuf {
    let bare = scratch(&format!("{case}-state-git")).join("state.git");
    std::fs::create_dir_all(&bare).unwrap();
    git_in(&bare, &["init", "--bare", "-q"]);
    bare
}

/// The first clone: a committed config, one commit, `origin/main` at it.
fn first_clone(case: &str) -> PathBuf {
    let dir = Fixture::at(scratch(&format!("{case}-one")).join("one"))
        .config(CONFIG)
        .file("src.rs", "fn main() {}\n")
        .git()
        .base_commit()
        .build();
    crate::common::set_ref(&dir, "refs/remotes/origin/main", "HEAD");
    dir
}

/// A second clone of `first` at the same HEAD, with its own `origin/main`.
fn second_clone(case: &str, first: &Path) -> PathBuf {
    let dir = scratch(&format!("{case}-two")).join("two");
    git_in(
        first,
        &[
            "clone",
            "-q",
            first.to_str().unwrap(),
            dir.to_str().unwrap(),
        ],
    );
    dir
}

/// This clone's canonical receipt store under `state`.
fn receipts_dir(state: &Path, repo: &Path) -> PathBuf {
    batten::state::repo_state_dir_under(state, repo)
        .unwrap()
        .join("receipts")
}

/// This clone's carried stores under `state`.
fn stores(state: &Path, repo: &Path) -> receipts::Stores {
    batten::receipt_stores(
        &batten::state::repo_state_dir_under(state, repo).unwrap(),
        &repo.join(".git"),
    )
}

pub(crate) fn record(forge: &batten::rest::Fixture, repo: &Path, state: &Path, check: &str) {
    let output = door(forge)
        .args(["receipt", "record", check])
        .current_dir(repo)
        .state_dir(state)
        .streamed_output()
        .expect("run batten receipt record");
    assert!(output.status.success(), "record {check}: {output:?}");
}

/// `receipt status <check>`'s exit and line, from the compiled binary.
fn status(
    forge: &batten::rest::Fixture,
    repo: &Path,
    state: &Path,
    check: &str,
) -> (Option<i32>, String) {
    let output = door(forge)
        .args(["receipt", "status", check])
        .current_dir(repo)
        .state_dir(state)
        .streamed_output()
        .expect("run batten receipt status");
    (output.status.code(), stdout(&output))
}

/// Publish `repo`'s local set to `name`.
fn publish(
    forge: &batten::rest::Fixture,
    repo: &Path,
    state: &Path,
    name: &str,
    seconds: i64,
) -> receipts::Moved {
    let local = receipts::local_set(&batten::fsio::files::Disk, &stores(state, repo), BRANCH);
    let local = receipts::produced_by(&local, PRODUCER).expect("a producer");
    receipts::publish(
        (&batten::loader::config::ParseCache::off(), forge),
        REMOTE,
        &repo.join(".git"),
        name,
        BRANCH,
        &local,
        seconds,
    )
    .expect("publish")
}

/// Pull `name` into `repo`.
fn pull(forge: &batten::rest::Fixture, repo: &Path, state: &Path, name: &str) -> receipts::Moved {
    let head = crate::common::head(repo).trim().to_owned();
    receipts::pull(
        (&batten::loader::config::ParseCache::off(), forge),
        REMOTE,
        &repo.join(".git"),
        name,
        BRANCH,
        &stores(state, repo),
        &head,
    )
    .expect("pull")
}

/// Fails by: the published class keeping the git-dir conjunct
/// (`published-receipt-gitdir-required`), so a receipt pulled into a second
/// clone still reads `missing`.
#[test]
fn a_published_receipt_pulled_into_a_second_clone_is_valid() {
    let case = "receipt-publish-second-clone";
    let bare = state_repo(case);
    let forge = stand_up(bare.clone(), |_| {});
    let one = first_clone(case);
    let two = second_clone(case, &one);
    let (state_one, state_two) = (
        scratch(&format!("{case}-state-1")).join("state-1"),
        scratch(&format!("{case}-state-2")).join("state-2"),
    );
    let name = receipts::reference("work").unwrap();

    record(&forge, &one, &state_one, "verify");
    assert_eq!(
        status(&batten::rest::Fixture::live(), &one, &state_one, "verify").0,
        Some(0)
    );
    let (code, line) = status(&forge, &two, &state_two, "verify");
    assert_eq!(code, Some(2), "nothing pulled yet: {line}");
    assert!(line.ends_with(" missing\n"), "{line}");

    let published = publish(&forge, &one, &state_one, &name, 1_700_000_000);
    assert!(
        published.count >= 2,
        "the statement and its compat file: {published:?}"
    );
    let pulled = pull(&forge, &two, &state_two, &name);
    assert_eq!(pulled.commit, published.commit);
    assert!(pulled.count >= 1, "{pulled:?}");

    let (code, line) = status(&forge, &two, &state_two, "verify");
    assert_eq!(code, Some(0), "the pulled receipt answers: {line}");
    assert!(line.ends_with(" valid\n"), "{line}");
    // The verb that reads the compatibility layout agrees, from the same pull.
    let verified = door(&forge)
        .args(["receipt", "verified"])
        .current_dir(&two)
        .state_dir(&state_two)
        .streamed_output()
        .unwrap();
    assert!(verified.status.success(), "{verified:?}");
}

/// A VERIFY RECEIPT CROSSES AS ITS SLOT ROW ALONE (CLOUD-1544): published and
/// pulled through the shared store, with no branch ref, it answers `valid` in a
/// second clone, judged under the published bound because its recorded git
/// dir is the first clone's.
///
/// Fails by: the published arm reading only the branch ref's statement file,
/// so the pulled `CHECK_SLOT` row is never judged and the clone reads `missing`.
#[test]
fn a_slot_row_pulled_into_a_second_clone_is_valid_with_no_branch_ref() {
    let case = "receipt-slot-row-second-clone";
    let bare = state_repo(case);
    let forge = stand_up(bare.clone(), |_| {});
    let one = first_clone(case);
    let two = second_clone(case, &one);
    let (state_one, state_two) = (
        scratch(&format!("{case}-state-1")).join("state-1"),
        scratch(&format!("{case}-state-2")).join("state-2"),
    );
    record(&forge, &one, &state_one, "verify");
    assert_eq!(
        status(&batten::rest::Fixture::live(), &one, &state_one, "verify").0,
        Some(0)
    );
    {
        let writer = batten_facts::unit_store::open(&batten::record::units_path(&one).unwrap())
            .expect("the first clone's store");
        receipts::publish_rows(
            &batten::loader::config::ParseCache::off(),
            &forge,
            REMOTE,
            &one.join(".git"),
            &writer,
            1,
        )
        .expect("publish");
    }
    {
        let reader = batten_facts::unit_store::open(&batten::record::units_path(&two).unwrap())
            .expect("the second clone's store");
        receipts::pull_rows(
            &batten::loader::config::ParseCache::off(),
            &forge,
            REMOTE,
            &two.join(".git"),
            &reader,
        )
        .expect("pull");
    }
    let (code, line) = status(&forge, &two, &state_two, "verify");
    assert_eq!(code, Some(0), "the pulled slot row answers: {line}");
    assert!(line.ends_with(" valid\n"), "{line}");
}

/// Fails by: a publish setting the observed head as the new commit's parent
/// (`publish-chains-parent`), so the ref grows a history.
#[test]
fn every_publish_mints_a_parentless_commit() {
    let case = "receipt-publish-parentless";
    let bare = state_repo(case);
    let forge = stand_up(bare.clone(), |_| {});
    let one = first_clone(case);
    let state = scratch(&format!("{case}-state")).join("state");
    let name = receipts::reference("work").unwrap();

    record(&forge, &one, &state, "verify");
    let first = publish(&forge, &one, &state, &name, 1_700_000_000);
    record(&forge, &one, &state, "linear-check");
    let second = publish(&forge, &one, &state, &name, 1_700_000_100);
    assert_ne!(first.commit, second.commit, "a new receipt moves the ref");

    for commit in [&first.commit, &second.commit] {
        let parents = git_in(&bare, &["rev-list", "--parents", "-n", "1", commit]);
        assert_eq!(
            parents.split_whitespace().count(),
            1,
            "{commit} has a parent: {parents}"
        );
    }
    assert_eq!(
        git_in(&bare, &["rev-parse", &name]).trim(),
        second.commit,
        "the ref reads the last publish"
    );
    let listed = git_in(&bare, &["ls-tree", "-r", "--name-only", &name]);
    let statements = listed
        .lines()
        .filter(|path| path.starts_with("statement/"))
        .count();
    assert_eq!(statements, 2, "the union kept both checks: {listed}");
}

/// The anti-vacuity control: a published receipt minted under another
/// governing surface answers `missing`, so the published arm is not "any
/// pulled file is valid".
#[test]
fn a_published_receipt_under_another_epoch_is_missing() {
    let case = "receipt-publish-other-epoch";
    let bare = state_repo(case);
    let forge = stand_up(bare.clone(), |_| {});
    let one = first_clone(case);
    let two = second_clone(case, &one);
    let (state_one, state_two) = (
        scratch(&format!("{case}-state-1")).join("state-1"),
        scratch(&format!("{case}-state-2")).join("state-2"),
    );
    let name = receipts::reference("work").unwrap();

    record(&forge, &one, &state_one, "verify");
    // The epoch a different governing surface would have bound.
    for entry in std::fs::read_dir(receipts_dir(&state_one, &one)).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|ext| ext == "json") {
            let mut statement: batten_facts::json::Value =
                batten_facts::json::from_slice(&batten::fsio::stream::source_bytes(&path).unwrap())
                    .unwrap();
            statement["predicate"]["configEpoch"] = "0".repeat(64).into();
            std::fs::write(
                &path,
                batten_facts::json::to_vec_pretty(&statement).unwrap(),
            )
            .unwrap();
        }
    }
    publish(&forge, &one, &state_one, &name, 1_700_000_000);
    pull(&forge, &two, &state_two, &name);

    let (code, line) = status(&forge, &two, &state_two, "verify");
    assert_eq!(code, Some(2), "{line}");
    assert!(line.ends_with(" missing\n"), "{line}");
}

/// A rival publish landing between this publish's fetch and its swap: the swap
/// loses, the publish re-fetches, and the final tree is the union.
#[test]
fn a_lost_swap_retries_and_keeps_the_rivals_receipts() {
    let case = "receipt-publish-cas-loss";
    let bare = state_repo(case);
    let name = receipts::reference("work").unwrap();
    let rival = batten_base::fetch::Shared::new(false);
    let (bare_for_rival, name_for_rival) = (bare.clone(), name.clone());
    let forge = stand_up(bare.clone(), move |call| {
        if call.url.ends_with("/git-receive-pack") && !rival.replace(true) {
            // Another session's set, swapped in by git itself: a step receipt
            // and the producer entry every published blob carries (row §5).
            let bare = &bare_for_rival;
            let blob = |bytes: &[u8]| {
                written(
                    bare,
                    &[lease::hashed(lease::ObjectKind::Blob, bytes.to_vec()).unwrap()],
                )
            };
            let tree = |entries: &[(&str, String, bool)]| {
                let entries: Vec<lease::TreeEntry> = entries
                    .iter()
                    .map(|(name, id, is_tree)| ((*name).to_owned(), id.clone(), *is_tree))
                    .collect();
                written(bare, &[lease::tree_object(&entries).unwrap()])
            };
            let receipt = blob(b"base x\n");
            let producer = blob(b"Rival Producer <rival@example.com>\n");
            let kind = tree(&[("step.rival.x", receipt, false)]);
            let producers = tree(&[("compat.step.rival.x", producer, false)]);
            let root = tree(&[("compat", kind, true), ("producer", producers, true)]);
            let commit = commit(bare, &root, &[], ("rival", "rival@localhost"), "rival");
            batten::gitwrite::set_ref(
                &batten_ambient::host::current().unwrap_or_default(),
                bare,
                &name_for_rival,
                &commit,
            )
            .unwrap();
        }
    });
    let one = first_clone(case);
    let state = scratch(&format!("{case}-state")).join("state");
    record(&forge, &one, &state, "verify");

    let published = publish(&forge, &one, &state, &name, 1_700_000_000);
    assert_eq!(
        git_in(&bare, &["rev-parse", &name]).trim(),
        published.commit
    );
    let listed = git_in(&bare, &["ls-tree", "-r", "--name-only", &name]);
    assert!(
        listed.contains("compat/step.rival.x") && listed.contains("producer/compat.step.rival.x"),
        "the rival's receipt: {listed}"
    );
    assert!(
        listed.lines().any(|path| path.starts_with("statement/")),
        "this clone's receipt: {listed}"
    );
}

/// Fails by: an unset variable deriving, calling or writing anything.
#[test]
fn unset_is_off_and_writes_nothing() {
    let case = "receipt-publish-unset";
    let one = first_clone(case);
    let state = scratch(&format!("{case}-state")).join("state");
    for verb in ["publish", "pull"] {
        let output = batten()
            .args(["receipt", verb])
            .current_dir(&one)
            .state_dir(&state)
            .streamed_output()
            .unwrap();
        assert_eq!(output.status.code(), Some(0), "{verb}: {output:?}");
        assert_eq!(stdout(&output), "off\n", "{verb}");
    }
    assert!(!state.exists(), "off must leave no trace");
}

/// Fails by: a project with no `http(s)` origin being taken as a remote.
#[test]
fn a_local_path_origin_is_refused_never_a_verdict() {
    let case = "receipt-publish-local-origin";
    let one = first_clone(case);
    git_in(&one, &["remote", "add", "origin", "/srv/git/widgets.git"]);
    let output = batten()
        .args(["receipt", "publish"])
        .current_dir(&one)
        .env(batten::session::STATE_REPO_ENV, "owner/state")
        .state_dir(&scratch(&format!("{case}-state")).join("state"))
        .streamed_output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(stdout(&output), "no-http-origin\n");
}

// ---------------------------------------------------------------------------
// The compiled verbs against a real remote (CLOUD-1544 §7, review finding 3).
//
// The cases above drive the library in-process, because a forge's stand-in is
// a value the compiled binary is never handed. These drive `batten receipt
// publish` and `pull` themselves: a loopback HTTPS host whose certificate only a
// fixture CA signs (named to the binary by `SSL_CERT_FILE`) answers smart-HTTP
// with `common::smart_http`'s in-process upload-pack and receive-pack over
// local bare repositories. So the environment read, the branch-derived ref, the
// producer read off `[attribution]` and the publish/pull dispatch are all the
// binary's, and swapping the two dispatch arms turns the first case red.
// ---------------------------------------------------------------------------

/// The repository path origin names on the loopback host.
pub(crate) const ORIGIN_PATH: &str = "owner/repo";
/// The repository path `BATTEN_STATE_REPO` names on the loopback host.
pub(crate) const STATE_PATH: &str = "owner/state";

/// A clone on branch `work` whose origin is `host`'s `owner/repo`.
pub(crate) fn wired_clone(case: &str, host: &Host) -> PathBuf {
    let dir = first_clone(case);
    crate::common::branch_here(&dir, "work");
    git_in(
        &dir,
        &[
            "remote",
            "add",
            "origin",
            &format!("{}/{ORIGIN_PATH}", host.base),
        ],
    );
    dir
}

/// A second clone of `first`, rewired to `host`'s origin.
pub(crate) fn wired_second(case: &str, first: &Path, host: &Host) -> PathBuf {
    let dir = second_clone(case, first);
    git_in(
        &dir,
        &[
            "remote",
            "set-url",
            "origin",
            &format!("{}/{ORIGIN_PATH}", host.base),
        ],
    );
    dir
}

/// [`wired_second`], cloned with `how` (conformance E11): `["--depth", "1"]`
/// for a shallow clone, `["--filter=blob:none"]` for one without blobs. Over
/// `file://`, since a local path clone ignores both; the source allows filters.
pub(crate) fn wired_second_as(case: &str, first: &Path, host: &Host, how: &[&str]) -> PathBuf {
    let dir = scratch(&format!("{case}-two")).join("two");
    git_in(first, &["config", "uploadpack.allowFilter", "true"]);
    let url = format!("file://{}", first.display());
    let mut args = vec!["clone", "-q"];
    args.extend_from_slice(how);
    args.extend([url.as_str(), dir.to_str().unwrap()]);
    git_in(first, &args);
    git_in(
        &dir,
        &[
            "remote",
            "set-url",
            "origin",
            &format!("{}/{ORIGIN_PATH}", host.base),
        ],
    );
    dir
}

/// `batten receipt <verb>` in `repo`, the compiled binary, against `host` with
/// `BATTEN_STATE_REPO` set to `state_repo`.
pub(crate) fn verb(
    repo: &Path,
    state: &Path,
    host: &Host,
    state_repo: &str,
    verb: &str,
) -> std::process::Output {
    // IN THIS PROCESS (CLOUD-3135): the store answers in memory on this
    // process's threads (`state_host::memory_host`), which a spawned engine
    // never reaches.
    // THE SLOT IS THE CASE'S, NEVER THE HARNESS'S: unstated, the first slot is
    // a hash of the process's command line, which in process is the test
    // runner's own, so which slot a publish took followed the runner and its
    // filter (`06` under the lap, `0e` under a filtered nextest run).
    crate::common::in_process()
        .forge(host.forge())
        .args(["receipt", verb])
        .current_dir(repo)
        .env(batten::land::receipts::SLOT_ENV, "6")
        .env(batten::session::STATE_REPO_ENV, state_repo)
        .env("SSL_CERT_FILE", &host.ca)
        .env("NO_PROXY", "127.0.0.1")
        .env("no_proxy", "127.0.0.1")
        .env("GIT_AUTHOR_NAME", "Fixture Producer")
        .env("GIT_AUTHOR_EMAIL", "producer@example.com")
        .env("GIT_COMMITTER_NAME", "Fixture Producer")
        .env("GIT_COMMITTER_EMAIL", "producer@example.com")
        .state_dir(state)
        .streamed_output()
        .expect("run batten receipt")
}

/// Fails by: the dispatch arms swapped (`Publish => …(false…)`), the branch
/// ref derived from anything but HEAD's branch, or the producer missing from
/// the published tree. The compiled `publish` puts the ref in the STATE
/// repository and nowhere else; the compiled `pull` makes the second clone's
/// `receipt status` answer `valid`.
/// THE STORE FAKE'S CONTRACT CASE (rules/rust.md, the trophy's e2e tier): one
/// recorded receipt published through the real loopback TLS host
/// (`https_host`) and through the in-memory one (`memory_host`), and both
/// state repositories hold the same refs carrying the same paths. Every case
/// on `memory_host` leans on this one; it is the only one in this file paying
/// a socket and a certificate.
///
/// THE WHOLE EXCHANGE IS HELD, NOT ONLY ITS RESULT: per scenario, the exit
/// code, the request log (each service and path, the case name normalized
/// out) and the stored refs must agree, and the real side's exchange is
/// pinned by snapshot, so drift on EITHER side fails here rather than leaving
/// every memory-host case green over a stale fake. A faulted push is one of
/// the scenarios: the cases that hold or fail a push lean on the fake's
/// fault answering as the real host's does.
///
/// Fails by: the in-memory host answering a request the real one would not,
/// or the reverse, so a case green over memory proves nothing over the wire.
// PROCESS-BOUNDARY: the real host's TLS socket is the reference the fake is held to.
// CONTRACT: memory_host
#[test]
fn the_in_memory_store_holds_what_the_real_one_does() {
    use crate::common::state_host::Fault;
    type Exchange = (Option<i32>, Vec<String>, Vec<(String, Vec<String>)>);
    // THE VERB AND THE SERVICE A FAULT LANDS ON: `publish` pushes
    // (receive-pack), `pull` reads (the upload-pack advertisement); the
    // conformance cases fault both (T1, T2, T4), so the contract holds both.
    let publish_through = |case: &str,
                           real: bool,
                           (verb_name, service, fault): (&str, &'static str, Option<Fault>)|
     -> Exchange {
        let (origin, state_git) = (state_repo(&format!("{case}-origin")), state_repo(case));
        let repos = vec![(ORIGIN_PATH, origin), (STATE_PATH, state_git.clone())];
        // PROCESS-BOUNDARY: the contract's real side, the socket the in-memory host is held to.
        let host = if real {
            crate::common::state_host::https_host(case, repos)
        } else {
            crate::common::state_host::memory_host(case, repos)
        };
        let one = wired_clone(case, &host);
        let state = scratch(&format!("{case}-state")).join("state");
        record(host.forge(), &one, &state, "verify");
        // THE DRAINER SETTLES FIRST: the store slot it pushes in the background
        // and the verb's own push otherwise race to the host, so the request
        // order, and which push a fault lands on, followed timing on both
        // hosts alike. Settled, only the verb's push is held to the fault.
        batten::land::receipts::join();
        let before = host.requests().len();
        if let Some(fault) = fault {
            host.fault_on(service, fault);
        }
        let published = verb(&one, &state, &host, STATE_PATH, verb_name);
        // AND SETTLES AFTER (18 Dec): a drainer the verb started kept calling
        // the store after it returned, so the requests read below counted it
        // or not by timing (the real side saw one read, then two, run to run).
        // ITS OWN, NOT THE PROCESS SCOPE'S: a full `join` also made a pass for
        // the scope outside any run, which reads the host's own
        // `BATTEN_STATE_REPO` (set in a container, unset in CI).
        batten::land::receipts::join_ended();
        let code = published.status.code();
        let requests = host.requests()[before..]
            .iter()
            .map(|target| target.replace(case, "<case>"))
            .collect();
        // EACH SIDE'S OWN HEAD READ AS `<head>`: the two clones are committed
        // a moment apart, so their SHAs differ whenever a second ticks between
        // them; what the fake is held to is which rows land, not the clock.
        let head = git_in(&one, &["rev-parse", "HEAD"]);
        let head = head.trim();
        // AND ITS HEX FORM: a slot row's key is the hex of a key ending in the
        // head, so the two clones' rows differed only by their commit times.
        let hex_head = head.bytes().fold(String::new(), |mut hex, byte| {
            use std::fmt::Write as _;
            let _ = write!(hex, "{byte:02x}");
            hex
        });
        let refs = git_in(&state_git, &["for-each-ref", "--format=%(refname)"]);
        let stored = refs
            .lines()
            .map(|name| {
                let paths = git_in(&state_git, &["ls-tree", "-r", "--name-only", name]);
                let paths = paths.lines().map(|path| {
                    path.replace(head, "<head>")
                        .replace(&hex_head, "<hex head>")
                });
                (name.to_owned(), paths.collect())
            })
            .collect();
        (code, requests, stored)
    };
    let mut pinned = Vec::new();
    for (scenario, call) in [
        ("clean", ("publish", PUSH, None)),
        ("push-fails", ("publish", PUSH, Some(Fault::Fail))),
        ("read-fails", ("pull", READ, Some(Fault::Fail))),
    ] {
        let real = publish_through(&format!("store-contract-{scenario}-real"), true, call);
        let fake = publish_through(&format!("store-contract-{scenario}-memory"), false, call);
        assert!(
            real.1.iter().any(|request| request.ends_with(call.1)),
            "{scenario}: the real host received the call the fault is on"
        );
        assert_eq!(
            fake, real,
            "{scenario}: the in-memory store answers as the real one does"
        );
        pinned.push(format!(
            "{scenario}: exit {:?}\n{}\nrefs {:?}",
            real.0,
            real.1.join("\n"),
            real.2
        ));
    }
    for (scenario, verb_name, service) in
        [("push-held", "publish", PUSH), ("read-held", "pull", READ)]
    {
        let (real, fake) = (
            held_call(verb_name, service, true),
            held_call(verb_name, service, false),
        );
        assert_eq!(
            fake, real,
            "{scenario}: a held call leaves each store the same"
        );
        pinned.push(format!("{scenario}: refs {real:?}"));
    }
    insta::assert_snapshot!(pinned.join("\n\n"));
}

/// A DRAINER PUBLISHES ONLY WHERE ITS RUN SAID (AU14): the process around a
/// verb names another state repository, as a cloud container's environment
/// does, and nothing the verb's drainer does reaches it, before the verb
/// returns or after.
///
/// Fails by: a read on the drainer's path (the claim lookup) arming a second
/// drainer under the scope in force once the verb's run ended, which publishes
/// to the surrounding process's repository (18 Dec: every run in a container
/// with `BATTEN_STATE_REPO` set, none in CI).
#[test]
fn a_drainer_never_publishes_to_the_surrounding_processs_state_repo() {
    const ELSEWHERE: &str = "elsewhere/not-this-case";
    let case = "drainer-own-run";
    let (origin, state_git) = (state_repo(&format!("{case}-origin")), state_repo(case));
    let host = crate::common::state_host::memory_host(
        case,
        vec![(ORIGIN_PATH, origin), (STATE_PATH, state_git)],
    );
    let one = wired_clone(case, &host);
    let state = scratch(&format!("{case}-state")).join("state");
    let surrounding =
        batten_ambient::host::HostEnv::default().set(batten::session::STATE_REPO_ENV, ELSEWHERE);
    batten_ambient::host::with_env(surrounding, || {
        record(host.forge(), &one, &state, "verify");
        batten::land::receipts::join();
        // THE PULL'S READ FAILS, as the store contract's read-fails does:
        // that pull leaves its drainer publishing after it returns, which is
        // where the claim lookup armed the second drainer.
        host.fault_on(READ, crate::common::state_host::Fault::Fail);
        let pulled = verb(&one, &state, &host, STATE_PATH, "pull");
        assert_eq!(
            pulled.status.code(),
            Some(3),
            "the faulted pull: {pulled:?}"
        );
        batten::land::receipts::join_ended();
    });
    let strays: Vec<String> = host
        .requests()
        .into_iter()
        .filter(|target| target.contains(ELSEWHERE))
        .collect();
    assert_eq!(
        strays,
        Vec::<String>::new(),
        "no call reached the surrounding repository"
    );
    assert!(
        host.requests()
            .iter()
            .any(|target| target.starts_with(&format!("/{STATE_PATH}/"))),
        "the verbs reached their own repository"
    );
}

/// The contract's held-push scenario: the real host reads the swap and never
/// answers, and the publisher is killed there; the in-memory host's held
/// reply stops the in-process publisher at the same moment. What each store
/// then holds must agree, or every case that stops a push on `memory_host`
/// proves nothing about a kill on the wire. The store's refs, after.
/// MAIN'S TAIL, IN PROCESS AS SPAWNED (17 Dec): a verb that arms the drainer
/// prints `step counters` after it, both ways. The door skipped it, so every
/// in-process lap read `unpushed` as absent (conformance X7's K3); the door's
/// contract case (`an_in_process_call_answers_as_the_spawn_it_replaces`)
/// used a verb that never arms it.
///
/// Fails by: `batten::finish_run` dropped from the door or from `main`.
// PROCESS-BOUNDARY: the spawned binary is the reference the door is held to.
#[test]
fn the_door_prints_what_main_prints_after_its_verb() {
    use crate::common::{StateHome as _, in_process, spawned_batten, stderr};
    let counters = |output: &std::process::Output| -> Vec<String> {
        stderr(output)
            .lines()
            .filter(|line| line.starts_with("step counters"))
            .map(str::to_owned)
            .collect()
    };
    let publish = |real: bool| {
        let case = if real {
            "door-tail-spawned"
        } else {
            "door-tail-in-process"
        };
        let repos = vec![
            (ORIGIN_PATH, state_repo(&format!("{case}-origin"))),
            (STATE_PATH, state_repo(case)),
        ];
        // The spawned side needs a socket, since a child cannot see an
        // in-process stand-in. The in-process side takes `memory_host`, which
        // `the_in_memory_store_holds_what_the_real_one_does` holds to that socket.
        // PROCESS-BOUNDARY: the contract's real side, the spawned door's host.
        let host = if real {
            crate::common::state_host::https_host(case, repos)
        } else {
            crate::common::state_host::memory_host(case, repos)
        };
        let one = wired_clone(case, &host);
        let state = scratch(&format!("{case}-state")).join("state");
        let env = [
            (
                batten::session::STATE_REPO_ENV,
                std::ffi::OsString::from(STATE_PATH),
            ),
            ("SSL_CERT_FILE", host.ca.clone().into_os_string()),
            ("NO_PROXY", "127.0.0.1".into()),
            ("no_proxy", "127.0.0.1".into()),
        ];
        if real {
            // PROCESS-BOUNDARY: a held or killed lap, or the real host's spawned side, is the subject
            let mut spawned = spawned_batten();
            spawned
                .args(["receipt", "publish"])
                .current_dir(&one)
                .envs(env)
                .state_dir(&state);
            spawned.streamed_output().expect("publish, spawned")
        } else {
            in_process()
                .forge(host.forge())
                .args(["receipt", "publish"])
                .current_dir(&one)
                .envs(env)
                .state_dir(&state)
                .streamed_output()
                .expect("publish, in process")
        }
    };
    let (spawned, in_process) = (publish(true), publish(false));
    assert!(
        !counters(&spawned).is_empty(),
        "the binary prints its counters\n{}",
        stderr(&spawned)
    );
    assert_eq!(counters(&in_process), counters(&spawned));
}

/// The store's push service, which `publish` calls.
const PUSH: &str = "/git-receive-pack";
/// The store's read advertisement, which `pull` calls.
const READ: &str = "info/refs?service=git-upload-pack";

fn held_call(verb_name: &str, service: &'static str, real: bool) -> Vec<String> {
    use crate::common::state_host::Fault;
    {
        let case = format!(
            "store-contract-held-{verb_name}-{}",
            if real { "real" } else { "memory" }
        );
        let case = case.as_str();
        let (origin, state_git) = (state_repo(&format!("{case}-origin")), state_repo(case));
        let repos = vec![(ORIGIN_PATH, origin), (STATE_PATH, state_git.clone())];
        // PROCESS-BOUNDARY: the contract's real side, the socket the in-memory host is held to.
        let host = if real {
            crate::common::state_host::https_host(case, repos)
        } else {
            crate::common::state_host::memory_host(case, repos)
        };
        let one = wired_clone(case, &host);
        let state = scratch(&format!("{case}-state")).join("state");
        record(host.forge(), &one, &state, "verify");
        // As in the contract's other scenarios: the drainer settled, so the
        // held push is the verb's own.
        batten::land::receipts::join();
        host.fault_on(service, Fault::NeverAnswer);
        if real {
            // PROCESS-BOUNDARY: the real kill on a held socket the fake's stop stands for.
            let mut child = crate::common::spawned_batten()
                .args(["receipt", verb_name])
                .current_dir(&one)
                .env(batten::session::STATE_REPO_ENV, STATE_PATH)
                .env("SSL_CERT_FILE", &host.ca)
                .env("NO_PROXY", "127.0.0.1")
                .env("no_proxy", "127.0.0.1")
                .state_dir(&state)
                .spawn()
                .expect("start the publish");
            host.await_request(service);
            child.kill().expect("SIGKILL the held call");
            child.wait().expect("reap the held call");
        } else {
            let stopped = crate::common::state_host::held(|| {
                verb(&one, &state, &host, STATE_PATH, verb_name)
            });
            assert!(
                stopped.is_err(),
                "the in-process {verb_name} stopped on its held {service}"
            );
        }
        git_in(&state_git, &["for-each-ref", "--format=%(refname)"])
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

#[test]
fn the_compiled_verbs_publish_and_pull_through_a_real_remote() {
    let case = "receipt-publish-binary";
    let (origin, state_git) = (state_repo(&format!("{case}-origin")), state_repo(case));
    let host = crate::common::state_host::memory_host(
        case,
        vec![
            (ORIGIN_PATH, origin.clone()),
            (STATE_PATH, state_git.clone()),
        ],
    );
    let one = wired_clone(case, &host);
    let two = wired_second(case, &one, &host);
    let (state_one, state_two) = (
        scratch(&format!("{case}-state-1")).join("state-1"),
        scratch(&format!("{case}-state-2")).join("state-2"),
    );
    record(host.forge(), &one, &state_one, "verify");
    assert_eq!(
        status(&batten::rest::Fixture::live(), &two, &state_two, "verify").0,
        Some(2),
        "nothing pulled yet"
    );

    let published = verb(&one, &state_one, &host, STATE_PATH, "publish");
    assert_eq!(published.status.code(), Some(0), "{published:?}");
    let name = receipts::reference("work").unwrap();
    let line = stdout(&published);
    let head = git_in(&state_git, &["rev-parse", &name]).trim().to_owned();
    // ONE MUTATE REF FOR EVERY BRANCH (CLOUD-2973): never keyed to `work`.
    let mutate = receipts::MUTATE_SHARED;
    assert_eq!(
        line,
        format!("{name} {head} 2\n{mutate} {} 0\n", "0".repeat(40)),
        "statement + compat, and no mutate state to carry"
    );
    let listed = git_in(&state_git, &["ls-tree", "-r", "--name-only", &name]);
    let receipts_listed: Vec<&str> = listed
        .lines()
        .filter(|path| !path.starts_with("producer/"))
        .collect();
    assert_eq!(receipts_listed.len(), 2, "{listed}");
    for path in receipts_listed {
        let (kind, file) = path.split_once('/').unwrap();
        let producer = git_in(
            &state_git,
            &["show", &format!("{name}:producer/{kind}.{file}")],
        );
        assert_eq!(
            producer.trim_end(),
            "Fixture Producer <producer@example.com>",
            "{path}"
        );
    }
    assert!(
        git_in(&origin, &["for-each-ref"]).trim().is_empty(),
        "origin received nothing"
    );

    let pulled = verb(&two, &state_two, &host, STATE_PATH, "pull");
    assert_eq!(pulled.status.code(), Some(0), "{pulled:?}");
    assert!(
        stdout(&pulled).starts_with(&format!("{name} {head} ")),
        "{pulled:?}"
    );
    let (code, line) = status(host.forge(), &two, &state_two, "verify");
    assert_eq!(code, Some(0), "the pulled receipt answers: {line}");
    assert!(line.ends_with(" valid\n"), "{line}");
}

/// Fails by: a state repository naming origin's own repository in any
/// spelling reaching the transport (review finding 1). Every spelling exits
/// `1` with `state-repo-is-origin`, the host sees no request, and origin holds
/// no ref.
#[test]
fn the_compiled_publish_refuses_a_state_repo_that_is_origin() {
    let case = "receipt-publish-binary-is-origin";
    let origin = state_repo(&format!("{case}-origin"));
    let host = crate::common::state_host::memory_host(case, vec![(ORIGIN_PATH, origin.clone())]);
    let one = wired_clone(case, &host);
    let state = scratch(&format!("{case}-state")).join("state");
    record(host.forge(), &one, &state, "verify");
    let port_host = host.base.trim_start_matches("https://").to_owned();
    for spelling in [
        ORIGIN_PATH.to_owned(),
        "Owner/Repo".to_owned(),
        format!("{ORIGIN_PATH}.git"),
        format!("/{ORIGIN_PATH}/"),
        format!("{}/{ORIGIN_PATH}", host.base),
        format!("{}/Owner/Repo.git", host.base),
        format!("{port_host}/{ORIGIN_PATH}"),
    ] {
        for which in ["publish", "pull"] {
            let output = verb(&one, &state, &host, &spelling, which);
            assert_eq!(
                output.status.code(),
                Some(1),
                "{spelling} {which}: {output:?}"
            );
            assert_eq!(
                stdout(&output),
                "state-repo-is-origin\n",
                "{spelling} {which}"
            );
        }
    }
    assert!(host.requests().is_empty(), "{:?}", host.requests());
    assert!(git_in(&origin, &["for-each-ref"]).trim().is_empty());
}

/// Fails by: another branch's claim travelling on this branch's ref (review
/// finding 2). A claim `claim --adopt-from` deleted is never written back by a
/// pull — not even one an older engine already published, with its producer —
/// and the next publish prunes it from the ref.
#[test]
fn a_deleted_claim_stays_deleted() {
    let case = "receipt-publish-binary-claims";
    let (origin, state_git) = (state_repo(&format!("{case}-origin")), state_repo(case));
    let host = crate::common::state_host::memory_host(
        case,
        vec![(ORIGIN_PATH, origin), (STATE_PATH, state_git.clone())],
    );
    let one = wired_clone(case, &host);
    let two = wired_second(case, &one, &host);
    let (state_one, state_two) = (
        scratch(&format!("{case}-state-1")).join("state-1"),
        scratch(&format!("{case}-state-2")).join("state-2"),
    );
    let name = receipts::reference("work").unwrap();

    // What an older engine published: another branch's claim, with a producer.
    let bare = &state_git;
    let blob = |bytes: &[u8]| {
        written(
            bare,
            &[lease::hashed(lease::ObjectKind::Blob, bytes.to_vec()).unwrap()],
        )
    };
    let tree = |entries: &[(&str, String, bool)]| {
        let entries: Vec<lease::TreeEntry> = entries
            .iter()
            .map(|(name, id, is_tree)| ((*name).to_owned(), id.clone(), *is_tree))
            .collect();
        written(bare, &[lease::tree_object(&entries).unwrap()])
    };
    let claim = blob(b"branch other\n");
    let producer = blob(b"Fixture Producer <producer@example.com>\n");
    let compat = tree(&[("claim.other", claim, false)]);
    let producers = tree(&[("compat.claim.other", producer, false)]);
    let root = tree(&[("compat", compat, true), ("producer", producers, true)]);
    let commit = commit(bare, &root, &[], ("old", "old@localhost"), "older engine");
    batten::gitwrite::set_ref(
        &batten_ambient::host::current().unwrap_or_default(),
        bare,
        &name,
        &commit,
    )
    .unwrap();

    let compat_two = two.join(".git").join("batten-receipts");
    let pulled = verb(&two, &state_two, &host, STATE_PATH, "pull");
    assert_eq!(pulled.status.code(), Some(0), "{pulled:?}");
    assert!(
        !compat_two.join("claim.other").exists(),
        "another branch's claim was written back"
    );

    // This clone holds its own claim and another branch's; only its own travels,
    // and the older engine's entry is pruned.
    let compat_one = one.join(".git").join("batten-receipts");
    std::fs::create_dir_all(&compat_one).unwrap();
    std::fs::write(compat_one.join("claim.work"), "branch work\n").unwrap();
    std::fs::write(compat_one.join("claim.other"), "branch other\n").unwrap();
    let published = verb(&one, &state_one, &host, STATE_PATH, "publish");
    assert_eq!(published.status.code(), Some(0), "{published:?}");
    let listed = git_in(&state_git, &["ls-tree", "-r", "--name-only", &name]);
    assert!(listed.contains("compat/claim.work"), "{listed}");
    assert!(!listed.contains("claim.other"), "{listed}");

    let pulled = verb(&two, &state_two, &host, STATE_PATH, "pull");
    assert_eq!(pulled.status.code(), Some(0), "{pulled:?}");
    assert!(compat_two.join("claim.work").exists());
    assert!(!compat_two.join("claim.other").exists());
}

// ---------------------------------------------------------------------------
// The session-start row, withheld until a release ships the verb (CLOUD-2840).
// ---------------------------------------------------------------------------

/// Fails by: a session-start row or task reaching `receipt pull` while the
/// pinned engine has no such verb, so every session start runs a call the
/// installed engine cannot parse. The row and its task are withheld until the
/// pin names a release that carries it (step 14, CLOUD-2821), and `batten.toml`
/// keeps both verbatim for that commit to restore. Restoring them early turns
/// this red; restoring them with the pin bump is the moment to delete this case.
#[test]
fn the_session_row_is_withheld_until_a_release_ships_the_verb() {
    let config: toml::Value = toml::from_str(
        &batten::fsio::stream::source_text(crate::common::committed_config_file("receipt_publish"))
            .unwrap(),
    )
    .unwrap();
    let handlers = config["hook"]["handler"].as_array().unwrap();
    assert!(
        !handlers
            .iter()
            .any(|row| row["id"].as_str() == Some("session-receipts")),
        "the session-receipts row is withheld"
    );
    let manifest: toml::Value = toml::from_str(
        &batten::fsio::stream::source_text(crate::common::at_root("mise.toml")).unwrap(),
    )
    .unwrap();
    assert!(
        manifest["tasks"].get("session:receipts").is_none(),
        "the session:receipts task is withheld with its row"
    );
    let authority =
        batten::fsio::stream::source_text(crate::common::committed_config_file("receipt_publish"))
            .unwrap();
    assert!(
        authority.contains("# id = \"session-receipts\"")
            && authority.contains("# [tasks.\"session:receipts\"]"),
        "batten.toml keeps the row and the task verbatim for the restore"
    );
}

// ---------------------------------------------------------------------------
// THE CARRY IN THE LAND LOOP (CLOUD-1544 for #1276): a second container of the
// branch gains what the first proved, with no command of its own but the pull
// every lap and session start makes.
// ---------------------------------------------------------------------------

/// One step row over `input.txt`, keyed on the stub tool's version.
const STEP_ROW: &str =
    "\n[[step]]\nid = \"carried\"\ninputs = [\"input.txt\"]\ntools = [[\"toolv\"]]\n";

/// Write the step stubs into `dir/bin`: the tool the key reads and a command
/// that leaves a mark when it runs.
fn step_stubs(dir: &Path) {
    for (file, body) in [
        ("bin/toolv", "#!/bin/sh\necho tool-1.0\n"),
        ("bin/mark", "#!/bin/sh\necho ran >>bin/ran.log\n"),
    ] {
        crate::common::write(dir, file, body);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            std::fs::set_permissions(dir.join(file), std::fs::Permissions::from_mode(0o755))
                .unwrap();
        }
    }
}

/// `batten <args>` in `repo` as a container of the branch runs it: the state
/// repository set, `host` trusted, the step stubs first on `PATH`, and no CI.
fn in_container(repo: &Path, state: &Path, host: &Host, args: &[&str]) -> std::process::Output {
    in_container_naming(repo, state, host, STATE_PATH, args)
}

/// [`in_container`], with `BATTEN_STATE_REPO` set to `state_repo`.
fn in_container_naming(
    repo: &Path,
    state: &Path,
    host: &Host,
    state_repo: &str,
    args: &[&str],
) -> std::process::Output {
    let inherited = std::ffi::OsString::from(batten_ambient::host::var("PATH").unwrap_or_default());
    let path = std::env::join_paths(
        std::iter::once(repo.join("bin")).chain(std::env::split_paths(&inherited)),
    )
    .unwrap();
    // IN THIS PROCESS, as [`verb`]: the store answers in memory.
    crate::common::in_process()
        .forge(host.forge())
        .args(args)
        .current_dir(repo)
        .env("PATH", path)
        .env_remove("CI")
        .env_remove("BATTEN_STEP_RECEIPT_BYPASS")
        .env_remove("BATTEN_TASK_PID")
        .env(batten::session::STATE_REPO_ENV, state_repo)
        .env("SSL_CERT_FILE", &host.ca)
        .env("NO_PROXY", "127.0.0.1")
        .env("no_proxy", "127.0.0.1")
        .env("GIT_AUTHOR_NAME", "Fixture Producer")
        .env("GIT_AUTHOR_EMAIL", "producer@example.com")
        .env("GIT_COMMITTER_NAME", "Fixture Producer")
        .env("GIT_COMMITTER_EMAIL", "producer@example.com")
        .state_dir(state)
        .streamed_output()
        .unwrap()
}

/// Fails by: step receipts (`batten-records/step-receipts`) left out of the
/// carried set, `step run` not publishing when the step ends, or the pull not
/// materialising them. Container A runs a step, which publishes as it ends; a
/// fresh container B pulls and runs the same step: a HIT, its command never
/// run. A's claim travels with it and another branch's does not.
#[test]
fn a_second_container_hits_the_step_the_first_ran() {
    let case = "receipt-carry-step";
    let (origin, state_git) = (state_repo(&format!("{case}-origin")), state_repo(case));
    let host = crate::common::state_host::memory_host(
        case,
        vec![
            (ORIGIN_PATH, origin.clone()),
            (STATE_PATH, state_git.clone()),
        ],
    );
    let one = wired_clone(case, &host);
    crate::common::write(&one, "batten.toml", &format!("{CONFIG}{STEP_ROW}"));
    crate::common::write(&one, "input.txt", "one\n");
    crate::common::write(&one, ".gitignore", "bin/\n");
    crate::common::commit_all(&one, "a step");
    step_stubs(&one);
    // MINTED AS THE ENGINE MINTS (CLOUD-1544): the claim is a `claim` row
    // beside its file, and the row is what crosses to B.
    let claims = one.join(".git").join("batten-receipts");
    let mint = |branch: &str, id: &str| {
        let issue =
            batten::claim::Issue::parse(&batten_facts::json::json!({"id": id, "status": "Todo"}))
                .unwrap();
        batten::claim::mint(
            (&OnDisk, &Disk, &claims),
            branch,
            &[issue],
            &batten::claim::Verdict::default(),
            &batten::claim::Request::default(),
            None,
            "2026-12-05T00:00:00Z",
        )
        .unwrap();
    };
    mint("work", "CLOUD-1");
    mint("elsewhere", "CLOUD-2");
    let other = batten::claim::receipt_name("elsewhere");
    let two = wired_second(case, &one, &host);
    step_stubs(&two);
    let (state_one, state_two) = (
        scratch(&format!("{case}-state-1")).join("state-1"),
        scratch(&format!("{case}-state-2")).join("state-2"),
    );

    let ran = in_container(
        &one,
        &state_one,
        &host,
        &["step", "run", "carried", "--", "mark"],
    );
    assert_eq!(ran.status.code(), Some(0), "{ran:?}");
    assert_eq!(
        batten::fsio::stream::source_text(one.join("bin/ran.log"))
            .unwrap_or_default()
            .lines()
            .count(),
        1,
        "A ran the step"
    );
    // PUBLISHED, NEVER ON A BRANCH-NAMED REF (CLOUD-1544): no exit waits on
    // the drainer, so A publishes on purpose, as its lap's end does, and the
    // step's receipt is then in a slot of the shared store.
    let published = in_container(&one, &state_one, &host, &["receipt", "publish"]);
    assert!(published.status.code().is_some(), "{published:?}");
    let listed: String = slots_in(&state_git)
        .iter()
        .map(|slot| git_in(&state_git, &["ls-tree", "-r", "--name-only", slot]) + "\n")
        .collect();
    assert!(
        listed
            .lines()
            .any(|path| path.starts_with(&format!("{}/", batten_facts::unit_store::STEP))),
        "the step's row was published as it was written: {listed}\npublish said: {}{}",
        String::from_utf8_lossy(&published.stdout),
        String::from_utf8_lossy(&published.stderr),
    );

    let pulled = in_container(&two, &state_two, &host, &["receipt", "pull"]);
    assert_eq!(pulled.status.code(), Some(0), "{pulled:?}");
    let hit = in_container(
        &two,
        &state_two,
        &host,
        &["step", "run", "carried", "--", "mark"],
    );
    assert_eq!(hit.status.code(), Some(0), "{hit:?}");
    // A LINE, not the first: every step prints its counters before its
    // verdict (CLOUD-3044).
    assert!(
        String::from_utf8_lossy(&hit.stderr)
            .lines()
            .any(|line| line.starts_with("hit ")),
        "B hits: {hit:?}"
    );
    assert!(!two.join("bin/ran.log").exists(), "B never ran the command");
    let carried = two.join(".git").join("batten-receipts");
    assert_eq!(
        batten::claim::claimed_token(&OnDisk, &Disk, &carried, "work").as_deref(),
        Some("CLOUD-1"),
        "the branch's claim is honoured in B"
    );
    assert!(
        !carried.join(&other).exists(),
        "another branch's claim stays home"
    );
    assert!(
        git_in(&origin, &["for-each-ref"]).trim().is_empty(),
        "origin received nothing"
    );
}

/// A schema state directory holding `journal` and, when `sealed` is given, a
/// reach record sealed over it.
fn mutate_state(case: &str, journal: &str, sealed: Option<&str>) -> PathBuf {
    let dir = scratch(&format!("{case}-mutate")).join("schema");
    std::fs::create_dir_all(&dir).unwrap();
    batten::mutate::schema::journal(
        &batten_facts::unit_store::OnDisk,
        &dir.join("verdicts"),
        journal,
    )
    .unwrap();
    if let Some(sealed) = sealed {
        let reach = dir.join("reach");
        std::fs::create_dir_all(reach.join("one")).unwrap();
        std::fs::write(reach.join("one/case"), "one\tbin").unwrap();
        // PROVEN, so a pull merges it on its own proof (CLOUD-2970 part 7):
        // an unproven record is re-run, never carried.
        std::fs::write(
            reach.join("one/depends"),
            "Ffn_a\nT12\nPfrom seal_dir e t 1@1\n",
        )
        .unwrap();
        std::fs::write(reach.join("context.json"), "{}\n").unwrap();
        std::fs::write(reach.join("sealed"), sealed).unwrap();
    }
    dir
}

/// Fails by: the carry reading or writing the verdict journal through the disk
/// stores instead of the run's. A's journal is held only in A's in-memory
/// stores and reaches B's through the public publish and pull; the disk holds
/// neither.
#[test]
fn a_mutate_carry_moves_verdicts_between_the_runs_stores_alone() {
    let case = "mutate-carry-in-memory";
    let bare = state_repo(case);
    let forge = stand_up(bare.clone(), |_| {});
    let name = receipts::mutate_reference(BRANCH).unwrap();
    let one = first_clone(case);
    let a = Path::new("/memory/carry-a/schema");
    let held_a = std::sync::Arc::new(batten_facts::unit_store::InMemory::default());
    batten::mutate::schema::journal(&*held_a, &a.join("verdicts"), "k1\tcaught\tm1\n")
        .expect("A's journal is written");
    let cache_a = batten::loader::config::ParseCache::off().with_stores(held_a.clone());
    let first = receipts::publish_mutate(
        (&cache_a, &forge),
        REMOTE,
        &one.join(".git"),
        &name,
        a,
        PRODUCER,
        10,
    )
    .expect("publish");
    assert!(first.count > 0, "A's journal is carried: {first:?}");

    let two = second_clone(case, &one);
    let b = Path::new("/memory/carry-b/schema");
    let held_b = std::sync::Arc::new(batten_facts::unit_store::InMemory::default());
    let cache_b = batten::loader::config::ParseCache::off().with_stores(held_b.clone());
    let pulled =
        receipts::pull_mutate(&cache_b, &forge, REMOTE, &two.join(".git"), &name, b).expect("pull");
    assert_eq!(pulled.count, 1, "A's one line reaches B: {pulled:?}");
    assert_eq!(
        batten::mutate::schema::journal_text(&*held_b, &b.join("verdicts")),
        "k1\tcaught\tm1\n",
        "B's run's stores hold A's verdict"
    );
    assert!(
        !Path::new("/memory/carry-a").exists() && !Path::new("/memory/carry-b").exists(),
        "nothing reached the disk"
    );
}

/// Fails by: the journal or the reach record left out of the mutate carry, a
/// pull that rewrites the journal rather than appending, or one that unpacks
/// over a reach record already here. A's verdicts and its sealed reach record
/// reach B whole; a second publish of the same seal sends no second archive.
#[test]
fn the_verdict_journal_and_reach_record_reach_a_second_container() {
    let case = "receipt-carry-mutate";
    let bare = state_repo(case);
    let forge = stand_up(bare.clone(), |_| {});
    let name = receipts::mutate_reference(BRANCH).unwrap();
    let sealed = "a".repeat(64);
    let one = first_clone(case);
    let a = mutate_state(
        &format!("{case}-a"),
        "k1\tcaught\tm1\nk2\tmissed\tm2\n",
        Some(&sealed),
    );
    let first = receipts::publish_mutate(
        (&batten::loader::config::ParseCache::off(), &forge),
        REMOTE,
        &one.join(".git"),
        &name,
        &a,
        PRODUCER,
        10,
    )
    .expect("publish");
    assert_eq!(
        first.count, 3,
        "one chunk, one archive part, its stamp: {first:?}"
    );
    let again = receipts::publish_mutate(
        (&batten::loader::config::ParseCache::off(), &forge),
        REMOTE,
        &one.join(".git"),
        &name,
        &a,
        PRODUCER,
        11,
    )
    .expect("publish again");
    assert_eq!(again.commit, first.commit, "nothing new moves nothing");

    let two = second_clone(case, &one);
    let b = mutate_state(
        &format!("{case}-b"),
        "k3\tcaught\tm3\nk1\tcaught\tm1\n",
        None,
    );
    let pulled = receipts::pull_mutate(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &two.join(".git"),
        &name,
        &b,
    )
    .expect("pull");
    assert_eq!(
        pulled.count, 2,
        "one line appended, one proven record merged: {pulled:?}"
    );
    assert_eq!(
        batten::mutate::schema::journal_text(
            &batten_facts::unit_store::OnDisk,
            &b.join("verdicts")
        ),
        "k1\tcaught\tm1\nk2\tmissed\tm2\nk3\tcaught\tm3\n",
        "every line held, B's own kept"
    );
    assert_eq!(
        batten::fsio::stream::source_bytes(b.join("reach/one/depends")).ok(),
        batten::fsio::stream::source_bytes(a.join("reach/one/depends")).ok(),
        "A's proven record reaches B"
    );
    assert!(
        !b.join("reach/sealed").exists(),
        "a pulled seal is never kept: B seals what it verified itself"
    );

    let c = mutate_state(&format!("{case}-c"), "", Some(&"b".repeat(64)));
    receipts::pull_mutate(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &two.join(".git"),
        &name,
        &c,
    )
    .expect("pull over a record");
    assert_eq!(
        batten::fsio::stream::source_text(c.join("reach/sealed")).unwrap(),
        "b".repeat(64),
        "a reach record already here is never displaced"
    );
}

/// Fails by: a publish that does not re-read and re-union after a lost swap,
/// or additions computed once rather than against the ref it swaps. A second
/// container's publish lands between A's fetch and A's swap — a real publish
/// through the same transport — and both containers' verdicts are on the ref.
#[test]
fn two_concurrent_mutate_publishers_lose_nothing() {
    let case = "receipt-carry-concurrent";
    let bare = state_repo(case);
    let name = receipts::mutate_reference(BRANCH).unwrap();
    let one = first_clone(case);
    let two = second_clone(case, &one);
    let a = mutate_state(&format!("{case}-a"), "ka\tcaught\tma\n", None);
    let b = mutate_state(&format!("{case}-b"), "kb\tmissed\tmb\n", None);
    let rival = batten_base::fetch::Shared::new(false);
    let (bare_for_rival, name_for_rival) = (bare.clone(), name.clone());
    let forge = stand_up(bare.clone(), move |call| {
        if call.url.ends_with("/git-receive-pack") && !rival.replace(true) {
            let (bare, name, two, b) = (
                bare_for_rival.clone(),
                name_for_rival.clone(),
                two.clone(),
                b.clone(),
            );
            // ON A THREAD OF ITS OWN, because the transport stand-in is
            // per-thread: the rival serves the store through its own.
            let (_, ()) = batten_ambient::thread::both(
                move || {
                    let forge = stand_up(bare, |_| {});
                    receipts::publish_mutate(
                        (&batten::loader::config::ParseCache::off(), &forge),
                        REMOTE,
                        &two.join(".git"),
                        &name,
                        &b,
                        PRODUCER,
                        2,
                    )
                    .expect("the rival publishes")
                },
                || (),
            );
        }
    });
    receipts::publish_mutate(
        (&batten::loader::config::ParseCache::off(), &forge),
        REMOTE,
        &one.join(".git"),
        &name,
        &a,
        PRODUCER,
        1,
    )
    .expect("publish");

    let fresh = mutate_state(&format!("{case}-fresh"), "", None);
    let pulled = receipts::pull_mutate(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &one.join(".git"),
        &name,
        &fresh,
    )
    .expect("pull");
    let journal = batten::mutate::schema::journal_text(
        &batten_facts::unit_store::OnDisk,
        &fresh.join("verdicts"),
    );
    assert!(
        journal.contains("ka\tcaught\tma\n"),
        "A's verdict: {journal}"
    );
    assert!(
        journal.contains("kb\tmissed\tmb\n"),
        "the rival's verdict: {journal}"
    );
    assert_eq!(pulled.count, 2, "{pulled:?}");
}

/// Fails by: any publish — the receipt set's, the claim it carries, or the
/// mutate carry's — resolving to origin. The step-end publish runs with a
/// step receipt, a claim AND mutate state to carry, under every spelling of
/// origin's own repository; each says `state-repo-is-origin`, the step's own
/// verdict stands, and origin holds no ref of any kind afterwards. Origin is a
/// real repository on the same host, so a publish that resolved to it would
/// land there.
#[test]
fn no_publish_of_any_ref_reaches_origin() {
    let case = "receipt-carry-never-origin";
    let origin = state_repo(&format!("{case}-origin"));
    let host = crate::common::state_host::memory_host(case, vec![(ORIGIN_PATH, origin.clone())]);
    let one = wired_clone(case, &host);
    crate::common::write(&one, "batten.toml", &format!("{CONFIG}{STEP_ROW}"));
    crate::common::write(&one, "input.txt", "one\n");
    crate::common::write(&one, ".gitignore", "bin/\n");
    crate::common::commit_all(&one, "a step");
    step_stubs(&one);
    let claims = one.join(".git").join("batten-receipts");
    std::fs::create_dir_all(&claims).unwrap();
    std::fs::write(
        claims.join(batten::claim::receipt_name("work")),
        "CLOUD-1\nready-lint pass\n",
    )
    .unwrap();
    let state = scratch(&format!("{case}-state")).join("state");
    let schema = batten::state::repo_state_dir_under(&state, &one)
        .unwrap()
        .join("mutate")
        .join("schema");
    std::fs::create_dir_all(schema.join("reach")).unwrap();
    batten::mutate::schema::journal(
        &batten_facts::unit_store::OnDisk,
        &schema.join("verdicts"),
        "k\tcaught\tm\n",
    )
    .unwrap();
    std::fs::write(schema.join("reach/sealed"), "a".repeat(64)).unwrap();
    let port_host = host.base.trim_start_matches("https://").to_owned();
    let bare_host = port_host.split(':').next().unwrap().to_owned();
    for spelling in [
        ORIGIN_PATH.to_owned(),
        ORIGIN_PATH.to_uppercase(),
        format!("{ORIGIN_PATH}.git"),
        format!("/{ORIGIN_PATH}/"),
        format!("{}/{ORIGIN_PATH}", host.base),
        format!("{port_host}/{ORIGIN_PATH}"),
        format!("{bare_host}/{ORIGIN_PATH}"),
    ] {
        let ran = in_container_naming(
            &one,
            &state,
            &host,
            &spelling,
            &["step", "run", "carried", "--", "mark"],
        );
        assert_eq!(
            ran.status.code(),
            Some(0),
            "the step's verdict stands: {spelling}"
        );
        // NOTHING A STEP RUN WRITES IS PUBLISHED AT ITS END (CLOUD-1544): rows
        // go through the drainer, which is inert where the state repository
        // is origin, so the run says nothing about publishing. `receipt
        // publish` below still names the refusal, and origin holds nothing.
        let said = String::from_utf8_lossy(&ran.stderr);
        assert!(
            !said.contains("receipt publish: published"),
            "{spelling}: a run published: {ran:?}"
        );
        let published =
            in_container_naming(&one, &state, &host, &spelling, &["receipt", "publish"]);
        assert_eq!(
            published.status.code(),
            Some(1),
            "{spelling}: {published:?}"
        );
        assert_eq!(stdout(&published), "state-repo-is-origin\n", "{spelling}");
        assert!(
            git_in(&origin, &["for-each-ref"]).trim().is_empty(),
            "{spelling}: origin holds no receipt, claim or mutate ref"
        );
    }
    assert!(
        host.requests()
            .iter()
            .all(|path| !path.contains("receive-pack")),
        "no push of any ref was attempted: {:?}",
        host.requests()
    );
}

/// Fails by: a pack carrying one object twice. Every producer entry is the
/// same line, so a set of several receipts names one producer blob several
/// times; GitHub refuses that pack with a bare `ng <ref> failed` while a local
/// `receive-pack` accepts it, which is how it reached a real state repository
/// unseen (every publish from #1276's lap lost all four swaps). The stand-in
/// reads each pushed pack and counts its ids.
#[test]
fn a_published_pack_carries_each_object_once() {
    let case = "receipt-publish-unique-objects";
    let bare = state_repo(case);
    let packs = std::sync::Arc::new(batten_base::fetch::Shared::new(Vec::<Vec<String>>::new()));
    let seen = std::sync::Arc::clone(&packs);
    let forge = stand_up(bare.clone(), move |call| {
        if call.url.ends_with("/git-receive-pack") {
            let body = call.body.unwrap_or_default();
            let at = body
                .windows(4)
                .position(|window| window == b"PACK")
                .expect("a pack after the commands");
            let ids = batten::lease::objects_in(&body[at..])
                .expect("the pack reads")
                .into_iter()
                .map(|object| object.id)
                .collect();
            seen.borrow_mut().push(ids);
        }
    });
    let one = first_clone(case);
    let state = scratch(&format!("{case}-state")).join("state");
    let compat = one.join(".git").join("batten-receipts");
    std::fs::create_dir_all(&compat).unwrap();
    for n in 0..3 {
        std::fs::write(
            compat.join(format!("step.carried-{n}.{}", "0".repeat(8))),
            format!("pass {n}\n"),
        )
        .unwrap();
    }
    let name = receipts::reference(BRANCH).unwrap();
    let published = publish(&forge, &one, &state, &name, 1_700_000_000);
    assert_eq!(published.count, 3, "{published:?}");
    let packs = packs.borrow();
    assert!(!packs.is_empty(), "a pack was pushed");
    for ids in packs.iter() {
        let unique: std::collections::BTreeSet<&String> = ids.iter().collect();
        assert_eq!(unique.len(), ids.len(), "each object once: {ids:?}");
    }
}

/// Fails by: the session-start route stopping a session whose environment
/// names a state repository it cannot read. The host serves origin and refuses
/// the state path; `receipt pull --advisory` says one line and exits `0`, while
/// the plain verb, asked on purpose, still answers could-not-look (`3`).
#[test]
fn the_advisory_pull_never_stops_a_session_that_cannot_reach_the_state_repo() {
    let case = "receipt-pull-advisory-unreachable";
    let origin = state_repo(&format!("{case}-origin"));
    let host = crate::common::state_host::memory_host(case, vec![(ORIGIN_PATH, origin)]);
    let one = wired_clone(case, &host);
    let state = scratch(&format!("{case}-state")).join("state");

    let advisory = in_container(&one, &state, &host, &["receipt", "pull", "--advisory"]);
    assert_eq!(advisory.status.code(), Some(0), "{advisory:?}");
    let line = stdout(&advisory);
    assert_eq!(line.lines().count(), 1, "one line: {line}");
    assert!(line.starts_with("receipt pull: could not carry"), "{line}");

    let plain = in_container(&one, &state, &host, &["receipt", "pull"]);
    assert_eq!(plain.status.code(), Some(3), "{plain:?}");
}

// ---------------------------------------------------------------------------
// THE SHARED STORE (CLOUD-1544): rows publish into 16 slot refs and a pull
// takes the union of every slot.

/// A unit store of its own for `case`/`name`.
fn units_at(case: &str, name: &str) -> batten_facts::unit_store::Units {
    let path = scratch(&format!("{case}-{name}-units")).join("units.redb");
    batten_facts::unit_store::open(&path).unwrap()
}

/// The slot refs the state repository holds.
fn slots_in(bare: &Path) -> Vec<String> {
    git_in(
        bare,
        &[
            "for-each-ref",
            "--format=%(refname)",
            "refs/heads/batten/store/",
        ],
    )
    .lines()
    .map(str::to_owned)
    .collect()
}

/// The slot a writer in this process starts at.
fn own_slot() -> u8 {
    receipts::first_slot(&batten::loader::config::ParseCache::off())
}

/// Fails by: a publish replacing the slot's tree with its own rows (no union),
/// so the first writer's row is gone; or the producer pairing dropping every
/// row, so neither survives.
#[test]
fn two_writers_on_one_branch_both_survive() {
    let case = "store-two-writers";
    let bare = state_repo(case);
    let forge = stand_up(bare.clone(), |_| {});
    let one = first_clone(case);
    let two = second_clone(case, &one);
    let (a, b) = (units_at(case, "a"), units_at(case, "b"));
    a.put(batten_facts::unit_store::STEP, b"key-a", b"value-a", "c1")
        .unwrap();
    b.put(batten_facts::unit_store::STEP, b"key-b", b"value-b", "c1")
        .unwrap();
    receipts::publish_rows(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &one.join(".git"),
        &a,
        1,
    )
    .expect("publish a");
    receipts::publish_rows(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &one.join(".git"),
        &b,
        2,
    )
    .expect("publish b");
    let reader = units_at(case, "reader");
    let pulled = receipts::pull_rows(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &two.join(".git"),
        &reader,
    )
    .expect("pull");
    assert_eq!(pulled, 2, "both rows pulled");
    let step = batten_facts::unit_store::STEP;
    assert_eq!(
        reader.get(step, b"key-a").unwrap().as_deref(),
        Some(&b"value-a"[..])
    );
    assert_eq!(
        reader.get(step, b"key-b").unwrap().as_deref(),
        Some(&b"value-b"[..])
    );
    assert!(
        a.unexported(step).unwrap().is_empty(),
        "a published row is marked exported"
    );
}

/// A reader in the clone a writer published from pulls the writer's row: the
/// publish fetched the slot for its swap, which caches the slot's objects,
/// and a cached tip is not an imported one (CLOUD-3044, D14).
///
/// Fails by: the pull skipping a slot whose cached tip equals the remote's,
/// so a row the store holds never reaches a reader sharing the clone.
#[test]
fn a_reader_in_the_writers_clone_pulls_what_the_writer_published() {
    let case = "store-reader-in-writer-clone";
    let bare = state_repo(case);
    let forge = stand_up(bare.clone(), |_| {});
    let one = first_clone(case);
    let writer = units_at(case, "writer");
    writer
        .put(batten_facts::unit_store::STEP, b"key-w", b"value-w", "c1")
        .unwrap();
    receipts::publish_rows(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &one.join(".git"),
        &writer,
        1,
    )
    .expect("publish");
    let reader = units_at(case, "reader");
    let pulled = receipts::pull_rows(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &one.join(".git"),
        &reader,
    )
    .expect("pull");
    assert_eq!(pulled, 1, "the published row is pulled");
    assert_eq!(
        reader
            .get(batten_facts::unit_store::STEP, b"key-w")
            .unwrap()
            .as_deref(),
        Some(&b"value-w"[..])
    );
}

/// Fails by: a lost swap retrying the same slot, or giving up, so the writer's
/// row never reaches the store.
#[test]
fn a_writer_that_loses_the_swap_takes_the_next_slot() {
    let case = "store-lost-swap";
    let bare = state_repo(case);
    let one = first_clone(case);
    let two = second_clone(case, &one);
    let start = receipts::slot_ref(own_slot());
    // A rival's commit, moved onto the writer's first slot the moment its
    // push arrives, so that swap is refused.
    let empty = git_in(&bare, &["hash-object", "-t", "tree", "-w", "/dev/null"])
        .trim()
        .to_owned();
    let rival = git_in(
        &bare,
        &[
            "-c",
            "user.name=r",
            "-c",
            "user.email=r@example.com",
            "commit-tree",
            &empty,
            "-m",
            "rival",
        ],
    )
    .trim()
    .to_owned();
    let moved = std::sync::Arc::new(batten_base::fetch::Shared::new(false));
    let (hook_bare, hook_ref, hook_moved) = (bare.clone(), start.clone(), moved.clone());
    let forge = stand_up(bare.clone(), move |call| {
        if call.url.ends_with("/git-receive-pack") && !hook_moved.replace(true) {
            git_in(&hook_bare, &["update-ref", &hook_ref, &rival]);
        }
    });
    let writer = units_at(case, "writer");
    writer
        .put(batten_facts::unit_store::STEP, b"key-w", b"value-w", "c1")
        .unwrap();
    let published = receipts::publish_rows(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &one.join(".git"),
        &writer,
        1,
    )
    .expect("publish");
    assert!(moved.get(), "the rival moved the first slot");
    assert_eq!(
        published.reference,
        receipts::slot_ref(own_slot().wrapping_add(1)),
        "the writer took the next slot"
    );
    let reader = units_at(case, "reader");
    receipts::pull_rows(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &two.join(".git"),
        &reader,
    )
    .expect("pull");
    assert_eq!(
        reader
            .get(batten_facts::unit_store::STEP, b"key-w")
            .unwrap()
            .as_deref(),
        Some(&b"value-w"[..])
    );
    assert_eq!(
        slots_in(&bare).len(),
        2,
        "the rival's slot and the writer's"
    );
}

/// Fails by: a pull fetching a slot whose tip this clone already pulled, so a
/// session with nothing new still pays a fetch per slot.
///
/// THE FIRST PULL AFTER A PUBLISH FETCHES (CLOUD-3044): the slot is the union
/// of every writer's rows, and the publish imported none of them, so only a
/// pull marks the slot as pulled. The second pull is the one with nothing new.
#[test]
fn a_pull_of_slots_already_held_is_one_listing() {
    let case = "store-held-pull";
    let bare = state_repo(case);
    let calls = std::sync::Arc::new(batten_base::fetch::Shared::new(0_usize));
    let counted = calls.clone();
    let forge = stand_up(bare.clone(), move |_| counted.set(counted.get() + 1));
    let one = first_clone(case);
    let writer = units_at(case, "writer");
    writer
        .put(batten_facts::unit_store::STEP, b"key-h", b"value-h", "c1")
        .unwrap();
    receipts::publish_rows(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &one.join(".git"),
        &writer,
        1,
    )
    .expect("publish");
    receipts::pull_rows(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &one.join(".git"),
        &writer,
    )
    .expect("the first pull");
    calls.set(0);
    let pulled = receipts::pull_rows(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &one.join(".git"),
        &writer,
    )
    .expect("pull");
    assert_eq!(pulled, 0, "nothing new");
    assert_eq!(calls.get(), 1, "one listing and no fetch");
}

/// Fails by: the shared store keyed by branch, so a branch cut from the trunk
/// after a landing pulls nothing of the landed branch's rows.
#[test]
fn a_branch_cut_after_a_landing_reads_the_landed_rows() {
    let case = "store-branch-cut";
    let bare = state_repo(case);
    let forge = stand_up(bare.clone(), |_| {});
    let one = first_clone(case);
    let two = second_clone(case, &one);
    crate::common::branch_here(&two, "cut-after-landing");
    let writer = units_at(case, "writer");
    writer.set_origin("verify", BRANCH);
    writer
        .put(batten_facts::unit_store::STEP, b"key-l", b"value-l", "c1")
        .unwrap();
    receipts::publish_rows(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &one.join(".git"),
        &writer,
        1,
    )
    .expect("publish");
    let reader = units_at(case, "reader");
    reader.set_origin("verify", "cut-after-landing");
    receipts::pull_rows(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &two.join(".git"),
        &reader,
    )
    .expect("pull");
    assert_eq!(
        reader
            .get(batten_facts::unit_store::STEP, b"key-l")
            .unwrap()
            .as_deref(),
        Some(&b"value-l"[..]),
        "the new branch reads the landed branch's row"
    );
}

/// Fails by: a start not arming the drainer over rows already in the store, so
/// a row written while the state repository could not be reached (a killed
/// process, or one with it unset) never leaves the box.
#[test]
fn a_start_pushes_what_a_killed_process_left_unexported() {
    let case = "store-start-pushes";
    let (origin, state_git) = (state_repo(&format!("{case}-origin")), state_repo(case));
    let host = crate::common::state_host::memory_host(
        case,
        vec![(ORIGIN_PATH, origin), (STATE_PATH, state_git.clone())],
    );
    let one = wired_clone(case, &host);
    crate::common::write(&one, "batten.toml", &format!("{CONFIG}{STEP_ROW}"));
    crate::common::write(&one, "input.txt", "one\n");
    crate::common::write(&one, ".gitignore", "bin/\n");
    crate::common::commit_all(&one, "a step");
    step_stubs(&one);
    let state = scratch(&format!("{case}-state")).join("state");

    // The state repository unset: the row is written and stays unexported.
    let ran = in_container_naming(
        &one,
        &state,
        &host,
        "",
        &["step", "run", "carried", "--", "mark"],
    );
    assert_eq!(ran.status.code(), Some(0), "{ran:?}");
    assert!(slots_in(&state_git).is_empty(), "nothing left while unset");

    // The next process with it set pushes what the first left: its start
    // arms the drainer over the leftovers, and `receipt publish` waits for it,
    // since no exit does (CLOUD-1544, CLOUD-2974).
    let published = in_container(&one, &state, &host, &["receipt", "publish"]);
    assert!(published.status.code().is_some(), "{published:?}");
    let listed: String = slots_in(&state_git)
        .iter()
        .map(|slot| git_in(&state_git, &["ls-tree", "-r", "--name-only", slot]) + "\n")
        .collect();
    assert!(
        listed
            .lines()
            .any(|path| path.starts_with(&format!("{}/", batten_facts::unit_store::STEP))),
        "the left row was pushed at the next start: {listed}"
    );
}

/// Fails by: shared retention removing by a clock or by count rather than by
/// stamp (the newer group goes, or both), or removing the caller's own branch.
#[test]
fn shared_retention_goes_by_stamp_and_never_reads_a_clock() {
    let case = "store-shared-retention";
    let bare = state_repo(case);
    let forge = stand_up(bare.clone(), |_| {});
    let one = first_clone(case);
    let two = second_clone(case, &one);
    let writer = units_at(case, "writer");
    let step = batten_facts::unit_store::STEP;
    writer.set_origin("s", "old");
    writer.put(step, b"key-old", b"value-old", "c1").unwrap();
    writer.set_origin("s", "newer");
    writer.put(step, b"key-new", b"value-new", "c2").unwrap();
    receipts::publish_rows(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &one.join(".git"),
        &writer,
        1,
    )
    .expect("publish");
    let removed = receipts::retain_shared(
        &batten::loader::config::ParseCache::off(),
        &forge,
        (REMOTE, &one.join(".git")),
        0,
        "newer",
        2,
    )
    .expect("retain");
    assert_eq!(
        removed, 1,
        "the oldest group went and the own branch stayed"
    );
    let reader = units_at(case, "reader");
    receipts::pull_rows(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &two.join(".git"),
        &reader,
    )
    .expect("pull");
    assert_eq!(
        reader.get(step, b"key-old").unwrap(),
        None,
        "the oldest went"
    );
    assert_eq!(
        reader.get(step, b"key-new").unwrap().as_deref(),
        Some(&b"value-new"[..]),
        "the own branch's group stayed"
    );
}

/// THE CLAIM CROSSES AS ITS RECORD ALONE (CLOUD-1544): minted in A, published
/// from A's unit store, pulled into B's, and read by `claimed_token` in B with
/// no branch-named ref anywhere.
///
/// Fails by: `mint` putting no `claim` record, the publisher or the import
/// skipping the table, or `claimed_token` reading the file alone.
#[test]
fn a_claim_crosses_as_its_record_alone() {
    let case = "store-claim-record";
    let bare = state_repo(case);
    let forge = stand_up(bare.clone(), |_| {});
    let one = first_clone(case);
    let two = second_clone(case, &one);
    let receipts_one = one.join(".git").join("batten-receipts");
    let issue = batten::claim::Issue::parse(
        &batten_facts::json::json!({"id": "CLOUD-7", "status": "Todo"}),
    )
    .unwrap();
    batten::claim::mint(
        (
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::files::Disk,
            &receipts_one,
        ),
        "work",
        &[issue],
        &batten::claim::Verdict::default(),
        &batten::claim::Request::default(),
        None,
        "2026-12-05T00:00:00Z",
    )
    .unwrap();
    let key = batten::claim::receipt_name("work");
    let writer = batten_facts::unit_store::open(&batten::record::units_path(&one).unwrap())
        .expect("A's store");
    assert!(
        writer
            .get(batten_facts::unit_store::CLAIM, key.as_bytes())
            .unwrap()
            .is_some(),
        "mint put the claim record in A's store"
    );
    receipts::publish_rows(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &one.join(".git"),
        &writer,
        1,
    )
    .expect("publish");
    drop(writer);
    let reader = batten_facts::unit_store::open(&batten::record::units_path(&two).unwrap())
        .expect("B's store");
    receipts::pull_rows(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &two.join(".git"),
        &reader,
    )
    .expect("pull");
    assert!(
        reader
            .get(batten_facts::unit_store::CLAIM, key.as_bytes())
            .unwrap()
            .is_some(),
        "the pull imported the claim record into B's store"
    );
    drop(reader);
    assert_eq!(
        batten::claim::claimed_token(
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::files::Disk,
            &two.join(".git").join("batten-receipts"),
            "work"
        )
        .as_deref(),
        Some("CLOUD-7"),
        "B reads the claim from its record"
    );
}

/// A RELEASED CLAIM STAYS RELEASED ACROSS CONTAINERS (CLOUD-1544 tombstones):
/// minted in A and pulled into B, then released in A. The release is a row of
/// its own, so B, which already holds the claim's key, takes the tombstone on
/// its next pull and reads no claim.
///
/// Fails by: `release` deleting the file and leaving the record (the reader
/// falls back to it), `pull_rows` skipping a key the store already holds, or
/// `claimed_token` reading a tombstone as a claim.
#[test]
fn a_released_claim_stays_released_in_a_container_that_held_it() {
    let case = "store-claim-tombstone";
    let bare = state_repo(case);
    let forge = stand_up(bare.clone(), |_| {});
    let one = first_clone(case);
    let two = second_clone(case, &one);
    let receipts_one = one.join(".git").join("batten-receipts");
    let receipts_two = two.join(".git").join("batten-receipts");
    let issue = batten::claim::Issue::parse(
        &batten_facts::json::json!({"id": "CLOUD-7", "status": "Todo"}),
    )
    .unwrap();
    batten::claim::mint(
        (
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::files::Disk,
            &receipts_one,
        ),
        "work",
        &[issue],
        &batten::claim::Verdict::default(),
        &batten::claim::Request::default(),
        None,
        "2026-12-05T00:00:00Z",
    )
    .unwrap();
    let carry = |from: &Path, to: &Path| {
        let writer = batten_facts::unit_store::open(&batten::record::units_path(from).unwrap())
            .expect("writer's store");
        receipts::publish_rows(
            &batten::loader::config::ParseCache::off(),
            &forge,
            REMOTE,
            &from.join(".git"),
            &writer,
            1,
        )
        .expect("publish");
        drop(writer);
        let reader = batten_facts::unit_store::open(&batten::record::units_path(to).unwrap())
            .expect("reader's store");
        receipts::pull_rows(
            &batten::loader::config::ParseCache::off(),
            &forge,
            REMOTE,
            &to.join(".git"),
            &reader,
        )
        .expect("pull");
    };
    carry(&one, &two);
    assert_eq!(
        batten::claim::claimed_token(
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::files::Disk,
            &receipts_two,
            "work"
        )
        .as_deref(),
        Some("CLOUD-7"),
        "B holds the claim before the release"
    );

    batten::claim::release(
        &batten_facts::unit_store::OnDisk,
        &batten::fsio::files::Disk,
        &receipts_one,
        "work",
    )
    .unwrap();
    assert_eq!(
        batten::claim::claimed_token(
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::files::Disk,
            &receipts_one,
            "work"
        ),
        None,
        "A reads no claim once released, record included"
    );
    carry(&one, &two);
    assert_eq!(
        batten::claim::claimed_token(
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::files::Disk,
            &receipts_two,
            "work"
        ),
        None,
        "B took the tombstone over the claim it held"
    );

    // A stale copy of the claim pulled again never revives it.
    carry(&two, &two);
    assert_eq!(
        batten::claim::claimed_token(
            &batten_facts::unit_store::OnDisk,
            &batten::fsio::files::Disk,
            &receipts_two,
            "work"
        ),
        None
    );
}

/// The X13 scenario in process (conformance X13): a store whose pre-receive
/// rule declines any push carrying one row's value is published two rows,
/// one refused. Answers `(dropped, unpushed, accepted_on_store,
/// refused_on_store)`, read off the writer and a reader that pulls after.
/// [`store_refuses_a_row`] off its platform: its refusal is a unix hook script,
/// so no case reaches this; it keeps every caller compiling.
#[cfg(not(unix))]
pub(crate) fn store_refuses_a_row(_: &str) -> (usize, usize, bool, bool) {
    unreachable!("store_refuses_a_row refuses through a unix hook script")
}

#[cfg(unix)]
pub(crate) fn store_refuses_a_row(case: &str) -> (usize, usize, bool, bool) {
    // THE STORE'S PRE-RECEIVE REFUSAL, DECLARED to the in-process host
    // (`smart_http::refused_by_pre_receive`): a hook script needs a spawned
    // git, and the in-process receive-pack never ran it, so the refused row
    // was accepted and X13 measured `dropped 0`.
    let bare = state_repo(case);
    let hooks = bare.join("hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    std::fs::write(hooks.join("pre-receive-refuses"), "refused-value").unwrap();
    let forge = stand_up(bare, |_| {});
    let one = first_clone(case);
    let writer = units_at(case, "writer");
    let step = batten_facts::unit_store::STEP;
    writer
        .put(step, b"key-ok", b"accepted-value", "c1")
        .unwrap();
    writer.put(step, b"key-no", b"refused-value", "c1").unwrap();
    receipts::publish_rows(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &one.join(".git"),
        &writer,
        1,
    )
    .expect("publish");
    let unpushed = writer.unexported(step).unwrap().len();
    let reader = units_at(case, "reader");
    receipts::pull_rows(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &one.join(".git"),
        &reader,
    )
    .expect("pull");
    let accepted = reader.get(step, b"key-ok").unwrap().as_deref() == Some(&b"accepted-value"[..]);
    let refused = reader.get(step, b"key-no").unwrap().is_some();
    let dropped = usize::from(writer.get(step, b"key-no").unwrap().is_some() && !refused);
    (dropped, unpushed, accepted, refused)
}

/// The objects a repository's store holds, loose and packed.
fn objects_in(repo: &Path) -> u64 {
    git_in(repo, &["count-objects", "-v"])
        .lines()
        .filter_map(|line| {
            line.strip_prefix("count: ")
                .or_else(|| line.strip_prefix("in-pack: "))
        })
        .filter_map(|count| count.parse::<u64>().ok())
        .sum()
}

/// E11's pull in process (conformance E11, A2 and F5): two rows published
/// from `source` to a store of `case`'s own, then pulled into a clone of
/// `source` made each way in `kinds` (empty arguments for a full clone). The
/// clone is the boundary, git's own; the publish and each pull are library
/// calls. Answers, per kind, the rows pulled and the objects the pull brought
/// into the clone.
pub(crate) fn pulled_into_clones(
    case: &str,
    source: &Path,
    kinds: &[&[&str]],
) -> Vec<(usize, u64)> {
    let forge = stand_up(state_repo(case), |_| {});
    let writer = units_at(case, "writer");
    let step = batten_facts::unit_store::STEP;
    writer.put(step, b"key-a", b"value-a", "c1").unwrap();
    writer.put(step, b"key-b", b"value-b", "c1").unwrap();
    receipts::publish_rows(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &source.join(".git"),
        &writer,
        1,
    )
    .expect("publish");
    git_in(source, &["config", "uploadpack.allowFilter", "true"]);
    let url = format!("file://{}", source.display());
    kinds
        .iter()
        .enumerate()
        .map(|(index, how)| {
            let clone = scratch(&format!("{case}-clone-{index}")).join("clone");
            let mut args = vec!["clone", "-q"];
            args.extend_from_slice(how);
            args.extend([url.as_str(), clone.to_str().unwrap()]);
            git_in(source, &args);
            let before = objects_in(&clone);
            let reader = units_at(case, &format!("reader-{index}"));
            receipts::pull_rows(
                &batten::loader::config::ParseCache::off(),
                &forge,
                REMOTE,
                &clone.join(".git"),
                &reader,
            )
            .expect("pull");
            let pulled = [&b"key-a"[..], b"key-b"]
                .iter()
                .filter(|key| reader.get(step, key).unwrap().is_some())
                .count();
            (pulled, objects_in(&clone).saturating_sub(before))
        })
        .collect()
}

/// What a lap asks of its store and of the host's, read off one container
/// pair (conformance F4): whether the fixture's keys answer, how many rows
/// wait to publish, how many pushes the publish took, and whether a second
/// container's pull brings the fixture's rows.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct StoreAnswers {
    pub(crate) hit: bool,
    pub(crate) unexported: usize,
    pub(crate) pushes: usize,
    pub(crate) pulled: bool,
}

/// [`StoreAnswers`] in process (conformance F4): a writer clone puts the
/// fixture's two rows into its store, publishes them, and a second clone
/// pulls. `seed_local` fills a clone's own store first (given the clone);
/// `seed_remote` the host's (given the bare repository). The store's size is
/// the case's variable, so with both seeds no-ops this is the baseline the
/// seeded answers must equal.
pub(crate) fn store_answers(
    case: &str,
    seed_local: &dyn Fn(&Path),
    seed_remote: &dyn Fn(&Path),
) -> StoreAnswers {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let bare = state_repo(case);
    seed_remote(&bare);
    let pushes = std::sync::Arc::new(AtomicUsize::new(0));
    let counted = std::sync::Arc::clone(&pushes);
    let forge = stand_up(bare, move |call| {
        if call.url.ends_with("/git-receive-pack") {
            counted.fetch_add(1, Ordering::SeqCst);
        }
    });
    let one = first_clone(case);
    let two = second_clone(case, &one);
    let open = |dir: &Path| {
        seed_local(dir);
        let path = batten::record::units_path(dir).unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        batten_facts::unit_store::open(&path).unwrap()
    };
    let step = batten_facts::unit_store::STEP;
    let writer = open(&one);
    writer.put(step, b"fixture-a", b"value-a", "c1").unwrap();
    writer.put(step, b"fixture-b", b"value-b", "c1").unwrap();
    let hit = [&b"fixture-a"[..], b"fixture-b"]
        .iter()
        .all(|key| writer.get(step, key).unwrap().is_some());
    let unexported = writer.unexported(step).unwrap().len();
    receipts::publish_rows(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &one.join(".git"),
        &writer,
        1,
    )
    .expect("publish");
    let reader = open(&two);
    receipts::pull_rows(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &two.join(".git"),
        &reader,
    )
    .expect("pull");
    let pulled = [&b"fixture-a"[..], b"fixture-b"]
        .iter()
        .all(|key| reader.get(step, key).unwrap().is_some());
    StoreAnswers {
        hit,
        unexported,
        pushes: pushes.load(Ordering::SeqCst),
        pulled,
    }
}

/// What one changed unit's publish cost the store (conformance F3).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ChangePublished {
    /// Round trips the publish made.
    pub(crate) rpc: usize,
    /// Request bytes the publish sent.
    pub(crate) bytes_written: usize,
    /// Response bytes the publish read.
    pub(crate) bytes_read: usize,
    /// The kind (leading path segment) of each row the publish added.
    pub(crate) kinds: std::collections::BTreeSet<String>,
}

/// [`ChangePublished`] in process (conformance F3): a store that already holds
/// `held` units' published passes, as a lap over that many units leaves it,
/// takes one changed unit's new pass, and only that publish is counted.
///
/// IN PROCESS (CLOUD-2904, the testing trophy), as F4's [`store_answers`]: what
/// a lap asks of the store as its unit count grows is a library answer over a
/// seeded store, and no fixture crate is built or run for it.
pub(crate) fn change_published_over(case: &str, held: usize) -> ChangePublished {
    use std::sync::{Arc, Mutex};
    let bare = state_repo(case);
    let tally: Arc<Mutex<Option<ChangePublished>>> = Arc::new(Mutex::new(None));
    let counted = Arc::clone(&tally);
    let served = bare.clone();
    // THE RUN'S STAND-IN, NEVER THE PROCESS'S (AU27): F3 runs a small and a
    // big store at once, and a process slot answered both from the second.
    let forge = batten::rest::Fixture::live().with_answering(batten::fetch::Answering::by(
        Box::new(move |calls| {
            Ok(calls
                .iter()
                .map(|call| {
                    let response = serve(&served, call);
                    if let Ok(mut open) = counted.lock()
                        && let Some(change) = open.as_mut()
                    {
                        change.rpc += 1;
                        change.bytes_written += call.body.map_or(0, <[u8]>::len);
                        change.bytes_read += response.body.len();
                    }
                    response
                })
                .collect())
        }),
    ));
    let one = first_clone(case);
    let path = batten::record::units_path(&one).unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let units = batten_facts::unit_store::open(&path).unwrap();
    let step = batten_facts::unit_store::STEP;
    for unit in 0..held {
        let key = format!("unit-{unit}");
        units.put(step, key.as_bytes(), b"pass", "c1").unwrap();
    }
    receipts::publish_rows(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &one.join(".git"),
        &units,
        1,
    )
    .expect("publish the base");
    let before = rows_of(&bare);
    *tally.lock().unwrap() = Some(ChangePublished::default());
    units.put(step, b"unit-0-changed", b"pass", "c2").unwrap();
    receipts::publish_rows(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &one.join(".git"),
        &units,
        2,
    )
    .expect("publish the change");
    let mut change = tally.lock().unwrap().take().unwrap_or_default();
    change.kinds = rows_of(&bare)
        .difference(&before)
        .map(|row| row.split(['/', ' ']).next().unwrap_or_default().to_owned())
        .collect();
    change
}

/// What a fresh container's lap asks of the store once it has pulled
/// (conformance F6): the units it does not hold, and the bytes its own pull
/// and its one publish read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct FreshLap {
    /// Units the pulled store does not hold: the ones the lap must run.
    pub(crate) keys: usize,
    /// Response bytes the lap's pull and publish read, the first pull not counted.
    pub(crate) bytes_read: usize,
}

/// [`FreshLap`] in process (conformance F6): a store holding `units - 1`
/// units' published passes, the last unit left open as a killed lap leaves
/// it; a fresh clone pulls (not counted), then laps: pulls again, and
/// publishes the open unit's pass.
///
/// IN PROCESS (CLOUD-2904, the testing trophy), as F4's [`store_answers`]:
/// no fixture crate is built or killed to leave one unit open.
pub(crate) fn fresh_lap_over(case: &str, units: usize) -> FreshLap {
    use std::sync::{Arc, Mutex};
    let bare = state_repo(case);
    let read: Arc<Mutex<Option<usize>>> = Arc::new(Mutex::new(None));
    let counted = Arc::clone(&read);
    let served = bare.clone();
    // THE RUN'S STAND-IN (AU27), as [`change_published_over`]'s.
    let forge = batten::rest::Fixture::live().with_answering(batten::fetch::Answering::by(
        Box::new(move |calls| {
            Ok(calls
                .iter()
                .map(|call| {
                    let response = serve(&served, call);
                    if let Ok(mut open) = counted.lock()
                        && let Some(bytes) = open.as_mut()
                    {
                        *bytes += response.body.len();
                    }
                    response
                })
                .collect())
        }),
    ));
    let open = |dir: &Path| {
        let path = batten::record::units_path(dir).unwrap();
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        batten_facts::unit_store::open(&path).unwrap()
    };
    let step = batten_facts::unit_store::STEP;
    let one = first_clone(case);
    let writer = open(&one);
    for unit in 1..units {
        let key = format!("unit-{unit}");
        writer.put(step, key.as_bytes(), b"pass", "c1").unwrap();
    }
    receipts::publish_rows(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &one.join(".git"),
        &writer,
        1,
    )
    .expect("publish the base");
    let two = second_clone(case, &one);
    let reader = open(&two);
    receipts::pull_rows(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &two.join(".git"),
        &reader,
    )
    .expect("the fresh pull");
    let keys = (0..units)
        .filter(|unit| {
            let key = format!("unit-{unit}");
            reader.get(step, key.as_bytes()).unwrap().is_none()
        })
        .count();
    *read.lock().unwrap() = Some(0);
    receipts::pull_rows(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &two.join(".git"),
        &reader,
    )
    .expect("the lap's pull");
    reader.put(step, b"unit-0", b"pass", "c2").unwrap();
    receipts::publish_rows(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &two.join(".git"),
        &reader,
        2,
    )
    .expect("the open unit");
    FreshLap {
        keys,
        bytes_read: read.lock().unwrap().take().unwrap_or_default(),
    }
}

/// Publish `dir`'s unexported rows to a store that applies the push and never
/// answers it (conformance X5 at K11, in process): the store holds the rows,
/// and the clone, having no reply, marks none exported.
#[cfg(unix)]
pub(crate) fn published_unanswered(case: &str, dir: &Path) {
    let bare = state_repo(case);
    let served = bare.clone();
    let answering = batten::fetch::Answering::by(Box::new(move |calls| {
        let answered: Vec<batten::fetch::Response> =
            calls.iter().map(|call| serve(&served, call)).collect();
        if calls
            .iter()
            .any(|call| call.url.ends_with("/git-receive-pack"))
        {
            anyhow::bail!("the store applied the push and its reply never came");
        }
        Ok(answered)
    }));
    let path = batten::record::units_path(dir).unwrap();
    let units = batten_facts::unit_store::open(&path).unwrap();
    let _ = receipts::publish_rows(
        &batten::loader::config::ParseCache::off(),
        &batten::rest::Fixture::live().with_answering(answering),
        REMOTE,
        &dir.join(".git"),
        &units,
        1,
    );
}

/// Every row path the state repository's refs hold, as `<ref> <path>`.
fn rows_of(bare: &Path) -> std::collections::BTreeSet<String> {
    git_in(bare, &["for-each-ref", "--format=%(refname)"])
        .lines()
        .flat_map(|reference| {
            git_in(bare, &["ls-tree", "-r", "--name-only", reference])
                .lines()
                .map(|path| format!("{path} {reference}"))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// A ROW THE STORE REFUSES IS DROPPED AND COUNTED, AND THE REST PUBLISH
/// (conformance X13), in process: the batch is refused, split, and the refused
/// row alone is marked exported, while the other reaches the store.
///
/// Fails by: a refused batch dropping every row with it, a refused row left
/// unexported (held for every later batch), or the accepted row never pushed.
#[test]
fn a_row_the_store_refuses_is_dropped_and_the_rest_publish() {
    // The store's refusal is a unix hook script; off unix the case has nothing
    // to refuse with, and its call still compiles (`cfg!`, CLOUD-1148).
    if !cfg!(unix) {
        return;
    }
    let (dropped, unpushed, accepted, refused) = store_refuses_a_row("store-refuses-a-row");
    assert_eq!(
        unpushed, 0,
        "the refused row is dropped, not held for the next batch"
    );
    assert!(accepted, "the accepted row reaches the store");
    assert!(!refused, "the refused row does not");
    assert_eq!(dropped, 1, "one row is dropped");
}

/// What a wave of concurrent writers did to one store.
pub(crate) struct Wave {
    /// Writers whose publish answered `Ok`.
    pub(crate) green: usize,
    /// Pushes the store received during the wave.
    pub(crate) pushes: usize,
    /// Rows a reader pulls after the wave.
    pub(crate) readable: usize,
}

/// The P4 scenario in process (conformance P4): `writers` publish one row
/// each at once, from threads of their own, to a store that has no slot yet
/// or, when `existing`, one a first writer already made. The store is the
/// boundary; each publish is a library call.
pub(crate) fn writers_publish_at_once(case: &str, writers: usize, existing: bool) -> Wave {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let bare = state_repo(case);
    let pushes = std::sync::Arc::new(AtomicUsize::new(0));
    let serve_counted = |bare: PathBuf, pushes: std::sync::Arc<AtomicUsize>| {
        stand_up(bare, move |call| {
            if call.url.ends_with("/git-receive-pack") {
                pushes.fetch_add(1, Ordering::Relaxed);
            }
        })
    };
    let one = first_clone(case);
    let git = one.join(".git");
    let step = batten_facts::unit_store::STEP;
    if existing {
        let forge = serve_counted(bare.clone(), pushes.clone());
        let first = units_at(case, "first");
        first.put(step, b"key-first", b"value-first", "c0").unwrap();
        receipts::publish_rows(
            &batten::loader::config::ParseCache::off(),
            &forge,
            REMOTE,
            &git,
            &first,
            1,
        )
        .expect("the first publish");
    }
    let before = pushes.load(Ordering::Relaxed);
    // EVERY WRITER AT ONCE, one worker each. THE STAND-IN IS PER THREAD: each
    // writer serves the one store through its own, stood up in its item.
    let numbered: Vec<usize> = (0..writers).collect();
    let green: usize = batten_ambient::thread::fan_out(&numbered, numbered.len().max(1), &|&n| {
        let forge = serve_counted(bare.clone(), pushes.clone());
        let units = units_at(case, &format!("w{n}"));
        let key = format!("key-{n}");
        units.put(step, key.as_bytes(), b"value", "c1").unwrap();
        receipts::publish_rows(
            &batten::loader::config::ParseCache::off(),
            &forge,
            REMOTE,
            &git,
            &units,
            2,
        )
        .is_ok()
    })
    .into_iter()
    .map(|wrote| usize::from(wrote.expect("a writer")))
    .sum();
    let forge = serve_counted(bare, pushes.clone());
    let reader = units_at(case, "reader");
    let readable = receipts::pull_rows(
        &batten::loader::config::ParseCache::off(),
        &forge,
        REMOTE,
        &git,
        &reader,
    )
    .expect("pull");
    Wave {
        green,
        pushes: pushes.load(Ordering::Relaxed) - before,
        readable,
    }
}

/// THIRTY-TWO WRITERS AT ONCE ALL LAND, WITHIN THE DECLARED BOUND
/// (conformance P4), to a store with no slot yet and to one already made:
/// every writer's publish answers `Ok`, every row is readable after, and no
/// writer pushes more than a slot per attempt allows.
///
/// Fails by: a lost swap read as a failure, a writer's row overwritten by
/// another's swap, or a retry loop past `SLOTS` per writer.
#[test]
fn thirty_two_writers_at_once_all_land_within_the_bound() {
    const WRITERS: usize = 32;
    let bound = WRITERS * usize::from(receipts::SLOTS);
    for existing in [false, true] {
        let wave = writers_publish_at_once(
            &format!("p4-{}", if existing { "existing" } else { "new" }),
            WRITERS,
            existing,
        );
        assert_eq!(
            wave.green, WRITERS,
            "every writer lands (existing: {existing})"
        );
        assert!(
            wave.readable >= WRITERS,
            "every row is readable: {} (existing: {existing})",
            wave.readable
        );
        assert!(
            wave.pushes <= bound,
            "{} pushes past the bound {bound} (existing: {existing})",
            wave.pushes
        );
    }
}
