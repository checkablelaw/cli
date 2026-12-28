use crate::Args;
use crate::output::{Outcome, Usage};
use crate::source::is_hex;
use checkable_seal::{Fingerprint, Value, parse};
use checkable_vlrs::Report;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

const KEYS: [&str; 11] = [
    "id",
    "folder",
    "as_of",
    "as_known_on",
    "dates_stated_in",
    "standard",
    "upstream",
    "licence",
    "report",
    "replay",
    "files",
];

/// The published revisions of each run, oldest first, as the hex of the SHA-256 of each `run.json`.
type Published = BTreeMap<String, Vec<String>>;

/// A run's folder as found: its code, the SHA-256 of its `run.json` and whether it is an archived revision.
struct Found {
    code: String,
    revision: String,
    archived: bool,
}

/// Checks the files of a run against its `run.json`, or every run of a repository that holds `runs/`. It reads no
/// rows: `check law` does that for the runs it can read.
pub fn run(path: &str, args: &Args) -> Result<Outcome, Usage> {
    let shown = path.trim_end_matches('/');
    let dir = Path::new(path);
    let before = args.published_before.as_deref().map(published).transpose()?;
    let published = args.published.as_deref().map(published).transpose()?;
    let mut report = Report::default();
    let mut files = 0;
    let folders = if dir.join("run.json").is_file() {
        folder(dir, shown, None, published.as_ref(), &mut report, &mut files);
        1
    } else if dir.join("runs").is_dir() {
        repository(dir, shown, published.as_ref(), &mut report, &mut files)?
    } else {
        return Err(Usage(format!("{shown} holds neither run.json nor a runs folder")));
    };
    if published.is_none() {
        report.note(
            "not compared with a list of published revisions (--published): a file changed together with its hash in run.json passes",
        );
    }
    if let (Some(before), Some(now)) = (&before, &published) {
        kept(before, now, &mut report);
    }
    let inside = |list: &Path| matches!((list.canonicalize(), dir.canonicalize()), (Ok(list), Ok(root)) if list.starts_with(&root));
    match (args.published.as_deref(), args.published_before.as_deref()) {
        (Some(_), Some(before)) if inside(before) => report.note(
            "the list before is inside the folder checked: a run changed together with both lists passes, so take it from a copy kept elsewhere",
        ),
        (Some(list), None) if inside(list) => report.note(
            "the list of published revisions is inside the folder checked: a run changed together with that list passes, so give the list as it stood before with --published-before",
        ),
        _ => {}
    }
    report.note("this compares files with run.json; it repeats no study");
    let summary = format!(
        "{files} file(s) in {folders} run folder(s), {} failure(s)",
        report.failures()
    );
    Ok(Outcome::checked(
        format!("the files of a run against run.json, {shown}"),
        report,
        Some(summary),
    ))
}

fn published(path: &Path) -> Result<Published, Usage> {
    let invalid = |why: &str| Usage(format!("{}: {why}", path.display()));
    let bytes = std::fs::read(path).map_err(|e| invalid(&e.to_string()))?;
    let value = parse(&bytes).map_err(|refused| invalid(&refused.to_string()))?;
    let runs = value.as_object().ok_or_else(|| invalid("is not an object of runs"))?;
    let mut list = Published::new();
    for (code, revisions) in runs {
        let revisions = revisions
            .as_array()
            .ok_or_else(|| invalid(&format!("{code} is not a list of fingerprints")))?;
        let mut hashes = Vec::new();
        for revision in revisions {
            let hash = revision
                .as_str()
                .ok_or_else(|| invalid(&format!("{code} is not a list of fingerprints")))
                .and_then(|text| Fingerprint::read(text).map_err(|refused| invalid(&format!("{code}: {refused}"))))?
                .hex();
            if hashes.contains(&hash) {
                return Err(invalid(&format!("{code} names {hash} twice")));
            }
            hashes.push(hash);
        }
        list.insert(code.clone(), hashes);
    }
    Ok(list)
}

/// A list of published revisions only grows: each revision listed before is still listed at its place, and what is
/// new is a run or a revision after the ones a run had.
fn kept(before: &Published, now: &Published, report: &mut Report) {
    let mut problems = Vec::new();
    for (code, was) in before {
        let Some(is) = now.get(code) else {
            if !was.is_empty() {
                problems.push(format!("{code} is no longer listed"));
            }
            continue;
        };
        for (at, old) in was.iter().enumerate() {
            match is.get(at) {
                Some(hash) if hash == old => {}
                Some(hash) => problems.push(format!(
                    "revision {} of {code} was sha256:{old} and is now sha256:{hash}",
                    at + 1
                )),
                None => problems.push(format!(
                    "revision {} of {code}, sha256:{old}, is no longer listed",
                    at + 1
                )),
            }
        }
    }
    let changed = !problems.is_empty();
    report.report(
        format!(
            "the list of published revisions keeps the {} revision(s) of {} run(s) listed before",
            before.values().map(Vec::len).sum::<usize>(),
            before.len()
        ),
        problems,
    );
    if changed {
        return;
    }
    let new: Vec<String> = now
        .iter()
        .flat_map(|(code, is)| {
            is.iter()
                .skip(before.get(code).map_or(0, Vec::len))
                .map(move |hash| format!("{code} sha256:{hash}"))
        })
        .collect();
    if !new.is_empty() {
        report.note(format!("new since the list before: {}", new.join(", ")));
    }
}

fn repository(
    root: &Path,
    shown: &str,
    published: Option<&Published>,
    report: &mut Report,
    files: &mut usize,
) -> Result<usize, Usage> {
    let mut links: Vec<String> = ["runs", "revisions"]
        .iter()
        .filter(|at| std::fs::symlink_metadata(root.join(at)).is_ok_and(|kind| kind.is_symlink()))
        .map(|at| format!("{at} is a link"))
        .collect();
    let mut folders = |at: &str| -> Result<Vec<String>, Usage> {
        let dir = root.join(at);
        let mut names = Vec::new();
        for entry in std::fs::read_dir(&dir).map_err(|e| Usage(format!("{}: {e}", dir.display())))? {
            let entry = entry.map_err(|e| Usage(format!("{}: {e}", dir.display())))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => names.push(name),
                Ok(kind) if kind.is_file() => {}
                Ok(_) => links.push(format!("{at}/{name} is neither a folder nor a regular file")),
                Err(e) => links.push(format!("{at}/{name} could not be read: {e}")),
            }
        }
        names.sort();
        Ok(names)
    };
    let named = |at: &str| {
        if shown == "." {
            at.to_owned()
        } else {
            format!("{shown}/{at}")
        }
    };
    let mut found = Vec::new();
    let runs = folders("runs")?;
    for name in &runs {
        let at = format!("runs/{name}");
        found.extend(folder(
            &root.join(&at),
            &named(&at),
            Some(false),
            published,
            report,
            files,
        ));
    }
    let count = runs.len();
    let mut archived = 0;
    if root.join("revisions").is_dir() {
        for code in folders("revisions")? {
            for name in folders(&format!("revisions/{code}"))? {
                let at = format!("revisions/{code}/{name}");
                archived += 1;
                found.extend(folder(
                    &root.join(&at),
                    &named(&at),
                    Some(true),
                    published,
                    report,
                    files,
                ));
            }
        }
    }
    if count == 0 {
        report.report(format!("{} holds a run", named("runs")), vec!["holds no folder".into()]);
    }
    report.report(
        format!(
            "{} and {} are no links and hold no link in place of a folder",
            named("runs"),
            named("revisions")
        ),
        links,
    );
    for (code, revisions) in published.into_iter().flatten() {
        let Some((_, replaced)) = revisions.split_last() else {
            continue;
        };
        let mut problems = Vec::new();
        if !found.iter().any(|f| f.code == *code && !f.archived) {
            problems.push(format!("runs/{code} is missing"));
        }
        for old in replaced {
            if !found
                .iter()
                .any(|f| f.code == *code && f.archived && f.revision == *old)
            {
                problems.push(format!("revisions/{code}/{old} is missing"));
            }
        }
        report.report(
            format!(
                "the {} published revision(s) of {code} are each in their place",
                revisions.len()
            ),
            problems,
        );
    }
    Ok(count + archived)
}

/// Checks one folder and says what it is, when its `run.json` could be read that far. A repository says by `kept`
/// whether the folder is under `revisions/`; a folder given alone is taken by its name.
fn folder(
    dir: &Path,
    shown: &str,
    kept: Option<bool>,
    published: Option<&Published>,
    report: &mut Report,
    files: &mut usize,
) -> Option<Found> {
    let manifest = dir.join("run.json");
    let read = std::fs::symlink_metadata(&manifest).and_then(|kind| {
        if kind.is_file() {
            std::fs::read(&manifest)
        } else {
            Err(std::io::Error::other("is not a regular file"))
        }
    });
    let bytes = match read {
        Ok(bytes) => bytes,
        Err(e) => {
            report.report(format!("{shown}/run.json is read"), vec![e.to_string()]);
            return None;
        }
    };
    let revision = Fingerprint::of(&bytes).hex();
    let manifest = match parse(&bytes) {
        Ok(value) => value,
        Err(refused) => {
            report.report(format!("{shown}/run.json is JSON"), vec![refused.to_string()]);
            return None;
        }
    };
    let (code, problems) = form(&manifest);
    report.report(format!("{shown}/run.json keeps the form of a run's manifest"), problems);

    let (archived, problems) = place(dir, code.as_deref(), &revision, kept);
    report.report(
        format!("{shown} is named as its run.json says, revision sha256:{revision}"),
        problems,
    );

    let mut on_disk = BTreeMap::new();
    let mut problems = Vec::new();
    walk(dir, "", &mut on_disk, &mut problems);
    *files += on_disk.len();
    let listed: BTreeMap<&str, &Value> = manifest
        .get("files")
        .and_then(Value::as_object)
        .unwrap_or_default()
        .iter()
        .map(|(name, hash)| (name.as_str(), hash))
        .collect();
    for (name, hash) in &on_disk {
        match listed.get(name.as_str()) {
            None => problems.push(format!("{name} is in the folder and not in run.json")),
            Some(said) if said.as_str() != Some(hash) => problems.push(format!(
                "{name} has {hash}, run.json says {}",
                said.as_str().unwrap_or("no fingerprint")
            )),
            Some(_) => {}
        }
    }
    for name in listed.keys().filter(|name| !on_disk.contains_key(**name)) {
        problems.push(format!("{name} is in run.json and not in the folder"));
    }
    report.report(
        format!(
            "{shown} holds the {} file(s) run.json lists, each by its sha256",
            listed.len()
        ),
        problems,
    );

    let code = code?;
    if let Some(list) = published {
        let revisions = list.get(&code).map(Vec::as_slice).unwrap_or_default();
        let position = revisions.iter().position(|r| *r == revision);
        let problem = match (position, revisions.last()) {
            (None, _) => Some(format!(
                "sha256:{revision} is not among the {} published revision(s) of {code}",
                revisions.len()
            )),
            (Some(at), Some(current)) if !archived && *current != revision => Some(format!(
                "sha256:{revision} is revision {} of {}, and the current one is sha256:{current}",
                at + 1,
                revisions.len()
            )),
            _ => None,
        };
        report.report(
            if archived {
                format!("{shown}/run.json is a published revision of {code}")
            } else {
                format!("{shown}/run.json is the current published revision of {code}")
            },
            problem.into_iter().collect(),
        );
    }
    report.note(if dir.join("formalisation.json").is_file() {
        format!("{shown}: the rows are not checked here; check law {shown} reads them")
    } else {
        format!("{shown}: the rows are not checked here, and check law doesn't read this run")
    });
    Some(Found {
        code,
        revision,
        archived,
    })
}

/// A run is in `<code>/`, and a revision kept after it was replaced is in `<code>/<sha256 of its run.json>/`.
fn place(dir: &Path, code: Option<&str>, revision: &str, kept: Option<bool>) -> (bool, Vec<String>) {
    let Ok(full) = dir.canonicalize() else {
        return (
            kept.unwrap_or(false),
            vec!["the folder's own name could not be read".into()],
        );
    };
    let name = |path: Option<&Path>| {
        path.and_then(Path::file_name)
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let own = name(Some(&full));
    let code = code.unwrap_or_default();
    let mut problems = Vec::new();
    let archived = kept.unwrap_or_else(|| is_hex(&own, 64));
    if archived {
        if own != revision {
            problems.push(format!(
                "the folder is named {own}, and its run.json has sha256 {revision}"
            ));
        }
        let above = name(full.parent());
        if above != code {
            problems.push(format!("the folder above is named {above}, not {code}"));
        }
    } else if own != code {
        problems.push(format!("the folder is named {own}, not {code}"));
    }
    (archived, problems)
}

fn walk(dir: &Path, under: &str, files: &mut BTreeMap<String, String>, problems: &mut Vec<String>) {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            problems.push(format!("{under} could not be read: {e}"));
            return;
        }
    };
    for entry in entries {
        let (path, kind, name) = match entry.and_then(|e| Ok((e.path(), e.file_type()?, e.file_name()))) {
            Ok(entry) => entry,
            Err(e) => {
                problems.push(format!("{under} could not be read: {e}"));
                continue;
            }
        };
        let Some(name) = name.to_str().map(|name| format!("{under}{name}")) else {
            problems.push(format!("{} has a name that is not UTF-8", path.display()));
            continue;
        };
        if kind.is_dir() {
            walk(&path, &format!("{name}/"), files, problems);
        } else if !kind.is_file() {
            problems.push(format!("{name} is not a regular file"));
        } else if name != "run.json" {
            match std::fs::read(&path) {
                Ok(bytes) => {
                    files.insert(name, Fingerprint::of(&bytes).to_string());
                }
                Err(e) => problems.push(format!("{name} could not be read: {e}")),
            }
        }
    }
}

/// The run's code, when `folder` gives one, and each place where the manifest leaves its form.
fn form(manifest: &Value) -> (Option<String>, Vec<String>) {
    let mut problems = Vec::new();
    let mut need = |held: bool, at: &str, why: &str| {
        if !held {
            problems.push(format!("{at}: {why}"));
        }
    };
    let Some(members) = manifest.as_object() else {
        return (None, vec!["run.json: is not an object".into()]);
    };
    for key in KEYS {
        need(manifest.has(key), key, "is missing");
    }
    for (key, _) in members {
        need(KEYS.contains(&key.as_str()), key, "is not a key of a run's manifest");
    }
    let text = |key: &str| manifest.get(key).and_then(Value::as_str);
    let listed: BTreeSet<&str> = manifest
        .get("files")
        .and_then(Value::as_object)
        .unwrap_or_default()
        .iter()
        .map(|(name, _)| name.as_str())
        .collect();
    let file = |value: Option<&Value>| value.and_then(Value::as_str).is_some_and(|name| listed.contains(name));

    let code = text("folder")
        .and_then(|folder| folder.strip_prefix("runs/"))
        .filter(|code| {
            code.split('-')
                .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
        });
    need(code.is_some(), "folder", "is not runs/ and the run's code");
    need(text("as_of").is_some_and(day), "as_of", "is not a day");
    if let (Some(code), Some(as_of)) = (code, text("as_of")) {
        need(
            text("id") == Some(&format!("{code}-{as_of}")),
            "id",
            &format!("is not {code}-{as_of}"),
        );
    }
    need(
        manifest
            .get("as_known_on")
            .and_then(Value::as_array)
            .is_some_and(|days| days.iter().all(|d| d.as_str().is_some_and(day))),
        "as_known_on",
        "is not a list of days",
    );
    need(
        matches!(manifest.get("standard"), None | Some(Value::Null | Value::String(_))),
        "standard",
        "is neither a version nor null",
    );
    for key in ["dates_stated_in", "licence", "report"] {
        need(file(manifest.get(key)), key, "names no file that run.json lists");
    }
    let upstream = manifest.get("upstream").and_then(Value::as_array).unwrap_or_default();
    need(!upstream.is_empty(), "upstream", "names no repository");
    for (i, from) in upstream.iter().enumerate() {
        need(
            from.get("repository")
                .and_then(Value::as_str)
                .is_some_and(|r| r.starts_with("https://github.com/"))
                && from
                    .get("commit")
                    .and_then(Value::as_str)
                    .is_some_and(|c| is_hex(c, 40))
                && file(from.get("stated_in")),
            &format!("upstream/{i}"),
            "needs a GitHub repository, a full commit and the listed file that states it",
        );
    }

    let replay = manifest.get("replay");
    let part = |key: &str| replay.and_then(|r| r.get(key));
    need(
        replay.and_then(Value::as_object).is_some_and(|members| {
            members.len() == 3 && ["summary", "full", "readings"].iter().all(|key| part(key).is_some())
        }),
        "replay",
        "holds something other than summary, full and readings",
    );
    if let Some(summary) = part("summary").filter(|s| **s != Value::Null) {
        need(
            summary.get("command").and_then(Value::as_str).is_some()
                && summary
                    .get("writes")
                    .and_then(Value::as_array)
                    .is_some_and(|writes| !writes.is_empty() && writes.iter().all(|w| file(Some(w)))),
            "replay/summary",
            "needs a command and the listed files it writes",
        );
    }
    need(
        part("full").and_then(|full| full.get("possible")) == Some(&Value::Bool(false)),
        "replay/full/possible",
        "is not false: no run replays in full from its folder",
    );
    let missing = part("full")
        .and_then(|full| full.get("missing"))
        .and_then(Value::as_array)
        .unwrap_or_default();
    need(!missing.is_empty(), "replay/full/missing", "lists nothing");
    for (i, lacking) in missing.iter().enumerate() {
        need(
            lacking
                .get("what")
                .and_then(Value::as_str)
                .is_some_and(|what| !what.is_empty())
                && match lacking.get("sha256") {
                    Some(Value::Null) => true,
                    Some(Value::String(hash)) => hash.strip_prefix("sha256:").is_some_and(|hex| is_hex(hex, 64)),
                    _ => false,
                },
            &format!("replay/full/missing/{i}"),
            "needs what is missing, and a sha256 that is stated or null",
        );
    }
    let readings = part("readings").and_then(Value::as_array);
    need(readings.is_some(), "replay/readings", "is not a list");
    for (i, reading) in readings.unwrap_or_default().iter().enumerate() {
        need(
            file(Some(reading)),
            &format!("replay/readings/{i}"),
            "names no file that run.json lists",
        );
    }
    (code.map(str::to_owned), problems)
}

fn day(text: &str) -> bool {
    text.len() == 10
        && text.bytes().enumerate().all(|(i, b)| {
            if i == 4 || i == 7 {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        })
}
