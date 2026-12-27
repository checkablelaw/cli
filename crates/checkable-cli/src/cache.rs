use crate::source::Issue;
use checkable_seal::Fingerprint;
use checkable_vlrs::Publisher;
use std::path::{Path, PathBuf};

pub fn default_dir() -> PathBuf {
    std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
        .unwrap_or_else(std::env::temp_dir)
        .join("checkable")
}

/// The User-Agent `--fetch` sends: `CHECK_USER_AGENT` whenever it is set, even to nothing.
#[cfg(any(feature = "fetch", test))]
fn user_agent(set: Option<String>) -> String {
    set.unwrap_or_else(|| format!("check/{} (+https://checkablelaw.org)", env!("CARGO_PKG_VERSION")))
}

/// The publisher's bytes from a folder on disk, in the layout the reference checker writes: `blob-<hex>` for a
/// document, `pub-<regulation>_manifest.xml` for a manifest. It fetches what it lacks only when allowed to.
#[derive(Debug)]
pub struct Cache {
    dir: PathBuf,
    fetch: bool,
    pub issue: Option<Issue>,
    #[cfg(feature = "fetch")]
    pace: Option<std::time::Instant>,
}

impl Cache {
    pub fn new(dir: PathBuf, fetch: bool) -> Self {
        Cache {
            dir,
            fetch,
            issue: None,
            #[cfg(feature = "fetch")]
            pace: None,
        }
    }

    fn read_or_fetch(&mut self, path: &Path, url: &str, fingerprint: Option<&str>) -> Result<Vec<u8>, String> {
        self.issue = None;
        match std::fs::read(path) {
            Ok(bytes) => return Ok(bytes),
            Err(e) if !self.fetch => {
                if e.kind() != std::io::ErrorKind::NotFound {
                    return Err(format!("{}: {e}", path.display()));
                }
                self.issue = Some(Issue::new(
                    "document_not_cached",
                    Some(path.into()),
                    "The document is not cached. No download was requested.".into(),
                ));
                return Err(format!(
                    "{url} is not in the cache {}; pass --fetch to fetch it from the publisher",
                    self.dir.display()
                ));
            }
            Err(_) => (),
        }
        let bytes = self.get(url)?;
        if let Some(expected) = fingerprint {
            let got = Fingerprint::of(&bytes).to_string();
            if got != expected {
                self.issue = Some(Issue::new(
                    "publisher_document_mismatch",
                    None,
                    "The download differs from the cited document and was not cached.".into(),
                ));
                return Err(format!(
                    "the publisher served other bytes than {expected} at {url}: {got}"
                ));
            }
        }
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("{}: {e}", self.dir.display()))?;
        let part = path.with_extension("part");
        std::fs::write(&part, &bytes)
            .and_then(|()| std::fs::rename(&part, path))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(bytes)
    }

    #[cfg(feature = "fetch")]
    fn get(&mut self, url: &str) -> Result<Vec<u8>, String> {
        use std::time::{Duration, Instant};
        const PAUSE: Duration = Duration::from_millis(600);
        if let Some(wait) = self.pace.and_then(|last| PAUSE.checked_sub(last.elapsed())) {
            std::thread::sleep(wait);
        }
        self.pace = Some(Instant::now());
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(120)))
            .build()
            .new_agent();
        let mut response = agent
            .get(url)
            .header("User-Agent", user_agent(std::env::var("CHECK_USER_AGENT").ok()))
            .call()
            .map_err(|e| format!("{url}: {e}"))?;
        let bytes = response
            .body_mut()
            .with_config()
            .limit(256 * 1024 * 1024)
            .read_to_vec()
            .map_err(|e| format!("{url}: {e}"))?;
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), "got  {url}");
        Ok(bytes)
    }

    #[cfg(not(feature = "fetch"))]
    fn get(&mut self, url: &str) -> Result<Vec<u8>, String> {
        Err(format!("{url}: this build of check cannot fetch"))
    }
}

impl Publisher for Cache {
    fn document(&mut self, fingerprint: &str, url: &str) -> Result<Vec<u8>, String> {
        let hex = fingerprint.strip_prefix("sha256:").unwrap_or(fingerprint);
        if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(format!("{fingerprint} is not a fingerprint"));
        }
        let path = self.dir.join(format!("blob-{hex}"));
        self.read_or_fetch(&path, url, Some(fingerprint))
    }

    fn manifest(&mut self, regulation: &str, url: &str) -> Result<Vec<u8>, String> {
        if regulation.is_empty()
            || !regulation
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(format!(
                "'{regulation}' is not a regulation identifier this cache can name a file by"
            ));
        }
        let path = self.dir.join(format!("pub-{regulation}_manifest.xml"));
        self.read_or_fetch(&path, url, None)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_user_agent_names_check_and_its_version_unless_check_user_agent_is_set() {
        assert_eq!(
            super::user_agent(None),
            format!("check/{} (+https://checkablelaw.org)", env!("CARGO_PKG_VERSION"))
        );
        assert_eq!(super::user_agent(Some("mine/1".into())), "mine/1");
        assert_eq!(super::user_agent(Some(String::new())), "");
    }
}
