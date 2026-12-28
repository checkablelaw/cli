use super::*;
use roxmltree::{Document, Node};
use sha2::{Digest, Sha512};

/// Amsterdam calendar day for a BWB generation timestamp with an explicit numeric offset.
/// Uses the lookup contract's EU rule, not historical civil time before 1996.
/// Returns `None` for invalid input or a result outside four calendar digits.
pub fn amsterdam_day(stamp: &str) -> Option<String> {
    use jiff::{Timestamp, tz::TimeZoneDatabase};
    if !(25..=35).contains(&stamp.len()) || !stamp.is_ascii() {
        return None;
    }
    // Jiff also accepts reduced precision, leap seconds and optional annotations.
    let (local, offset) = stamp.split_at(stamp.len() - 6);
    let fraction = &local[19..];
    if !local.as_bytes()[0].is_ascii_digit()
        || &local[10..11] != "T"
        || &local[13..14] != ":"
        || &local[16..17] != ":"
        || &local[17..19] >= "60"
        || !(fraction.is_empty()
            || fraction
                .strip_prefix('.')
                .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())))
        || !offset.starts_with(['+', '-'])
        || &offset[3..4] != ":"
        || &offset[1..3] >= "24"
    {
        return None;
    }
    // Gregorian weekdays repeat every 400 years. For early stamps and Jiff's
    // upper boundary, use an equivalent year under the recurring EU rule.
    let year = stamp[..4].parse::<i16>().ok()?;
    let shift = match year {
        1996..=9998 => 0,
        _ => 2400 + year % 400 - year,
    };
    let shifted;
    let input = if shift == 0 {
        stamp
    } else {
        shifted = format!("{}{}", year + shift, &stamp[4..]);
        &shifted
    };
    let instant = input.parse::<Timestamp>().ok()?;
    let zone = TimeZoneDatabase::bundled().get("Europe/Amsterdam").ok()?;
    let day = instant.to_zoned_datetime(zone).date();
    let original = day.year() - shift;
    (0..=9999)
        .contains(&original)
        .then(|| format!("{original:04}-{:02}-{:02}", day.month(), day.day()))
}

#[test]
fn amsterdam_midnight_depends_on_the_season_and_the_instant() {
    for (stamp, expected) in [
        ("0000-02-29T12:00:00+00:00", "0000-02-29"),
        ("0000-12-31T23:59:59+00:00", "0001-01-01"),
        ("0001-01-01T00:00:00+12:00", "0000-12-31"),
        ("1900-01-01T23:50:00+00:00", "1900-01-02"),
        ("1930-07-01T22:50:00+00:00", "1930-07-02"),
        ("1995-09-25T22:30:00+00:00", "1995-09-26"),
        ("9999-12-31T12:00:00+01:00", "9999-12-31"),
        ("2026-12-25T22:59:59.999999999+00:00", "2026-12-25"),
        ("2026-12-25T23:00:00+00:00", "2026-12-26"),
        ("2026-12-26T00:00:00+01:00", "2026-12-26"),
        ("2026-07-25T21:59:59+00:00", "2026-07-25"),
        ("2026-07-25T22:00:00.1+00:00", "2026-07-26"),
        ("2026-07-25T18:00:00.1-04:00", "2026-07-26"),
        ("2026-07-26T00:30:00+03:00", "2026-07-25"),
    ] {
        assert_eq!(amsterdam_day(stamp).as_deref(), Some(expected), "{stamp}");
    }
    for stamp in [
        "0000-01-01T00:00:00+12:00",
        "9999-12-31T23:59:59+00:00",
        "2026-02-29T12:00:00+01:00",
        "2026-12-25T23:59:60+00:00",
        "2026-12-25T23:59:59.1234567890+00:00",
        "2026-12-25T23:59:59Z",
        "2026-12-25T23:59:59+24:00",
    ] {
        assert_eq!(amsterdam_day(stamp), None, "{stamp}");
    }
}

pub(super) fn windows(work: &Value, citation: &Value, edition_confirmed: bool, made: Option<&str>) -> Check {
    use WindowWarning::*;
    let claim = "windows_as_stated_now";
    if !edition_confirmed {
        return finding(claim, Insufficient, "edition_not_confirmed");
    }
    let read = text(work, &["publisher_manifest", "retrieved"]).filter(|day| {
        made.is_some_and(|date| date <= *day)
            && day.len() == 10
            && day.parse::<jiff::civil::Date>().is_ok_and(|d| d.to_string() == *day)
    });
    let carried: Vec<_> = list(citation, "caveats")
        .iter()
        .filter(|v| text(v, &["kind"]) == Some(claim))
        .map(|v| text(v, &["manifest_read_on"]))
        .collect();
    match check_windows(text(citation, &["as_known_on"]), read, &carried) {
        Matched => finding(claim, Confirmed, "manifest_read_day_matches"),
        NotRequired => finding(claim, Confirmed, "warning_not_required"),
        UnknownReadDay => finding(claim, Insufficient, "manifest_read_day_unknown"),
        Missing => finding(claim, Contradicted, "warning_missing"),
        WrongDay => finding(claim, Contradicted, "manifest_read_day_differs"),
        Duplicate => finding(claim, Contradicted, "duplicate_warning"),
    }
}

fn child<'a>(node: Node<'a, '_>, tag: &str) -> Option<Node<'a, 'a>> {
    let mut nodes = node.children().filter(|n| n.has_tag_name(tag));
    nodes.next().filter(|_| nodes.next().is_none())
}

pub(super) fn matches_unit(
    bytes: &[u8],
    range: std::ops::Range<usize>,
    article: &str,
    paragraph: Option<&str>,
) -> Option<bool> {
    let doc = Document::parse(std::str::from_utf8(bytes).ok()?).ok()?;
    let node = doc.descendants().find(|n| n.is_element() && n.range() == range)?;
    let parent = if let Some(p) = paragraph {
        if !node.has_tag_name("lid") || child(node, "lidnr")?.text()?.trim() != p {
            return None;
        }
        node.parent_element()?
    } else {
        node
    };
    if !parent.has_tag_name("artikel") || child(child(parent, "kop")?, "nr")?.text()?.trim() != article {
        return None;
    }
    Some(parent.attribute("status") == Some("goed") && node.attribute("status").is_none_or(|s| s == "goed"))
}

pub(super) fn check(
    dir: &Path,
    m: &Value,
    w: &Value,
    e: &Value,
    c: &Value,
    bytes: &[u8],
    report: &mut Report,
) -> Result<(), String> {
    let id = text(w, &["work"]).ok_or("missing BWB work")?;
    let label = text(e, &["edition"]).ok_or("missing BWB edition")?;
    let name = format!("{id}_{label}.xml");
    let url = format!("https://repository.officiele-overheidspublicaties.nl/bwb/{id}/{label}/xml/{name}");
    let stated = text(e, &["file", "publisher_sha512"]);
    if let Some(path) = text(w, &["publisher_manifest", "path"])
        .filter(|path| list(m, "files").iter().any(|f| text(f, &["path"]) == Some(path)))
    {
        let xml = file(dir, m, path)?;
        let doc = Document::parse(std::str::from_utf8(&xml).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        let root = doc.root_element();
        let mut entries = root
            .children()
            .filter(|n| n.has_tag_name("expression") && n.attribute("label") == Some(label));
        let entry = entries
            .next()
            .filter(|_| entries.next().is_none())
            .ok_or("missing or ambiguous BWB expression")?;
        let mut files = entry
            .children()
            .filter(|n| n.has_tag_name("manifestation") && n.attribute("label") == Some("xml"));
        let xml = files
            .next()
            .filter(|_| files.next().is_none())
            .ok_or("ambiguous BWB XML file")?;
        let item = child(xml, "item").ok_or("ambiguous BWB item")?;
        let digest = child(xml, "metadata")
            .and_then(|v| child(v, "hashcode"))
            .and_then(|v| v.text());
        if root.attribute("label") != Some(id)
            || item.attribute("label") != Some(&name)
            || item.attribute("_deleted").is_some_and(|s| s != "false")
            || digest != stated
        {
            return Err("Source file differs from the BWB manifest".into());
        }
        let metadata = child(entry, "metadata").ok_or("missing BWB metadata")?;
        for (window, bound, tag) in [
            ("in_force", "from", "datum_inwerkingtreding"),
            ("in_force", "until", "einddatum"),
            ("shown", "from", "zichtdatum_start"),
            ("shown", "until", "zichtdatum_eind"),
        ] {
            if e.get(window).is_some_and(|v| matches!(v, Value::Object(_)))
                && child(metadata, tag).and_then(|n| n.text())
                    != Some(text(e, &[window, bound]).unwrap_or("9999-12-31"))
            {
                return Err(format!("Source differs from BWB {tag}"));
            }
        }
    } else if text(e, &["file", "path"]).and_then(|s| s.rsplit('/').next()) != Some(&name) {
        return Err("wrong BWB edition filename".into());
    }
    if stated.is_some_and(|hash| format!("{:x}", Sha512::digest(bytes)) != hash) {
        return Err("BWB file differs from its SHA-512".into());
    }
    if let Some(address) = text(c, &["publisher_url"]) {
        report.checks.push(if address == url {
            finding("publisher_url", Confirmed, "matches_bwb_edition_address")
        } else {
            finding("publisher_url", Contradicted, "not_the_edition_url")
        });
    }
    for (kind, expected) in [
        (
            "retroactive",
            text(e, &["in_force", "from"]) < text(e, &["shown", "from"]),
        ),
        (
            "knowledge_revised",
            c.has("as_of") && text(e, &["shown", "until"]).is_some_and(|s| s != "9999-12-31"),
        ),
        (
            "not_authentic",
            text(e, &["publication_status"]) == Some("consolidation"),
        ),
    ] {
        let mut carried = list(c, "caveats").iter().filter(|v| text(v, &["kind"]) == Some(kind));
        let first = carried.next();
        if first.is_some() != expected
            || carried.next().is_some()
            || first.is_some_and(|v| match kind {
                "retroactive" => {
                    text(v, &["in_force_from"]) != text(e, &["in_force", "from"])
                        || text(v, &["shown_from"]) != text(e, &["shown", "from"])
                }
                "knowledge_revised" => text(v, &["shown_until"]) != text(e, &["shown", "until"]),
                _ => !list(v, "authentic_in").iter().map(Value::as_str).eq([
                    Some("Staatsblad"),
                    Some("Staatscourant"),
                    Some("Tractatenblad"),
                ]),
            })
        {
            report
                .checks
                .push(finding(kind, Contradicted, "caveat_differs_from_edition"));
        }
    }
    Ok(())
}
