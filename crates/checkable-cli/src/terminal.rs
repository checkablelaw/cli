use crate::{Args, output::Outcome, source::Issue};
use checkable_seal::Value;
use checkable_vlrs::{Report, Status, Verdict};
use std::fmt::Write;
use std::io::{IsTerminal, stdout};

#[derive(Debug)]
pub(crate) struct Screen {
    pub width: usize,
    pub color: bool,
}

impl Screen {
    pub fn detect(args: &Args) -> Option<Self> {
        if args.raw || args.json || !stdout().is_terminal() || std::env::var("TERM").as_deref() == Ok("dumb") {
            return None;
        }
        Some(Self {
            width: terminal_size::terminal_size_of(stdout())
                .map_or(80, |(w, _)| usize::from(w.0))
                .clamp(20, 88),
            color: std::env::var_os("NO_COLOR").is_none_or(|s| s.is_empty()),
        })
    }

    pub fn style(&self, sgr: &str, text: &str) -> String {
        if self.color {
            format!("\x1b[{sgr}m{text}\x1b[0m")
        } else {
            text.into()
        }
    }

    pub fn wrap(&self, indent: &str, text: &str) -> String {
        textwrap::fill(
            text,
            textwrap::Options::new(self.width)
                .initial_indent(indent)
                .subsequent_indent(indent),
        )
    }

    pub fn citation(&self, report: &Report, citation: &Value, issue: Option<&Issue>) -> Outcome {
        let code = Outcome::report_code(report);
        let (tone, title) = match code {
            1 if report.checks.iter().any(|c| c.verdict == Verdict::Contradicted) => ("1;31", "Contradiction found"),
            1 => ("1;31", "Could not verify"),
            _ if report.skips() != 0 => ("1;33", "Insufficient evidence"),
            _ => ("1;32", "Checks passed"),
        };
        let mut out = format!("{}  {}\n", self.style("1", "Citation"), self.style(tone, title));
        for line in &report.lines {
            if line.status != Status::Ok {
                let _ = writeln!(out, "{}", self.wrap("  ", &line.label));
                for problem in &line.problems {
                    // The recovery below explains when a download is safe.
                    let problem = problem.strip_suffix(crate::cache::FETCH_HINT).unwrap_or(problem);
                    let _ = writeln!(out, "{}", self.wrap("  ", problem));
                }
            }
        }
        for (group, heading) in [
            ("validity", "Validity"),
            ("integrity", "Integrity"),
            ("fidelity", "Fidelity"),
        ] {
            let mut checks: Vec<_> = report.checks.iter().filter(|c| c.group == group).collect();
            if checks.is_empty() {
                continue;
            }
            checks.sort_by_key(|c| c.verdict == Verdict::Confirmed);
            out.push('\n');
            let wide = self.width >= 76;
            if !wide {
                let _ = writeln!(out, "{}", self.style("1", heading));
            }
            for (i, check) in checks.iter().enumerate() {
                let (color, mark) = match check.verdict {
                    Verdict::Confirmed => ("32", "✓"),
                    Verdict::Contradicted => ("1;31", "✗"),
                    Verdict::Insufficient => ("1;33", "?"),
                };
                let label = match check.claim {
                    "as_of" => "In force on",
                    "as_known_on" => "As known on",
                    "unit_status" => "Unit status",
                    "bwb-lids-v1" => "Quotation",
                    other => other,
                };
                let mut label = label.replace('_', " ");
                label[..1].make_ascii_uppercase();
                if matches!(check.claim, "as_of" | "as_known_on")
                    && let Some(day) = citation.get(check.claim).and_then(Value::as_str)
                    && day.len() == 10
                    && day.bytes().all(|c| c.is_ascii_digit() || c == b'-')
                {
                    let _ = write!(label, " {day}");
                }
                let reason = match check.reason {
                    "outside_knowledge" => "Outside the Source’s coverage",
                    "dates_not_confirmed" => "Both dates must be confirmed",
                    "inside_edition_window" => "Within the edition’s dates",
                    "outside_stated_window" => "Outside the dates stated in the citation",
                    "unique_live_edition" => "One matching edition",
                    "label_matches" => "Label matches",
                    "label_differs" => "Label differs",
                    "whole_article" => "Whole article cited",
                    "marked_current" => "Marked current in the Source",
                    "no_unique_whole_bwb_article" => "No single whole BWB article to compare",
                    "document_unavailable" => "Document unavailable",
                    "paragraph_count_differs" => "Paragraph count differs",
                    "document_digest_matches" | "passage_digest_matches" => "Fingerprint matches",
                    "document_digest_differs" | "passage_digest_differs" => "Fingerprint differs",
                    "bounds_only_no_passage_digest" => "Bounds checked, no passage fingerprint supplied",
                    "numbered_paragraphs_match" => "Numbered paragraphs match",
                    "number_or_text_differs" => "Paragraph number or wording differs",
                    other => &other.replace('_', " "),
                };
                let mark = self.style(color, mark);
                let row = if wide {
                    let name = if i == 0 { heading } else { "" };
                    let prefix = self.style("1", &format!("{name:<11}"));
                    let detail = textwrap::fill(reason, textwrap::Options::new(self.width - 38))
                        .replace('\n', &format!("\n{:38}", ""));
                    format!("{prefix}{mark}  {label:<23} {detail}")
                } else {
                    format!("{mark}  {label}\n{}", self.wrap("   ", reason))
                };
                let _ = writeln!(out, "{row}");
            }
        }
        if let Some(issue) = issue {
            let (_, help, anchor) = issue.advice();
            let command = format!("check docs {}#{anchor}", crate::docs::topic(anchor));
            let _ = writeln!(
                out,
                "\n{}\n{}\n{}",
                self.style("1", &self.wrap("", &issue.to_string())),
                self.wrap("", help),
                self.style("36", &command)
            );
        }
        if let Some(pin) = &report.source {
            let _ = writeln!(out, "\n{} {pin}", self.style("2", "Source"));
        }
        Outcome::Printed {
            out,
            err: String::new(),
            code,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use checkable_vlrs::Check;

    #[test]
    fn unresolved_date_stays_visible_without_colour() {
        let citation = checkable_seal::parse(br#"{"as_known_on":"2026-12-27"}"#).unwrap();
        let report = Report {
            source: Some("sha256:example".into()),
            checks: vec![
                Check {
                    group: "validity",
                    claim: "article",
                    verdict: Verdict::Confirmed,
                    reason: "label_matches",
                },
                Check {
                    group: "validity",
                    claim: "as_known_on",
                    verdict: Verdict::Insufficient,
                    reason: "outside_knowledge",
                },
            ],
            ..Report::default()
        };
        for width in [32, 88] {
            let screen = Screen { width, color: false };
            let Outcome::Printed { out, code, .. } = screen.citation(&report, &citation, None) else {
                panic!()
            };
            assert_eq!(code, 3);
            assert!(out.contains("Insufficient evidence") && !out.contains('\x1b'));
            assert!(out.find("?  As known on 2026-12-27").unwrap() < out.find("✓  Article").unwrap());
            assert!(out.contains("sha256:example"));
        }
    }
}
