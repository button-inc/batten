#!/usr/bin/env bash
# One history for since::tests, built once by gix-testtools (CLOUD-3135):
# main holds a-b-c-d, each commit adding the file it is named for and tagged
# with it; `other` branches at a and holds x, which main never reaches.
set -eu -o pipefail

git init -q -b main
for file in a b c d; do
	echo "$file" >"$file"
	git add "$file"
	git commit -q -m "$file"
	git tag "$file"
	if [[ "$file" = a ]]; then
		git checkout -q -b other
		echo x >x
		git add x
		git commit -q -m x
		git tag x
		git checkout -q main
	fi
done
