# Changelog

## [Unreleased]

`check run FOLDER` checks the files of a run against its `run.json`: every file is listed with its SHA-256, nothing else is in the folder, and the manifest keeps its form. It takes a run in `<code>/`, a replaced revision in `<code>/<sha256 of its run.json>/`, or a repository that holds `runs/` and `revisions/`. It replaces `run_manifest.py` of VLRS, which took the code from the folder's name and so refused a kept revision.

`--published FILE` reads a JSON object of each run's code and the fingerprints of its published `run.json`, oldest first. The run in `<code>/` must be the last one, a kept revision must be listed, and in a repository every listed revision must be in its place. Only this catches a file changed together with its hash, and a removed revision. A list inside the folder you check gets a note, because a run changed together with that list passes.

`--published-before FILE` reads the same list as it stood earlier, for example at the commit a change starts from. Every revision listed there must still be listed at its place, so a list only grows by a run or by a revision after the ones a run had. A revision that is replaced, removed or moved fails, and a list that only grew names what is new. In a repository, a run changed together with its hash and the list then passes only as a new revision beside the one it replaces. For a folder given alone it compares the two lists and doesn't look for the replaced revision.

A pass says nothing about the rows or the study. `check law` still reads the rows of a run that has `formalisation.json`, and its answers haven't changed. Unlike `run_manifest.py`, `check run` fails on a `__pycache__` folder that holds a file, on a link in place of a file or of a run's folder, and on a `licence` or `report` that names a file outside the run. In a repository, a folder under `revisions/<code>/` is a kept revision whatever its name, so a run moved there doesn't stand in for `runs/<code>/`.

`check source init`, `install` and `update` now download source-core themselves. In an empty folder, `check source init` is enough: it names the dataset after the folder, takes source-core 0.20.0-article-span.2 from the releases of `checkablelaw/source-template`, and tests the example. `check source update` moves a Source to that release, and `check source install` fetches the core for a clone. `--version` names another release for `init` and `update`. `check` downloads only the three releases whose `Source.lock` it holds, 0.19.0, 0.20.0-datasets.4 and 0.20.0-article-span.2, and keeps a binary only when it has the SHA-256 in that lock. The default is named in `check`, so a newer release reaches a maker only through a `check` that holds its lock. `--from` still takes an unpacked release and downloads nothing, and `test`, `build` and every other command download nothing either. A download that fails stops with `core_download_failed` and exit 2, and other bytes stop with exit 1: both leave the Source and the cache as they were. The releases have binaries for Linux only, so on a Mac these commands stop before they ask for one. `CHECK_SOURCE_RELEASES` names another address than GitHub's to download from. `init` starts no Source on 0.19.0, which reads no datasets, and says which releases do.

`check source init` and `check source update --from` now take the Source check workflow from the release, so a core and its workflow no longer drift apart by hand. A source-core release names the commit of `checkablelaw/actions` for its core in `source-check.toml`, beside `Source.lock`, together with the SHA-256 of that lock. For the three releases from before that file, 0.19.0, 0.20.0-datasets.4 and 0.20.0-article-span.2, `check` knows the commit that added their lock: `8316955`, `af2d12c` and `bb88f96`. A `source-check.toml` that isn't spelled as a release writes it, that names another lock, or that names another commit for one of those three stops the command before it writes anything. `check` says which workflow a release names, and nothing about what a Registry accepts.

`check source init NAME` writes `.github/workflows/source-check.yml` at the named commit and stops if that file is already there. Before, it wrote commit `bb88f96` whatever the core, so a Source on 0.20.0-datasets.4 got the workflow of another core without a word. For a release that names no workflow it writes none and says so.

`check source update --from` moves a workflow that is the unchanged official caller to the commit the new release names, in the same step as `Source.lock`: both change or neither does, and a second update changes nothing. A workflow you changed, or one that is a link, stays as it is, and the update names the commit in one line. A Source without the workflow gets none, so a Source needs no GitHub. When the lock already pins the release and only the workflow is behind, the update moves the workflow alone. When the release names no workflow, the update says which commit the workflow still calls.

`check source update` no longer writes through a link out of the Source. With `.github` or `.github/workflows` a link to a folder elsewhere, it changed the workflow in that folder. With a link named `.Source.lock.part` or `.source-check.yml.part`, it overwrote the file the link led to and made `Source.lock` or the workflow that link. Now a workflow behind a linked folder is yours and stays, like a linked workflow, and `update` removes whatever has one of those two names before it writes a new file there.

`check source update` now says when an earlier update was stopped before it finished. `Source.lock` and the workflow change one after the other, so a `check` that is killed between them leaves the new lock with the old workflow and a file `.source-check.yml.part`. The next update already put that right, but without a word. Now it names the files it found, removes them, and ends with a lock and a workflow that go together.

`check source init` in a folder that already has a `Source.lock` now reads the release's `source-check.toml` and looks for a workflow in the way before it installs the core. Before, it refused with the Source untouched but with that core left in the cache.

The `.gitignore` that `check source init` writes lets Git keep the four invented example files in `datasets/NAME/originals/EX-LANTERN/` and ignores every other file under `originals/`. Before, Git ignored all of `originals/`, so a clone lacked the example files and the Source check failed with `cannot_restore`, because no publisher serves them.

`check --version` of a build from `main` now says `0.5.0-dev`. Before, `main` kept the version of the last release, so nothing told such a build from 0.5.0-datasets.2.

`check docs` now names a commit that `checkablelaw/docs` has. Since 0.4.0 it named `17327ba`, which was never pushed there. The guides are those of docs `main`, so twelve of them now write out the standards' full names, and the tests compare every guide with that commit.

## [0.5.0-datasets.2]

`check source init NAME` creates and tests a Source with one dataset in `datasets/NAME/`. Use `--package datasets/NAME` to select it for restore, test, reader or build. JSON keeps identical warnings from different datasets separate. Empty and repeated selectors now exit 2.

`check source test` and `check source build` now report conflicting dates, missing rights evidence and unreviewed checks in `warnings` even with older cores. Warnings preserve the core’s message and do not block a build.

`check law --source` now compares optional publisher claims with the local Source. For an otherwise passing EXAMPLIA citation, these exit codes change from the `5717ed3` trial:

| Citation | Before | Now |
|---|---:|---:|
| `publisher_url` differs from the recorded download URL | 0 | 3 |
| `publisher_hash` states a different SHA-512 from the edition’s `file.publisher_sha512` | 0 | 1 |
| `publisher_hash` uses SHA-256 or MD5 | 0 | 3 |
| No `publisher_url`, with or without `publisher_hash` | 1 | 0 |
| Only `publisher_hash` omitted | 0 | 0 |

For Dutch BWB citations, a `publisher_hash` algorithm other than SHA-512 now gives exit 3 instead of 1. Omitting `publisher_url` now gives 0 instead of 1. A different SHA-512 from the package record still gives 1, but `checks.validity.publisher_hash.reason` changed from `publisher_hash_differs` to `differs_from_source_sha512`.

Outside BWB, an otherwise passing citation now gives 3 instead of 0 if it states a SHA-512 and the edition has none to compare. The same applies to a stated `publisher_url` when `source.json` does not list `inputs/retrieval.toml`, the TOML cannot be parsed or no single record ties a URL to the edition’s bytes. If `source.json` lists the file but it is missing, unreadable or differs from its listed size or digest, the check cannot run (exit 2).

Scripts should distinguish a contradiction (1) from insufficient evidence (3). Invalid input still exits 2. With `--json`, read `checks.validity.publisher_url` and `checks.validity.publisher_hash` when present. A matching URL confirms only the recorded address. If the Source’s publisher SHA-512 differs from the document bytes, EXAMPLIA reports a note, not a contradiction. Document and passage fingerprints are checked separately.

Outside a matching Dutch BWB work, `windows_as_stated_now` is not checked. The terminal, `--raw` and `--json` (`lines` entry with status `note`) now say so. Exit 0 does not mean this warning was verified. Scripts that require verification should look for `checks.validity.windows_as_stated_now.status` equal to `confirmed`.

- BWB citations dated on the manifest's generation day use the exact generation instant. For earlier generations the CLI extends the current EU summer-time rule backwards. A different knowledge date before 1996 or an unavailable calendar day gives insufficient evidence, separately from a date beyond the manifest's knowledge.
- `check law --source` reports `checks.validity.windows_as_stated_now` for Dutch BWB works. When the knowledge date precedes the manifest read day, a missing, incorrect or repeated warning now contradicts the citation (exit 1 instead of 0). An unconfirmed edition or an unknown, impossible or premature read day gives insufficient evidence (exit 3 if nothing contradicts the citation). A single correct warning is also accepted on the read day.

## [0.4.0] - 2026-12-27

**Changed**
- In a terminal, `check` shows common starting points and `check --help` gives the full reference. `check docs` renders Markdown, `check law` groups single-citation results, and Source checks show recovery steps. Use `--raw` with `docs` or `law` for the original text. Piping output omits terminal styling.
- `check source install --from` refuses to overwrite a changed cached core (`cached_core_mismatch`, exit 1). Use a fresh cache. Concurrent installs accept an existing file only after verifying its fingerprint.

**Added**
- In an interactive terminal with enough room, `check` animates the logo until a keypress. `check --version` shows a still logo. Set `NO_COLOR=1` to skip both.
- For one citation, `check law --json` distinguishes a missing cache entry, a download with different bytes and different bytes stored under the cited fingerprint. The diagnosis explains what to do without changing either integrity verdict.
- `check source test` and `build` distinguish a missing lock, a changed input and a busy destination. `--json` gives separate diagnostics and warnings, recovery steps and guide references. A successful build reports the pin of each package.
- `check docs` and MCP `read_docs` read the same offline guides. `check --supports --json` describes the command tree. `check source build --help` shows just that command.

## [0.3.0] - 2026-12-27

**Added**
- Integrity reports document and passage fingerprints separately for a single citation. A missing passage fingerprint leaves passage identity open even when the citation passes VLRS.
- Validity compares a citation with a local Source package, including article, paragraph, edition, dates and unit status. An optional pin checks the package manifest. BWB index@3 cannot establish current status.
- Fidelity compares numbered plain text with one whole BWB article under the `bwb-lids-v1` rules.
- Terminal and JSON reports distinguish a contradiction (exit 1) from insufficient Source evidence alone (exit 3). Exit 2 means the check could not run. See [Checking a citation](https://checkablelaw.org/docs/checking-a-citation) and [Output and exit codes](https://checkablelaw.org/docs/output).

## [0.2.0] - 2026-12-27

**Added**
- `check law` implements VLRS 0.1.0-beta.2, the current draft, published for comment and not released, beside the released 0.1.0-beta.1. It checks a folder against the version the folder names, with that version's schemas (core 9), so a folder made under 0.1.0-beta.1, such as the Dutch run, passes as it did.
- Under 0.1.0-beta.2, every row of a run's three files is checked against the rules of core 10.5, on a line of its own. Two more lines check the folder as a whole: rule 6, one id per row, and rule 9, one end per target. A reference is read in the columns of a fault row, with its resolution's `basis`, as the standard's own checker reads it.
- The draft's schemas bring its new fields and caveats: W, `read_by`, `source_coverage_from`, `source_regulation_dated`, `target_regulation_dated`, `reads`, `retroactive_commencement` and `ended_on_coverage_start`. The replay of core 6.5 knows `source_date_unknown`.
- `check law` on the standard reads `vectors/rows/`: each vector's rows must break exactly the rules it lists.
- `check finding validate`, `check finding submit` and `check finding receipt`, for the private intake's 0.1 draft contract. It takes made-up cases only, and no public intake is open. `submit` shows the submission and its fingerprint, and sends it only with that fingerprint in `--confirm`. The address and the token come from `CHECK_API_URL` and `CHECK_TOKEN`; neither has a default.
- `check mcp` serves the same three over MCP on stdin and stdout, as `validate_finding`, `submit_finding` and `get_finding_receipt`.
- `check source install`, `test`, `build` and `update`, for the one source-core that a Source pins in `Source.lock`. `install` and `update` take a release's folder with `--from`, because `check` doesn't download a core. `test` and `build` work offline, take every package in `Source.toml`, or one with `--package`, and first build a Source's own Rust reader, which `check source reader` does alone.
- `check source lock -` checks a lock from anyone and prints it as JSON, without installing or running a core. `check source manifest` prints how the installed core reads `Source.toml`.
- `NOTICE`, which each release ships beside its binaries, holds the licence texts of the code by others in them: the crates, Rust's standard library and musl.
- The schema validator implements `maxProperties`, which the draft's vector schema uses.
- `cargo test` compares `check law` with the standard's `checker/run` byte for byte, with exit codes, on every folder `checker/run` reads, on each vector of `vectors/rows/` as a run's rows, and on references seeded to break each rule of 10.5. CI pins VLRS at the commit the comparison was made against.

**Changed**
- A file or folder that names no version VLRS has released or drafted is checked against the current draft, 0.1.0-beta.2, as the standard's checker does. Checkable CLI 0.1.0 checked it against 0.1.0-beta.1.
- `check --supports` names VLRS 0.1.0-beta.1 as released and 0.1.0-beta.2 as the current draft.
- The VCRS schemas `check register` carries name the standard's address, `https://checkablelaw.org/standards/vcrs/schema/0.2.0-beta.2/`, in place of vcrs.org, as the standard's folder does. Its output does not change.
- The schemas of the VLRS draft `check law` carries name `https://checkablelaw.org/standards/vlrs/schema/0.1.0-beta.2/`, in place of vlrs.org. On a standard's folder other than 0.1.0-beta.1, `check law` tests each schema's `$id`, as the standard's checker does. The schemas of 0.1.0-beta.1 stay as released.
- A single fault row, reference or `.jsonl` of rows that names 0.1.0-beta.2, or no version, also gets a line per row for the rules of 10.5.
- The repository is `checkablelaw/cli`. The package stays `checkable-cli` and the command `check`, and GitHub redirects the old address.
- The README links to the guides at checkablelaw.org/docs. Its comparison with the other checkers, with where `check register` and `bin/vcrs` differ, moved to `docs/comparison.md`.

**Fixed**
- In a run's folder, a row or `formalisation.json` with a number past the largest double, such as `1e400`, is not JSON (`not_finite`), as the standard's checker reads it. `check law` used to pass such a row.
- A citation whose span lies outside its document, or ends before it starts, fails, also when the citation states no fingerprint of the span (core 5.4, step 3). `check law` used to pass such a citation.
- The same holds for a reference's own span, `reference_span`, in a reference without a resolution: it has to lie in the source's document and match the fingerprint it states, if any. `check law` only read it for a reference with a resolution.
- A span fingerprint that is not a string, such as `null`, fails the check of the citation or of the reference's span. `check law` used to take it for an absent one there, so only the schema line failed.
- `check law` says that a document or a span was re-hashed only after the whole citation passed, and of a span only when the citation states its fingerprint. Without one, it says that it checked the span's bounds only. When a citation fails, it says that the verification failed, with the reason. The line about `tag_check` no longer says that it was recomputed when the tag could not be read.

**Known limits**
- For the rows of a run's folder or a `.jsonl` file, `check law` checks only the format: the schema and, under 0.1.0-beta.2, the rules of core 10.5. It doesn't open the documents the rows cite, or compare their spans and fingerprints. A row with a span outside its document, or with a wrong fingerprint, can pass.
- A `reference_span` may leave out its fingerprint. In a reference without a resolution, `check law` then checks only that the span lies within the source's document, not that it holds the right text. The success line doesn't say so: its "re-hashed" is about the citation, not about `reference_span`.

## [0.1.0] - 2026-12-11

**Added**
- `check law`: checks law against VLRS 0.1.0-beta.1, with the output of the standard's own checker, `checker/run`, line for line, for the standard and for a run's folder. In a run's folder, a `.jsonl` file other than the three it reads fails.
- Two choices in `check law` that the standard's checker never meets: a file that names no `standard` gets no version line, where its schema allows that; and a standard's folder whose `core.md` names no version is a usage error, exit 2.
- `check seal`: checks a Seal 1.0 statement, and prints a file's fingerprint or a JSON file's canonical form.
- `check register`: checks a register against VCRS 0.2.0-beta.2, with the commands of `checkablelaw/vcrs-php`'s `bin/vcrs` under exit codes 0, 1 and 2. The README lists where the two tools differ.
- `--json`, `--fetch`, `--cache`, `--standard` and `--supports`. `--fetch` sends the User-Agent `check/0.1.0 (+https://checkablelaw.org)`, or `CHECK_USER_AGENT`.
- The code is under the Apache License 2.0, with a NOTICE: 'Copyright 2026 The Checkable Law contributors'. The bundled schemas and annexes are CC BY 4.0.
