#!/usr/bin/env bash
# Built once by gix-testtools (CLOUD-3135); read by git::tests::resolves_the_root_from_a_nested_subdirectory.
set -eu -o pipefail

git init -q
mkdir -p sub/dir
