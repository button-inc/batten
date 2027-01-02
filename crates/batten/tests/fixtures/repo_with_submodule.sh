#!/usr/bin/env bash
# Built once by gix-testtools (CLOUD-3135, task 47); copied per case by
# submodule::repo_with_submodule. A superproject on `main` holding two suites
# of its own and, at tests/bats, a submodule vendoring three more, committed
# as one `base` commit. The batten.toml every case judges it under is written
# here too, so the copy is the whole fixture.
set -eu -o pipefail

git init -q -b main inner
(
	cd inner
	mkdir -p nested
	printf '@test "inner one" {\n  true\n}\n' >one.bats
	printf '@test "inner two" {\n  true\n}\n' >two.bats
	printf '@test "inner three" {\n  true\n}\n' >nested/three.bats
	git add -A
	git commit -q -m "the vendored suite"
)

git init -q -b main super
cd super
mkdir -p tests/suite
cat >batten.toml <<'TOML'
version = 1

[[rule]]
id = "bats count dropped"
kind = "ratchet"
glob = "tests/**/*.bats"
pattern = "@test \""
direction = "non_decreasing"
base = "main"
severity = "deny"
TOML
printf '@test "own one" {\n  true\n}\n' >tests/own.bats
printf '@test "own two" {\n  true\n}\n' >tests/suite/deep.bats
git -c protocol.file.allow=always submodule add -q ../inner tests/bats
git add -A
git commit -q -m base
