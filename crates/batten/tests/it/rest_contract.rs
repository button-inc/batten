//! The forge fake proven against the forge's real transport (CLOUD-2904 AU23).
//!
//! `rest::Fixture::at(dir)` answers a case's REST reads from canned response
//! files, and nearly every forge case leans on it. Its contract case must run
//! the PRODUCTION client over the network, not another fake: the earlier case
//! compared the fixture with `fetch::stand_in`, which proves only that two
//! fakes agree. Here the same response bytes are served once by a real TLS
//! server on loopback, read through `Fixture::serving(<its address>)` — the
//! live client with nothing replaced but where it connects — and once from a
//! fixture file, and the two answers must be equal.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

use batten::rest::{Fixture, get};

/// The committed recording of the real forge the contract replays.
const RECORDING: &str = "tests/fixtures/forge/github-repo.yaml";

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
/// proxy, with batten's unchanged live client, into [`RECORDING`]. Run once to
/// refresh what the contract replays; it reaches api.github.com.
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
    assert_eq!(answer.status, 200, "{answer:?}");
    let yaml = recording
        .export()
        .unwrap()
        .expect("the proxy recorded the read");
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(RECORDING);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, yaml).unwrap();
}

/// One GitHub-shaped answer, as the forge writes it on the wire: every header
/// the REST tier reads into a typed field, one it keeps only in the map, and a
/// body.
const WIRE: &str = "HTTP/1.1 200 OK\r\n\
Content-Type: application/json; charset=utf-8\r\n\
ETag: \"v1\"\r\n\
X-Poll-Interval: 60\r\n\
Retry-After: 30\r\n\
X-Accepted-GitHub-Permissions: contents=read\r\n\
Content-Length: 7\r\n\
Connection: close\r\n\
\r\n\
{\"a\":1}";

/// The fixture answers what the real forge transport answers: status,
/// validator, poll floor, backoff, header map and body, read once off a real
/// TLS socket by the unchanged live client and once from the fixture file.
///
/// Fails by: the fixture decoding a header the wire path drops or reads
/// differently, or the reverse; or the live client stopping at a hard-coded
/// address instead of the forge it was handed.
// CONTRACT: rest_fixture
#[test]
fn the_rest_fixture_answers_what_the_forge_transport_answers() {
    let home = common::scratch("rest-contract");
    let tls = home.join("tls");
    std::fs::create_dir_all(&tls).unwrap();
    let server = common::tls_serve(&tls, |_| WIRE.as_bytes().to_vec());
    let env = batten_ambient::host::HostEnv::default()
        .set("SSL_CERT_FILE", tls.join("ca.pem").display().to_string())
        .unset("https_proxy")
        .unset("HTTPS_PROXY");
    let serving = Fixture::serving(format!("https://localhost:{}", server.port));
    let wire = batten_ambient::host::with_env(env, || get(&serving, "repos/o/r", None));

    let canned = home.join("forge");
    std::fs::create_dir_all(&canned).unwrap();
    std::fs::write(canned.join("resp.1"), WIRE).unwrap();
    let fake = get(&Fixture::at(&canned), "repos/o/r", None);

    assert!(wire.is_some(), "the live client reached the TLS server");
    assert_eq!(fake, wire);
}
