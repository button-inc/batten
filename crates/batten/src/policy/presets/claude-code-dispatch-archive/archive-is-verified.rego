# A dispatcher archives a child only once the child's goal Check passed at the
# tip of the branch it was dispatched on (CLOUD-3140).
#
# MEASURED 2026-12-12, PR #1276: a child was archived while 4 of its 28 cases
# still timed out at the tip, two children reported done over 3 and 5 surviving
# mutants, and later scope-cut messages replaced a child's Check with a
# one-red check, so "Check passes" stopped meaning the goal was met.
#
# THE FACT CARRIES THE WHOLE DECISION. `dispatch-archive` is `{admitted}`:
# whether the ledger holds an exit-0 `batten session verify` receipt for the
# named session at the current remote-tracking tip of its recorded branch. The
# goal Check is the one recorded when `create_session` returned, never one a
# later `send_message` carried. A `null` fact on an archive is could-not-look,
# and could-not-look is never verified, so it refuses too.
#MUTANT-SUITE policy:crates/batten/src/policy/presets/claude-code-dispatch-archive/archive-is-verified.rego
#MUTANT archive-unread|s@^\tnot admitted$@\tfalse@|test_an_archive_with_no_receipt_is_refused
#MUTANT every-call-judged|s@^\tendswith(input.call.tool, "__archive_session")$@\ttrue@|test_a_call_that_archives_nothing_raises_nothing

# METADATA
# description: |
#   Bound to the MEDIATED-CALL surface: `input.facts["dispatch-archive"]` is
#   `{admitted}` on an `archive_session` and `null` on every other call.
#   THIS BLOCK IS YAML AND MUST STAY THE LAST COMMENT BLOCK BEFORE `package`.
# schemas:
#   - input: schema["policy-call.schema"]
package batten.claude_code_dispatch_archive

import rego.v1

rules contains "archive unverified"

admitted if input.facts["dispatch-archive"].admitted == true

violation contains {
	"rule": "archive unverified",
	"verdict": "archive unverified",
	"subjects": [{"artifact": object.get(input.call.arguments, "session_id", "")}],
} if {
	input.call.event == "pre-tool"
	startswith(input.call.tool, "mcp__")
	endswith(input.call.tool, "__archive_session")
	not admitted
}

archive(fact) := {
	"call": {
		"event": "pre-tool",
		"tool": "mcp__claude-code-remote__archive_session",
		"arguments": {"session_id": "session_01x"},
	},
	"facts": {"dispatch-archive": fact},
}

test_an_archive_with_no_receipt_is_refused if {
	some v in violation with input as archive({"admitted": false})
	v.subjects == [{"artifact": "session_01x"}]
}

test_an_archive_the_engine_could_not_judge_is_refused if {
	some v in violation with input as archive(null)
	v.verdict == "archive unverified"
}

test_an_archive_with_an_exit_0_receipt_at_the_tip_is_allowed if {
	count(violation) == 0 with input as archive({"admitted": true})
}

test_a_call_that_archives_nothing_raises_nothing if {
	count(violation) == 0 with input as {
		"call": {"event": "pre-tool", "tool": "mcp__claude-code-remote__send_message", "arguments": {}},
		"facts": {"dispatch-archive": null},
	}
}

test_a_compound_shell_call_raises_nothing if {
	count(violation) == 0 with input as {
		"call": {
			"event": "pre-tool", "tool": "Bash", "arguments": {},
			"command": "git status && batten session verify s",
			"segments": [{"words": ["git", "status"], "terminator": "&&"}, {"words": ["batten", "session", "verify", "s"]}],
		},
		"facts": {"dispatch-archive": null},
	}
}
