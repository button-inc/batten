#!/usr/bin/env bash
# Built once by gix-testtools (CLOUD-3135); read by
# land::tests::a_lap_starts_from_the_commit_it_verifies.
set -eu -o pipefail

git init -q -b b
git commit -q --allow-empty -m one
git tag lapped
git commit -q --allow-empty -m two
git update-ref refs/remotes/origin/b HEAD
git checkout -q --detach lapped
