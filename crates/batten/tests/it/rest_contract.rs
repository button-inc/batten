//! The forge fake proven against the forge's real transport (CLOUD-2904 AU23).
//!
//! `rest::Fixture::at(dir)` answers a case's REST reads from canned response
//! files, and nearly every forge case leans on it. Its contract case must run
//! the PRODUCTION client over the network, not another fake: the earlier case
//! compared the fixture with `fetch::stand_in`, which proves only that two
//! fakes agree; the next replayed bytes typed in the case. Here the forge's own
//! answers, recorded from api.github.com, are replayed through httpmock to the
//! unchanged live client, and the fixture file is drawn from the same
//! recording; the two answers must be equal. The recorder is skipped by
//! default and re-run on purpose, so a change in the forge shows as a diff in
//! the recording and turns this case red for a traceable reason.
//!
//! ONE RECORDING PER HARNESS, ROUTE AND STATUS (CLOUD-2904, operator 18 Dec):
//! every harness batten serves runs on hosts that reach the forge their own
//! way — an agent proxy that swaps a placeholder for an App credential, a
//! personal token batten's own client attaches, or nothing — and each answers
//! with its own headers and limits. A recording is filed under
//! `tests/fixtures/forge/<harness>/<route>/<status>.yaml`, the recorder writes
//! only its own environment's directory, and the contract replays them all.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fmt::Write as _;
use std::path::Path;

use crate::common;

use batten::rest::{Fixture, get};

/// Where the recordings live, under the crate's manifest directory.
const RECORDINGS: &str = "tests/fixtures/forge";

/// How an environment reaches the forge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Route {
    /// Through an agent proxy that adds its own credential (Claude Code's cloud
    /// container: `https_proxy` set, the declared token names unset).
    AgentProxy,
    /// Batten's own client attaching a declared token, with no proxy.
    Token,
    /// Neither: the forge's answer to an unauthenticated reader.
    Anonymous,
}

impl Route {
    /// The route's directory name, as `BATTEN_RECORD_AS` spells it.
    const fn as_str(self) -> &'static str {
        match self {
            Self::AgentProxy => "agent-proxy",
            Self::Token => "token",
            Self::Anonymous => "anonymous",
        }
    }

    fn parse(name: &str) -> Self {
        [Self::AgentProxy, Self::Token, Self::Anonymous]
            .into_iter()
            .find(|route| route.as_str() == name)
            .unwrap_or_else(|| panic!("no route `{name}`: agent-proxy, token or anonymous"))
    }

    /// The route this environment's evidence shows, or why it shows none: a
    /// proxy and a declared token both in reach say nothing about which one
    /// carried a request.
    fn here(fixture: &Fixture) -> Result<Self, &'static str> {
        let set =
            |name: &str| batten_ambient::host::var(name).is_some_and(|value| !value.is_empty());
        let proxied = set("https_proxy") || set("HTTPS_PROXY");
        let token = fixture.credential().is_some();
        match (proxied, token) {
            (true, false) => Ok(Self::AgentProxy),
            (false, true) => Ok(Self::Token),
            (false, false) => Ok(Self::Anonymous),
            (true, true) => Err("a proxy and a declared token are both in reach"),
        }
    }
}

/// The harness and route a recording is made under, as the person running the
/// recorder names them in `BATTEN_RECORD_AS=<harness>/<route>`: no harness
/// states which one runs a test, so the name is theirs, and the recorder holds
/// it to what the environment shows.
fn recording_as() -> (batten::config_model::Harness, Route) {
    use clap::ValueEnum as _;
    let named = batten_ambient::host::var("BATTEN_RECORD_AS")
        .expect("name the environment: BATTEN_RECORD_AS=<harness>/<route>");
    let (harness, route) = named
        .split_once('/')
        .expect("BATTEN_RECORD_AS=<harness>/<route>");
    let harness = batten::config_model::Harness::from_str(harness, false)
        .unwrap_or_else(|why| panic!("no harness `{harness}`: {why}"));
    (harness, Route::parse(route))
}

/// The scope a case's live client runs in: every request through `proxy`,
/// trusting httpmock's CA for the TLS it intercepts, with no token in reach.
fn through(proxy: &httpmock::MockServer, home: &Path) -> batten_ambient::host::HostEnv {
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

/// The read the recorder makes: this repository's own record, which every
/// authenticated route can read, so each route's answer is the forge's answer
/// to batten reading the repository it gates.
const RECORDED_READ: &str = "repos/button-inc/batten";

/// Records [`RECORDED_READ`] from the real forge with batten's unchanged live
/// client into `<harness>/<route>/<status>.yaml` for the environment it runs
/// in, in httpmock's recording format. Run on purpose to refresh what the
/// contract replays:
/// `BATTEN_RECORD_AS=claude-code/agent-proxy cargo nextest run --run-ignored only -E 'test(record_the_forge)'`.
///
/// It declares this repository's `[forge]` row first, as a verb does, so a
/// token route sends the token batten's own client would send. It refuses when
/// the environment contradicts the named route, and writes nowhere else, so a
/// re-record in one environment never touches another's recordings.
///
/// The live client records, not httpmock's recording proxy: httpmock sends
/// what it records on with its own client, which connects directly and takes
/// no upstream proxy (`httpmock` 0.9, `server/builder.rs`), so on the
/// agent-proxy route its recording would arrive unauthenticated.
#[ignore = "records the live forge into the committed recordings"]
#[test]
fn record_the_forge() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let config: toml::Table = batten_fsio::stream::whole_text(root.join("../../batten.toml"))
        .unwrap()
        .parse()
        .unwrap();
    let fixture = Fixture::live().with_forge(Some(config["forge"].clone().try_into().unwrap()));
    let (harness, route) = recording_as();
    let read = || get(&fixture, RECORDED_READ, None);
    let answer = if route == Route::Anonymous {
        let bare = batten_ambient::host::HostEnv::default()
            .unset("https_proxy")
            .unset("HTTPS_PROXY");
        batten_ambient::host::with_env(bare, read)
    } else {
        assert_eq!(
            Route::here(&fixture),
            Ok(route),
            "the environment is not the route named"
        );
        read()
    };
    let answer = answer.expect("the live client reached the forge");
    let harness = clap::ValueEnum::to_possible_value(&harness).unwrap();
    let path = root
        .join(RECORDINGS)
        .join(harness.get_name())
        .join(route.as_str())
        .join(format!("{}.yaml", answer.status));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, recording_of(RECORDED_READ, &answer)).unwrap();
}

/// `answer` to the read of `path`, as one httpmock recording: the request it
/// answers under `when`, and status, every header and body under `then`.
fn recording_of(path: &str, answer: &batten::rest::Answer) -> String {
    use yaml_rust2::{Yaml, yaml::Hash};
    let text = |value: &str| Yaml::String(value.to_owned());
    let mut when = Hash::new();
    for (key, value) in [
        ("scheme", "https"),
        ("host", "api.github.com"),
        ("method", "GET"),
    ] {
        when.insert(text(key), text(value));
    }
    when.insert(text("path"), Yaml::String(format!("/{path}")));
    let header = answer
        .headers
        .iter()
        .map(|(name, value)| {
            let mut pair = Hash::new();
            pair.insert(text("name"), text(name));
            pair.insert(text("value"), text(value));
            Yaml::Hash(pair)
        })
        .collect();
    let mut then = Hash::new();
    then.insert(text("status"), Yaml::Integer(i64::from(answer.status)));
    then.insert(text("header"), Yaml::Array(header));
    then.insert(text("body"), text(&answer.body));
    let mut doc = Hash::new();
    doc.insert(text("when"), Yaml::Hash(when));
    doc.insert(text("then"), Yaml::Hash(then));
    let mut out = String::new();
    yaml_rust2::YamlEmitter::new(&mut out)
        .dump(&Yaml::Hash(doc))
        .unwrap();
    out.push('\n');
    out
}

/// Every recording the contract replays, by its path under [`RECORDINGS`],
/// compiled in so the case reads no file.
///
/// `claude-code/anonymous/403.yaml` was recorded 18 Dec 20:06 UTC reading
/// `repos/octocat/Hello-World` around the agent proxy once the shared allowance
/// was spent; the reader's address in its message is replaced by
/// `203.0.113.51`, of the same length, so the recorded `content-length` holds.
const REPLAYED: [(&str, &str); 2] = [
    (
        "claude-code/agent-proxy/200.yaml",
        include_str!("../fixtures/forge/claude-code/agent-proxy/200.yaml"),
    ),
    (
        "claude-code/anonymous/403.yaml",
        include_str!("../fixtures/forge/claude-code/anonymous/403.yaml"),
    ),
];

/// The fixture file for a recording: the read it answers, and the recorded
/// answer written back as the wire bytes `Fixture::at` reads — status, every
/// recorded header, body — so the fixture's input is the forge's own answer,
/// never one typed here.
fn fixture_of(recording: &str) -> (String, String) {
    let recorded = &yaml_rust2::YamlLoader::load_from_str(recording).unwrap()[0];
    let read = recorded["when"]["path"].as_str().unwrap();
    let doc = &recorded["then"];
    let mut wire = format!("HTTP/1.1 {} -\r\n", doc["status"].as_i64().unwrap());
    for header in doc["header"].as_vec().unwrap() {
        let (name, value) = (header["name"].as_str(), header["value"].as_str());
        write!(wire, "{}: {}\r\n", name.unwrap(), value.unwrap()).unwrap();
    }
    wire.push_str("\r\n");
    wire.push_str(doc["body"].as_str().unwrap_or_default());
    (read.trim_start_matches('/').to_owned(), wire)
}

/// The fixture answers what the real forge answered: status, validator, poll
/// floor, backoff, header map and body, for every recorded answer of every
/// harness and route — once by the unchanged live client through httpmock
/// replaying the recording, once from the fixture file drawn from that same
/// recording.
///
/// Fails by: the fixture decoding a header the live path drops or reads
/// differently, or the reverse; or a re-record changing the forge's answer in
/// a way one side reads and the other does not.
// CONTRACT: rest_fixture
#[test]
fn the_rest_fixture_answers_what_the_recorded_forge_answers() {
    for (_, recording) in REPLAYED {
        let (read, wire) = fixture_of(recording);
        let home = common::scratch("rest-contract");
        let forge = httpmock::MockServer::start();
        forge.playback_from_yaml(recording);
        let live = batten_ambient::host::with_env(through(&forge, &home), || {
            get(&Fixture::live(), &read, None)
        });

        let canned = home.join("forge");
        std::fs::create_dir_all(&canned).unwrap();
        std::fs::write(canned.join("resp.1"), wire).unwrap();
        let fake = get(&Fixture::at(&canned), &read, None);

        assert!(live.is_some(), "the live client reached the replayed forge");
        assert_eq!(fake, live);
    }
}

/// Every recording on disk is one the contract replays: a re-record in a new
/// harness or route that is never added to [`REPLAYED`] would otherwise sit
/// beside the others proving nothing.
///
/// Fails by: a recording under [`RECORDINGS`] missing from [`REPLAYED`], or a
/// [`REPLAYED`] entry naming a file that is gone.
#[test]
fn every_recorded_forge_answer_is_replayed() {
    fn walk(dir: &Path, base: &Path, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, base, found);
            } else {
                let relative = path.strip_prefix(base).unwrap();
                found.push(relative.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join(RECORDINGS);
    let mut found = Vec::new();
    walk(&base, &base, &mut found);
    found.sort();
    let mut replayed: Vec<String> = REPLAYED
        .iter()
        .map(|(path, _)| (*path).to_owned())
        .collect();
    replayed.sort();
    assert_eq!(found, replayed);
}
