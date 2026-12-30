#MUTANT-SUITE policy:crates/batten/src/policy/presets/doctrine/document-arrives-whole.rego
#MUTANT spill-ignored|s@^\tinput.facts.prospective.spills == true$@\tfalse@|test_a_governing_document_grown_past_the_spill_is_refused
#MUTANT path-unscoped|s@^\tregex.match(data.batten.patterns\["doctrine-documents"\], entry.path)$@\ttrue@|test_a_large_write_outside_the_documents_is_not_refused
# A governing document arrives whole when an agent reads it.
#
# A tool result past `[capture] result_max_tokens` is replaced by a pointer to a
# saved copy, so a rule document that size is never read as itself: the reader
# gets a pointer, and a rule skimmed through a pointer does not bind. The size
# limit for a governing document is therefore the spill threshold, the one
# number, judged by the one counter: `input.facts.prospective.spills` is the
# engine reporting whether a read of what this write lands would spill. This
# module holds no number of its own.
#
# WHICH PATHS ARE GOVERNING DOCUMENTS is the consumer's `doctrine-documents`
# `[[pattern]]`, a regex over repository-relative paths. A document too large is
# split along what it governs (a language, that language's tests, one crate),
# each part with its own `batten.governs` frontmatter.
#
# A shell write projects no prospective content (`spills` is null), and nothing
# here refuses on null: the write tools are the route an agent edits a document
# by, and a could-not-look is never a breach.
#
# Names no repository, no language and no file: true of any document an agent
# is meant to read whole (non-negotiable rule 1).
package batten.doctrine.arrives_whole

import rego.v1

rules contains "prose write partial"

violation contains {
	"rule": "prose write partial",
	"verdict": "prose write partial",
	"subjects": [{"artifact": entry.path}],
} if {
	input.facts.prospective.spills == true
	some entry in written
	regex.match(data.batten.patterns["doctrine-documents"], entry.path)
}

# The written-files fact, or none: `some .. in` over null faults the interpreter.
written := list if {
	list = input.facts.written
	is_array(list)
}

written := [] if not is_array(input.facts.written)

documents := {"doctrine-documents": `^rules/.*\.md$`}

write_of(path, spills) := {
	"call": {"event": "pre-tool", "tool": "Write"},
	"facts": {
		"written": [{"path": path, "types": ["markdown"]}],
		"prospective": {"look": "is", "bytes": 1, "lines": 1, "spills": spills},
	},
}

test_a_governing_document_grown_past_the_spill_is_refused if {
	count(violation) == 1 with input as write_of("rules/rust.md", true) with data.batten.patterns as documents
}

test_a_governing_document_under_the_spill_is_not_refused if {
	count(violation) == 0 with input as write_of("rules/rust.md", false) with data.batten.patterns as documents
}

# A compound line growing a document past the spill is refused from the facts,
# whatever the line's first word (CLOUD-857).
test_a_compound_write_past_the_spill_is_refused if {
	count(violation) == 1 with input as {
		"call": {"event": "pre-tool", "tool": "Bash", "command": "cd rules && cat big >> rust.md"},
		"facts": {
			"written": [{"path": "rules/rust.md", "types": ["markdown"]}],
			"prospective": {"look": "is", "bytes": 1, "lines": 1, "spills": true},
		},
	}
		with data.batten.patterns as documents
}

test_a_large_write_outside_the_documents_is_not_refused if {
	count(violation) == 0 with input as write_of("crates/batten/src/lib.rs", true) with data.batten.patterns as documents
}

test_a_shell_write_with_no_prospective_is_not_refused if {
	count(violation) == 0 with input as {
		"call": {"event": "pre-tool", "tool": "Bash"},
		"facts": {
			"written": [{"path": "rules/rust.md", "types": ["markdown"]}],
			"prospective": {"look": "could-not-look", "bytes": null, "lines": null, "spills": null},
		},
	}
		with data.batten.patterns as documents
}
