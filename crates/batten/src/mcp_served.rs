//! An MCP server answered in memory, from a conversation a real one had
//! (CLOUD-2904).
//!
//! The base is the recording `tests/fixtures/mcp/session-toolbox.yaml`, made by
//! batten's own client against a live server and kept in httpmock's format;
//! `tests/it/mcp_contract.rs` replays the same file through httpmock to the
//! unchanged client and holds the two answers equal. A case starts from
//! [`Served::recorded`] and overrides, by value, only what it is about: a
//! tool's result, the session the handshake mints, the notification's status.
//!
//! Test and debug builds alone, as [`crate::fetch::Answering::by`] is.

use std::sync::{Arc, Mutex, PoisonError};

use batten_facts::json::{Value, from_slice, from_str, json};
use yaml_rust2::{Yaml, YamlLoader};

use crate::fetch::{Answering, Call, Response};

const RECORDING: &str = include_str!("../tests/fixtures/mcp/session-toolbox.yaml");

const SESSION_HEADER: &str = "mcp-session-id";

/// The requests a server was sent: each one's headers and document, in order.
pub type Heard = Arc<Mutex<Vec<(Vec<(String, String)>, Value)>>>;

/// One MCP server's answers, by what is asked of it.
#[derive(Debug, Clone)]
pub struct Served {
    handshake: Response,
    acknowledged: Response,
    /// The tools it serves, each with its answer.
    tools: Vec<(String, Response)>,
    /// What it answers a tool it does not serve.
    refused: Response,
    heard: Heard,
}

token_enum! {
    /// The methods batten's client sends.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Method by as_str {
        Initialize => "initialize",
        Initialized => "notifications/initialized",
        CallTool => "tools/call",
    }
}

/// The method a request names, or `None` for one batten never sends.
fn method_named(name: &str) -> Option<Method> {
    Method::ALL.iter().copied().find(|one| one.as_str() == name)
}

/// One recorded answer as the client would have received it.
fn answer_of(then: &Yaml) -> Response {
    let text = |value: &Yaml| value.as_str().unwrap_or_default().to_owned();
    Response {
        status: then["status"]
            .as_i64()
            .and_then(|status| u16::try_from(status).ok())
            .unwrap_or_default(),
        body: text(&then["body"]).into_bytes(),
        headers: then["header"]
            .as_vec()
            .into_iter()
            .flatten()
            .map(|header| (text(&header["name"]), text(&header["value"])))
            .collect(),
    }
}

/// A result answered as a server answers one, unframed.
fn result_of(result: &Value) -> Response {
    Response {
        status: 200,
        body: json!({"jsonrpc": "2.0", "id": 2, "result": result})
            .to_string()
            .into_bytes(),
        headers: vec![("content-type".to_owned(), "application/json".to_owned())],
    }
}

impl Served {
    /// The recorded server: it serves the tool the recording called, and
    /// refuses every other as the recording was refused.
    ///
    /// # Errors
    ///
    /// The recording is unreadable or short of one of its four exchanges.
    pub fn recorded() -> anyhow::Result<Self> {
        let documents = YamlLoader::load_from_str(RECORDING)?;
        let mut handshake = None;
        let mut acknowledged = None;
        let mut tools = Vec::new();
        let mut refused = None;
        for document in &documents {
            let asked = &document["when"]["json_body_includes"][0];
            let answer = answer_of(&document["then"]);
            let method = asked["method"].as_str().and_then(method_named);
            match method {
                Some(Method::Initialize) => handshake = Some(answer),
                Some(Method::Initialized) => acknowledged = Some(answer),
                Some(Method::CallTool) => {
                    let body = String::from_utf8_lossy(&answer.body);
                    if from_str::<Value>(&crate::mcp::frame(&body))?
                        .get("error")
                        .is_some()
                    {
                        refused = Some(answer);
                    } else if let Some(tool) = asked["params"]["name"].as_str() {
                        tools.push((tool.to_owned(), answer));
                    }
                }
                None => {}
            }
        }
        match (handshake, acknowledged, refused) {
            (Some(handshake), Some(acknowledged), Some(refused)) if !tools.is_empty() => Ok(Self {
                handshake,
                acknowledged,
                tools,
                refused,
                heard: Heard::default(),
            }),
            _ => anyhow::bail!("the recorded MCP conversation is short of an exchange"),
        }
    }

    /// This server, answering `tool` with `result`.
    #[must_use]
    pub fn serving(mut self, tool: &str, result: &Value) -> Self {
        self.tools.retain(|(name, _)| name != tool);
        self.tools.push((tool.to_owned(), result_of(result)));
        self
    }

    /// This server, refusing a tool it does not serve with `error`, answered as
    /// the recorded refusal was.
    #[must_use]
    pub fn refusing(mut self, error: &Value) -> Self {
        self.refused.body = json!({"jsonrpc": "2.0", "id": 2, "error": error})
            .to_string()
            .into_bytes();
        self
    }

    /// This server, its handshake minting `session` (empty is a header with no
    /// value).
    #[must_use]
    pub fn minting(mut self, session: &str) -> Self {
        self.handshake
            .headers
            .retain(|(name, _)| name != SESSION_HEADER);
        self.handshake
            .headers
            .push((SESSION_HEADER.to_owned(), session.to_owned()));
        self
    }

    /// This server, answering the client's notification with `status`.
    #[must_use]
    pub const fn acknowledging(mut self, status: u16) -> Self {
        self.acknowledged.status = status;
        self
    }

    /// Every request this server is sent, as it hears them.
    #[must_use]
    pub fn heard(&self) -> Heard {
        Arc::clone(&self.heard)
    }

    fn answer(&self, call: &Call<'_>) -> Response {
        let request: Value = from_slice(call.body.unwrap_or_default()).unwrap_or_default();
        let method = request.get("method").and_then(Value::as_str);
        let answer = match method.and_then(method_named) {
            Some(Method::Initialize) => &self.handshake,
            Some(Method::Initialized) => &self.acknowledged,
            Some(Method::CallTool) | None => {
                let asked = request.pointer("/params/name").and_then(Value::as_str);
                self.tools
                    .iter()
                    .find(|(tool, _)| Some(tool.as_str()) == asked)
                    .map_or(&self.refused, |(_, answer)| answer)
            }
        };
        self.heard
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((call.headers.to_vec(), request));
        answer.clone()
    }

    /// A run's calls answered by this server.
    #[must_use]
    pub fn answering(self) -> Answering {
        Answering::by(Box::new(move |calls: &[Call<'_>]| {
            Ok(calls.iter().map(|call| self.answer(call)).collect())
        }))
    }
}
