# A shipped tag reaches Linear: both release-tracking invocations present, pinned,
# and bound to the tag, on the release path and the backfill path alike (CLOUD-618,
# CLOUD-1026; ported off `mise-tasks/release-tracking-check.sh` under CLOUD-1717).
#
# A release is published by `release-artifacts.yml`'s `land` job (CLOUD-2033;
# until then `release-plz.yml` tagged it), and until CLOUD-618 nothing told Linear
# it existed. The wiring then ran ZERO times: `release-plz release` pushes the tag from
# its own temporary clone, so `git tag --points-at HEAD` in the outer checkout
# answered empty and every tracking step skipped (`v0.0.110`, run 32665754952). A
# gate that holds every node and misses the ORDER of two of them certifies a broken
# path, which is why the refresh is asserted BEFORE the resolver.
#
# THE PROGRAM WAS A `command` ROW because no rule kind could address a node in a
# document (CLOUD-452). `line_sources` is that kind now: this module walks the
# workflow's lines, so the row collapses into it as the program's own header said.
#
# TWO SUBJECTS, ONE SET OF SHAPES, per profile. `land` (`release-artifacts.yml`,
# CLOUD-2033) records the release it has just published, named by the dispatch
# input the cut sent; `dispatch` (`linear-release-backfill.yml`) is named by an
# operator through a `workflow_dispatch` input. Everything the two share is
# asserted of both.
#
# EACH SHAPE FAILS SILENTLY, which is why each is here:
#   * `unpinned`             — a ref that is not a 40-hex SHA plus `# vX.Y.Z`
#   * `version-unbound`      — `version:` not a declared dispatch input; an
#                              undeclared name expands to the empty string at run
#                              time
#   * `sync-missing`, `complete-missing` — the pipeline is scheduled, so `sync`
#                              alone leaves the release started forever
#   * `precondition-missing` — no `-z` test on `LINEAR_ACCESS_KEY`
#   * `shallow-checkout`     — an invoking job without `fetch-depth: 0` attaches
#                              NOTHING and says so nowhere; asked per job, because
#                              file-global was a pass earned in another job
#   * `tag-refresh-missing`  — land: no `git fetch … --tags` in the invoking job
#                              BEFORE the first invocation; the tag is created by
#                              the publish, after this job's checkout
#   * `tag-unverified`       — dispatch: no `rev-parse … refs/tags/` probe, so a
#                              typo mints a release record
#   * `ref-unbound`          — dispatch: the checkout's `ref:` is not a declared
#                              input, so HEAD is the default branch (run 32762293169)
#   * `range-unbased`        — dispatch: `base_ref:` is not a real step's output,
#                              so the range narrows to one commit (run 32765173125)
#
# THE TOKEN RIDES IN THE POINTER, `<workflow>#<token>` plus the line, and a
# finding about the file rather than a line in it carries no line (rule 4).
#
# COMMENTS ARE NOT CODE: every probe reads a comment-stripped copy, line for line,
# because the workflows quote `git tag --points-at HEAD` in prose 29 lines above the
# real resolver and the program's first run matched the prose. The ONE exception is
# the invocation walk, which reads the original so the pin's `# vX.Y.Z` survives —
# skipping comment-only lines so prose cannot mint a phantom invocation.
#
# COULD-NOT-LOOK IS A FINDING, not silence: either workflow absent from the read is
# `release wire unread`, never a pass earned on the strength of the other one.
#
#MUTANT-SUITE crates/batten/tests/it/release_tracking.rs
#MUTANT unpinned-sha-passes|s@^\tnot regex.match(data.batten.patterns\["action-sha-pin"\], call.ref)$@\tfalse@|a_sha_pin_without_its_version_comment_is_a_violation
#MUTANT refresh-order-ignored|s@^\ti < first$@\ttrue@|a_tag_refresh_after_the_first_invocation_is_a_violation

# METADATA
# description: |
#   Bound to the TREE surface: `scope = "tree"`, so it reads `input.tree.lines`
#   and never the mediated `{call, facts}` shape.
#   THIS BLOCK IS YAML AND MUST STAY THE LAST COMMENT BLOCK BEFORE `package`.
# schemas:
#   - input: schema["policy-input.schema"]
package batten.release_tracking

import rego.v1

rules contains "release wire other"

# Consumer paths in a consumer module, which is where rule 1 puts them.
profiles := {
	# The land moved out of `release-artifacts.yml` into its own workflow,
	# dispatched once the baked release head is green (CLOUD-2287).
	".github/workflows/release-land.yml": "land",
	".github/workflows/linear-release-backfill.yml": "dispatch",
}

raw(path) := input.tree.lines[path]

# YAML's comment rule applied literally: `#` at line start or after whitespace.
# A `#` inside a quoted scalar is stripped too, which loses a match and reports a
# node MISSING — the loud direction.
code(path) := tables[path].code

# EVERY PER-LINE READING OF A WORKFLOW, TAKEN ONCE (CLOUD-2904). A rule that
# takes arguments is re-evaluated at every call, and the helpers below called
# each other inside per-line comprehensions: one workflow cost 2.2M VM steps.
# `tables` takes no argument, so the engine evaluates it once per query; each
# helper reads its path's entry.
tables := {path: table(lines) |
	some path, _ in profiles
	lines := input.tree.lines[path]
}

table(lines) := {
	"code": code_lines,
	"keys": keys,
	"raw_keys": raw_keys,
	"headers": heads,
	"calls": invocations,
} if {
	code_lines := [strip(line) | some line in lines]

	# `key_line` of every code line that has one, by index.
	keys := {i: kl | some i, line in code_lines; kl := key_line(line)}

	# The same over raw, non-comment lines: the step walk's view.
	raw_keys := {i: kl | some i, line in lines; not comment_only(line); kl := key_line(line)}

	# A job header: exactly two spaces, a bare key, nothing after the colon.
	heads := {i: key | some i, kl in keys; [2, key, ""] = kl}

	# A sequence item opens a step: `-` then whitespace, after any indent.
	items := {i |
		some i, line in lines
		not comment_only(line)
		some opener in ["- ", "-\t"]
		startswith(trim_left(line, " \t"), opener)
	}
	bounds := {i | some i, _ in heads} | items
	invocations := {call |
		some u, line in lines
		not comment_only(line)
		some found in regex.find_all_string_submatch_n(data.batten.patterns["linear-release-uses"], line, 1)
		start := max({b | some b in bounds; b <= u} | {-1})
		stop := min({b | some b in bounds; b > u} | {count(lines)})
		call := {
			"line": u + 1,
			"ref": trim_space(found[1]),
			"job": job_in(heads, u),
			"command": step_value_in(raw_keys, start, stop, "command"),
			"version": step_value_in(raw_keys, start, stop, "version"),
			"version_line": step_line_in(raw_keys, start, stop, u),
		}
	}
}

keys(path) := tables[path].keys

# The comment match is anchored at `$`, so it is always the line's tail.
#
# NO `else` IN THIS MODULE (#1276): regorus 0.15's bytecode drops an `else` after
# a body that iterates nothing, so each fallback is its own definition, defined
# exactly where the primary's body is not. A primary's value is never `false`,
# so `not` reads only its undefinedness.
stripped(line) := substring(line, 0, count(line) - count(tail)) if {
	some tail in regex.find_n(data.batten.patterns["yaml-comment"], line, 1)
}

strip(line) := stripped(line)

strip(line) := line if not stripped(line)

indent(line) := count(line) - count(trim_left(line, " \t"))

# `[indent, key, value]` of a `key: value` line, value trimmed; undefined otherwise.
key_line(line) := [indent(line), parts[2], trim_space(parts[3])] if {
	some parts in regex.find_all_string_submatch_n(data.batten.patterns["yaml-key-line"], line, 1)
}

comment_only(line) if startswith(trim_left(line, " \t"), "#")

headers(path) := tables[path].headers

# --- the invocations, one per `uses:` of the action ---------------------------

calls(path) := tables[path].calls

# The job a line sits in: the last header at or above it, or "".
job_found(heads, u) := key if {
	j := max({i | some i, _ in heads; i <= u})
	key = heads[j]
}

job_in(heads, u) := job_found(heads, u)

job_in(heads, u) := "" if not job_found(heads, u)

step_lines(raw_keys, start, stop, key) := {i |
	some i, kl in raw_keys
	i >= start
	i < stop
	[_, key, _] = kl
}

# The LAST such key in the step, as the program's walk overwrote.
step_found(raw_keys, start, stop, key) := value if {
	i := max(step_lines(raw_keys, start, stop, key))
	[_, _, value] = raw_keys[i]
}

step_value_in(raw_keys, start, stop, key) := step_found(raw_keys, start, stop, key)

step_value_in(raw_keys, start, stop, key) := "" if not step_found(raw_keys, start, stop, key)

# The finding points at `version:`, or at the invocation when there is none.
step_line_in(raw_keys, start, stop, _) := max(step_lines(raw_keys, start, stop, "version")) + 1 if {
	count(step_lines(raw_keys, start, stop, "version")) > 0
}

step_line_in(raw_keys, start, stop, u) := u + 1 if count(step_lines(raw_keys, start, stop, "version")) == 0

# --- is the version bound? ------------------------------------------------------

bound(path, profile, version) if {
	profile in {"land", "dispatch"}
	some m in regex.find_all_string_submatch_n(data.batten.patterns["gha-dispatch-input"], version, 1)
	input_declared(path, m[2])
}

step_declared(path, name) if {
	some kl in keys(path)
	[_, "id", name] = kl
}

# Declared under `workflow_dispatch: inputs:`, at the level the FIRST key inside
# `inputs:` sets. Walked rather than grepped: a bare `tag:` also matches a step's
# `with: tag:`, and `required` is an input's own key one level deeper.
input_declared(path, name) if {
	lines = code(path)
	some w, wd in lines
	[wd_indent, "workflow_dispatch", ""] = key_line(wd)
	wd_end := min({j | some j, l in lines; j > w; [n, _, _] = key_line(l); n <= wd_indent} | {count(lines)})
	some k, block in lines
	k > w
	k < wd_end
	[in_indent, "inputs", ""] = key_line(block)
	in_end := min({j | some j, l in lines; j > k; [n, _, _] = key_line(l); n <= in_indent} | {wd_end})
	first := min({j | some j, l in lines; j > k; j < in_end; key_line(l)})
	[name_indent, _, _] = key_line(lines[first])
	some j, l in lines
	j > k
	j < in_end
	[name_indent, name, _] = key_line(l)
}

# --- per-job checkout -----------------------------------------------------------

job_span(path, job) := [start, stop] if {
	some start, name in headers(path)
	name == job
	stop := min({i | some i, _ in headers(path); i > start} | {count(code(path))})
}

deep(path, job) if {
	[start, stop] = job_span(path, job)
	some i, kl in keys(path)
	i > start
	i < stop
	[n, "fetch-depth", "0"] = kl
	n > 0
}

# The job's first checkout, or 0 — "the file, not a line in it": a job invoking the
# action with no checkout at all is the same finding.
checkout_found(path, job) := min(lines) + 1 if {
	[start, stop] = job_span(path, job)
	lines := {i | some i, line in code(path); i > start; i < stop; regex.match(data.batten.patterns["checkout-uses"], line)}
	count(lines) > 0
}

checkout_line(path, job) := checkout_found(path, job)

checkout_line(path, job) := 0 if not checkout_found(path, job)

# --- the release path's own shapes ----------------------------------------------

# THE REFRESH MUST BE IN THE INVOKING JOB, AHEAD OF ITS FIRST INVOCATION. `land`
# checks out `main` before (c) publishes and so creates the tag; a job that never
# refreshes its tags hands the action a range whose end it cannot see, and the
# sync attaches nothing. File-wide line numbers would let a refresh in another job
# satisfy this, and each job is its own checkout.
refreshed(path, job) if {
	first := min({index |
		some call in calls(path)
		call.job == job
		index := call.line - 1
	})
	[start, _] = job_span(path, job)
	some i, line in code(path)
	i > start
	i < first
	regex.match(data.batten.patterns["git-tag-refresh"], line)
}

# --- findings ---------------------------------------------------------------------
#
# THE SHAPE RIDES IN THE POINTER as a fragment, `<workflow>#<token>`, because the
# pointer is the first subject's only (rule 4) and two shapes share a line — the
# backfill checkout is where both `shallow-checkout` and `ref-unbound` point. Line
# 0 is the program's "the file, not a line in it", and prints no line.
at(path, token, 0) := {"path": sprintf("%s#%s", [path, token])}

at(path, token, line) := {"path": sprintf("%s#%s", [path, token]), "line": line} if line > 0

violation contains {
	"rule": "release wire other",
	"verdict": "release wire missing",
	"subjects": [at(path, "unpinned", call.line)],
} if {
	some path, _ in profiles
	raw(path)
	some call in calls(path)
	not regex.match(data.batten.patterns["action-sha-pin"], call.ref)
}

violation contains {
	"rule": "release wire other",
	"verdict": "release wire missing",
	"subjects": [at(path, "version-unbound", call.version_line)],
} if {
	some path, profile in profiles
	raw(path)
	some call in calls(path)
	not bound(path, profile, call.version)
}

violation contains {
	"rule": "release wire other",
	"verdict": "release wire missing",
	"subjects": [at(path, sprintf("%s-missing", [command]), 0)],
} if {
	some path, _ in profiles
	raw(path)
	some command in ["sync", "complete"]
	count({call | some call in calls(path); call.command == command}) == 0
}

violation contains {
	"rule": "release wire other",
	"verdict": "release wire missing",
	"subjects": [at(path, "precondition-missing", 0)],
} if {
	some path, _ in profiles
	raw(path)
	not any_line(path, data.batten.patterns["linear-key-guard"])
}

violation contains {
	"rule": "release wire other",
	"verdict": "release wire missing",
	"subjects": [at(path, "shallow-checkout", checkout_line(path, job))],
} if {
	some path, _ in profiles
	raw(path)
	some job in {call.job | some call in calls(path)}
	not deep(path, job)
}

violation contains {
	"rule": "release wire other",
	"verdict": "release wire missing",
	"subjects": [at(path, "tag-refresh-missing", checkout_line(path, job))],
} if {
	some path, "land" in profiles
	raw(path)
	some job in {call.job | some call in calls(path)}
	not refreshed(path, job)
}

violation contains {
	"rule": "release wire other",
	"verdict": "release wire missing",
	"subjects": [at(path, "tag-unverified", 0)],
} if {
	some path, "dispatch" in profiles
	raw(path)
	not any_line(path, data.batten.patterns["tag-exists-probe"])
}

violation contains {
	"rule": "release wire other",
	"verdict": "release wire missing",
	"subjects": [at(path, "ref-unbound", checkout_line(path, first_job(path)))],
} if {
	some path, "dispatch" in profiles
	raw(path)
	not ref_bound(path)
}

violation contains {
	"rule": "release wire other",
	"verdict": "release wire missing",
	"subjects": [at(path, "range-unbased", 0)],
} if {
	some path, "dispatch" in profiles
	raw(path)
	not range_based(path)
}

violation contains {
	"rule": "release wire other",
	"verdict": "release wire unread",
	"subjects": [{"path": path}],
} if {
	some path, _ in profiles
	not raw(path)
}

any_line(path, pattern) if {
	some line in code(path)
	regex.match(pattern, line)
}

first_found(path) := call.job if {
	lines := {call.line | some call in calls(path)}
	some call in calls(path)
	call.line == min(lines)
}

first_job(path) := first_found(path)

first_job(path) := "" if not first_found(path)

# The FIRST `ref:` line bound to an input, read back out and required declared: an
# undeclared name expands empty, which is checkout's default branch.
ref_bound(path) if {
	lines = keys(path)
	refs := {i | some i, l in lines; [n, "ref", _] = l; n > 0; dispatch_input(l[2])}
	first := min(refs)
	input_declared(path, dispatch_input(lines[first][2]))
}

dispatch_input(value) := m[2] if {
	some m in regex.find_all_string_submatch_n(data.batten.patterns["gha-dispatch-input"], value, 1)
}

range_based(path) if {
	lines = keys(path)
	bases := {i | some i, l in lines; [n, "base_ref", _] = l; n > 0; step_output(l[2])}
	first := min(bases)
	step_declared(path, step_output(lines[first][2]))
}

step_output(value) := m[1] if {
	some m in regex.find_all_string_submatch_n(data.batten.patterns["gha-step-output"], value, 1)
}

deny contains finding if {
	some finding in violation
}

# --- cases -----------------------------------------------------------------------
#
# The module's OWN cases; `release_tracking.rs` drives the committed workflows over
# the compiled engine. Paths are literals, never the `profiles` rule in key
# position, which regorus did not resolve inside a helper (`sbom-actions.rego`).

push_path := ".github/workflows/release-land.yml"

dispatch_path := ".github/workflows/linear-release-backfill.yml"

pointers(found) := {s.path | some v in found; some s in v.subjects}

test_neither_workflow_read_is_two_findings_never_a_pass if {
	found := violation with input as {"tree": {"lines": {}}}
	pointers(found) == {push_path, dispatch_path}
	{v.verdict | some v in found} == {"release wire unread"}
}

test_one_workflow_read_does_not_excuse_the_other if {
	found := violation with input as {"tree": {"lines": {push_path: ["name: release"]}}}
	dispatch_path in pointers(found)
}

test_an_unpinned_invocation_is_named_by_its_shape if {
	found := violation with input as {"tree": {"lines": {
		push_path: [
			"jobs:",
			"  track:",
			"    steps:",
			"      - uses: linear/linear-release-action@main",
		],
		dispatch_path: ["name: backfill"],
	}}}
	sprintf("%s#unpinned", [push_path]) in pointers(found)
}

test_a_pinned_invocation_is_not_unpinned if {
	found := violation with input as {"tree": {"lines": {
		push_path: [
			"jobs:",
			"  track:",
			"    steps:",
			"      - uses: linear/linear-release-action@0123456789abcdef0123456789abcdef01234567 # v1.2.3",
		],
		dispatch_path: ["name: backfill"],
	}}}
	not sprintf("%s#unpinned", [push_path]) in pointers(found)
}
