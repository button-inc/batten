# The slow-test ban, and the ratchet that walks it down (CLOUD-1571 follow-on).
#
# WHAT ENFORCES THE BAN IS NOT THIS MODULE. `.config/nextest.toml` declares
# `slow-timeout = { period, terminate-after }`; nextest marks a case slow at
# `period` and KILLS it at `period x terminate-after`, reporting TIMEOUT, and a
# TIMEOUT is a failure because `on-timeout` defaults to "fail". That is the ban,
# in the runner, on every local run and in CI. Measured on this tree before this
# module was written: a case run under a 50ms period reported `TERMINATING`, then
# `TIMEOUT`, then `error: test run failed`, exit 100.
#
# THIS MODULE ONLY REFUSES WEAKENING IT. The split matters. A gate that
# re-derived per-case durations would be the instrument this repository has
# already refused twice — `mise-tasks/suite-bench-check.sh` records that a
# duration gate "would be red on every second run and would be bypassed within a
# day", and CLOUD-1419 wrote an aggregate ratchet and withdrew it in the same
# branch because its first firing was on the change that improved the thing it
# guarded. The runner's timeout has neither problem, so the honest division is:
# nextest measures and decides, batten guards the declaration.
#
# IT GATES THE KILL THRESHOLD, NOT THE PERIOD, AND THE FIRST VERSION GOT THAT
# WRONG. That version bounded `period` alone — which is only when a case is
# MARKED slow. `terminate-after` is the multiplier that decides when it is
# actually killed, so `period = "10s"` with `terminate-after = 10000` passed the
# gate while banning nothing at all. The bound has to be on the product, because
# the product is what refuses a test.
#
# THE CEILING IS A LITERAL HERE, exactly as `perf-assert.rego` holds its budgets.
# A `policy/*.rego` module IS consumer config, so a number is at home in it;
# non-negotiable rule 1 scopes to `crates/batten`. `rules/policy-modules.md`
# refuses a threshold spelled as a `[[pattern]]` row for the opposite reason —
# arithmetic is not a concept with one spelling — and this is not that.
#
# THE CEILINGS ARE "NEVER ABOVE", NOT "ALWAYS EXACTLY". `flag_ceiling_ms` (10ms)
# bounds the period that FLAGS a case slow and `ceiling_ms` (10s) the threshold
# that KILLS one (CLOUD-2904, operator ruling 11 Dec). Lowering either in
# `.config/nextest.toml` is free; raising either is refused.
#
# THE RATCHET IS ON THE FLAG, AND THIS MODULE HOLDS ITS ANCHOR. How many cases the
# period flags is committed at `bench/suites/FLAGGED`, and `batten record suites`
# (step `test:cargo-flagged`) exits 2 when a run flags more. This module refuses a
# tree without that file, because a run with nothing to compare against passes
# any count. A flag period above 10ms is the other way to loosen the ratchet —
# fewer cases flagged, none faster — so it is refused here too.
#
# THE PREVIOUS DAY-ONE CEILING (1200s kill, 10s flag) was a runaway guard that
# promised to walk down and never did. A suite meant to run in seconds has no
# case that needs 10s; one that does is the defect the kill names.
#
# NO INLINE REGEX, AND THE PARSE IS STRING BUILTINS ONLY. An inline pattern is
# refused at load and this is not a concept the `[[pattern]]` registry should
# carry, so both halves are read by splitting the line.
#
# AND AN UNREADABLE DECLARATION REFUSES RATHER THAN PASSING, which is the
# direction that matters. nextest accepts `2m` as well as `10ms` and `10s`; it
# would leave `to_number` undefined, the comparison unreachable, and the gate
# silently green over a bound nobody is enforcing. So the absent, the
# unterminated and the unreadable are ONE class — every one of them means no ban
# is in force that this gate can vouch for.
#MUTANT-SUITE policy:policy/nextest-slow.rego
#MUTANT unterminated-override-admitted|s@^\tsome i in slow_timeout_at$@\tsome i in slow_timeout_at; contains(lines[i], "terminate-after")@|test_a_threads_required_override_citing_no_row_is_refused
#MUTANT ceiling-may-rise|s@^\tkill > ceiling_ms$@\tfalse@|test_a_flag_period_above_10ms_is_refused
#MUTANT flag-may-rise|s@^\tperiod > flag_ceiling_ms$@\tfalse@|test_a_flag_period_above_10ms_is_refused
#MUTANT flag-count-unread|s@^\ttrim_space(line) != ""$@\tfalse@|test_a_kill_threshold_below_the_ceiling_is_clean
#MUTANT declaration-unread|s@^lines := input.tree.lines\[config\]$@lines := []@|test_an_absent_config_is_refused
#MUTANT override-reason-unread|s@^\tnot filed(i)$@\ttrue@|test_an_override_that_cites_a_row_is_clean
#MUTANT multiplier-ignored|s@^\tkill := period \* multiplier$@\tkill := period@|test_a_small_period_with_a_large_multiplier_is_refused
#MUTANT retry-admitted|s@^\tretry_key(key_of(line))$@\tfalse@|test_a_retry_declaration_is_refused
#MUTANT scheduling-override-unread|s@^\tkey_of(line) in scheduling_keys$@\tfalse@|test_an_override_citing_no_row_is_refused
#MUTANT citation-window-widened|s@^\t\tstartswith(trim_space(lines\[k\]), "#")$@\t\ttrue@|test_a_citation_in_an_earlier_section_does_not_file_an_override
#
# The first, second and fourth rows named `test_` rules of this module, which
# `mutate` cannot run: a Rust suite is a libtest filter, so each named no case
# and swept as a filter fault. They name the engine tier's cases now (CLOUD-2059).
#
# THE THIRD MUTATION EMPTIES THE LINE WALK rather than negating a conjunct, for
# `landing-roster-guarded`'s reason: emptying it makes the declaration
# unreachable, which reddens the PASS case over the real committed file. The
# fourth is the one the first version of this module could not have: dropping the
# multiplier restores the period-only bound, which is precisely the hole that
# shipped, and it reddens the case where a large `terminate-after` carries the
# kill past the ceiling while the period stays small.

# METADATA
# description: |
#   Bound to the TREE surface: this row is `scope = "tree"`, so it reads
#   `input.tree` and never the mediated call.
#   THIS BLOCK IS YAML AND MUST STAY THE LAST COMMENT BLOCK BEFORE `package`.
# schemas:
#   - input: schema["policy-input.schema"]
package batten.nextest_slow

import rego.v1

rules contains "suite bind missing"

rules contains "bound edit refused"

rules contains "waiver file missing"

rules contains "suite retry refused"

# The runner's committed configuration. A consumer path in a consumer module,
# which is where non-negotiable rule 1 puts it.
config := ".config/nextest.toml"

# The ceilings, in MILLISECONDS so `10ms x 1000` compares exactly (CLOUD-2904,
# operator ruling 11 Dec): a case is FLAGGED slow at 10ms and KILLED at 10s. The
# kill is `period x terminate-after`, never the period alone; the flag is the
# period. Lowering either in `.config/nextest.toml` is free.
ceiling_ms := 10000

flag_ceiling_ms := 10

# The committed count of flagged cases `batten record suites` ratchets against.
flagged_count := "bench/suites/FLAGGED"

# The committed runner config, by line index — the index is load-bearing, because
# which SECTION a `slow-timeout` sits under is what says whether it is the default
# bound or a named exception.
lines := input.tree.lines[config]

# The nearest section header at or before `i`. A TOML file is ordered, so the last
# header before a line is the table that line belongs to; there is no other way to
# tell a `[profile.default]` value from a `[[profile.default.overrides]]` one when
# reading lines.
section(i) := header if {
	before := [j |
		some j, line in lines
		j < i
		startswith(trim_space(line), "[")
	]
	count(before) > 0
	header := trim_space(lines[max(before)])
}

# A non-comment `slow-timeout` line, whatever it declares.
slow_timeout_at contains i if {
	some i, line in lines
	not startswith(trim_space(line), "#")
	contains(line, "slow-timeout")
}

# A `slow-timeout` line carrying a period. Whether it also KILLS is
# `kill_seconds`'s question, not this one's: `period` alone only reports and it
# is `terminate-after` that kills, and `kill_seconds` reads the multiplier by
# splitting on that word, so a line without it yields no kill and refuses as
# unbounded. A `terminate-after` conjunct here was redundant for the default
# bound — no case could observe it — and for an override it was a HOLE, below.
terminating_at contains i if {
	some i in slow_timeout_at
	contains(lines[i], "period")
}

# THE DEFAULT BOUND: what every case is held to, and the only thing the ceiling
# speaks about.
terminating contains lines[i] if {
	some i in terminating_at
	section(i) == "[profile.default]"
}

# AN EXCEPTION: a per-test override. The ceiling deliberately does NOT reach these
# — bounding them by the default's number would make the exception mechanism
# unusable, and a gate that forbids the sanctioned escape is the shape that gets
# switched off. What they owe instead is a filed reason, below.
#
# EVERY `slow-timeout` OVERRIDE, TERMINATING OR NOT. Read through a
# `terminate-after` conjunct, an override declaring only a period was no override
# at all: it lifted the kill for its tests — nextest kills nothing without a
# multiplier — and owed no reason, so the least bounded exception was the one this
# gate never asked about.
override_at contains i if {
	some i in slow_timeout_at
	startswith(section(i), "[[profile.default.overrides]]")
}

# The index of the section header line `i` belongs to.
header_of(i) := max([j |
	some j, line in lines
	j < i
	startswith(trim_space(line), "[")
])

# An override whose section is preceded by an UNBROKEN comment block citing a
# tracker row. The rationale for an exception is prose, and prose is the point —
# an exception nobody explained is the thing this refuses.
#
# THE BLOCK DIRECTLY ABOVE ITS OWN HEADER, NOT A LINE WINDOW (CLOUD-2059). A
# 30-line window let a row cited for a DIFFERENT section file this one: the
# override this repository carried until CLOUD-2059 had no comment of its own and
# read as filed only through another section's citation.
filed(i) if {
	h = header_of(i)
	some j, line in lines
	j < h
	contains(line, "CLOUD-")
	every k in numbers.range(j, h - 1) {
		startswith(trim_space(lines[k]), "#")
	}
}

# A non-comment `key = value` line's key.
key_of(line) := trim_space(split(line, "=")[0]) if {
	not startswith(trim_space(line), "#")
	contains(line, "=")
}

retry_key(key) if key == "retries"

# A RETRY, anywhere in the file: a profile's or an override's. `retries = 0` is
# the default spelled out and retries nothing.
retry_at contains i if {
	some i, line in lines
	retry_key(key_of(line))
	trim_space(split(line, "=")[1]) != "0"
}

# The scheduling keys an override can set to give one case the machine, or a
# group of it. Each is an exception to how every other case is run, so each owes
# the same filed reason a slow-timeout override does.
scheduling_keys := {"threads-required", "test-group"}

scheduled_at contains i if {
	some i, line in lines
	key_of(line) in scheduling_keys
	startswith(section(i), "[[profile.")
}

# A declaration's quoted period, in milliseconds: `<digits>ms` or `<digits>s`.
# Undefined for any other unit (`2m`), which refuses below rather than passing.
period_ms(line) := ms if {
	quoted := split(line, "\"")
	count(quoted) > 1
	value := quoted[1]
	endswith(value, "ms")
	ms := to_number(trim_suffix(value, "ms"))
}

period_ms(line) := ms if {
	quoted := split(line, "\"")
	count(quoted) > 1
	value := quoted[1]
	endswith(value, "s")
	not endswith(value, "ms")
	ms := to_number(trim_suffix(value, "s")) * 1000
}

# The default bound's flag period, in milliseconds, on a TERMINATING line: a
# period with no `terminate-after` is already `suite bind missing`, and one
# refusal per defect is what the pointer contract asks.
flag_ms contains period_ms(line) if {
	some line in terminating
	contains(line, "terminate-after")
}

# The kill threshold in milliseconds: `period x terminate-after`, read with
# string builtins alone.
#
# Undefined where either half is not readable — a period in a unit `period_ms`
# does not convert, or a multiplier that is not an integer — which is deliberate
# and is what the `suite bind missing` arm below turns into a refusal, rather
# than letting `2m` leave the comparison unreachable and the gate green.
kill_ms contains kill if {
	some line in terminating
	period := period_ms(line)

	after := split(line, "terminate-after")
	count(after) > 1
	assigned := split(after[1], "=")
	count(assigned) > 1
	multiplier := to_number(trim_space(trim_suffix(trim_space(assigned[1]), "}")))

	kill := period * multiplier
}

# NO TERMINATING DECLARATION THIS GATE CAN READ.
#
# Absent, comment-only, missing `terminate-after`, or carrying a period in a unit
# this module cannot convert — one class, because every one of them means no ban
# is in force that can be vouched for. Refusing on an unreadable unit is the
# fail-closed direction: the alternative is a silently unreachable comparison.
violation contains {
	"rule": "suite bind missing",
	"verdict": "suite bind missing",
	"subjects": [{"path": config}],
} if {
	count(kill_ms) == 0
}

# NO COMMITTED FLAG COUNT, so the ratchet on the flag has nothing to hold a run
# to: `batten record suites` reads `bench/suites/FLAGGED` and passes any count
# when it is absent. Deleting the file is disarming the ratchet.
violation contains {
	"rule": "suite bind missing",
	"verdict": "suite bind missing",
	"subjects": [{"path": flagged_count}],
} if {
	not flag_committed
}

flag_committed if {
	some line in input.tree.lines[flagged_count]
	trim_space(line) != ""
}

# THE CEILING. A kill threshold above 10s is refused; below it is free.
violation contains {
	"rule": "bound edit refused",
	"verdict": "bound edit refused",
	"subjects": [{"path": config}],
} if {
	some kill in kill_ms
	kill > ceiling_ms
}

# AND THE FLAG. A period above 10ms flags fewer cases, which lowers the count the
# ratchet holds without making one case faster: it is the ratchet loosened.
violation contains {
	"rule": "bound edit refused",
	"verdict": "bound edit refused",
	"subjects": [{"path": config}],
} if {
	some period in flag_ms
	period > flag_ceiling_ms
}

# AN EXCEPTION NOBODY EXPLAINED. A per-test override is how a legitimately slow
# case keeps the ban in force everywhere else — but an override with no filed row
# behind it is just the ban switched off for whichever test was inconvenient, and
# it is the thing that rots.
violation contains {
	"rule": "waiver file missing",
	"verdict": "waiver file missing",
	"subjects": [{"path": config}],
} if {
	some i in override_at
	not filed(i)
}

# FLAKES ARE FIXED, NEVER RETRIED (CLOUD-2059). A retry turns a case that fails
# one run in three into a green suite, and the flake it hides is the one this
# repository's every recorded failure traced to: shared state, a clock, an order.
violation contains {
	"rule": "suite retry refused",
	"verdict": "suite retry refused",
	"subjects": [{"path": config}],
} if {
	count(retry_at) > 0
}

# A SCHEDULING EXCEPTION NOBODY EXPLAINED, on the same terms as a slow-timeout
# override: giving one case the whole machine serialises the run around it.
violation contains {
	"rule": "waiver file missing",
	"verdict": "waiver file missing",
	"subjects": [{"path": config}],
} if {
	some i in scheduled_at
	not filed(i)
}

deny contains finding if {
	some finding in violation
}

# --- the module's own tier ---------------------------------------------------
#
# These pin the PREDICATE. They cannot pin that the ENGINE builds the input the
# predicate reads — `with input as` fabricates the very shape the engine may be
# unable to produce — so `crates/batten/tests/it/nextest_slow.rs` runs the same
# questions over the compiled binary against the real committed file. Both tiers,
# per `rules/policy-modules.md`, and the second is not optional.

# Every fixture carries a committed flag count unless it says otherwise, so a
# case about the runner config fires only its own arm.
tree(lines) := {"tree": {"lines": object.union({"bench/suites/FLAGGED": ["0"]}, lines)}}

bare_tree(lines) := {"tree": {"lines": lines}}

armed := ["[profile.default]", "slow-timeout = { period = \"10ms\", terminate-after = 1000 }"]

report_only := ["[profile.default]", "slow-timeout = \"10s\""]

raised := ["[profile.default]", "slow-timeout = { period = \"30s\", terminate-after = 60 }"]

minutes := ["[profile.default]", "slow-timeout = { period = \"2m\", terminate-after = 3 }"]

commented := ["[profile.default]", "# slow-timeout = { period = \"10s\", terminate-after = 30 }"]

# THE PASS SIDE FIRST: without it every refusal below is satisfied by a module
# that refuses everything.
test_an_armed_declaration_at_the_ceiling_is_clean if {
	count(violation) == 0 with input as tree({".config/nextest.toml": armed})
}

# LOWERING IS FREE, which is the ratchet's whole asymmetry.
test_a_kill_threshold_below_the_ceiling_is_clean if {
	count(violation) == 0 with input as tree({".config/nextest.toml": [
		"[profile.default]",
		"slow-timeout = { period = \"5ms\", terminate-after = 4 }",
	]})
}

# `period` ALONE ONLY REPORTS. A declaration that marks a case slow and never
# kills it is not a ban, and must not read as one.
test_a_period_without_terminate_after_is_refused if {
	count(violation) == 1 with input as tree({".config/nextest.toml": report_only})
}

# THE HOLE THE FIRST VERSION SHIPPED WITH. A small period and a large multiplier
# carries the kill past the ceiling while the period alone stays well inside it —
# `10ms x 2000` is 20s. A gate bounding the period would pass this and ban nothing.
test_a_small_period_with_a_large_multiplier_is_refused if {
	count(violation) == 1 with input as tree({".config/nextest.toml": [
		"[profile.default]",
		"slow-timeout = { period = \"10ms\", terminate-after = 2000 }",
	]})
}

# THE FLAG HAS ITS OWN CEILING. A 20ms period kills at 2s, well inside the kill
# ceiling, and flags fewer cases: the ratchet loosened without a case sped up.
test_a_flag_period_above_10ms_is_refused if {
	some v in violation with input as tree({".config/nextest.toml": [
		"[profile.default]",
		"slow-timeout = { period = \"20ms\", terminate-after = 100 }",
	]})
	v.verdict == "bound edit refused"
}

# AND THE COMMITTED COUNT IS REQUIRED: without it the ratchet holds nothing.
test_an_absent_flag_count_is_refused if {
	some v in violation with input as bare_tree({".config/nextest.toml": armed})
	v.subjects[0].path == "bench/suites/FLAGGED"
	v.verdict == "suite bind missing"
}

test_a_kill_threshold_above_the_ceiling_is_refused if {
	count(violation) == 1 with input as tree({".config/nextest.toml": raised})
}

# A UNIT THIS MODULE CANNOT CONVERT REFUSES rather than leaving the comparison
# unreachable. `2m` is a legal nextest value and a silent hole without this.
test_a_period_in_an_unconvertible_unit_is_refused if {
	count(violation) == 1 with input as tree({".config/nextest.toml": minutes})
}

# A COMMENTED-OUT DECLARATION IS NOT A DECLARATION.
test_a_commented_declaration_does_not_arm_the_ban if {
	count(violation) == 1 with input as tree({".config/nextest.toml": commented})
}

# ABSENCE IS THE SAME CLASS: a tree with no runner config has no ban in force.
test_an_absent_config_is_refused if {
	count(violation) == 1 with input as tree({})
}

# THE POINTER IS THE FILE a reader opens (rule 4), and the class is the one the
# registry declares for it.
test_the_refusal_points_at_the_runner_config if {
	some v in violation with input as tree({".config/nextest.toml": raised})
	v.subjects[0].path == ".config/nextest.toml"
	v.verdict == "bound edit refused"
}

# --- the exception mechanism -------------------------------------------------

unfiled_override := [
	"[profile.default]",
	"slow-timeout = { period = \"10ms\", terminate-after = 1000 }",
	"",
	"[[profile.default.overrides]]",
	"filter = 'test(something_slow)'",
	"slow-timeout = { period = \"10s\", terminate-after = 120 }",
]

filed_override := [
	"[profile.default]",
	"slow-timeout = { period = \"10ms\", terminate-after = 1000 }",
	"",
	"# CLOUD-1641 owns making this case fast; deleting this row is its acceptance.",
	"[[profile.default.overrides]]",
	"filter = 'test(something_slow)'",
	"slow-timeout = { period = \"10s\", terminate-after = 120 }",
]

# AN EXCEPTION NOBODY EXPLAINED. The override is above the ceiling and that is
# FINE — the ceiling does not reach an override, deliberately. What is refused is
# that no row was cited for it.
test_an_override_citing_no_row_is_refused if {
	count(violation) == 1 with input as tree({".config/nextest.toml": unfiled_override})
	count(violation) == 1 with input as tree({".config/nextest.toml": unfiled_scheduling})
	count(violation) == 1 with input as tree({".config/nextest.toml": unfiled_unterminated})
}

# AN OVERRIDE THAT LIFTS THE KILL, citing nothing: a period and no
# `terminate-after` kills nothing for the tests it selects, so it owes a reason
# exactly as a terminating override does.
unfiled_unterminated := [
	"[profile.default]",
	"slow-timeout = { period = \"10ms\", terminate-after = 1000 }",
	"",
	"[[profile.default.overrides]]",
	"filter = 'test(something_heavy)'",
	"slow-timeout = { period = \"60s\" }",
]

# A SCHEDULING override (`threads-required`, `test-group`) citing no row is the
# same refusal, and the only shape that reaches the scheduling-key arm: the
# override above sets `slow-timeout`.
unfiled_scheduling := [
	"[profile.default]",
	"slow-timeout = { period = \"10ms\", terminate-after = 1000 }",
	"",
	"[[profile.default.overrides]]",
	"filter = 'test(something_heavy)'",
	"threads-required = 4",
]

# AND THE SAME OVERRIDE WITH A ROW IS CLEAN, which is what shows the refusal turns
# on the missing reason rather than on the override existing at all. Without this
# case the rule above is satisfied by a module that refuses every override.
test_an_override_that_cites_a_row_is_clean if {
	count(violation) == 0 with input as tree({".config/nextest.toml": filed_override})
}

# THE CEILING DOES NOT REACH AN OVERRIDE, stated as its own case because the first
# version conflated the two and refused the committed config: it bounded every
# `slow-timeout` line by the default's number, which makes the sanctioned
# exception mechanism unusable — the shape that gets a gate switched off.
test_an_override_above_the_ceiling_is_not_a_raise if {
	every v in violation {
		v.rule != "nextest-slow-raised"
	} with input as tree({".config/nextest.toml": filed_override})
}

# --- retries and scheduling exceptions (CLOUD-2059) ----------------------------

test_a_retry_declaration_is_refused if {
	some v in violation with input as tree({".config/nextest.toml": array.concat(armed, ["retries = 2"])})
	v.verdict == "suite retry refused"
}

test_a_retry_in_an_override_is_refused if {
	count(violation) == 1 with input as tree({".config/nextest.toml": array.concat(armed, [
		"",
		"# CLOUD-1641 owns this.",
		"[[profile.default.overrides]]",
		"filter = 'test(flaky)'",
		"retries = 3",
	])})
}

test_zero_retries_and_a_commented_retry_are_not_retries if {
	count(violation) == 0 with input as tree({".config/nextest.toml": array.concat(armed, ["retries = 0", "# retries = 2"])})
}

unfiled_threads := array.concat(armed, [
	"",
	"[[profile.default.overrides]]",
	"filter = 'test(alone)'",
	"threads-required = \"num-test-threads\"",
])

test_a_threads_required_override_citing_no_row_is_refused if {
	some v in violation with input as tree({".config/nextest.toml": unfiled_threads})
	v.verdict == "waiver file missing"
}

test_a_threads_required_override_cited_directly_above_is_clean if {
	count(violation) == 0 with input as tree({".config/nextest.toml": array.concat(armed, [
		"",
		"# CLOUD-1641: this case measures the whole machine.",
		"[[profile.default.overrides]]",
		"filter = 'test(alone)'",
		"threads-required = \"num-test-threads\"",
	])})
}

# A ROW CITED FOR ANOTHER SECTION DOES NOT FILE THIS ONE: a blank line ends the
# block, so the citation above `[profile.default]` is not this override's.
test_a_citation_in_an_earlier_section_does_not_file_an_override if {
	count(violation) == 1 with input as tree({".config/nextest.toml": array.concat(["# CLOUD-1641 owns the default."], unfiled_threads)})
}
