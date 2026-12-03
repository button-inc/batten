# A session this repository dispatches runs the model and effort its owner set,
# and a call that names another, or names none, is refused (CLOUD-2949).
#
# Owner ruling, 2026-11-27: the dispatching session runs the larger model; every
# session it opens is Opus at low effort. Nothing read either argument, and the
# host's default is the wrong one: a `create_session` that omits `model`
# inherits the dispatcher's, and one that omits `effort` takes the host's.
#
# SO ABSENCE IS A FINDING. Both arguments are required, each judged on its own,
# and the refusal names which one (`model`, `effort`), never its value (rule 4).
#
# THE VALUES ARE THIS CONSUMER'S, which is why this is a module here and not a
# preset: which model family and which effort a dispatch may name is a fact
# about this repository's owner, not about dispatching.
#
# ONLY THE CALL THAT OPENS A SESSION. `send_message` carries neither argument:
# a session's model is fixed when it is opened.
#MUTANT-SUITE crates/batten/tests/it/dispatch_tier.rs
#MUTANT model-unread|s@^\tnot allowed_model$@\tfalse@|a_dispatch_on_another_model_or_none_is_refused
#MUTANT effort-unread|s@^\tnot allowed_effort$@\tfalse@|a_dispatch_at_another_effort_or_none_is_refused
#MUTANT every-call-judged|s@^\tendswith(input.call.tool, "__create_session")$@\ttrue@|a_call_that_opens_no_session_is_not_judged
#MUTANT revision-unread|s@^\tnot full_commit$@\tfalse@|a_dispatch_at_a_short_or_named_revision_is_refused
#MUTANT revision-unreached|s@^\tnot reached$@\tfalse@|a_dispatch_at_an_unknown_or_unpushed_commit_is_refused

# METADATA
# description: |
#   Bound to the MEDIATED-CALL surface: `input.call.arguments` is the tool's own
#   input, its `model` and `effort` for `create_session`.
#   THIS BLOCK IS YAML AND MUST STAY THE LAST COMMENT BLOCK BEFORE `package`.
# schemas:
#   - input: schema["policy-call.schema"]
package batten.dispatch_tier

import rego.v1

rules contains "call open wrong"

# The call that opens a sibling session, under whatever name the host gave the
# session connector.
opens if {
	input.call.event == "pre-tool"
	startswith(input.call.tool, "mcp__")
	endswith(input.call.tool, "__create_session")
}

model := object.get(input.call.arguments, "model", "")

effort := object.get(input.call.arguments, "effort", "")

# The family alias and nothing else: an exact model id is refused, so a
# dispatch has one spelling, the one this module names.
allowed_model if model == "opus"

allowed_effort if effort == "low"

violation contains {
	"rule": "call open wrong",
	"verdict": "call open wrong",
	"subjects": [{"artifact": "model"}],
} if {
	opens
	not allowed_model
}

violation contains {
	"rule": "call open wrong",
	"verdict": "call open wrong",
	"subjects": [{"artifact": "effort"}],
} if {
	opens
	not allowed_effort
}

# A DISPATCH FROM A REPOSITORY NAMES ONE FULL COMMIT ID. A short id is accepted
# by the call and fails at clone (`ref_not_found`, 2026-12-03); a branch name
# restores a saved checkout judged at the commit it was saved at; no revision
# at all is the default branch. A call that names no source is not a dispatch
# from a repository and is left alone.
revision := object.get(input.call.arguments, "source_revision", "")

sourced if object.get(input.call.arguments, "source_url", "") != ""

sourced if revision != ""

# The id's shape is the `git-object-id` pattern row in `batten.toml`.
full_commit if regex.match(data.batten.patterns["git-object-id"], revision)

violation contains {
	"rule": "call open wrong",
	"verdict": "call open wrong",
	"subjects": [{"artifact": "source_revision"}],
} if {
	opens
	sourced
	not full_commit
}

# A FULL ID MUST NAME A COMMIT A REMOTE CLONE CAN REACH. A well-formed id that
# names nothing, or a commit never pushed, passes the shape check and fails at
# clone. `dispatch-revision` answers from this clone with no network call:
# `known` (the object is a commit here) and `pushed` (a remote-tracking ref
# reaches it; implies `known`). A clone that could not answer leaves the fact
# `null` or absent, and that refuses too: an unproven commit is not admitted.
reached if {
	input.facts["dispatch-revision"].known == true
	input.facts["dispatch-revision"].pushed == true
}

violation contains {
	"rule": "call open wrong",
	"verdict": "call open wrong",
	"subjects": [{"artifact": "source_revision"}],
} if {
	opens
	full_commit
	not reached
}

open(arguments) := {"call": {
	"event": "pre-tool",
	"tool": "mcp__x__create_session",
	"arguments": arguments,
}}

test_an_opus_dispatch_at_low_effort_raises_nothing if {
	count(violation) == 0 with input as open({"model": "opus", "effort": "low"})
}

test_another_model_is_refused_by_name if {
	found := violation with input as open({"model": "other", "effort": "low"})
	found == {{"rule": "call open wrong", "verdict": "call open wrong", "subjects": [{"artifact": "model"}]}}
}

test_no_model_is_refused if {
	some found in violation with input as open({"effort": "low"})
	found.subjects == [{"artifact": "model"}]
}

test_another_effort_is_refused_by_name if {
	found := violation with input as open({"model": "opus", "effort": "medium"})
	found == {{"rule": "call open wrong", "verdict": "call open wrong", "subjects": [{"artifact": "effort"}]}}
}

test_no_effort_is_refused if {
	some found in violation with input as open({"model": "opus"})
	found.subjects == [{"artifact": "effort"}]
}

object_id := `^[0-9a-f]{40}$`

full_dispatch := open({
	"model": "opus",
	"effort": "low",
	"source_url": "https://example.test/r",
	"source_revision": "b8766788336386e605f68eb7c0b2e0f82e6b06da",
})

revision_dispatch(fact) := object.union(full_dispatch, {"facts": {"dispatch-revision": fact}})

refused_revision := {{"rule": "call open wrong", "verdict": "call open wrong", "subjects": [{"artifact": "source_revision"}]}}

test_a_full_commit_id_raises_nothing if {
	count(violation) == 0 with input as revision_dispatch({"known": true, "pushed": true})
		with data.batten.patterns["git-object-id"] as object_id
}

test_an_unknown_or_unpushed_commit_is_refused if {
	some fact in [{"known": false, "pushed": false}, {"known": true, "pushed": false}]
	found := violation with input as revision_dispatch(fact)
		with data.batten.patterns["git-object-id"] as object_id
	found == refused_revision
}

test_a_revision_the_clone_could_not_answer_is_refused if {
	found := violation with input as revision_dispatch(null)
		with data.batten.patterns["git-object-id"] as object_id
	found == refused_revision
	absent := violation with input as full_dispatch
		with data.batten.patterns["git-object-id"] as object_id
	absent == refused_revision
}

test_a_short_or_named_revision_is_refused if {
	some named in ["b87667883", "main", "B8766788336386E605F68EB7C0B2E0F82E6B06DA"]
	found := violation with input as open({
		"model": "opus",
		"effort": "low",
		"source_url": "https://example.test/r",
		"source_revision": named,
	})
		with data.batten.patterns["git-object-id"] as object_id
	found == {{"rule": "call open wrong", "verdict": "call open wrong", "subjects": [{"artifact": "source_revision"}]}}
}

test_a_source_with_no_revision_is_refused if {
	some found in violation with input as open({
		"model": "opus",
		"effort": "low",
		"source_url": "https://example.test/r",
	})
	found.subjects == [{"artifact": "source_revision"}]
}

test_a_call_that_opens_no_session_raises_nothing if {
	count(violation) == 0 with input as {"call": {
		"event": "pre-tool",
		"tool": "mcp__x__send_message",
		"arguments": {"message": "m"},
	}}
	count(violation) == 0 with input as {"call": {"event": "pre-tool", "tool": "Bash", "arguments": {}}}
}

# A compound shell line is a call too, and it opens nothing (the case
# `module-tested-bare-only` asks every mediated module for).
test_a_compound_shell_call_raises_nothing if {
	count(violation) == 0 with input as {"call": {
		"event": "pre-tool",
		"tool": "Bash",
		"arguments": {"command": "cd /tmp && echo create_session"},
	}}
}
