#MUTANT-SUITE crates/batten/tests/it/owner_quote.rs
#MUTANT quote-count-unread|s@^\tinput.facts\["owner-quote"\].unfound > 0$@\tfalse@|a_send_message_with_an_unfound_marker_is_refused
#
# CLOUD-2968. Words attributed to the owner can be written into a message to
# another session, or into a tracker row, without the owner having said them:
# on #1276 the dispatcher relayed an admission to four workers as the owner's.
#
# A quoted owner answer is written as a marker, `> owner (asked <at>): <answer>`,
# continuation lines `> `-prefixed, and must cite an entry on the asked ledger,
# which only the host's question tool writes: an entry with an equal `at` and an
# answer equal byte for byte. `input.facts["owner-quote"]` is the engine's count
# of markers in the judged text of `send_message`, `create_session`,
# `save_comment` and `save_issue`, and of those no entry answers. Counts only,
# never a byte of the text; `null` for every other call.
#
# STATED GAPS: a paraphrase with no marker is out of sight; words the owner typed
# in chat and never gave through the question tool cannot be cited, so an
# approval that must travel is asked through the question tool first.

# METADATA
# description: |
#   Refuse a judged call quoting an owner answer the asked ledger does not hold.
#   Bound to the MEDIATED-CALL surface. THIS BLOCK IS YAML AND MUST STAY THE
#   LAST COMMENT BLOCK BEFORE `package`.
# schemas:
#   - input: schema["policy-call.schema"]
package batten.owner_quote

import rego.v1

rules contains "call answer unknown"

violation contains {
	"rule": "call answer unknown",
	"verdict": "call answer unknown",
	"subjects": [{"artifact": sprintf("%d", [input.facts["owner-quote"].unfound])}],
} if {
	input.call.event == "pre-tool"
	is_object(input.facts["owner-quote"])
	unfound_present
}

unfound_present if {
	input.facts["owner-quote"].unfound > 0
}

test_an_unfound_quote_is_refused if {
	some found in violation with input as {
		"call": {"event": "pre-tool", "tool": "mcp__x__send_message"},
		"facts": {"owner-quote": {"markers": 2, "unfound": 1}},
	}
	found.subjects == [{"artifact": "1"}]
}

test_every_quote_found_raises_nothing if {
	count(violation) == 0 with input as {
		"call": {"event": "pre-tool", "tool": "mcp__x__send_message"},
		"facts": {"owner-quote": {"markers": 2, "unfound": 0}},
	}
}

test_a_call_not_judged_raises_nothing if {
	count(violation) == 0 with input as {
		"call": {"event": "pre-tool", "tool": "Bash"},
		"facts": {"owner-quote": null},
	}
}

# A compound shell line is a call too, and it is never judged (the case
# `module-tested-bare-only` asks every mediated module for).
test_a_compound_shell_call_raises_nothing if {
	count(violation) == 0 with input as {
		"call": {
			"event": "pre-tool", "tool": "Bash",
			"command": "git status && batten lint brief",
			"segments": [{"words": ["git", "status"], "terminator": "&&"}, {"words": ["batten", "lint", "brief"]}],
		},
		"facts": {"owner-quote": null},
	}
}
