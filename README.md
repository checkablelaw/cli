<img src=".github/assets/header.webp" width="840" alt="Checkable CLI">

# Checkable CLI

Checkable CLI is `check`, one binary that checks law, registers and seals against the open standards of [Checkable Law](https://checkablelaw.org).

Checkable CLI 0.2.0 is a pre-release, under the Apache License 2.0.

## Install

[Installation](https://checkablelaw.org/docs/installation) shows how to download the binary for macOS or Linux and verify its fingerprint before you run it. With stable Rust 1.88 or later and a C compiler, you can build the same release from source:

```sh
cargo install --locked --git https://github.com/checkablelaw/cli --tag v0.2.0 checkable-cli
```

## Use

Make a file and take its fingerprint:

```sh
printf 'The agreement, as both parties read it.\n' > agreement.txt
check seal fingerprint agreement.txt
```

```text
sha256:a38554524329756e535aac3b9c74bbc40de98cd8220e3b576705c4cc58d37341
```

There is one command per standard:

```text
check law <path>                     a citation, a reference or a run's folder, against VLRS
check register <register.json>       a register's facts export, against VCRS
check seal <statement> [<file>...]   a statement and the files it names, against SEAL
```

`check --help` lists the other commands, such as `check register export` and `check seal canonical`, and their options.

[Your first check](https://checkablelaw.org/docs/first-check) checks a real citation of Dutch law. The other guides cover [law](https://checkablelaw.org/docs/checking-a-citation), [registers](https://checkablelaw.org/docs/checking-a-register), [seals](https://checkablelaw.org/docs/checking-a-seal) and [output and exit codes](https://checkablelaw.org/docs/output).

`check` reads only the files you give it, or for `check source` the folder you run it in, and works offline. It reaches the network only with `--fetch`, to download a publisher's file its cache lacks, and with `check finding submit` and `check finding receipt` or their MCP tools, to an address you set yourself. `--fetch` sends one request at a time, at most 2 a second, with the User-Agent `check/<version> (+https://checkablelaw.org)`, or the value of `CHECK_USER_AGENT`.

`check source` installs the source-core that a Source pins, tests the Source and builds its package. It also runs the Source's own reader, if it has one. [A Source and its source-core](docs/source.md) describes it.

The `check finding` commands, `check source` and `check mcp` are new in 0.2.0. The `check finding` commands take made-up cases only, and no public intake is open.

## What a pass leaves open

For a single citation, `check law citation.json --cache proof --json` reports `checks.integrity.document` and `checks.integrity.passage`. Each has a `status` (`confirmed`, `contradicted` or `insufficient_evidence`) and a `reason`. Without a passage fingerprint, valid bounds alone still pass VLRS (exit 0), but passage identity remains unconfirmed. Read each status rather than inferring it from `passed`. A fingerprint match doesn't authenticate the publisher.

By default `check law` compares fingerprints with bytes, not labels or dates. For a run's folder, it checks the format of the rows, not the bytes behind them. No pass says what the law means or whether it applies to your case.

For a single citation, `check law citation.json --source package --pin "$PIN"` checks the article, paragraph, edition, effective day and shown day against a local Source. Keep the SHA-256 fingerprint of `source.json` separately as `PIN` (`sha256:` plus 64 hex digits). Without `--pin`, the output identifies the package used but cannot tell you if someone replaced it. No cache or network fallback runs. Add `--json` for `source` and `checks.validity` alongside integrity.

The dates describe the windows in this snapshot, not what someone saw in the past. A missing `shown` in the citation is reported separately from an unknown Source window. The BWB check also compares the XML parent, edition address, publisher hash when stated and edition caveats. Other registers rely on the Source's indexed labels and status. The check doesn't certify the package, authenticate a publisher or decide legal applicability. With `--source`, exit 0 means the checks agree, 1 a contradiction, 2 unusable input or package, and 3 insufficient evidence without a contradiction.

On the manifest's generation day a citation refers to the snapshot, not the end of that day. A BWB `index@3` can identify the article but cannot establish that it is current. Even if the XML marks it current, `checks.validity.unit_status` reports insufficient evidence. That check needs a status-bearing index (BWB `index@4` or `index@5`, or neutral `0.3-trial`).

Add `--text answer.txt` to compare the displayed text with the indexed XML, independently of any digest of the answer. `checks.fidelity["bwb-lids-v1"]` covers one whole BWB `artikel` with a `kop` (label and number) and consecutive `lid` elements starting at 1, each with a `lidnr` and one plain `al`. It omits the heading and trailing `meta-data`. Use one UTF-8 line per paragraph, for example `1. First sentence.` Blank lines and spacing between words may vary. Numbers, punctuation, case and word order must match. Unclear boundaries, nested XML in the text and other source structures give insufficient evidence. This is a plain text comparison, not a Markdown renderer or a check of meaning.

`check register` doesn't show that the facts in an export are true. `check seal` doesn't check a seal's timestamp proof. [What a check proves](https://checkablelaw.org/docs/what-a-check-proves) covers every kind of file.

## Versions

| Standard | Release 0.2.0 checks against |
|---|---|
| SEAL | 1.0 |
| VLRS | 0.1.0-beta.1, and 0.1.0-beta.2, a draft that is not released |
| VCRS | 0.2.0-beta.2, a draft that is not released |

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
