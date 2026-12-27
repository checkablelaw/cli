use checkable_seal::{Value, write};
use checkable_vlrs::{Report, Status};
use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;

/// Why check could not run: a wrong command line, or a file it could not read.
#[derive(Debug)]
pub struct Usage(pub String);

/// What a command found.
#[derive(Debug)]
pub enum Outcome {
    /// Text for a person, such as the help.
    Text(String),
    /// A value, printed as text or, with `--json`, under its name.
    Value { name: String, value: Value, text: String },
    /// A check: the kind of thing it took the input for, its report, and a closing line.
    Checked {
        kind: String,
        report: Box<Report>,
        summary: Option<String>,
        issue: Option<Box<crate::source::Issue>>,
    },
    /// Output already written in full, for standard output and standard error, with its exit code. `--json` is the
    /// command's own to honour.
    Printed { out: String, err: String, code: u8 },
}

impl Outcome {
    pub fn text(text: &str) -> Self {
        Outcome::Text(text.to_string())
    }

    pub fn checked(kind: String, report: Report, summary: Option<String>) -> Self {
        Outcome::Checked {
            kind,
            report: Box::new(report),
            summary,
            issue: None,
        }
    }

    pub fn value(name: &str, value: Value, text: String) -> Self {
        Outcome::Value {
            name: name.to_string(),
            value,
            text,
        }
    }

    pub fn report_code(report: &Report) -> u8 {
        if report.failures() > 0 {
            1
        } else if !report.passed() {
            3
        } else {
            0
        }
    }

    pub fn print(self, json: bool) -> ExitCode {
        let code = match &self {
            Outcome::Checked { report, .. } => ExitCode::from(Self::report_code(report)),
            Outcome::Printed { err, code, .. } => {
                let _ = write!(std::io::stderr().lock(), "{err}");
                ExitCode::from(*code)
            }
            _ => ExitCode::SUCCESS,
        };
        written(self.write(&mut std::io::stdout().lock(), json), code)
    }

    fn write(&self, out: &mut impl Write, json: bool) -> io::Result<()> {
        match self {
            Outcome::Printed { out: text, .. } => write!(out, "{text}")?,
            _ if json => writeln!(out, "{}", write(&self.to_json()))?,
            Outcome::Text(text) | Outcome::Value { text, .. } => write!(out, "{text}")?,
            Outcome::Checked {
                kind,
                report,
                summary,
                issue,
            } => {
                writeln!(out, "checking {kind}")?;
                if let Some(pin) = &report.source {
                    writeln!(out, "source: {pin}")?;
                }
                let terminal = io::stdout().is_terminal();
                let display = |s: &str| {
                    if terminal {
                        crate::terminal::literal(s)
                    } else {
                        s.to_owned()
                    }
                };
                for line in &report.lines {
                    let status = match line.status {
                        Status::Note => "",
                        Status::Ok => "ok   ",
                        Status::Skip => "skip ",
                        Status::Fail => "FAIL ",
                    };
                    writeln!(out, "{status}{}", display(&line.label))?;
                    for problem in &line.problems {
                        writeln!(out, "    {}", display(problem))?;
                    }
                }
                for check in &report.checks {
                    writeln!(
                        out,
                        "{} / {}: {} ({})",
                        check.group,
                        check.claim,
                        check.verdict.name().replace('_', " "),
                        check.reason.replace('_', " ")
                    )?;
                }
                if let Some(issue) = issue {
                    write!(out, "{}", issue.render(false, None))?;
                }
                if let Some(summary) = summary {
                    writeln!(out, "{summary}")?;
                }
            }
        }
        out.flush()
    }

    fn to_json(&self) -> Value {
        let (kind, report) = match self {
            Outcome::Text(text) => return Value::Object(vec![("text".into(), Value::str(text))]),
            Outcome::Value { name, value, .. } => return Value::Object(vec![(name.clone(), value.clone())]),
            Outcome::Checked { kind, report, .. } => (kind, report),
            Outcome::Printed { out, .. } => return Value::str(out),
        };
        let lines = report
            .lines
            .iter()
            .map(|line| {
                let status = match line.status {
                    Status::Ok => "ok",
                    Status::Fail => "fail",
                    Status::Skip => "skip",
                    Status::Note => "note",
                };
                Value::Object(vec![
                    ("status".into(), Value::str(status)),
                    ("label".into(), Value::String(line.label.trim_start().to_string())),
                    (
                        "problems".into(),
                        Value::Array(line.problems.iter().map(|p| Value::str(p)).collect()),
                    ),
                ])
            })
            .collect();
        let mut result = Value::Object(vec![
            (
                "tool".into(),
                Value::String(format!("check {}", env!("CARGO_PKG_VERSION"))),
            ),
            ("kind".into(), Value::str(kind)),
            ("passed".into(), Value::Bool(report.passed())),
            ("failures".into(), Value::Number(report.failures().into())),
            ("not_checkable".into(), Value::Number(report.skips().into())),
            ("lines".into(), Value::Array(lines)),
        ]);
        if let Some(pin) = &report.source {
            result.set("source", Value::str(pin));
        }
        if !report.checks.is_empty() {
            result.set("checks", report.checks_json());
        }
        if let Outcome::Checked { issue: Some(issue), .. } = self {
            result.set(
                "diagnostics",
                Value::Array(vec![issue.json("integrity.document", None)]),
            );
        }
        result
    }
}

pub fn usage(usage: &Usage, json: bool) -> ExitCode {
    let result = if json {
        let error = Value::Object(vec![("error".into(), Value::String(usage.0.clone()))]);
        writeln!(std::io::stdout().lock(), "{}", write(&error))
    } else {
        let mut stderr = std::io::stderr().lock();
        let message = if !stderr.is_terminal() {
            usage.0.clone()
        } else if std::env::args_os().any(|arg| arg.to_string_lossy().contains('\n')) {
            crate::terminal::literal(&usage.0)
        } else {
            usage
                .0
                .split('\n')
                .map(crate::terminal::literal)
                .collect::<Vec<_>>()
                .join("\n")
        };
        writeln!(stderr, "check: {}\nRun 'check --help' for how to use it.", message)
    };
    written(result, ExitCode::from(2))
}

/// The exit code once the output is written. A reader that closed the pipe, as `head` does, has what it wanted, so
/// that ends check quietly with the same code.
fn written(result: io::Result<()>, code: ExitCode) -> ExitCode {
    match result {
        Err(e) if e.kind() != io::ErrorKind::BrokenPipe => {
            let _ = writeln!(std::io::stderr(), "check: cannot write the output: {e}");
            ExitCode::from(2)
        }
        _ => code,
    }
}
