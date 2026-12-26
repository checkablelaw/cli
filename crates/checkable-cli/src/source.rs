use crate::Args;
use crate::cache;
use crate::output::{Outcome, Usage};
use checkable_seal::{Fingerprint, Value, parse, write};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const LOCK: &str = "source.lock";
const PACKAGE: &str = "package";
/// The Rust that builds a reader, the same for every maker and in CI, whatever a rust-toolchain.toml says.
const RUST: &str = "1.88";

/// What `source.lock` pins: one release of source-core, with the SHA-256 of its binary for each platform.
#[derive(Debug, PartialEq)]
struct Lock {
    version: String,
    commit: String,
    sha256: BTreeMap<String, String>,
}

/// Why a command stopped: the Source or a release has a problem (exit code 1), or check could not run (2).
#[derive(Debug)]
enum Stop {
    Failed(String),
    Usage(Usage),
}

impl From<Usage> for Stop {
    fn from(usage: Usage) -> Self {
        Stop::Usage(usage)
    }
}

/// A core's answer: what it printed, or why it refused the Source.
type Answer = Result<String, String>;

pub fn run(words: &[&str], args: &Args) -> Result<Outcome, Usage> {
    let cores = args
        .cache
        .clone()
        .unwrap_or_else(cache::default_dir)
        .join("source-core");
    let from = args.from.as_deref();
    let package = args.package.as_deref();
    if package.is_some() && !matches!(words, ["test" | "build" | "reader", ..]) {
        return Err(Usage(
            "--package goes with check source test, build and reader: the packages share one source.lock".into(),
        ));
    }
    let done = match (words, from) {
        (["install"], _) => install(&cores, from),
        (["update"], Some(release)) => update(&cores, release),
        (["update"], None) => Err(Stop::Usage(Usage(
            "source-core has no public release yet: give a release's folder, with check source update --from <folder>"
                .into(),
        ))),
        (["test" | "build" | "reader", ..], Some(_)) => Err(Stop::Usage(Usage(
            "--from goes with check source install and check source update".into(),
        ))),
        (["test"], None) => test(&cores, package),
        (["reader"], None) => enter(package)
            .map_err(Stop::from)
            .and_then(|root| reader(&root))
            .map(|built| {
                if built.is_empty() {
                    "reader.conf names no reader to build\n".into()
                } else {
                    built
                }
            }),
        (["build"], None) => build(&cores, package, PACKAGE.as_ref()),
        (["build", folder], None) => match (package, std::path::absolute(folder)) {
            (None, _) => build(&cores, None, folder.as_ref()),
            (_, Ok(folder)) => build(&cores, package, &folder),
            (_, Err(e)) => Err(Usage(format!("{folder}: {e}")).into()),
        },
        _ => Err(Stop::Usage(Usage(
            "check source takes 'install', 'test', 'build [<empty folder>]', 'reader' or 'update'".into(),
        ))),
    };
    let (passed, out, err) = match done {
        Ok(out) => (true, out, String::new()),
        Err(Stop::Failed(err)) => (false, String::new(), err),
        Err(Stop::Usage(usage)) => return Err(usage),
    };
    if args.json {
        let answer = Value::Object(vec![
            ("passed".into(), Value::Bool(passed)),
            ("text".into(), Value::String(out + &err)),
        ]);
        return Ok(Outcome::Printed {
            out: write(&answer) + "\n",
            err: String::new(),
            code: u8::from(!passed),
        });
    }
    Ok(Outcome::Printed {
        out,
        err,
        code: u8::from(!passed),
    })
}

fn install(cores: &Path, from: Option<&Path>) -> Result<String, Stop> {
    let lock = Lock::read(Path::new(LOCK))?;
    let path = lock.path(cores)?;
    if lock.verified(&path)? {
        return Ok(format!("{} is already installed\n", lock.name()));
    }
    let Some(release) = from else {
        return Err(Usage(format!(
            "{} isn't installed here, and source-core has no public release yet: give the release's folder, with \
             check source install --from <folder>",
            lock.name()
        ))
        .into());
    };
    lock.install(&path, release)?;
    Ok(format!("installed {}\n", lock.name()))
}

/// Goes to the package of a Source that holds more than one, and gives the Source's own folder. `source.lock` has to
/// be read before.
fn enter(package: Option<&Path>) -> Result<PathBuf, Usage> {
    let root = folder(".")?;
    if let Some(package) = package {
        std::env::set_current_dir(package).map_err(|e| Usage(format!("{}: {e}", package.display())))?;
    }
    Ok(root)
}

fn test(cores: &Path, package: Option<&Path>) -> Result<String, Stop> {
    let lock = Lock::read(Path::new(LOCK))?;
    let core = lock.installed(cores)?;
    let built = reader(&enter(package)?)?;
    let scratch = Scratch::new()?;
    let out = checked(&core, &scratch.0.join(PACKAGE))?.map_err(Stop::Failed)?;
    Ok(format!(
        "{built}{out}passed with {}: the files, and every answer in cases.json\n",
        lock.name()
    ))
}

fn build(cores: &Path, package: Option<&Path>, folder: &Path) -> Result<String, Stop> {
    let lock = Lock::read(Path::new(LOCK))?;
    let core = lock.installed(cores)?;
    let built = reader(&enter(package)?)?;
    let out = ask(&core, &["build-package".as_ref(), folder.as_os_str()])?.map_err(Stop::Failed)?;
    Ok(format!("{built}{out}built with {}\n", lock.name()))
}

/// Changes `source.lock` only as its last step, so that whatever goes wrong before it leaves the Source on the core
/// it had.
fn update(cores: &Path, release: &Path) -> Result<String, Stop> {
    let old = Lock::read(Path::new(LOCK))?;
    let path = release.join(LOCK);
    let bytes = read(&path)?;
    let new = Lock::parse(&bytes, &path)?;
    if new == old {
        return Ok(format!("{LOCK} already pins {}, and nothing changed\n", old.name()));
    }
    let before = old.installed(cores)?;
    let after = new.path(cores)?;
    if !new.verified(&after)? {
        new.install(&after, release)?;
    }

    let difference = if !Path::new("facts.json").is_file() {
        "there is no facts.json here, so no package is compared, and the new core may refuse one. Before you commit, \
         run check source test and check source build for each package, with --package <folder>\n"
            .into()
    } else if programs()?.is_empty() {
        compared(&old, &before, &new, &after)?
    } else {
        "reader.conf names programs of this Source, and an update runs none of them, so the package isn't compared, \
         and the new core may refuse it. Before you commit, run check source test and check source build, for each \
         package if there are more\n"
            .into()
    };

    let part = PathBuf::from(format!(".{LOCK}.{}", std::process::id()));
    fs::write(&part, &bytes)
        .and_then(|()| fs::rename(&part, LOCK))
        .map_err(|e| {
            let _ = fs::remove_file(&part);
            Usage(format!("{LOCK}: {e}; it still pins {}", old.name()))
        })?;
    Ok(format!(
        "{LOCK}: {} is now {}\n{difference}\
         This update changed only {LOCK}. Commit it together with every file you change for the new core: one git \
         revert then takes all of it back\n\
         To go back before you commit: git stash push -u {LOCK} <those files>, which keeps your changes in the stash\n\
         After either: check source install, then check source test, for each package if there are more\n",
        old.name(),
        new.name()
    ))
}

fn compared(old: &Lock, before: &Path, new: &Lock, after: &Path) -> Result<String, Stop> {
    let scratch = Scratch::new()?;
    let (was, is) = (scratch.0.join("old"), scratch.0.join("new"));
    if let Err(problem) = checked(after, &is)? {
        return Err(Stop::Failed(format!(
            "{problem}{} refuses this Source, so {LOCK} still pins {}\n",
            new.name(),
            old.name()
        )));
    }
    Ok(match checked(before, &was)? {
        Ok(_) => difference(&files(&was)?, &files(&is)?),
        Err(problem) => format!(
            "{problem}{} refuses this Source as it is now, so there is no package to compare with, and going back \
             takes more than {LOCK}\n",
            old.name()
        ),
    })
}

/// The commands that `reader.conf` gives in its `.program` lines, read as source-core reads them.
fn programs() -> Result<Vec<String>, Usage> {
    let bytes = match fs::read("reader.conf") {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(Usage(format!("reader.conf: {e}"))),
    };
    Ok(String::from_utf8_lossy(&bytes)
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .filter(|(key, _)| key.trim().ends_with(".program"))
        .map(|(_, command)| command.trim().to_string())
        .collect())
}

/// Builds the Source's own reader when `reader.conf` runs a program from `reader/target/release/`, in this folder or,
/// for a package, in one above it up to `root`. This runs code of the Source, so only a test or a build may call it.
fn reader(root: &Path) -> Result<String, Stop> {
    let commands = programs()?;
    let named: BTreeSet<&str> = commands
        .iter()
        .flat_map(|command| command.split_whitespace())
        .map(|word| word.strip_prefix("./").unwrap_or(word))
        .filter(|word| word.contains("reader/target/"))
        .collect();
    let mut projects = BTreeSet::new();
    for program in &named {
        // The build empties target/ first, so a path must not lead anywhere else.
        let project = program.rsplit_once("/target/release/").and_then(|(project, name)| {
            let above = project.strip_suffix("reader")?;
            let plain = !name.is_empty()
                && !name.starts_with('.')
                && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
            (plain && above.replace("../", "").is_empty()).then_some(project)
        });
        let Some(project) = project else {
            return Err(Stop::Failed(format!(
                "reader.conf names {program}: a reader that check builds is reader/target/release/<name>, or for a \
                 package ../reader/target/release/<name>\n"
            )));
        };
        for file in ["Cargo.toml", "Cargo.lock"] {
            if !Path::new(project).join(file).is_file() {
                return Err(Stop::Failed(format!(
                    "reader.conf names a reader to build, and {project}/{file} is missing\n"
                )));
            }
        }
        if !folder(project)?.starts_with(root) {
            return Err(Stop::Failed(format!("{project} is outside this Source\n")));
        }
        projects.insert(project);
    }
    for project in projects {
        cargo_build(project)?;
    }
    if let Some(program) = named.iter().find(|program| !Path::new(program).is_file()) {
        return Err(Stop::Failed(format!(
            "reader.conf names {program}, and building the reader doesn't make it\n"
        )));
    }
    Ok(named
        .iter()
        .fold(String::new(), |said, program| said + "built " + program + "\n"))
}

fn cargo_build(project: &str) -> Result<(), Stop> {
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
    let target = Path::new(project).join("target");
    empty(&target).map_err(|e| Usage(format!("{}: {e}", target.display())))?;
    let output = cargo(&["build", "--release", "--locked", "--offline", "--target-dir", "target"])
        .map_err(|e| missing(&e.to_string()))?;
    if output.status.success() {
        return Ok(());
    }
    Err(Stop::Failed(format!(
        "{}the reader in {project}/ doesn't build offline with Rust {RUST}: cargo's message above says why\n",
        String::from_utf8_lossy(&output.stderr)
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

/// Everything `check source test` asks of a core. The core asks the questions in `cases.json` while it builds.
fn checked(core: &Path, package: &Path) -> Result<Answer, Usage> {
    match ask(core, &["check-inputs".as_ref()])? {
        Ok(out) => Ok(ask(core, &["build-package".as_ref(), package.as_os_str()])?.map(|_| out)),
        refused => Ok(refused),
    }
}

fn ask(core: &Path, arguments: &[&std::ffi::OsStr]) -> Result<Answer, Usage> {
    let output = Command::new(core)
        .args(arguments)
        .stdin(Stdio::null())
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
    fn read(path: &Path) -> Result<Self, Usage> {
        Self::parse(&read(path)?, path)
    }

    fn parse(bytes: &[u8], path: &Path) -> Result<Self, Usage> {
        let wrong = |problem: &str| Usage(format!("{}: {problem}", path.display()));
        let value = parse(bytes).map_err(|refused| wrong(&refused.to_string()))?;
        let [format, core] = fields(&value, ["format", "source-core"]).map_err(|e| wrong(&e))?;
        if *format != Value::int(1) {
            return Err(wrong("this check reads format 1 only"));
        }
        let [version, commit, sha256] = fields(core, ["version", "commit", "sha256"]).map_err(|e| wrong(&e))?;
        let version = version
            .as_str()
            .filter(|v| {
                v.starts_with(|c: char| c.is_ascii_digit())
                    && v.bytes().all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b))
            })
            .ok_or_else(|| wrong("version isn't a version, such as 0.1.0"))?;
        let commit = commit
            .as_str()
            .filter(|c| is_hex(c, 40))
            .ok_or_else(|| wrong("commit isn't a full commit of 40 lowercase hex digits"))?;
        let mut platforms = BTreeMap::new();
        for (platform, digest) in sha256.as_object().unwrap_or_default() {
            let digest = digest
                .as_str()
                .filter(|d| is_hex(d, 64))
                .ok_or_else(|| wrong(&format!("the sha256 of {platform} isn't 64 lowercase hex digits")))?;
            platforms.insert(platform.clone(), digest.to_string());
        }
        if platforms.is_empty() {
            return Err(wrong("sha256 names no platform"));
        }
        Ok(Lock {
            version: version.to_string(),
            commit: commit.to_string(),
            sha256: platforms,
        })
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
    fn verified(&self, path: &Path) -> Result<bool, Usage> {
        match fs::read(path) {
            Ok(bytes) => Ok(Fingerprint::of(&bytes).hex() == self.digest()?),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
            Err(e) => Err(Usage(format!("{}: {e}", path.display()))),
        }
    }

    /// The core to run, checked again each time, because the cache is a folder anyone can write in.
    fn installed(&self, cores: &Path) -> Result<PathBuf, Stop> {
        let path = self.path(cores)?;
        if self.verified(&path)? {
            return Ok(std::path::absolute(&path).map_err(|e| Usage(format!("{}: {e}", path.display())))?);
        }
        if path.exists() {
            return Err(Stop::Failed(format!(
                "{} isn't the {} that {LOCK} names: its bytes changed. Run check source install\n",
                path.display(),
                self.name()
            )));
        }
        Err(Usage(format!(
            "{} isn't installed here: run check source install",
            self.name()
        ))
        .into())
    }

    fn install(&self, path: &Path, release: &Path) -> Result<(), Stop> {
        let file = release.join(format!("source-core-{}-{}", self.version, platform()));
        let bytes = read(&file)?;
        let (got, named) = (Fingerprint::of(&bytes).hex(), self.digest()?);
        if got != named {
            return Err(Stop::Failed(format!(
                "{} has SHA-256 {got}, and the lock names {named}. Nothing was installed\n",
                file.display()
            )));
        }
        let part = path.with_extension(format!("part-{}", std::process::id()));
        path.parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| write_program(&part, &bytes))
            .and_then(|()| fs::rename(&part, path))
            .map_err(|e| {
                let _ = fs::remove_file(&part);
                Usage(format!("{}: {e}", path.display()))
            })?;
        Ok(())
    }
}

fn write_program(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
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

fn is_hex(text: &str, length: usize) -> bool {
    text.len() == length && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The named fields of an object that has these and no others. An unknown field may be one that a newer check obeys.
fn fields<'a, const N: usize>(value: &'a Value, names: [&str; N]) -> Result<[&'a Value; N], String> {
    let object = value.as_object().ok_or("a lock and its source-core are objects")?;
    if let Some((name, _)) = object.iter().find(|(name, _)| !names.contains(&name.as_str())) {
        return Err(format!("unknown field {name}"));
    }
    let mut found = [value; N];
    for (place, name) in found.iter_mut().zip(names) {
        *place = value.get(name).ok_or_else(|| format!("{name} is missing"))?;
    }
    Ok(found)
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
