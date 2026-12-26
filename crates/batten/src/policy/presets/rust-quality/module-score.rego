#MUTANT-SUITE crates/batten/tests/it/source_facts.rs
#MUTANT score-unread|s@^\tinput.tree.coupling.head.mscore < input.tree.coupling.base.mscore$@\tfalse@|the_preset_refuses_a_lowered_mscore
# The module graph's M-score is no lower than at the row's base (CLOUD-2821).
#
# M-score (Pisch, Cai, Kazman, Lefever, Fang, ESEM 2024): over 1,220 releases
# it "correlated well with maintenance effort" and stayed stable where
# Decoupling Level and propagation cost are "distorted by sizes or isolated
# files". Decoupling Level is not gated: the same study found "no significant
# correlation between DL and any maintenance activity metrics". Propagation
# cost is not gated: it falls whenever an unconnected file is added (Mo et al.,
# ICSE 2016). Both stay in the fact for a reader.
#
# One verdict per module: a preset's rows share its modules by the verdict each
# raises (`policy::share_among_siblings`), so the cycle verdict lives in
# `module-cycle.rego`. The engine measures and decides nothing (CLOUD-1009 D4);
# the row chooses the base, a commit's parent for "no commit makes it worse".
package batten

import rego.v1

rules contains "module score dropped"

violation contains {
	"rule": "module score dropped",
	"verdict": "module score dropped",
	"subjects": [{"artifact": "mscore"}],
} if {
	input.tree.coupling.head.mscore < input.tree.coupling.base.mscore
}

test_a_lowered_score_is_refused if {
	count(violation) == 1 with input as {"tree": {"coupling": {
		"head": {"mscore": 0.31, "largest_component": 3},
		"base": {"mscore": 0.32, "largest_component": 3},
	}}}
}

test_an_equal_or_higher_score_passes if {
	count(violation) == 0 with input as {"tree": {"coupling": {
		"head": {"mscore": 0.32, "largest_component": 3},
		"base": {"mscore": 0.32, "largest_component": 3},
	}}}
	count(violation) == 0 with input as {"tree": {"coupling": {
		"head": {"mscore": 0.40, "largest_component": 3},
		"base": {"mscore": 0.32, "largest_component": 3},
	}}}
}

# No base side (a row without `base`): nothing to compare, nothing refused.
test_no_base_side_refuses_no_score if {
	count(violation) == 0 with input as {"tree": {"coupling": {"head": {"mscore": 0.1, "largest_component": 9}}}}
}
