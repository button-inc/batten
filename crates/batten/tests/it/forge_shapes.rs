//! The forge's published answer shapes, recorded and held to a real answer
//! (CLOUD-2904).
//!
//! GitHub publishes a description of its API, which its own client library
//! ships as `@octokit/openapi` (MIT). The recorder reduces it to the calls
//! this workspace makes; `forge_shape::strays` holds every answer a case types
//! to it. The description is proven in turn against the forge's own recorded
//! answers, so neither a case nor the description stands alone.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::io::Read as _;
use std::path::Path;

use batten_facts::json::{Map, Value, from_reader, from_str, json};

/// The description's version, and so the shapes'. A move is a re-record, its
/// diff naming what the forge changed.
const DESCRIPTION: &str = "24.0.0";

/// Every call this workspace makes of the forge.
const CALLS: &[&str] = &[
    "DELETE /repos/{owner}/{repo}/git/refs/{ref}",
    "GET /repos/{owner}/{repo}",
    "GET /repos/{owner}/{repo}/actions/runs",
    "GET /repos/{owner}/{repo}/actions/runs/{run_id}",
    "GET /repos/{owner}/{repo}/actions/runs/{run_id}/jobs",
    "GET /repos/{owner}/{repo}/actions/workflows/{workflow_id}/runs",
    "GET /repos/{owner}/{repo}/attestations/{subject_digest}",
    "GET /repos/{owner}/{repo}/branches",
    "GET /repos/{owner}/{repo}/commits",
    "GET /repos/{owner}/{repo}/commits/{commit_sha}/pulls",
    "GET /repos/{owner}/{repo}/commits/{ref}",
    "GET /repos/{owner}/{repo}/commits/{ref}/check-runs",
    "GET /repos/{owner}/{repo}/commits/{ref}/check-suites",
    "GET /repos/{owner}/{repo}/commits/{ref}/status",
    "GET /repos/{owner}/{repo}/compare/{basehead}",
    "GET /repos/{owner}/{repo}/contents/{path}",
    "GET /repos/{owner}/{repo}/git/commits/{commit_sha}",
    "GET /repos/{owner}/{repo}/git/ref/{ref}",
    "GET /repos/{owner}/{repo}/git/tags/{tag_sha}",
    "GET /repos/{owner}/{repo}/immutable-releases",
    "GET /repos/{owner}/{repo}/issues",
    "GET /repos/{owner}/{repo}/issues/{issue_number}/comments",
    "GET /repos/{owner}/{repo}/pulls",
    "GET /repos/{owner}/{repo}/pulls/{pull_number}",
    "GET /repos/{owner}/{repo}/pulls/{pull_number}/commits",
    "GET /repos/{owner}/{repo}/pulls/{pull_number}/files",
    "GET /repos/{owner}/{repo}/releases",
    "GET /repos/{owner}/{repo}/releases/assets/{asset_id}",
    "GET /repos/{owner}/{repo}/releases/latest",
    "GET /repos/{owner}/{repo}/releases/tags/{tag}",
    "GET /repos/{owner}/{repo}/releases/{release_id}",
    "GET /repos/{owner}/{repo}/rulesets",
    "GET /repos/{owner}/{repo}/rulesets/{ruleset_id}",
    "GET /repos/{owner}/{repo}/tags",
    "GET /user",
    "PATCH /repos/{owner}/{repo}/git/refs/{ref}",
    "PATCH /repos/{owner}/{repo}/pulls/{pull_number}",
    "PATCH /repos/{owner}/{repo}/releases/{release_id}",
    "GET /repos/{owner}/{repo}/actions/workflows",
    "POST /repos/{owner}/{repo}/actions/runs/{run_id}/cancel",
    "POST /repos/{owner}/{repo}/actions/workflows/{workflow_id}/dispatches",
    "POST /repos/{owner}/{repo}/git/blobs",
    "POST /repos/{owner}/{repo}/git/commits",
    "POST /repos/{owner}/{repo}/git/refs",
    "POST /repos/{owner}/{repo}/git/trees",
    "POST /repos/{owner}/{repo}/issues",
    "POST /repos/{owner}/{repo}/issues/{issue_number}/comments",
    "POST /repos/{owner}/{repo}/pulls",
    "POST /repos/{owner}/{repo}/releases",
    "POST /repos/{owner}/{repo}/statuses/{sha}",
];

/// The forge's own recorded answers, each beside the call it answered. What
/// one holds and the description lacks joins the shapes, and every one is held
/// to them.
const RECORDED: &[(&str, &str)] = &[
    (
        "GET /repos/{owner}/{repo}",
        include_str!("../fixtures/forge/claude-code/agent-proxy/200.yaml"),
    ),
    (
        "GET /repos/{owner}/{repo}",
        include_str!("../fixtures/forge/claude-code/anonymous/403.yaml"),
    ),
];

/// A recording's path, status and answered document.
fn recorded(recording: &str) -> (String, u16, String) {
    let document = &yaml_rust2::YamlLoader::load_from_str(recording).unwrap()[0];
    (
        document["when"]["path"].as_str().unwrap().to_owned(),
        u16::try_from(document["then"]["status"].as_i64().unwrap()).unwrap(),
        document["then"]["body"].as_str().unwrap().to_owned(),
    )
}

/// One schema reduced: its types, and the shapes of what it holds.
#[derive(Clone, Default)]
struct Shape {
    types: BTreeSet<String>,
    fields: BTreeMap<String, Shape>,
    items: Option<Box<Shape>>,
    others: Option<Box<Shape>>,
}

impl Shape {
    fn any() -> Self {
        Self {
            types: BTreeSet::from(["any".to_owned()]),
            ..Self::default()
        }
    }

    /// The shape one real answer shows.
    fn seen(value: &Value) -> Self {
        let mut own = Self::default();
        let kind = match value {
            Value::Null => "null",
            Value::Bool(_) => "boolean",
            Value::Number(number) if number.is_f64() => "number",
            Value::Number(_) => "integer",
            Value::String(_) => "string",
            Value::Array(items) => {
                own.items = items.iter().map(Self::seen).reduce(Self::or).map(Box::new);
                "array"
            }
            Value::Object(fields) => {
                own.fields = fields
                    .iter()
                    .map(|(name, field)| (name.clone(), Self::seen(field)))
                    .collect();
                "object"
            }
        };
        own.types.insert(kind.to_owned());
        own
    }

    /// Both alternatives at once: an answer may be either, so what either
    /// allows is allowed.
    fn or(mut self, other: Self) -> Self {
        fn either(a: Option<Box<Shape>>, b: Option<Box<Shape>>) -> Option<Box<Shape>> {
            match (a, b) {
                (Some(a), Some(b)) => Some(Box::new(a.or(*b))),
                (a, b) => a.or(b),
            }
        }
        if self.types.contains("any") || other.types.contains("any") {
            return Self::any();
        }
        self.types.extend(other.types);
        for (name, shape) in other.fields {
            let held = self.fields.remove(&name);
            self.fields.insert(
                name,
                held.map_or_else(|| shape.clone(), |held| held.or(shape.clone())),
            );
        }
        self.items = either(self.items, other.items);
        self.others = either(self.others, other.others);
        self
    }

    /// As `forge_shape` reads it: a bare type list where nothing is held, else
    /// an object naming the types under the empty key.
    fn rendered(&self) -> Value {
        let types = self.types.iter().cloned().collect::<Vec<_>>().join("|");
        if self.fields.is_empty() && self.items.is_none() && self.others.is_none() {
            return Value::String(types);
        }
        let mut out = Map::new();
        out.insert(String::new(), Value::String(types));
        if !self.fields.is_empty() {
            let fields = self
                .fields
                .iter()
                .map(|(name, shape)| (name.clone(), shape.rendered()))
                .collect();
            out.insert("fields".to_owned(), Value::Object(fields));
        }
        for (name, held) in [("items", &self.items), ("others", &self.others)] {
            if let Some(shape) = held {
                out.insert(name.to_owned(), shape.rendered());
            }
        }
        Value::Object(out)
    }
}

/// `schema` of the description `api` reduced; a schema met again inside itself
/// is any answer, so a recursive one ends.
fn reduced(api: &Value, schema: &Value, within: &[&str]) -> Shape {
    if let Some(name) = schema.get("$ref").and_then(Value::as_str) {
        if within.contains(&name) {
            return Shape::any();
        }
        let named = api.pointer(name.trim_start_matches('#')).unwrap();
        return reduced(api, named, &[within, &[name]].concat());
    }
    let mut own = Shape::default();
    match schema.get("type") {
        Some(Value::String(kind)) => {
            own.types.insert(kind.clone());
        }
        Some(Value::Array(kinds)) => own.types.extend(
            kinds
                .iter()
                .filter_map(|kind| Some(kind.as_str()?.to_owned())),
        ),
        _ if schema.get("properties").is_some() => {
            own.types.insert("object".to_owned());
        }
        _ => {}
    }
    if schema.get("nullable") == Some(&Value::Bool(true)) {
        own.types.insert("null".to_owned());
    }
    if let Some(Value::Object(properties)) = schema.get("properties") {
        for (name, property) in properties {
            own.fields
                .insert(name.clone(), reduced(api, property, within));
        }
    }
    own.items = schema
        .get("items")
        .map(|items| Box::new(reduced(api, items, within)));
    own.others = match schema.get("additionalProperties") {
        Some(Value::Object(extra)) if !extra.is_empty() => Some(Box::new(reduced(
            api,
            &Value::Object(extra.clone()),
            within,
        ))),
        Some(Value::Bool(true)) if own.fields.is_empty() => Some(Box::new(Shape::any())),
        _ => None,
    };
    let alternatives = ["allOf", "anyOf", "oneOf"]
        .into_iter()
        .filter_map(|key| schema.get(key).and_then(Value::as_array))
        .flatten()
        .map(|part| reduced(api, part, within))
        .reduce(Shape::or);
    match alternatives {
        Some(shape) => shape.or(own),
        None if own.types.is_empty() => Shape::any(),
        None => own,
    }
}

/// Records the shapes from the description GitHub publishes, fetched by
/// batten's own client from the npm registry:
/// `cargo nextest run --run-ignored only -E 'test(record_the_forge_shapes)'`.
#[ignore = "records the published forge description into the committed shapes"]
#[test]
fn record_the_forge_shapes() {
    let url = format!("https://registry.npmjs.org/@octokit/openapi/-/openapi-{DESCRIPTION}.tgz");
    let got = batten::fetch::get(&batten::fetch::Answering::network(), &url, &[]).unwrap();
    assert_eq!(got.status, 200, "{url}");
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(got.body.as_slice()));
    let api: Value = archive
        .entries()
        .unwrap()
        .map(Result::unwrap)
        .find(|entry| {
            entry.path().unwrap().as_ref() == Path::new("package/generated/api.github.com.json")
        })
        .map(|entry| from_reader(std::io::BufReader::new(entry.take(u64::MAX))).unwrap())
        .expect("the package holds the description");
    let mut out = String::new();
    for call in CALLS {
        let (method, path) = call.split_once(' ').unwrap();
        let answers = &api["paths"][path][method.to_lowercase()]["responses"];
        let answers = answers
            .as_object()
            .unwrap_or_else(|| panic!("{call} is not described"));
        let mut by_status = Map::new();
        for (status, answer) in answers {
            let answer = match answer.get("$ref").and_then(Value::as_str) {
                Some(name) => api.pointer(name.trim_start_matches('#')).unwrap(),
                None => answer,
            };
            if let Some(schema) = answer.pointer("/content/application~1json/schema") {
                let shape = RECORDED
                    .iter()
                    .filter(|(of, _)| of == call)
                    .map(|(_, recording)| recorded(recording))
                    .filter(|(_, answered, _)| answered.to_string() == *status)
                    .map(|(_, _, body)| Shape::seen(&from_str(&body).unwrap()))
                    .fold(reduced(&api, schema, &[]), Shape::or);
                by_status.insert(status.clone(), shape.rendered());
            }
        }
        writeln!(out, "{call}\t{}", Value::Object(by_status)).unwrap();
    }
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../batten-facts/tests/fixtures/forge-shapes.tsv");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, out).unwrap();
}

/// The forge's own recorded answers conform to the shapes its description
/// gives them, so what holds a case's typed answer is what the forge says.
///
/// Fails by: a recorded field the shapes lack or type otherwise, which is the
/// description behind the forge, or the reduction dropping part of it.
#[test]
fn the_recorded_forge_answers_conform_to_the_published_shapes() {
    for (_, recording) in RECORDED {
        let (path, status, body) = recorded(recording);
        assert_ne!(
            from_str::<Value>(&body).unwrap(),
            json!({}),
            "the recording holds an answer"
        );
        assert_eq!(
            batten_facts::forge_shape::strays("GET", path.trim_start_matches('/'), status, &body),
            Vec::<String>::new()
        );
    }
}
