#!/usr/bin/env bash
# Built once by gix-testtools (CLOUD-3135); read by git::tests::a_ref_moved_after_the_instant_counts_at_its_prior_tip_and_a_created_one_at_none.
set -eu -o pipefail

git init -q
git commit -q --allow-empty -m "chore: a"
first=$(git rev-parse HEAD)
git commit -q --allow-empty -m "chore: b"
second=$(git rev-parse HEAD)
git -c core.logAllRefUpdates=false update-ref refs/remotes/origin/moved "$first"
git update-ref --create-reflog -m move refs/remotes/origin/moved "$second"
git update-ref --create-reflog -m create refs/remotes/origin/created "$second"
git tag first "$first"
