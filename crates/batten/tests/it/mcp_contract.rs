//! The in-memory MCP server proven against a real one (CLOUD-2904).
//!
//! `mcp_served::Served` answers a case's dispatch from the conversation a real
//! server had with batten's own client: the handshake, the notification, one
//! tool call and one refused call. Here the same recording is replayed through
//! httpmock to the unchanged live client, and both must answer alike. The
//! recorder is skipped by default and re-run on purpose, so a server that
//! moves shows as a diff in the recording.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::sync::{Arc, Mutex};

use batten_facts::json::{Value, from_str, json};
use yaml_rust2::{Yaml, yaml::Hash};

use crate::common;

/// Where the recorded conversation lives, under the crate's manifest directory.
const RECORDING: &str = "tests/fixtures/mcp/session-toolbox.yaml";

/// The tool the recorder calls, and one no server declares.
const TOOLS: [&str; 2] = ["get_session", "no_such_tool"];

/// One exchange as the wire carried it: the request's document, then the
/// answer's status, headers and body.
type Exchange = (Value, u16, Vec<(String, String)>, String);

/// `value` with every string in it replaced: a recording keeps the SHAPE a
/// server answers with, and none of what it said about whoever recorded it.
fn redacted(value: &Value) -> Value {
    match value {
        // A tool's text block is itself a document: redacted in its own shape.
        Value::String(text) => match from_str::<Value>(text) {
            Ok(inner @ (Value::Object(_) | Value::Array(_))) => {
                Value::String(redacted(&inner).to_string())
            }
            _ => Value::String("recorded".to_owned()),
        },
        Value::Array(items) => Value::Array(items.iter().map(redacted).collect()),
        Value::Object(fields) => Value::Object(
            fields
                .iter()
                .map(|(name, field)| {
                    let field = match name.as_str() {
                        "type" | "jsonrpc" => field.clone(),
                        // WHAT THE HOST KEEPS ABOUT ITS SESSION is free-form,
                        // its keys (branches, paths) as private as its values.
                        "external_metadata" => json!({}),
                        _ => redacted(field),
                    };
                    (name.clone(), field)
                })
                .collect(),
        ),
        other => other.clone(),
    }
}

/// The answer document `text` holds, redacted: a tool's result whole, and the
/// handshake's free text; a refusal's code and message are the server's own.
fn redacted_answer(text: &str) -> String {
    let mut document: Value = from_str(text).expect("an answer is one document");
    if let Some(result) = document.get_mut("result") {
        if result.get("protocolVersion").is_some() {
            if let Some(fields) = result.as_object_mut() {
                fields.remove("instructions");
            }
        } else {
            *result = redacted(result);
        }
    }
    document.to_string()
}

/// `body` with each document in it redacted, its event framing kept.
fn redacted_body(body: &str) -> String {
    if body.trim().is_empty() {
        return String::new();
    }
    if body.trim_start().starts_with('{') {
        return redacted_answer(body);
    }
    body.lines()
        .filter(|line| !line.starts_with("id:"))
        .map(|line| match line.strip_prefix("data:") {
            Some(data) => format!("data: {}\n", redacted_answer(data.trim())),
            None => format!("{line}\n"),
        })
        .collect()
}

/// `exchanges` in httpmock's recording format, one document each.
fn recording_of(endpoint: &str, exchanges: &[Exchange]) -> String {
    let text = |value: &str| Yaml::String(value.to_owned());
    let hash = |fields: Vec<(&str, Yaml)>| {
        let mut out = Hash::new();
        for (name, value) in fields {
            out.insert(text(name), value);
        }
        Yaml::Hash(out)
    };
    // THE PATH NAMES A SESSION, so the replay answers at one of its own.
    let (host, _) = endpoint
        .strip_prefix("https://")
        .and_then(|rest| rest.split_once('/'))
        .expect("an https endpoint");
    let mut out = String::new();
    for (request, status, headers, body) in exchanges {
        let mut asked = vec![("method", text(request["method"].as_str().unwrap()))];
        if let Some(tool) = request.pointer("/params/name").and_then(Value::as_str) {
            asked.push(("params", hash(vec![("name", text(tool))])));
        }
        let kept = headers
            .iter()
            .filter(|(name, _)| ["content-type", "mcp-session-id"].contains(&name.as_str()))
            .map(|(name, value)| {
                // A SESSION ID IS A CREDENTIAL to the server that minted it.
                let value = if name == "mcp-session-id" {
                    "recorded-session"
                } else {
                    value
                };
                hash(vec![("name", text(name)), ("value", text(value))])
            })
            .collect();
        let doc = hash(vec![
            (
                "when",
                hash(vec![
                    ("scheme", text("https")),
                    ("host", text(host)),
                    ("path", text("/recorded/mcp")),
                    ("method", text("POST")),
                    ("json_body_includes", Yaml::Array(vec![hash(asked)])),
                ]),
            ),
            (
                "then",
                hash(vec![
                    ("status", Yaml::Integer(i64::from(*status))),
                    ("header", Yaml::Array(kept)),
                    ("body", text(&redacted_body(body))),
                ]),
            ),
        ]);
        yaml_rust2::YamlEmitter::new(&mut out).dump(&doc).unwrap();
        out.push('\n');
    }
    out
}

/// The recorded server in memory answers a dispatch as the real one, replayed
/// to the live client over TLS, does: the tool it serves, and one it does not.
///
/// Fails by: the double answering either call otherwise than the recording, or
/// the client reading its answers otherwise off the wire.
// CONTRACT: mcp_served
#[test]
fn the_memory_server_answers_what_the_recorded_server_answers() {
    let recording = include_str!("../fixtures/mcp/session-toolbox.yaml");
    let recorded = &yaml_rust2::YamlLoader::load_from_str(recording).unwrap()[0]["when"];
    let wiring = batten::mcp::Wiring {
        source: "recorded".to_owned(),
        endpoint: format!(
            "https://{}{}",
            recorded["host"].as_str().unwrap(),
            recorded["path"].as_str().unwrap()
        ),
        headers: Vec::new(),
        credential: None,
    };
    let home = common::scratch("mcp-contract");
    let server = httpmock::MockServer::start();
    server.playback_from_yaml(recording);
    let live =
        batten::fetch::Answering::network().with_env(crate::rest_contract::through(&server, &home));
    let memory = batten::mcp_served::Served::recorded().unwrap().answering();
    let [declared, absent] = TOOLS.map(|tool| {
        let [wire, double] = [&live, &memory].map(|answering| {
            batten::mcp::dispatch(answering, &wiring, tool, &json!({}))
                .map_err(|refusal| refusal.to_string())
        });
        assert_eq!(wire, double, "{tool}");
        double
    });
    assert!(declared.is_ok(), "the recorded tool answers: {declared:?}");
    assert!(absent.is_err(), "an absent tool is refused: {absent:?}");
}

/// Records batten's own dispatch to the host's session toolbox, through the
/// wiring `batten.toml` declares, into [`RECORDING`]. Run on purpose to refresh
/// what the contract replays:
/// `cargo nextest run --run-ignored only -E 'test(record_the_session_toolbox)'`.
#[ignore = "records the live session toolbox into the committed recording"]
#[test]
fn record_the_session_toolbox() {
    let config: toml::Table = common::committed_config_text().parse().unwrap();
    let config: batten::config_model::McpConfig = config["mcp"].clone().try_into().unwrap();
    let cache = batten::run_cache::ParseCache::off();
    let wiring = batten::mcp::wiring(
        &cache,
        cache.files(),
        &config,
        Path::new("."),
        "Claude_Code_Remote",
    )
    .expect("this host declares its session toolbox");
    let heard: Arc<Mutex<Vec<Exchange>>> = Arc::default();
    let hearing = Arc::clone(&heard);
    let answering = batten::fetch::Answering::by(Box::new(move |calls| {
        let answers = batten::fetch::spend(&batten::fetch::Answering::network(), calls)?;
        let mut heard = hearing.lock().unwrap();
        for (call, answer) in calls.iter().zip(&answers) {
            heard.push((
                batten_facts::json::from_slice(call.body.unwrap()).unwrap(),
                answer.status,
                answer.headers.clone(),
                String::from_utf8(answer.body.clone()).unwrap(),
            ));
        }
        Ok(answers)
    }));
    for tool in TOOLS {
        let _ = batten::mcp::dispatch(&answering, &wiring, tool, &json!({}));
    }
    // ONE HANDSHAKE IS KEPT: the second call's repeats the first's.
    let mut exchanges = std::mem::take(&mut *heard.lock().unwrap());
    assert_eq!(exchanges.len(), 6, "two dispatches of three requests each");
    exchanges.drain(3..5);
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(RECORDING);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, recording_of(&wiring.endpoint, &exchanges)).unwrap();
}
