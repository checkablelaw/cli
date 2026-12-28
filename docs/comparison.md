# How Checkable CLI compares with the other checkers

This page describes version 0.3.0. The comparisons cover the standards. The [separate citation checks](https://checkablelaw.org/docs/checking-a-citation) also report what a Source and displayed text establish. Release 0.1.0 can't check the VLRS 0.1.0-beta.2 draft. If a checker passes what should fail, report it privately in that checker's repository, as [the security policy](https://github.com/checkablelaw/.github/blob/main/SECURITY.md) says.

Two checkers check VLRS, and two check VCRS, and either one is enough. Neither needs the other, and neither needs Steddle. They were written apart. If they disagree, open an issue: a disagreement is a bug in one of them or a gap in the text.

**VLRS.** `cargo test` compares `check law` with the exit codes and SHA-256 digests of stdout recorded from [the independent checker](https://github.com/checkablelaw/vlrs/tree/5ae1cacf91880c33e021b71d2300d17bffa746dd/checker). The cases cover the standard, `runs/ca`, `runs/ca-on`, `runs/nl`, three examples, 40 row vectors, 12 seeded runs, three numbers outside the finite range and two Dutch rule 11 cases. The three numbers have the same answer.

To refresh `crates/checkable-cli/tests/checker-run.txt`, run that revision's `checker/run` on the folders built in `tests/cli.rs`. Use no argument for the standard (`cache`). Record the case name, exit code and digest of the exact stdout bytes, including the final newline. For `nl-beta-2` and `by-model`, hash only the two lines starting at `results/references.jsonl line 1 meets`, joined by one newline without a final newline. The two checkers word unrelated schema failures differently. Never use `check` to produce the expected answers.

**VCRS.** The other checker is [VCRS for PHP](https://github.com/checkablelaw/vcrs-php), the PHP validator for VCRS. `check register` takes over the commands of its `bin/vcrs` at `3327f79`, for VCRS 0.2.0-beta.2. `cargo test` runs these checks:

- The standard's 138 vectors all pass.
- 604 of VCRS for PHP's 606 test cases pass. 583 replay every call the PHP suite made and get the answer PHP gave, frozen in `crates/checkable-vcrs/tests/frozen/`. 7 command-line cases are in `crates/checkable-cli/tests/cli.rs`. 11 cases that check tables and versions are ported to Rust. 2 cases run VCRS for PHP's second implementation in Python; `check` gets the published fingerprints, root, manifest and proofs they check right, in `crates/checkable-vcrs/tests/vectors.rs`.
- 2 cases are counted out: PackageTest's 'installs beside the standard it reads and checks the example', once as `project` and once as `clone`. Each installs VCRS for PHP with Composer and runs its `bin/vcrs`. They check how the PHP package installs, which a Rust binary has no counterpart for.

Where the two tools differ, the text of VCRS decides, and each difference goes to the maintainers of both:

- **Exit codes.** `bin/vcrs` gives each outcome its own code. `check register` keeps check's three: 0 stays 0; 1, 4, 5 and 6 become 1; 2 and 70 become 2; 3 becomes 1 for an export that isn't valid or names a record it lacks, and 2 for a missing file. A usage error prints check's usage line, not `bin/vcrs`'s usage text.
- **A number past the largest double**, such as `1e400`. PHP reads it as infinity and refuses it later. `check` refuses the text as not JSON.
- **A proof file that names a member twice**, given to `verify`. PHP reads the proof with plain `json_decode`, takes the last value and goes on. `check` refuses it as not a proof, as it refuses a duplicate member in every file it reads.
- **Facet columns named `facet.0`, `facet.1`, … in order** in a records CSV. PHP makes the facets a list. `check` keeps them an object with the keys `0`, `1`, ….
- **A subgroup named like an integer**, such as `7`, declared in `opt_in_residents`. PHP turns the key into a number and reports `unknown_subgroup`. `check` copies this, so the two agree.
- **A map whose keys are `0` to n-1 in order**, such as record ids `0` and `1`. PHP writes it as a JSON list, and an empty map as `[]`. `check` copies this, so the two agree.

Two jobs for the standard's maintainers aren't built yet: `check register example`, to reseal the worked example, and `check register release-ready`, to guard a release.

**SEAL.** SEAL's own vectors check it, and `check seal` passes all of them.

The tests need SEAL, VLRS and VCRS beside this repository; [building](building.md) shows the folders, the crates and what each dependency is trusted for.

## Which version a folder is checked against

Since 0.2.0, `check law` also implements VLRS 0.1.0-beta.2, the current draft, which is published for comment and not released. `check --supports` names VLRS 0.1.0-beta.1 as released and 0.1.0-beta.2 as the current draft. As VLRS core 9 sets out, a check runs against the version a folder names: its `formalisation.json`'s, else the first a row names. A folder that names 0.1.0-beta.1 is checked against that version's schemas, without the rules of core 10.5, and passes as it did. A folder that names 0.1.0-beta.2, or no version that is released or the current draft, is checked against the draft, with every row against the rules of 10.5. A single file is checked against the version it names in the same way.
