//! The forge fake proven against the forge's real transport (CLOUD-2904 AU23).
//!
//! `rest::Fixture::at(dir)` answers a case's REST reads from canned response
//! files, and nearly every forge case leans on it. Its contract case must run
//! the PRODUCTION client over the network, not another fake: the earlier case
//! compared the fixture with `fetch::stand_in`, which proves only that two
//! fakes agree; the next replayed bytes typed in the case. Here the forge's own
//! answers, recorded from api.github.com through httpmock's proxy, are replayed
//! to the unchanged live client, and the fixture file is drawn from the same
//! recording; the two answers must be equal. The recorder is skipped by
//! default and re-run on purpose, so a change in the forge shows as a diff in
//! the recording and turns this case red for a traceable reason.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fmt::Write as _;

use crate::common;

use batten::rest::{Fixture, get};

/// The committed recordings of the real forge the contract replays, one per
/// answer the forge gave the same read: a repository, and the refusal it sends
/// an unauthenticated reader once the hourly allowance is spent.
const RECORDINGS: [(u16, &str); 2] = [
    (200, "tests/fixtures/forge/github-repo.yaml"),
    (403, "tests/fixtures/forge/github-rate-limited.yaml"),
];

/// The forge read the recording holds: GitHub's own public demo repository,
/// read unauthenticated, so it names no consumer and carries no credential.
const RECORDED_READ: &str = "repos/octocat/Hello-World";

/// The scope a case's live client runs in: every request through `proxy`,
/// trusting httpmock's CA for the TLS it intercepts, with no token in reach.
fn through(proxy: &httpmock::MockServer, home: &std::path::Path) -> batten_ambient::host::HostEnv {
    let ca = home.join("httpmock-ca.pem");
    std::fs::write(&ca, httpmock::server::DEFAULT_CA_CERTIFICATE).unwrap();
    let mut env = batten_ambient::host::HostEnv::default()
        .set("https_proxy", proxy.base_url())
        .set("SSL_CERT_FILE", ca.display().to_string());
    for name in [
        "HTTPS_PROXY",
        "no_proxy",
        "NO_PROXY",
        "GH_TOKEN",
        "GITHUB_TOKEN",
        "GH_ENTERPRISE_TOKEN",
        "GITHUB_ENTERPRISE_TOKEN",
    ] {
        env = env.unset(name);
    }
    env
}

/// Records [`RECORDED_READ`] from the real forge through httpmock's recording
/// proxy, with batten's unchanged live client, into the [`RECORDINGS`] file for
/// the status the forge answered. Run on purpose to refresh what the contract
/// replays; it reaches api.github.com unauthenticated, so the recording carries
/// no credential, and a spent allowance records the refusal instead. The
/// refusal's message names the reader's address: replace it with a
/// documentation address of the same length (`203.0.113.51`), so the recorded
/// `content-length` stays true, before committing a re-record.
#[ignore = "records the live forge into the committed recording"]
#[test]
fn record_the_forge() {
    let home = common::scratch("rest-record");
    let proxy = httpmock::MockServer::start();
    proxy.proxy(|rule| {
        rule.filter(|when| {
            when.any_request();
        });
    });
    let recording = proxy.record(|rule| {
        rule.filter(|when| {
            when.any_request();
        });
    });
    let answer = batten_ambient::host::with_env(through(&proxy, &home), || {
        get(&Fixture::live(), RECORDED_READ, None)
    });
    let answer = answer.expect("the live client reached the forge");
    let (_, file) = RECORDINGS
        .iter()
        .find(|(status, _)| *status == answer.status)
        .unwrap_or_else(|| panic!("no recording is kept for {answer:?}"));
    let yaml = recording
        .export()
        .unwrap()
        .expect("the proxy recorded the read");
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, yaml).unwrap();
}

/// The recordings the contract replays, compiled in so the case reads no file.
const REPLAYED: [&str; 1] = [include_str!("../fixtures/forge/github-rate-limited.yaml")];

/// The fixture file for a recording: the recorded answer written back as the
/// wire bytes `Fixture::at` reads — status, every recorded header, body — so
/// the fixture's input is the forge's own answer, never one typed here.
fn fixture_of(recording: &str) -> String {
    let doc = &yaml_rust2::YamlLoader::load_from_str(recording).unwrap()[0]["then"];
    let mut wire = format!("HTTP/1.1 {} -\r\n", doc["status"].as_i64().unwrap());
    for header in doc["header"].as_vec().unwrap() {
        let (name, value) = (header["name"].as_str(), header["value"].as_str());
        write!(wire, "{}: {}\r\n", name.unwrap(), value.unwrap()).unwrap();
    }
    wire.push_str("\r\n");
    wire.push_str(doc["body"].as_str().unwrap_or_default());
    wire
}

/// The fixture answers what the real forge answered: status, validator, poll
/// floor, backoff, header map and body, for every recorded answer — once by
/// the unchanged live client through httpmock replaying the recording, once
/// from the fixture file drawn from that same recording.
///
/// Fails by: the fixture decoding a header the live path drops or reads
/// differently, or the reverse; or a re-record changing the forge's answer in
/// a way one side reads and the other does not.
// CONTRACT: rest_fixture
#[test]
fn the_rest_fixture_answers_what_the_recorded_forge_answers() {
    for recording in REPLAYED {
        let home = common::scratch("rest-contract");
        let forge = httpmock::MockServer::start();
        forge.playback_from_yaml(recording);
        let live = batten_ambient::host::with_env(through(&forge, &home), || {
            get(&Fixture::live(), RECORDED_READ, None)
        });

        let canned = home.join("forge");
        std::fs::create_dir_all(&canned).unwrap();
        std::fs::write(canned.join("resp.1"), fixture_of(recording)).unwrap();
        let fake = get(&Fixture::at(&canned), RECORDED_READ, None);

        assert!(live.is_some(), "the live client reached the replayed forge");
        assert_eq!(fake, live);
    }
}
