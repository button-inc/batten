#MUTANT-SUITE crates/batten/tests/it/measure_and_edit_routes.rs
#MUTANT python-unread|s@^\tpython_writes_rust$@\tfalse@|a_script_writing_rust_source_is_refused
#MUTANT stream-unread|s@^\tstream_edits_rust(program)$@\tfalse@|an_in_place_stream_edit_of_rust_source_is_refused
# `path edit loose`: Rust source rewritten by a script (CLOUD-3135).
#
# A script's regex sees text, not syntax: it rewrites a string literal, a
# comment and a longer name as readily as the path it aims at, and reports
# nothing. Measured on #1276: a `python re.sub` respell rewrote two test
# fixtures' string constants (`fixture_forks.rs`) and passed the build. The
# parsed-tree route is a codemod recipe, which counts what it rewrote and what
# it refused; the per-site route is the Edit tool, which fails loudly when its
# text is not there.
#
# Only a call inside a repository is judged, and only a write: reading `.rs`
# files from a script is how a census is taken.

# METADATA
# description: |
#   Bound to the MEDIATED-CALL surface: this row is `scope = "mediated_call"`, so
#   it reads the `{call, facts}` document and never the tree.
#   THIS BLOCK IS YAML AND MUST STAY THE LAST COMMENT BLOCK BEFORE `package`.
# schemas:
#   - input: schema["policy-call.schema"]
package batten.rust_scripted_rewrite

import rego.v1

rules contains "path edit loose"

violation contains {
	"rule": "path edit loose",
	"verdict": "path edit loose",
	"subjects": [{"count": 1}],
} if {
	count(input.call.roots) > 0
	python_writes_rust
}

violation contains {
	"rule": "path edit loose",
	"verdict": "path edit loose",
	"subjects": [{"count": 1}],
} if {
	count(input.call.roots) > 0
	some program in input.call.programs
	stream_edits_rust(program)
}

# A Python program on the line, whose script (an argument or a heredoc body,
# both in the command as written) names Rust source and opens a file to write.
python_writes_rust if {
	some program in input.call.programs
	startswith(program.name, "python")
	regex.match(data.batten.patterns["script-names-rust-source"], input.call.command)
	regex.match(data.batten.patterns["script-writes-a-file"], input.call.command)
}

# `sed -i` or `perl -i`/`-pi` with a `.rs` operand: an in-place stream edit.
stream_edits_rust(program) if {
	program.name in {"sed", "perl"}
	some flag in program.arguments
	regex.match(data.batten.patterns["sed-in-place-cluster"], flag)
	some word in program.arguments
	endswith(word, ".rs")
}

stream_edits_rust(program) if {
	program.name == "sed"
	some flag in program.arguments
	startswith(flag, "--in-place")
	some word in program.arguments
	endswith(word, ".rs")
}
