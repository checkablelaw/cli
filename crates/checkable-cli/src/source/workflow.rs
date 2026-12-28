use super::*;

pub(super) const WORKFLOW: &str = ".github/workflows/source-check.yml";
/// The file beside a release's `Source.lock` that names the Source check for that core.
const NAMED: &str = "source-check.toml";
/// The caller that `checkablelaw/actions` holds as `source-check/caller.yml`, byte for byte.
const CALLER: &str = include_str!("../../init/.github/workflows/source-check.yml");
const COMMIT: &str = "<full commit>";
/// The releases from before a release named its Source check: the SHA-256 of each `Source.lock`, and the commit of
/// `checkablelaw/actions` that added that lock.
const KNOWN: [(&str, &str); 3] = [
    (
        "63bac18c4d634a99b6cad5e61c17e55c52b1a3f95c50859f94e229cadbfd5505",
        "831695535aadfc1844d81acb3bb0e0922fe892fc",
    ),
    (
        "dc0763759f484aa2ea8ceaad70843bc6ade62e096f99ec6ab3f89d96f45b2c09",
        "af2d12c45fadf68479e7c982e65465cf68dc7f1d",
    ),
    (
        "8047642d6362d4698bdb72d4483a1c09ed61efcfe6184dd3e3531b78346f3d5f",
        "bb88f96a3a85c5c8cc0f559b3ac22f5442948e7b",
    ),
];

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Named {
    commit: String,
    lock_sha256: String,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct NamedFile {
    format: u32,
    #[serde(rename = "source-check")]
    source_check: Named,
}

/// What a Source holds where the Source check workflow goes.
pub(super) enum Held {
    /// The official caller, unchanged, at this commit of `checkablelaw/actions`.
    Official(String),
    /// Anything else, which is the maker's own.
    Own,
    Missing,
}

/// The commit of `checkablelaw/actions` whose Source check goes with the core that `lock` pins, as the release says
/// that holds that lock, or as check knows of the releases from before one said so. It reads and writes nothing else,
/// and says nothing of what a Registry accepts.
pub(super) fn named(release: Option<&Path>, lock: &[u8]) -> Result<Option<String>, Stop> {
    let digest = Fingerprint::of(lock).hex();
    let known = KNOWN
        .iter()
        .find(|(lock, _)| *lock == digest)
        .map(|(_, commit)| *commit);
    let Some(release) = release else {
        return Ok(known.map(str::to_owned));
    };
    if let Some(name) = misspelled(release, NAMED)?.first() {
        return Err(Usage(format!(
            "{} isn't read: a release names its Source check in {NAMED}. Take the release again from {RELEASES}",
            release.join(name).display()
        ))
        .into());
    }
    let path = release.join(NAMED);
    let wrong = |problem: &str| Usage(format!("{}: {problem}", path.display()));
    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(known.map(str::to_owned)),
        Err(e) => return Err(wrong(&e.to_string()).into()),
    };
    if bytes.len() > LOCK_BYTES {
        return Err(wrong("it is at most 64 KiB").into());
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| wrong("it is UTF-8"))?;
    let file: NamedFile = toml::from_str(text).map_err(|e| wrong(&refusal(text, &e)))?;
    if file.format != 1 {
        return Err(wrong("this check reads format 1 only").into());
    }
    let Named { commit, lock_sha256 } = file.source_check;
    if !is_hex(&commit, 40) {
        return Err(wrong("commit isn't a full commit of 40 lowercase hex digits").into());
    }
    if !is_hex(&lock_sha256, 64) {
        return Err(wrong("lock_sha256 isn't 64 lowercase hex digits").into());
    }
    if format!("format = 1\n\n[source-check]\ncommit = \"{commit}\"\nlock_sha256 = \"{lock_sha256}\"\n") != text {
        return Err(
            wrong("it has one spelling, and this isn't it: take the one of the source-core release unchanged").into(),
        );
    }
    if lock_sha256 != digest {
        return Err(Stop::Failed(format!(
            "{} names another {LOCK}: one with SHA-256 {lock_sha256}, and the one beside it has {digest}. Nothing was \
             written\n",
            path.display()
        )));
    }
    if let Some(known) = known.filter(|known| *known != commit) {
        return Err(Stop::Failed(format!(
            "{} names commit {commit} of checkablelaw/actions, and the Source check of this core is at {known}. \
             Nothing was written\n",
            path.display()
        )));
    }
    Ok(Some(commit))
}

/// The official caller at `commit` of `checkablelaw/actions`.
pub(super) fn caller(commit: &str) -> String {
    CALLER.replacen(COMMIT, commit, 1)
}

/// What the Source in this folder holds as its Source check workflow. A link is the maker's own, because writing
/// through it can end up outside the Source, and so is a workflow in a folder that is a link.
pub(super) fn held() -> Result<Held, Usage> {
    let path = Path::new(WORKFLOW);
    for folder in [".github", ".github/workflows"] {
        match fs::symlink_metadata(folder) {
            Ok(found) if found.is_symlink() => {
                return Ok(if path.exists() { Held::Own } else { Held::Missing });
            }
            Ok(found) if !found.is_dir() => return Ok(Held::Missing),
            Ok(_) => {}
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Held::Missing),
            Err(e) => return Err(Usage(format!("{folder}: {e}"))),
        }
    }
    match fs::symlink_metadata(path) {
        Ok(found) if !found.is_file() => Ok(Held::Own),
        Ok(_) => {
            let bytes = read(path)?;
            let commit = CALLER.split_once(COMMIT).and_then(|(before, after)| {
                let commit = std::str::from_utf8(&bytes)
                    .ok()?
                    .strip_prefix(before)?
                    .strip_suffix(after)?;
                is_hex(commit, 40).then(|| commit.to_owned())
            });
            Ok(commit.map_or(Held::Own, Held::Official))
        }
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => Ok(Held::Missing),
        Err(e) => Err(Usage(format!("{WORKFLOW}: {e}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The locks as `checkablelaw/actions` holds them under `source-check/cores/`, each with the commit that added it.
    #[test]
    fn the_releases_from_before_one_named_its_source_check_keep_theirs() {
        let commits = [
            "831695535aadfc1844d81acb3bb0e0922fe892fc",
            "af2d12c45fadf68479e7c982e65465cf68dc7f1d",
            "bb88f96a3a85c5c8cc0f559b3ac22f5442948e7b",
        ];
        // Every release that check downloads has a Source check, so no update by download leaves a workflow behind.
        for ((_, lock), commit) in TRUSTED.iter().zip(commits) {
            assert_eq!(named(None, lock).unwrap().as_deref(), Some(commit));
        }
        assert_eq!(named(None, b"another lock").unwrap(), None);
    }
}
