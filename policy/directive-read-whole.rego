# A compacted session reads the operator's directives journal WHOLE before it
# does anything else (17 Dec).
#
# WHAT THIS ROW EXISTS TO STOP: after a compaction the session-start pointer
# named the journal (`directive read missing`, a caution), the agent read its
# tail, and worked on from a lossy summary that had dropped the testing trophy
# and ten standing directives. A pointer can be half obeyed; this row cannot.
#
# THE ENGINE KEEPS THE ACCOUNT, NOT THIS MODULE. At a compaction start it
# records the journal's line count as owed, and each `Read` of the journal
# pays for the lines its response says it returned. `input.call["directives-owed"]`
# is `null` once every line is paid, so the row then reads nothing at all.
#
# A READ OF THE JOURNAL ITSELF IS NEVER REFUSED: it is the remedy, and a gate
# that refused its own remedy would be a lock with no key.
#
#MUTANT-SUITE policy:policy/directive-read-whole.rego
#MUTANT journal-read-refused|s@^\tnot reads_the_journal$@\ttrue@|test_reading_the_journal_is_never_refused
#MUTANT store-prefix-loose|s@concat("", \[owed.store, "/"\])@owed.store@|test_a_sibling_of_the_store_is_refused
# METADATA
# description: |
#   Bound to the mediated-call surface: this module is `scope = "mediated_call"`,
#   so it reads `{call, facts}` and NOT the tree document.
# schemas:
#   - input: schema["policy-call.schema"]
package batten.directive_read_whole

import rego.v1

rules contains "directive read missing"

owed := input.call["directives-owed"] if is_object(input.call["directives-owed"])

reads_the_journal if {
	input.call.tool == "Read"
	input.call.arguments.file_path == owed.journal
}

# A journal read too large to print is replaced by a pointer to its saved copy
# in the capture store, and reading that copy is what pays for the lines; a
# gate that refused it would lock the remedy away again.
reads_the_journal if {
	input.call.tool == "Read"
	is_string(owed.store)
	startswith(input.call.arguments.file_path, concat("", [owed.store, "/"]))
}

violation contains {
	"rule": "directive read missing",
	"verdict": "directive read missing",
	"subjects": [
		{"artifact": owed.journal},
		{"artifact": sprintf("%d unread line(s)", [owed.unread])},
	],
} if {
	input.call.event == "pre-tool"
	owed.unread > 0
	not reads_the_journal
}

test_an_unread_journal_refuses_another_tool if {
	some _ in violation with input as {"call": {
		"event": "pre-tool",
		"tool": "Bash",
		"directives-owed": {"unread": 3, "journal": "/repo/.git/batten-receipts/directives.b"},
	}}
}

test_reading_the_journal_is_never_refused if {
	count(violation) == 0 with input as {"call": {
		"event": "pre-tool",
		"tool": "Read",
		"arguments": {"file_path": "/repo/.git/batten-receipts/directives.b"},
		"directives-owed": {"unread": 3, "journal": "/repo/.git/batten-receipts/directives.b"},
	}}
}

# A compound command is refused whole: naming the journal in a later segment of
# a Bash line is not its Read, so `cat` of it after `&&` pays nothing.
test_a_compound_command_naming_the_journal_is_refused if {
	some _ in violation with input as {"call": {
		"event": "pre-tool",
		"tool": "Bash",
		"command": "cd /repo && cat .git/batten-receipts/directives.b",
		"directives-owed": {"unread": 3, "journal": "/repo/.git/batten-receipts/directives.b"},
	}}
}

test_reading_the_saved_copy_is_never_refused if {
	count(violation) == 0 with input as {"call": {
		"event": "pre-tool",
		"tool": "Read",
		"arguments": {"file_path": "/state/captures/views/abc.md"},
		"directives-owed": {"unread": 3, "journal": "/repo/.git/batten-receipts/directives.b", "store": "/state/captures"},
	}}
}

# A path that only begins with the store's name is not in it.
test_a_sibling_of_the_store_is_refused if {
	some _ in violation with input as {"call": {
		"event": "pre-tool",
		"tool": "Read",
		"arguments": {"file_path": "/state/captures-elsewhere/abc.md"},
		"directives-owed": {"unread": 3, "journal": "/repo/.git/batten-receipts/directives.b", "store": "/state/captures"},
	}}
}

test_nothing_owed_refuses_nothing if {
	count(violation) == 0 with input as {"call": {
		"event": "pre-tool",
		"tool": "Bash",
		"directives-owed": null,
	}}
}
