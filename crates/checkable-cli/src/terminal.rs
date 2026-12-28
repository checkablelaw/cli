#[cfg(unix)]
mod globe;

use crate::{Args, output::Outcome, source::Issue};
use checkable_seal::Value;
use checkable_vlrs::{Report, Status, Verdict};
use std::fmt::Write;
use std::io::{IsTerminal, stdout};

pub fn literal(value: &str) -> String {
    let mut result = String::new();
    for c in value.chars() {
        if c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}') {
            result.extend(c.escape_default());
        } else {
            result.push(c);
        }
    }
    result
}

#[derive(Debug)]
pub(crate) struct Screen {
    pub width: usize,
    pub color: bool,
}

impl Screen {
    pub fn detect(args: &Args) -> Option<Self> {
        Self::for_stream(args, false)
    }

    pub fn for_stream(args: &Args, error: bool) -> Option<Self> {
        let stderr = std::io::stderr();
        let terminal = if error {
            stderr.is_terminal()
        } else {
            stdout().is_terminal()
        };
        if args.raw || args.json || !terminal || std::env::var("TERM").as_deref() == Ok("dumb") {
            return None;
        }
        let size = if error {
            terminal_size::terminal_size_of(stderr)
        } else {
            terminal_size::terminal_size_of(stdout())
        };
        Some(Self {
            width: size.map_or(80, |(w, _)| usize::from(w.0)).clamp(20, 88),
            color: std::env::var_os("NO_COLOR").is_none_or(|s| s.is_empty()),
        })
    }

    pub fn welcome(&self, start: bool) -> Outcome {
        let help = if start { self.shortcuts() } else { String::new() };
        let plain = self.heading() + &help;
        #[cfg(unix)]
        if self.color {
            return globe::show(self, start, plain, &help);
        }
        Outcome::Text(plain)
    }

    fn heading(&self) -> String {
        let name = self.style("1", "Checkable Law");
        let version = format!("check {}", env!("CARGO_PKG_VERSION"));
        let separator = if self.width >= 26 { "  " } else { "\n" };
        format!("{name}{separator}{version}\n")
    }

    fn shortcuts(&self) -> String {
        let mut out = String::from("\n");
        for (command, action) in [
            ("check docs first-check", "Try a real citation"),
            ("check source --help", "Test or build a Source"),
            ("check docs", "Browse offline guides"),
            ("check --help", "See all commands"),
        ] {
            if self.width >= 47 {
                let _ = writeln!(out, "{}{}", self.style("36", &format!("{command:<25}")), action);
            } else {
                let _ = writeln!(out, "{}\n{}", self.style("36", command), self.wrap("  ", action));
            }
        }
        out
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
            3 => ("1;33", "Insufficient evidence"),
            _ if report.skips() != 0 => ("1;33", "Passed with caveats"),
            _ => ("1;32", "Checks passed"),
        };
        let mut out = format!("{}  {}\n", self.style("1", "Citation"), self.style(tone, title));
        for line in &report.lines {
            if line.status != Status::Ok {
                let _ = writeln!(out, "{}", self.wrap("  ", &literal(&line.label)));
                for problem in &line.problems {
                    // The recovery below explains when a download is safe.
                    let problem = problem.strip_suffix(crate::cache::FETCH_HINT).unwrap_or(problem);
                    let _ = writeln!(out, "{}", self.wrap("  ", &literal(problem)));
                }
            }
        }
        let label_width = if report.checks.iter().any(|c| c.claim == "as_of") {
            31
        } else {
            23
        };
        let detail_column = 15 + label_width;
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
                    "as_of" => "Edition in force on",
                    "as_known_on" => "As known on",
                    "unit_status" => "Unit status",
                    "publisher_url" => "Publisher URL",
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
                    let separator = if label.len() + 4 + day.len() > self.width {
                        "\n   "
                    } else {
                        " "
                    };
                    let _ = write!(label, "{separator}{day}");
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
                    "matches_source_sha512" => "Matches the Source’s SHA-512 entry",
                    "differs_from_source_sha512" => "Differs from the Source’s SHA-512 entry",
                    "source_sha512_unavailable" => "No usable SHA-512 in the Source",
                    "hash_algorithm_not_checked" => "Only SHA-512 can be compared",
                    "matches_recorded_retrieval_url" => "Matches the recorded download URL",
                    "differs_from_recorded_retrieval_url" => "Differs from the recorded download URL",
                    "retrieval_url_unavailable" => "No unique download URL for these bytes",
                    "matches_bwb_edition_address" => "Matches the BWB edition URL",
                    "no_unique_whole_bwb_article" => "No single whole BWB article to compare",
                    "document_unavailable" => "Document unavailable",
                    "paragraph_count_differs" => "Paragraph count differs",
                    "document_digest_matches" | "passage_digest_matches" => "Fingerprint matches",
                    "document_digest_differs" | "passage_digest_differs" => "Fingerprint differs",
                    "bounds_only_no_passage_digest" => "No fingerprint. Passage identity unverified",
                    "numbered_paragraphs_match" => "Numbered paragraphs match",
                    "number_or_text_differs" => "Paragraph number or wording differs",
                    other => &other.replace('_', " "),
                };
                let mark = self.style(color, mark);
                let row = if wide {
                    let name = if i == 0 { heading } else { "" };
                    let prefix = self.style("1", &format!("{name:<11}"));
                    let detail = textwrap::fill(reason, textwrap::Options::new(self.width - detail_column))
                        .replace('\n', &format!("\n{:detail_column$}", ""));
                    format!("{prefix}{mark}  {label:<label_width$} {detail}")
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
    fn a_pass_without_a_passage_digest_keeps_its_caveat() {
        let mut report = Report::default();
        report.checks.push(Check {
            group: "integrity",
            claim: "passage",
            verdict: Verdict::Insufficient,
            reason: "bounds_only_no_passage_digest",
        });
        let screen = Screen {
            width: 88,
            color: false,
        };
        let Outcome::Printed { out, code, .. } = screen.citation(&report, &Value::Null, None) else {
            panic!()
        };
        assert_eq!(code, 0);
        assert!(out.contains("Passed") && out.contains("?  Passage"));
    }

    #[test]
    fn report_data_cannot_control_the_terminal() {
        let mut report = Report::default();
        report.report("citation", vec!["URL contains \x1b[2J\r\ntext".into()]);
        let screen = Screen {
            width: 88,
            color: false,
        };
        let Outcome::Printed { out, .. } = screen.citation(&report, &Value::Null, None) else {
            panic!()
        };
        assert!(!out.contains(['\x1b', '\r']) && !out.contains("\ntext"));
    }

    #[test]
    fn unresolved_date_stays_visible_without_colour() {
        let citation = checkable_seal::parse(br#"{"as_of":"2024-01-01","as_known_on":"2026-12-27"}"#).unwrap();
        let report = Report {
            source: Some("sha256:example".into()),
            checks: vec![
                Check {
                    group: "validity",
                    claim: "as_of",
                    verdict: Verdict::Confirmed,
                    reason: "inside_edition_window",
                },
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
            assert!(out.replace("\n   ", " ").contains("Edition in force on 2024-01-01"));
            assert!(out.find("?  As known on 2026-12-27").unwrap() < out.find("✓  Article").unwrap());
            assert!(out.contains("sha256:example"));
        }
    }
}
