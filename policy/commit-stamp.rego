#MUTANT-SUITE policy:policy/commit-stamp.rego
#MUTANT denied-half-admitted|s@^\tentry.denied_half != "none"$@\tfalse@|test_a_later_segment_commit_with_a_denied_half_is_refused
#MUTANT refused-signer-admitted|s@^\tentry.signer_refused == true$@\tfalse@|test_a_later_segment_commit_with_a_denied_half_is_refused
#MUTANT unplaced-commit-admitted|s@^\tinput.call\["commit-unplaced"\] == true$@\tfalse@|test_a_later_segment_commit_with_a_denied_half_is_refused
#
# CLOUD-2976. A commit made in a clone outside the checkout, or in a checkout
# whose session setup never ran, takes the container's global git identity and
# signing posture. Nothing refused it when it was made: on #1276 five commits
# reached the shared branch authored, committed and signed as a vendor identity,
# and the first refusal was a lap's verify. `commit-attribution` judges the same
# question, but as a hook of the checkout and as a lap step; a clone has neither.
#
# So the question is asked of the CALL, wherever it points. The engine places
# each commit-creating git program (`commit`, `commit-tree`, `cherry-pick`,
# `merge`, `pull`, `rebase`, `revert`, `am`, `stash`) in the directory it acts
# in (`-C`, `--git-dir`, `--work-tree`, a chained `cd`), applies the call's own
# `-c`, env-prefix, `--author` and signing overrides, and hands one entry per
# program in `input.call["commit-stamp"]`: which half `identity_deny` matches
# (never the identity's text), whether a half resolves to nothing, and whether
# signing is on with a signer the posture refuses. Always an array; where a `cd`
# cannot be placed, `input.call["commit-unplaced"]` is true and the call is
# refused as could-not-look, never judged in the working directory (CLOUD-2999).
#
# STATED GAP, not built: a push of a range that already holds a denied commit
# is judged by `commit-attribution` at pre-push, in the checkout; a clone has no
# pre-push hook. With this gate no agent call creates such a commit.

# METADATA
# description: |
#   Refuse a commit-creating git call where git would stamp a denied or
#   unresolved identity, or sign with a refused signer, in whatever repository
#   it targets. Bound to the MEDIATED-CALL surface. THIS BLOCK IS YAML AND MUST
#   STAY THE LAST COMMENT BLOCK BEFORE `package`.
# schemas:
#   - input: schema["policy-call.schema"]
package batten.commit_stamp

import rego.v1

rules contains "commit name refused"

verbs := {"commit", "commit-tree", "cherry-pick", "merge", "pull", "rebase", "revert", "am", "stash"}

wrong contains entry.dir if {
	some entry in input.call["commit-stamp"]
	entry.denied_half != "none"
}

wrong contains entry.dir if {
	some entry in input.call["commit-stamp"]
	entry.unresolved == true
}

unsafe contains entry.dir if {
	some entry in input.call["commit-stamp"]
	entry.signer_refused == true
}

unplaced if {
	input.call["commit-unplaced"] == true
	some program in input.call.programs
	program.name == "git"
	program.subcommand in verbs
}

violation contains {
	"rule": "commit name refused",
	"verdict": "commit name wrong",
	"subjects": [{"path": dir} | some dir in wrong],
} if {
	count(wrong) > 0
}

violation contains {
	"rule": "commit name refused",
	"verdict": "commit key unsafe",
	"subjects": [{"path": dir} | some dir in unsafe],
} if {
	count(unsafe) > 0
}

violation contains {
	"rule": "commit name refused",
	"verdict": "commit place unclear",
	"subjects": [{"artifact": "git"}],
} if {
	unplaced
}

stamp(over) := object.union({"dir": "/work/clone", "placed": true, "denied_half": "none", "unresolved": false, "signer_refused": false}, over)

test_a_denied_half_is_commit_name_wrong if {
	some v in violation with input as {"call": {"commit-stamp": [stamp({"denied_half": "author"})]}}
	v.verdict == "commit name wrong"
}

test_an_unresolved_half_is_commit_name_wrong if {
	some v in violation with input as {"call": {"commit-stamp": [stamp({"unresolved": true})]}}
	v.verdict == "commit name wrong"
}

test_a_refused_signer_is_commit_key_unsafe if {
	some v in violation with input as {"call": {"commit-stamp": [stamp({"signer_refused": true})]}}
	v.verdict == "commit key unsafe"
}

test_an_unplaced_commit_is_commit_place_unclear if {
	some v in violation with input as {"call": {"commit-stamp": [], "commit-unplaced": true, "programs": [{"name": "git", "subcommand": "commit"}]}}
	v.verdict == "commit place unclear"
}

test_an_accountable_commit_is_admitted if {
	count(violation) == 0 with input as {"call": {"commit-stamp": [stamp({})]}}
}

test_an_unplaced_call_that_commits_nothing_is_admitted if {
	count(violation) == 0 with input as {"call": {"commit-stamp": [], "commit-unplaced": true, "programs": [{"name": "git", "subcommand": "status"}]}}
}

# A compound line: the commit in a later segment is placed and judged like a
# bare one (CLOUD-857's shape).
test_a_later_segment_commit_with_a_denied_half_is_refused if {
	some v in violation with input as {"call": {
		"command": "cd /work/clone && git commit -m x",
		"segments": [{"words": ["cd", "/work/clone"]}, {"words": ["git", "commit", "-m", "x"]}],
		"programs": [{"name": "cd", "arguments": ["/work/clone"]}, {"name": "git", "subcommand": "commit", "arguments": ["commit", "-m", "x"]}],
		"commit-stamp": [stamp({"denied_half": "committer"})],
		"commit-unplaced": false,
	}}
	v.verdict == "commit name wrong"
}

# Nothing judged (another surface, `config lint`'s sweep): an empty array and
# not unplaced, so the module admits rather than faulting (CLOUD-2999).
test_a_call_nothing_judged_is_admitted if {
	count(violation) == 0 with input as {"call": {"commit-stamp": [], "commit-unplaced": false, "programs": [{"name": "git", "subcommand": "commit"}]}}
}

# An engine older than the fact sends no key: nothing is judged, never refused.
test_an_absent_fact_admits_a_commit if {
	count(violation) == 0 with input as {"call": {"programs": [{"name": "git", "subcommand": "commit"}]}}
}
