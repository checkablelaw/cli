//! Holds NOTICE, which every release ships beside its binaries, equal to what the crates in those binaries ask for.

use checkable_seal::{Value, parse};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).unwrap()
}

fn cargo(arguments: &[&str]) -> Vec<u8> {
    let output = Command::new(env!("CARGO"))
        .current_dir(root())
        .args(arguments)
        .output()
        .unwrap();
    assert!(output.status.success(), "{arguments:?}: {output:?}");
    output.stdout
}

/// Every crate of Cargo.lock from another author, as `<name> <version>`, with its folder.
fn locked() -> BTreeMap<String, PathBuf> {
    let metadata = parse(&cargo(&["metadata", "--format-version", "1", "--locked"])).unwrap();
    let text = |package: &Value, field: &str| package.get(field).and_then(Value::as_str).map(str::to_string);
    let packages = metadata.get("packages").and_then(Value::as_array).unwrap();
    packages
        .iter()
        .filter(|package| text(package, "source").is_some())
        .map(|package| {
            let manifest = PathBuf::from(text(package, "manifest_path").unwrap());
            (
                format!(
                    "{} {}",
                    text(package, "name").unwrap(),
                    text(package, "version").unwrap()
                ),
                manifest.parent().unwrap().to_path_buf(),
            )
        })
        .collect()
}

/// The crates of [`locked`] whose code is in a release binary: not a build script, a macro or a test's crate.
fn built_in(locked: &BTreeMap<String, PathBuf>) -> Vec<String> {
    let workflow = fs::read_to_string(root().join(".github/workflows/release.yml")).unwrap();
    let targets: Vec<&str> = workflow
        .lines()
        .filter_map(|line| line.trim().strip_prefix("- { target: ")?.split(',').next())
        .collect();
    assert!(targets.contains(&"x86_64-unknown-linux-musl"), "{targets:?}");
    let mut found = Vec::new();
    for target in targets {
        let tree = cargo(&[
            "tree",
            "--locked",
            "-p",
            "checkable-cli",
            "-e",
            "normal,no-proc-macro",
            "--prefix",
            "none",
            "--target",
            target,
        ]);
        for line in String::from_utf8(tree).unwrap().lines() {
            let mut words = line.split(' ');
            let (name, version) = (words.next().unwrap(), words.next().unwrap());
            found.push(format!("{name} {}", version.trim_start_matches('v')));
        }
    }
    found.sort();
    found.dedup();
    found.retain(|name| locked.contains_key(name));
    found
}

fn licences(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().to_uppercase();
        if path.is_dir() {
            licences(&path, found);
        } else if ["LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE", "UNLICENSE"]
            .iter()
            .any(|start| name.starts_with(start))
            && !name.ends_with(".RS")
        {
            found.push(path);
        }
    }
}

#[test]
fn the_notice_carries_the_licence_texts_of_every_crate_in_a_release_binary() {
    let notice = fs::read_to_string(root().join("NOTICE")).unwrap();
    let locked = locked();
    let built_in = built_in(&locked);
    let mut missing = Vec::new();
    for name in &built_in {
        let mut texts = Vec::new();
        licences(&locked[name], &mut texts);
        assert!(!texts.is_empty(), "{name} brings no licence text of its own");
        for path in texts {
            let file = path.strip_prefix(&locked[name]).unwrap().display().to_string();
            let text = fs::read_to_string(&path).unwrap();
            let named = notice.lines().any(|line| line == format!("  {name}: {file}"));
            if !named || !notice.contains(text.trim_end()) {
                missing.push(format!("{name}: {file}"));
            }
        }
    }
    assert!(
        missing.is_empty(),
        "NOTICE lacks these texts; run .github/notice.sh:\n{}",
        missing.join("\n")
    );
    let extra: Vec<&str> = notice
        .lines()
        .filter_map(|line| line.strip_prefix("  ")?.split_once(": "))
        .map(|(name, _)| name)
        .filter(|name| {
            let version = name.split_once(' ').map(|(_, version)| version);
            version.is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit()) && !v.contains(' '))
        })
        .filter(|name| !built_in.iter().any(|b| b == name))
        .collect();
    assert!(
        extra.is_empty(),
        "NOTICE names crates that no release binary contains: {extra:?}"
    );
}
