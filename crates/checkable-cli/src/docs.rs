use crate::mcp::{Tool, object};
use crate::output::{Outcome, Usage};
use checkable_seal::{Value, parse};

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
    let guide = GUIDES.iter().find(|(name, _)| *name == topic).ok_or_else(|| {
        let names: Vec<&str> = GUIDES.iter().map(|(name, _)| *name).collect();
        Usage(format!("no guide '{topic}'; there are {}", names.join(", ")))
    })?;
    Ok(format!("<!-- {topic}.md. {} -->\n\n{}", source(), guide.1))
}

pub fn run(words: &[&str]) -> Result<Outcome, Usage> {
    match words {
        [] => read(None),
        [topic] => read(Some(topic)),
        _ => Err(Usage("check docs takes one topic, or none for the list".into())),
    }
    .map(|text| Outcome::text(&text))
}

pub fn tool() -> Tool<'static> {
    Tool {
        name: "read_docs",
        description: "Gives a guide of Checkable Law as Markdown, from this program and without the network. Without a topic it lists the guides.",
        input_schema: parse(br#"{"type":"object","properties":{"topic":{"type":"string"}}}"#)
            .expect("a tool's schema is JSON"),
        sends: false,
        run: Box::new(|arguments| {
            read(arguments.get("topic").and_then(Value::as_str))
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
