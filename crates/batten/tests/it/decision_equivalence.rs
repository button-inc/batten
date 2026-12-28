//! Every committed mediated row decides as it did (CLOUD-2904).
//!
//! The load path under the mediated boundary is being moved: the config model
//! and its loader into a crate of their own, and three git/store reads out of
//! the modules that move. None of that may change a decision. So the whole
//! committed policy decides a fixed corpus, and the verdicts are frozen in a
//! snapshot: a change that moves one verdict, or drops a row, turns this red.
//!
//! The corpus is one Bash call per committed `shape` row, built from that
//! row's own `pattern` (and `contains`, where it has one), so a row that stops
//! firing is seen; plus every Claude Code hook fixture; plus the commands the
//! mediated suites assert over. The tree's facts are could-not-look, as every
//! in-process decision in this suite is.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

/// The commands the mediated suites already assert over, allowed and refused.
const COMMANDS: &[&str] = &[
    "",
    "gh pr view 63 --json state",
    "gh pr merge 42 --rebase",
    "gh pr checks 63 --watch",
    "gh run watch 12345",
    "gh pr comment 63 --body \"/fast-forward\"",
    "gh pr create --draft --fill",
    "gh pr ready 63",
    "git push --force origin main",
    "git push --force-with-lease origin main",
    "git rebase origin/main",
    "git reset --hard HEAD~1",
    "git clean -fdx",
    "git status",
    "git commit -m 'fix: x'",
    "HK_SKIP_STEPS=batten-check git commit -m 'fix: x'",
    "mise run verify 2>&1 | tail -6",
    "mise run fmt",
    "cargo test",
    "sed -i 52s/a/b/ src/x.rs",
    "rm batten.toml",
    "cat .serena/memories/core.md",
    "echo x > batten.toml",
];

fn bash(command: &str) -> String {
    batten_facts::json::json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "Bash",
        "tool_input": { "command": command },
    })
    .to_string()
}

/// One line per payload: its label, the verdict word (or `-` for silence),
/// and the refusing rule's finding line.
fn line_by(policy: &batten::hook::Policy, label: &str, raw: &str) -> String {
    let decided = common::decided_by(policy, raw);
    let (word, reason) = decided.as_ref().map_or(("-", ""), |(word, reason)| {
        (word.as_str(), reason.lines().next().unwrap_or_default())
    });
    format!("{label}\t{word}\t{reason}")
}

#[test]
fn every_committed_row_decides_as_it_did() {
    // A CHECKOUT OF ITS OWN (#1276): a `while_marker` row reads the branch of
    // the working directory, and an unreadable one (a lap tree's detached
    // HEAD) arms the row, so `review open twice` decided by where the case
    // ran. A fixture on `main` with no marker answers alike everywhere.
    let checkout = common::scratch(&format!("decision-equivalence-{}", std::process::id()));
    common::init_repo(&checkout);
    let policy = common::committed_policy_for(&common::standing_in(&checkout));
    let line = |label: &str, raw: &str| line_by(&policy, label, raw);
    let config: toml::Table =
        toml::from_str(&common::committed_config()).expect("the committed config is TOML");
    let mut lines = Vec::new();
    for row in config["rule"].as_array().expect("[[rule]] rows") {
        let shaped = row.get("kind").and_then(toml::Value::as_str) == Some("shape")
            && row.get("scope").and_then(toml::Value::as_str) == Some("mediated_call");
        if !shaped {
            continue;
        }
        let id = row["id"].as_str().expect("a row id");
        let text = |key: &str| row.get(key).and_then(toml::Value::as_str);
        let payload = if let Some(pattern) = text("pattern") {
            bash(&text("contains").map_or_else(
                || pattern.to_owned(),
                |contains| format!("{pattern} {contains}"),
            ))
        } else {
            // A row selecting on a TOOL: that tool, with the input its own
            // columns name (`when_present`/`when_value`, `measures`).
            let tool = text("tool").expect("a shape row has a pattern or a tool");
            let mut input = batten_facts::json::Map::new();
            if let (Some(present), Some(value)) = (text("when_present"), text("when_value")) {
                let key = present.strip_prefix("input-").unwrap_or(present);
                input.insert(key.to_owned(), batten_facts::json::Value::from(value));
            }
            if text("measures") == Some("prompt") {
                input.insert(
                    String::from("prompt"),
                    batten_facts::json::Value::from("x".repeat(6100)),
                );
            }
            batten_facts::json::json!({
                "hook_event_name": "PreToolUse",
                "tool_name": tool,
                "tool_input": input,
            })
            .to_string()
        };
        lines.push(line(&format!("row {id}"), &payload));
    }
    let mut fixtures: Vec<_> =
        std::fs::read_dir(common::at_root("crates/batten/tests/fixtures/hooks"))
            .expect("the hook fixtures")
            .map(|entry| entry.expect("a fixture").path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("claude-code"))
                    && path
                        .extension()
                        .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
            })
            .collect();
    fixtures.sort();
    for path in fixtures {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let raw = batten::fsio::stream::source_text(&path).expect("read a fixture");
        lines.push(line(&format!("fixture {name}"), &raw));
    }
    for command in COMMANDS {
        lines.push(line(&format!("command {command:?}"), &bash(command)));
    }
    insta::assert_snapshot!(lines.join("\n"));
}
