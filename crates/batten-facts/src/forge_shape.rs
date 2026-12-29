//! What a case's typed forge answer is held to: the shape the forge publishes
//! for that call (CLOUD-2904).
//!
//! `tests/fixtures/forge-shapes.tsv` is GitHub's own API description, reduced
//! by the recorder in `crates/batten/tests/it/forge_shapes.rs` to the calls
//! this workspace makes: one line a call, `<METHOD> <path template>` and, for
//! each status, the names and types its answer holds. A case types only the
//! fields it is about; [`strays`] names each one the forge does not answer, so
//! a misspelled field or a wrong type fails the case that typed it rather than
//! standing for an answer no forge gives.
//!
//! Test and debug builds alone, as the fixtures it judges are.

use crate::token_enum;
use batten_facts::json::{Value, from_str};

const SHAPES: &str = include_str!("../tests/fixtures/forge-shapes.tsv");

/// What a call the description gives no answer for a refusal's status is held
/// to: the forge's basic error.
const REFUSAL: &str = r#"{"":"object","fields":{"documentation_url":"string","errors":"any","message":"string","status":"integer|string","url":"string"}}"#;

/// How closely `path` is what `template` names: the count of segments spelled
/// out, or `None` where it is another call's. A ref, a comparison or a file's
/// path may hold `/`, so where it comes last it takes every segment left.
fn likeness(template: &str, path: &str) -> Option<usize> {
    let mut asked = path.split('/');
    let mut spelled = 0;
    let mut parts = template.split('/').peekable();
    while let Some(part) = parts.next() {
        let given = asked.next().filter(|given| !given.is_empty())?;
        if part.starts_with('{') {
            if parts.peek().is_none() && ["{ref}", "{basehead}", "{path}"].contains(&part) {
                return Some(spelled);
            }
        } else if part == given {
            spelled += 1;
        } else {
            return None;
        }
    }
    asked.next().is_none().then_some(spelled)
}

/// The published answers to `method` on `path`, by status, or `None` for a
/// call the shapes do not hold.
fn published(method: &str, path: &str) -> Option<Value> {
    let (_, answers) = SHAPES
        .lines()
        .filter_map(|line| {
            let (call, answers) = line.split_once('\t')?;
            let (verb, template) = call.split_once(' ')?;
            let likeness = (verb == method)
                .then(|| likeness(template.trim_start_matches('/'), path))
                .flatten()?;
            Some((likeness, answers))
        })
        .max_by_key(|(likeness, _)| *likeness)?;
    from_str(answers).ok()
}

token_enum! {
    /// The types JSON Schema names, and `any` for a schema that names none.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Kind by as_str {
        Any => "any",
        Null => "null",
        Boolean => "boolean",
        Number => "number",
        Integer => "integer",
        String => "string",
        Array => "array",
        Object => "object",
    }
}

impl Kind {
    /// The type `value` is.
    fn of(value: &Value) -> Self {
        match value {
            Value::Null => Self::Null,
            Value::Bool(_) => Self::Boolean,
            Value::Number(number) if number.is_f64() => Self::Number,
            Value::Number(_) => Self::Integer,
            Value::String(_) => Self::String,
            Value::Array(_) => Self::Array,
            Value::Object(_) => Self::Object,
        }
    }

    /// The types `shape` allows, parsed from the reduction's spelling.
    fn allowed_by(shape: &Value) -> Vec<Self> {
        shape
            .as_str()
            .or_else(|| shape.get("").and_then(Value::as_str))
            .unwrap_or(Self::Any.as_str())
            .split('|')
            .filter_map(|name| Self::ALL.iter().copied().find(|kind| kind.as_str() == name))
            .collect()
    }

    /// Whether a value of type `other` is one of this type: an integer is a
    /// number.
    fn takes(self, other: Self) -> bool {
        self == Self::Any || self == other || (self, other) == (Self::Number, Self::Integer)
    }
}

fn walk(value: &Value, shape: &Value, at: &str, found: &mut Vec<String>) {
    let kind = Kind::of(value);
    let allowed = Kind::allowed_by(shape);
    if !allowed.iter().any(|one| one.takes(kind)) {
        let kind = kind.as_str();
        let wanted = allowed
            .iter()
            .map(|one| one.as_str())
            .collect::<Vec<_>>()
            .join(" or ");
        found.push(format!("{at}: {kind}, where the forge answers {wanted}"));
        return;
    }
    if allowed.contains(&Kind::Any) {
        return;
    }
    match value {
        Value::Array(items) => {
            if let Some(each) = shape.get("items") {
                for (n, item) in items.iter().enumerate() {
                    walk(item, each, &format!("{at}[{n}]"), found);
                }
            }
        }
        Value::Object(fields) => {
            let named = shape.get("fields");
            let others = shape.get("others");
            for (name, field) in fields {
                let at = format!("{at}.{name}");
                match named.and_then(|named| named.get(name)).or(others) {
                    Some(shape) => walk(field, shape, &at, found),
                    None if named.is_some() => {
                        found.push(format!("{at}: no field of the forge's answer"));
                    }
                    None => {}
                }
            }
        }
        _ => {}
    }
}

/// Where `body`, a case's answer of `status` to `method` on `path` (no host,
/// no query), says what the forge's published answer never does. Empty where it
/// conforms, is no JSON document (a case about an unreadable answer), or answers
/// a call no path of the forge's has.
#[must_use]
pub fn strays(method: &str, path: &str, status: u16, body: &str) -> Vec<String> {
    let Ok(value) = from_str::<Value>(body) else {
        return Vec::new();
    };
    let Some(answers) = published(method, path) else {
        // A REPOSITORY'S OWN ROUTE IS ALWAYS KNOWN: a call the shapes lack is
        // one added since they were recorded. Anything shorter is a transport
        // case's own invented path.
        // `ccr/` is a proxy's own route beside the forge's, described by nobody.
        let owned =
            path.starts_with("repos/") && path.split('/').count() > 3 && !path.contains("/ccr/");
        return if owned {
            vec![format!(
                "{method} {path}: not in forge-shapes.tsv; add the call and re-record"
            )]
        } else {
            Vec::new()
        };
    };
    let refusal = || from_str::<Value>(REFUSAL).ok();
    let shape = match answers.get(status.to_string()) {
        Some(shape) => Some(shape.clone()),
        None if status >= 400 => refusal(),
        None => None,
    };
    let mut found = Vec::new();
    match shape {
        Some(shape) => walk(
            &value,
            &shape,
            &format!("{method} {path} {status}"),
            &mut found,
        ),
        None => found.push(format!(
            "{method} {path}: the forge answers no document with status {status}"
        )),
    }
    found
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    /// Fails by: a placeholder matching over a spelled segment, a ref's `/`
    /// ending its placeholder, or a longer path taken for a shorter call.
    #[test]
    fn a_call_is_named_by_the_template_that_spells_most_of_it() {
        assert_eq!(likeness("repos/{o}/{r}", "repos/a/b"), Some(1));
        assert_eq!(likeness("repos/{o}/{r}/pulls", "repos/a/b"), None);
        assert_eq!(likeness("repos/{o}/{r}/pulls", "repos/a/b/pulls/1"), None);
        assert_eq!(
            likeness("repos/{o}/{r}/git/ref/{ref}", "repos/a/b/git/ref/heads/x/y"),
            Some(3)
        );
        let latest = published("GET", "repos/a/b/releases/latest").unwrap();
        assert!(latest.get("200").is_some());
    }

    /// Fails by: a misspelled field, a wrong type at any depth, or a status the
    /// call never answers taken as the forge's; or a field it does answer
    /// refused.
    #[test]
    fn an_answer_the_forge_never_gives_is_named_where_it_strays() {
        let path = "repos/a/b/pulls/7";
        let of = |status, body| strays("GET", path, status, body);
        assert_eq!(of(200, r#"{"number":7,"head":{"sha":"x"}}"#), [""; 0]);
        assert_eq!(
            of(200, r#"{"nummer":7}"#),
            ["GET repos/a/b/pulls/7 200.nummer: no field of the forge's answer"]
        );
        assert_eq!(
            of(200, r#"{"head":{"sha":7}}"#),
            ["GET repos/a/b/pulls/7 200.head.sha: integer, where the forge answers string"]
        );
        assert_eq!(of(404, r#"{"message":"Not Found"}"#), [""; 0]);
        assert_eq!(of(204, "{}").len(), 1);
        assert_eq!(of(200, "not json"), [""; 0]);
        assert_eq!(strays("GET", "repos/x", 200, r#"{"a":1}"#), [""; 0]);
        assert_eq!(strays("GET", "repos/a/b/novel", 200, "{}").len(), 1);
    }
}
