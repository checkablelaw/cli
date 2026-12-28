use super::{
    Args, Diagnostics, Issue, LOCK, Lock, Package, Scratch, Stop, Usage, ask, folder, invoke, is_hex, packages,
};
use checkable_seal::{Value, parse};
use std::collections::BTreeSet;
use std::fmt::Write;
use std::fs::File;
use std::io::{Read, Seek, Write as _};
use std::path::Path;

fn allowed(url: &str) -> bool {
    if let Some(path) = url.strip_prefix("https://repository.overheid.nl/frbr/officielepublicaties/stb/") {
        let mut parts = path.splitn(3, '/');
        let (Some(year), Some(id), Some(file)) = (parts.next(), parts.next(), parts.next()) else {
            return false;
        };
        let Some(number) = id.strip_prefix(&format!("stb-{year}-")) else {
            return false;
        };
        let number = number
            .strip_suffix("-n1")
            .or_else(|| number.strip_suffix("-b1"))
            .unwrap_or(number);
        return year.len() == 4
            && year.bytes().all(|b| b.is_ascii_digit())
            && !number.is_empty()
            && number.bytes().all(|b| b.is_ascii_digit())
            && (file == "1/metadata/metadata.xml" || file == format!("1/xml/{id}.xml"));
    }
    [
        "https://repository.officiele-overheidspublicaties.nl/bwb/",
        "https://zoek.officielebekendmakingen.nl/",
    ]
    .iter()
    .any(|prefix| {
        url.strip_prefix(prefix).is_some_and(|path| {
            path.ends_with(".xml")
                && path.split('/').all(|part| {
                    !matches!(part, "" | "." | "..")
                        && part.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
                })
        })
    })
}

#[cfg(unix)]
fn open_without_symlinks(path: &Path) -> std::io::Result<File> {
    use rustix::fs::{Mode, OFlags, openat};
    let mut file = File::open(".")?;
    for component in path.components() {
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK | OFlags::NOCTTY;
        file = openat(&file, component.as_os_str(), flags, Mode::empty())?.into();
    }
    Ok(file)
}

#[cfg(unix)]
fn local(path: &Path) -> std::io::Result<File> {
    use std::os::unix::fs::MetadataExt;
    let file = open_without_symlinks(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.nlink() != 1 {
        return Err(std::io::Error::other("expected a regular file without links"));
    }
    Ok(file)
}

#[cfg(not(unix))]
fn local(_: &Path) -> std::io::Result<File> {
    Err(std::io::Error::other("--from-package requires Unix"))
}

// The core rolls back one dataset. Keep its successful creations pending until all readers agree.
#[cfg(unix)]
struct Pending<'a> {
    parent: File,
    name: &'a std::ffi::OsStr,
    created: rustix::fs::Stat,
    bytes: u64,
    sha256: &'a str,
    keep: bool,
}

#[cfg(unix)]
impl Drop for Pending<'_> {
    fn drop(&mut self) {
        use rustix::fs::{AtFlags, FileType, Mode, OFlags, Stat, fstat, openat, statat, unlinkat};
        if self.keep {
            return;
        }
        let same = |now: Stat| {
            FileType::from_raw_mode(now.st_mode) == FileType::RegularFile
                && now.st_nlink == 1
                && u64::try_from(now.st_size) == Ok(self.bytes)
                && now.st_dev == self.created.st_dev
                && now.st_ino == self.created.st_ino
                && now.st_ctime == self.created.st_ctime
                && now.st_ctime_nsec == self.created.st_ctime_nsec
        };
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK | OFlags::NOCTTY;
        let Ok(fd) = openat(&self.parent, self.name, flags, Mode::empty()) else {
            return;
        };
        let file = File::from(fd);
        let mut content = Vec::new();
        if !fstat(&file).is_ok_and(same)
            || content.try_reserve_exact(self.bytes as usize + 1).is_err()
            || (&file).take(self.bytes + 1).read_to_end(&mut content).is_err()
            || content.len() as u64 != self.bytes
            || checkable_seal::Fingerprint::of(&content).hex() != self.sha256
            || !fstat(&file).is_ok_and(same)
            || !statat(&self.parent, self.name, AtFlags::SYMLINK_NOFOLLOW).is_ok_and(same)
        {
            return;
        }
        if unlinkat(&self.parent, self.name, AtFlags::empty()).is_err() {
            eprintln!("Could not undo restoration of {:?}", self.name);
        }
    }
}

#[cfg(feature = "fetch")]
fn download(url: &str) -> Result<Box<dyn Read>, Usage> {
    let agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .timeout_global(Some(std::time::Duration::from_secs(120)))
        .build()
        .new_agent();
    let response = agent
        .get(url)
        .header(
            "User-Agent",
            crate::cache::user_agent(std::env::var("CHECK_USER_AGENT").ok()),
        )
        .call()
        .map_err(|e| Usage(format!("{url}: {e}")))?;
    if response.status() != 200 {
        return Err(Usage(format!("{url}: {}", response.status())));
    }
    Ok(Box::new(response.into_body().into_reader()))
}

#[cfg(not(feature = "fetch"))]
fn download(_: &str) -> Result<Box<dyn Read>, Usage> {
    Err(Usage("This build cannot fetch inputs.".into()))
}

fn temporary(path: &Path) -> std::io::Result<File> {
    let mut options = File::options();
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let file = options.create_new(true).read(true).write(true).open(path)?;
    std::fs::remove_file(path)?;
    Ok(file)
}

struct Original<'a> {
    package: &'a Package,
    id: String,
    maker: String,
    url: String,
    bytes: u64,
    #[cfg(unix)]
    sha256: String,
    placed_together: bool,
}

impl Original<'_> {
    fn problem(&self, detail: String) -> Issue {
        Issue::new("restore_failed", Some(self.maker.clone().into()), detail).for_package(self.package)
    }
}

pub(super) fn run(cores: &Path, args: &Args, report: &mut Diagnostics) -> Result<String, Stop> {
    let core = Lock::read(Path::new(LOCK))?.installed(cores)?;
    let root = folder(".")?;
    restore(&core, &root, args, report, download)
}

fn restore(
    core: &Path,
    root: &Path,
    args: &Args,
    report: &mut Diagnostics,
    download: impl Fn(&str) -> Result<Box<dyn Read>, Usage>,
) -> Result<String, Stop> {
    let selected = packages(core, root, args.package.as_deref())?;
    let from = args.from_package.as_deref();
    if let Some(dir) = from
        && (selected.len() != 1 || dir.as_os_str().is_empty())
    {
        return Err(Usage(
            "--from-package needs a folder and a single Source package; select it with --package".into(),
        )
        .into());
    }
    let restore = args.fetch || from.is_some();
    let action = if restore { "restored" } else { "missing" };
    let mut jobs = Vec::new();
    let mut batches = Vec::new();
    let mut total = 0;
    let mut seen = BTreeSet::new();
    let mut text = String::new();
    for package in &selected {
        let dir = package.under(root);
        let raw = ask(core, &dir, &["restore-plan".as_ref(), "--json".as_ref()])?
            .map_err(|message| Stop::Rejected(Issue::new("restore_failed", None, message).for_package(package)))?;
        let invalid = || Usage(format!("{}: invalid restore-plan", package.path.display()));
        let plan = parse(raw.as_bytes()).map_err(|_| invalid())?;
        let missing = plan.get("missing").and_then(Value::as_array).ok_or_else(invalid)?;
        let format = plan.get("format");
        let batch = match (
            package.records_program,
            plan.get("check_documents"),
            plan.get("check_relations"),
            plan.get("check_programs"),
        ) {
            (false, None | Some(Value::Bool(false)), None, None) if format == Some(&Value::int(1)) => None,
            (false, Some(Value::Bool(true)), None, None) if format == Some(&Value::int(2)) => Some("documents"),
            (false, None, Some(Value::Bool(true)), None) if format == Some(&Value::int(3)) => Some("relations"),
            (true, None, None, Some(Value::Bool(true))) if format == Some(&Value::int(4)) => Some("programs"),
            _ => return Err(invalid().into()),
        };
        let placed_together = matches!(batch, Some("relations" | "programs"));
        if let Some(kind) = batch
            && (restore || missing.is_empty())
        {
            batches.push((package, jobs.len()..jobs.len() + missing.len(), kind, placed_together));
        }
        let mut lines = String::new();
        let mut entries = Vec::new();
        for item in missing {
            let field = |key| item.get(key).and_then(Value::as_str).ok_or_else(invalid);
            let id = field("id")?;
            let url = field("url")?;
            let hash = field("sha256")?;
            let hash = hash.strip_prefix("sha256:").unwrap_or(hash);
            let Some(Value::Number(n)) = item.get("bytes") else {
                return Err(invalid().into());
            };
            let bytes = n.as_str().parse::<u64>().map_err(|_| invalid())?;
            if !id.starts_with("inputs/")
                || id.contains(char::is_control)
                || id.split('/').any(|p| matches!(p, "" | "." | ".."))
                || !seen.insert(dir.join(id))
                || !is_hex(hash, 64)
                || bytes > 64 * 1024 * 1024
            {
                return Err(invalid().into());
            }
            let mut entry = item.clone();
            let maker = if package.dataset.is_some() {
                let path = format!("{}/originals/{}", package.path.display(), &id["inputs/".len()..]);
                entry.set("path", Value::str(&path));
                path
            } else {
                id.to_owned()
            };
            entries.push(entry);
            if args.fetch
                && (batch == Some("relations")
                    || !allowed(url)
                    || (url.starts_with("https://repository.overheid.nl/")
                        && plan.get("format") != Some(&Value::int(2))))
            {
                return Err(Usage(format!("{maker}: unsupported publisher URL")).into());
            }
            total += bytes;
            if restore && (jobs.len() >= 128 || total > 512 * 1024 * 1024) {
                return Err(Usage("Restore at most 128 files and 512 MiB at once.".into()).into());
            }
            let _ = writeln!(lines, "{action} {maker} ({bytes} bytes)");
            jobs.push(Original {
                package,
                id: id.into(),
                maker,
                url: url.into(),
                bytes,
                #[cfg(unix)]
                sha256: hash.into(),
                placed_together,
            });
        }
        if lines.is_empty() {
            lines.push_str("No missing inputs.\n");
        }
        text += &package.says(&lines);
        let mut result = package.result(&package.path);
        result.set(action, Value::Array(entries));
        report.packages.push(result);
    }
    if !restore {
        jobs.clear();
    }
    if jobs.is_empty() && batches.is_empty() {
        return Ok(text);
    }
    let scratch = Scratch::new()?;
    let mut staged = Vec::new();
    for (index, job) in jobs.iter().enumerate() {
        let io = |e: std::io::Error| Stop::Unavailable(job.problem(e.to_string()));
        let input: Box<dyn Read> = if let Some(dir) = from {
            Box::new(local(&dir.join(&job.id)).map_err(|error| {
                let issue = if error.kind() == std::io::ErrorKind::NotFound && dir.join("inputs").is_dir() {
                    Issue::new(
                        "missing_file",
                        Some(job.id.clone().into()),
                        format!("The restore package is missing {}.", job.id),
                    )
                } else {
                    Issue::new(
                        "package_unavailable",
                        Some(dir.into()),
                        format!("Cannot read {} from the restore package: {error}", job.id),
                    )
                };
                Stop::Unavailable(issue.for_package(job.package))
            })?)
        } else {
            if index != 0 {
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
            download(&job.url).map_err(|Usage(message)| Stop::Unavailable(job.problem(message)))?
        };
        let path = scratch.0.join(index.to_string());
        let mut file = temporary(&path).map_err(io)?;
        if std::io::copy(&mut input.take(job.bytes + 1), &mut file).map_err(io)? != job.bytes {
            return Err(Stop::Rejected(
                job.problem(format!("{}: expected {} bytes", job.id, job.bytes)),
            ));
        }
        staged.push(file);
    }
    // A later missing or corrupt original must not leave an earlier XML file behind.
    #[cfg(unix)]
    let mut pending = Vec::new();
    for check in [true, false] {
        if !check {
            let mut placements = Vec::new();
            for (package, range, kind, placed_together) in &batches {
                let dir = package.under(root);
                let io = |e| Usage(format!("{}: {e}", dir.display()));
                let mut stream = temporary(&scratch.0.join("batch")).map_err(io)?;
                for index in range.clone() {
                    let job = &jobs[index];
                    writeln!(stream, "{}\t{}", job.bytes, job.id).map_err(io)?;
                    staged[index].rewind().map_err(io)?;
                    std::io::copy(&mut staged[index], &mut stream).map_err(io)?;
                }
                stream.rewind().map_err(io)?;
                let answer = invoke(
                    core,
                    &dir,
                    &["restore-check".as_ref()],
                    None,
                    stream.try_clone().map_err(io)?.into(),
                )?
                .map_err(|message| Stop::Rejected(Issue::new("restore_failed", None, message).for_package(package)))?;
                if answer.lines().ne([format!("checked {kind}")]) {
                    return Err(Usage("unexpected restore-check response".into()).into());
                }
                if restore && *placed_together {
                    stream.rewind().map_err(io)?;
                    placements.push((package, range, stream, kind));
                }
            }
            for (package, range, stream, kind) in placements {
                let dir = package.under(root);
                let targets = &jobs[range.clone()];
                let path_for = |job: &Original<'_>| {
                    if package.dataset.is_some() {
                        root.join(&job.maker)
                    } else {
                        dir.join(&job.id)
                    }
                };
                if selected.len() > 1 {
                    for job in targets {
                        if !matches!(path_for(job).symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound)
                        {
                            return Err(Stop::Rejected(
                                job.problem("restore target is no longer missing".into()),
                            ));
                        }
                    }
                }
                let answer = invoke(
                    core,
                    &dir,
                    &["restore-check".as_ref(), "--place".as_ref()],
                    None,
                    stream.into(),
                )?
                .map_err(|message| Stop::Rejected(Issue::new("restore_failed", None, message).for_package(package)))?;
                if answer.lines().ne([format!("restored {kind}")]) {
                    return Err(Usage("unexpected restore-check --place response".into()).into());
                }
                #[cfg(unix)]
                if selected.len() > 1 {
                    use rustix::fs::{AtFlags, FileType, statat};
                    for job in targets {
                        let path = path_for(job);
                        let io = |e: std::io::Error| Stop::Unavailable(job.problem(e.to_string()));
                        let parent = open_without_symlinks(path.parent().unwrap()).map_err(io)?;
                        let name = Path::new(&job.id).file_name().unwrap();
                        let created = statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW).map_err(|e| io(e.into()))?;
                        if FileType::from_raw_mode(created.st_mode) != FileType::RegularFile || created.st_nlink != 1 {
                            return Err(Stop::Unavailable(job.problem("unexpected restored file".into())));
                        }
                        pending.push(Pending {
                            parent,
                            name,
                            created,
                            bytes: job.bytes,
                            sha256: &job.sha256,
                            keep: false,
                        });
                    }
                }
            }
        }
        for (job, file) in jobs.iter().zip(&mut staged) {
            if !check && job.placed_together {
                continue;
            }
            let id = &job.id;
            let mut words = vec!["restore-verify".as_ref(), "--id".as_ref(), id.as_ref()];
            if check {
                words.push("--check".as_ref());
            }
            let io = |e: std::io::Error| Stop::Unavailable(job.problem(e.to_string()));
            file.rewind().map_err(io)?;
            let result = invoke(
                core,
                &job.package.under(root),
                &words,
                None,
                file.try_clone().map_err(io)?.into(),
            )?
            .map_err(|err| Stop::Rejected(job.problem(err)))?;
            let action = if check { "verified" } else { "restored" };
            if result.trim_end() != format!("{action} {id}") {
                return Err(Stop::Unavailable(
                    job.problem("unexpected restore-verify response".into()),
                ));
            }
        }
    }
    #[cfg(unix)]
    for file in &mut pending {
        file.keep = true;
    }
    Ok(text)
}

#[cfg(unix)]
#[test]
fn rollback_keeps_an_in_place_edit_with_identical_metadata() {
    use rustix::fs::{AtFlags, statat};
    let scratch = Scratch::new().unwrap();
    let parent = File::open(&scratch.0).unwrap();
    let name = std::ffi::OsStr::new("new.WTI");
    let path = scratch.0.join(name);
    std::fs::write(&path, b"data").unwrap();
    std::fs::write(&path, b"dat`").unwrap();
    // Sampling after the edit also models a write within the same clock tick.
    let created = statat(&parent, name, AtFlags::SYMLINK_NOFOLLOW).unwrap();
    drop(Pending {
        parent,
        name,
        created,
        bytes: 4,
        sha256: &checkable_seal::Fingerprint::of(b"data").hex(),
        keep: false,
    });
    assert_eq!(std::fs::read(path).unwrap(), b"dat`");
}

#[cfg(unix)]
#[test]
fn a_later_records_reader_can_fail_during_placement() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    let scratch = Scratch::new().unwrap();
    let root = &scratch.0.canonicalize().unwrap();
    let core = root.join("core");
    fs::write(&core, r#"#!/bin/sh
case "$1" in
  manifest) echo '{"format":1,"packages":[{"dataset":"a","path":"datasets/a","programs":[{"use":"records","command":["reader"]}]},{"dataset":"b","path":"datasets/b","programs":[{"use":"records","command":["reader"]}]}]}' ;;
  restore-plan) echo '{"format":4,"check_programs":true,"missing":[{"id":"inputs/new.WTI","url":"https://zoek.officielebekendmakingen.nl/example.xml","bytes":4,"sha256":"3a6eb0790f39ac87c94f3856b2dd2c5d110e6811602261a9a923d3bb23adc8b7"}]}' ;;
  restore-verify) [ "$4" = --check ] || exit 2; echo "verified $3" ;;
  restore-check)
    if [ "$2" = --place ]; then
      if [ -f fail ]; then
        test -f ../a/originals/new.WTI || exit 2
        if [ -s fail ]; then mv fail ../a/originals/new.WTI || exit 2; fi
        exit 1
      fi
      tail -c 4 > originals/new.WTI || exit 2
      echo 'restored programs'
    else echo 'checked programs'; fi ;;
  *) exit 2 ;;
esac
"#).unwrap();
    fs::set_permissions(&core, fs::Permissions::from_mode(0o700)).unwrap();
    let folders = ["datasets/a/originals", "datasets/b/originals"].map(|p| root.join(p));
    for dir in &folders {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join("existing.WTI"), "keep").unwrap();
    }
    let fetch = || {
        restore(
            &core,
            root,
            &Args {
                fetch: true,
                ..Args::default()
            },
            &mut Diagnostics::default(),
            |_| Ok(Box::new(&b"data"[..])),
        )
    };
    let fail = root.join("datasets/b/fail");
    fs::write(&fail, "").unwrap();
    assert!(matches!(fetch(), Err(Stop::Rejected(_))));
    for dir in &folders {
        assert!(!dir.join("new.WTI").exists());
        assert_eq!(fs::read(dir.join("existing.WTI")).unwrap(), b"keep");
    }
    fs::write(&fail, "replacement").unwrap();
    assert!(matches!(fetch(), Err(Stop::Rejected(_))));
    let replacement = folders[0].join("new.WTI");
    assert_eq!(fs::read(&replacement).unwrap(), b"replacement");
    assert!(matches!(fetch(), Err(Stop::Rejected(_))));
    assert_eq!(fs::read(&replacement).unwrap(), b"replacement");
    fs::remove_file(replacement).unwrap();
    fetch().unwrap();
    for dir in folders {
        assert_eq!(fs::read(dir.join("new.WTI")).unwrap(), b"data");
    }
}

#[test]
fn only_plain_publisher_xml_paths() {
    let base = "https://repository.overheid.nl/frbr/officielepublicaties/stb/2004";
    for id in ["stb-2004-747", "stb-2004-1-n1", "stb-2004-2-b1"] {
        assert!(allowed(&format!("{base}/{id}/1/metadata/metadata.xml")));
        assert!(allowed(&format!("{base}/{id}/1/xml/{id}.xml")));
    }
    for path in [
        "stb-2004-1/1/xml/stb-2004-2.xml",
        "stb-2003-1/1/metadata/metadata.xml",
        "stb-2004-1-n2/1/metadata/metadata.xml",
        "stb-2004-/1/metadata/metadata.xml",
        "stb-2004-1/2/metadata/metadata.xml",
        "stb-2004-1/1/xml/stb-2004-1.xml?x.xml",
    ] {
        assert!(!allowed(&format!("{base}/{path}")));
    }
    assert!(allowed(
        "https://repository.officiele-overheidspublicaties.nl/bwb/BWBR0005289/2024-01-01_0/xml/a.xml"
    ));
    for path in [
        "a.xml?b.xml",
        "../b.xml",
        "a//b.xml",
        "%2e/b.xml",
        "a.xml#b.xml",
        "b.pdf",
    ] {
        assert!(!allowed(&format!("https://zoek.officielebekendmakingen.nl/{path}")));
    }
    for host in [
        "zoek.officielebekendmakingen.nl:443",
        "login@zoek.officielebekendmakingen.nl",
        "zoek.officielebekendmakingen.nl.example",
        "repository.officiele-overheidspublicaties.nl",
    ] {
        assert!(!allowed(&format!("https://{host}/a.xml")));
    }
}
