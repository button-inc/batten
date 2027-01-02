#MUTANT-SUITE policy:crates/batten/src/policy/presets/doctrine/documents-stand-whole.rego
#MUTANT spill-ignored|s@^\tinput.tree.spills\[path\] == true$@\tfalse@|test_a_standing_document_past_the_spill_is_found
#MUTANT any-path|s@^\tinput.tree.spills\[path\] == true$@\ttrue@|test_a_document_under_the_spill_is_clean
# A governing document already in the tree arrives whole when an agent reads it.
#
# The mediated half (`document-arrives-whole.rego`) refuses the WRITE that would
# grow a document past the spill threshold. This is the standing half: a
# document that is already too large — written before the rule, or by a route
# the hook does not see — is found by `batten check`. One subject, two
# surfaces, so one preset with a module per scope.
#
# `input.tree.spills[path]` is the engine's answer, per declared lines file,
# to "would a tool read of this spill": its `o200k` count against the
# repository's `[capture] result_max_tokens`, by the spill's own counter. This
# module holds no number. WHICH FILES are governing documents is the row's own
# `lines` / `line_sources` declaration; every file it declares is judged.
#
# Names no repository, no language and no file (non-negotiable rule 1).

# METADATA
# description: |
#   Bound to the TREE surface: reads `input.tree.spills`, never the mediated
#   `{call, facts}` shape. The mediated module in this preset refuses the write.
#   THIS BLOCK IS YAML AND MUST STAY THE LAST COMMENT BLOCK BEFORE `package`.
package batten.doctrine.stand_whole

import rego.v1

rules contains "prose reach partial"

violation contains {
	"rule": "prose reach partial",
	"verdict": "prose reach partial",
	"subjects": [{"path": path}],
} if {
	some path, _ in input.tree.spills
	input.tree.spills[path] == true
}

test_a_standing_document_past_the_spill_is_found if {
	found := violation with input as {"tree": {"spills": {"rules/big.md": true, "rules/small.md": false}}}
	count(found) == 1
	some finding in found
	finding.subjects == [{"path": "rules/big.md"}]
}

test_a_document_under_the_spill_is_clean if {
	count(violation) == 0 with input as {"tree": {"spills": {"rules/small.md": false}}}
}

test_no_declared_documents_is_clean if {
	count(violation) == 0 with input as {"tree": {"spills": {}}}
}
