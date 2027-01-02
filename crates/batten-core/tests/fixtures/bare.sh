#!/usr/bin/env bash
# Built by gix-testtools (CLOUD-3135); read by git::tests::a_bare_repository_is_a_usage_error.
set -eu -o pipefail

git init -q --bare
