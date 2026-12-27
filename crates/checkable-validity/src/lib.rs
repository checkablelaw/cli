//! Offline comparison with one Source manifest. The pin identifies the evidence, not its author.

use Verdict::{Confirmed, Contradicted, Insufficient};
use checkable_seal::{Fingerprint, Value, parse};
use checkable_vlrs::{Check, DRAFT, EMBEDDED_SCHEMAS, Publisher, Report, Schemas, Vectors, Verdict};
use std::path::{Component, Path};

mod bwb;

#[derive(Debug)]
pub struct Comparison {
    pub report: Report,
    /// The unique indexed unit at the cited bounds in the matching document.
    pub passage: Option<Vec<u8>>,
}

fn text<'a>(v: &'a Value, path: &[&str]) -> Option<&'a str> {
    v.at(path).and_then(Value::as_str)
}

fn list<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key).and_then(Value::as_array).unwrap_or_default()
}

fn number(v: &Value, key: &str) -> Option<usize> {
    let Value::Number(n) = v.get(key)? else { return None };
    n.as_str().parse().ok()
}

fn file(root: &Path, manifest: &Value, path: &str) -> Result<Vec<u8>, String> {
    let mut full = root.to_path_buf();
    for part in Path::new(path).components() {
        if !matches!(part, Component::Normal(_)) {
            return Err("invalid Source path".into());
        }
        full.push(part);
        if full.is_symlink() {
            return Err("Source path contains a symbolic link".into());
        }
    }
    let mut items = list(manifest, "files")
        .iter()
        .filter(|f| text(f, &["path"]) == Some(path));
    let item = items.next().ok_or("unlisted Source file")?;
    if items.next().is_some() || !full.is_file() {
        return Err(format!("missing or ambiguous Source file: {path}"));
    }
    let bytes = std::fs::read(full).map_err(|e| e.to_string())?;
    if number(item, "size") != Some(bytes.len()) || text(item, &["sha256"]) != Some(&Fingerprint::of(&bytes).hex()) {
        return Err(format!("{path} differs from source.json"));
    }
    Ok(bytes)
}

/// Inclusive dates in a validated register window.
pub fn contains(from: &str, until: Option<&str>, day: &str) -> bool {
    from <= day && until.is_none_or(|end| day <= end)
}

/// VLRS 4.3, latest first when read in descending order.
#[derive(Debug, Eq, PartialEq, Ord, PartialOrd)]
pub struct Rank<'a> {
    pub in_force: &'a str,
    pub shown: Option<&'a str>,
    pub label: &'a str,
}

pub fn labels(named: (&str, Option<&str>), indexed: (&str, Option<&str>)) -> (bool, bool) {
    (named.0 == indexed.0, named.1 == indexed.1)
}

fn within(entry: &Value, key: &str, day: &str) -> Option<bool> {
    let window = entry.get(key)?;
    let from = text(window, &["from"])?;
    let until = match window.get("until") {
        None => None,
        Some(end) => Some(end.as_str()?),
    };
    Some(contains(from, until, day))
}

fn finding(claim: &'static str, verdict: Verdict, reason: &'static str) -> Check {
    Check {
        group: "validity",
        claim,
        verdict,
        reason,
    }
}

fn dates(c: &Value, work: Option<&Value>, edition: Option<&Value>, missing: &'static str) -> [Check; 3] {
    let date = |claim, key, day: Option<&str>| {
        let Some(day) = day else {
            return finding(claim, Insufficient, "date_not_stated");
        };
        if within(c, key, day) == Some(false) {
            return finding(claim, Contradicted, "outside_stated_window");
        }
        let (Some(w), Some(e)) = (work, edition) else {
            return finding(claim, Insufficient, missing);
        };
        if key == "in_force" && within(w, "coverage", day) != Some(true) {
            return finding(claim, Insufficient, "outside_coverage");
        }
        if key == "shown"
            && text(w, &["publisher_manifest", "generated_at"])
                .and_then(|s| s.get(..10))
                .is_none_or(|made| day > made)
        {
            return finding(claim, Insufficient, "outside_knowledge");
        }
        match within(e, key, day) {
            None => finding(claim, Insufficient, "window_unknown"),
            Some(false) => finding(claim, Contradicted, "outside_edition_window"),
            Some(true)
                if c.has(key)
                    && ["from", "until"].iter().any(|bound| {
                        let bound_of = |v| text(v, &[key, bound]).unwrap_or("9999-12-31");
                        bound_of(c) != bound_of(e)
                    }) =>
            {
                finding(claim, Contradicted, "window_differs")
            }
            Some(true) if key == "shown" && !c.has(key) => {
                finding(claim, Confirmed, "inside_source_window_not_stated_in_citation")
            }
            Some(true) => finding(claim, Confirmed, "inside_edition_window"),
        }
    };
    let day = text(c, &["as_of"]);
    let known = text(c, &["as_known_on"]);
    let effective = date("as_of", "in_force", day);
    let shown = date("as_known_on", "shown", known);
    let mut choice = finding("edition", Insufficient, "dates_not_confirmed");
    if let (Some(w), Some(e), Some(d), Some(k)) = (work, edition, day, known) {
        if e.has("withdrawn") || effective.verdict == Contradicted || shown.verdict == Contradicted {
            choice = finding(
                "edition",
                Contradicted,
                if e.has("withdrawn") {
                    "withdrawn"
                } else {
                    "dates_conflict"
                },
            );
        } else if effective.verdict == Confirmed && shown.verdict == Confirmed {
            let mut candidates = Vec::new();
            for entry in list(w, "editions").iter().filter(|v| !v.has("withdrawn")) {
                if within(entry, "in_force", d) == Some(false) || within(entry, "shown", k) == Some(false) {
                    continue;
                }
                let (Some(in_force), Some(start), Some(label)) = (
                    text(entry, &["in_force", "from"]),
                    text(entry, &["shown", "from"]),
                    text(entry, &["edition"]),
                ) else {
                    return [
                        effective,
                        shown,
                        finding("edition", Insufficient, "candidate_window_unknown"),
                    ];
                };
                candidates.push(Rank {
                    in_force,
                    shown: Some(start),
                    label,
                });
            }
            candidates.sort();
            if let Some(selected) = candidates.pop() {
                choice = if Some(selected.label) != text(c, &["rendition"]) {
                    finding("edition", Contradicted, "other_edition_selected")
                } else if !candidates.is_empty() {
                    let several = list(c, "caveats")
                        .iter()
                        .filter(|v| text(v, &["kind"]) == Some("several_renditions"))
                        .collect::<Vec<_>>();
                    if let [caveat] = several.as_slice()
                        && text(caveat, &["chosen"]) == Some(selected.label)
                        && list(caveat, "passed_over")
                            .iter()
                            .map(Value::as_str)
                            .eq(candidates.iter().map(|r| Some(r.label)))
                    {
                        finding("edition", Confirmed, "selected_from_several_renditions")
                    } else {
                        finding("edition", Insufficient, "several_renditions_not_accounted_for")
                    }
                } else {
                    finding("edition", Confirmed, "unique_live_edition")
                };
            }
        }
    }
    [effective, shown, choice]
}

fn unit(c: &Value, index: &Value, bytes: &[u8], report: &mut Report) -> Result<Option<Vec<u8>>, String> {
    let unknown = |report: &mut Report, verdict, reason| {
        for claim in ["article", "paragraph"] {
            report.checks.push(finding(claim, verdict, reason));
        }
        Ok(None)
    };
    let Some(article) = text(c, &["unit", "number"]) else {
        return unknown(report, Insufficient, "unit_without_number");
    };
    let paragraph = text(c, &["unit", "paragraph"]);
    let bwb = text(c, &["jurisdiction"]) == Some("nl") && text(c, &["register"]) == Some("bwb");
    let kind = if bwb { "artikel" } else { "article" };
    if text(c, &["unit", "kind"]) != Some(kind) {
        return unknown(report, Insufficient, "unsupported_unit_kind");
    }
    let span = c.get("span").ok_or("missing span")?;
    let (Some(start), Some(end)) = (number(span, "start"), number(span, "end")) else {
        return unknown(report, Insufficient, "invalid_span");
    };
    let mut exact = vec![];
    let mut listed = vec![];
    let is_named = |u: &Value| text(u, &["article"]) == Some(article) && text(u, &["paragraph"]) == paragraph;
    for u in index.get("units").and_then(Value::as_array).ok_or("missing units")? {
        let from = number(u, "start").ok_or("missing unit start")?;
        let to = number(u, "end").ok_or("missing unit end")?;
        if from >= to || to > bytes.len() {
            return Err("invalid index bounds".into());
        }
        if (from, to) == (start, end) {
            exact.push(u);
        }
        if is_named(u) {
            listed.push((from, to));
        }
    }
    if exact.len() > 1 || listed.len() > 1 {
        return unknown(report, Insufficient, "ambiguous_unit");
    }
    let Some(u) = exact.first() else {
        return match listed.first() {
            Some(&(a, b)) if b <= start || end <= a => unknown(report, Contradicted, "label_elsewhere"),
            Some(_) => unknown(report, Insufficient, "boundaries_differ"),
            None if index.get("complete") == Some(&Value::Bool(true)) || list(index, "absent").iter().any(is_named) => {
                unknown(report, Contradicted, "label_absent")
            }
            None => unknown(report, Insufficient, "label_not_listed"),
        };
    };
    let (a, p) = labels(
        (article, paragraph),
        (
            text(u, &["article"]).ok_or("unit without article")?,
            text(u, &["paragraph"]),
        ),
    );
    for (claim, same) in [("article", a), ("paragraph", p)] {
        report.checks.push(if same {
            finding(
                claim,
                Confirmed,
                if claim == "paragraph" && paragraph.is_none() {
                    "whole_article"
                } else {
                    "label_matches"
                },
            )
        } else {
            finding(claim, Contradicted, "label_differs")
        });
    }
    if !a || !p {
        return Ok(None);
    }
    let xml_current = if bwb {
        let Some(current) = bwb::matches_unit(bytes, start..end, article, paragraph) else {
            return Err("BWB index does not identify the XML unit".into());
        };
        current
    } else {
        true
    };
    // Legacy indexes cannot distinguish a current unit from one not yet in force.
    let states_status = matches!(
        text(index, &["format"]),
        Some("source-nl-bwb/index@4" | "source-nl-bwb/index@5" | "checkablelaw.source-index/0.3-trial")
    );
    report.checks.push(if !states_status {
        finding("unit_status", Insufficient, "index_does_not_establish_current_status")
    } else if xml_current && text(u, &["status"]) == Some("current") && u.get("repealed") == Some(&Value::Bool(false)) {
        finding("unit_status", Confirmed, "marked_current")
    } else {
        finding("unit_status", Insufficient, "current_status_not_established")
    });
    Ok((bwb && paragraph.is_none()).then(|| bytes[start..end].to_vec()))
}

struct Held(Vec<u8>);
impl Publisher for Held {
    fn document(&mut self, _: &str, _: &str) -> Result<Vec<u8>, String> {
        Ok(std::mem::take(&mut self.0))
    }
    fn manifest(&mut self, _: &str, _: &str) -> Result<Vec<u8>, String> {
        Err("no network".into())
    }
}

/// Compare a single citation with a local package. `pin` is the independently retained SHA-256 of source.json.
///
/// # Errors
/// Returns an error on malformed input, wrong pin or damaged package files.
pub fn compare(dir: &Path, pin: Option<&str>, citation: &[u8]) -> Result<Comparison, String> {
    let json = |b: &[u8]| parse(b).map_err(|e| e.why.to_string());
    let c = json(citation)?;
    let files = EMBEDDED_SCHEMAS
        .iter()
        .find(|(v, _)| *v == DRAFT)
        .ok_or("missing citation schema")?
        .1;
    let schemas = Schemas::load(files).map_err(|e| e.to_string())?;
    let errors = schemas
        .validate("citation.schema.json", &c)
        .map_err(|e| e.to_string())?;
    if !errors.is_empty() {
        return Err(errors.join("; "));
    }
    let raw = std::fs::read(dir.join("source.json")).map_err(|e| format!("source.json: {e}"))?;
    let fingerprint = Fingerprint::of(&raw).to_string();
    if pin.is_some_and(|p| p != fingerprint) {
        return Err("Source pin differs from source.json".into());
    }
    let m = json(&raw)?;
    if text(&m, &["contract"]) != Some("checkablelaw.source-manifest/0.1") {
        return Err("unsupported Source manifest".into());
    }
    let mut report = Report {
        source: Some(fingerprint),
        ..Report::default()
    };
    let mut works = list(&m, "works").iter().filter(|w| {
        text(w, &["work"]) == text(&c, &["regulation"])
            && text(&m, &["jurisdiction"]) == text(&c, &["jurisdiction"])
            && text(&m, &["register"])
                .is_some_and(|r| r.eq_ignore_ascii_case(text(&c, &["register"]).unwrap_or_default()))
    });
    let work = works.next();
    if works.next().is_some() {
        return Err("duplicate work".into());
    }
    let editions = work.map(|w| list(w, "editions")).unwrap_or_default();
    let mut named = editions
        .iter()
        .filter(|e| text(e, &["edition"]) == text(&c, &["rendition"]));
    let edition = named.next().filter(|_| named.next().is_none());
    let missing = if work.is_none() {
        "work_not_in_source"
    } else if edition.is_none() {
        "edition_not_listed_once"
    } else {
        "edition_not_held"
    };
    report.checks.extend(dates(&c, work, edition, missing));
    let Some(e) = edition.filter(|e| e.get("held") == Some(&Value::Bool(true)) && !e.has("withdrawn")) else {
        for claim in ["document", "passage"] {
            report.checks.push(Check {
                group: "integrity",
                claim,
                verdict: Insufficient,
                reason: missing,
            });
        }
        for claim in ["article", "paragraph"] {
            report.checks.push(finding(claim, Insufficient, missing));
        }
        return Ok(Comparison { report, passage: None });
    };
    let path = text(e, &["file", "path"]).ok_or("missing edition file")?;
    let bytes = file(dir, &m, path)?;
    if e.get("file").and_then(|f| number(f, "size")) != Some(bytes.len()) {
        return Err("edition size differs".into());
    }
    let mut passage = None;
    if let Some(w) = work
        && text(&m, &["register"]) == Some("BWB")
        && text(&m, &["jurisdiction"]) == Some("nl")
    {
        bwb::check(dir, &m, w, e, &c, &bytes, &mut report)?;
    }
    if Fingerprint::of(&bytes).to_string() != text(&c, &["fingerprint"]).unwrap_or_default() {
        let other = editions
            .iter()
            .filter_map(|item| text(item, &["file", "path"]))
            .any(|name| {
                list(&m, "files").iter().any(|f| {
                    text(f, &["path"]) == Some(name)
                        && text(f, &["sha256"]) == text(&c, &["fingerprint"]).and_then(|s| s.strip_prefix("sha256:"))
                })
            });
        report.checks.push(finding(
            "edition_file",
            if other { Contradicted } else { Insufficient },
            if other { "bytes_of_other_edition" } else { "other_bytes" },
        ));
        for claim in ["article", "paragraph"] {
            report
                .checks
                .push(finding(claim, Insufficient, "document_not_confirmed"));
        }
    } else if let Some(index) = text(e, &["index"]) {
        let idx = json(&file(dir, &m, index)?)?;
        if !matches!(
            text(&idx, &["format"]),
            Some(
                "checkablelaw.source-index/0.1"
                    | "checkablelaw.source-index/0.2-trial"
                    | "checkablelaw.source-index/0.3-trial"
                    | "source-nl-bwb/index@3"
                    | "source-nl-bwb/index@4"
                    | "source-nl-bwb/index@5"
            )
        ) {
            return Err("unsupported Source index".into());
        }
        if text(&idx, &["work"]) != text(&c, &["regulation"])
            || text(&idx, &["expression"]) != text(&c, &["rendition"])
            || text(&idx, &["file"]) != Path::new(path).file_name().and_then(|s| s.to_str())
        {
            return Err("index names another edition".into());
        }
        passage = unit(&c, &idx, &bytes, &mut report)?;
    } else {
        for claim in ["article", "paragraph"] {
            report.checks.push(finding(claim, Insufficient, "edition_not_indexed"));
        }
    }
    Vectors::new(&schemas, DRAFT, &[]).check_citation("citation", &c, &mut Held(bytes), &mut report);
    Ok(Comparison { report, passage })
}
