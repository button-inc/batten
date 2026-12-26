# CLOUD-3042: a change to the engine's judging raises the receipt scheme.
#
# THE RECEIPT DESIGN TAKES THE ENGINE'S BUILD OUT OF EVERY KEY (CLOUD-3033) and
# stands one literal in for what the engine decides: `pub const SCHEME` in
# `crates/batten/src/step.rs`. Raising it misses every stored receipt. Nothing
# stopped the opposite error until this module: a commit that changes judging
# and leaves the literal alone, after which receipts the old engine minted
# answer for verdicts the new one would not give, on every branch.
#
# THE EVIDENCE OF A JUDGING CHANGE IS ALREADY RECORDED. `test-replay` runs each
# changed test's base body against the engine under test; a base expectation
# that now fails is `test-expectation-changed <path>::<test>`, and it lands
# only on an `Admit` answer appended to the tracked ledger
# `.batten/asked.jsonl`. An admitted finding on a test of judging is exactly
# "the engine now judges this input differently". This module couples that
# record to the scheme literal.
#
# FIRES WHEN a ledger line this branch adds (absent from the base side) has an
# answer starting `Admit` and a question matching `judging-pair`, and the
# number on the `SCHEME` line is not greater than the base's. It does NOT
# restate the engine's per-pair admission rule: a multi-select line that names
# a judging pair and admits only a sibling still fires. That errs toward a rise.
#
# WHAT IT CANNOT SEE, said plainly: a judging change no existing test pins
# produces no finding and passes. That escape is owed to the verbs' tests. The
# judging-pair path list is hand-kept; a new verb must join it, and nothing
# here checks that it did.
#
# COULD NOT LOOK IS A FINDING: a null base delta, and an edited `step.rs` whose
# lines this run was not given.
#MUTANT-SUITE policy:policy/scheme-follows-judging.rego
#MUTANT added-lines-unread|s@^\tsome index, line in input.tree.lines\[ledger\]$@\tsome index, line in []@|test_an_admitted_judging_change_without_a_rise_is_refused
#MUTANT scheme-rise-unread|s@^\tnot scheme_now > scheme_base$@\ttrue@|test_the_same_admission_with_the_scheme_raised_passes
#MUTANT rise-is-any-difference|s@^\tnot scheme_now > scheme_base$@\tscheme_now == scheme_base@|test_an_admitted_judging_change_without_a_rise_is_refused
#MUTANT every-path-judges|s@^\tregex.match(judging, entry.question)$@\ttrue@|test_the_same_admission_with_the_scheme_raised_passes
#MUTANT base-lines-ignored|s@^\tnot on_base(line)$@\ttrue@|test_a_line_already_on_the_base_is_not_read_again
#MUTANT null-delta-passes|s@^\tnot delta$@\tfalse@|test_a_line_already_on_the_base_is_not_read_again
#MUTANT any-answer-admits|s@^\tstartswith(entry.answer, "Admit")$@\ttrue@|test_an_admitted_judging_change_without_a_rise_is_refused
#MUTANT missing-lines-pass|s@^\tnot input.tree.lines\[scheme_file\]$@\tfalse@|test_the_same_admission_with_the_scheme_raised_passes

# METADATA
# description: |
#   Bound to the TREE surface: this row is `scope = "tree"`, so it reads
#   `input.tree` and never the mediated call.
#   THIS BLOCK IS YAML AND MUST STAY THE LAST COMMENT BLOCK BEFORE `package`.
# schemas:
#   - input: schema["policy-input.schema"]
package batten.scheme_follows_judging

import rego.v1

rules contains "version key stale"

ledger := ".batten/asked.jsonl"

scheme_file := "crates/batten/src/step.rs"

judging := data.batten.patterns["judging-pair"]

scheme_line := data.batten.patterns["scheme-literal"]

# The branch's own diff, bound through an object guard: `null` is not
# undefined, and a bare binding would make the could-not-look arm dead.
delta := d if {
	d = input.tree["base-delta"]
	is_object(d)
}

violation contains {
	"rule": "version key stale",
	"verdict": "diff read absent",
	"subjects": [{"path": ledger}],
} if {
	not delta
}

# An edited scheme file whose lines this run was not given (a `--staged` or
# `--since` run narrows the line files): could not look, never a pass.
violation contains {
	"rule": "version key stale",
	"verdict": "source read unread",
	"subjects": [{"path": scheme_file}],
} if {
	some path in delta.edited
	path == scheme_file
	not input.tree.lines[scheme_file]
}

# The base side of the ledger, empty when the ledger was added whole.
base_ledger := object.get(delta, ["base-lines", ledger], [])

on_base(line) if {
	some held in base_ledger
	held == line
}

# The SCHEME number on a side's lines.
scheme_of(lines) := to_number(match[1]) if {
	some line in lines
	some match in regex.find_all_string_submatch_n(scheme_line, line, 1)
}

scheme_now := scheme_of(input.tree.lines[scheme_file])

# The base side: an unedited file is the same on both sides.
scheme_base := scheme_of(delta["base-lines"][scheme_file]) if scheme_edited

# A BASE WITH NO LITERAL IS SCHEME 0 (owner admission 7405cb53, 12 Dec). The
# branch that introduces `SCHEME` keys every receipt under a scheme the base never
# had, so introducing it is the raise. Left undefined, `scheme_now > scheme_base`
# could never hold and every admitted judging line refused whatever the branch
# set the literal to.
scheme_base := 0 if {
	scheme_edited
	not scheme_of(delta["base-lines"][scheme_file])
}

scheme_base := scheme_now if not scheme_edited

scheme_edited if {
	some path in delta.edited
	path == scheme_file
}

# AN ADMITTED JUDGING CHANGE WITHOUT A RISE. One finding per admitting line,
# pointing at it.
violation contains {
	"rule": "version key stale",
	"verdict": "version key stale",
	"subjects": [{"path": ledger, "line": index + 1}],
} if {
	delta
	some index, line in input.tree.lines[ledger]
	not on_base(line)
	entry := json.unmarshal(line)
	startswith(entry.answer, "Admit")
	regex.match(judging, entry.question)
	not scheme_now > scheme_base
}

# ---------------------------------------------------------------------------
# The predicate tier. The compiled tier is
# crates/batten/tests/it/scheme_follows_judging.rs.

patterns := {
	"judging-pair": `test-expectation-changed crates/batten/(tests/it/(verdict)\.rs|src/(step)\.rs)::`,
	"scheme-literal": `^pub const SCHEME: u32 = ([0-9]+);`,
}

admitted := `{"question":"Admit test-expectation-changed crates/batten/tests/it/verdict.rs::a?","answer":"Admit"}`

scheme_at(n) := [sprintf("pub const SCHEME: u32 = %d;", [n])]

tree(ledger, base_ledger, now, base) := {"tree": {
	"base-delta": {
		"added": [],
		"edited": [".batten/asked.jsonl", "crates/batten/src/step.rs"],
		"deleted": [],
		"base-lines": {
			".batten/asked.jsonl": base_ledger,
			"crates/batten/src/step.rs": scheme_at(base),
		},
	},
	"lines": {
		".batten/asked.jsonl": ledger,
		"crates/batten/src/step.rs": scheme_at(now),
	},
	"missing": {},
}}

test_an_admitted_judging_change_without_a_rise_is_refused if {
	some v in violation with input as tree([admitted], [], 1, 1)
		with data.batten.patterns as patterns
	v.verdict == "version key stale"
	v.subjects[0].line == 1
}

test_the_same_admission_with_the_scheme_raised_passes if {
	count(violation) == 0 with input as tree([admitted], [], 2, 1)
		with data.batten.patterns as patterns
}

base_without_literal(now) := {"tree": {
	"base-delta": {
		"added": [],
		"edited": [".batten/asked.jsonl", "crates/batten/src/step.rs"],
		"deleted": [],
		"base-lines": {
			".batten/asked.jsonl": [],
			"crates/batten/src/step.rs": ["pub fn run() {}"],
		},
	},
	"lines": {
		".batten/asked.jsonl": [admitted],
		"crates/batten/src/step.rs": scheme_at(now),
	},
	"missing": {},
}}

test_introducing_the_literal_over_a_base_without_one_is_the_raise if {
	count(violation) == 0 with input as base_without_literal(5)
		with data.batten.patterns as patterns
}

test_introducing_the_literal_at_zero_is_no_raise if {
	some v in violation with input as base_without_literal(0)
		with data.batten.patterns as patterns
	v.verdict == "version key stale"
}

test_a_line_already_on_the_base_is_not_read_again if {
	count(violation) == 0 with input as tree([admitted], [admitted], 1, 1)
		with data.batten.patterns as patterns
}

test_a_null_delta_is_a_finding if {
	some v in violation with input as {"tree": {"base-delta": null, "lines": {}, "missing": {}}}
		with data.batten.patterns as patterns
	v.verdict == "diff read absent"
}
