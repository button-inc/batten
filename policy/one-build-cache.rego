# METADATA
# description: |
#   Every cargo build in a checkout lands in ONE target directory: the lap's,
#   which `mise.toml`'s `[env]` sets from `batten step lap-target` (CLOUD-2904).
#
#   Measured 4 Dec on #1276: the checkout's own `target/` held 4.1 GB and
#   compiled every dependency from nothing for a two-case filtered run, beside
#   a warm 24 GB `lap-target`, on a disk with 20 GB free. A second cache is not
#   only slow; it spends the container's scarcest resource twice.
#
#   TWO WAYS A CALL LEAVES THE ONE CACHE, both refused:
#   1. a bare `cargo` that builds, outside `mise exec` / `mise run`, so the
#      `[env]` value never reaches it (cargo then defaults to `./target`);
#   2. a `CARGO_TARGET_DIR=` written into the command, which overrides it.
#   A mediated cargo (`mise exec -- cargo …`) is the route, and cargo verbs
#   that build nothing (`metadata`, `tree`, `--version`) stay free.
#
#   THIS BLOCK IS YAML AND MUST STAY THE LAST COMMENT BLOCK BEFORE `package`.
# schemas:
#   - input: schema["policy-input.schema"]
package batten.one_build_cache

import rego.v1

rules contains "cargo run refused"

building := {"build", "b", "check", "c", "test", "t", "nextest", "clippy", "run", "r", "bench", "doc", "d", "rustc", "install", "mutants", "llvm-cov", "fix"}

violation contains {
	"rule": "cargo run refused",
	"verdict": "cargo run refused",
	"subjects": [{"count": 1}],
} if {
	object.get(input.call, "event", "pre-tool") == "pre-tool"
	some program in input.call.programs
	program.name == "cargo"
	not program.mediated
	some word in program.arguments
	not startswith(word, "-")
	word in building
}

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

test_a_bare_cargo_build_is_refused if {
	some _ in violation with input as call("cargo nextest run", [prog("cargo", ["nextest", "run"], false)])
	some _ in violation with input as call("cargo check -q", [prog("cargo", ["check", "-q"], false)])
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

test_a_cargo_that_builds_nothing_is_free if {
	count(violation) == 0 with input as call("cargo metadata", [prog("cargo", ["metadata"], false)])
	count(violation) == 0 with input as call("cargo --version", [prog("cargo", ["--version"], false)])
}

# The usual shape is `cd <dir> && cargo …`: a later segment is judged.
test_a_later_segment_is_judged_too if {
	some _ in violation with input as {"call": {
		"command": "cd crates/batten && cargo test",
		"segments": [{"words": ["cd", "crates/batten"]}, {"words": ["cargo", "test"]}],
		"programs": [prog("cd", ["crates/batten"], false), prog("cargo", ["test"], false)],
		"roots": ["/r"],
	}}
}

test_a_post_tool_echo_is_not_repeated if {
	count(violation) == 0 with input as {"call": object.union(
		call("cargo build", [prog("cargo", ["build"], false)]).call,
		{"event": "post-tool"},
	)}
}
