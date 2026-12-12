# The operator spoke and the session kept working without answering.
#
# MEASURED 2026-09-27: four operator messages sent mid-turn were answered with
# tool calls only, across several turns, and the operator saw a session that
# ignored them. AGENTS.md's output posture made it prose; this makes it a gate.
#
# THE PREDICATE IS A COUNT OVER TYPED EVENTS. `unanswered-human-calls` is the
# number of tool calls since the operator's last message (a user turn, or the
# host's `queued_command` attachment marked `humanTurn`) with no assistant text
# between them. No span of what anyone said reaches this module (rule 4).
#
# IT SHIPS AT `warn` (CLOUD-1917's session, 2026-09-30). It shipped `deny` on
# the argument that text discharges it and text is never a mediated call. That
# held only while the text reached the transcript: the host drops the text block
# of a message whose tool call the deny cancelled, so an answered operator read
# as unanswered and the count climbed on every retry until a text-only turn. A
# deny that erases its own remedy blocks the work the operator asked for.
#
# TWO CALLS, NOT ONE. The call being adjudicated is itself counted, and the
# host writes a message's text block to the transcript AFTER its PreToolUse
# hook runs (measured 2026-12-05: at hook time the tail read `thinking,
# tool_use`; read after the call, the same message read `thinking, text,
# tool_use`). At a threshold of 1 the call carrying the answer is refused
# before its answer is on disk, every first call after the operator speaks
# warns, and the only discharge left is a text-only message, which ends the
# turn: the warn manufactured the stall it exists to prevent. By the second
# call the first message's text is written, so 2 is "acted twice, said
# nothing".
#MUTANT-SUITE policy:policy/answer-the-operator.rego
#MUTANT operator-may-be-ignored|s@^	input.facts.extracted\["unanswered-human-calls"\] >= 2$@	false@|test_a_second_tool_call_after_an_unanswered_message_is_refused

# METADATA
# description: |
#   Bound to the MEDIATED CALL: this row is `scope = "mediated_call"`, so it
#   reads `input.call` and `input.facts` and never the tree document.
#   THIS BLOCK IS YAML AND MUST STAY THE LAST COMMENT BLOCK BEFORE `package`.
# schemas:
#   - input: schema["policy-call.schema"]
package batten.answer_the_operator

import rego.v1

rules contains "turn answer missing"

violation contains {
	"rule": "turn answer missing",
	"verdict": "turn answer missing",
	"subjects": [{"count": input.facts.extracted["unanswered-human-calls"]}],
} if {
	is_object(input.facts.extracted)
	input.facts.extracted["unanswered-human-calls"] >= 2
}

session(extracted) := {"call": {"command": "", "run-in-background": null}, "facts": {"extracted": extracted}}

test_a_second_tool_call_after_an_unanswered_message_is_refused if {
	some v in violation with input as session({"unanswered-human-calls": 2})
	v.verdict == "turn answer missing"
}

test_the_finding_carries_a_count_and_nothing_else if {
	some v in violation with input as session({"unanswered-human-calls": 4})
	v.subjects == [{"count": 4}]
}

# ANSWERED IS CLEAN: text after the message zeroes the count.
# THE CALL CARRYING THE ANSWER: its text is not on disk when its hook runs.
test_the_first_call_after_a_message_is_clean if {
	count(violation) == 0 with input as session({"unanswered-human-calls": 1})
}

test_an_answered_message_is_clean if {
	count(violation) == 0 with input as session({"unanswered-human-calls": 0})
}

test_no_transcript_is_not_a_finding if {
	count(violation) == 0 with input as session(null)
}

test_a_host_that_records_no_turns_answers_could_not_look if {
	count(violation) == 0 with input as session({"tool-calls": 200})
}

test_a_compound_command_reaches_the_same_verdict if {
	some v in violation with input as {
		"call": {"command": "cd /tmp && mise run land", "run-in-background": null},
		"facts": {"extracted": {"unanswered-human-calls": 2}},
	}
	v.verdict == "turn answer missing"
}
