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
