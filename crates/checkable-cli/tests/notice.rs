//! Holds NOTICE, which every release ships beside its binaries, equal to what the code in those binaries asks for.

use checkable_seal::{Fingerprint, Value, parse};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The files that neither the toolchain nor a crate carries, and the hash of each text as NOTICE has it: with one line
/// end at its end.
const FROM_ELSEWHERE: [(&str, &str); 10] = [
    (
        "musl 1.2.3: COPYRIGHT",
        "f9bc4423732350eb0b3f7ed7e91d530298476f8fec0c6c427a1c04ade22655af",
    ),
    (
        "aws-lc-rs 1.19.0: NOTICE",
        "38959e06d4e48e85ff548e145c944ea8094d227d8ce7fb8cdba0de478de128a5",
    ),
    (
        "aws-lc 5.12.0: NOTICE",
        "f97c469fa666b51b3dae2e1530504a5ee73bbf47b980aa76746d26c271dd591d",
    ),
    (
        "aws-lc 5.12.0: third_party/jitterentropy/jitterentropy-library/LICENSE",
        "a72f87ac0a361d8e36adfb58bdaac2f007fcce8daaffdae14f2a244b163e80e9",
    ),
    (
        "aws-lc 5.12.0: third_party/s2n-bignum/s2n-bignum-imported/LICENSE",
        "41c6380384dc6065456d01405ef0b43e5fe39ba1bccc4ec67801cc66142728e5",
    ),
    (
        "aws-lc 5.12.0: third_party/s2n-bignum/s2n-bignum-imported/NOTICE",
        "d4290ed64c2edd0fce1d84e3f9dfb2881240fe534def76b8cd29ed6af683e287",
    ),
    (
        "winnow 1.0.5: COPYRIGHT",
        "472ecdadaee65c564f323a4fcb3f1ef21a23bd51dddb6d8d336f32122a680cd1",
    ),
    (
        "compiler_builtins 0.1.158: libm/LICENSE.txt",
        "3823dda7cf046602f4b4e77ec8e227863dc4736037cc85bb33d9f19febe16bb7",
    ),
    (
        "miniz_oxide 0.9.1: miniz/LICENSE",
        "6f20fa7672b00e2e975c291df737cf227addf3ad32e36fef3fe0f416e4664d3d",
    ),
    (
        "miniz_oxide 0.8.8: miniz/LICENSE",
        "6f20fa7672b00e2e975c291df737cf227addf3ad32e36fef3fe0f416e4664d3d",
    ),
];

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

/// The lines of every source file in a folder, without their comment marks.
fn sources(folder: &Path, found: &mut Vec<Vec<String>>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, found);
        } else if path
            .extension()
            .is_some_and(|end| ["c", "h", "S", "inc", "pl", "rs"].iter().any(|source| end == *source))
        {
            let text = fs::read(&path).unwrap();
            let lines = String::from_utf8_lossy(&text)
                .lines()
                .map(|line| {
                    line.trim_start_matches(|c: char| !c.is_ascii_alphanumeric())
                        .trim_end_matches(|c: char| c.is_ascii_whitespace() || c == '*' || c == '/')
                        .to_string()
                })
                .collect();
            found.push(lines);
        }
    }
}

/// What NOTICE has to hold from the source files of a crate: every copyright line, since a licence file often doesn't
/// name every holder, and from the mathematics of the standard library the notices of Sun and FreeBSD as a whole, since
/// their terms are in no licence file.
fn holders_of(name: &str, folder: &Path) -> Vec<(String, String)> {
    let mut files = Vec::new();
    sources(folder, &mut files);
    let entry = format!("  {name}: the copyright lines in its source files");
    let lines = files.iter().flatten().filter(|line| line.starts_with("Copyright "));
    let mut wanted: Vec<_> = lines.map(|line| (entry.clone(), line.clone())).collect();
    if name.starts_with("compiler_builtins ") {
        let entry = format!("  {name}: the notices in its source files");
        let before = wanted.len();
        for file in &files {
            for (end, _) in file
                .iter()
                .enumerate()
                .filter(|(_, line)| line.ends_with("is preserved.") || line.ends_with("SUCH DAMAGE."))
            {
                let start = file[..end]
                    .iter()
                    .rposition(|line| line.starts_with("Copyright "))
                    .unwrap();
                wanted.push((entry.clone(), file[start..=end].join("\n")));
            }
        }
        assert!(wanted.len() > before, "{name} has no notices of Sun or FreeBSD");
    }
    wanted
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

    wanted.extend(crates.iter().flat_map(|name| holders_of(name, &folders[name])));
    let aws_lc_sys = crates.iter().find(|name| name.starts_with("aws-lc-sys ")).unwrap();
    let base = fs::read_to_string(folders[aws_lc_sys].join("aws-lc/include/openssl/base.h")).unwrap();
    let aws_lc = base
        .lines()
        .find_map(|line| line.strip_prefix("#define AWSLC_VERSION_NUMBER_STRING "))
        .unwrap();
    let aws_lc = format!("aws-lc {}", aws_lc.trim_matches('"'));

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
        wanted.extend(holders_of(name, &of_std[name]));
    }
    for folder in ["alloc", "core", "std", "backtrace", "stdarch/crates/core_arch"] {
        wanted.extend(holders_of(&rust, &library.join(folder).join("src")));
    }
    assert!(
        !notice.contains("Free Software Foundation, Inc."),
        "NOTICE names the holder of GCC's headers, which a generator in the library's sources reads and no binary has"
    );

    let upstream = fs::read_to_string(root().join(".github/notice-upstream.tsv")).unwrap();
    let checked: BTreeSet<&str> = upstream.lines().skip(1).collect();
    let unchecked: Vec<&String> = (crates.iter().map(|name| (name, &folders[name])))
        .chain(std.iter().map(|name| (name, &of_std[name])))
        .filter(|(name, folder)| {
            let origin = parse(&fs::read(folder.join(".cargo_vcs_info.json")).unwrap()).unwrap();
            let commit = origin
                .get("git")
                .and_then(|git| git.get("sha1"))
                .and_then(Value::as_str);
            let start = format!("{name}\t{}\t", commit.unwrap());
            !checked.iter().any(|line| line.starts_with(&start))
        })
        .map(|(name, _)| name)
        .collect();
    let aws_lc_too = checked.iter().any(|line| line.starts_with(&format!("{aws_lc}\t")));
    assert!(
        unchecked.is_empty() && aws_lc_too && checked.len() == crates.union(&std).count() + 1,
        "the repositories in .github/notice-upstream.tsv aren't those of the crates; run .github/notice.sh: {unchecked:?}"
    );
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

    let lines: BTreeSet<&str> = notice.lines().collect();
    let mut missing: BTreeSet<&str> = wanted
        .iter()
        .filter(|(entry, text)| !lines.contains(entry.as_str()) || !notice.contains(text.trim_end()))
        .map(|(entry, _)| entry.as_str())
        .collect();
    let line = "=".repeat(80);
    missing.extend(FROM_ELSEWHERE.iter().filter_map(|(entry, hash)| {
        let text = notice
            .split_once(&format!("\n  {entry}\n"))
            .and_then(|(_, rest)| rest.split_once(&format!("{line}\n\n")))
            .and_then(|(_, rest)| rest.split(&format!("\n{line}\n")).next());
        (text.map(|text| Fingerprint::of(text.as_bytes()).hex()).as_deref() != Some(*hash)).then_some(*entry)
    }));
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
        .filter(|name| !crates.contains(*name) && !std.contains(*name))
        .filter(|name| ![rust.as_str(), "musl 1.2.3", aws_lc.as_str()].contains(name))
        .collect();
    assert!(
        extra.is_empty(),
        "NOTICE names what no release binary contains: {extra:?}"
    );
}
