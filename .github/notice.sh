#!/usr/bin/env bash
# Rewrites the last part of NOTICE: the licence texts of every crate in a release binary, copied from the crates' own
# files at the versions in Cargo.lock. Needs jq. crates/checkable-cli/tests/notice.rs tests the result.
set -euo pipefail
shopt -s inherit_errexit
export LC_ALL=C
cd "$(dirname "$0")/.."

heading='Licences of the crates in the check binary'
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

targets=$(sed -n 's/.*{ target: \([^,]*\),.*/\1/p' .github/workflows/release.yml)
test -n "$targets"
for target in $targets; do
  cargo tree --locked -p checkable-cli -e normal,no-proc-macro --prefix none --target "$target"
done | awk '{ sub(/^v/, "", $2); print $1 " " $2 }' | sort -u > "$work/built-in"

cargo metadata --format-version 1 --locked |
  jq -r '.packages[] | select(.source) | "\(.name) \(.version)\t\(.manifest_path | rtrimstr("/Cargo.toml"))"' |
  sort > "$work/locked"

while IFS=$'\t' read -r name folder; do
  grep -qxF "$name" "$work/built-in" || continue
  files=$(cd "$folder" && find . -type f \( -iname 'licen[cs]e*' -o -iname 'copying*' -o -iname 'copyright*' \
    -o -iname 'notice*' -o -iname 'unlicense*' \) ! -iname '*.rs' | sed 's/^\.\///' | sort)
  if [ -z "$files" ]; then
    echo "$name brings no licence text of its own" >&2
    exit 1
  fi
  while read -r file; do
    text=$(sha256sum < "$folder/$file" | cut -d ' ' -f 1)
    [ -f "$work/$text.users" ] || { echo "$text" >> "$work/texts"; cp "$folder/$file" "$work/$text"; }
    echo "  $name: $file" >> "$work/$text.users"
  done <<< "$files"
done < "$work/locked"

line=$(printf '=%.0s' {1..80})
{
  printf '%s\n\n' "$(sed "/^$heading\$/,\$d" NOTICE)"
  echo "$heading"
  echo
  echo "The check binaries of a release contain the crates below, by other authors. Each"
  echo "text is copied unchanged from the files named above it. Where a crate offers a"
  echo "choice of licences, all of its texts are here."
  while read -r text; do
    printf '\n%s\n' "$line"
    cat "$work/$text.users"
    printf '%s\n\n' "$line"
    # The substitution drops the empty lines at the end, so that every text ends alike.
    printf '%s\n' "$(cat "$work/$text")"
  done < "$work/texts"
} > "$work/NOTICE"
cat "$work/NOTICE" > NOTICE
