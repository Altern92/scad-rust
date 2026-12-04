#!/usr/bin/env bash
# Verify the release oracle from a local Git repository containing its pinned commit.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repository="$(cd "${1:?usage: verify.sh <oracle Git repository>}" && pwd)"
commit="$(cat "$here/commit.txt")"
[[ "$(git -C "$repository" rev-parse "${commit}^{commit}")" == "$commit" ]]
actual="$(git -C "$repository" archive --format=tar "$commit" | shasum -a 256)"
[[ "${actual%% *}" == "$(cat "$here/archive.sha256")" ]]

while IFS=$'\t' read -r category expected path; do
    [[ "$category" == category ]] && continue
    actual="$(git -C "$repository" show "$commit:$path" | shasum -a 256)"
    if [[ "${actual%% *}" != "$expected" ]]; then
        printf 'SHA-256 mismatch: %s\n' "$path" >&2
        exit 1
    fi
done <"$here/source.tsv"

(cd "$here" && shasum -a 256 -c oracle_env.sha256)
printf 'Verified oracle %s (%s source entries)\n' "$commit" "$(awk 'END{print NR-1}' "$here/source.tsv")"
