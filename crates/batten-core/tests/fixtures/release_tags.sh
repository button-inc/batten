#!/usr/bin/env bash
# Built once by gix-testtools (CLOUD-3135); read by git::tests::the_newest_release_tag_skips_pre_releases_partials_and_tags_outside_v.
set -eu -o pipefail

git init -q
git commit -q --allow-empty -m first
for tag in v0.0.220 v0.0.221-dev.pr1.20261124T050057Z+3f9c2a1b7d04 v0.99 0.0.300; do git tag "$tag"; done
