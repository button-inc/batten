#!/usr/bin/env bash
# Built by gix-testtools (AU11); read by git::tests::show_fixture's cases.
# One file committed on `main` by real git, so `show` is never judged against
# a repository the crate's own writer made. $1 is the path, $2 its contents as
# printf escapes, so non-UTF-8 bytes travel exactly.
set -eu -o pipefail

git init -q -b main
git config user.name fixture
git config user.email fixture@example.invalid
printf %b "$2" >"$1"
git add -- "$1"
git commit -q -m fixture
