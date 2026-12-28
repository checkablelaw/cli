use super::*;

macro_rules! template {
    ($($path:literal),+ $(,)?) => {
        &[$(($path, include_bytes!(concat!("../../init/", $path)))),+]
    };
}

const TEMPLATE: &[(&str, &[u8])] = template![
    "NOTICE",
    "datasets/examplia/PROVENANCE.md",
    "datasets/examplia/outline.json",
    "datasets/examplia/retrieval.toml",
    "datasets/examplia/tests/cases.toml",
    "datasets/examplia/originals/EX-LANTERN/EX-LANTERN_2023-01-01.pdf",
    "datasets/examplia/originals/EX-LANTERN/EX-LANTERN_2024-01-01.xml",
    "datasets/examplia/originals/EX-LANTERN/EX-LANTERN_2025-01-01.xml",
    "datasets/examplia/originals/EX-LANTERN/manifest.xml",
];
const ATTRIBUTES: &str = ".gitattributes";
/// The template's rules for the files above, which keep Git from changing their line endings.
const RULES: &str = include_str!("../../init/.gitattributes");
/// Writes the smallest Source that the core accepts, around an invented law, and never over a file that is there.
pub(super) fn run(
    cores: &Path,
    name: Option<&str>,
    from: Option<&Path>,
    version: Option<&str>,
    report: &mut Diagnostics,
) -> Result<String, Stop> {
    let root = folder(".")?;
    let origin = Origin::of(from, version)?;
    let derived = match name {
        Some(_) => None,
        None => Some(after(&root).ok_or_else(|| {
            Usage("This folder's name gives no dataset name. Give one: check source init <name>".into())
        })?),
    };
    let name = name.or(derived.as_deref()).unwrap_or_default();
    let called = match &derived {
        Some(name) => format!(
            "The dataset is named {name}, after this folder. For another name, run check source init <name> in an \
             empty folder.\n"
        ),
        None => String::new(),
    };
    if !matches!(
        Path::new(name).components().collect::<Vec<_>>().as_slice(),
        [Component::Normal(_)]
    ) || name.contains(['/', '\\'])
        || name.contains(char::is_control)
        || name.eq_ignore_ascii_case(".git")
    {
        return Err(Usage("Give a single dataset name, not a path.".into()).into());
    }
    let named = |text: &str| text.replacen("\"examplia\"", &write(&Value::str(name)), 1).into_bytes();
    let mut files = vec![
        ("Source.toml".to_owned(), named(include_str!("../../init/Source.toml"))),
        (
            format!("datasets/{name}/Dataset.toml"),
            named(include_str!("../../init/datasets/examplia/Dataset.toml")),
        ),
        (
            ".gitignore".to_owned(),
            include_str!("../../init/.gitignore")
                .replace("/datasets/examplia/", &format!("/datasets/{name}/"))
                .into_bytes(),
        ),
    ];
    for (path, bytes) in TEMPLATE {
        files.push((path.replacen("examplia", name, 1), bytes.to_vec()));
    }
    clear(&root, files.iter().map(|(path, _)| path.as_str()))?;
    let own_rules = !spelled(&root, ATTRIBUTES)?.is_empty();
    if !own_rules {
        files.push((ATTRIBUTES.into(), RULES.into()));
    }
    // The release is read to its end before a core is installed, so a release that can't be followed leaves nothing.
    let named = if spelled(&root, LOCK)?.is_empty() {
        let (bytes, lock) = origin.lock()?;
        reads_datasets(&bytes)?;
        let named = workflow::named(origin.folder(), &bytes)?;
        if named.is_some() {
            clear(&root, [WORKFLOW].into_iter())?;
        }
        let core = lock.path(cores)?;
        if !lock.verified(&core)? {
            origin.install(&lock, &core)?;
        }
        files.insert(0, (LOCK.into(), bytes));
        named
    } else {
        let bytes = read_lock(Path::new(LOCK))?;
        let pinned = Lock::parse(&bytes, Path::new(LOCK))?;
        if let Some(wanted) = version.filter(|wanted| *wanted != pinned.version) {
            return Err(Stop::Failed(format!(
                "{LOCK} here pins {}, and init keeps a lock that is there. Leave out --version {wanted}, and change \
                 the core afterwards with check source update. Nothing was written\n",
                pinned.name()
            )));
        }
        reads_datasets(&bytes)?;
        // Only after this does the release hold the lock of this Source.
        of_release(&pinned, from)?;
        let named = workflow::named(from, &bytes)?;
        if named.is_some() {
            clear(&root, [WORKFLOW].into_iter())?;
        }
        install(cores, from)?;
        named
    };
    if let Some(commit) = &named {
        files.push((WORKFLOW.into(), workflow::caller(commit).into_bytes()));
    }

    let mut made = Vec::new();
    let done = write_new(&root, &files, &mut made)
        .map_err(Stop::from)
        .and_then(|()| test(cores, None, report));
    match done {
        Ok(said) => Ok(format!(
            "{}{said}{called}This dataset is invented. Replace the example and its rights evidence before sharing.\n\
             Git keeps the four example files in datasets/{name}/originals/EX-LANTERN/, which no publisher serves, and \
             ignores every other file under originals/. Keep downloaded files out of Git.\n\
             {}{}",
            files
                .iter()
                .fold(String::new(), |all, (path, _)| all + "wrote " + path + "\n"),
            match &named {
                Some(commit) => format!(
                    "{WORKFLOW} runs the Source check on GitHub at commit {commit} of checkablelaw/actions, which \
                     this release names for its core. Change nothing in it: the Registry compares it byte for byte, \
                     and check source update moves it together with {LOCK}.\n"
                ),
                None => "This release names no Source check workflow, so check wrote none. The Source works without \
                         one.\n"
                    .into(),
            },
            if own_rules {
                format!(
                    "Your own {ATTRIBUTES} stays as it is. Add these lines at its end before you commit, or Git can \
                     change the line endings of the Source. Git doesn't read a {ATTRIBUTES} that is a link\n{RULES}"
                )
            } else {
                String::new()
            }
        )),
        Err(stop) => {
            for path in made.iter().rev() {
                let _ = if path.is_dir() {
                    fs::remove_dir(path)
                } else {
                    fs::remove_file(path)
                };
            }
            Err(match stop {
                Stop::Failed(problem) => Stop::Failed(problem + "Nothing was written\n"),
                Stop::Usage(Usage(problem)) => Stop::Usage(Usage(problem + ". Nothing was written")),
                issue => issue,
            })
        }
    }
}

/// Stops for the core that reads no datasets, before it is installed: the Source that init writes has one, and that
/// core's own refusal names no core that reads it.
fn reads_datasets(lock: &[u8]) -> Result<(), Usage> {
    if lock != BEFORE_DATASETS {
        return Ok(());
    }
    Err(Usage(format!(
        "source-core {} reads no datasets, and the Source that init writes has one. Start on {} or {DEFAULT}: leave out \
         --version for {DEFAULT}, or give the folder of such a release with --from. Nothing was written",
        TRUSTED[0].0, TRUSTED[1].0
    )))
}

/// A dataset name after the folder's own: its ASCII letters and digits in lowercase, with one `-` for whatever stands
/// between them. Every core takes such a name.
fn after(root: &Path) -> Option<String> {
    let mut name = String::new();
    for c in root.file_name()?.to_str()?.chars() {
        if c.is_ascii_alphanumeric() {
            name.push(c.to_ascii_lowercase());
        } else if !name.is_empty() && !name.ends_with('-') {
            name.push('-');
        }
    }
    let name = name.trim_end_matches('-');
    (!name.is_empty()).then(|| name.to_owned())
}

/// Stops when something is where one of `files` has to go.
fn clear<'a>(root: &Path, files: impl Iterator<Item = &'a str>) -> Result<(), Stop> {
    let there = in_the_way(root, files)?;
    if there.is_empty() {
        return Ok(());
    }
    Err(Stop::Failed(format!(
        "already here: {}. check source init writes over no file. Nothing was written\n",
        there.join(", ")
    )))
}

/// What keeps `files` from being new under `root`: such a file, whatever its case, or something other than a folder
/// where one has to be. A link counts as a file, because writing through it can end up outside the Source.
fn in_the_way<'a>(root: &Path, files: impl Iterator<Item = &'a str>) -> Result<Vec<String>, Usage> {
    let mut found = BTreeSet::new();
    'files: for file in files {
        let mut place = PathBuf::new();
        let parts: Vec<&str> = file.split('/').collect();
        for (at, part) in parts.iter().enumerate() {
            let folder = root.join(&place);
            let names = spelled(&folder, part)?;
            let is_folder = |name: &String| {
                at + 1 < parts.len()
                    && name == part
                    && fs::symlink_metadata(folder.join(name)).is_ok_and(|found| found.is_dir())
            };
            if let Some(name) = names.iter().find(|name| !is_folder(name)) {
                found.insert(place.join(name).display().to_string());
                continue 'files;
            }
            if names.is_empty() {
                continue 'files;
            }
            place.push(part);
        }
    }
    Ok(found.into_iter().collect())
}

/// Writes files that aren't there yet, and adds each file and folder to `made` as soon as it is.
fn write_new(root: &Path, files: &[(String, Vec<u8>)], made: &mut Vec<PathBuf>) -> Result<(), Usage> {
    for (file, bytes) in files {
        let path = root.join(file);
        let wrong = |e: std::io::Error| Usage(format!("{file}: {e}"));
        let above: Vec<&Path> = path.ancestors().skip(1).take_while(|above| *above != root).collect();
        for folder in above.into_iter().rev().filter(|folder| !folder.is_dir()) {
            fs::create_dir(folder).map_err(wrong)?;
            made.push(folder.to_path_buf());
        }
        let mut new = fs::File::create_new(&path).map_err(wrong)?;
        made.push(path);
        new.write_all(bytes).map_err(wrong)?;
    }
    Ok(())
}
