#MUTANT-SUITE crates/batten/tests/it/source_facts.rs
#MUTANT cycle-unread|s@^\tinput.tree.coupling.head.largest_component > input.tree.coupling.base.largest_component$@\tfalse@|the_preset_refuses_a_grown_cycle
# The module graph's largest cycle of files is no larger than at the row's base
# (CLOUD-2821).
#
# Anti-patterns "caused by cycles among files" had the most impact on
# maintenance burden in a 1,252-project study (ICSE 2025), and acyclicity is
# Lakos's design imperative (Large-Scale C++ Vol. I, section 2.2.24).
#
# One verdict per module: a preset's rows share its modules by the verdict each
# raises (`policy::share_among_siblings`), so the M-score verdict lives in
# `module-score.rego`. The engine measures and decides nothing (CLOUD-1009 D4).
package batten

import rego.v1

rules contains "module cycle grown"

violation contains {
	"rule": "module cycle grown",
	"verdict": "module cycle grown",
	"subjects": [{"artifact": "largest_component"}],
} if {
	input.tree.coupling.head.largest_component > input.tree.coupling.base.largest_component
}

test_a_grown_cycle_is_refused if {
	count(violation) == 1 with input as {"tree": {"coupling": {
		"head": {"mscore": 0.32, "largest_component": 4},
		"base": {"mscore": 0.32, "largest_component": 3},
	}}}
}

test_an_equal_or_smaller_cycle_passes if {
	count(violation) == 0 with input as {"tree": {"coupling": {
		"head": {"mscore": 0.32, "largest_component": 3},
		"base": {"mscore": 0.32, "largest_component": 3},
	}}}
	count(violation) == 0 with input as {"tree": {"coupling": {
		"head": {"mscore": 0.32, "largest_component": 2},
		"base": {"mscore": 0.32, "largest_component": 3},
	}}}
}

# No base side (a row without `base`): nothing to compare, nothing refused.
test_no_base_side_refuses_no_cycle if {
	count(violation) == 0 with input as {"tree": {"coupling": {"head": {"mscore": 0.1, "largest_component": 9}}}}
}
