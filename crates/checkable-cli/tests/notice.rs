//! Holds NOTICE, which every release ships beside its binaries, equal to what the code in those binaries asks for.

use checkable_seal::{Fingerprint, Value, parse};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The entry of musl's own COPYRIGHT, which the toolchain doesn't carry, and the hash of that file in musl 1.2.3.
const MUSL: &str = "musl 1.2.3: COPYRIGHT";
const MUSL_COPYRIGHT_SHA256: &str = "f9bc4423732350eb0b3f7ed7e91d530298476f8fec0c6c427a1c04ade22655af";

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

/// Every crate of a Cargo.lock from another author, as `<name> <version>`, with its folder.
fn locked(metadata: &[u8]) -> BTreeMap<String, PathBuf> {
    let metadata = parse(metadata).unwrap();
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

/// The Rust that release.yml builds every binary with.
fn release_rust(workflow: &str) -> String {
    let mut found: Vec<&str> = workflow
        .lines()
        .filter_map(|line| line.trim().strip_prefix("toolchain: "))
        .map(|version| version.trim_matches('"'))
        .collect();
    assert_eq!(found.len(), workflow.matches("dtolnay/rust-toolchain@").count());
    found.dedup();
    assert_eq!(found.len(), 1, "release.yml builds with more than one Rust: {found:?}");
    let exact = found[0].split('.').count() == 3 && found[0].bytes().all(|b| b.is_ascii_digit() || b == b'.');
    assert!(exact, "release.yml names no exact Rust: {}", found[0]);
    found[0].to_string()
}

/// The crates in a binary for one of the targets, as `<name> <version>`: not a build script, a macro or a test's crate.
fn built_in(workflow: &str, tree: impl Fn(&str) -> Vec<u8>) -> BTreeSet<String> {
    let targets: Vec<&str> = workflow
        .lines()
        .filter_map(|line| line.trim().strip_prefix("- { target: ")?.split(',').next())
        .collect();
    assert!(targets.contains(&"x86_64-unknown-linux-musl"), "{targets:?}");
    let mut found = BTreeSet::new();
    for target in targets {
        for line in String::from_utf8(tree(target)).unwrap().lines() {
            let line = line.trim_end_matches(" (*)");
            // A crate of this repository or of Rust's own has its folder behind it.
            if let [name, version] = line.split(' ').collect::<Vec<_>>()[..] {
                found.insert(format!("{name} {}", version.trim_start_matches('v')));
            }
        }
    }
    found
}

const TREE: [&str; 7] = [
    "tree",
    "--locked",
    "-e",
    "normal,no-proc-macro",
    "--prefix",
    "none",
    "--target",
];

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

/// What NOTICE has to hold: the entry above a text, and the text.
fn texts_of(name: &str, folder: &Path) -> Vec<(String, String)> {
    let mut files = Vec::new();
    licences(folder, &mut files);
    assert!(!files.is_empty(), "{name} brings no licence text of its own");
    let entry = |path: &PathBuf| format!("  {name}: {}", path.strip_prefix(folder).unwrap().display());
    files
        .iter()
        .map(|path| (entry(path), fs::read_to_string(path).unwrap()))
        .collect()
}

#[test]
fn the_notice_carries_the_licence_texts_of_everything_in_a_release_binary() {
    let notice = fs::read_to_string(root().join("NOTICE")).unwrap();
    let workflow = fs::read_to_string(root().join(".github/workflows/release.yml")).unwrap();
    let metadata = ["metadata", "--format-version", "1", "--locked", "--all-features"];
    let folders = locked(&cargo(&metadata));
    let crates = built_in(&workflow, |target| {
        cargo(&[&TREE[..], &[target, "-p", "checkable-cli"]].concat())
    });
    let mut wanted: Vec<(String, String)> = crates.iter().flat_map(|name| texts_of(name, &folders[name])).collect();

    let version = release_rust(&workflow);
    let rust = format!("rust {version}");
    assert!(
        notice.lines().any(|line| line.starts_with(&format!("  {rust}: "))),
        "release.yml builds with Rust {version}, and NOTICE is of another; run .github/notice.sh"
    );
    let asked = |program: &str, folder: &Path, arguments: &[&str]| {
        let output = Command::new(program)
            .arg(format!("+{version}"))
            .args(arguments)
            .current_dir(folder)
            // The library's own Cargo.toml asks for it.
            .env("RUSTC_BOOTSTRAP", "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "this test needs rustup toolchain install {version} --profile minimal --component rust-src: {output:?}"
        );
        output.stdout
    };
    let sysroot = String::from_utf8(asked("rustc", &root(), &["--print", "sysroot"])).unwrap();
    let sysroot = Path::new(sysroot.trim_end());
    let source = sysroot.join("lib/rustlib/src/rust");
    let library = source.join("library");
    let std = built_in(&workflow, |target| {
        let options = [target, "-p", "std", "-F", "backtrace,panic-unwind"];
        asked("cargo", &library, &[&TREE[..], &options].concat())
    });
    assert!(std.iter().any(|name| name.starts_with("gimli ")), "{std:?}");
    let of_std = locked(&asked("cargo", &library, &metadata));
    for name in &std {
        wanted.extend(texts_of(name, &of_std[name]));
    }
    for (folder, files) in [
        (
            sysroot,
            [
                "share/doc/rust/licenses/Apache-2.0.txt",
                "share/doc/rust/licenses/MIT.txt",
                "share/doc/rust/licenses/Unicode-3.0.txt",
            ],
        ),
        (
            &source,
            [
                "library/backtrace/LICENSE-MIT",
                "library/stdarch/LICENSE-MIT",
                "src/llvm-project/libunwind/LICENSE.TXT",
            ],
        ),
    ] {
        wanted.extend(files.map(|file| {
            (
                format!("  {rust}: {file}"),
                fs::read_to_string(folder.join(file)).unwrap(),
            )
        }));
    }
    let holders = "share/doc/rust/COPYRIGHT-library.html";
    let page = fs::read_to_string(sysroot.join(holders)).unwrap();
    let own = page
        .split("<h2 id=\"")
        .find(|part| part.starts_with("in-tree-files"))
        .unwrap();
    let own: Vec<&str> = own
        .lines()
        .filter_map(|line| line.trim().strip_prefix("<p><b>Copyright:</b> "))
        .collect();
    assert!(!own.is_empty());
    for holder in own {
        let line = format!("Copyright: {}", holder.trim_end_matches("</p>"));
        wanted.push((format!("  {rust}: {holders}"), line));
    }

    let (_, copyright) = notice
        .split_once(&format!("\n  {MUSL}\n{}\n\n", "=".repeat(80)))
        .expect("musl's COPYRIGHT");
    let copyright = copyright.split(&format!("\n{}\n", "=".repeat(80))).next().unwrap();
    assert_eq!(Fingerprint::of(copyright.as_bytes()).hex(), MUSL_COPYRIGHT_SHA256);

    let lines: BTreeSet<&str> = notice.lines().collect();
    let missing: BTreeSet<&str> = wanted
        .iter()
        .filter(|(entry, text)| !lines.contains(entry.as_str()) || !notice.contains(text.trim_end()))
        .map(|(entry, _)| entry.as_str())
        .collect();
    assert!(
        missing.is_empty(),
        "NOTICE lacks these texts; run .github/notice.sh:\n{}",
        Vec::from_iter(missing).join("\n")
    );
    let extra: Vec<&str> = lines
        .iter()
        .filter_map(|line| line.strip_prefix("  ")?.split_once(": "))
        .map(|(name, _)| name)
        .filter(|name| {
            let version = name.split_once(' ').map(|(_, version)| version);
            version.is_some_and(|v| v.starts_with(|c: char| c.is_ascii_digit()) && !v.contains(' '))
        })
        .filter(|name| !crates.contains(*name) && !std.contains(*name) && *name != rust && !MUSL.starts_with(*name))
        .collect();
    assert!(
        extra.is_empty(),
        "NOTICE names what no release binary contains: {extra:?}"
    );
}
