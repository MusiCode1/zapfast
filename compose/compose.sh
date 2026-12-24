#!/usr/bin/env bash
# Builds the Hebrew edition's source tree in a clone of crmne/zapfast:
# upstream main, then each pull request in prs.txt that main does not have
# yet merged in order, then the patches in patches/, then fastframe-fonts with
# the patches in fastframe/. Conflicts, between the pull requests or with
# main, are resolved from rr-cache/ (git rerere); a conflict it does not know
# stops the run, so the edition never builds from a half-merged tree. Where
# the merged code clashes without a conflict, such as one function added by
# both sides, a patch in patches/ fixes it.
#
# Usage: compose.sh <clone of crmne/zapfast on main> <notes file to write>
# Needs gh, signed in or with GH_TOKEN, to read the pull requests' state,
# and cargo.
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

# crmne often takes a pull request in by hand: its changes land on main as a
# commit of his own titled "... (#N)", or "(#N, #M)", and the request stays
# open, or is closed unmerged, hours later. Merging it again would conflict
# with what main has, or add it twice. The commit naming #N, if any.
main=$(git rev-parse HEAD)
landed_as() {
  local re='\((#[0-9]+, )*#'"$1"'(, #[0-9]+)*\)$' found
  found=$(git log --format=%s "$main" | grep -E -- "$re" || true)
  echo "${found%%$'\n'*}"
}

landed=()
while read -r pr _; do
  [[ -z $pr || $pr == \#* ]] && continue
  read -r state merged title < <(gh api "repos/$upstream/pulls/$pr" \
    --jq '[.state, (.merged_at != null), .title] | @tsv')
  commit=$(landed_as "$pr")
  if [[ $merged == true || -n $commit ]]; then
    how=${commit:+as \"$commit\"}
    echo "::warning::#$pr is in main ${how:-by a merge}; left out"
    echo "- #$pr $title: in \`main\` ${how:-by a merge}, not merged here" >> "$notes"
    landed+=("#$pr")
    continue
  fi
  if [[ $state != open ]]; then
    # Neither merged nor named by a commit on main: its changes would be
    # missing from the edition without a word.
    echo "::error::#$pr was closed unmerged, and no commit on main names it; take it out of compose/prs.txt or put its replacement there"
    exit 1
  fi
  git fetch --quiet origin "pull/$pr/head:refs/he/pr-$pr"
  head=$(git rev-parse --short=10 "refs/he/pr-$pr")
  if ! git merge --no-ff --quiet -m "Merge #$pr $title" "refs/he/pr-$pr"; then
    left=$(git diff --name-only --diff-filter=U)
    if [[ -n $left ]]; then
      echo "::error::#$pr conflicts in a way rr-cache does not resolve:"
      echo "$left"
      if ((${#landed[@]})); then
        echo "In main already: ${landed[*]}. A pull request built on one of them still carries its commits."
      fi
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

# fastframe-fonts at the tag Cargo.toml pins, with the patches in
# fastframe/, packaged as a crate of its own (its workspace settings
# written out) into he-vendor/ and patched in for crmne/fastframe's. A patch
# that no longer applies, or a Cargo.toml that no longer pins a tag, stops
# the run. Any recent cargo packages it: the toolchain fastframe pins is not
# needed, so the runner's stable is used rather than downloading it.
ff_patches=("$here"/fastframe/*.patch)
if ((${#ff_patches[@]})); then
  fastframe=https://github.com/crmne/fastframe
  tag=$(sed -nE "s|^fastframe-fonts = \{ git = \"$fastframe\", tag = \"([^\"]+)\".*|\1|p" Cargo.toml)
  if [[ -z $tag ]]; then
    echo "::error::Cargo.toml no longer pins fastframe-fonts to a $fastframe tag; update compose/fastframe"
    exit 1
  fi
  work=$(mktemp -d)
  git clone --quiet --depth 1 --branch "$tag" "$fastframe.git" "$work/fastframe"
  for patch in "${ff_patches[@]}"; do
    git -C "$work/fastframe" apply --index --whitespace=nowarn "$patch"
  done
  (cd "$work/fastframe" && RUSTUP_TOOLCHAIN=stable CARGO_TARGET_DIR="$work/target" \
    cargo package --quiet -p fastframe-fonts --no-verify --allow-dirty)
  tar xzf "$work"/target/package/fastframe-fonts-*.crate -C "$work"
  mkdir -p he-vendor
  mv "$work"/fastframe-fonts-[0-9]* he-vendor/fastframe-fonts
  cat >> Cargo.toml <<EOF

# The Hebrew edition's fastframe-fonts: crmne/fastframe $tag with the patches
# in zapfast-he's compose/fastframe, vendored by compose/compose.sh.
[patch."$fastframe"]
fastframe-fonts = { path = "he-vendor/fastframe-fonts" }
EOF
  # Writes the patch into Cargo.lock and leaves every other package as it is.
  RUSTUP_TOOLCHAIN=stable cargo metadata --quiet --format-version 1 > /dev/null
  git add -- he-vendor/fastframe-fonts Cargo.toml Cargo.lock
  git commit --quiet -m "Hebrew edition: fastframe-fonts $tag with patches"
  echo "fastframe-fonts: $tag with $(cd "$here/fastframe" && ls -- *.patch | tr '\n' ' ')" >> "$notes"
fi
echo "Composed $(git rev-parse --short=10 HEAD)"
