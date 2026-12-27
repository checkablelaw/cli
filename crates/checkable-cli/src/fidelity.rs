use checkable_vlrs::{Check, Verdict::*};
use roxmltree::{Document, Node};

fn elements<'a, 'input>(node: Node<'a, 'input>) -> Option<Vec<Node<'a, 'input>>> {
    let mut nodes = Vec::new();
    for child in node.children() {
        if child.is_element() && child.tag_name().namespace().is_none() {
            nodes.push(child);
        } else if !child.is_text() || !child.text()?.trim().is_empty() {
            return None;
        }
    }
    if nodes.last().is_some_and(|n| n.has_tag_name("meta-data")) {
        nodes.pop();
    }
    Some(nodes)
}

fn plain<'a>(node: Node<'a, '_>, tag: &str) -> Option<&'a str> {
    let mut children = node.children();
    let text = children.next()?;
    if !node.has_tag_name(tag) || !text.is_text() || children.next().is_some() {
        return None;
    }
    text.text().map(str::trim).filter(|s| !s.is_empty())
}

fn paragraphs(xml: &[u8]) -> Option<Vec<String>> {
    let doc = Document::parse(std::str::from_utf8(xml).ok()?).ok()?;
    let root = doc.root_element();
    let parts = elements(root)?;
    let (heading, lids) = parts.split_first()?;
    if !root.has_tag_name("artikel") || !heading.has_tag_name("kop") || lids.is_empty() {
        return None;
    }
    let header = elements(*heading)?;
    let [label, nr] = header.as_slice() else { return None };
    if plain(*label, "label")? != "Artikel" {
        return None;
    }
    plain(*nr, "nr")?;
    let mut lines = vec![];
    for lid in lids {
        let children = elements(*lid)?;
        let [nr, al] = children.as_slice() else { return None };
        let number = plain(*nr, "lidnr")?;
        if !lid.has_tag_name("lid") || number != (lines.len() + 1).to_string() {
            return None;
        }
        lines.push(format!("{number}. {}", plain(*al, "al")?));
    }
    Some(lines)
}

pub fn compare(xml: Option<&[u8]>, rendered: &str) -> Check {
    let finding = |verdict, reason| Check {
        group: "fidelity",
        claim: "bwb-lids-v1",
        verdict,
        reason,
    };
    let Some(xml) = xml else {
        return finding(Insufficient, "no_unique_whole_bwb_article");
    };
    let Some(expected) = paragraphs(xml) else {
        return finding(Insufficient, "unsupported_xml_structure");
    };
    let lines: Vec<_> = rendered.lines().filter(|s| !s.trim().is_empty()).collect();
    if expected
        .iter()
        .flat_map(|line| line.split_ascii_whitespace())
        .eq(rendered.split_ascii_whitespace())
        && expected.len() != lines.len()
    {
        return finding(Insufficient, "unclear_paragraph_boundaries");
    }
    if lines.iter().any(|line| {
        let mut words = line.split_ascii_whitespace();
        words
            .next()
            .and_then(|s| s.strip_suffix('.'))
            .is_none_or(|s| s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()))
            || words.next().is_none()
            || line.contains(['<', '>', '*', '`', '[', ']'])
    }) {
        return finding(Insufficient, "unsupported_text_or_unclear_boundaries");
    }
    if expected.len() != lines.len() {
        return finding(Contradicted, "paragraph_count_differs");
    }
    if expected
        .iter()
        .zip(lines)
        .any(|(a, b)| a.split_ascii_whitespace().ne(b.split_ascii_whitespace()))
    {
        return finding(Contradicted, "number_or_text_differs");
    }
    finding(Confirmed, "numbered_paragraphs_match")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_layout_may_change() {
        let xml = "<artikel><kop><label>Artikel</label><nr>4</nr></kop><lid><lidnr>1</lidnr><al>Niet verder dan 10 m, tenzij anders vermeld.</al></lid><lid><lidnr>2</lidnr><al>Stop.</al></lid></artikel>";
        let text = "1. Niet verder dan 10 m, tenzij anders vermeld.\n\n2. Stop.";
        let verdict = |s: &str| compare(Some(xml.as_bytes()), s).verdict;
        assert_eq!(verdict(text), Confirmed);
        assert_eq!(verdict(&text.replace(' ', "\t  ").replace("\n\n", "\r\n")), Confirmed);
        for (a, b) in [
            ("Niet ", ""),
            ("10", "100"),
            (", tenzij anders vermeld", ""),
            ("2. Stop.", ""),
        ] {
            assert_eq!(verdict(&text.replace(a, b)), Contradicted);
        }
        assert_eq!(verdict(&text.replace("2. ", "")), Insufficient);
        assert_eq!(verdict(&text.replace("\n\n", " ")), Insufficient);
        assert_eq!(compare(None, text).verdict, Insufficient);
        for markup in ["<i>Niet</i>", "Niet</al><al>meer", "Niet<!-- split -->meer"] {
            assert_eq!(
                compare(Some(xml.replace("Niet", markup).as_bytes()), text).verdict,
                Insufficient
            );
        }
    }
}
