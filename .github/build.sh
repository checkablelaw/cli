#!/usr/bin/env bash
# Builds check as a release does, with the Rust that release.yml pins. build.sh <target>
set -euo pipefail
cd "$(dirname "$0")/.."

rust=$(sed -n 's/^ *toolchain: "\(.*\)"$/\1/p' .github/workflows/release.yml | sort -u)
commit=$(rustc "+$rust" -vV | sed -n 's/^commit-hash: //p')
library=$(rustc "+$rust" --print sysroot)/lib/rustlib/src/rust

# Panic messages name source files by their full path, so without this every folder and machine gives other bytes.
# rustc itself calls the library /rustc/<commit>, but only when the toolchain has no rust-src.
separator=$'\x1f'
flags=--remap-path-prefix=$PWD=/checkable-cli
flags+=$separator--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo
flags+=$separator--remap-path-prefix=$library=/rustc/$commit
export CARGO_ENCODED_RUSTFLAGS=$flags

cargo "+$rust" build --release --locked --target "$1"
