use crate::mcp::object;
use crate::output::{Outcome, Usage};
use checkable_seal::{Value, write};
use clap::{Arg, ArgAction, Command};

fn tree() -> Command {
    let flag = |name, help| Arg::new(name).long(name).action(ArgAction::SetTrue).help(help);
    let option = |name, value, help| Arg::new(name).long(name).value_name(value).help(help);
    let cache = option(
        "cache",
        "DIR",
        "Use this cache instead of $XDG_CACHE_HOME/checkable or ~/.cache/checkable",
    );
    let package = option(
        "package",
        "DIR",
        "Select one dataset by its manifest path, e.g. datasets/tea (default: all)",
    );
    let release = option(
        "from",
        "RELEASE",
        "Trusted local folder containing Source.lock and the core binary. No download.",
    );
    // Under the name of the flag that prints check's own version, so that this one takes its place for these commands.
    let core = Arg::new("version")
        .long("version")
        .action(ArgAction::Set)
        .value_name("VERSION")
        .conflicts_with("from")
        .help("Download this source-core: 0.20.0-datasets.4 or 0.20.0-article-span.2 (default)");
    let other = core
        .clone()
        .help("Download this source-core: 0.19.0, 0.20.0-datasets.4 or 0.20.0-article-span.2 (default)");
    let file = Arg::new("FILE").required(true);
    let raw = flag("raw", "Print the original text without terminal formatting");
    let records = option("records", "CSV", "Read records from this CSV").require_equals(true);
    let source = Command::new("source").about("Create, check or build a Source from its root")
        .after_help("From an empty folder:\n  check source init\n  check source build\ninit, install and update download source-core from GitHub for Linux, and keep it only with the SHA-256 that check holds for that release. Offline, or for another release, unpack it in ../release:\n  check source init tea --from ../release\nIn an existing Source, run check source install, and check source manifest to see dataset paths.")
        .subcommand(Command::new("init").about("Create and test a Source with one invented dataset").arg(Arg::new("NAME").help("First dataset name, e.g. tea (default: after this folder)")).arg(release.clone()).arg(core).arg(cache.clone()).after_help("Use an empty folder. Without --from, init downloads source-core, unless Source.lock already pins an installed core. It keeps a Source.lock that is there.\n  check source init\n  check source init tea --from ../release"))
        .subcommand(Command::new("lock").about("Inspect Source.lock as JSON without running the core").arg(Arg::new("-").help("Read a lock from stdin")))
        .subcommand(Command::new("install").about("Install the core pinned by Source.lock").arg(release.clone()).arg(cache.clone()).after_help("Without --from, install downloads the core when Source.lock is the lock of a release that check knows: 0.19.0, 0.20.0-datasets.4 or 0.20.0-article-span.2.\nIf Source.lock is missing, restore it unchanged from a trusted release.\nFor the guide's unpacked 0.19.0 release, run:\n  check source install --from ../source-core-0.19.0\n  check source test"))
        .subcommand(Command::new("test").about("Check files and expected answers offline").arg(package.clone()).arg(cache.clone()).after_help("If bytes differ, restore a trusted original or stop. Never rewrite digests to pass."))
        .subcommand(Command::new("build").about("Build checked packages offline").arg(Arg::new("FOLDER").help("New or empty destination (default: package)")).arg(package.clone()).arg(cache.clone()).after_help("Keep existing packages intact. For a fresh directory:\n  check source build package-new --json\nGuide:\n  check docs building-a-source#reusing-the-core-offline"))
        .subcommand(Command::new("restore").about("List missing originals offline. Verify all before restoring any.").arg(package.clone()).arg(cache.clone()).arg(flag("fetch", "Download missing XML from supported publishers")).arg(option("from-package", "DIR", "Restore one dataset from a built package containing source.json and inputs/").conflicts_with("fetch")))
        .subcommand(Command::new("reader").about("Build only the Source's Rust reader offline").arg(package).arg(cache.clone()))
        .subcommand(Command::new("manifest").about("Inspect Source.toml through the installed core as JSON").arg(cache.clone()))
        .subcommand(Command::new("update").about("Compare cores, then change the lock and the official workflow. Not a repair command.").arg(release).arg(other).arg(cache.clone()).after_help("Without --from, update downloads source-core 0.20.0-article-span.2, or the release after --version.\n  check source update\n  check source update --version 0.19.0\n  check source update --from ../release"));
    let law = Command::new("law").about("Check a VLRS file, run or standard; compare one citation with a local Source")
        .arg(Arg::new("PATH").required(true)).arg(cache).arg(raw.clone())
        .arg(option("source","DIR","Compare article, paragraph, edition, dates and status without fetching").conflicts_with_all(["cache","fetch","standard"]))
        .arg(option("pin","SHA256","Require this fingerprint of source.json").requires("source"))
        .arg(option("text","FILE","Compare numbered text with one whole BWB article (bwb-lids-v1)").requires("source"))
        .arg(option("standard","DIR","Read schemas from a standard checkout"))
        .arg(flag("fetch","Fetch missing publisher bytes (at most two requests a second)"))
        .after_help("Without a passage fingerprint, document integrity leaves the passage open. No check decides whether the law applies to a case.");
    let register = Command::new("register")
        .about("Check a VCRS register")
        .arg(Arg::new("REGISTER"))
        .arg(records.clone())
        .arg(option("expect", "FILE", "Compare expected results").require_equals(true))
        .subcommand(
            Command::new("export")
                .about("Write one register export")
                .arg(file.clone())
                .arg(records.clone()),
        )
        .subcommand(
            Command::new("statement")
                .about("Draft a conformance statement")
                .arg(file.clone())
                .arg(records.clone())
                .args(
                    [
                        "level",
                        "auditor-firm",
                        "auditor-standard",
                        "auditor-engagement",
                        "auditor-date",
                        "issued-on",
                    ]
                    .map(|n| Arg::new(n).long(n).require_equals(true)),
                ),
        )
        .subcommand(
            Command::new("manifest")
                .about("Print the snapshot manifest")
                .arg(file.clone())
                .arg(records.clone()),
        )
        .subcommand(
            Command::new("proof")
                .about("Print one inclusion proof")
                .arg(file.clone())
                .arg(records)
                .arg(
                    option("record", "ID", "Record to prove")
                        .require_equals(true)
                        .required(true),
                ),
        )
        .subcommand(
            Command::new("verify")
                .about("Verify a proof against a trusted root or manifest")
                .arg(file.clone())
                .args(["root", "manifest"].map(|n| Arg::new(n).long(n).require_equals(true))),
        );
    let mut root = Command::new("check").about("Check law, registers and seals against their open standards")
        .disable_help_subcommand(true)
        .arg(flag("json","Print one JSON object; combine with --help to inspect commands").global(true))
        .arg(flag("version","Print the installed version").global(true))
        .arg(flag("supports","List standards; add --json for commands and options").global(true))
        .subcommand(source).subcommand(law)
        .subcommand(Command::new("run").about("Check a run's files against its run.json, not its rows")
            .arg(Arg::new("FOLDER").required(true).help("A run's folder, or a repository that holds runs/"))
            .arg(option("published","FILE","Require a listed revision: JSON of each run's code and its run.json fingerprints, oldest first"))
            .arg(option("published-before","FILE","Require that list to keep every revision of this earlier one, in place; needs --published"))
            .after_help("A pass says the files are the ones run.json lists. It doesn't check a row or repeat the study. Without --published, a file changed together with its hash in run.json passes. Without --published-before, so does a run changed together with the list."))
        .subcommand(register)
        .subcommand(Command::new("seal").about("Check a Seal statement and its files").arg(Arg::new("FILE").num_args(1..))
            .subcommand(Command::new("fingerprint").about("Fingerprint file bytes").arg(file.clone()))
            .subcommand(Command::new("canonical").about("Print canonical JSON (RFC 8785)").arg(file.clone())))
        .subcommand(Command::new("finding").about("Work with private findings (draft, made-up cases only)")
            .subcommand(Command::new("validate").about("Validate and fingerprint a submission").arg(file.clone()))
            .subcommand(Command::new("submit").about("Preview a submission before sending it").arg(file).arg(option("confirm","SHA256","Send only with this fingerprint").require_equals(true)))
            .subcommand(Command::new("receipt").about("Read one of your receipts").arg(Arg::new("RECEIPT").required(true))))
        .subcommand(Command::new("docs").about("List or read the bundled offline guides").arg(raw).arg(Arg::new("TOPIC").help("Guide name or topic#section")).after_help("Example:\n  check docs building-a-source#installing-the-core"))
        .subcommand(Command::new("mcp").about("Serve read_docs and finding tools over MCP on stdin"))
        .after_help("For command options, try:\n  check source --help\nFor a first build:\n  check docs building-a-source#installing-the-core\nOnly --fetch, finding submission and receipt, and check source init, install and update without --from use the network. Findings need CHECK_API_URL and CHECK_TOKEN.");
    root.build();
    root
}

fn describe(command: &Command) -> Value {
    let arguments = command
        .get_arguments()
        .map(|arg| {
            object(vec![
                (
                    "name",
                    Value::String(
                        arg.get_long()
                            .map_or_else(|| arg.get_id().to_string(), |n| format!("--{n}")),
                    ),
                ),
                ("required", Value::Bool(arg.is_required_set())),
                ("takes_value", Value::Bool(arg.get_action().takes_values())),
                ("equals", Value::Bool(arg.is_require_equals_set())),
                (
                    "help",
                    Value::String(arg.get_help().map(|v| v.to_string()).unwrap_or_default()),
                ),
            ])
        })
        .collect();
    object(vec![
        ("name", Value::str(command.get_name())),
        ("options", Value::Array(arguments)),
        (
            "commands",
            Value::Array(command.get_subcommands().map(describe).collect()),
        ),
    ])
}

fn answer(command: &Command, text: String, json: bool) -> Outcome {
    if !json {
        return Outcome::Text(text);
    }
    let mut value = describe(command);
    value.set("version", Value::str(env!("CARGO_PKG_VERSION")));
    value.set("text", Value::String(text));
    Outcome::Printed {
        out: write(&value) + "\n",
        err: String::new(),
        code: 0,
    }
}

pub fn supports(text: String, json: bool) -> Outcome {
    answer(&tree(), text, json)
}

pub fn help(words: &[&str], json: bool) -> Result<Outcome, Usage> {
    let mut root = tree();
    let mut command = &mut root;
    for word in words.iter().filter(|s| !matches!(**s, "--help" | "help")) {
        if command.get_subcommands().next().is_none()
            || command.get_positionals().next().is_some() && command.find_subcommand(word).is_none()
        {
            break;
        }
        command = command.find_subcommand_mut(word).ok_or_else(|| invalid(words))?;
    }
    let text = format!(
        "check {}: {}\n\nExit codes: 0 passed, 1 failed or contradicted, 2 could not run, 3 insufficient evidence alone with --source.\nhttps://checkablelaw.org\n",
        env!("CARGO_PKG_VERSION"),
        command.render_help()
    );
    Ok(answer(command, text, json))
}

pub fn invalid(words: &[&str]) -> Usage {
    Usage(
        tree()
            .try_get_matches_from(std::iter::once("check").chain(words.iter().copied()))
            .err()
            .map_or_else(
                || "missing or invalid command; try check source --help".into(),
                |e| e.to_string(),
            ),
    )
}
