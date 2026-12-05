#MUTANT-SUITE crates/batten/tests/it/owner_ruling.rs
#MUTANT ruling-drop-unchecked|s@^\tinput.facts\["row-rulings"\].kept < input.facts\["row-rulings"\].recorded$@\tfalse@|an_edit_that_drops_a_marker_is_denied
#MUTANT ruling-patch-unchecked|s@^\tinput.facts\["row-rulings"\].patch == true$@\tfalse@|a_patch_to_a_row_with_a_marker_is_denied
#MUTANT ruling-kept-unguarded|s@^\tis_number(rulings.kept)$@\ttrue@|an_uncounted_kept_raises_nothing_on_either_evaluator
# A row edit that removes or alters a recorded owner ruling is denied, and only
# the owner admits it (CLOUD-2966).
#
# A spec edit could remove or reverse an owner ruling written in a row, and
# nothing held it: on 30 Nov one row's body was rewritten three times against a
# standing ruling, each caught by the owner reading chat.
#
# THE FACT IS THE ENGINE'S. `row-rulings` is computed at pre-tool for a
# `save_issue` naming its row by key in `id`, from the `issue-read.<KEY>`
# receipt's seventh field (one digest per `> owner (asked <at>): ` marker in the
# body last read) and the call's `description` and `patch`. Counts and a
# boolean, never a byte of the body. `null` with no receipt or no marker.
#
# A `patch` is refused outright on a row holding a ruling: the gate cannot see
# the body a partial edit would produce. Sending the whole description is the
# route. `issue edit dropped` is in `admission::OWNER_ONLY`, so only an answer
# the owner records after the request admits it; that is also how a reversal
# lands.
#
# STATED GAP: a call naming the row by UUID has no keyed receipt and is
# allowed, as `issue read stale` allows it.
package batten.owner_ruling

import rego.v1

rules contains "issue edit dropped"

violation contains {
	"rule": "issue edit dropped",
	"verdict": "issue edit dropped",
	# THE KEY AND A COUNT, never the body.
	"subjects": [{"artifact": concat(":", [input.call.arguments.id, sprintf("%d", [rulings.recorded - rulings.kept])])}],
} if {
	input.call.event == "pre-tool"
	rulings := input.facts["row-rulings"]

	# A `kept` that is not a number is no reading and raises nothing, as a null
	# fact does, before the arithmetic below can meet it: the interpreter would
	# answer could-not-look where the bytecode answers nothing (CLOUD-2789).
	is_number(rulings.kept)
	input.facts["row-rulings"].kept < input.facts["row-rulings"].recorded
}

violation contains {
	"rule": "issue edit dropped",
	"verdict": "issue edit dropped",
	"subjects": [{"artifact": concat(":", [input.call.arguments.id, "patch"])}],
} if {
	input.call.event == "pre-tool"
	input.facts["row-rulings"]
	input.facts["row-rulings"].patch == true
}

edit(kept, recorded, patch) := {
	"call": {"event": "pre-tool", "tool": "mcp__x__save_issue", "arguments": {"id": "CLOUD-1"}},
	"facts": {"row-rulings": {"recorded": recorded, "kept": kept, "patch": patch}},
}

test_a_dropped_marker_is_denied if {
	some found in violation with input as edit(0, 1, false)
	found.subjects == [{"artifact": "CLOUD-1:1"}]
}

test_a_patch_to_a_row_with_a_marker_is_denied if {
	some found in violation with input as edit(1, 1, true)
	found.subjects == [{"artifact": "CLOUD-1:patch"}]
}

test_a_kept_marker_passes if {
	count(violation) == 0 with input as edit(2, 2, false)
}

test_an_uncounted_kept_raises_nothing if {
	count(violation) == 0 with input as edit(null, 1, false)
}

test_a_counted_kept_at_or_above_recorded_raises_nothing if {
	count(violation) == 0 with input as edit(1, 1, false)
}

test_a_null_fact_raises_nothing if {
	count(violation) == 0 with input as {
		"call": {"event": "pre-tool", "tool": "mcp__x__save_issue", "arguments": {"id": "CLOUD-1"}},
		"facts": {"row-rulings": null},
	}
}

# A compound shell line is a call too, and it edits no row (the case
# `module-tested-bare-only` asks every mediated module for).
test_a_compound_shell_call_raises_nothing if {
	count(violation) == 0 with input as {
		"call": {
			"event": "pre-tool", "tool": "Bash",
			"command": "git status && batten verify",
			"segments": [{"words": ["git", "status"], "terminator": "&&"}, {"words": ["batten", "verify"]}],
		},
		"facts": {"row-rulings": null},
	}
}
