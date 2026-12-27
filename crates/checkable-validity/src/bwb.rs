use super::*;
use roxmltree::{Document, Node};
use sha2::{Digest, Sha512};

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
    if c.has("publisher_hash")
        && (text(c, &["publisher_hash", "algorithm"]) != Some("sha512")
            || text(c, &["publisher_hash", "value"]) != stated)
    {
        report
            .checks
            .push(finding("publisher_hash", Contradicted, "publisher_hash_differs"));
    }
    if text(c, &["publisher_url"]) != Some(&url) {
        report
            .checks
            .push(finding("publisher_url", Contradicted, "not_the_edition_url"));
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
