mod cache;
mod fidelity;
mod finding;
mod law;
mod mcp;
mod output;
mod register;
mod seal;
mod source;

use output::{Outcome, Usage};
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

const HELP: &str = concat!(
    "check ",
    env!("CARGO_PKG_VERSION"),
    ": checks law, registers and seals against their open standards

Usage:
  check law <path>                  check a file or folder against VLRS; check names what it took it for
  check law <citation> --source <dir> [--pin <sha256:...>] [--text <file>] [--json]
                                    compare one citation with a local Source, without fetching or using a cache
  check seal <file> [<file>...]     check a Seal statement, and the files it points at that you give
  check seal fingerprint <file>     print the fingerprint of a file's bytes
  check seal canonical <file>       print a JSON file in its canonical form (RFC 8785)
  check register <register.json> [--records=<records.csv>] [--expect=<expected.json>]
                                    check a register's facts export against VCRS
  check register export <register.json> --records=<records.csv>
                                    print the register and its records as one export.json
  check register statement <register.json> [--records=...] --level=<level> [--auditor-...=...] [--issued-on=...]
                                    draft the conformance statement
  check register manifest <register.json> [--records=...]
                                    print the snapshot manifest
  check register proof <register.json> --record=<id> [--records=...]
                                    print a record's inclusion proof
  check register verify <proof.json> (--root=<sha256:...> | --manifest=<manifest.json>)
                                    check an inclusion proof against a root or a manifest
  check finding validate <file>     check a private finding submission (draft, made-up cases only) and print its fingerprint
  check finding submit <file> [--confirm=<sha256:...>]
                                    show the submission; send it only with the fingerprint it shows
  check finding receipt <receipt>   read one of your own receipts
  check source install [--from <release>]
                                    install the source-core that Source.lock names, from a release's folder
  check source test                 check the files and the expected answers of every package in Source.toml
  check source build [<folder>]     build every package in an empty folder (default: package); of a Source with
                                    more packages, each goes in <folder>/<its path>
  check source reader               build only the Source's own Rust reader, offline; test and build do this first
  check source update --from <release>
                                    show what another source-core changes, and pin it in Source.lock
  check source manifest             print as JSON how the installed source-core reads Source.toml
  check source lock [-]             check Source.lock, or a lock on stdin, and print it as JSON; runs no source-core
  check mcp                         serve validate_finding, submit_finding and get_finding_receipt over MCP on stdin

What 'check law' takes:
  a citation, a reference, a test vector, a fault row, formalisation.json, a .jsonl of fault rows or references,
  a run's folder (formalisation.json with results/), or a standard's folder (schema/ and vectors/)

Options:
  --json             print one JSON object for machines
  --source <dir>     check validity: article, paragraph, edition, dates and unit status in a built Source
  --pin <sha256:...> require this fingerprint of source.json with --source
  --text <file>      check fidelity: numbered plain text against a whole BWB article from --source (bwb-lids-v1)
  --fetch            fetch the publisher's bytes that the cache lacks, at most 2 requests a second
  --cache <dir>      the publisher's bytes on disk (default: a standard's checker/cache, else
                     $XDG_CACHE_HOME/checkable or ~/.cache/checkable); check source keeps its cores in
                     source-core/ there
  --from <release>   a source-core release on disk: a folder with its Source.lock and its binaries
  --standard <dir>   take the schemas from a standard's folder instead of the ones built in
  --package <dir>    the one package that check source tests or builds, by its path in Source.toml (default: all)
  --supports         print which version of each standard this tool implements
  --version          print the tool's version
  --help             print this

check reads only the files it is given, and check source the folder you run it in. It reaches the network only with
--fetch, and to submit a finding or read a receipt. Those two need CHECK_TOKEN and CHECK_API_URL in the environment; there is no
default address.
For one citation, integrity reports document and passage separately. Without a passage fingerprint, a VLRS
pass leaves passage identity open. No check decides whether the law applies to a case.
Exit codes: 0 passed, 1 failed or contradicted, 2 could not run, 3 insufficient evidence with --source
and no failure or contradiction.
Checkable Law, the standards check implements: https://checkablelaw.org
"
);

#[derive(Debug, Default)]
pub struct Args {
    pub json: bool,
    pub fetch: bool,
    pub cache: Option<PathBuf>,
    pub standard: Option<PathBuf>,
    pub from: Option<PathBuf>,
    pub package: Option<PathBuf>,
    pub source: Option<PathBuf>,
    pub pin: Option<String>,
    pub text: Option<PathBuf>,
    pub words: Vec<String>,
}

fn parse(raw: impl Iterator<Item = OsString>) -> Result<Args, Usage> {
    let mut args = Args::default();
    let mut raw = raw
        .map(|word| {
            word.into_string()
                .map_err(|w| Usage(format!("{} is not UTF-8", w.to_string_lossy())))
        })
        .collect::<Result<Vec<_>, _>>()?
        .into_iter();
    while let Some(word) = raw.next() {
        let mut path = |flag: &str| {
            raw.next()
                .map(PathBuf::from)
                .ok_or_else(|| Usage(format!("{flag} needs a folder")))
        };
        match word.as_str() {
            "--json" => args.json = true,
            "--fetch" => args.fetch = true,
            "--cache" => args.cache = Some(path("--cache")?),
            "--standard" => args.standard = Some(path("--standard")?),
            "--from" => args.from = Some(path("--from")?),
            "--package" => args.package = Some(path("--package")?),
            "--source" => args.source = Some(path("--source")?),
            "--text" => args.text = Some(raw.next().ok_or_else(|| Usage("--text needs a file".into()))?.into()),
            "--pin" => args.pin = Some(raw.next().ok_or_else(|| Usage("--pin needs a fingerprint".into()))?),
            flag if register::takes(flag) || finding::takes(flag) => args.words.push(word),
            flag if flag.starts_with("--") && !matches!(flag, "--help" | "--version" | "--supports") => {
                return Err(Usage(format!("unknown option {flag}")));
            }
            _ => args.words.push(word),
        }
    }
    Ok(args)
}

fn supports() -> String {
    format!(
        "check {}\n  seal      Seal {} (fingerprint, canonical JSON, statement)\n  law       VLRS {}, released, and VLRS {}, the current draft\n  register  VCRS {}\n",
        env!("CARGO_PKG_VERSION"),
        checkable_seal::SEAL_VERSION,
        checkable_vlrs::RELEASED.join(", "),
        checkable_vlrs::DRAFT,
        checkable_vcrs::STANDARD_VERSION,
    )
}

fn run(args: &Args) -> Result<Outcome, Usage> {
    let words: Vec<&str> = args.words.iter().map(String::as_str).collect();
    let asked = |flag: &str| words.contains(&flag);
    if asked("--help") {
        return Ok(Outcome::text(HELP));
    }
    if asked("--version") {
        return Ok(Outcome::text(&format!("check {}\n", env!("CARGO_PKG_VERSION"))));
    }
    if asked("--supports") {
        return Ok(Outcome::text(&supports()));
    }
    if let Some(option) = words.iter().find(|w| register::takes(w))
        && words.first() != Some(&"register")
    {
        return Err(Usage(format!("unknown option {option}")));
    }
    if let Some(option) = words.iter().find(|w| finding::takes(w))
        && words.first() != Some(&"finding")
    {
        return Err(Usage(format!("unknown option {option}")));
    }
    for (option, given) in [("--from", &args.from), ("--package", &args.package)] {
        if given.is_some() && words.first() != Some(&"source") {
            return Err(Usage(format!("unknown option {option}")));
        }
    }
    if args.text.is_some() && args.source.is_none() {
        return Err(Usage("--text needs --source".into()));
    }
    if args.pin.is_some() && args.source.is_none() {
        return Err(Usage("--pin needs --source".into()));
    }
    if args.source.is_some()
        && (words.first() != Some(&"law") || args.fetch || args.cache.is_some() || args.standard.is_some())
    {
        return Err(Usage(
            "--source takes one law citation without --fetch, --cache or --standard".into(),
        ));
    }
    match words.as_slice() {
        [] | ["help", ..] => Ok(Outcome::text(HELP)),
        ["seal", rest @ ..] => seal::run(rest),
        ["law", path] => law::run(path, args),
        ["law", ..] => Err(Usage("check law takes one path".into())),
        ["register", rest @ ..] => register::run(rest, args),
        ["finding", rest @ ..] => finding::run(rest, args),
        ["source", rest @ ..] => source::run(rest, args),
        ["mcp"] => mcp::serve(&finding::tools(), std::io::stdin().lock(), std::io::stdout().lock())
            .map(|()| Outcome::text(""))
            .map_err(|e| Usage(format!("mcp: {e}"))),
        [other, ..] => Err(Usage(format!(
            "unknown subject '{other}': check law, check seal, check register, check finding, check source or check mcp"
        ))),
    }
}

fn main() -> ExitCode {
    let args = match parse(std::env::args_os().skip(1)) {
        Ok(args) => args,
        Err(usage) => return output::usage(&usage, std::env::args_os().any(|a| a == "--json")),
    };
    match run(&args) {
        Ok(outcome) => outcome.print(args.json),
        Err(usage) => output::usage(&usage, args.json),
    }
}
