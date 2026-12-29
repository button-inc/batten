//! Exhausting a `_` arm over an enum of our own, by clippy's own suggestion.
//!
//! `clippy::wildcard_enum_match_arm` names the variants a `_` stands for, so
//! the rewrite is the compiler's and never a guess at the type from syntax.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use rustfix::{Filter, Suggestion};

use crate::fix::{Code, Streams, diagnostics, site};

/// What clippy would put in place of each `_` arm over an enum.
#[derive(Debug, Default)]
pub struct Arms {
    /// The arms over enums this workspace declares, by the file each edits.
    pub edits: BTreeMap<String, Vec<Suggestion>>,
    /// The arms over another crate's enums, `path:line`: exhausting one ties
    /// this code to variants it does not own, so each is a person's decision.
    pub foreign: BTreeSet<String>,
}

/// The missing variants clippy names for each `_` arm in `streams`, kept where
/// `own` answers that the workspace declares the enum.
///
/// Clippy marks them `MaybeIncorrect`, as the arm may have been meant to take
/// a later variant too; over an enum of our own that is the decision
/// `rules/rust/types.md` already made.
#[must_use]
pub fn arms(streams: Streams<'_>, own: &dyn Fn(&str) -> bool) -> Arms {
    let mut arms = Arms::default();
    let mut seen: BTreeSet<(String, usize)> = BTreeSet::new();
    let read = [streams.non_test, streams.unit_test, streams.other];
    for diagnostic in read.into_iter().flat_map(diagnostics) {
        if diagnostic.code != Code::WildcardArm {
            continue;
        }
        let named = rustfix::get_suggestions_from_json(
            &diagnostic.json,
            &HashSet::new(),
            Filter::Everything,
        )
        .unwrap_or_default();
        for suggestion in named {
            let Some((file, range)) = site(&suggestion) else {
                continue;
            };
            if !seen.insert((file.clone(), range.start)) {
                continue;
            }
            let replacement = &suggestion.solutions[0].replacements[0];
            if enum_named(&replacement.replacement).is_some_and(own) {
                arms.edits.entry(file).or_default().push(suggestion);
            } else {
                let line = replacement.snippet.line_range.start.line;
                arms.foreign.insert(format!("{file}:{line}"));
            }
        }
    }
    arms
}

/// The enum the first pattern of `A::B | A::C(..)` names: the segment before
/// its variant.
fn enum_named(patterns: &str) -> Option<&str> {
    let first = patterns.split(" | ").next()?;
    let path = first.split(['(', '{']).next()?.trim();
    path.rsplit("::").nth(1)
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a test's setup panics on failure")]
mod tests {
    use super::*;
    use crate::fix::{apply, may_apply, plan};

    /// Fails by: a `_` over an enum the workspace declares left in place, one
    /// over another crate's enum exhausted, or one arm applied once per build
    /// that reported it.
    #[test]
    fn a_wildcard_arm_is_exhausted_over_our_own_enum_only() {
        const MATCH: &str = "match a { A::X => 1, _ => 2 }\nmatch k { K::X => 1, _ => 2 }\n";
        let arm = |start: usize, line: usize, patterns: &str| {
            let span = serde_json::json!({
                "file_name": "src/a.rs", "byte_start": start, "byte_end": start + 1,
                "line_start": line, "line_end": line, "column_start": 1, "column_end": 2,
                "is_primary": true, "text": [], "label": null,
                "suggested_replacement": patterns,
                "suggestion_applicability": "MaybeIncorrect", "expansion": null
            });
            let message = serde_json::json!({
                "message": "wildcard match", "level": "error", "spans": [span],
                "code": {"code": "clippy::wildcard_enum_match_arm", "explanation": null},
                "children": [{
                    "message": "try", "code": null, "level": "help",
                    "spans": [span], "children": [], "rendered": null
                }],
                "rendered": "wildcard match"
            });
            format!(
                "{}\n",
                serde_json::json!({"reason": "compiler-message", "message": message})
            )
        };
        let ours = arm(21, 1, "A::Y(..) | A::Z { .. }");
        let both = format!("{ours}{}", arm(51, 2, "other::K::Y | other::K::Z"));
        let streams = Streams {
            non_test: &both,
            unit_test: &ours,
            other: "",
        };
        assert!(may_apply(&plan(streams, &|_| None)), "a finding, no error");
        let arms = arms(streams, &|name| name == "A");
        assert_eq!(
            apply(MATCH, &arms.edits["src/a.rs"]).expect("applies"),
            "match a { A::X => 1, A::Y(..) | A::Z { .. } => 2 }\nmatch k { K::X => 1, _ => 2 }\n"
        );
        assert_eq!(arms.foreign, BTreeSet::from([String::from("src/a.rs:2")]));
    }
}
