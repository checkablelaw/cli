#!/usr/bin/env bash
# Rewrites the last part of NOTICE: the licence texts of all code by others in a release binary, copied from its own
# files. These are the crates at the versions in Cargo.lock, the standard library of the Rust that release.yml pins,
# with its crates, and musl. Then it searches the repository of every crate, at the commit it was published from, and
# writes to notice-upstream.tsv which licence files there NOTICE doesn't hold. Read that list: a file that belongs to
# code in the binary goes in upstream_files. Needs jq, rustup and the network. crates/checkable-cli/tests/notice.rs tests
# the result.
set -euo pipefail
shopt -s inherit_errexit
export LC_ALL=C
cd "$(dirname "$0")/.."

# The toolchain carries musl without its COPYRIGHT, so that file comes from musl's own release. The hash is the one of
# musl-1.2.3.tar.gz, from which Rust builds it.
musl=1.2.3
musl_sha256=7d5b0b6062521e4627e099e4c9dc8248d32a30285e959b7eecaa780cf8cfd4a4

# Files that a repository has and its crate leaves out: name, version, SHA-256, repository and tag or commit, file.
aws_lc=5.12.0
upstream_files="aws-lc-rs 1.19.0 38959e06d4e48e85ff548e145c944ea8094d227d8ce7fb8cdba0de478de128a5 aws/aws-lc-rs/v1.19.0 NOTICE
aws-lc $aws_lc f97c469fa666b51b3dae2e1530504a5ee73bbf47b980aa76746d26c271dd591d aws/aws-lc/v$aws_lc NOTICE
aws-lc $aws_lc 088d208b9d22530691f1e9406a85dd7f6f5a42e3cf23d3d6df6582408e3840f7 aws/aws-lc/v$aws_lc third_party/jitterentropy/jitterentropy-library/LICENSE
aws-lc $aws_lc 41c6380384dc6065456d01405ef0b43e5fe39ba1bccc4ec67801cc66142728e5 aws/aws-lc/v$aws_lc third_party/s2n-bignum/s2n-bignum-imported/LICENSE
aws-lc $aws_lc d4290ed64c2edd0fce1d84e3f9dfb2881240fe534def76b8cd29ed6af683e287 aws/aws-lc/v$aws_lc third_party/s2n-bignum/s2n-bignum-imported/NOTICE
winnow 1.0.5 472ecdadaee65c564f323a4fcb3f1ef21a23bd51dddb6d8d336f32122a680cd1 winnow-rs/winnow/21b3ab2535a675768a170a851efda83253b9eb21 COPYRIGHT
compiler_builtins 0.1.158 3823dda7cf046602f4b4e77ec8e227863dc4736037cc85bb33d9f19febe16bb7 rust-lang/compiler-builtins/a4c748f72a1dce652cc3e41c3a8425731bd1519a libm/LICENSE.txt
miniz_oxide 0.9.1 6f20fa7672b00e2e975c291df737cf227addf3ad32e36fef3fe0f416e4664d3d Frommi/miniz_oxide/4e582392df3a739d2b0dfd2c537dc33e8942be38 miniz/LICENSE
miniz_oxide 0.8.8 6f20fa7672b00e2e975c291df737cf227addf3ad32e36fef3fe0f416e4664d3d Frommi/miniz_oxide/f177ab233c9e38cec03f7b35b9e642246c893312 miniz/LICENSE"

heading='Licences of the code by others in the check binary'
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

fail() {
  echo "$1" >&2
  exit 1
}

# add <name and version> <folder> <file>...
add() {
  local name=$1 folder=$2 file text
  shift 2
  for file; do
    text=$(sha256sum < "$folder/$file" | cut -d ' ' -f 1)
    [ -f "$work/$text.users" ] || { echo "$text" >> "$work/texts"; cp "$folder/$file" "$work/$text"; }
    # check and the standard library can be built with the same version of a crate.
    grep -qsxF "  $name: $file" "$work/$text.users" || echo "  $name: $file" >> "$work/$text.users"
  done
}

# add_all <name and version> <folder>: every licence file in it
add_all() {
  local files
  files=$(cd "$2" && find . -type f \( -iname 'licen[cs]e*' -o -iname 'copying*' -o -iname 'copyright*' \
    -o -iname 'notice*' -o -iname 'unlicense*' \) ! -iname '*.rs' | sed 's/^\.\///' | sort)
  [ -n "$files" ] || fail "$1 brings no licence text of its own"
  mapfile -t files <<< "$files"
  add "$1" "$2" "${files[@]}"
}

# source_lines <folder>...: the lines of their source files without the comment marks. C++ is left out: only aws-lc-sys
# has it, as a TLS library that it doesn't build for check.
source_lines() {
  find "$@" -type f -regextype posix-extended -regex '.*\.(c|h|S|inc|pl|rs)' -print0 | sort -z |
    xargs -0 -r sed -E 's/^[^[:alnum:]]*//; s/[[:space:]*\/]*$//'
}

# add_holders <name and version> <folder>...: the copyright lines in its source files, since a licence file often doesn't
# name every holder. The mathematics of the standard library also has notices of Sun and FreeBSD, whose terms are in no
# licence file, so those are copied as a whole.
add_holders() {
  local name=$1 own=$work/holders/$1
  local lines="the copyright lines in its source files" notices="the notices in its source files"
  shift
  mkdir -p "$own"
  source_lines "$@" | grep -a '^Copyright ' | sort -u > "$own/$lines" || return 0
  add "$name" "$own" "$lines"
  [[ $name = compiler_builtins\ * ]] || return 0
  source_lines "$@" | awk '/^Copyright / { notice = "" } { notice = notice $0 "\n" }
    /(is preserved|SUCH DAMAGE)\.$/ { if (!seen[notice]++) print notice; notice = "" }' > "$own/$notices"
  add "$name" "$own" "$notices"
}

# add_crates <cargo> <option>...: every crate from a registry that a target's 'cargo tree' has. The library's own crates
# and check's have a folder behind them there.
add_crates() {
  local cargo=$1 target name folder
  shift
  for target in $targets; do
    $cargo tree --locked -e normal,no-proc-macro --prefix none --target "$target" "$@"
  done | sed 's/ (\*)$//' | awk 'NF == 2 { sub(/^v/, "", $2); print $1 " " $2 }' | sort -u > "$work/built-in"
  [ -s "$work/built-in" ] || fail "'$cargo tree' names no crates"
  $cargo metadata --format-version 1 --locked --all-features |
    jq -r '.packages[] | select(.source) | "\(.name) \(.version)\t\(.manifest_path | rtrimstr("/Cargo.toml"))\t\(.repository)"' |
    sort > "$work/locked"
  while read -r name; do
    folder=$(awk -F '\t' -v name="$name" '$1 == name { print $2 }' "$work/locked")
    [ -n "$folder" ] || fail "'$cargo metadata' doesn't have $name"
    add_all "$name" "$folder"
    add_holders "$name" "$folder"
    awk -F '\t' -v name="$name" '$1 == name' "$work/locked" >> "$work/crates"
  done < "$work/built-in"
}

targets=$(sed -n 's/.*{ target: \([^,]*\),.*/\1/p' .github/workflows/release.yml)
rust=$(sed -n 's/^ *toolchain: "\(.*\)"$/\1/p' .github/workflows/release.yml | sort -u)
[ -n "$targets" ] && [[ $rust =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "release.yml names no targets or no single, exact Rust"

add_crates cargo -p checkable-cli

folder=$(awk -F '\t' '$1 ~ /^aws-lc-sys / { print $2 }' "$work/crates")
grep -qxF "#define AWSLC_VERSION_NUMBER_STRING \"$aws_lc\"" "$folder/aws-lc/include/openssl/base.h" ||
  fail "aws-lc-sys has another aws-lc than $aws_lc: change its version and hashes in $0"
while read -r name version hash source file; do
  mkdir -p "$work/$name-$version/$(dirname "$file")"
  curl -fsSL -o "$work/$name-$version/$file" "https://raw.githubusercontent.com/$source/$file"
  [ "$(sha256sum < "$work/$name-$version/$file" | cut -d ' ' -f 1)" = "$hash" ] ||
    fail "$file of $name $version has another hash"
  add "$name $version" "$work/$name-$version" "$file"
done <<< "$upstream_files"

rustup toolchain install "$rust" --profile minimal --component rust-src >&2
musl_targets=$(grep musl <<< "$targets")
for target in $musl_targets; do rustup target add --toolchain "$rust" "$target" >&2; done
sysroot=$(rustc "+$rust" --print sysroot)
source=$sysroot/lib/rustlib/src/rust
# The library's own Cargo.toml asks for RUSTC_BOOTSTRAP. The features are those of the standard library in a toolchain.
here=$PWD
cd "$source/library"
RUSTC_BOOTSTRAP=1 add_crates "cargo +$rust" -p std -F backtrace,panic-unwind
cd "$here"
while read -r name version _; do
  [ "$name" = aws-lc ] || grep -qF "$name $version"$'\t' "$work/crates" ||
    fail "no binary has $name $version: change its version and hash in $0"
done <<< "$upstream_files"

page=share/doc/rust/COPYRIGHT-library.html
mkdir -p "$work/own/$(dirname "$page")"
sed -n '/^<h2 id="in-tree-files">/,/^<h2 id="out-of-tree-dependencies">/p' "$sysroot/$page" | sed '$d' |
  sed -E 's/<[^>]*>//g; s/^[[:space:]]+//; s/&#34;/"/g; s/&#39;/'"'"'/g; s/&lt;/</g; s/&gt;/>/g; s/&amp;/\&/g; /^$/d' \
    > "$work/own/$page"
grep -q '^Copyright: ' "$work/own/$page" || fail "Rust $rust names no copyright holders in $page"
add "rust $rust" "$work/own" "$page"
add "rust $rust" "$sysroot" share/doc/rust/licenses/{Apache-2.0,MIT,Unicode-3.0}.txt
mapfile -t files < <(cd "$source" && find library src/llvm-project/libunwind \
  -path '*/crates' -prune -o -type f -iname 'licen[cs]e*' -print | sort)
add "rust $rust" "$source" "${files[@]}"
# Not the whole library: its folder also has tools and tests, such as a generator with headers of GCC.
add_holders "rust $rust" "$source"/library/{alloc,core,std,backtrace,stdarch/crates/core_arch}/src

for target in $musl_targets; do
  strings -a "$sysroot/lib/rustlib/$target/lib/self-contained/libc.a" | grep -cxF "$musl" > /dev/null ||
    fail "Rust $rust has another musl than $musl for $target: change its version and hash in $0"
done
for address in "https://musl.libc.org/releases/musl-$musl.tar.gz" \
  "https://deb.debian.org/debian/pool/main/m/musl/musl_$musl.orig.tar.gz"; do
  curl -fsSL --connect-timeout 10 -o "$work/musl.tar.gz" "$address" && break
done
[ "$(sha256sum < "$work/musl.tar.gz" | cut -d ' ' -f 1)" = "$musl_sha256" ] || fail "musl $musl has another hash"
mkdir "$work/musl"
tar xzf "$work/musl.tar.gz" -C "$work/musl" --strip-components 1 "musl-$musl/COPYRIGHT"
add "musl $musl" "$work/musl" COPYRIGHT

line=$(printf '=%.0s' {1..80})
{
  printf '%s\n\n' "$(sed "/^$heading\$/,\$d" NOTICE)"
  echo "$heading"
  echo
  echo "The check binaries of a release contain the code below, by other authors: crates,"
  echo "the standard library of Rust $rust with its own crates, and, on Linux, musl"
  echo "$musl. Each text is copied from the files named above it. Where code comes under a"
  echo "choice of licences, all of its texts are here, with one exception: aws-lc passes on"
  echo "the Jitter Entropy library under its BSD licence and not under the GPL 2, so the"
  echo "text of the GPL isn't here. The files of aws-lc $aws_lc, the NOTICE of aws-lc-rs, the"
  echo "COPYRIGHT of winnow, the licence of libm in compiler_builtins and the one of miniz,"
  echo "from which miniz_oxide was ported, come from their repositories on GitHub. The"
  echo "COPYRIGHT of musl is the one in"
  echo "musl-$musl.tar.gz, which has the SHA-256"
  echo "$musl_sha256."
  while read -r text; do
    printf '\n%s\n' "$line"
    cat "$work/$text.users"
    printf '%s\n\n' "$line"
    # The substitution drops the empty lines at the end, so that every text ends alike.
    printf '%s\n' "$(cat "$work/$text")"
  done < "$work/texts"
} > "$work/NOTICE"
cat "$work/NOTICE" > NOTICE

# fetch <repository> <commit>: only its files that look like a licence, a notice or a list of holders
fetch() {
  local folder=$work/upstream/$2
  [ ! -d "$folder" ] || return 0
  git init -q "$folder"
  git -C "$folder" remote add origin "$1"
  git -C "$folder" config core.ignoreCase true
  git -C "$folder" sparse-checkout set --no-cone '*licen[cs]e*' '*notice*' '*copying*' '*copyright*' '*authors*' \
    '*contributors*' '*credits*' '*patents*'
  git -C "$folder" fetch -q --depth 1 --filter=blob:none origin "$2"
  git -C "$folder" -c advice.detachedHead=false checkout -q "$2"
}

# search <name and version> <repository> <commit>: a line for notice-upstream.tsv
search() {
  local file text lacks=()
  while read -r file; do
    text=$(tr -s '[:space:]' ' ' < "$work/upstream/$3/$file")
    [[ $notice == *"${text% }"* ]] || lacks+=("$file")
  done < <(cd "$work/upstream/$3" && find . -name .git -prune -o -type f -regextype posix-extended \
    -iregex '.*/[^/]*(licen[cs]e|notice|copying|copyright|authors|contributors|credits|patents)[^/]*' \
    ! -iregex '.*\.(rs|c|h|cc|go|py|pl|sh|js|json|toml|ya?ml|html)' -print | sed 's/^\.\///' | sort)
  printf '%s\t%s\t%s\t%s\n' "$1" "$3" "$2" "${lacks[*]:--}"
}

notice=$(tr -s '[:space:]' ' ' < NOTICE)
sort -u "$work/crates" | while IFS=$'\t' read -r name folder repository; do
  repository=${repository%/tree/*}
  repository=${repository%/}
  commit=$(jq -r .git.sha1 "$folder/.cargo_vcs_info.json")
  fetch "$repository" "$commit"
  search "$name" "$repository" "$commit"
  [[ $name = aws-lc-sys\ * ]] || continue
  repository=https://github.com/aws/aws-lc
  commit=$(git -C "$work/upstream/$commit" rev-parse HEAD:aws-lc-sys/aws-lc)
  fetch "$repository" "$commit"
  search "aws-lc $aws_lc" "$repository" "$commit"
done > "$work/upstream.tsv"
{
  printf 'crate\tcommit\trepository\tlicence files there that NOTICE does not hold\n'
  cat "$work/upstream.tsv"
} > .github/notice-upstream.tsv
