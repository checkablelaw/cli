# Building Checkable CLI

How Checkable CLI's binary, `check`, is built, and for which platforms. A release ships one binary for each platform in the table below that it was built for.

## Build for your own machine

Requires stable Rust 1.88 or later (edition 2024).

```
cargo build --release
```

The binary is `target/release/check`. Run `target/release/check --supports` to see which standard versions it implements.

## Platforms

| Target | For | Linked against | In 0.1.0 |
|---|---|---|---|
| `aarch64-apple-darwin` | macOS on Apple silicon | `libSystem` only | yes |
| `x86_64-apple-darwin` | macOS on Intel | `libSystem` only | yes, run under Rosetta 2 |
| `x86_64-unknown-linux-musl` | Linux, x86_64 | nothing: static | yes, if the release workflow built it |
| `aarch64-unknown-linux-musl` | Linux, arm64 | nothing: static | yes, if the release workflow built it |

On Linux the musl targets give one static file that needs no library from the host. macOS has no static linking, so the macOS builds link the system library every Mac has.

```
cargo build --release --target aarch64-apple-darwin
cargo build --release --target x86_64-apple-darwin

rustup target add x86_64-unknown-linux-musl aarch64-unknown-linux-musl
cargo build --release --target x86_64-unknown-linux-musl
cargo build --release --target aarch64-unknown-linux-musl
```

No OpenSSL is linked: `--fetch` uses rustls, with `aws-lc-rs` for its cryptography, and `aws-lc-sys` compiles C. So building the Linux targets on a Mac needs a C compiler for each, such as `cargo zigbuild --release --target x86_64-unknown-linux-musl`, or a build on a Linux machine. Without the `fetch` feature (below), the build is Rust alone and links with the toolchain's own `rust-lld`:

```
CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld \
  cargo build --release --no-default-features --target x86_64-unknown-linux-musl
```

## Without the network

```
cargo build --release --no-default-features
```

This leaves out the `fetch` feature, so the binary has no `--fetch` and no code that reaches a network. It depends on `sha2`, `regex`, `toml` and `serde`, and on the crates those need.

## What a release holds

- One binary per target, named `check-<version>-<target>`.
- `SHA256SUMS`, one fingerprint per binary. See [fingerprints](fingerprints.md).
- `NOTICE`, since every binary carries the schemas of VLRS and VCRS and VCRS's annexes, which are CC BY 4.0. It also holds the licence texts of the other code in a release binary: the crates and Rust's standard library, with the copyright lines in their source files, and musl. After a change to `Cargo.lock` or to the Rust in `.github/workflows/release.yml`, run `.github/notice.sh`, which copies them again and needs `jq`, `rustup` and the network. `cargo test` fails when a text is missing.

A crate can leave out a notice that its repository has. So `notice.sh` also searches the repository of every crate, at the commit the crate was published from, and lists the result in `.github/notice-upstream.tsv`. The last column names the licence files in that repository that `NOTICE` doesn't hold, and `-` means none. To repeat the check, run the script on a clean checkout: `git diff` then shows no change.

After an update, read every new name in the last column. If the file belongs to code in a binary, add it to `upstream_files` in the script. The files listed now stay out of `NOTICE`, because they belong to:

- other crates and other versions in the same repository, such as `aws-lc-fips-sys` and those of RustCrypto
- code and data for tests: `googletest` in aws-lc and `third-party/chromium` in rustls-webpki
- Jitter Entropy in aws-lc: the GPL 2, under which aws-lc doesn't pass it on, and a second wording of its BSD licence
- rustls: a `LICENSE` that only lists its three licences, whose texts are in `NOTICE`

The search goes by file name and by lines that start with "Copyright", so it misses a holder named only in running text. One case is known: sha2 says that its code for 64-bit ARM was adapted from mbedtls, but neither the crate nor its repository names a holder. `NOTICE` therefore names none for it.

The release workflow builds with one exact Rust, 1.88.0, because another version gives other bytes. It runs `.github/build.sh <target>`, which also replaces the paths of your machine, so that another folder gives the same bytes. `.github/build-test.sh` tests that on Linux. The C compiler still counts: GCC 13 and GCC 14 give different bytes.

Between releases, `main` has a version that ends in `-dev`, such as `0.5.0-dev`, so `check --version` tells a build of `main` from every release. Before a tag, set the release's version in `Cargo.toml`, run `cargo update --workspace --offline` for `Cargo.lock`, and give the notes under `## [Unreleased]` in `CHANGELOG.md` that version as their heading. The release workflow stops when the tag and the version differ, and `cargo test` fails when the changelog has unreleased changes under a released version.

The heading of a release also takes the day it's published, as in `## [0.4.0] - 2026-12-27`, and `cargo test` fails on a release without one. The heading of a pre-release, such as `## [0.5.0-datasets.2]`, may have a date or go without.

A version with a SemVer pre-release part, such as `0.2.0-beta.1`, becomes a pre-release on GitHub, so it is never the latest release. After 0.1.0, the release workflow never changes a release that exists. Don't run the workflow for 0.1.0 again: GitHub then uses the workflow of that tag, which replaces the published files. When a run stops halfway and leaves a draft, delete the draft on GitHub and run the workflow again.

## Tests

The tests need SEAL, VLRS and VCRS checked out beside this repository, at the commits `.github/workflows/ci.yml` pins, and the docs at the commit in `crates/checkable-cli/guides/COMMIT`:

```
checkablelaw/
  cli/
  docs/
  seal/
  vcrs/
  vlrs/
```

The tests of `check source` build a small reader with Rust 1.88, so run `rustup toolchain install 1.88 --profile minimal` once. The test of `NOTICE` reads the licence texts of the Rust that releases are built with, so also run `rustup toolchain install 1.88.0 --profile minimal --component rust-src`.

From VLRS they read `core.md`, `schema/`, `releases/0.1.0-beta.1/`, `vectors/nl/` and `vectors/rows/`, the runs `runs/ca/`, `runs/ca-on/` and `runs/nl/`, `examples/level-1/` to `level-3/`, and the publisher's bytes in `checker/cache/`. The tests use the [recorded answers](comparison.md) of the independent checker. The finding tests start a Rust HTTP server on loopback.

```
cargo test --locked --all-targets
cargo clippy --all-targets
```

The tests run SEAL's and VCRS's `vectors/`, hold the built-in schemas and annexes byte for byte equal to the standards' own folders, replay VCRS for PHP's frozen answers, compare `check law` with the recorded output of VLRS's `checker/run` on every folder it reads and on seeded rows that break each rule of core 10.5, and run `check` itself on each kind of file. CI runs them on stable Rust and on 1.88.

GitHub is short of Macs. When it finds none for a job in about 15 minutes, it cancels the job before any step runs, and a higher `timeout-minutes` doesn't change that. On `main`, `.github/workflows/retry.yml` then runs the lost job again, up to six attempts in all. It never retries a run in which a check failed. The release workflow has no such retry: use 'Re-run failed jobs' on its page.

## Crates

| Crate | Does | Builds for the browser |
|---|---|---|
| `checkable-seal` | Fingerprint, I-JSON reading, canonical JSON (RFC 8785), statement, with SEAL's refusal codes | yes, no I/O |
| `checkable-schema` | A JSON Schema 2020-12 subset that stops on any keyword it does not implement, for both standards' schemas | yes, no I/O |
| `checkable-vlrs` | VLRS: the citation check of core 5.4, the replay of core 6.5, fault rows, controls | yes, the bytes come through a `Publisher` |
| `checkable-vcrs` | VCRS: reading an export and its CSV, grading per annex, findings and coverage, the snapshot root, inclusion proofs, the manifest and the conformance statement | yes, no I/O |
| `checkable-cli` | The `check` binary; its `fetch` feature, on by default, adds `--fetch` | no |

The standards' crates are named for the standard they implement. Every crate forbids `unsafe` code. 'Builds for the browser' is the design: no wasm build has run.

## Dependencies

| Crate | Used by | Trusted for |
|---|---|---|
| `sha2` (RustCrypto) | `checkable-seal` | SHA-256 |
| `regex` | `checkable-schema` | the `pattern` keyword of the schemas |
| `toml`, with `serde` | `checkable-cli` | reading `Source.lock`, which must then equal the one spelling `check` writes |
| `ureq` | `checkable-cli`, only with the `fetch` feature | HTTPS to the publisher, over rustls with webpki-roots |
