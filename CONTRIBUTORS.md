# Contributors

The people and organisations who have worked on Checkable CLI and its crates. [The governance](https://github.com/checkablelaw/.github/blob/main/GOVERNANCE.md) says how a name is added.

| Name | What they did | With |
|---|---|---|
| [Steddle Group B.V.](https://steddle.com), Amsterdam | Hosts Checkable Law and is its first contributor. Builds and maintains Checkable CLI. | |

## Works it builds on

These are other people's published work. Checkable CLI implements or uses them; their authors are not contributors to Checkable CLI.

| Author | Work | Licence | Address |
|---|---|---|---|
| Steddle, for Checkable Law | VLRS 0.1.0-beta.1: its text, the five schemas `check` carries (see [NOTICE](NOTICE)), its vectors and its checker, `checker/run`, which `check law` is compared with | CC BY 4.0 | <https://checkablelaw.org/standards/vlrs> |
| Steddle, for Checkable Law | VCRS 0.2.0-beta.2: its text, the three schemas and ten annexes `check` carries (see [NOTICE](NOTICE)), and its vectors | CC BY 4.0 | <https://checkablelaw.org/standards/vcrs> |
| Steddle, for Checkable Law | `checkablelaw/vcrs-php`: the PHP validator for VCRS, whose answers `check register` is compared with | Apache-2.0 | <https://github.com/checkablelaw/vcrs-php> |
| Steddle, for Checkable Law | Seal 1.0: the specification of fingerprints, canonical JSON and statements, and the vectors `check seal` is tested against | CC BY 4.0 | <https://github.com/checkablelaw/seal> |
| The RustCrypto developers | `sha2`: SHA-256 | MIT OR Apache-2.0 | <https://crates.io/crates/sha2> |
| The Rust Project Developers and Andrew Gallant | `regex`: the `pattern` keyword of the schemas | MIT OR Apache-2.0 | <https://crates.io/crates/regex> |
| Martin Algesten and Jacob Hoffman-Andrews | `ureq`: HTTPS for `--fetch`, over rustls | MIT OR Apache-2.0 | <https://crates.io/crates/ureq> |
| The toml-rs contributors | `toml`, with `serde_spanned`, `toml_datetime` and `toml_parser`: reading `Source.lock`. `Cargo.lock` also names `toml_writer`, which `check` isn't built with | MIT OR Apache-2.0 | <https://github.com/toml-rs/toml> |
| The winnow contributors | `winnow`: the parser under `toml` | MIT | <https://github.com/winnow-rs/winnow> |
| Erick Tryzelaar and David Tolnay | `serde`, with `serde_core` and `serde_derive`: refusing a `Source.lock` with a missing or unknown field | MIT OR Apache-2.0 | <https://github.com/serde-rs/serde> |
| David Tolnay and Alex Crichton | `proc-macro2`, only while building, for `serde_derive` | MIT OR Apache-2.0 | <https://github.com/dtolnay/proc-macro2> |
| David Tolnay | `quote` and `syn`, only while building, for `serde_derive` | MIT OR Apache-2.0 | <https://github.com/dtolnay/quote> and <https://github.com/dtolnay/syn> |
| David Tolnay, with data of Unicode, Inc. | `unicode-ident`, only while building, for `proc-macro2` and `syn` | (MIT OR Apache-2.0) AND Unicode-3.0 | <https://github.com/dtolnay/unicode-ident> |
| The indexmap contributors | `indexmap` and `equivalent`: named in `Cargo.lock` through `toml`; `check` isn't built with them | Apache-2.0 OR MIT | <https://github.com/indexmap-rs/indexmap> and <https://github.com/indexmap-rs/equivalent> |
| Amanieu d'Antras | `hashbrown`: named in `Cargo.lock` through `indexmap`; `check` isn't built with this copy, though Rust's standard library has its own | MIT OR Apache-2.0 | <https://github.com/rust-lang/hashbrown> |
