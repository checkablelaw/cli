<img src=".github/assets/header.webp" width="840" alt="Checkable CLI">

# Checkable CLI

Checkable CLI is `check`, one binary that checks law, registers and seals against the open standards of [Checkable Law](https://checkablelaw.org).

Checkable CLI 0.4.0 is under the Apache License 2.0. The bundled guides carry their own licence and attribution.

## Install

[Installation](https://checkablelaw.org/docs/installation) shows how to download a published binary for macOS or Linux and verify its fingerprint. To build this checkout, see [Building Checkable CLI](docs/building.md).

## Use

Run `check` for shortcuts. In an interactive terminal with enough room, the logo turns until you press a key. Ctrl-C exits immediately. `check --version` shows a still logo and returns immediately. Set `NO_COLOR=1` for text only.

`check --help` lists the commands. Use `check source build --help` for a specific command or `check --supports --json` for the command tree and options. `check docs` lists the offline guides. `check docs building-a-source` and the MCP tool `read_docs` with topic `building-a-source` read the same revision.

In a terminal, `check docs` renders the guide and turns links to other sections into commands you can copy. For a single citation, `check law` groups the results by check: ✓ confirmed, ✗ contradicted, ? insufficient evidence. Set `NO_COLOR=1` to keep the layout without colour. Use `--raw` or redirect the output for the original Markdown or plain report. Use `--json` for scripts.

[Your first check](https://checkablelaw.org/docs/first-check) checks a real citation of Dutch law. The other guides cover [law](https://checkablelaw.org/docs/checking-a-citation), [registers](https://checkablelaw.org/docs/checking-a-register), [seals](https://checkablelaw.org/docs/checking-a-seal) and [output and exit codes](https://checkablelaw.org/docs/output).

`check` reads only the files you give it, or for `check source` the folder you run it in, and works offline. It reaches the network only with `--fetch`, to download a publisher's file its cache lacks, with `check source init`, `install` and `update` without `--from`, to download the source-core that a Source pins from its releases on GitHub, and with `check finding submit` and `check finding receipt` or their MCP tools, to an address you set yourself. `--fetch` sends one request at a time, at most 2 a second, with the User-Agent `check/<version> (+https://checkablelaw.org)`, or the value of `CHECK_USER_AGENT`.

`check source` installs the source-core that a Source pins, tests the Source and builds its package. It also runs the Source's own reader, if it has one. [A Source and its source-core](docs/source.md) describes it.

The `check finding` commands, `check source` and `check mcp` are new in 0.2.0. The `check finding` commands take made-up cases only, and no public intake is open.

## What a pass leaves open

For a single citation, **integrity** checks document and passage bytes separately. A pass against VLRS, the Verified Legal Reference Standard, can still leave the passage unconfirmed. With a local Source, **validity** checks labels, edition and dates. For supported BWB articles, **fidelity** compares the text you show with the XML. See [Checking a citation](https://checkablelaw.org/docs/checking-a-citation) and [Output and exit codes](https://checkablelaw.org/docs/output).

For a run's folder, `check law` checks the format of the rows, not the bytes behind them. `check run` checks that the files of a run are the ones its `run.json` lists, by SHA-256. It reads no row and repeats no study. Without `--published`, a file changed together with its hash in `run.json` passes. With it, the `run.json` must be a revision in the list you give, so keep that list outside the folder you check. If the list lives in the folder, give the list as it stood before with `--published-before`: every revision listed there must still be listed at its place, and only new ones may follow. No pass authenticates a publisher or says what the law means or whether it applies to your case.

`check register` doesn't show that the facts in an export are true. `check seal` doesn't check a seal's timestamp proof. [What a check proves](https://checkablelaw.org/docs/what-a-check-proves) covers every kind of file.

## Versions

| Standard | Version 0.4.0 checks against |
|---|---|
| SEAL, Standard for Evidence Anchoring and Linking | 1.0 |
| VLRS, Verified Legal Reference Standard | 0.1.0-beta.1, and 0.1.0-beta.2, a draft that is not released |
| VCRS, Verified Claimant Register Standard | 0.2.0-beta.2, a draft that is not released |

Release 0.1.0 fails a file that names the VLRS 0.1.0-beta.2 draft. `check --supports` prints what your copy checks against, and [the changelog](CHANGELOG.md) lists what changed.

`check` was written apart from the standards' other checkers, so each can check the other. [How they compare](docs/comparison.md) lists the tests and the known differences.

## Contributing

[The contributing guide](CONTRIBUTING.md) says how to propose a change, and [building](docs/building.md) how to build and test. [CONTRIBUTORS.md](CONTRIBUTORS.md) names who has worked on it.

## Security

If a check passes where it should fail, report it privately, as [the security policy](SECURITY.md) says.

## Licence

The code is under the Apache License 2.0. See [the licence](LICENSE). The binary carries schemas and annexes of VLRS and VCRS, which are under CC BY 4.0. [The notice](NOTICE) names them, and holds the licence texts of the other code in the binary. [A separate notice](.github/assets/NOTICE.md) covers the names in `.github/assets`.

## Part of Checkable Law

`check` checks against these three standards:

<a href="https://github.com/checkablelaw/vlrs"><picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/wordmark-vlrs-dark.png"><img src=".github/assets/wordmark-vlrs-light.png" height="50" alt="VLRS"></picture></a>
<a href="https://github.com/checkablelaw/vcrs"><picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/wordmark-vcrs-dark.png"><img src=".github/assets/wordmark-vcrs-light.png" height="50" alt="VCRS"></picture></a>
<a href="https://github.com/checkablelaw/seal"><picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/wordmark-seal-dark.png"><img src=".github/assets/wordmark-seal-light.png" height="50" alt="SEAL"></picture></a>

[Read the guides](https://checkablelaw.org/docs) or see [all standards and tools](https://github.com/checkablelaw).
