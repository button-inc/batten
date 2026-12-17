#MUTANT-SUITE crates/batten/tests/it/preapprove.rs
#MUTANT dispatch-row-state-unchecked|s@^\tinput.facts\["dispatch-row"\].state != "ready"$@\tfalse@|a_dispatch_of_an_unready_row_is_refused
# A dispatch that hands a row to a builder is refused unless that row is Ready
# and was groomed over the description last read (CLOUD-2965).
#
# A dispatcher could start a build on a row that was never groomed, and
# nothing refused it: three rows went out in one day failing `batten ready
# lint` or a cold read. The owner's standing instruction is that a grooming
# session drives discovery until the row is decided, then dispatches.
#
# THE FACT IS THE ENGINE'S. `dispatch-row` is computed at pre-tool for
# `create_session` and `send_message` whose message carries a `row: <KEY>`
# line: the key, and a state token read from two receipts — `issue-read.<KEY>`
# (its Ready verdict and description digest) and `groom.<KEY>` (the digest of
# the description last read when the `groom` skill ran). `null` for any other
# call and for a message naming no row, which raises nothing.
#
# STATED GAP: a `groom` receipt attests the skill was DISPATCHED over the body
# last read, not that its cold read ran or what it found (AGENTS.md rule 3).
#
# ITS OWN PRESET, NOT A SECOND `claude-code-dispatch` MODULE: a preset is
# enabled by a row named for its one class, and a row id spelled as a class
# must be that class's sole raiser.
package batten.claude_code_dispatch_ready

import rego.v1

rules contains "dispatch row unready"

violation contains {
	"rule": "dispatch row unready",
	"verdict": "dispatch row unready",
	# THE KEY AND A FIXED TOKEN, never the message.
	"subjects": [{"artifact": concat(":", [row.key, state_word(row.state)])}],
} if {
	input.call.event == "pre-tool"
	row := input.facts["dispatch-row"]
	input.facts["dispatch-row"].state != "ready"
}

# NULL SAYS WHAT IT MEANS BEFORE A BUILTIN READS IT (CLOUD-2789): a state the
# engine could not read is a row nobody has read, so it refuses as `unread`,
# and `concat` never meets a null.
state_word(state) := state if is_string(state)

state_word(state) := "unread" if not is_string(state)

dispatch(state) := {
	"call": {"event": "pre-tool", "tool": "mcp__x__send_message"},
	"facts": {"dispatch-row": {"key": "CLOUD-1", "state": state}},
}

test_an_unread_row_is_refused if {
	some found in violation with input as dispatch("unread")
	found.subjects == [{"artifact": "CLOUD-1:unread"}]
}

test_an_unready_row_is_refused if {
	some found in violation with input as dispatch("unready")
	found.subjects == [{"artifact": "CLOUD-1:unready"}]
}

test_an_ungroomed_row_is_refused if {
	some found in violation with input as dispatch("ungroomed")
	found.subjects == [{"artifact": "CLOUD-1:ungroomed"}]
}

test_a_stale_groom_is_refused if {
	some found in violation with input as dispatch("stale")
	found.subjects == [{"artifact": "CLOUD-1:stale"}]
}

test_an_unread_state_is_refused_as_unread if {
	some found in violation with input as dispatch(null)
	found.subjects == [{"artifact": "CLOUD-1:unread"}]
}

test_a_ready_row_raises_nothing if {
	count(violation) == 0 with input as dispatch("ready")
}

test_a_null_fact_raises_nothing if {
	count(violation) == 0 with input as {
		"call": {"event": "pre-tool", "tool": "mcp__x__send_message"},
		"facts": {"dispatch-row": null},
	}
}

# A compound shell line is a call too, and it is no dispatch (the case
# `module-tested-bare-only` asks every mediated module for).
test_a_compound_shell_call_raises_nothing if {
	count(violation) == 0 with input as {
		"call": {
			"event": "pre-tool", "tool": "Bash",
			"command": "git status && batten lint brief",
			"segments": [{"words": ["git", "status"], "terminator": "&&"}, {"words": ["batten", "lint", "brief"]}],
		},
		"facts": {"dispatch-row": null},
	}
}
