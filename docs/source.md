# A Source and its source-core

`check source` installs one tool, source-core, at the exact version a Source pins, and runs it in the Source's folder. source-core checks the Source's files and builds its package. There is no public release of source-core yet, so `install` and `update` take a release's folder with `--from`.

```sh
check source install --from <release>   # install what source.lock names
check source test                       # check the files and the answers in cases.json
check source build [<empty folder>]     # build the package, by default in package/
check source update --from <release>    # pin another release in source.lock
```

After `install`, `test` and `build` work offline.

## source.lock

The lock comes with a source-core release. Copy it unchanged and commit it. After that, only `check source update` writes it.

```json
{
  "format": 1,
  "source-core": {
    "version": "<version>",
    "commit": "<the full commit of source-core>",
    "sha256": {
      "x86_64-unknown-linux-musl": "<SHA-256 of the binary>"
    }
  }
}
```

`sha256` has a line per platform. `check` refuses a lock with any other field, and a platform the lock doesn't name. A release is a folder with this lock and a file `source-core-<version>-<platform>` per platform.

`check` keeps each core under its SHA-256 in `source-core/` in its cache, and compares the bytes again before every run. The lock doesn't say who approved a core: a check in CI has to compare it with an approved list.

## Update and go back

`update` changes `source.lock` and nothing else, as its last step. When it fails, the lock and the installed core stay as they were. It tests the Source with the new core and lists the files that differ in the package. It skips that test when `reader.conf` names a program, because an update never runs code of the Source, and when the folder has no `facts.json`. The new core may then refuse the Source although the update passed, so run `check source test` and `check source build` yourself before you commit, for each package.

A new core can ask for changes in other files, such as `reader.conf` and `cases.json`. When `update` tests the Source, it refuses until you make them. Build the package with the old core before you do: afterwards the old core may not read the Source, and then `update` has nothing to compare with.

Commit `source.lock` together with every file you changed for the new core, and nothing else. To go back, revert that commit. Git refuses when you have edited one of its files since, so it overwrites no local work:

```sh
git revert <commit>
```

Before you commit, put the same files in the stash. `git diff` and `git status` show which ones changed. The stash takes all your edits in the files you name, and `git stash pop` brings them back:

```sh
git stash push -u source.lock reader.conf cases.json
```

`source.lock` alone is enough only when you changed nothing else for the new core. After either, also offline:

```sh
check source install
check source test
```

## A reader of your own in Rust

A Source that needs its own reader keeps it as a Cargo project in `reader/`, with its `Cargo.lock`, and names the program in `reader.conf`:

```text
edition.program = reader/target/release/reader
```

`test` and `build` then first run `cargo +1.88 build --release --locked --offline` in `reader/`, with an empty `CARGO_HOME`. This needs [rustup](https://rustup.rs) and `rustup toolchain install 1.88`, once. Every maker and CI build with that version, whatever a `rust-toolchain.toml` says, and the step never downloads it. So the reader, and every crate it depends on, has to build with Rust 1.88: cargo refuses a `Cargo.toml` whose `rust-version` is newer. `check source reader` does only this step.

- The project may depend on a folder of the Source, such as `{ path = ".." }`. Any other crate has to be in the Source, as `cargo vendor` puts it there.
- The step empties `reader/target/` first, so an old program never runs. When the project is missing or doesn't make the program, the command fails and source-core doesn't start.
- Put `reader/target/` in `.gitignore`, and never commit the program.
- The build and the reader run with your rights. Only run them for a Source you trust.

A Source whose `reader.conf` names no such program needs no Rust. `check` builds nothing for a program in another language, such as `python3 parts.py`: whoever runs the Source needs that language installed.

## More than one package

A Source can hold several packages, each in a folder with its own `facts.json`, `reader.conf` and `inputs/`, under one `source.lock` in the root. Run from the root, once per package. Each run builds the reader again:

```sh
check source test --package nl
check source build --package nl
```

Paths in `reader.conf` start at the package's folder. Packages that share a reader in the root name it as `../reader/target/release/reader`. A reader outside the Source is refused.
