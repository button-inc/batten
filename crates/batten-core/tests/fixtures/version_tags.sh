#!/usr/bin/env bash
# Built once by gix-testtools (CLOUD-3135); read by git::tests::the_newest_version_tag_is_compared_numerically.
set -eu -o pipefail

git init -q
git commit -q --allow-empty -m first
for tag in v1.9.0 v1.10.0 v0.99 release vnext; do git tag "$tag"; done
