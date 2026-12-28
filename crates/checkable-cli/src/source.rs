use crate::Args;
use crate::cache;
use crate::output::{Outcome, Usage};
use checkable_seal::{Fingerprint, Value, parse, write};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

mod diagnostics;
mod init;
mod restore;
mod workflow;
use diagnostics::Diagnostics;
pub(crate) use diagnostics::Issue;
use workflow::{Held, WORKFLOW};

const LOCK: &str = "Source.lock";
const LOCK_BYTES: usize = 64 * 1024;
/// The platforms a release can hold, under the names its files use.
const PLATFORMS: [&str; 4] = [
    "aarch64-apple-darwin",
    "aarch64-unknown-linux-musl",
    "x86_64-apple-darwin",
    "x86_64-unknown-linux-musl",
];
const RELEASES: &str = "https://github.com/checkablelaw/source-template/releases";
const PACKAGE: &str = "package";
/// The releases of source-core that check takes without a folder, each with its `Source.lock` byte for byte, as
/// `checkablelaw/actions` holds them under `source-check/cores/`. check downloads only the binary, and keeps it only
/// when it has the SHA-256 that this lock names.
const TRUSTED: [(&str, &[u8]); 3] = [
    ("0.19.0", include_bytes!("../cores/0.19.0.lock")),
    ("0.20.0-datasets.4", include_bytes!("../cores/0.20.0-datasets.4.lock")),
    (
        "0.20.0-article-span.2",
        include_bytes!("../cores/0.20.0-article-span.2.lock"),
    ),
];
/// The release that init and update take when no option names one: the one whose Source check reads datasets. It is
/// named here and not found as the newest, so that a new release reaches a maker only through a check that holds its
/// lock.
const DEFAULT: &str = "0.20.0-article-span.2";
/// The lock of the one release in [`TRUSTED`] from before a Source had datasets.
const BEFORE_DATASETS: &[u8] = TRUSTED[0].1;
/// Names another place than [`RELEASES`] to download a binary from. The bytes are compared with the lock all the same.
const MIRROR: &str = "CHECK_SOURCE_RELEASES";

/// Where a core comes from.
enum Origin<'a> {
    /// A folder that holds an unpacked release.
    Folder(&'a Path),
    /// One of [`TRUSTED`], by its lock, whose binary check downloads.
    Trusted(&'static [u8]),
}

impl<'a> Origin<'a> {
    fn of(from: Option<&'a Path>, version: Option<&str>) -> Result<Self, Usage> {
        let wanted = match (from, version) {
            (Some(_), Some(_)) => {
                return Err(Usage(
                    "--from and --version don't go together: the folder after --from holds one release".into(),
                ));
            }
            (Some(release), None) => return Ok(Origin::Folder(release)),
            (None, version) => version.unwrap_or(DEFAULT),
        };
        let known = TRUSTED.iter().find(|(version, _)| *version == wanted);
        known.map(|(_, lock)| Origin::Trusted(lock)).ok_or_else(|| {
            let held: Vec<&str> = TRUSTED.iter().map(|(version, _)| *version).collect();
            Usage(format!(
                "check downloads no source-core {wanted:?}: it takes {}. For another release, unpack it from \
                 {RELEASES} and give its folder with --from",
                held.join(", ")
            ))
        })
    }

    /// The lock of this release, with its bytes.
    fn lock(&self) -> Result<(Vec<u8>, Lock), Stop> {
        match self {
            Origin::Folder(release) => {
                let path = release.join(LOCK);
                let bytes = read_lock(&path)?;
                let lock = Lock::parse(&bytes, &path)?;
                Ok((bytes, lock))
            }
            Origin::Trusted(bytes) => Ok((bytes.to_vec(), Lock::parse(bytes, Path::new(LOCK))?)),
        }
    }

    fn folder(&self) -> Option<&'a Path> {
        match self {
            Origin::Folder(release) => Some(release),
            Origin::Trusted(_) => None,
        }
    }

    /// Keeps the core that `lock` pins at `path`.
    fn install(&self, lock: &Lock, path: &Path) -> Result<(), Stop> {
        match self {
            Origin::Folder(release) => lock.install(path, release),
            Origin::Trusted(_) => {
                let base = std::env::var(MIRROR).unwrap_or_else(|_| format!("{RELEASES}/download"));
                let (bytes, url) = download(lock, &base)?;
                lock.place(path, &bytes, &url)
            }
        }
    }
}

/// The binary of a release for this platform from under `base`, with the URL it came from. The caller compares the
/// bytes with the lock, so it doesn't matter who serves them.
#[cfg(feature = "fetch")]
fn download(lock: &Lock, base: &str) -> Result<(Vec<u8>, String), Stop> {
    // No request goes out for a platform that the release has no binary for.
    lock.digest()?;
    let url = format!(
        "{}/v{version}/source-core-{version}-{}",
        base.trim_end_matches('/'),
        platform(),
        version = lock.version
    );
    let failed = |problem: String| {
        Stop::Unavailable(Issue::new(
            "core_download_failed",
            None,
            format!(
                "{url}: {}. Nothing was installed or written",
                problem.replace(char::is_control, " ")
            ),
        ))
    };
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(std::time::Duration::from_secs(120)))
        .build()
        .new_agent();
    let mut response = agent
        .get(&url)
        .header("User-Agent", cache::user_agent(std::env::var("CHECK_USER_AGENT").ok()))
        .call()
        .map_err(|e| failed(e.to_string()))?;
    let bytes = response
        .body_mut()
        .with_config()
        .limit(64 * 1024 * 1024)
        .read_to_vec()
        .map_err(|e| failed(e.to_string()))?;
    Ok((bytes, url))
}

#[cfg(not(feature = "fetch"))]
fn download(_: &Lock, _: &str) -> Result<(Vec<u8>, String), Stop> {
    Err(Usage(format!(
        "this build of check downloads no core: unpack the release from {RELEASES} and give its folder with --from"
    ))
    .into())
}
/// The Rust that builds a reader, the same for every maker and in CI, whatever a rust-toolchain.toml says.
const RUST: &str = "1.88";

/// What `Source.lock` pins: one release of source-core, with the SHA-256 of its binary for each platform.
#[derive(Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Lock {
    version: String,
    commit: String,
    sha256: BTreeMap<String, String>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct LockFile {
    format: u32,
    #[serde(rename = "source-core")]
    source_core: Lock,
}

/// One package of a Source, as the pinned core reads it from `Source.toml`.
#[derive(Debug)]
struct Package {
    dataset: Option<String>,
    /// Its folder, from the root of the Source: `.` for a Source that is one package.
    path: PathBuf,
    /// The commands of the Source's own programs, each in words, as the core runs them in that folder.
    programs: Vec<Vec<String>>,
    records_program: bool,
}

impl Package {
    fn result(&self, path: &Path) -> Value {
        let mut value = crate::mcp::object(vec![("path", Value::str(&path.to_string_lossy()))]);
        if let Some(name) = &self.dataset {
            value.set("dataset", Value::str(name));
        }
        value
    }

    /// This package's folder under `base`.
    fn under(&self, base: &Path) -> PathBuf {
        if self.path == Path::new(".") {
            base.to_path_buf()
        } else {
            base.join(&self.path)
        }
    }

    /// `text` under the package's name, or as it is for a Source that is one package.
    fn says(&self, text: &str) -> String {
        if self.path == Path::new(".") {
            text.to_string()
        } else {
            format!("{}:\n{text}", self.path.display())
        }
    }

    /// Why this package stopped a command, below what the core said of the packages before it.
    fn stops(&self, said: &str, problem: Result<String, Usage>) -> Stop {
        match problem {
            Ok(refused) => Stop::Failed(said.to_string() + &self.says(&refused)),
            Err(usage) if said.is_empty() => usage.into(),
            Err(Usage(problem)) => Stop::Usage(Usage(said.to_string() + &self.says(&problem))),
        }
    }
}

/// Why a command stopped: the Source or a release has a problem (exit code 1), or check could not run (2).
#[derive(Debug)]
enum Stop {
    Failed(String),
    Rejected(Issue),
    Usage(Usage),
    Unavailable(Issue),
}

impl From<Usage> for Stop {
    fn from(usage: Usage) -> Self {
        Stop::Usage(usage)
    }
}

/// A core's answer: what it printed, or why it refused the Source.
type Answer = Result<String, String>;

fn cache_flag(cache: Option<&Path>) -> Option<String> {
    let Some(path) = cache else { return Some(String::new()) };
    let path = path.to_str().filter(|p| !p.contains(char::is_control))?;
    Some(format!(" --cache '{}'", path.replace('\'', "'\\''")))
}

pub fn run(words: &[&str], args: &Args) -> Result<Outcome, Usage> {
    let cores = args
        .cache
        .clone()
        .unwrap_or_else(cache::default_dir)
        .join("source-core");
    let from = args.from.as_deref();
    let only = args.package.as_deref();
    if only.is_some() && !matches!(words, ["test" | "build" | "reader" | "restore", ..]) {
        return Err(Usage(
            "--package goes with check source test, build, restore and reader: the packages share one Source.lock"
                .into(),
        ));
    }
    if from.is_some() && !matches!(words, ["install" | "update" | "init"] | ["init", _]) {
        return Err(Usage("--from goes with check source init, install and update".into()));
    }
    let version = args.core_version.as_deref();
    if version.is_some() && !matches!(words, ["update" | "init"] | ["init", _]) {
        return Err(Usage("--version goes with check source init and update".into()));
    }
    let mut report = Diagnostics::default();
    let done = match words {
        ["init"] => init::run(&cores, None, from, version, &mut report),
        ["init", name] => init::run(&cores, Some(name), from, version, &mut report),
        ["install"] => install(&cores, from),
        ["update"] => Origin::of(from, version)
            .map_err(Stop::from)
            .and_then(|origin| update(&cores, &origin, args.cache.as_deref())),
        ["test"] => test(&cores, only, &mut report),
        ["restore"] => restore::run(&cores, args, &mut report),
        ["reader"] => only_reader(&cores, only),
        ["build"] => build(&cores, only, PACKAGE.as_ref(), &mut report),
        ["build", folder] => build(&cores, only, folder.as_ref(), &mut report),
        ["manifest"] => manifest(&cores),
        ["lock"] => lock(false),
        ["lock", "-"] => lock(true),
        _ => return Err(crate::commands::invalid(&[&["source"][..], words].concat())),
    };
    Ok(report.finish(words[0], done, args))
}

/// Stops when the release in the folder after `--from` has another lock than this Source.
fn of_release(lock: &Lock, from: Option<&Path>) -> Result<(), Stop> {
    match from {
        Some(release) if Lock::read(&release.join(LOCK))? != *lock => Err(Stop::Failed(format!(
            "{LOCK} isn't the one of the release in {}. Nothing was installed\n",
            release.display()
        ))),
        _ => Ok(()),
    }
}

/// Installs the core that `Source.lock` pins: from the folder after `--from`, or by download when the lock is one of
/// [`TRUSTED`]. The lock decides, so a clone of a Source gets the core its maker pinned.
fn install(cores: &Path, from: Option<&Path>) -> Result<String, Stop> {
    let bytes = read_lock(Path::new(LOCK))?;
    let lock = Lock::parse(&bytes, Path::new(LOCK))?;
    of_release(&lock, from)?;
    let path = lock.path(cores)?;
    if lock.verified(&path)? {
        return Ok(format!("{} is already installed\n", lock.name()));
    }
    let origin = match (from, TRUSTED.iter().find(|(_, known)| *known == bytes)) {
        (Some(release), _) => Origin::Folder(release),
        (None, Some((_, known))) => Origin::Trusted(known),
        (None, None) => {
            return Err(Stop::Unavailable(Issue::new(
                "core_not_installed",
                Some(path),
                format!(
                    "{} isn't installed here, and check downloads only the releases it knows: unpack this one from \
                     {RELEASES}/tag/v{}",
                    lock.name(),
                    lock.version
                ),
            )));
        }
    };
    origin.install(&lock, &path)?;
    Ok(format!("installed {}\n", lock.name()))
}

/// Checks a lock by itself and prints it as JSON. It runs and installs nothing, so the lock may come from anyone.
fn lock(stdin: bool) -> Result<String, Stop> {
    let path = Path::new(if stdin { "stdin" } else { LOCK });
    let bytes = if stdin {
        let mut bytes = Vec::new();
        std::io::stdin()
            .take(LOCK_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| Usage(format!("stdin: {e}")))?;
        bytes
    } else {
        read_lock(path)?
    };
    match Lock::parse(&bytes, path) {
        Ok(lock) => Ok(lock.json()),
        Err(Usage(problem)) => Err(Stop::Failed(problem + "\n")),
    }
}

fn manifest(cores: &Path) -> Result<String, Stop> {
    let core = Lock::read(Path::new(LOCK))?.installed(cores)?;
    ask(&core, &folder(".")?, &["manifest".as_ref()])?.map_err(Stop::Failed)
}

/// The packages of this Source, which only the core reads from `Source.toml`: all of them, or the one asked for.
fn packages(core: &Path, root: &Path, only: Option<&Path>) -> Result<Vec<Package>, Stop> {
    let text = ask(core, root, &["manifest".as_ref()])?.map_err(Stop::Failed)?;
    let wrong = |problem: &str| Usage(format!("source-core manifest: {problem}"));
    let value = parse(text.as_bytes()).map_err(|refused| wrong(&refused.to_string()))?;
    if value.get("format") != Some(&Value::int(1)) {
        return Err(wrong("this check reads format 1 only").into());
    }
    let mut packages = Vec::new();
    for package in value.get("packages").and_then(Value::as_array).unwrap_or_default() {
        let path = package
            .get("path")
            .and_then(Value::as_str)
            .map(PathBuf::from)
            .filter(|path| {
                path == Path::new(".")
                    || !path.as_os_str().is_empty() && path.components().all(|c| matches!(c, Component::Normal(_)))
            })
            .ok_or_else(|| wrong("a package's path isn't a folder in this Source"))?;
        let declared = package
            .get("programs")
            .and_then(Value::as_array)
            .ok_or_else(|| wrong("a package's programs aren't a list of commands"))?;
        let programs = declared
            .iter()
            .map(|program| words(program.get("command")?))
            .collect::<Option<_>>()
            .ok_or_else(|| wrong("a package's programs aren't a list of commands"))?;
        let dataset = match package.get("dataset") {
            None => None,
            Some(Value::String(name))
                if path.to_str() == Some(&format!("datasets/{name}"))
                    && !name.is_empty()
                    && !name.contains(['/', '\\'])
                    && name != "." =>
            {
                Some(name.clone())
            }
            _ => return Err(wrong("dataset name and folder disagree").into()),
        };
        packages.push(Package {
            path,
            programs,
            records_program: declared
                .iter()
                .any(|p| p.get("use").and_then(Value::as_str) == Some("records")),
            dataset,
        });
    }
    if packages.is_empty() {
        return Err(wrong("it names no package").into());
    }
    for package in packages.iter().filter(|p| p.path != Path::new(".")) {
        if let Some(name) = spelled(&root.join(&package.path), LOCK)?.first() {
            return Err(Stop::Failed(format!(
                "{} doesn't belong there: the packages of a Source share the one {LOCK} in its root\n",
                package.path.join(name).display()
            )));
        }
    }
    let Some(only) = only else { return Ok(packages) };
    let plain = |path: &Path| -> PathBuf { path.components().filter(|c| *c != Component::CurDir).collect() };
    let held: Vec<String> = packages.iter().map(|p| p.path.display().to_string()).collect();
    packages.retain(|package| plain(&package.path) == plain(only));
    if packages.is_empty() {
        return Err(Usage(format!(
            "{} isn't a package of this Source; it holds {}",
            only.display(),
            held.join(", ")
        ))
        .into());
    }
    Ok(packages)
}

fn words(command: &Value) -> Option<Vec<String>> {
    let words = command.as_array()?.iter();
    words.map(|word| word.as_str().map(str::to_string)).collect()
}

fn test(cores: &Path, only: Option<&Path>, report: &mut Diagnostics) -> Result<String, Stop> {
    let lock = Lock::read(Path::new(LOCK))?;
    let core = lock.installed(cores)?;
    let root = folder(".")?;
    let packages = packages(&core, &root, only)?;
    let built = readers(&root, &packages)?;
    let mut said = String::new();
    let scratch = Scratch::new()?;
    for package in &packages {
        let problem = match checked(&core, &root, package, &scratch.0.join(PACKAGE), report) {
            Ok(Ok(out)) => {
                said += &package.says(&out);
                if package.dataset.is_some() {
                    report.packages.push(package.result(&package.path));
                }
                continue;
            }
            Ok(Err(refused)) => Ok(refused),
            Err(usage) => Err(usage),
        };
        return Err(package.stops(&said, problem));
    }
    Ok(format!(
        "{built}{said}passed with {}: the files, and every expected answer\n",
        lock.name()
    ))
}

fn build(cores: &Path, only: Option<&Path>, base: &Path, report: &mut Diagnostics) -> Result<String, Stop> {
    let lock = Lock::read(Path::new(LOCK))?;
    let core = lock.installed(cores)?;
    let root = folder(".")?;
    let packages = packages(&core, &root, only)?;
    let built = readers(&root, &packages)?;
    let mut said = String::new();
    let mut done: Vec<PathBuf> = Vec::new();
    for package in &packages {
        let problem = match package_in(&core, &root, package, base, report) {
            Ok(Ok((out, path))) => {
                report.built(package, &path);
                said += &package.says(&out);
                done.push(path);
                continue;
            }
            Ok(Err(refused)) => Ok(refused),
            Err(usage) => Err(usage),
        };
        // Half a Source must not pass for a whole one.
        // Keep earlier findings, but retract the core's success lines and package pins.
        said = said
            .split_inclusive('\n')
            .filter(|line| !line.starts_with("built ") && !line.starts_with("pin\t"))
            .collect();
        for path in &done {
            let left = match empty(path) {
                Ok(()) => " is empty again, because a later package stopped the build\n".into(),
                Err(e) => format!(": {e}; don't use what is left there, because a later package stopped the build\n"),
            };
            said = said + &path.display().to_string() + &left;
        }
        return Err(package.stops(&said, problem));
    }
    Ok(format!("{built}{said}built with {}\n", lock.name()))
}

/// Builds one package in its folder under `base`, and gives what the core said with that folder.
fn package_in(
    core: &Path,
    root: &Path,
    package: &Package,
    base: &Path,
    report: &mut Diagnostics,
) -> Result<Result<(String, PathBuf), String>, Usage> {
    let path = std::path::absolute(package.under(base)).map_err(|e| Usage(format!("{}: {e}", base.display())))?;
    if let Some(above) = path.parent() {
        fs::create_dir_all(above).map_err(|e| Usage(format!("{}: {e}", above.display())))?;
    }
    let answer = report.ask(core, root, package, &["build-package".as_ref(), path.as_os_str()])?;
    Ok(answer.map(|out| (out, path)))
}

/// Changes the Source only as its last step, so that whatever goes wrong before it leaves the Source on the core it
/// had. That step is `Source.lock` and, with it, a workflow that is the official caller at another commit than the
/// release names: both or neither, unless check is killed between the two. A workflow of the maker's own stays, and
/// a missing one stays missing.
fn update(cores: &Path, origin: &Origin, cache: Option<&Path>) -> Result<String, Stop> {
    let was = read_lock(Path::new(LOCK))?;
    let old = Lock::parse(&was, Path::new(LOCK))?;
    let (bytes, new) = origin.lock()?;
    let (moved, note) = match (workflow::held()?, workflow::named(origin.folder(), &bytes)?) {
        (Held::Official(at), Some(to)) if at != to => (Some((at, to)), String::new()),
        (Held::Official(at), None) => (
            None,
            format!(
                "this release names no Source check workflow, so {WORKFLOW} still calls checkablelaw/actions at {at}, \
                 and check cannot tell whether that commit goes with this core\n"
            ),
        ),
        (Held::Own, Some(to)) => (
            None,
            format!(
                "{WORKFLOW} isn't the official caller, so it stays as it is. This release names commit {to} of \
                 checkablelaw/actions for its Source check\n"
            ),
        ),
        _ => (None, String::new()),
    };
    let lock_part = PathBuf::from(format!(".{LOCK}.part"));
    let workflow_part = Path::new(".source-check.yml.part");
    // No two files change in one step, so a check that was killed can have left the new lock with the old workflow.
    // This update ends with a pair either way, and says what it found.
    let left: Vec<&Path> = [lock_part.as_path(), workflow_part]
        .into_iter()
        .filter(|part| fs::symlink_metadata(part).is_ok())
        .collect();
    let finished = |said: String| {
        if left.is_empty() {
            return said;
        }
        let names: Vec<String> = left.iter().map(|part| part.display().to_string()).collect();
        for part in &left {
            let _ = fs::remove_file(part);
        }
        format!(
            "An earlier check source update was stopped before it finished, and left {}, now removed. It may have \
             changed {LOCK} without the workflow. This update found and did the following\n{said}",
            names.join(" and ")
        )
    };
    if new == old {
        let Some((at, to)) = moved else {
            return Ok(finished(format!(
                "{LOCK} already pins {}, and nothing changed\n{note}",
                old.name()
            )));
        };
        replace(workflow_part, WORKFLOW.as_ref(), workflow::caller(&to).as_bytes())
            .map_err(|e| Usage(format!("{WORKFLOW}: {e}; it still calls checkablelaw/actions at {at}")))?;
        return Ok(finished(format!(
            "{LOCK} already pins {}\n{WORKFLOW}: checkablelaw/actions {at} is now {to}\n\
             This update changed only {WORKFLOW}, to the commit that this release names for its Source check\n",
            old.name()
        )));
    }
    let before = old.installed(cores)?;
    let after = new.path(cores)?;
    if !new.verified(&after)? {
        origin.install(&new, &after)?;
    }

    let after = new.installed(cores)?;
    let root = folder(".")?;
    let refused = |problem: String| {
        Stop::Failed(format!(
            "{problem}{} refuses this Source, so {LOCK} still pins {}\n",
            new.name(),
            old.name()
        ))
    };
    let packages = packages(&after, &root, None).map_err(|stop| match stop {
        Stop::Failed(problem) => refused(problem),
        other => other,
    })?;
    let difference = if packages.iter().all(|package| package.programs.is_empty()) {
        compared(&old, &before, &root, &packages, &after, refused)?
    } else {
        "this Source has programs of its own, and an update runs none of them, so no package is compared, and the \
         new core may refuse one. Before you commit, run check source test and check source build\n"
            .into()
    };

    let stays = |file: &str, e: std::io::Error| Usage(format!("{file}: {e}; {LOCK} still pins {}", old.name()));
    if let Some((_, to)) = &moved {
        write_part(workflow_part, workflow::caller(to).as_bytes()).map_err(|e| {
            let _ = fs::remove_file(workflow_part);
            stays(WORKFLOW, e)
        })?;
    }
    replace(&lock_part, LOCK.as_ref(), &bytes).map_err(|e| {
        let _ = fs::remove_file(workflow_part);
        stays(LOCK, e)
    })?;
    if let Some((at, _)) = &moved
        && let Err(e) = fs::rename(workflow_part, WORKFLOW)
    {
        let _ = fs::remove_file(workflow_part);
        return Err(match replace(&lock_part, LOCK.as_ref(), &was) {
            Ok(()) => stays(WORKFLOW, e),
            Err(back) => Usage(format!(
                "{WORKFLOW}: {e}, and {LOCK}: {back}. {LOCK} now pins {}, and {WORKFLOW} still calls \
                 checkablelaw/actions at {at}: put {LOCK} back before you go on",
                new.name()
            )),
        }
        .into());
    }
    let retry = cache_flag(cache).map_or_else(
        || "Reuse your cache for install and test.".into(),
        |flag| format!("check source install{flag}, then check source test{flag}"),
    );
    let (line, changed, them) = match &moved {
        Some((at, to)) => (
            format!("{WORKFLOW}: checkablelaw/actions {at} is now {to}\n"),
            vec![LOCK, WORKFLOW],
            "them",
        ),
        None => (String::new(), vec![LOCK], "it"),
    };
    Ok(finished(format!(
        "{LOCK}: {} is now {}\n{line}{difference}{note}\
         This update changed only {}. Commit {them} together with every file you change for the new core: one git \
         revert then takes all of it back\n\
         To go back before you commit: git stash push -u {} <those files>, which keeps your changes in the stash\n\
         After either: {retry}\n",
        old.name(),
        new.name(),
        changed.join(" and "),
        changed.join(" ")
    )))
}

/// Gives `to` all of `bytes` or leaves it as it was, by way of `part` on the same filesystem.
fn replace(part: &Path, to: &Path, bytes: &[u8]) -> std::io::Result<()> {
    write_part(part, bytes)
        .and_then(|()| fs::rename(part, to))
        .inspect_err(|_| {
            let _ = fs::remove_file(part);
        })
}

/// Writes `bytes` to a new file at `part`. Whatever had that name goes first and a link is never opened, because
/// writing through one can end up outside the Source.
fn write_part(part: &Path, bytes: &[u8]) -> std::io::Result<()> {
    match fs::remove_file(part) {
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    fs::File::create_new(part)?.write_all(bytes)
}

fn compared(
    old: &Lock,
    before: &Path,
    root: &Path,
    packages: &[Package],
    after: &Path,
    refused: impl Fn(String) -> Stop,
) -> Result<String, Stop> {
    let scratch = Scratch::new()?;
    let (was, is) = (scratch.0.join("old"), scratch.0.join("new"));
    for package in packages {
        if let Err(problem) = checked(after, root, package, &is, &mut Diagnostics::default())? {
            return Err(refused(package.says(&problem)));
        }
    }
    for package in packages {
        if let Err(problem) = checked(before, root, package, &was, &mut Diagnostics::default())? {
            return Ok(format!(
                "{}{} refuses this Source as it is now, so there is no package to compare with, and going back \
                 takes more than {LOCK}\n",
                package.says(&problem),
                old.name()
            ));
        }
    }
    Ok(difference(&files(&was)?, &files(&is)?))
}

fn only_reader(cores: &Path, only: Option<&Path>) -> Result<String, Stop> {
    let core = Lock::read(Path::new(LOCK))?.installed(cores)?;
    let root = folder(".")?;
    let built = readers(&root, &packages(&core, &root, only)?)?;
    Ok(if built.is_empty() {
        "Source.toml names no reader to build\n".into()
    } else {
        built
    })
}

/// Builds every reader that a package runs from `reader/target/release/`, in its own folder or in one above it up to
/// `root`, and each of them once. This runs code of the Source, so only a test or a build may call it.
fn readers(root: &Path, packages: &[Package]) -> Result<String, Stop> {
    let mut projects = BTreeSet::new();
    let mut programs = BTreeSet::new();
    for package in packages {
        for program in package
            .programs
            .iter()
            .flatten()
            .filter(|word| word.contains("reader/target/"))
        {
            // The build empties target/ first, so a path must not lead anywhere else.
            let found = program
                .strip_prefix("./")
                .unwrap_or(program)
                .rsplit_once("/target/release/")
                .filter(|(project, name)| {
                    let above = project.strip_suffix("reader");
                    let plain = !name.is_empty()
                        && !name.starts_with('.')
                        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
                    plain && above.is_some_and(|above| above.replace("../", "").is_empty())
                });
            let Some((project, name)) = found else {
                return Err(Stop::Failed(package.says(&format!(
                    "Source.toml names {program}: a reader that check builds is reader/target/release/<name>, in the \
                     package's folder or, with ../, in one above it\n"
                ))));
            };
            let place = package.under(root).join(project);
            for file in ["Cargo.toml", "Cargo.lock"] {
                if !place.join(file).is_file() {
                    return Err(Stop::Failed(package.says(&format!(
                        "Source.toml names a reader to build, and {project}/{file} is missing\n"
                    ))));
                }
            }
            let place = fs::canonicalize(&place).map_err(|e| Usage(format!("{}: {e}", place.display())))?;
            let Ok(inside) = place.strip_prefix(root) else {
                return Err(Stop::Failed(
                    package.says(&format!("{project} is outside this Source\n")),
                ));
            };
            programs.insert(inside.join("target/release").join(name));
            projects.insert(inside.to_path_buf());
        }
    }
    for project in &projects {
        cargo_build(project)?;
    }
    if let Some(program) = programs.iter().find(|program| !program.is_file()) {
        return Err(Stop::Failed(format!(
            "Source.toml names {}, and building the reader doesn't make it\n",
            program.display()
        )));
    }
    Ok(programs.iter().fold(String::new(), |said, program| {
        said + "built " + &program.display().to_string() + "\n"
    }))
}

fn cargo_build(project: &Path) -> Result<(), Stop> {
    // With an empty CARGO_HOME, a crate that only this machine has downloaded can't hide that vendor/ lacks it.
    let home = Scratch::new()?;
    let cargo = |arguments: &[&str]| {
        Command::new("cargo")
            .arg(format!("+{RUST}"))
            .args(arguments)
            .current_dir(project)
            .env("CARGO_HOME", &home.0)
            .env("RUSTUP_AUTO_INSTALL", "0")
            .env_remove("CARGO_BUILD_TARGET")
            .stdin(Stdio::null())
            .output()
    };
    let missing = |why: &str| {
        Usage(format!(
            "cargo +{RUST}: {}. This Source has a reader in Rust, so it needs rustup, and once: rustup toolchain \
             install {RUST}",
            why.trim_end()
        ))
    };
    let found = cargo(&["--version"]).map_err(|e| missing(&e.to_string()))?;
    if !found.status.success() {
        return Err(missing(&String::from_utf8_lossy(&found.stderr)).into());
    }
    let target = project.join("target");
    empty(&target).map_err(|e| Usage(format!("{}: {e}", target.display())))?;
    let output = cargo(&["build", "--release", "--locked", "--offline", "--target-dir", "target"])
        .map_err(|e| missing(&e.to_string()))?;
    if output.status.success() {
        return Ok(());
    }
    Err(Stop::Failed(format!(
        "{}the reader in {}/ doesn't build offline with Rust {RUST}: cargo's message above says why\n",
        String::from_utf8_lossy(&output.stderr),
        project.display()
    )))
}

/// Empties a folder and leaves the folder, which in CI can be the one place a build may write.
fn empty(folder: &Path) -> std::io::Result<()> {
    match fs::symlink_metadata(folder) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
        Ok(found) if !found.is_dir() => return fs::remove_file(folder),
        Ok(_) => {}
    }
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            fs::remove_dir_all(entry.path())?;
        } else {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

fn folder(path: &str) -> Result<PathBuf, Usage> {
    fs::canonicalize(path).map_err(|e| Usage(format!("{path}: {e}")))
}

/// Everything `check source test` asks of a core for one package. The core asks the questions in its cases while it
/// builds.
fn checked(
    core: &Path,
    root: &Path,
    package: &Package,
    base: &Path,
    report: &mut Diagnostics,
) -> Result<Answer, Usage> {
    match report.ask(core, root, package, &["check-inputs".as_ref()])? {
        Ok(out) => Ok(package_in(core, root, package, base, report)?.map(|_| out)),
        refused => Ok(refused),
    }
}

fn ask(core: &Path, folder: &Path, arguments: &[&OsStr]) -> Result<Answer, Usage> {
    invoke(core, folder, arguments, None, Stdio::null())
}

fn invoke(
    core: &Path,
    folder: &Path,
    arguments: &[&OsStr],
    channel: Option<&Path>,
    input: Stdio,
) -> Result<Answer, Usage> {
    let mut command = Command::new(core);
    command.env_remove("CHECKABLE_DIAGNOSTICS");
    if let Some(path) = channel {
        command.env("CHECKABLE_DIAGNOSTICS", path);
    }
    let output = command
        .args(arguments)
        .current_dir(folder)
        .stdin(input)
        .output()
        .map_err(|e| Usage(format!("{}: {e}", core.display())))?;
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    match output.status.code() {
        Some(0) => Ok(Ok(text(&output.stdout))),
        Some(1) => Ok(Err(text(&output.stdout) + &text(&output.stderr))),
        _ => Err(Usage(format!(
            "source-core stopped with {}: {}",
            output.status,
            text(&output.stderr).trim_end()
        ))),
    }
}

impl Lock {
    fn read(path: &Path) -> Result<Self, Stop> {
        Ok(Self::parse(&read_lock(path)?, path)?)
    }

    /// Reads the one layout that [`Lock::toml`] writes, and no other that TOML allows, so that no two tools can read a lock differently.
    fn parse(bytes: &[u8], path: &Path) -> Result<Self, Usage> {
        let wrong = |problem: &str| Usage(format!("{}: {problem}", path.display()));
        if bytes.len() > LOCK_BYTES {
            return Err(wrong("a lock is at most 64 KiB"));
        }
        let text = std::str::from_utf8(bytes).map_err(|_| wrong("a lock is UTF-8"))?;
        let file: LockFile = toml::from_str(text).map_err(|e| wrong(&refusal(text, &e)))?;
        if file.format != 1 {
            return Err(wrong("this check reads format 1 only"));
        }
        let lock = file.source_core;
        if !lock.version.starts_with(|c: char| c.is_ascii_digit())
            || !lock
                .version
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b))
        {
            return Err(wrong("version isn't a version, such as 0.1.0"));
        }
        if !is_hex(&lock.commit, 40) {
            return Err(wrong("commit isn't a full commit of 40 lowercase hex digits"));
        }
        if lock.sha256.is_empty() {
            return Err(wrong("sha256 names no platform"));
        }
        for (platform, digest) in &lock.sha256 {
            if !PLATFORMS.contains(&platform.as_str()) {
                return Err(wrong(&format!(
                    "{platform:?} isn't a platform of source-core: {}",
                    PLATFORMS.join(", ")
                )));
            }
            if !is_hex(digest, 64) {
                return Err(wrong(&format!(
                    "the sha256 of {platform} isn't 64 lowercase hex digits"
                )));
            }
        }
        if lock.toml() != text {
            return Err(wrong(
                "a lock has one spelling, and this isn't it: copy the one of the source-core release unchanged",
            ));
        }
        Ok(lock)
    }

    fn toml(&self) -> String {
        let platforms: String = self.sha256.iter().fold(String::new(), |all, (platform, digest)| {
            all + platform + " = \"" + digest + "\"\n"
        });
        format!(
            "format = 1\n\n[source-core]\nversion = \"{}\"\ncommit = \"{}\"\n\n[source-core.sha256]\n{platforms}",
            self.version, self.commit
        )
    }

    fn json(&self) -> String {
        let text = |text: &str| Value::String(text.to_string());
        let sha256 = self
            .sha256
            .iter()
            .map(|(platform, digest)| (platform.clone(), text(digest)));
        let core = Value::Object(vec![
            ("commit".into(), text(&self.commit)),
            ("sha256".into(), Value::Object(sha256.collect())),
            ("version".into(), text(&self.version)),
        ]);
        write(&Value::Object(vec![
            ("format".into(), Value::int(1)),
            ("source-core".into(), core),
        ])) + "\n"
    }

    fn name(&self) -> String {
        format!("source-core {} ({})", self.version, &self.commit[..12])
    }

    fn digest(&self) -> Result<&str, Usage> {
        let platform = platform();
        self.sha256.get(&platform).map(String::as_str).ok_or_else(|| {
            let held: Vec<&str> = self.sha256.keys().map(String::as_str).collect();
            Usage(format!(
                "{} has no build for this platform, {platform}; {LOCK} names {}",
                self.name(),
                held.join(", ")
            ))
        })
    }

    /// Where this core is kept: under its own SHA-256, so versions stay side by side and going back needs no download.
    fn path(&self, cores: &Path) -> Result<PathBuf, Usage> {
        Ok(cores.join(self.digest()?))
    }

    /// Whether `path` holds the very bytes the lock names.
    fn verified(&self, path: &Path) -> Result<bool, Stop> {
        match fs::read(path) {
            Ok(bytes) if Fingerprint::of(&bytes).hex() == self.digest()? => Ok(true),
            Ok(_) => Err(Stop::Rejected(Issue::new(
                "cached_core_mismatch",
                Some(path.into()),
                format!("Cannot use {}: its bytes changed.", self.name()),
            ))),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
            Err(e) => Err(Usage(format!("{}: {e}", path.display())).into()),
        }
    }

    /// The core to run, checked again each time, because the cache is a folder anyone can write in.
    fn installed(&self, cores: &Path) -> Result<PathBuf, Stop> {
        let path = self.path(cores)?;
        if self.verified(&path)? {
            return Ok(std::path::absolute(&path).map_err(|e| Usage(format!("{}: {e}", path.display())))?);
        }
        Err(Stop::Unavailable(Issue::new(
            "core_not_installed",
            Some(path),
            format!("{} isn't installed here.", self.name()),
        )))
    }

    fn install(&self, path: &Path, release: &Path) -> Result<(), Stop> {
        let file = release.join(format!("source-core-{}-{}", self.version, platform()));
        self.place(path, &read(&file)?, &file.display().to_string())
    }

    /// Keeps `bytes`, which came from `origin`, at `path` when they are the ones the lock names.
    fn place(&self, path: &Path, bytes: &[u8], origin: &str) -> Result<(), Stop> {
        let (got, named) = (Fingerprint::of(bytes).hex(), self.digest()?);
        if got != named {
            return Err(Stop::Failed(format!(
                "{origin} has SHA-256 {got}, and the lock names {named}. Nothing was installed\n"
            )));
        }
        let part = path.with_extension(format!("part-{}", std::process::id()));
        if let Some(cores) = path.parent() {
            remove_left_parts(cores);
        }
        let result = path
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| write_program(&part, bytes))
            .and_then(|()| {
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                {
                    use rustix::fs::{CWD, FlockOperation, RenameFlags, flock, renameat_with};
                    use rustix::io::Errno;
                    match renameat_with(CWD, &part, CWD, path, RenameFlags::NOREPLACE) {
                        Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) => {}
                        result => return result.map_err(Into::into),
                    }
                    match rustix::fs::link(&part, path) {
                        Err(Errno::PERM | Errno::NOSYS | Errno::NOTSUP) => {}
                        result => return result.map_err(Into::into),
                    }
                    // This filesystem offers neither no-replace operation. Serialize installers and
                    // check again under the lock. An unrelated writer could still race the rename.
                    let directory = fs::File::open(path.parent().unwrap())?;
                    flock(&directory, FlockOperation::LockExclusive)?;
                    match fs::symlink_metadata(path) {
                        Ok(_) => Err(ErrorKind::AlreadyExists.into()),
                        Err(e) if e.kind() == ErrorKind::NotFound => fs::rename(&part, path),
                        Err(e) => Err(e),
                    }
                }
                #[cfg(not(any(target_os = "linux", target_os = "macos")))]
                fs::hard_link(&part, path)
            });
        let _ = fs::remove_file(&part);
        match result {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == ErrorKind::AlreadyExists && self.verified(path)? => Ok(()),
            Err(e) => Err(Usage(format!("{}: {e}", path.display())).into()),
        }
    }
}

/// Why `text` isn't the TOML that check reads, with the line it stops at.
fn refusal(text: &str, e: &toml::de::Error) -> String {
    let line = 1 + text[..e.span().map_or(0, |span| span.start)].matches('\n').count();
    // The message quotes a file that may come from anyone, so none of it may start a line of its own.
    let message = e.message().replace(char::is_control, " ");
    format!("line {line}: {message}")
}

/// Removes what a killed install left. A younger one may be another install that still runs.
fn remove_left_parts(cores: &Path) {
    for entry in fs::read_dir(cores).into_iter().flatten().flatten() {
        let part = entry.file_name().to_string_lossy().contains(".part-");
        let age = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|at| at.elapsed().ok());
        if part && age.is_some_and(|age| age.as_secs() > 3600) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn write_program(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o755);
    options.open(path)?.write_all(bytes)
}

/// The release platform this binary runs on, under the name its own releases use.
fn platform() -> String {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("macos", arch) => format!("{arch}-apple-darwin"),
        ("linux", arch) => format!("{arch}-unknown-linux-musl"),
        (os, arch) => format!("{arch}-{os}"),
    }
}

pub(crate) fn is_hex(text: &str, length: usize) -> bool {
    text.len() == length && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The names in `folder` that a Mac takes for `name`, whose file names ignore case, and that aren't it.
fn misspelled(folder: &Path, name: &str) -> Result<Vec<String>, Usage> {
    Ok(spelled(folder, name)?
        .into_iter()
        .filter(|found| found != name)
        .collect())
}

/// The names in `folder` that are `name`, whatever their case.
fn spelled(folder: &Path, name: &str) -> Result<Vec<String>, Usage> {
    let wrong = |e: std::io::Error| Usage(format!("{}: {e}", folder.display()));
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).map_err(wrong)? {
        let entry = entry.map_err(wrong)?.file_name().to_string_lossy().into_owned();
        if entry.eq_ignore_ascii_case(name) {
            found.push(entry);
        }
    }
    Ok(found)
}

/// The bytes of a `Source.lock` under exactly that name. Every system refuses `source.lock`, which a Mac would open.
fn read_lock(path: &Path) -> Result<Vec<u8>, Stop> {
    let folder = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if let Some(name) = misspelled(folder, LOCK)?.first() {
        return Err(Usage(format!(
            "{} isn't read: a Source's lock is {LOCK}, in TOML. Remove {name}, and take {LOCK} from the source-core \
             release",
            folder.join(name).display()
        ))
        .into());
    }
    fs::read(path).map_err(|e| {
        let message = format!("{}: {e}", path.display());
        if e.kind() == ErrorKind::NotFound {
            Stop::Unavailable(Issue::new("missing_lock", Some(path.into()), message))
        } else {
            Stop::Usage(Usage(message))
        }
    })
}

fn read(path: &Path) -> Result<Vec<u8>, Usage> {
    fs::read(path).map_err(|e| Usage(format!("{}: {e}", path.display())))
}

/// A folder of its own under the system's temporary folder, gone when the command ends.
#[derive(Debug)]
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Result<Self, Usage> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |time| time.as_nanos());
        let dir = std::env::temp_dir().join(format!("check-source-{}-{now}", std::process::id()));
        fs::create_dir(&dir).map_err(|e| Usage(format!("{}: {e}", dir.display())))?;
        Ok(Scratch(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn files(root: &Path) -> Result<BTreeMap<String, Vec<u8>>, Usage> {
    let mut found = BTreeMap::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let wrong = |e: std::io::Error| Usage(format!("{}: {e}", folder.display()));
        for entry in fs::read_dir(&folder).map_err(wrong)? {
            let path = entry.map_err(wrong)?.path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let name = path.strip_prefix(root).unwrap_or(&path).display().to_string();
                found.insert(name, read(&path)?);
            }
        }
    }
    Ok(found)
}

fn difference(old: &BTreeMap<String, Vec<u8>>, new: &BTreeMap<String, Vec<u8>>) -> String {
    let gone = old
        .keys()
        .filter(|name| !new.contains_key(*name))
        .map(|name| format!("  removed  {name}\n"));
    let here = new.iter().filter_map(|(name, bytes)| match old.get(name) {
        None => Some(format!("  added    {name}\n")),
        Some(was) if was != bytes => Some(format!("  changed  {name}\n")),
        Some(_) => None,
    });
    let lines: String = gone.chain(here).collect();
    if lines.is_empty() {
        "the package is the same, byte for byte\n".into()
    } else {
        format!("the package differs:\n{lines}")
    }
}

#[cfg(all(test, unix, feature = "fetch"))]
mod tests {
    use super::*;

    /// Every lock that check holds is one that it reads, under the version it is listed by.
    #[test]
    fn the_releases_that_check_knows_have_a_lock_it_reads() {
        for (version, bytes) in TRUSTED {
            assert_eq!(Lock::parse(bytes, Path::new(LOCK)).unwrap().version, version);
        }
        assert!(matches!(Origin::of(None, None), Ok(Origin::Trusted(lock)) if lock == TRUSTED[2].1));
        assert_eq!(TRUSTED[2].0, DEFAULT);
    }

    /// The real releases are too large to keep here, so this one is made up and served from this machine.
    #[test]
    fn a_downloaded_core_is_kept_only_when_it_has_the_bytes_the_lock_names() {
        const CORE: &str = "#!/bin/sh\necho made up\n";
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}/releases/download/", server.server_addr());
        let serving = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for body in [CORE, "other bytes"] {
                let request = server.recv().unwrap();
                asked.push(request.url().to_owned());
                request.respond(tiny_http::Response::from_string(body)).unwrap();
            }
            asked
        });
        let lock = Lock {
            version: "1.2.3-trial.1".into(),
            commit: "a1".repeat(20),
            sha256: BTreeMap::from([(platform(), Fingerprint::of(CORE.as_bytes()).hex())]),
        };
        let scratch = Scratch::new().unwrap();
        let path = scratch.0.join("cores").join(lock.digest().unwrap());

        let (bytes, url) = download(&lock, &base).unwrap();
        lock.place(&path, &bytes, &url).unwrap();
        assert_eq!(fs::read(&path).unwrap(), CORE.as_bytes());
        assert!(lock.verified(&path).unwrap());
        assert_eq!(ask(&path, &scratch.0, &[]).unwrap(), Ok("made up\n".into()));

        fs::remove_file(&path).unwrap();
        let (bytes, url) = download(&lock, &base).unwrap();
        let Err(Stop::Failed(said)) = lock.place(&path, &bytes, &url) else {
            panic!("other bytes were kept");
        };
        assert!(said.contains(&url) && said.contains("Nothing was installed"), "{said}");
        assert!(!path.exists());

        let wanted = format!(
            "/releases/download/v1.2.3-trial.1/source-core-1.2.3-trial.1-{}",
            platform()
        );
        assert_eq!(serving.join().unwrap(), [wanted.clone(), wanted]);
    }
}
