# A Source and its source-core

`check source` installs one tool, source-core, at the exact version a Source pins, and runs it in the Source's folder. The core interprets `Source.toml`, checks the Source's files and builds its packages. The CLI can highlight a file declaration in `Source.toml` when the core reports a mismatch.

`check source init`, `install` and `update` download the core from the [releases of source-core](https://github.com/checkablelaw/source-template/releases), for the three releases whose `Source.lock` `check` holds: 0.19.0, 0.20.0-datasets.4 and 0.20.0-article-span.2. They keep a binary only when it has the SHA-256 that lock names. No other command downloads a core. For another release, or offline, unpack the release and give its folder with `--from`: then nothing is downloaded. These releases have binaries for Linux only, so on a Mac the three commands stop before they ask for one.

## Start a Source with one dataset

In an empty folder, run:

```sh
check source init &&
check source manifest &&
check source build --json
```

`init` names the dataset after the folder, in lowercase ASCII letters and digits with `-` between them, and says which name it took. For another name, run `check source init examplia`. It takes source-core 0.20.0-article-span.2. With `--version 0.20.0-datasets.4` it takes that release, and with `--from ../release` the release you unpacked there, without a download. source-core 0.19.0 reads no datasets, so `init` starts no Source on it. A `Source.lock` that is already in the folder stays, and `init` installs the core it pins.

`init` tests the invented example before reporting success. It writes `Source.toml` and `Source.lock` once at the root. Look in `datasets/<name>/` for `Dataset.toml`, `retrieval.toml`, `PROVENANCE.md` and `tests/cases.toml`. Git keeps the four example files in `originals/EX-LANTERN/`, which no publisher serves, and ignores every other file under `originals/` and the default `package/` output. Keep downloads out of Git. `init` also writes `.github/workflows/source-check.yml`, which runs the Source check on GitHub at the commit that the release names for its core, and stops if that file is already there. For a release that names no workflow it writes none and says so. The built package at `package/datasets/<name>/` still uses `inputs/` internally.

## Work in an existing Source

Start in the root of a trusted Source:

```sh
check source install &&
check source test &&
check source build package
```

`install` downloads the core when `Source.lock` is, byte for byte, the lock of one of the three releases above. For any other lock, unpack the matching release and run `check source install --from ../release`. If the repository has no `Source.lock`, copy the matching lock unchanged from the trusted release before `install`.

After installation, `test` and `build` work offline. Use a new or empty output directory. If `package` already exists, leave it intact and use another name, for example `check source build package-new`.

## Read the result

`check source build --json` writes one object. Check the exit status first: 0 passed, 1 failed, 2 could not run. Read `warnings` even on success: `edition_not_read` means you cannot rely on that edition for citations. `packages` lists each output path and its `source.json` fingerprint. A single package also has a top-level `pin`.

On failure, use `diagnostics[].reason`, `path`, `check`, `recovery` and `guide` rather than parsing `text`. For `own_digest_mismatch` or `publisher_digest_mismatch`, restore the original file from a trusted copy and run `check source test` again. Without that copy, stop. Never edit the digests to make a test pass. `declaration`, when available, points to the file reference, not a changed byte. For `output_not_empty`, choose another empty folder. An unknown error gives no automatic repair.

## Source.lock

The lock comes with a source-core release. `check source init` writes it for a new Source. In any other Source, copy it unchanged from the release. Commit it. After that, only `check source update` writes it. A repository has one lock, in its root, also when it holds more packages.

```toml
format = 1

[source-core]
version = "<version>"
commit = "<the full commit of source-core>"

[source-core.sha256]
aarch64-apple-darwin = "<SHA-256 of the binary>"
x86_64-unknown-linux-musl = "<SHA-256 of the binary>"
```

There is a line per platform the release has, sorted by name: `aarch64-apple-darwin`, `aarch64-unknown-linux-musl`, `x86_64-apple-darwin` or `x86_64-unknown-linux-musl`. A lock has only this spelling: `check` refuses other fields, other platforms, comments, other spacing and another order. It stops when the lock doesn't name your platform. `install --from` also stops when your lock isn't the one in the release's folder. A release is a folder with this lock and a file `source-core-<version>-<platform>` per platform.

The name is `Source.lock`, with a capital S. On a Mac, `source.lock` usually opens the same file, so `check` refuses that name on every system.

`check` keeps each core under its SHA-256 in `source-core/` in its cache, and compares the bytes again before every run. The lock doesn't say who approved a core: a check in CI has to compare it with an approved list.

If a cached core differs from the lock, `check` reports `cached_core_mismatch` and exits 1. Even `install --from` leaves the changed file intact. Keep it for inspection. Use a trusted release and a fresh cache, passing the same `--cache` path to `install`, `test` and `build`. For `missing_file`, use the reported path to restore the original input from a trusted copy or stop.

`check source lock -` checks a lock on stdin and prints it as JSON. It needs no Source and installs and runs nothing, so you can use it on a lock from someone you don't trust. The exit code is 0 for a valid lock, 1 for one that isn't, with the reason on stderr, and 2 when `check` could not run.

## A Source from before datasets

source-core 0.19.0 reads no `datasets` in `Source.toml`: it stops at that key. `check source install` downloads that core for a Source whose `Source.lock` is the one of 0.19.0, and `test` and `build` work as above. `init` starts no such Source, and the commands in the rest of this section are for this older kind only.

### Move from source.lock

`check` doesn't read the earlier `source.lock` in JSON, and `update` refuses a Source that still has it. Replace it once, by hand, with the lock of a release that reads `Source.toml`:

```sh
git diff --quiet HEAD -- source.lock &&
test -f ../source-core-0.19.0/Source.lock &&
git rm source.lock &&
(set -C; cat ../source-core-0.19.0/Source.lock > Source.lock) &&
check source install --from ../source-core-0.19.0
```

## Update

Only run this if you intend to change the lock:

```sh
check source update
```

Without an option, `update` takes source-core 0.20.0-article-span.2 by download. `--version` names another of the three releases that `check` holds the lock of. For any other release, or offline, verify the release, unpack it in `../release` and run `check source update --from ../release`.

`update` tests every package with the new core, lists the files that differ, and then pins the new core in `Source.lock`. When it fails, the lock and the installed core stay as they were.

A release names the Source check workflow for its core in `source-check.toml`, beside its `Source.lock`: the commit of `checkablelaw/actions`, and the SHA-256 of that lock. When `.github/workflows/source-check.yml` is the official caller, unchanged, `update` sets it to that commit in the same step as the lock, so both change or neither does. It changes no other file of the Source.

The two files change one after the other. Only a `check` that is killed between them, or a machine that loses power there, leaves the new lock with the old workflow, beside `.source-check.yml.part`. Run `check source update` again: it says that an earlier update was stopped, removes what that left, and ends with a lock and a workflow that go together.

| The Source holds | `update` does |
|---|---|
| The official caller at another commit | Writes the named commit, together with `Source.lock`. |
| The official caller, and the lock already pins this release | Writes the named commit alone. |
| A workflow you changed, a link, or a workflow in a `.github` or `.github/workflows` that is a link | Leaves it, and names the commit in one line. |
| No workflow | Adds none. A Source works without GitHub. |
| The official caller, and the release names no workflow | Leaves it, and says which commit it still calls. |

`update` stops before it writes anything when `source-check.toml` has another spelling than a release gives it, names another lock than the one beside it, or names another commit for a core whose workflow `check` knows. Those are 0.19.0, 0.20.0-datasets.4 and 0.20.0-article-span.2, released before the file existed. `check` says which workflow a release names. Which pairs a Registry accepts is the Registry's to say.

`update` never runs code of the Source. When a package has a program of its own, it doesn't test or compare, and can pass with a core that refuses the Source. Run `check source test` and `check source build` before you commit.

A new core can ask for changes in other files, such as `Source.toml`. If the new core refuses the Source without them, make them first and then run `update`. Build the package with the old core before that, because the old core may not read the changed files, and then `update` can't list what differs.

Commit `Source.lock` together with the workflow, when `update` changed it, and every file you changed for the new core, and nothing else.

## Go back to the old core

If you committed the update, start with a clean working tree. Find the update with `git log --oneline -- Source.lock`. Set `UPDATE_COMMIT` to its commit ID and review the changes before reverting:

```sh
git show "${UPDATE_COMMIT:?Set UPDATE_COMMIT to the core update commit}"
```

Only if this is the right update, run:

```sh
git revert "${UPDATE_COMMIT:?Set UPDATE_COMMIT to the core update commit}"
```

If you haven't committed it, stash `Source.lock` and every file you changed for the new core. `git status` lists the changed files. The stash takes all your edits in the files you name, and `git stash pop` brings them back:

```sh
git stash push -u Source.lock Source.toml
```

Name only `Source.lock` when you changed nothing else for the new core. When `update` changed the workflow, name `.github/workflows/source-check.yml` too: the line that `update` prints has both.

Then install the old core and test. This works offline while the old core is in the cache:

```sh
check source install
check source test
```

## A reader of your own in Rust

A Source that needs its own reader keeps it as a Cargo project in `reader/`, with its `Cargo.lock`, and names the program in `Source.toml` as `reader/target/release/<name>`.

`test` and `build` then first run `cargo +1.88 build --release --locked --offline` in `reader/`, with an empty `CARGO_HOME`. This needs [rustup](https://rustup.rs) and `rustup toolchain install 1.88`, once. Every maker and CI build with that version, whatever a `rust-toolchain.toml` says, and the step never downloads it. So the reader, and every crate it depends on, has to build with Rust 1.88: cargo refuses a `Cargo.toml` whose `rust-version` is newer. `check source reader` does only this step.

- The project may depend on a folder of the Source, such as `{ path = ".." }`. Any other crate has to be in the Source, as `cargo vendor` puts it there.
- The step empties `reader/target/` first, so an old program never runs. When the project is missing or doesn't make the program, the command fails before source-core checks anything.
- Put `reader/target/` in `.gitignore`, and never commit the program.
- The build and the reader run with your rights. Only run them for a Source you trust.

A Source whose `Source.toml` names no such program needs no Rust. `check` builds nothing for a program in another language, such as `python3 parts.py`: whoever runs the Source needs that language installed.

## Add or select a dataset

To add `lantern`, put its files in `datasets/lantern/` with `name = "lantern"` and its own version under `[package]` in `Dataset.toml`. Change the first line of the root `Source.toml` to `datasets = ["examplia", "lantern"]`. Leave `datasets/examplia/` and `Source.lock` alone. Define shared properties only at the root. Run `check source test` to check both datasets.

`check source manifest` lists the paths resolved by the pinned core. Use one of those paths with `--package` for `restore`, `test`, `reader` or `build`. For example, to restore missing originals from a trusted local package and check just that dataset:

```sh
check source restore --package datasets/examplia --from-package package/datasets/examplia &&
check source test --package datasets/examplia --json
```

`warnings[].dataset` identifies the dataset even when no file is involved. Restore entries use `id` for the package file and `path` for its destination in the Source. If a later dataset fails, the build rolls back earlier outputs and reports no package pins.

Older Sources keep the layout their lock supports, including a single package at `.` or workspace members with their own `Source.toml`. Program paths start at the member folder. Datasets that share a reader in the root name it as `../../reader/target/release/reader`, and `check` builds it once.
