mod cache;
mod commands;
mod docs;
mod fidelity;
mod finding;
mod law;
mod mcp;
mod output;
mod register;
mod run;
mod seal;
mod source;
mod terminal;

use output::{Outcome, Usage};
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Debug, Default)]
pub struct Args {
    pub json: bool,
    pub raw: bool,
    pub fetch: bool,
    pub cache: Option<PathBuf>,
    pub standard: Option<PathBuf>,
    pub from: Option<PathBuf>,
    /// The release of source-core that `check source init` or `update` was asked for.
    pub core_version: Option<String>,
    pub from_package: Option<PathBuf>,
    pub package: Option<PathBuf>,
    pub source: Option<PathBuf>,
    pub pin: Option<String>,
    pub text: Option<PathBuf>,
    pub published: Option<PathBuf>,
    pub published_before: Option<PathBuf>,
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
            "--raw" => args.raw = true,
            "-h" => args.words.push("--help".into()),
            "--fetch" => args.fetch = true,
            "--cache" => args.cache = Some(path("--cache")?),
            "--standard" => args.standard = Some(path("--standard")?),
            "--from" => args.from = Some(path("--from")?),
            // Elsewhere --version asks for the version of check itself.
            "--version"
                if matches!(args.words.as_slice(), [source, command, ..]
                    if source == "source" && matches!(command.as_str(), "init" | "update")) =>
            {
                args.core_version = Some(raw.next().ok_or_else(|| {
                    Usage("--version needs a version of source-core, such as 0.20.0-datasets.4".into())
                })?);
            }
            "--from-package" if args.from_package.is_none() => args.from_package = Some(path("--from-package")?),
            "--package" => {
                let member = path("--package")?;
                if args.package.is_some() || member.as_os_str().is_empty() {
                    return Err(Usage(
                        "Give one dataset path with --package, or omit it for all datasets".into(),
                    ));
                }
                args.package = Some(member);
            }
            "--source" => args.source = Some(path("--source")?),
            "--text" => args.text = Some(raw.next().ok_or_else(|| Usage("--text needs a file".into()))?.into()),
            "--pin" => args.pin = Some(raw.next().ok_or_else(|| Usage("--pin needs a fingerprint".into()))?),
            "--published" => {
                args.published = Some(
                    raw.next()
                        .ok_or_else(|| Usage("--published needs a file".into()))?
                        .into(),
                );
            }
            "--published-before" => {
                args.published_before = Some(
                    raw.next()
                        .ok_or_else(|| Usage("--published-before needs a file".into()))?
                        .into(),
                );
            }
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
    if args.raw && !matches!(words.first(), Some(&"docs" | &"law")) {
        return Err(Usage("--raw goes with check docs or check law".into()));
    }
    if matches!(words.as_slice(), [] | ["--version"])
        && std::env::args_os().len() == words.len() + 1
        && std::env::var_os("CI").is_none()
        && let Some(screen) = terminal::Screen::detect(args)
    {
        return Ok(screen.welcome(words.is_empty()));
    }
    if asked("--help") || words.is_empty() || words.first() == Some(&"help") {
        return commands::help(&words, args.json);
    }
    if asked("--version") {
        return Ok(Outcome::text(&format!("check {}\n", env!("CARGO_PKG_VERSION"))));
    }
    if asked("--supports") {
        return Ok(commands::supports(supports(), args.json));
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
    if args.from_package.is_some() && (words != ["source", "restore"] || args.fetch) {
        return Err(Usage(
            "--from-package requires check source restore without --fetch".into(),
        ));
    }
    if args.published.is_some() && words.first() != Some(&"run") {
        return Err(Usage("unknown option --published".into()));
    }
    if args.published_before.is_some() && words.first() != Some(&"run") {
        return Err(Usage("unknown option --published-before".into()));
    }
    if args.published_before.is_some() && args.published.is_none() {
        return Err(Usage("--published-before needs --published".into()));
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
        ["docs", rest @ ..] => docs::run(rest, args),
        ["seal", rest @ ..] => seal::run(rest),
        ["law", path] => law::run(path, args),
        ["law", ..] => Err(Usage("check law takes one path".into())),
        ["run", path] => run::run(path, args),
        ["run", ..] => Err(Usage("check run takes one folder".into())),
        ["register", rest @ ..] => register::run(rest, args),
        ["finding", rest @ ..] => finding::run(rest, args),
        ["source", rest @ ..] => source::run(rest, args),
        ["mcp"] => {
            let mut tools = finding::tools();
            tools.push(docs::tool());
            mcp::serve(&tools, std::io::stdin().lock(), std::io::stdout().lock())
                .map(|()| Outcome::text(""))
                .map_err(|e| Usage(format!("mcp: {e}")))
        }
        _ => Err(commands::invalid(&words)),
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
