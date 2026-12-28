use checkable_seal::Fingerprint;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const ROWS: &str = "sha256:3a6eb0790f39ac87c94f3856b2dd2c5d110e6811602261a9a923d3bb23adc8b7";
const ROWS_CHANGED: &str = "sha256:0e87632cd46bd4907c516317eb6d81fe0f921a23c7643018f21292894b470681";

const MANIFEST: &str = r#"{
 "id": "xx-2026-12-01",
 "folder": "runs/xx",
 "as_of": "2026-12-01",
 "as_known_on": ["2026-12-01"],
 "dates_stated_in": "results/rows.jsonl",
 "standard": null,
 "upstream": [
  {"repository": "https://github.com/examplia/law", "commit": "0123456789abcdef0123456789abcdef01234567", "stated_in": "SOURCE.md"}
 ],
 "licence": "LICENSE.md",
 "report": "REPORT.md",
 "replay": {
  "summary": null,
  "full": {"possible": false, "missing": [{"what": "the register's answers", "sha256": null}]},
  "readings": []
 },
 "files": {
  "LICENSE.md": "sha256:fcfb4896e3778b786f8b40630224460ec5b576223b014bd4f13bc22a01b5d024",
  "REPORT.md": "sha256:331d26d6d8f862e46ba900811be8a7a1e4dbaa229b14c99becfd5e5151490d95",
  "SOURCE.md": "sha256:b8bb034f9b63bd0254fbc7c157cae746c75853f4643d6cea844dc48ddb57f522",
  "results/rows.jsonl": "sha256:3a6eb0790f39ac87c94f3856b2dd2c5d110e6811602261a9a923d3bb23adc8b7"
 }
}
"#;

fn check(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_check"))
        .args(args)
        .output()
        .expect("the binary runs")
}

fn said(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("checkable-cli-{}-run-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A made-up run in `dir`, with the manifest given.
fn run_in(dir: &Path, manifest: &str) {
    std::fs::create_dir_all(dir.join("results")).unwrap();
    for (name, text) in [
        ("LICENSE.md", "licence\n"),
        ("REPORT.md", "report\n"),
        ("SOURCE.md", "source\n"),
        ("results/rows.jsonl", "data"),
    ] {
        std::fs::write(dir.join(name), text).unwrap();
    }
    std::fs::write(dir.join("run.json"), manifest).unwrap();
}

fn revision(manifest: &str) -> String {
    Fingerprint::of(manifest.as_bytes()).hex()
}

fn code(dir: &Path, published: Option<&Path>) -> (Option<i32>, String) {
    let mut args = vec!["run", dir.to_str().unwrap()];
    if let Some(list) = published {
        args.extend(["--published", list.to_str().unwrap()]);
    }
    let out = check(&args);
    (out.status.code(), said(&out))
}

#[test]
fn a_run_passes_on_its_files_and_says_its_rows_are_not_checked() {
    let dir = scratch("passes").join("runs/xx");
    run_in(&dir, MANIFEST);
    let (exit, text) = code(&dir, None);
    assert_eq!(exit, Some(0), "{text}");
    assert!(text.contains("4 file(s)"), "{text}");
    assert!(text.contains("rows are not checked"), "{text}");
    assert!(text.contains(&format!("sha256:{}", revision(MANIFEST))), "{text}");
    let json = check(&["run", dir.to_str().unwrap(), "--json"]);
    assert!(said(&json).contains(r#""passed":true"#), "{}", said(&json));
}

#[test]
fn a_changed_a_missing_and_an_extra_file_each_fail() {
    type Change<'a> = (&'a str, &'a dyn Fn(&Path), &'a str);
    let changes: [Change; 3] = [
        (
            "changed",
            &|d| std::fs::write(d.join("results/rows.jsonl"), "date").unwrap(),
            "results/rows.jsonl has",
        ),
        (
            "missing",
            &|d| std::fs::remove_file(d.join("SOURCE.md")).unwrap(),
            "SOURCE.md is in run.json and not in the folder",
        ),
        (
            "extra",
            &|d| std::fs::write(d.join("results/more.csv"), "").unwrap(),
            "results/more.csv is in the folder and not in run.json",
        ),
    ];
    for (name, change, wanted) in changes {
        let dir = scratch(name).join("runs/xx");
        run_in(&dir, MANIFEST);
        change(&dir);
        let (exit, text) = code(&dir, None);
        assert_eq!(exit, Some(1), "{name}: {text}");
        assert!(text.contains(wanted), "{name}: {text}");
    }
}

#[test]
fn an_archived_revision_is_named_by_the_sha256_of_its_run_json() {
    let root = scratch("archive");
    let right = root.join("revisions/xx").join(revision(MANIFEST));
    run_in(&right, MANIFEST);
    let (exit, text) = code(&right, None);
    assert_eq!(exit, Some(0), "{text}");

    let wrong = root.join("revisions/xx").join(&ROWS[7..]);
    run_in(&wrong, MANIFEST);
    let (exit, text) = code(&wrong, None);
    assert_eq!(exit, Some(1), "{text}");

    let other_run = root.join("revisions/yy").join(revision(MANIFEST));
    run_in(&other_run, MANIFEST);
    let (exit, text) = code(&other_run, None);
    assert_eq!(exit, Some(1), "{text}");

    let renamed = root.join("runs/yy");
    run_in(&renamed, MANIFEST);
    let (exit, text) = code(&renamed, None);
    assert_eq!(exit, Some(1), "{text}");
}

#[test]
fn a_file_changed_together_with_its_hash_fails_against_the_published_list_alone() {
    let root = scratch("together");
    let dir = root.join("runs/xx");
    let list = root.join("published.json");
    std::fs::write(&list, format!(r#"{{"xx": ["{}"]}}"#, revision(MANIFEST))).unwrap();
    run_in(&dir, MANIFEST);
    assert_eq!(code(&dir, Some(&list)).0, Some(0));

    let rewritten = MANIFEST.replace(ROWS, ROWS_CHANGED);
    run_in(&dir, &rewritten);
    std::fs::write(dir.join("results/rows.jsonl"), "date").unwrap();
    let (exit, text) = code(&dir, None);
    assert_eq!(exit, Some(0), "{text}");
    assert!(
        text.contains("not compared with a list of published revisions"),
        "{text}"
    );
    let (exit, text) = code(&dir, Some(&list));
    assert_eq!(exit, Some(1), "{text}");
    assert!(text.contains(&revision(&rewritten)), "{text}");

    std::fs::write(&list, r#"{"yy": []}"#).unwrap();
    assert_eq!(code(&dir, Some(&list)).0, Some(1));
    std::fs::write(&list, r#"{"xx": ["abc"]}"#).unwrap();
    assert_eq!(code(&dir, Some(&list)).0, Some(2));
}

#[test]
fn a_repository_holds_every_published_revision_in_its_place() {
    let root = scratch("repository");
    let second = MANIFEST.replace("\"readings\": []", "\"readings\": [ ]");
    let (old, new) = (revision(MANIFEST), revision(&second));
    let live = root.join("runs/xx");
    let kept = root.join("revisions/xx").join(&old);
    let list = root.join("published.json");
    std::fs::write(&list, format!(r#"{{"xx": ["sha256:{old}", "sha256:{new}"]}}"#)).unwrap();
    run_in(&live, &second);
    run_in(&kept, MANIFEST);
    std::fs::write(root.join("runs/README.md"), "").unwrap();
    let (exit, text) = code(&root, Some(&list));
    assert_eq!(exit, Some(0), "{text}");
    assert!(text.contains("8 file(s) in 2 run folder(s)"), "{text}");
    assert!(text.contains("the list of published revisions is inside"), "{text}");
    let outside = scratch("repository-list").join("published.json");
    std::fs::copy(&list, &outside).unwrap();
    let (exit, text) = code(&root, Some(&outside));
    assert_eq!(exit, Some(0), "{text}");
    assert!(!text.contains("the list of published revisions is inside"), "{text}");

    run_in(&live, MANIFEST);
    let (exit, text) = code(&root, Some(&list));
    assert_eq!(exit, Some(1), "the older revision in the live folder: {text}");
    let (exit, text) = code(&live, Some(&list));
    assert_eq!(exit, Some(1), "{text}");
    assert!(text.contains("is revision 1 of 2"), "{text}");
    run_in(&live, &second);

    std::fs::write(kept.join("results/rows.jsonl"), "date").unwrap();
    assert_eq!(code(&root, Some(&list)).0, Some(1), "a changed archive");
    std::fs::remove_dir_all(&kept).unwrap();
    let (exit, text) = code(&root, Some(&list));
    assert_eq!(exit, Some(1), "{text}");
    assert!(text.contains(&format!("revisions/xx/{old} is missing")), "{text}");
    assert_eq!(
        code(&root, None).0,
        Some(0),
        "without the list a removed revision goes unseen"
    );

    std::fs::create_dir_all(root.join("runs/zz")).unwrap();
    assert_eq!(code(&root, None).0, Some(1), "a folder under runs without run.json");
}

#[cfg(unix)]
#[test]
fn a_link_to_the_same_bytes_fails_in_place_of_a_file_and_of_run_json() {
    for name in ["REPORT.md", "run.json"] {
        let root = scratch(&format!("link-{name}"));
        let dir = root.join("runs/xx");
        run_in(&dir, MANIFEST);
        std::fs::rename(dir.join(name), root.join(name)).unwrap();
        std::os::unix::fs::symlink(root.join(name), dir.join(name)).unwrap();
        let (exit, text) = code(&dir, None);
        assert_eq!(exit, Some(1), "{name}: {text}");
        assert!(text.contains("is not a regular file"), "{name}: {text}");
    }
}

#[test]
fn a_run_moved_under_revisions_by_its_code_is_missing_from_runs() {
    let root = scratch("moved");
    let other = MANIFEST.replace("xx", "yy");
    let list = root.join("published.json");
    let listed = format!(
        r#"{{"xx": ["{}"], "yy": ["{}"]}}"#,
        revision(MANIFEST),
        revision(&other)
    );
    std::fs::write(&list, listed).unwrap();
    run_in(&root.join("runs/xx"), MANIFEST);
    run_in(&root.join("runs/yy"), &other);
    assert_eq!(code(&root, Some(&list)).0, Some(0));

    std::fs::create_dir_all(root.join("revisions/xx")).unwrap();
    std::fs::rename(root.join("runs/xx"), root.join("revisions/xx/xx")).unwrap();
    let (exit, text) = code(&root, Some(&list));
    assert_eq!(exit, Some(1), "{text}");
    assert!(text.contains("runs/xx is missing"), "{text}");
    assert!(
        text.contains("the folder is named xx, and its run.json has sha256"),
        "{text}"
    );
    assert_eq!(code(&root, None).0, Some(1), "and without the list it is no revision");
}

#[cfg(unix)]
#[test]
fn a_link_in_place_of_a_run_or_a_revision_fails_in_a_repository() {
    let root = scratch("linked");
    run_in(&root.join("runs/xx"), MANIFEST);
    assert_eq!(code(&root, None).0, Some(0));

    let moved = root.join("elsewhere/yy");
    run_in(&moved, &MANIFEST.replace("xx", "yy"));
    std::os::unix::fs::symlink(&moved, root.join("runs/yy")).unwrap();
    let (exit, text) = code(&root, None);
    assert_eq!(exit, Some(1), "a linked run: {text}");
    assert!(text.contains("runs/yy is neither a folder"), "{text}");
    std::fs::remove_file(root.join("runs/yy")).unwrap();

    let kept = root.join("elsewhere/kept");
    run_in(&kept, MANIFEST);
    std::fs::create_dir_all(root.join("revisions/xx")).unwrap();
    let name = format!("revisions/xx/{}", revision(MANIFEST));
    std::os::unix::fs::symlink(&kept, root.join(&name)).unwrap();
    let (exit, text) = code(&root, None);
    assert_eq!(exit, Some(1), "a linked revision: {text}");
    assert!(text.contains(&format!("{name} is neither a folder")), "{text}");
    std::fs::remove_file(root.join(&name)).unwrap();

    std::fs::rename(root.join("runs"), root.join("elsewhere/runs")).unwrap();
    std::os::unix::fs::symlink(root.join("elsewhere/runs"), root.join("runs")).unwrap();
    let (exit, text) = code(&root, None);
    assert_eq!(exit, Some(1), "runs itself linked: {text}");
    assert!(text.contains("runs is a link"), "{text}");
}

fn against(dir: &Path, list: &Path, before: &Path) -> (Option<i32>, String) {
    let out = check(&[
        "run",
        dir.to_str().unwrap(),
        "--published",
        list.to_str().unwrap(),
        "--published-before",
        before.to_str().unwrap(),
    ]);
    (out.status.code(), said(&out))
}

#[test]
fn the_list_before_keeps_each_published_revision_and_lets_new_ones_in() {
    let root = scratch("before");
    let second = MANIFEST.replace("\"readings\": []", "\"readings\": [ ]");
    let third = MANIFEST.replace("\"readings\": []", "\"readings\": [  ]");
    let (old, new, newer) = (revision(MANIFEST), revision(&second), revision(&third));
    let listed = |code: &str, hashes: &[&String]| {
        let hashes: Vec<String> = hashes.iter().map(|hash| format!("\"{hash}\"")).collect();
        format!("{{\"{code}\": [{}]}}", hashes.join(", "))
    };
    let live = root.join("runs/xx");
    let list = root.join("published.json");
    let before = scratch("before-list").join("published.json");
    std::fs::write(&before, listed("xx", &[&old, &new])).unwrap();
    std::fs::write(&list, listed("xx", &[&old, &new])).unwrap();
    run_in(&live, &second);
    run_in(&root.join("revisions/xx").join(&old), MANIFEST);
    let (exit, text) = against(&root, &list, &before);
    assert_eq!(exit, Some(0), "{text}");
    assert!(
        text.contains("keeps the 2 revision(s) of 1 run(s) listed before"),
        "{text}"
    );
    assert!(!text.contains("is inside the folder checked"), "{text}");
    assert!(!text.contains("new since the list before"), "{text}");

    run_in(&live, &third);
    std::fs::write(live.join("results/rows.jsonl"), "date").unwrap();
    let rewritten = third.replace(ROWS, ROWS_CHANGED);
    std::fs::write(live.join("run.json"), &rewritten).unwrap();
    let swapped = revision(&rewritten);
    std::fs::write(&list, listed("xx", &[&old, &swapped])).unwrap();
    let (exit, text) = code(&root, Some(&list));
    assert_eq!(
        exit,
        Some(0),
        "a row, its hash and the list changed together pass alone: {text}"
    );
    let (exit, text) = against(&root, &list, &before);
    assert_eq!(exit, Some(1), "{text}");
    let wanted = format!("revision 2 of xx was sha256:{new} and is now sha256:{swapped}");
    assert!(text.contains(&wanted), "{text}");

    run_in(&live, &third);
    std::fs::write(&list, listed("xx", &[&old, &new, &newer])).unwrap();
    let (exit, text) = against(&root, &list, &before);
    assert_eq!(exit, Some(1), "a new revision without the one it replaces: {text}");
    assert!(text.contains(&format!("revisions/xx/{new} is missing")), "{text}");
    assert!(
        text.contains("keeps the 2 revision(s) of 1 run(s) listed before"),
        "{text}"
    );

    run_in(&root.join("revisions/xx").join(&new), &second);
    let (exit, text) = against(&root, &list, &before);
    assert_eq!(exit, Some(0), "a new revision beside the one it replaces: {text}");
    let wanted = format!("new since the list before: xx sha256:{newer}");
    assert!(text.contains(&wanted), "{text}");

    for (name, now, wanted) in [
        (
            "reordered",
            listed("xx", &[&new, &old, &newer]),
            format!("revision 1 of xx was sha256:{old} and is now sha256:{new}"),
        ),
        (
            "shortened",
            listed("xx", &[&old]),
            format!("revision 2 of xx, sha256:{new}, is no longer listed"),
        ),
        (
            "renamed",
            listed("yy", &[&old, &new, &newer]),
            "xx is no longer listed".to_owned(),
        ),
        (
            "the middle one replaced",
            listed("xx", &[&old, &newer, &new]),
            format!("revision 2 of xx was sha256:{new} and is now sha256:{newer}"),
        ),
    ] {
        std::fs::write(&list, now).unwrap();
        let (exit, text) = against(&root, &list, &before);
        assert_eq!(exit, Some(1), "{name}: {text}");
        assert!(text.contains(&wanted), "{name}: {text}");
        assert!(!text.contains("new since the list before"), "{name}: {text}");
    }

    let two = |last: &String| format!(r#"{{"aa": ["{old}"], "xx": ["{old}", "{last}"]}}"#);
    std::fs::write(&before, two(&new)).unwrap();
    std::fs::write(&list, two(&newer)).unwrap();
    let (exit, text) = against(&root, &list, &before);
    assert_eq!(exit, Some(1), "the second of two runs: {text}");
    let wanted = format!("revision 2 of xx was sha256:{new} and is now sha256:{newer}");
    assert!(text.contains(&wanted), "{text}");
    assert!(!text.contains("of aa was"), "{text}");

    std::fs::write(&list, listed("xx", &[&old, &new, &newer])).unwrap();
    std::fs::write(&before, format!(r#"{{"xx": ["{old}", "{new}"], "zz": []}}"#)).unwrap();
    let (exit, text) = against(&root, &list, &before);
    assert_eq!(exit, Some(0), "a code that listed nothing may go: {text}");
    let prefixed = format!("sha256:{old}");
    std::fs::write(&before, listed("xx", &[&prefixed, &new])).unwrap();
    let (exit, text) = against(&root, &list, &before);
    assert_eq!(exit, Some(0), "a fingerprint with and without sha256: is one: {text}");
    let (exit, text) = against(&root, &list, &list);
    assert_eq!(exit, Some(0), "{text}");
    assert!(text.contains("the list before is inside the folder checked"), "{text}");
    assert!(!text.contains("new since the list before"), "{text}");

    std::fs::write(&before, "{}").unwrap();
    let (exit, text) = against(&root, &list, &before);
    assert_eq!(exit, Some(0), "a first list: {text}");
    assert!(text.contains(&format!("xx sha256:{old}, xx sha256:{new}")), "{text}");

    let inside = root.join("before.json");
    std::fs::write(&inside, "{}").unwrap();
    let (exit, text) = against(&root, &list, &inside);
    assert_eq!(exit, Some(0), "{text}");
    assert!(text.contains("the list before is inside the folder checked"), "{text}");

    std::fs::write(&before, r#"{"xx": ["abc"]}"#).unwrap();
    assert_eq!(against(&root, &list, &before).0, Some(2));
    let alone = check(&[
        "run",
        root.to_str().unwrap(),
        "--published-before",
        list.to_str().unwrap(),
    ]);
    assert_eq!(alone.status.code(), Some(2), "{}", said(&alone));
    assert!(
        said(&alone).contains("--published-before needs --published"),
        "{}",
        said(&alone)
    );
    let elsewhere = check(&[
        "law",
        root.to_str().unwrap(),
        "--published-before",
        list.to_str().unwrap(),
    ]);
    assert_eq!(elsewhere.status.code(), Some(2), "{}", said(&elsewhere));
}

#[test]
fn a_manifest_that_leaves_its_form_fails() {
    let changes = [
        ("\"id\": \"xx-2026-12-01\"", "\"id\": \"xx-2026-12-02\"", "id"),
        ("\"as_of\": \"2026-12-01\"", "\"as_of\": \"1 December\"", "as_of"),
        (" \"standard\": null,\n", "", "standard"),
        (" \"standard\": null,", " \"standard\": null, \"note\": 1,", "note"),
        ("\"possible\": false", "\"possible\": true", "replay/full/possible"),
        ("\"sha256\": null", "\"sha256\": \"unknown\"", "replay/full/missing/0"),
        ("\"report\": \"REPORT.md\"", "\"report\": \"../REPORT.md\"", "report"),
        ("0123456789abcdef0123456789abcdef01234567", "0123456", "upstream/0"),
        (
            "\"readings\": []",
            "\"readings\": [\"results/none.csv\"]",
            "replay/readings/0",
        ),
        (
            "\"summary\": null",
            "\"summary\": {\"command\": \"x\", \"writes\": []}",
            "replay/summary",
        ),
    ];
    for (i, (from, to, at)) in changes.iter().enumerate() {
        assert!(MANIFEST.contains(from), "{from}");
        let dir = scratch(&format!("form-{i}")).join("runs/xx");
        run_in(&dir, &MANIFEST.replace(from, to));
        let (exit, text) = code(&dir, None);
        assert_eq!(exit, Some(1), "{at}: {text}");
        assert!(text.contains(&format!("    {at}: ")), "{at}: {text}");
    }
    let dir = scratch("form-none");
    assert_eq!(code(&dir, None).0, Some(2), "a folder with neither run.json nor runs");
}
