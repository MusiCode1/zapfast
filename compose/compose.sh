#!/usr/bin/env bash
# Builds the Hebrew edition's source tree in a clone of crmne/zapfast:
# upstream main, then each open pull request in prs.txt merged in order,
# then the patches in patches/. Conflicts between the pull requests are
# resolved from rr-cache/ (git rerere); a conflict it does not know stops
# the run, so the edition never builds from a half-merged tree.
#
# Usage: compose.sh <clone of crmne/zapfast on main> <notes file to write>
# Needs gh, signed in or with GH_TOKEN, to read the pull requests' state.
set -euo pipefail

here=$(cd -- "$(dirname -- "$0")" && pwd)
src=$1
notes=$(realpath -m -- "$2")
upstream=crmne/zapfast

cd "$src"
git config user.name "zapfast-he"
git config user.email "zapfast-he@users.noreply.github.com"
git config rerere.enabled true
git config rerere.autoupdate true
rr=$(git rev-parse --git-common-dir)/rr-cache
mkdir -p "$rr"
cp -R "$here/rr-cache/." "$rr/"

{
  echo "Upstream \`main\`: [\`$(git rev-parse --short=10 HEAD)\`](https://github.com/$upstream/commit/$(git rev-parse HEAD))"
  echo
  echo "Pull requests:"
  echo
} > "$notes"

while read -r pr _; do
  [[ -z $pr || $pr == \#* ]] && continue
  read -r state merged title < <(gh api "repos/$upstream/pulls/$pr" \
    --jq '[.state, (.merged_at != null), .title] | @tsv')
  if [[ $state != open ]]; then
    # Closed, or merged (often squashed): its changes are in main or gone.
    echo "::warning::#$pr is $state (merged: $merged); left out"
    echo "- #$pr $title: closed (merged: $merged), not merged here" >> "$notes"
    continue
  fi
  git fetch --quiet origin "pull/$pr/head:refs/he/pr-$pr"
  head=$(git rev-parse --short=10 "refs/he/pr-$pr")
  if ! git merge --no-ff --quiet -m "Merge #$pr $title" "refs/he/pr-$pr"; then
    left=$(git diff --name-only --diff-filter=U)
    if [[ -n $left ]]; then
      echo "::error::#$pr conflicts in a way rr-cache does not resolve:"
      echo "$left"
      exit 1
    fi
    git commit --quiet --no-edit
    echo "#$pr: conflicts resolved from rr-cache"
  fi
  echo "- #$pr $title ([\`$head\`](https://github.com/$upstream/pull/$pr/commits/$(git rev-parse "refs/he/pr-$pr")))" >> "$notes"
done < "$here/prs.txt"

shopt -s nullglob
patches=("$here"/patches/*.patch)
for patch in "${patches[@]}"; do
  git apply --3way --whitespace=nowarn "$patch"
done
if ((${#patches[@]})); then
  git commit --quiet -am "Hebrew edition patches"
fi
{
  echo
  echo "Local patches: $(cd "$here/patches" && ls -- *.patch | tr '\n' ' ')"
} >> "$notes"
echo "Composed $(git rev-parse --short=10 HEAD)"
