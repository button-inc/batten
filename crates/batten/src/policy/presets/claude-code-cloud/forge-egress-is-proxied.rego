#MUTANT-SUITE crates/batten/tests/it/preapprove.rs
#MUTANT host-unread|s@^\tinput.call.host == "disposable"$@\ttrue@|a_proxy_bypass_on_a_machine_is_left_alone
#MUTANT noproxy-unseen|s@^\tword in {"--noproxy", "--no-proxy"}$@\tword == "--never"@|a_proxy_bypass_in_a_cloud_container_is_refused
# In a hosted container, a call never goes around the agent proxy (CLOUD-2904).
#
# A harness's cloud container reaches the network through an agent proxy that
# adds the session's own credential to every request it carries: for the forge,
# the organization's App credential, on the repositories attached to the session.
# Going around it — `curl --noproxy`, `env -u HTTPS_PROXY`, a `NO_PROXY` naming
# the forge — still reaches the forge, so nothing fails at once: the request
# arrives UNAUTHENTICATED, on a 60-an-hour allowance shared by every reader of
# the container's address. Measured 18 Dec: one session's probes around the
# proxy spent that allowance, and every forge read after them answered 403
# until the hour turned, its own recording run included.
#
# THE HOST DECIDES, NEVER THE COMMAND: `input.call.host` is detected from the
# harness's own statement that it runs hosted (`environment::host`,
# CLOUD-2709), so on a developer's machine — where a proxy, if any, is theirs
# and a personal token is the route — nothing here fires.
#
# A PRESET, SO THE SPELLINGS ARE INLINE (`rules/policy-modules.md`): a
# `[[pattern]]` row is consumer config a preset cannot read.
package batten.claude_code_cloud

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
	input.call.host == "disposable"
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

shell_call(host, words) := {"call": {
	"event": "pre-tool",
	"tool": "Bash",
	"host": host,
	"command": concat(" ", words),
	"segments": [{"words": words}],
}}

test_each_way_around_the_proxy_is_refused_in_a_container if {
	every words in [
		["curl", "-s", "--noproxy", "*", "https://api.github.com/rate_limit"],
		["wget", "--no-proxy", "https://api.github.com"],
		["env", "-u", "HTTPS_PROXY", "curl", "https://api.github.com"],
		["unset", "https_proxy"],
		["HTTPS_PROXY=", "gh", "api", "user"],
		["NO_PROXY=api.github.com", "curl", "https://api.github.com"],
	] {
		"proxy route skipped" in {v.rule | some v in violation} with input as shell_call("disposable", words)
	}
}

test_the_same_calls_on_a_machine_are_left_alone if {
	every words in [
		["curl", "--noproxy", "*", "https://api.github.com"],
		["env", "-u", "HTTPS_PROXY", "curl", "https://api.github.com"],
	] {
		count(violation) == 0 with input as shell_call("machine", words)
	}
}

test_a_proxied_call_is_left_alone if {
	every words in [
		["curl", "-s", "https://api.github.com/rate_limit"],
		["env", "-u", "GH_PAGER", "gh", "api", "user"],
		["NO_PROXY=localhost", "cargo", "test"],
	] {
		count(violation) == 0 with input as shell_call("disposable", words)
	}
}
