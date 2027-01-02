#!/usr/bin/env bash
# Three commits, each tagged: a release, then a pre-release and a dev build's
# tag on one commit, then the next release. Built once by gix-testtools and
# read by `git::tests::the_previous_release_tag_skips_a_nearer_dev_or_pre_release_tag`.
set -eu -o pipefail

git init -q
git commit -q --allow-empty -m one
git tag v1.0.0
git commit -q --allow-empty -m two
git tag v1.1.0-rc.1
git tag 0.0.221-dev.pr1.20261124T050057Z+3f9c2a1b7d04
git commit -q --allow-empty -m three
git tag v1.1.0
