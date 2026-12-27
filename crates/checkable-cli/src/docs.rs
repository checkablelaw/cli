use crate::mcp::{Tool, object};
use crate::output::{Outcome, Usage};
use crate::terminal::Screen;
use checkable_seal::{Value, parse};
use pulldown_cmark::{CodeBlockKind, Event, Options, Parser, Tag, TagEnd};
use std::fmt::Write;

/// The guides of checkablelaw/docs at one commit, shared by the CLI and MCP.
macro_rules! guides {
    ($($topic:literal),* $(,)?) => {
        [$(($topic, include_str!(concat!("../guides/", $topic, ".md")))),*]
    };
}

const GUIDES: [(&str, &str); 19] = guides![
    "introduction",
    "installation",
    "first-check",
    "citations-and-dates",
    "fingerprints",
    "what-a-check-proves",
    "sources",
    "findings",
    "checking-a-citation",
    "checking-a-register",
    "checking-a-seal",
    "output",
    "github-actions",
    "benchmark",
    "building-a-source",
    "vcrs-php",
    "seal-php",
    // Who made the guides, and whose works they use.
    "CONTRIBUTORS",
    "NOTICE",
];
const COMMIT: &str = include_str!("../guides/COMMIT");

pub fn topic(anchor: &str) -> &'static str {
    match anchor {
        "fetching-the-publishers-file" => "checking-a-citation",
        _ => "building-a-source",
    }
}

pub fn guide(anchor: &str) -> Value {
    object(vec![
        ("topic", Value::str(topic(anchor))),
        ("anchor", Value::str(anchor)),
        ("revision", Value::str(COMMIT.trim())),
    ])
}

fn source() -> String {
    format!(
        "Checkable Law documentation, The Checkable Law contributors, CC BY 4.0 (https://creativecommons.org/licenses/by/4.0/); \
         the code blocks marked sh, php, python or yaml are under Apache 2.0. From \
         https://github.com/checkablelaw/docs at commit {}, shipped with check {}",
        COMMIT.trim_end(),
        env!("CARGO_PKG_VERSION")
    )
}

fn title(guide: &str) -> &str {
    let first = guide.lines().next().unwrap_or_default();
    first.trim_start_matches("# ")
}

/// A guide with a first line that says where it comes from, or the list of guides.
fn read(topic: Option<&str>) -> Result<String, Usage> {
    let Some(topic) = topic else {
        let width = GUIDES.iter().map(|(name, _)| name.len()).max().unwrap_or_default();
        let list = GUIDES.iter().fold(String::new(), |all, (name, guide)| {
            all + &format!("{name:width$}  {}\n", title(guide))
        });
        return Ok(format!("{list}\n{}\n", source()));
    };
    let (name, section) = topic
        .split_once('#')
        .map_or((topic, None), |(name, anchor)| (name, Some(anchor)));
    let (_, guide) = GUIDES.iter().find(|(key, _)| *key == name).ok_or_else(|| {
        let names: Vec<&str> = GUIDES.iter().map(|(name, _)| *name).collect();
        Usage(format!("no guide '{topic}'; there are {}", names.join(", ")))
    })?;
    let Some(anchor) = section else {
        return Ok(format!("<!-- {name}.md. {} -->\n\n{guide}", source()));
    };
    // Use the guide's own table of contents, including its spelling of punctuation in anchors.
    let suffix = format!("](#{anchor})");
    let heading = guide
        .lines()
        .find_map(|line| line.trim().strip_prefix("- [")?.strip_suffix(&suffix));
    let mut level = None;
    let mut excerpt = String::new();
    let mut in_example = false;
    for line in guide.lines() {
        if line.trim_start().starts_with("```") {
            in_example = !in_example;
        } else if !in_example
            && let Some((marks, title)) = line.split_once(' ')
            && marks.starts_with("##")
            && marks.bytes().all(|c| c == b'#')
        {
            if level.is_some_and(|n| marks.len() <= n) {
                break;
            }
            if heading == Some(title) {
                level = Some(marks.len());
            }
        }
        if level.is_some() {
            excerpt.push_str(line);
            excerpt.push('\n');
        }
    }
    if excerpt.is_empty() {
        return Err(Usage(format!(
            "no section '{anchor}' in {name}; run check docs {name} for the contents"
        )));
    }
    Ok(format!(
        "{}\n\n<!-- {name}.md#{anchor}. {} -->\n",
        excerpt.trim_end(),
        source()
    ))
}

pub fn run(words: &[&str], args: &crate::Args) -> Result<Outcome, Usage> {
    let topic = match words {
        [] => None,
        [topic] => Some(*topic),
        _ => return Err(Usage("check docs takes one topic, or none for the list".into())),
    };
    let text = read(topic)?;
    let Some(screen) = Screen::detect(args) else {
        return Ok(Outcome::Text(text));
    };
    let mut out = String::new();
    if let Some(topic) = topic {
        out = render(&screen, topic.split('#').next().unwrap_or_default(), &text);
    } else {
        let _ = writeln!(out, "{}\n", screen.style("1", "Offline guides"));
        for (name, guide) in GUIDES {
            let command = format!("check docs {name}");
            let _ = writeln!(out, "{}", screen.style("36", &command));
            let _ = writeln!(out, "{}", screen.wrap("  ", title(guide)));
        }
    }
    let credit = "The Checkable Law contributors · CC BY 4.0 · Executable examples: Apache 2.0";
    let _ = writeln!(out, "\n{}", screen.style("2", &screen.wrap("", credit)));
    let _ = writeln!(out, "Docs {:.7} · check docs NOTICE", COMMIT.trim());
    Ok(Outcome::Text(out))
}

fn render(screen: &Screen, topic: &str, markdown: &str) -> String {
    let mut out = String::new();
    let mut line = String::new();
    let mut links = Vec::new();
    let mut lists = Vec::new();
    let mut headers = Vec::new();
    let mut cells = Vec::new();
    let mut code = false;
    let flush = |out: &mut String, line: &mut String, links: &mut Vec<String>, indent: &str| {
        if !line.is_empty() {
            let _ = writeln!(out, "{}", screen.wrap(indent, line));
            line.clear();
        }
        for link in links.drain(..) {
            let _ = writeln!(out, "{indent}{}", screen.style("36", &link));
        }
    };
    let options = Options::ENABLE_TABLES | Options::ENABLE_GFM;
    for event in Parser::new_ext(markdown, options) {
        match event {
            Event::Start(Tag::CodeBlock(kind)) => {
                code = true;
                if let CodeBlockKind::Fenced(language) = kind
                    && !language.is_empty()
                {
                    let label = if &*language == "sh" {
                        "Shell commands"
                    } else {
                        &language
                    };
                    let _ = writeln!(out, "{}", screen.style("2", label));
                }
            }
            Event::Text(text) if code => out.push_str(&screen.style("36", &text)),
            Event::End(TagEnd::CodeBlock) => {
                code = false;
                out.push('\n');
            }
            Event::Text(text) => line.push_str(&text),
            Event::Code(text) if screen.color => {
                let _ = write!(line, "\x1b[36m{text}\x1b[39m");
            }
            Event::Code(text) => line.push_str(&text),
            Event::SoftBreak | Event::HardBreak => line.push(' '),
            Event::Start(Tag::Strong | Tag::Emphasis) if screen.color => line.push_str("\x1b[1m"),
            Event::End(TagEnd::Strong | TagEnd::Emphasis) if screen.color => line.push_str("\x1b[0m"),
            Event::Start(Tag::Link { dest_url, .. }) => {
                let (path, section) = dest_url.split_once('#').unwrap_or((&dest_url, ""));
                let target = if path.is_empty() {
                    Some(topic)
                } else {
                    path.strip_suffix(".md")
                };
                let link = if let Some(name) = target.filter(|name| GUIDES.iter().any(|(n, _)| n == name)) {
                    if section.is_empty() {
                        format!("check docs {name}")
                    } else {
                        format!("check docs {name}#{section}")
                    }
                } else {
                    dest_url.to_string()
                };
                if !links.contains(&link) {
                    links.push(link);
                }
            }
            Event::End(TagEnd::Heading(_)) => {
                let _ = writeln!(out, "{}\n", screen.style("1;36", &screen.wrap("", &line)));
                line.clear();
            }
            Event::Start(Tag::BlockQuote(Some(kind))) => {
                let _ = writeln!(out, "{}", screen.style("1;33", &format!("{kind:?}")));
            }
            Event::Start(Tag::List(start)) => {
                flush(&mut out, &mut line, &mut links, "");
                lists.push(start);
            }
            Event::Start(Tag::Item) => match lists.last_mut() {
                Some(Some(n)) => {
                    let _ = write!(line, "{n}. ");
                    *n += 1;
                }
                _ => line.push_str("• "),
            },
            Event::End(TagEnd::Item) => flush(&mut out, &mut line, &mut links, ""),
            Event::End(TagEnd::List(_)) => {
                lists.pop();
                out.push('\n');
            }
            Event::End(TagEnd::Paragraph) => {
                flush(&mut out, &mut line, &mut links, "");
                out.push('\n');
            }
            Event::End(TagEnd::TableCell) => cells.push(std::mem::take(&mut line)),
            Event::End(TagEnd::TableHead) => {
                headers = std::mem::take(&mut cells);
                if headers.len() == 2 {
                    let _ = writeln!(out, "{}\n", screen.style("2", &screen.wrap("", &headers.join(" → "))));
                }
            }
            Event::End(TagEnd::TableRow) => {
                for (index, cell) in cells.drain(..).enumerate() {
                    if index == 0 {
                        let value = if headers.len() > 2 && !headers[0].is_empty() {
                            format!("{}: {cell}", headers[0])
                        } else {
                            cell
                        };
                        let _ = writeln!(out, "{}", screen.style("1", &screen.wrap("", &value)));
                    } else {
                        let value = if headers.len() > 2 {
                            format!("{}: {cell}", headers[index])
                        } else {
                            cell
                        };
                        let _ = writeln!(out, "{}", screen.wrap("  ", &value));
                    }
                }
                flush(&mut out, &mut line, &mut links, "  ");
                out.push('\n');
            }
            _ => (),
        }
    }
    out.trim_end().to_owned() + "\n"
}

pub fn tool() -> Tool<'static> {
    Tool {
        name: "read_docs",
        description: "Read a bundled guide or section offline as Markdown. Use topic or topic#section. Omit the topic to list guides.",
        input_schema: parse(br#"{"type":"object","properties":{"topic":{"type":"string"}}}"#)
            .expect("a tool's schema is JSON"),
        sends: false,
        run: Box::new(|arguments| {
            let topic = match arguments.get("topic") {
                None => None,
                Some(Value::String(name)) => Some(name.as_str()),
                Some(_) => {
                    return Err(object(vec![
                        ("outcome", Value::str("refused")),
                        ("error", Value::str("invalid_topic")),
                        (
                            "message",
                            Value::str("Pass a topic as a string or omit it to list the guides."),
                        ),
                    ]));
                }
            };
            read(topic)
                .map(|text| object(vec![("text", Value::String(text))]))
                .map_err(|Usage(problem)| {
                    object(vec![
                        ("outcome", Value::str("refused")),
                        ("error", Value::str("unknown_topic")),
                        ("message", Value::String(problem)),
                    ])
                })
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrow_guides_keep_examples_and_offline_destinations_copyable() {
        let screen = Screen {
            width: 32,
            color: false,
        };
        for (topic, guide) in GUIDES {
            let shown = render(&screen, topic, guide);
            assert!(!shown.contains('\x1b'));
            for line in shown.lines() {
                if let Some(target) = line.trim().strip_prefix("check docs ") {
                    read(Some(target)).unwrap();
                }
            }
            for block in guide.split("```sh\n").skip(1) {
                let (commands, _) = block.split_once("```").unwrap();
                let commands = textwrap::dedent(commands);
                assert!(shown.contains(commands.trim_end()), "{topic}: {commands}");
            }
        }
        let recovery = read(Some("building-a-source#recovering-from-a-failed-installation")).unwrap();
        let shown = render(&screen, "building-a-source", &recovery);
        assert!(shown.contains("check docs building-a-source#installing-the-core\n"));
        assert!(!shown.contains("<!--") && !shown.contains("|---"));
    }
}
