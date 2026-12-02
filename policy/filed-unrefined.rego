# `filed-unrefined`: a row this branch created was never groomed to Ready.
#
# SPLIT OUT OF `filed-here.rego` (CLOUD-3003) so the pre-edit guard prices
# REFINEMENT alone. The proximity and left-open arms there refuse a row whose
# overlap names the diff — exactly the row whose build is the edit — so running
# them before every Edit refused the work that would settle them. This arm's
# remedy is a board action (groom, close, or comment on the owning row), so
# refusing an Edit while it holds blocks no remedy. `verify` and `land` still run
# both rows.
#
# THE VERDICT IS THE TRACKER'S, NOT THE AUTHOR'S: the `board-writes` recorder's
# verdict column lints the tracker's RESPONSE to the create. `-` is could-not-look
# and passes; only `unready` refuses.
#
# POINTER, NEVER PAYLOAD (rule 4): a refusal names the id and nothing else.
#MUTANT-SUITE crates/batten/tests/it/filed_here.rs
#MUTANT unrefined-row-unread|s@^\tlatest\[id\].verdict == "unready"$@\tfalse@|an_unready_create_stops_the_lap

# METADATA
# description: |
#   Bound to the TREE surface: this row is `scope = "tree"`, so it reads
#   `input.tree` and never the mediated call.
#   THIS BLOCK IS YAML AND MUST STAY THE LAST COMMENT BLOCK BEFORE `package`.
# schemas:
#   - input: schema["policy-input.schema"]
package batten.filed_unrefined

import rego.v1

rules contains "issue file unclear"

# The record, or nothing: absent is not empty, and every rule below is silent.
lines := input.tree.records["board-writes"]

# One column of a record line, or could-not-look. Two definitions, no `else`
# (#1276), as `filed-here.rego` spells it.
column(columns, at) := columns[at]

column(columns, at) := "-" if not columns[at]

entry[at] := row if {
	some at, raw in lines
	columns := split(raw, " ")
	columns[0] == "issue"
	columns[1] != ""
	row := {"id": columns[1], "verdict": column(columns, 3)}
}

# THE LAST VERDICT PER ID WINS: a groom supersedes the create.
latest[id] := row if {
	some at, row in entry
	id = row.id
	at == max({other | some other, candidate in entry; candidate.id == id})
}

violation contains {
	"rule": "issue file unclear",
	"verdict": "issue file unclear",
	"subjects": [{"artifact": id}],
} if {
	some id
	latest[id].verdict == "unready"
}

board(record) := {"tree": {"records": {"board-writes": record}}}

test_an_unready_row_is_refused if {
	some v in violation with input as board(["issue CLOUD-1 2026-01-01T00:00:00Z unready - - -"])
	v.verdict == "issue file unclear"
}

test_a_ready_row_is_silent if {
	count(violation) == 0 with input as board(["issue CLOUD-1 2026-01-01T00:00:00Z ready - - -"])
}

test_the_last_reading_of_a_row_is_the_current_one if {
	count(violation) == 0 with input as board([
		"issue CLOUD-1 2026-01-01T00:00:00Z unready - - -",
		"issue CLOUD-1 2026-01-02T00:00:00Z ready - - -",
	])
}

# AN UNREFINED ROW OVER THE DIFF EARNS THIS REFUSAL ALONE HERE; the proximity
# verdict for the same row is `filed-here.rego`'s, asserted there.
test_a_row_over_the_diff_earns_only_the_unrefined_refusal_here if {
	verdicts := {v.verdict | some v in violation} with input as {"tree": {
		"records": {"board-writes": ["issue CLOUD-1 2026-02-01T00:00:00Z unready 1,src/a.rs - 1,src/a.rs"], "pr-closes": ["closes 0"]},
		"base-delta": {"added": ["src/a.rs"], "edited": [], "deleted": [], "code-changed": [], "base-date": "2026-01-01T00:00:00Z"},
	}}
	verdicts == {"issue file unclear"}
}
