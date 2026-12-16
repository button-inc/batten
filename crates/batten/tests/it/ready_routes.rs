//! Every mediated ready route funnels through the one gated door (CLOUD-2260).
//!
//! The receipt rows key on `gh pr ready`, so a ready reached any other way — a
//! hand-written `markPullRequestReadyForReview` mutation through `gh api` — buys
//! the same CI matrix with none of the receipts asked for. These cases run over
//! THIS repository's committed rows, because a fixture config would prove a row
//! nobody ships.

// Panicking on setup failure is the idiomatic way for a test to fail loudly.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::common;

/// This repository's own rows and modules, read where they are committed and
/// decided in-process (CLOUD-2904); `name` only labels the case.
fn repo(name: &str) -> &str {
    name
}

/// The rule that refused `command`, or `None` when nothing did.
fn refusing(dir: &str, command: &str) -> Option<String> {
    let _ = dir;
    let envelope = batten_facts::json::json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "Bash",
        "tool_input": {"command": command},
    });
    match common::decided(&envelope.to_string()) {
        Some((word, cause)) if word == "deny" || word == "ask" => common::refusing_rule(&cause),
        _ => None,
    }
}

/// A GraphQL ready mutation is refused by `review reach loose`, and a `gh api`
/// call that readies nothing is not. Without the second arm the row could ban
/// every forge read and still pass the first.
#[test]
fn a_hand_written_ready_mutation_is_refused_and_a_plain_api_read_is_not() {
    let dir = repo("ready-route-graphql");
    let mutation = "gh api graphql -f query='mutation{markPullRequestReadyForReview(input:{pullRequestId:\"PR_x\"}){clientMutationId}}'";
    assert_eq!(
        refusing(dir, mutation).as_deref(),
        Some("review reach loose")
    );
    for read in [
        "gh api repos/o/r/pulls/1",
        "gh api graphql -f query='{repository(owner:\"o\",name:\"r\"){pullRequest(number:1){timelineItems(itemTypes:[READY_FOR_REVIEW_EVENT],first:5){nodes{... on ReadyForReviewEvent{createdAt}}}}}}'",
    ] {
        assert_ne!(
            refusing(dir, read).as_deref(),
            Some("review reach loose"),
            "{read}"
        );
    }
}
