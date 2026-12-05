#MUTANT-SUITE crates/batten/tests/it/preapprove.rs
#MUTANT assignment-unmatched|s@^\tstartswith(word, "CARGO_TARGET_DIR=")$@\tfalse@|a_target_dir_assignment_in_a_segment_is_refused
#MUTANT segments-unread|s@^\tsome segment in object.get(input.call, "segments", \[\])$@\tfalse@|a_target_dir_assignment_in_a_segment_is_refused
#MUTANT arguments-unread|s@^\tsome program in input.call.programs$@\tfalse@|a_target_dir_assignment_through_env_is_refused
#MUTANT event-unchecked|s@^\tobject.get(input.call, "event", "pre-tool") == "pre-tool"$@\ttrue@|a_post_tool_echo_of_a_target_dir_is_not_refused_again
# METADATA
# description: |
#   Every cargo build in a checkout lands in ONE target directory, the
#   checkout's own `target/`, which a lap builds in too (`lap_tree::build_root`,
#   CLOUD-2904).
#
#   Measured 4 Dec on #1276: the checkout's own `target/` held 4.1 GB and
#   compiled every dependency from nothing for a two-case filtered run, beside
#   a warm 24 GB `lap-target`, on a disk with 20 GB free. A second cache is not
#   only slow; it spends the container's scarcest resource twice.
#
#   A bare `cargo` outside `mise exec` / `mise run` misses the pinned
#   toolchain; it is rewritten or refused by the `pinned-toolchain` preset (`pin table other`, deny),
#   which covers every program the pin provides, not cargo alone. What is left
#   for this module is the one call the preset cannot see: a written
#   `CARGO_TARGET_DIR=` assignment, which overrides the cache even under mise.
#
#   THIS BLOCK IS YAML AND MUST STAY THE LAST COMMENT BLOCK BEFORE `package`.
# schemas:
#   - input: schema["policy-call.schema"]
package batten.one_build_cache

import rego.v1

rules contains "cargo run refused"

violation contains {
	"rule": "cargo run refused",
	"verdict": "cargo run refused",
	"subjects": [{"count": 1}],
} if {
	object.get(input.call, "event", "pre-tool") == "pre-tool"
	some word in assigned_words
	startswith(word, "CARGO_TARGET_DIR=")
}

# A WORD THAT IS THE ASSIGNMENT, never text that mentions it: a commit
# message naming the variable was refused when this matched the command
# string. A segment's own words carry `X=v cmd`; a program's arguments carry
# `env X=v cmd` and `mise exec -- env X=v …`.
assigned_words contains word if {
	some segment in object.get(input.call, "segments", [])
	some word in segment.words
}

assigned_words contains word if {
	some program in input.call.programs
	some word in program.arguments
}

prog(name, argv, mediated) := {"program": name, "name": name, "arguments": argv, "subcommand": null, "global-options": [], "mediated": mediated}

call(command, programs) := {"call": {
	"command": command,
	"segments": [],
	"programs": programs,
	"roots": ["/r"],
}}

# A bare cargo is the preset's to refuse, never this module's: one gate per
# practice.
test_a_bare_cargo_is_left_to_the_preset if {
	count(violation) == 0 with input as call("cargo nextest run", [prog("cargo", ["nextest", "run"], false)])
}

test_a_mediated_cargo_build_is_the_route if {
	count(violation) == 0 with input as call(
		"mise exec -- cargo nextest run",
		[prog("mise", ["exec", "--", "cargo", "nextest", "run"], false), prog("cargo", ["nextest", "run"], true)],
	)
}

test_a_target_override_is_refused_even_mediated if {
	some _ in violation with input as call(
		"mise exec -- env CARGO_TARGET_DIR=t cargo build",
		[prog("mise", ["exec", "--", "env", "CARGO_TARGET_DIR=t", "cargo", "build"], false), prog("cargo", ["build"], true)],
	)
	some _ in violation with input as {"call": {
		"command": "CARGO_TARGET_DIR=t mise exec -- cargo build",
		"segments": [{"words": ["CARGO_TARGET_DIR=t", "mise", "exec", "--", "cargo", "build"]}],
		"programs": [prog("cargo", ["build"], true)],
		"roots": ["/r"],
	}}
}

# Measured: this gate's first form refused its own commit, whose message
# named the variable.
test_a_message_that_names_the_variable_passes if {
	count(violation) == 0 with input as call(
		"git commit -m 'set CARGO_TARGET_DIR=x from mise'",
		[prog("git", ["commit", "-m", "set CARGO_TARGET_DIR=x from mise"], false)],
	)
}

# The usual shape is `cd <dir> && X=v cargo …`: a later segment is judged.
test_a_later_segment_is_judged_too if {
	some _ in violation with input as {"call": {
		"command": "cd crates/batten && CARGO_TARGET_DIR=t mise exec -- cargo test",
		"segments": [{"words": ["cd", "crates/batten"]}, {"words": ["CARGO_TARGET_DIR=t", "mise", "exec", "--", "cargo", "test"]}],
		"programs": [prog("cd", ["crates/batten"], false), prog("cargo", ["test"], true)],
		"roots": ["/r"],
	}}
}

test_a_post_tool_echo_is_not_repeated if {
	count(violation) == 0 with input as {"call": object.union(
		call("CARGO_TARGET_DIR=t cargo build", [prog("env", ["CARGO_TARGET_DIR=t", "cargo", "build"], false)]).call,
		{"event": "post-tool"},
	)}
}
