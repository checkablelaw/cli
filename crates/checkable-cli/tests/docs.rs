use std::collections::BTreeSet;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

fn check(args: &[&str], stdin: &str) -> (i32, String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_check"))
        .args(args)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    let output = child.wait_with_output().unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (output.status.code().unwrap(), text(output.stdout), text(output.stderr))
}

#[test]
fn only_an_omitted_topic_lists_the_guides() {
    for (arguments, refused) in [
        ("{}", false),
        (r#"{"topic":7}"#, true),
        (r#"{"topic":[]}"#, true),
        (r#"{"topic":null}"#, true),
    ] {
        let call = format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"read_docs","arguments":{arguments}}}}}"#
        );
        let (_, reply, _) = check(&["mcp"], &(call + "\n"));
        let reply = checkable_seal::parse(reply.as_bytes()).unwrap();
        assert_eq!(
            reply.at(&["result", "isError"]),
            Some(&checkable_seal::Value::Bool(refused)),
            "{arguments}"
        );
    }
}

#[test]
fn scoped_help_and_discovery_agree_on_build_options() {
    let (code, help, _) = check(&["source", "build", "--help"], "");
    assert_eq!(code, 0);
    assert!(help.contains("--package") && !help.contains("--from"));
    let (_, tree, _) = check(&["--supports", "--json"], "");
    let mut node = checkable_seal::parse(tree.as_bytes()).unwrap();
    for name in ["source", "build"] {
        node = node
            .get("commands")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v.get("name").unwrap().as_str() == Some(name))
            .unwrap()
            .clone();
    }
    let (_, scoped, _) = check(&["source", "build", "--help", "--json"], "");
    let scoped = checkable_seal::parse(scoped.as_bytes()).unwrap();
    assert_eq!(node.get("options"), scoped.get("options"));
    assert_eq!(scoped.get("text").unwrap().as_str(), Some(help.as_str()));
    let (code, _, err) = check(&["source", "biuld"], "");
    assert_eq!(code, 2);
    assert!(err.contains("'build'"));
}

/// Every guide in the folder is on offer, whole, and says which commit it comes from, over MCP too.
#[test]
fn docs_gives_every_guide_whole_with_its_commit() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("guides");
    let commit = std::fs::read_to_string(folder.join("COMMIT")).unwrap();
    let commit = commit.trim_end();
    let (code, list, _) = check(&["docs"], "");
    assert_eq!(code, 0);
    assert!(list.contains(commit), "{list}");
    let offered: BTreeSet<String> = list
        .lines()
        .take_while(|line| !line.is_empty())
        .map(|line| line.split(' ').next().unwrap().to_string())
        .collect();
    let held: BTreeSet<String> = std::fs::read_dir(&folder)
        .unwrap()
        .filter_map(|entry| Some(entry.unwrap().file_name().to_str()?.strip_suffix(".md")?.to_string()))
        .collect();
    assert_eq!(offered, held);

    for topic in &held {
        let (code, said, _) = check(&["docs", topic], "");
        assert_eq!(code, 0);
        let (from, guide) = said.split_once("\n\n").unwrap();
        assert!(from.contains(commit) && from.contains("CC BY 4.0"), "{from}");
        assert_eq!(
            guide,
            std::fs::read_to_string(folder.join(format!("{topic}.md"))).unwrap()
        );

        let call = format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"read_docs","arguments":{{"topic":"{topic}"}}}}}}"#
        );
        let (_, reply, _) = check(&["mcp"], &(call + "\n"));
        let reply = checkable_seal::parse(reply.as_bytes()).unwrap();
        assert_eq!(
            reply
                .get("result")
                .unwrap()
                .get("structuredContent")
                .unwrap()
                .get("text")
                .unwrap()
                .as_str(),
            Some(said.as_str())
        );
    }
}

#[test]
fn diagnostic_links_open_the_same_section_in_cli_and_mcp() {
    for (link, heading) in [
        (
            "building-a-source#recovering-from-a-failed-installation",
            "### Recovering from a failed installation",
        ),
        (
            "checking-a-citation#fetching-the-publishers-file",
            "### Fetching the publisher's file",
        ),
    ] {
        let (code, guide, _) = check(&["docs", link], "");
        assert_eq!(code, 0);
        assert!(guide.starts_with(heading));
        assert!(!guide.contains("## Introduction") && !guide.contains("## Starting from the template"));
        let call = format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{{"name":"read_docs","arguments":{{"topic":"{link}"}}}}}}"#
        );
        let (_, reply, _) = check(&["mcp"], &(call + "\n"));
        assert_eq!(
            checkable_seal::parse(reply.as_bytes())
                .unwrap()
                .at(&["result", "structuredContent", "text"])
                .unwrap()
                .as_str(),
            Some(guide.as_str())
        );
    }
    let (_, example, _) = check(&["docs", "benchmark#running-it"], "");
    assert!(example.contains("cmp out/result.json base/synthetic.json"));
    assert!(!example.contains("## Reading the result"));
    assert_eq!(check(&["docs", "building-a-source#missing"], "").0, 2);
}

/// The bundled guides are the files of checkablelaw/docs at the commit they name. CI fetches that commit from GitHub,
/// so a commit that was never pushed there fails before this test runs.
#[test]
fn the_guides_are_those_of_the_docs_commit_they_name() {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("guides");
    let docs = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs");
    let head = Command::new("git")
        .arg("-C")
        .arg(&docs)
        .args(["rev-parse", "HEAD"])
        .env_remove("GIT_DIR")
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8(head.stdout).unwrap(),
        std::fs::read_to_string(folder.join("COMMIT")).unwrap(),
        "check out checkablelaw/docs beside this repository, at the commit in guides/COMMIT"
    );
    let mut compared = 0;
    for entry in std::fs::read_dir(&folder).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if name == "COMMIT" {
            continue;
        }
        let theirs = docs.join(if name == "NOTICE.md" { "NOTICE" } else { &name });
        assert_eq!(
            std::fs::read(folder.join(&name)).unwrap(),
            std::fs::read(&theirs).unwrap_or_default(),
            "{name} differs from {}",
            theirs.display()
        );
        compared += 1;
    }
    assert_eq!(compared, 19);
}

#[test]
fn docs_names_the_guides_for_a_topic_it_lacks() {
    let (code, said, why) = check(&["docs", "tax"], "");
    assert_eq!((code, said.as_str()), (2, ""));
    assert!(why.contains("no guide 'tax'") && why.contains("first-check"), "{why}");
}
