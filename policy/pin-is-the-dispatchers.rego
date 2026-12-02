#MUTANT-SUITE crates/batten/tests/it/pin_write.rs
#MUTANT parent-unread|s@^\tinput.facts\["session-parent"\].parent == true$@\ttrue@|a_session_with_no_parent_moves_the_pin
#MUTANT pin-verbs-unread|s@^\tshell_pin_move\(program\)$@\tfalse@|a_dispatched_session_is_refused_a_pin_move
#
# CLOUD-3000, the owner's ruling (2026-12-02): no dispatched session re-pins,
# and a session that reaches the landing gate messages its dispatcher. On a
# branch several sessions share, the engine pin is the dispatching session's:
# one pin move reaches every sibling.
#
# THE ENGINE SAYS WHETHER THIS SESSION HAS A PARENT; THIS DECIDES WHAT IT MAY
# WRITE. `input.facts["session-parent"]` is `{parent}` from the record the
# session's own `get_session` payload wrote, `null` with no record. An engine
# older than the fact leaves the key undefined, so the rule raises nothing
# there, and it decides once the session's pinned engine carries the fact.
#
# THREE ARMS, each its own body:
#
# (a) A shell pin move: a program whose last path segment is `batten`, with
#     `engine update`, or `engine pin` without `--check`. The positions are
#     literal, so a global flag before `engine` is not this rule's, and
#     `engine pin --check`, which writes nothing, is admitted.
# (b) An `Edit` or `MultiEdit` of the checkout's `batten.toml` whose `engine =`
#     lines differ between `old_string` and `new_string`, each entry of
#     `edits` judged alone. Lines split on newline, compared with
#     `startswith` after leading spaces and tabs: no regular expression.
# (c) A `Write` of the checkout's `batten.toml`: a mediated call carries no
#     committed file to compare with, so the write is refused and `Edit` is
#     named.
#
# A `batten.toml` outside every root the call acts on, a test fixture's
# included, is not this rule's. LIMITS: a session with no parent record is not
# judged, and a pin move behind a task or another program is seen only where
# `input.call.programs` lists `batten` itself. The threat is honest error by a
# session that knows it was dispatched.

# METADATA
# description: |
#   Refuse a dispatched session's engine pin move. Bound to the MEDIATED-CALL
#   surface: `input.facts["session-parent"]` and `input.call` are that
#   surface's. THIS BLOCK IS YAML AND MUST STAY THE LAST COMMENT BLOCK BEFORE
#   `package`.
# schemas:
#   - input: schema["policy-call.schema"]
package batten.pin_is_the_dispatchers

import rego.v1

rules contains "pin write refused"

dispatched if {
	input.facts["session-parent"].parent == true
}

batten_program(program) if {
	is_string(program.program)
	segments := split(program.program, "/")
	segments[count(segments) - 1] == "batten"
}

shell_pin_move(program) if {
	batten_program(program)
	program.arguments[0] == "engine"
	program.arguments[1] == "update"
}

shell_pin_move(program) if {
	batten_program(program)
	program.arguments[0] == "engine"
	program.arguments[1] == "pin"
	not "--check" in program.arguments
}

moves contains "batten engine" if {
	some program in input.call.programs
	shell_pin_move(program)
}

checkout_config if {
	is_string(input.call.arguments.file_path)
	some root in input.call.roots
	input.call.arguments.file_path == concat("", [root, "/batten.toml"])
}

edit_tool if input.call.tool in {"Edit", "MultiEdit"}

edits contains [edit.old_string, edit.new_string] if {
	edit_tool
	edit := input.call.arguments
	is_string(edit.old_string)
	is_string(edit.new_string)
}

edits contains [edit.old_string, edit.new_string] if {
	edit_tool
	some edit in input.call.arguments.edits
	is_string(edit.old_string)
	is_string(edit.new_string)
}

engine_lines(text) := [line |
	some raw in split(text, "\n")
	line := trim_left(raw, " \t")
	startswith(line, "engine =")
]

moves contains "batten.toml engine line" if {
	checkout_config
	some edit in edits
	engine_lines(edit[0]) != engine_lines(edit[1])
}

moves contains "batten.toml write (use Edit)" if {
	input.call.tool == "Write"
	checkout_config
}

violation contains {
	"rule": "pin write refused",
	"verdict": "pin write refused",
	"subjects": [{"path": subject} | some subject in moves],
} if {
	dispatched
	count(moves) > 0
}

deny contains verdict if some verdict in {v.verdict | some v in violation}

child := {"session-parent": {"parent": true}}

test_a_pin_move_by_a_dispatched_session_is_refused if {
	some v in violation with input as {"facts": child, "call": {"programs": [{"program": "/usr/bin/batten", "arguments": ["engine", "pin", "v0.0.1"]}]}}
	v.verdict == "pin write refused"
}

test_a_pin_check_is_admitted if {
	count(violation) == 0 with input as {"facts": child, "call": {"programs": [{"program": "batten", "arguments": ["engine", "pin", "--check"]}]}}
}

test_an_edit_leaving_the_engine_line_is_admitted if {
	count(violation) == 0 with input as {"facts": child, "call": {"tool": "Edit", "roots": ["/w"], "arguments": {"file_path": "/w/batten.toml", "old_string": "engine = { release = \"v1\" }\nx = 1", "new_string": "engine = { release = \"v1\" }\nx = 2"}}}
}

test_one_multiedit_entry_changing_the_line_refuses if {
	some v in violation with input as {"facts": child, "call": {"tool": "MultiEdit", "roots": ["/w"], "arguments": {"file_path": "/w/batten.toml", "edits": [{"old_string": "engine = 1", "new_string": "engine = 2"}, {"old_string": "engine = 2", "new_string": "engine = 1"}]}}}
	v.verdict == "pin write refused"
}

test_a_pin_move_inside_a_compound_line_is_refused if {
	some v in violation with input as {"facts": child, "call": {"event": "pre-tool", "tool": "Bash", "command": "git status && batten engine update", "segments": ["git status", "batten engine update"], "programs": [{"program": "git", "arguments": ["status"]}, {"program": "batten", "arguments": ["engine", "update"]}]}}
	v.verdict == "pin write refused"
}

test_a_compound_line_without_a_pin_move_raises_nothing if {
	count(violation) == 0 with input as {"facts": child, "call": {"event": "pre-tool", "tool": "Bash", "command": "git status && batten engine pin --check", "segments": ["git status", "batten engine pin --check"], "programs": [{"program": "git", "arguments": ["status"]}, {"program": "batten", "arguments": ["engine", "pin", "--check"]}]}}
}

test_a_session_with_no_parent_is_not_judged if {
	count(violation) == 0 with input as {"facts": {"session-parent": {"parent": false}}, "call": {"programs": [{"program": "batten", "arguments": ["engine", "update"]}]}}
}
