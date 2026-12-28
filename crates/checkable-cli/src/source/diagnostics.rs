use super::{Answer, Package, Scratch, Stop, invoke};
use crate::docs;
use crate::mcp::object;
use crate::output::{Outcome, Usage};
use crate::terminal::{Screen, literal};
use checkable_seal::{Fingerprint, Value, parse, write};
use miette::{GraphicalReportHandler, GraphicalTheme, NamedSource, SourceSpan};
use std::ffi::OsStr;
use std::fmt::Write;
use std::fs;
use std::io::IsTerminal;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, thiserror::Error, PartialEq)]
#[error("{message}")]
pub(crate) struct Issue {
    reason: String,
    warning: bool,
    dataset: Option<String>,
    path: Option<PathBuf>,
    message: String,
    declaration: Option<Box<Declaration>>,
}

#[derive(Debug, PartialEq)]
struct Declaration {
    file: PathBuf,
    line: usize,
    column: usize,
    span: SourceSpan,
    text: String,
}

impl Issue {
    pub(crate) fn new(reason: &str, path: Option<PathBuf>, message: String) -> Self {
        Self {
            reason: reason.into(),
            warning: false,
            dataset: None,
            path,
            message,
            declaration: None,
        }
    }

    pub(super) fn for_package(mut self, package: &Package) -> Self {
        self.dataset = package
            .dataset
            .clone()
            .or_else(|| (package.path != Path::new(".")).then(|| package.path.to_string_lossy().into_owned()));
        self
    }

    pub(crate) fn advice(&self) -> (&'static str, &'static str, &'static str) {
        match self.reason.as_str() {
            "document_not_cached" => (
                "fetch_if_trusted_or_stop",
                "Retry with --fetch only if you trust the citation URL and allow network access. Otherwise stop.",
                "fetching-the-publishers-file",
            ),
            "publisher_document_mismatch" => (
                "find_trusted_original_or_stop",
                "Find a trusted original matching the cited fingerprint or stop. Do not replace the fingerprint.",
                "fetching-the-publishers-file",
            ),
            "cached_document_mismatch" => (
                "preserve_cache_and_check_original",
                "Keep the cached file for inspection. Check a trusted original in a separate cache or stop.",
                "fetching-the-publishers-file",
            ),
            "package_unavailable" => (
                "stop",
                "Check the folder after --from-package. Use a trusted package with a readable inputs/ folder and no links.",
                "recovering-from-a-failed-installation",
            ),
            "own_digest_mismatch" | "publisher_digest_mismatch" | "missing_file" => (
                "restore_trusted_copy_or_stop",
                "Restore the original file from a trusted copy or stop. Do not change the digests. Then run:\ncheck source test",
                "recovering-from-a-failed-installation",
            ),
            "missing_lock" => (
                "restore_trusted_lock_or_stop",
                "Copy the matching Source.lock unchanged from a trusted release. If you cannot verify the release, stop.",
                "installing-the-core",
            ),
            "cached_core_mismatch" => (
                "preserve_core_and_use_fresh_cache",
                "Keep the file for inspection. Use a fresh cache for install, test and build.\nIf ../release matches the trusted lock and ../fresh-cache is unused, run:\ncheck source install --from ../release --cache ../fresh-cache\ncheck source test --cache ../fresh-cache",
                "recovering-from-a-failed-installation",
            ),
            "core_not_installed" => (
                "install_pinned_core",
                "Run check source install first, with the same --cache if you gave one: it downloads the core of a release that check knows. Offline, or for another release, with the trusted release matching Source.lock in ../release, run:\ncheck source install --from ../release",
                "installing-the-core",
            ),
            "core_download_failed" => (
                "retry_or_use_local_release",
                "Check the connection and run the command again. Or unpack the release yourself and give its folder with --from.",
                "starting-a-source-with-datasets",
            ),
            "output_not_empty" => (
                "choose_empty_directory",
                "Leave the existing folder intact. Choose a new folder, for example:\ncheck source build package-new",
                "recovering-from-a-failed-installation",
            ),
            "edition_not_read" => (
                "exclude_unread_edition",
                "Do not rely on this edition for citations.",
                "reusing-the-core-offline",
            ),
            "no_ground_for_the_rights" => (
                "review_rights_evidence",
                "Check the licence or other legal basis before reusing these files.",
                "building-with-a-locked-core",
            ),
            _ if self.warning => (
                "review_publisher_evidence",
                "Compare this claim with the publisher before relying on it.",
                "building-with-a-locked-core",
            ),
            _ => (
                "stop",
                "Stop and review the core report before changing any files.",
                "building-with-a-locked-core",
            ),
        }
    }

    fn help(&self, cache: Option<&Path>, restoring: bool) -> String {
        if restoring && self.reason == "missing_file" {
            return "Use a complete trusted package and retry the restore. Do not change the digests.".into();
        }
        let (action, advice, _) = self.advice();
        let mut help = advice.to_owned();
        if matches!(
            action,
            "install_pinned_core" | "restore_trusted_copy_or_stop" | "choose_empty_directory"
        ) {
            let Some(flag) = super::cache_flag(cache) else {
                return "Stop. The cache path cannot be shown safely as a shell argument.".into();
            };
            help.push_str(&flag);
        }
        help
    }

    pub(crate) fn json(&self, check: &str, cache: Option<&Path>) -> Value {
        let (action, _, anchor) = self.advice();
        let mut value = object(vec![
            ("reason", Value::str(&self.reason)),
            ("check", Value::str(check)),
            (
                "path",
                self.path
                    .as_ref()
                    .map_or(Value::Null, |p| Value::str(&p.to_string_lossy())),
            ),
            ("message", Value::str(&self.message)),
            ("recovery", Value::str(action)),
            ("help", Value::String(self.help(cache, check == "restore"))),
            ("guide", docs::guide(anchor)),
        ]);
        if let Some(dataset) = &self.dataset {
            value.set("dataset", Value::str(dataset));
        }
        if let Some(Declaration { file, line, column, .. }) = self.declaration.as_deref() {
            value.set(
                "declaration",
                object(vec![
                    ("path", Value::str(&file.to_string_lossy())),
                    ("line", Value::int(*line as i64)),
                    ("column", Value::int(*column as i64)),
                ]),
            );
        }
        value
    }

    fn show(&self, screen: &Screen, args: &crate::Args) -> String {
        let local_lock = self.reason == "missing_lock" && self.path.as_deref() == Some(Path::new(super::LOCK));
        let wrong_folder = local_lock && matches!(Path::new("Source.toml").try_exists(), Ok(false));
        let (_, _, mut anchor) = self.advice();
        let mut help = self.help(args.cache.as_deref(), args.from_package.is_some());
        let title = match self.reason.as_str() {
            "missing_lock" if wrong_folder => {
                anchor = "starting-from-the-template";
                help = "Run this command from the folder that contains Source.toml and Source.lock.".into();
                "No Source in this folder"
            }
            "missing_lock" if local_lock => {
                help = "Restore Source.lock from a trusted copy of this revision. For a new Source, use the matching trusted release. If you cannot verify it, stop.".into();
                "Source.lock is missing"
            }
            "missing_lock" => "Release lock is missing",
            "package_unavailable" => "Cannot read the restore package",
            "missing_file" if args.from_package.is_some() => "File missing from the restore package",
            "missing_file" => "Input file is missing",
            "cached_core_mismatch" => "Cached core has changed",
            "core_not_installed" => "Source core is not installed",
            "output_not_empty" => "Output folder is not empty",
            "own_digest_mismatch" | "publisher_digest_mismatch" => "Input fingerprint differs",
            "edition_not_read" => "Edition not read",
            _ if self.warning => "Source warning",
            _ => "Source check stopped",
        };
        let mut result = String::new();
        if let Some(dataset) = &self.dataset
            && self.path.is_none()
        {
            let _ = writeln!(result, "{}", screen.style("1", &literal(dataset)));
        }
        let heading = screen.style(if self.warning { "1;33" } else { "1;31" }, title);
        let fields: Vec<_> = self.message.split('\t').collect();
        if let ["edition not read", edition, _, detail, cause, effect] = fields.as_slice() {
            let _ = writeln!(
                result,
                "{heading}: {}\n{}\n{}",
                literal(edition),
                screen.wrap("  ", &literal(&format!("{detail} ({})", cause.replace('_', " ")))),
                screen.wrap("  ", &literal(effect))
            );
        } else if self.warning {
            let _ = writeln!(result, "{heading}\n{}", screen.wrap("  ", &literal(&fields.join(": "))));
        } else {
            let _ = writeln!(result, "{heading}");
            if !matches!(
                self.reason.as_str(),
                "missing_lock" | "missing_file" | "output_not_empty"
            ) {
                for line in self.message.lines() {
                    let _ = writeln!(result, "{}", literal(line));
                }
            }
        }
        if !local_lock && let Some(path) = &self.path {
            let _ = writeln!(result, "{}", literal(&path.to_string_lossy()));
        }
        if let Some(declaration) = &self.declaration {
            let _ = writeln!(
                result,
                "{}:{}:{}",
                literal(&declaration.file.to_string_lossy()),
                declaration.line,
                declaration.column
            );
        }
        result.push('\n');
        for line in help.lines() {
            let line = if line.starts_with("check ") {
                screen.style("36", line)
            } else {
                screen.wrap("", line)
            };
            let _ = writeln!(result, "{line}");
        }
        let guide = format!("check docs {}#{anchor}", docs::topic(anchor));
        let _ = writeln!(result, "\n{}", screen.style("36", &guide));
        result
    }

    pub(crate) fn render(&self, source: Option<&crate::Args>) -> String {
        let (_, _, anchor) = self.advice();
        let help = self.help(
            source.and_then(|args| args.cache.as_deref()),
            source.is_some_and(|args| args.from_package.is_some()),
        );
        if source.is_some() && self.declaration.is_none() {
            let mut result = String::new();
            let fields: Vec<_> = self.message.split('\t').collect();
            match fields.as_slice() {
                ["edition not read", edition, _, detail, cause, effect] => {
                    let _ = writeln!(
                        result,
                        "\nEdition not read: {edition}\n{detail} ({})\n{effect}",
                        cause.replace('_', " ")
                    );
                }
                _ => {
                    let _ = writeln!(result, "{}\n{}", self.reason, self.message.trim_end());
                }
            }
            if let Some(path) = &self.path
                && !result.contains(path.to_string_lossy().as_ref())
            {
                let _ = writeln!(result, "{}", path.display());
            }
            let _ = writeln!(result, "\n{help}\ncheck docs {}#{anchor}", docs::topic(anchor));
            return result;
        }
        let message = match &self.path {
            Some(path) if self.declaration.is_none() && !self.message.contains(path.to_string_lossy().as_ref()) => {
                format!("{}: {self}", path.display())
            }
            _ => self.to_string(),
        };
        let mut diagnostic = miette::MietteDiagnostic::new(message)
            .with_code(&self.reason)
            .with_help(format!("{help}\ncheck docs {}#{anchor}", docs::topic(anchor)));
        let mut result = String::new();
        let handler = GraphicalReportHandler::new_themed(GraphicalTheme::unicode_nocolor())
            .with_wrap_lines(source.is_none())
            .with_width(96)
            .with_context_lines(0);
        if self.warning {
            diagnostic = diagnostic.with_severity(miette::Severity::Warning);
        }
        if let Some(Declaration { file, span, text, .. }) = self.declaration.as_deref() {
            diagnostic = diagnostic.with_label(miette::LabeledSpan::new_with_span(
                Some("file declaration".into()),
                *span,
            ));
            let report = miette::Report::new(diagnostic)
                .with_source_code(NamedSource::new(file.display().to_string(), text.clone()));
            let _ = handler.render_report(&mut result, report.as_ref());
        } else {
            let _ = handler.render_report(&mut result, &diagnostic);
        }
        result
    }
}

#[derive(Default)]
pub(super) struct Diagnostics {
    errors: Vec<Issue>,
    warnings: Vec<Issue>,
    pub(super) packages: Vec<Value>,
}

impl Diagnostics {
    pub(super) fn built(&mut self, package: &Package, path: &Path) {
        if let Ok(bytes) = fs::read(path.join("source.json")) {
            let pin = format!("sha256:{}", Fingerprint::of(&bytes).hex());
            let mut result = package.result(path);
            result.set("pin", Value::String(pin));
            self.packages.push(result);
        }
    }

    pub(super) fn ask(
        &mut self,
        core: &Path,
        root: &Path,
        package: &Package,
        args: &[&OsStr],
    ) -> Result<Answer, Usage> {
        // Diagnostics are optional. Only the process exit status decides whether the check passed.
        let destination = args.get(1).map(Path::new);
        let scratch = std::env::temp_dir()
            .canonicalize()
            .ok()
            .filter(|p| {
                !p.starts_with(root)
                    && !destination
                        .and_then(|d| d.canonicalize().ok())
                        .is_some_and(|d| p.starts_with(d))
            })
            .and_then(|_| Scratch::new().ok());
        let channel = scratch
            .as_ref()
            .and_then(|s| s.0.canonicalize().ok())
            .map(|p| p.join("diagnostics.json"));
        let answer = invoke(
            core,
            &package.under(root),
            args,
            channel.as_deref(),
            std::process::Stdio::null(),
        )?;
        let report = channel
            .filter(|p| p.is_file() && !p.is_symlink())
            .and_then(|p| fs::read(p).ok())
            .and_then(|b| parse(&b).ok());
        if let Some(report) = report
            && report.get("version") == Some(&Value::int(1))
            && let Some(rows) = report.get("diagnostics").and_then(Value::as_array)
        {
            for row in rows {
                let field = |key| row.get(key).and_then(Value::as_str);
                if let (Some(severity), Some(code), Some(message)) =
                    (field("severity"), field("code"), field("message"))
                    && (severity == "warning" || severity == "error" && answer.is_err())
                {
                    self.add(
                        package,
                        severity == "warning",
                        code,
                        field("path"),
                        message,
                        destination,
                    );
                }
            }
        } else {
            let text = match &answer {
                Ok(out) => out,
                Err(err) => err,
            };
            self.legacy(package, text, answer.is_err(), destination);
        }
        Ok(answer)
    }

    fn add(
        &mut self,
        package: &Package,
        warning: bool,
        code: &str,
        path: Option<&str>,
        message: &str,
        destination: Option<&Path>,
    ) {
        // Some cores relay the legacy record inside a generic diagnostic.
        let (code, path, message) = match (warning, code, path, message.strip_prefix("missing_file\t")) {
            (false, "source_error", None, Some(file)) if !file.is_empty() && !file.contains(char::is_control) => {
                ("missing_file", Some(file), "A required input file is missing.")
            }
            _ => (code, path, message),
        };
        let local = path.map(Path::new).filter(|p| {
            !p.as_os_str().is_empty()
                && p.components()
                    .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
        });
        let path = if code == "output_not_empty" {
            destination.map(Path::to_path_buf)
        } else {
            local.map(|p| {
                if package.path == Path::new(".") {
                    p.into()
                } else {
                    package.path.join(p)
                }
            })
        };
        let mut issue = Issue::new(code, path, message.to_owned()).for_package(package);
        issue.warning = warning;
        if matches!(code, "own_digest_mismatch" | "publisher_digest_mismatch")
            && let Some(name) = local.and_then(Path::to_str)
        {
            let (file, name) = if package.dataset.is_some() {
                (
                    package.path.join("Dataset.toml"),
                    name.replacen("originals/", "inputs/", 1),
                )
            } else if package.path == Path::new(".") {
                (PathBuf::from("Source.toml"), name.to_owned())
            } else {
                (package.path.join("Source.toml"), name.to_owned())
            };
            if let Ok(text) = fs::read_to_string(&file) {
                let entry = format!("path = \"{name}\"");
                let mut matches = text.lines().enumerate().filter(|(_, s)| s.trim() == entry);
                if let Some((line, s)) = matches.next()
                    && matches.next().is_none()
                    && let Some(column) = s.find('"').map(|i| i + 1)
                {
                    let offset = text.split_inclusive('\n').take(line).map(str::len).sum::<usize>() + column;
                    issue.declaration = Some(Box::new(Declaration {
                        file,
                        line: line + 1,
                        column: column + 1,
                        span: (offset, name.len()).into(),
                        text,
                    }));
                }
            }
        }
        let list = if warning { &mut self.warnings } else { &mut self.errors };
        if !list.contains(&issue) {
            list.push(issue);
        }
    }

    // Older cores only emit tab-separated records. Never infer a repair from arbitrary prose.
    fn legacy(&mut self, package: &Package, text: &str, failed: bool, destination: Option<&Path>) {
        for line in text.lines() {
            let fields: Vec<_> = line.split('\t').collect();
            match fields.as_slice() {
                ["missing_file", _] if failed => self.add(package, false, "source_error", None, line, None),
                [code @ ("own_digest_mismatch" | "publisher_digest_mismatch"), path] if failed => self.add(
                    package,
                    false,
                    code,
                    Some(path),
                    &format!("{path} differs from its recorded digest"),
                    None,
                ),
                ["edition not read", _, path, ..] => {
                    self.add(package, true, "edition_not_read", Some(path), line, None)
                }
                ["own check, not reviewed", _, ..] => {
                    self.add(package, true, "own_check_not_reviewed", None, line, None)
                }
                [
                    kind @ ("no check of its own"
                    | "dates differ"
                    | "no ground for the rights"
                    | "first day not compared with the file"
                    | "days rest on your statement"
                    | "absence rests on parts without law"),
                    _,
                    ..,
                ] => self.add(package, true, &kind.replace(' ', "_"), None, line, None),
                _ if failed
                    && destination.is_some_and(|p| {
                        line == format!("{} is not an empty folder", p.display())
                            && p.read_dir().is_ok_and(|mut d| d.next().is_some())
                    }) =>
                {
                    self.add(package, false, "output_not_empty", None, line, destination)
                }
                _ => (),
            }
        }
    }

    pub(super) fn finish(mut self, check: &str, done: Result<String, Stop>, args: &crate::Args) -> Outcome {
        let json = args.json;
        let (code, text) = match done {
            Ok(out) if matches!(check, "lock" | "manifest") => {
                return Outcome::Printed {
                    out,
                    err: String::new(),
                    code: 0,
                };
            }
            Ok(out) => (0, out),
            Err(Stop::Failed(err)) => (1, err),
            Err(Stop::Rejected(issue)) => {
                let text = issue.to_string();
                self.errors.push(issue);
                (1, text)
            }
            Err(Stop::Usage(Usage(err))) => (2, err),
            Err(Stop::Unavailable(issue)) => {
                let text = issue.to_string();
                self.errors.push(issue);
                (2, text)
            }
        };
        let screen = Screen::for_stream(args, code != 0);
        let mut err = String::new();
        let terminal = |errors: &[Issue]| {
            text.split_inclusive('\n')
                .filter(|line| {
                    let line = line.trim_end();
                    !self
                        .warnings
                        .iter()
                        .any(|i| i.reason == "edition_not_read" && i.message == line)
                        && !errors.iter().any(|i| {
                            i.message == line
                                || i.reason == "output_not_empty"
                                    && i.path
                                        .as_ref()
                                        .is_some_and(|p| line == format!("{} is not an empty folder", p.display()))
                                || line.split_once('\t').is_some_and(|(code, path)| {
                                    code == i.reason
                                        && (i.path.as_deref() == Some(Path::new(path))
                                            || i.dataset.as_ref().zip(path.strip_prefix("inputs/")).is_some_and(
                                                |(name, file)| {
                                                    i.path.as_ref()
                                                        == Some(
                                                            &Path::new("datasets")
                                                                .join(name)
                                                                .join("originals")
                                                                .join(file),
                                                        )
                                                },
                                            ))
                                })
                        })
                })
                .map(|line| {
                    let Some(screen) = &screen else {
                        return line.to_owned();
                    };
                    let clean = line
                        .trim_end_matches('\n')
                        .split('\t')
                        .map(literal)
                        .collect::<Vec<_>>()
                        .join("\t");
                    if code != 0 {
                        return screen.wrap("", &clean.replace('\t', ": ")) + "\n";
                    }
                    clean + "\n"
                })
                .collect::<String>()
        };
        if code != 0 {
            self.packages.clear();
            if self.errors.is_empty() {
                self.errors.push(Issue::new("source_error", None, text.clone()));
                err = if let Some(screen) = &screen {
                    self.errors[0].show(screen, args)
                } else if std::io::stderr().is_terminal() {
                    self.errors[0].render(Some(args))
                } else if code == 2 {
                    format!("check: {text}\n")
                } else {
                    text.clone()
                };
            } else if !json {
                if code == 1 {
                    err = terminal(&self.errors);
                }
                for (index, issue) in self.errors.iter().enumerate() {
                    if !matches!(
                        issue.reason.as_str(),
                        "own_digest_mismatch" | "publisher_digest_mismatch"
                    ) || !self.errors[..index]
                        .iter()
                        .any(|other| other.path == issue.path && other.advice() == issue.advice())
                    {
                        err += &match &screen {
                            Some(screen) => issue.show(screen, args),
                            None => issue.render(Some(args)),
                        };
                    } else if screen.is_some() {
                        err.push_str("Both recorded fingerprints differ.\n");
                    } else {
                        let _ = writeln!(err, "Also: {}", issue.reason);
                    }
                }
            }
        }
        let out = if json {
            let mut value = if code == 2 {
                object(vec![("error", Value::String(text))])
            } else {
                object(vec![("passed", Value::Bool(code == 0)), ("text", Value::String(text))])
            };
            value.set(
                "diagnostics",
                Value::Array(
                    self.errors
                        .iter()
                        .map(|i| i.json(check, args.cache.as_deref()))
                        .collect(),
                ),
            );
            value.set(
                "warnings",
                Value::Array(
                    self.warnings
                        .iter()
                        .map(|i| i.json(check, args.cache.as_deref()))
                        .collect(),
                ),
            );
            if let [package] = self.packages.as_slice()
                && let Some(pin) = package.get("pin")
            {
                value.set("pin", pin.clone());
            }
            value.set("packages", Value::Array(self.packages));
            err.clear();
            write(&value) + "\n"
        } else {
            let mut out = if code == 0 { terminal(&[]) } else { String::new() };
            if let Some(screen) = &screen
                && code == 0
                && matches!(check, "init" | "test" | "build")
            {
                let mut shown = String::new();
                let status = if self.warnings.is_empty() {
                    screen.style("1;32", "Passed")
                } else {
                    screen.style("1;33", "Passed with warnings")
                };
                let _ = writeln!(shown, "{}  {status}", screen.style("1", &format!("Source {check}")));
                for line in out.lines() {
                    let fields: Vec<_> = line.split('\t').collect();
                    match fields.as_slice() {
                        [line] if line.starts_with("wrote ") => {
                            let _ = writeln!(shown, "  {line}");
                        }
                        [line] if line.starts_with("datasets/") && line.ends_with(':') => {
                            let _ = writeln!(shown, "\n{}", screen.style("1", line));
                        }
                        [line] if line.starts_with("passed with source-core ") => {
                            let _ = writeln!(shown, "\n{}", screen.wrap("", line));
                        }
                        ["ok", path, details @ ..] => {
                            let mark = if details.contains(&"not read") {
                                screen.style("1;33", "?")
                            } else {
                                screen.style("32", "✓")
                            };
                            let _ = writeln!(shown, "\n{mark} {path}\n{}", screen.wrap("  ", &details.join(" · ")));
                        }
                        ["status", edition, detail] => {
                            let _ = writeln!(
                                shown,
                                "\n{}\n{}",
                                screen.style("1", edition),
                                screen.wrap("  ", &detail.replace('_', " "))
                            );
                        }
                        [label, rest @ ..] if !rest.is_empty() => {
                            let _ = writeln!(
                                shown,
                                "\n{}\n{}",
                                screen.style("1;33", &label.replace('_', " ")),
                                screen.wrap("  ", &rest.join(": "))
                            );
                        }
                        _ => {
                            let _ = writeln!(shown, "\n{line}");
                        }
                    }
                }
                out = shown;
            }
            let interactive = if code == 0 {
                std::io::stdout().is_terminal()
            } else {
                std::io::stderr().is_terminal()
            };
            let stream = if code == 0 { &mut out } else { &mut err };
            for warning in self.warnings {
                if warning.reason == "edition_not_read" || !text.lines().any(|line| line == warning.message) {
                    if let Some(screen) = &screen {
                        stream.push('\n');
                        *stream += &warning.show(screen, args);
                    } else {
                        *stream += &warning.render(interactive.then_some(args));
                    }
                }
            }
            out
        };
        Outcome::Printed { out, err, code }
    }
}
