#MUTANT-SUITE crates/batten/tests/it/preapprove.rs
#MUTANT noproxy-unseen|s@^\tword in {"--noproxy", "--no-proxy"}$@\tword == "--never"@|a_proxy_bypass_in_a_cloud_container_is_refused
# In a Claude Code cloud session, a call never goes around the agent proxy
# (CLOUD-2904).
#
# The session's container reaches the network through an agent proxy that adds
# the session's own credential to every request it carries: for the forge, the
# organization's App credential, on the repositories attached to the session.
# Going around it — `curl --noproxy`, `env -u HTTPS_PROXY`, a `NO_PROXY` naming
# the forge — still reaches the forge, so nothing fails at once: the request
# arrives UNAUTHENTICATED, on a 60-an-hour allowance shared by every reader of
# the container's address. Measured 18 Dec: one session's probes around the
# proxy spent that allowance, and every forge read after them answered 403
# until the hour turned, its own recording run included.
#
# NO CONDITION OF ITS OWN: the `claude-code-cloud` preset as a whole is in
# force only where it detects a Claude Code cloud session
# (`Manifest::activation`), so this module never asks where it runs. On a
# developer's machine, or a disposable host under another harness, the preset
# loads none of its rows.
#
# ONE OF THE PRESET'S RULES, ENABLED BY ITS OWN ROW (`proxy route skipped`):
# the loader gives each of a preset's rows at one scope the modules raising its
# id (`policy::share_among_siblings`), so this verdict and `plan write refused`
# each have their own row and severity.
#
# A PRESET, SO THE SPELLINGS ARE INLINE (`rules/policy-modules.md`): a
# `[[pattern]]` row is consumer config a preset cannot read.
package batten.claude_code_cloud.egress

import rego.v1

rules contains "proxy route skipped"

violation contains {
	"rule": "proxy route skipped",
	"verdict": "proxy route skipped",
	"subjects": [{"artifact": concat(" ", segment.words)}],
	"counted": true,
} if {
	input.call.event == "pre-tool"
	input.call.tool == "Bash"
	some segment in input.call.segments
	bypasses(segment.words)
}

# A client told to skip the proxy for this request.
bypasses(words) if {
	some word in words
	word in {"--noproxy", "--no-proxy"}
}

# The proxy variable removed from a program's environment.
bypasses(words) if {
	some i, word in words
	word in {"-u", "--unset", "unset"}
	words[i + 1] in proxy_names
}

# The proxy variable emptied by an assignment.
bypasses(words) if {
	some word in words
	some name in proxy_names
	word == concat("", [name, "="])
}

# The forge named in the proxy's exclusion list.
bypasses(words) if {
	some word in words
	some name in {"NO_PROXY", "no_proxy"}
	startswith(word, concat("", [name, "="]))
	contains(word, "github")
}

proxy_names := {"HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"}

# ─── load-time tier ─────────────────────────────────────────────────────────

shell_call(words) := {"call": {
	"event": "pre-tool",
	"tool": "Bash",
	"command": concat(" ", words),
	"segments": [{"words": words}],
}}

# One case per spelling, each `with` at the top of its body: a `with` inside
# `every` is a nested query, which leaves bytecode for the interpreter.
proxy_route_refused if "proxy route skipped" in {v.rule | some v in violation}

test_a_noproxy_flag_is_refused if {
	proxy_route_refused with input as shell_call(["curl", "-s", "--noproxy", "*", "https://api.github.com/rate_limit"])
}

test_a_no_proxy_flag_is_refused if {
	proxy_route_refused with input as shell_call(["wget", "--no-proxy", "https://api.github.com"])
}

test_an_unset_proxy_variable_is_refused if {
	proxy_route_refused with input as shell_call(["env", "-u", "HTTPS_PROXY", "curl", "https://api.github.com"])
}

test_a_shell_unset_is_refused if {
	proxy_route_refused with input as shell_call(["unset", "https_proxy"])
}

test_an_emptied_proxy_variable_is_refused if {
	proxy_route_refused with input as shell_call(["HTTPS_PROXY=", "gh", "api", "user"])
}

test_the_forge_in_no_proxy_is_refused if {
	proxy_route_refused with input as shell_call(["NO_PROXY=api.github.com", "curl", "https://api.github.com"])
}

# A bypass in the SECOND command of a compound line is refused as surely as a
# bare one (CLOUD-857: a predicate over the first word of the line misses it).
test_a_bypass_after_a_cd_is_refused if {
	proxy_route_refused with input as {"call": {
		"event": "pre-tool",
		"tool": "Bash",
		"command": "cd /tmp && curl --noproxy * https://api.github.com",
		"segments": [{"words": ["cd", "/tmp"]}, {"words": ["curl", "--noproxy", "*", "https://api.github.com"]}],
	}}
}

test_a_proxied_read_is_left_alone if {
	not proxy_route_refused with input as shell_call(["curl", "-s", "https://api.github.com/rate_limit"])
}

test_another_unset_is_left_alone if {
	not proxy_route_refused with input as shell_call(["env", "-u", "GH_PAGER", "gh", "api", "user"])
}

test_a_local_no_proxy_is_left_alone if {
	not proxy_route_refused with input as shell_call(["NO_PROXY=localhost", "cargo", "test"])
}
