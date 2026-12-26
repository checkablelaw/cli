#!/usr/bin/env bash
# Builds check with build.sh in two folders, each with its own Cargo home, and compares the bytes.
# Needs the Rust that release.yml pins, with the target, and musl-gcc.
set -euo pipefail
cd "$(dirname "$0")/.."

target=x86_64-unknown-linux-musl
export CC_x86_64_unknown_linux_musl=musl-gcc
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

for folder in one another/folder; do
  mkdir -p "$work/$folder/checkout"
  git ls-files -z --cached --others --exclude-standard | tar c --null -T - | tar x -C "$work/$folder/checkout"
  CARGO_HOME=$work/$folder/cargo "$work/$folder/checkout/.github/build.sh" "$target"
done

one=$work/one/checkout/target/$target/release/check
another=$work/another/folder/checkout/target/$target/release/check
sha256sum "$one" "$another"
cmp "$one" "$another" || { echo "FAIL another folder gives other bytes"; exit 1; }
echo "ok   two folders give the same bytes"
if grep -qaF -e "$work" -e "$HOME/" "$one"; then
  echo "FAIL the binary names a folder of this machine"
  exit 1
fi
echo "ok   the binary names no folder of this machine"
