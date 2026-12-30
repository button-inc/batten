# A write of a file a governing document claims waits until that document has
# been read whole, at its current text, in this session (task #49).
#
# WHICH DOCUMENT GOVERNS WHICH FILE is the document's own `batten.governs`
# frontmatter: `types` (ripgrep's type names) and `paths` (globs). A document
# naming both governs a file matching both; naming one, a file matching it;
# naming neither, nothing. The engine reports the written files with their
# types (`written`), the frontmatter of the documents the row names
# (`frontmatter`) and what this session read (`session-reads`); this module
# decides, and names no language of its own.
package batten.doctrine.read_first

import rego.v1

rules contains "prose read missing"

violation contains {
	"rule": "prose read missing",
	"verdict": "prose read missing",
	"subjects": [{"artifact": document}, {"artifact": entry.path}],
} if {
	some entry in written
	some document, front in frontmatter
	is_object(front)
	governs(object.get(front, ["batten", "governs"], {}), entry)
	not read_whole(document)
}

written := list if {
	list := input.facts.written
	is_array(list)
}

written := [] if not is_array(input.facts.written)

frontmatter := docs if {
	docs := input.facts.frontmatter
	is_object(docs)
}

frontmatter := {} if not is_object(input.facts.frontmatter)

# A governing document names repository-relative types and globs, so a file
# outside the root (`/dev/null`, a scratch path) is governed by nothing: the
# written-files fact shows such a path absolute, and only such a path.
governs(g, entry) if {
	is_object(g)
	not startswith(entry.path, "/")
	count(object.get(g, "types", [])) + count(object.get(g, "paths", [])) > 0
	types_match(object.get(g, "types", []), entry)
	paths_match(object.get(g, "paths", []), entry)
}

types_match(types, _) if count(types) == 0

types_match(types, entry) if {
	some t in types
	t in entry.types
}

paths_match(paths, _) if count(paths) == 0

paths_match(paths, entry) if {
	some p in paths
	regex.match(glob_pattern(p), entry.path)
}

# A path glob as an anchored regex: `*` stops at a `/`, `**` crosses it, and
# `**/` also matches no directory at all.
glob_pattern(p) := sprintf("^%s$", [concat("(.*/)?", [segment_pattern(part) |
	some part in split(replace(p, ".", "\\."), "**/")
])])

segment_pattern(part) := concat(".*", [replace(run, "*", "[^/]*") | some run in split(part, "**")])

read_whole(path) if {
	account := input.facts["session-reads"][path]
	account.unread == 0
	account.changed == false
}

rust_doc := {"rules/rust.md": {"batten": {"governs": {"types": ["rust"]}}}}

tests_doc := {"rules/rust/tests.md": {"batten": {"governs": {"types": ["rust"], "paths": ["crates/**/tests/**"]}}}}

write_of(path, types, docs, reads) := {
	"call": {"event": "pre-tool", "tool": "Write"},
	"facts": {
		"written": [{"path": path, "types": types}],
		"frontmatter": docs,
		"session-reads": reads,
	},
}

whole := {"unread": 0, "changed": false}

test_a_governed_write_before_its_document_is_read_is_refused if {
	count(violation) == 1 with input as write_of("crates/a/src/x.rs", ["rust"], rust_doc, {})
}

# A shell write in the second command of a compound line is judged from the
# written-files fact, never from the line's first word (CLOUD-857).
test_a_redirection_after_a_cd_is_refused if {
	count(violation) == 1 with input as {
		"call": {"event": "pre-tool", "tool": "Bash", "command": "cd crates && echo x > a/src/x.rs"},
		"facts": {
			"written": [{"path": "crates/a/src/x.rs", "types": ["rust"]}],
			"frontmatter": rust_doc,
			"session-reads": {},
		},
	}
}

test_a_governed_write_after_a_whole_read_is_allowed if {
	count(violation) == 0 with input as write_of("crates/a/src/x.rs", ["rust"], rust_doc, {"rules/rust.md": whole})
}

test_a_partial_read_does_not_count if {
	count(violation) == 1 with input as write_of("crates/a/src/x.rs", ["rust"], rust_doc, {"rules/rust.md": {"unread": 3, "changed": false}})
}

test_a_document_changed_since_it_was_read_is_owed_again if {
	count(violation) == 1 with input as write_of("crates/a/src/x.rs", ["rust"], rust_doc, {"rules/rust.md": {"unread": 0, "changed": true}})
}

test_a_file_of_another_type_is_not_governed if {
	count(violation) == 0 with input as write_of("crates/a/README.md", ["markdown"], rust_doc, {})
}

test_types_and_paths_must_both_match if {
	count(violation) == 0 with input as write_of("crates/a/src/x.rs", ["rust"], tests_doc, {})
	count(violation) == 1 with input as write_of("crates/a/tests/it/x.rs", ["rust"], tests_doc, {})
}

test_a_write_outside_the_root_is_governed_by_nothing if {
	count(violation) == 0 with input as write_of("/dev/null", [], {"rules/sources.md": {"batten": {"governs": {"paths": ["**"]}}}}, {})
	count(violation) == 1 with input as write_of("crates/a/x.toml", ["toml"], {"rules/sources.md": {"batten": {"governs": {"paths": ["**"]}}}}, {})
}

test_a_document_governing_nothing_refuses_nothing if {
	count(violation) == 0 with input as write_of("crates/a/src/x.rs", ["rust"], {"rules/sources.md": {}}, {})
}

test_a_glob_stops_at_a_slash_and_a_double_star_crosses_it if {
	matched := {[p, path] |
		some p in ["**/Cargo.toml", "crates/**/src/**", "deny*.toml", "tests/*.bats"]
		some path in ["Cargo.toml", "crates/a/Cargo.toml", "crates/a/src/b/c.rs", "deny-x.toml", "tests/a.bats", "tests/a/b.bats", "denyXtoml"]
		regex.match(glob_pattern(p), path)
	}
	matched == {
		["**/Cargo.toml", "Cargo.toml"],
		["**/Cargo.toml", "crates/a/Cargo.toml"],
		["crates/**/src/**", "crates/a/src/b/c.rs"],
		["deny*.toml", "deny-x.toml"],
		["tests/*.bats", "tests/a.bats"],
	}
	regex.match(glob_pattern("**"), "any/path.rs")
}

test_a_document_with_no_block_refuses_nothing if {
	count(violation) == 0 with input as write_of("crates/a/src/x.rs", ["rust"], {"rules/rust.md": null}, {})
}

test_null_facts_refuse_nothing if {
	count(violation) == 0 with input as {"call": {"event": "pre-tool"}, "facts": {"written": null, "frontmatter": null, "session-reads": null}}
}

#MUTANT-SUITE policy:crates/batten/src/policy/presets/doctrine/read-first.rego
#MUTANT read-whole-ignores-change|s@^\taccount.changed == false$@\ttrue@|test_a_document_changed_since_it_was_read_is_owed_again
#MUTANT outside-root-governed|s@^\tnot startswith(entry.path, "/")$@\ttrue@|test_a_write_outside_the_root_is_governed_by_nothing
#MUTANT paths-ignored|s@^\tregex.match(glob_pattern(p), entry.path)$@\ttrue@|test_types_and_paths_must_both_match
