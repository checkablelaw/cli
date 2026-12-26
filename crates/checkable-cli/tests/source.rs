//! `check source` against made-up releases of source-core, whose binaries are shell scripts.
#![cfg(unix)]

use checkable_seal::Fingerprint;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// Copies facts.json into the package, with a line of its own that a version can change.
const CORE: &str = r#"#!/bin/sh
case "$1" in
  check-inputs)
    p=$(sed -n 's/^edition.program = //p' reader.conf 2>/dev/null); [ -z "$p" ] || $p edition || exit 1
    grep -q broken facts.json && { echo "facts.json is broken" >&2; exit 1; }; echo "ok facts.json" ;;
  build-package) mkdir -p "$2/inputs" && cp facts.json "$2/inputs/" && echo LINE > "$2/source.json" && echo "built in $2" ;;
  *) exit 2 ;;
esac
"#;

struct Desk {
    root: PathBuf,
    source: PathBuf,
}

impl Desk {
    /// A Source on version 1.0.0, not installed yet.
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("checkable-source-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let source = root.join("source");
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("facts.json"), "{\"version\": \"0.1.0\"}\n").unwrap();
        let desk = Desk { root, source };
        let first = desk.release("1.0.0", &CORE.replace("LINE", "one"));
        fs::copy(first.join("source.lock"), desk.source.join("source.lock")).unwrap();
        desk
    }

    fn release(&self, version: &str, core: &str) -> PathBuf {
        let dir = self.root.join(format!("source-core-{version}"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(format!("source-core-{version}-{}", platform())), core).unwrap();
        let digest = Fingerprint::of(core.as_bytes()).hex();
        fs::write(dir.join("source.lock"), lock(version, &platform(), &digest)).unwrap();
        dir
    }

    fn check(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_check"))
            .current_dir(&self.source)
            .env("XDG_CACHE_HOME", self.root.join("cache"))
            .arg("source")
            .args(args)
            .output()
            .unwrap()
    }

    fn passes(&self, args: &[&str]) -> String {
        let output = self.check(args);
        assert_eq!(output.status.code(), Some(0), "{args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    fn stops(&self, code: i32, args: &[&str]) -> String {
        let output = self.check(args);
        assert_eq!(output.status.code(), Some(code), "{args:?}: {output:?}");
        String::from_utf8(output.stderr).unwrap()
    }

    fn install(&self) {
        self.passes(&["install", "--from", "../source-core-1.0.0"]);
    }

    fn cores(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        tree(&self.root.join("cache"))
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn platform() -> String {
    match std::env::consts::OS {
        "macos" => format!("{}-apple-darwin", std::env::consts::ARCH),
        _ => format!("{}-unknown-linux-musl", std::env::consts::ARCH),
    }
}

fn lock(version: &str, platform: &str, digest: &str) -> String {
    format!(
        "{{\n  \"format\": 1,\n  \"source-core\": {{\n    \"version\": \"{version}\",\n    \"commit\": \"{}\",\n    \
         \"sha256\": {{\n      \"{platform}\": \"{digest}\"\n    }}\n  }}\n}}\n",
        "a1".repeat(20)
    )
}

fn tree(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(root).into_iter().flatten() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(tree(&path));
        } else {
            found.insert(path.clone(), fs::read(&path).unwrap());
        }
    }
    found
}

#[test]
fn an_installed_core_tests_and_builds_without_its_release() {
    let desk = Desk::new("offline");
    assert!(desk.stops(2, &["test"]).contains("run check source install"));
    desk.install();
    fs::remove_dir_all(desk.root.join("source-core-1.0.0")).unwrap();
    assert!(desk.passes(&["install"]).contains("already installed"));

    let before = tree(&desk.source);
    assert!(
        desk.passes(&["test"])
            .starts_with("ok facts.json\npassed with source-core 1.0.0")
    );
    assert_eq!(tree(&desk.source), before);

    desk.passes(&["build"]);
    assert_eq!(fs::read(desk.source.join("package/source.json")).unwrap(), b"one\n");
    desk.passes(&["build", "../elsewhere"]);
    assert_eq!(fs::read(desk.root.join("elsewhere/source.json")).unwrap(), b"one\n");

    fs::write(desk.source.join("facts.json"), "broken").unwrap();
    assert_eq!(desk.stops(1, &["test"]), "facts.json is broken\n");
}

#[test]
fn a_core_with_other_bytes_than_the_lock_names_is_never_installed_or_run() {
    let desk = Desk::new("checksums");
    let binary = format!("../source-core-1.0.0/source-core-1.0.0-{}", platform());
    let good = fs::read(desk.source.join(&binary)).unwrap();
    fs::write(desk.source.join(&binary), "#!/bin/sh\ntouch ran\n").unwrap();
    assert!(
        desk.stops(1, &["install", "--from", "../source-core-1.0.0"])
            .contains("Nothing was installed")
    );
    assert!(desk.cores().is_empty());

    fs::write(desk.source.join(&binary), good).unwrap();
    desk.install();
    let (cached, _) = desk.cores().pop_first().unwrap();
    fs::write(&cached, "#!/bin/sh\ntouch ran\n").unwrap();
    let next = desk.release("1.1.0", &CORE.replace("LINE", "two"));
    for args in [&["test"][..], &["build"], &["update", "--from", next.to_str().unwrap()]] {
        assert!(desk.stops(1, args).contains("its bytes changed"), "{args:?}");
    }
    assert!(!desk.source.join("ran").exists());
    desk.install();
    desk.passes(&["test"]);

    let lock_path = desk.source.join("source.lock");
    fs::write(&lock_path, lock("1.0.0", &platform(), &"0".repeat(64))).unwrap();
    assert!(desk.stops(2, &["test"]).contains("isn't installed here"));
    desk.stops(1, &["install", "--from", "../source-core-1.0.0"]);
}

#[test]
fn a_failed_update_leaves_the_source_and_its_core_as_they_were() {
    let desk = Desk::new("failed-update");
    desk.install();
    let source = tree(&desk.source);
    let refuses = desk.release("1.1.0", "#!/bin/sh\necho 'a new rule' >&2\nexit 1\n");
    let crashes = desk.release("1.2.0", &CORE.replace("mkdir", "kill -9 $$; mkdir"));
    let changed = desk.release("1.3.0", &CORE.replace("LINE", "two"));
    fs::write(changed.join(format!("source-core-1.3.0-{}", platform())), CORE).unwrap();
    let missing = desk.release("1.4.0", CORE);
    fs::remove_file(missing.join(format!("source-core-1.4.0-{}", platform()))).unwrap();

    for (code, release, says) in [
        (1, refuses, "a new rule"),
        (2, crashes, "source-core stopped with"),
        (1, changed, "Nothing was installed"),
        (2, missing, "source-core-1.4.0"),
    ] {
        let said = desk.stops(code, &["update", "--from", release.to_str().unwrap()]);
        assert!(said.contains(says), "{said}");
        assert_eq!(tree(&desk.source), source);
        assert!(desk.passes(&["test"]).contains("source-core 1.0.0"));
    }
}

#[test]
fn an_update_changes_only_the_lock_and_going_back_needs_no_release() {
    let desk = Desk::new("update");
    desk.install();
    let old = fs::read(desk.source.join("source.lock")).unwrap();
    let mut source = tree(&desk.source);
    let same = desk.release("1.0.1", &CORE.replace("LINE", "'one'"));
    let next = desk.release("1.1.0", &CORE.replace("LINE", "two"));

    let said = desk.passes(&["update", "--from", same.to_str().unwrap()]);
    assert!(said.contains("the same, byte for byte"), "{said}");
    let said = desk.passes(&["update", "--from", next.to_str().unwrap()]);
    assert!(
        said.contains("the package differs:\n  changed  source.json\n"),
        "{said}"
    );
    let said = desk.passes(&["update", "--from", next.to_str().unwrap()]);
    assert!(said.contains("nothing changed"), "{said}");

    source.insert(
        desk.source.join("source.lock"),
        fs::read(next.join("source.lock")).unwrap(),
    );
    assert_eq!(tree(&desk.source), source);
    desk.passes(&["build", "../new"]);
    assert_eq!(fs::read(desk.root.join("new/source.json")).unwrap(), b"two\n");

    for release in ["1.0.0", "1.0.1", "1.1.0"] {
        fs::remove_dir_all(desk.root.join(format!("source-core-{release}"))).unwrap();
    }
    fs::write(desk.source.join("source.lock"), old).unwrap();
    desk.passes(&["install"]);
    desk.passes(&["build", "../back"]);
    assert_eq!(fs::read(desk.root.join("back/source.json")).unwrap(), b"one\n");
}

#[test]
fn the_advice_for_going_back_works_and_keeps_local_work() {
    const BEFORE: &str = "git stash push -u source.lock <those files>";
    const REFUSED: &str = "source-core 1.0.0 (a1a1a1a1a1a1) refuses this Source as it is now";
    let desk = Desk::new("back");
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .current_dir(&desk.source)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.org"])
            .args(args)
            .output()
            .unwrap();
        (output.status.success(), String::from_utf8(output.stdout).unwrap())
    };
    let does = |args: &[&str]| assert!(git(args).0, "{args:?}");
    let write = |name: &str, text: &str| fs::write(desk.source.join(name), text).unwrap();
    let read = |name: &str| fs::read_to_string(desk.source.join(name)).unwrap();
    write("README.md", "first\n");
    does(&["init", "-q"]);
    does(&["add", "."]);
    does(&["commit", "-qm", "first"]);
    desk.install();
    write("README.md", "local work\n");
    let (lock, facts) = (read("source.lock"), read("facts.json"));

    let next = desk.release("1.1.0", &CORE.replace("LINE", "two"));
    let said = desk.passes(&["update", "--from", next.to_str().unwrap()]);
    assert!(said.contains(BEFORE) && !said.contains(REFUSED), "{said}");
    does(&["stash", "push", "-u", "source.lock"]);
    desk.passes(&["install"]);
    desk.passes(&["test"]);
    assert_eq!(read("source.lock"), lock);
    assert_eq!(read("README.md"), "local work\n");

    let other = desk.release("2.0.0", &CORE.replace("grep -q broken", "! grep -q broken"));
    let other = other.to_str().unwrap();
    desk.stops(1, &["update", "--from", other]);
    write("facts.json", "broken for the old core\n");
    write("added.json", "new\n");
    let said = desk.passes(&["update", "--from", other]);
    assert!(said.contains(BEFORE) && said.contains(REFUSED), "{said}");
    does(&["stash", "push", "-u", "source.lock", "facts.json", "added.json"]);
    desk.passes(&["install"]);
    desk.passes(&["test"]);
    assert_eq!(read("facts.json"), facts);
    assert_eq!(read("README.md"), "local work\n");

    does(&["stash", "pop"]);
    assert_eq!(read("facts.json"), "broken for the old core\n");
    assert_eq!(read("added.json"), "new\n");
    desk.passes(&["test"]);
    does(&["add", "source.lock", "facts.json", "added.json"]);
    does(&["commit", "-qm", "second"]);
    write("facts.json", "broken, and edited since\n");
    assert!(!git(&["revert", "--no-edit", "HEAD"]).0);
    assert_eq!(read("facts.json"), "broken, and edited since\n");
    does(&["stash", "push", "facts.json"]);
    does(&["revert", "--no-edit", "HEAD"]);
    desk.passes(&["install"]);
    desk.passes(&["test"]);
    assert_eq!((read("source.lock"), read("facts.json")), (lock, facts));
    assert_eq!(read("README.md"), "local work\n");
}

#[test]
fn a_lock_that_check_cannot_follow_exactly_is_refused() {
    let desk = Desk::new("locks");
    let path = desk.source.join("source.lock");
    let good = fs::read_to_string(&path).unwrap();
    let (here, no_build) = (platform(), format!("no build for this platform, {}", platform()));
    for (from, to, says) in [
        (here.as_str(), "riscv64-elsewhere", no_build.as_str()),
        (
            "\"format\": 1",
            "\"url\": \"https://example.org\", \"format\": 1",
            "unknown field url",
        ),
        ("\"format\": 1", "\"format\": 2", "format 1 only"),
        ("1.0.0", "1/../../evil", "isn't a version"),
    ] {
        fs::write(&path, good.replace(from, to)).unwrap();
        let said = desk.stops(2, &["install", "--from", "../source-core-1.0.0"]);
        assert!(said.contains(says), "{said}");
    }
}

#[test]
fn from_belongs_to_install_and_update() {
    let desk = Desk::new("from");
    assert!(desk.stops(2, &["update"]).contains("no public release"));
    desk.stops(2, &["test", "--from", "../source-core-1.0.0"]);
    let law = Command::new(env!("CARGO_BIN_EXE_check"))
        .args(["law", "x", "--from", "y"])
        .output()
        .unwrap();
    assert!(String::from_utf8(law.stderr).unwrap().contains("unknown option --from"));
}

/// Gives the Source a reader in Rust that uses a vendored crate and leaves a file when it runs.
fn add_reader(desk: &Desk) {
    let file = |name: &str, text: &str| {
        let path = desk.source.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    file("reader.conf", "edition.program = reader/target/release/reader\n");
    let package = |name: &str| format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n");
    file(
        "reader/Cargo.toml",
        &(package("reader") + "[dependencies]\nmade-up = \"0.1.0\"\n"),
    );
    file(
        "reader/src/main.rs",
        "fn main() { std::fs::write(\"ran\", made_up::WORD).unwrap(); println!(\"read by {}\", made_up::WORD); }\n",
    );
    file(
        "reader/.cargo/config.toml",
        "[source.crates-io]\nreplace-with = \"vendor\"\n[source.vendor]\ndirectory = \"vendor\"\n",
    );
    let sum = "c0".repeat(32);
    file("reader/vendor/made-up/Cargo.toml", &package("made-up"));
    file(
        "reader/vendor/made-up/src/lib.rs",
        "pub const WORD: &str = \"vendor\";\n",
    );
    file(
        "reader/vendor/made-up/.cargo-checksum.json",
        &format!("{{\"files\":{{}},\"package\":\"{sum}\"}}"),
    );
    file(
        "reader/Cargo.lock",
        &format!(
            "version = 3\n\n[[package]]\nname = \"made-up\"\nversion = \"0.1.0\"\nsource = \
             \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"{sum}\"\n\n[[package]]\nname = \
             \"reader\"\nversion = \"0.1.0\"\ndependencies = [\n \"made-up\",\n]\n"
        ),
    );
}

#[test]
fn a_source_builds_its_own_reader_only_for_a_test_or_a_build() {
    let desk = Desk::new("reader");
    add_reader(&desk);
    let ran = desk.source.join("ran");
    let next = desk.release("1.1.0", &CORE.replace("LINE", "two"));
    desk.install();
    let said = desk.passes(&["update", "--from", next.to_str().unwrap()]);
    assert!(said.contains("the package isn't compared"), "{said}");
    assert!(!desk.source.join("reader/target").exists() && !ran.exists());

    let said = desk.passes(&["test"]);
    assert!(
        said.starts_with("built reader/target/release/reader\nread by vendor\n"),
        "{said}"
    );
    assert!(ran.exists());

    let left = desk.source.join("reader/target/release/left-over");
    fs::write(&left, "").unwrap();
    let elsewhere = desk.root.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    fs::write(elsewhere.join("kept"), "").unwrap();
    std::os::unix::fs::symlink(&elsewhere, desk.source.join("reader/target/link")).unwrap();
    fs::write(
        desk.source.join("rust-toolchain.toml"),
        "[toolchain]\nchannel = \"1.0.0\"\n",
    )
    .unwrap();
    desk.passes(&["build"]);
    assert!(!left.exists() && elsewhere.join("kept").exists());
}

#[test]
fn a_reader_that_does_not_build_never_falls_back_on_an_old_binary() {
    let desk = Desk::new("no-reader");
    desk.install();
    add_reader(&desk);
    desk.passes(&["reader"]);
    let ran = desk.source.join("ran");
    let conf = desk.source.join("reader.conf");
    let refuses = |says: &str| {
        for args in [&["test"][..], &["build"]] {
            let said = desk.stops(1, args);
            assert!(said.contains(says), "{said}");
        }
        assert!(!ran.exists() && !desk.source.join("package").exists());
    };

    fs::write(&conf, "edition.program = reader/target/release/other\n").unwrap();
    refuses("building the reader doesn't make it");
    fs::write(&conf, "edition.program = reader/target/release/../../src/main.rs\n").unwrap();
    refuses("reader/target/release/<name>");
    assert!(desk.source.join("reader/src/main.rs").exists());

    fs::write(&conf, "edition.program = reader/target/release/reader\n").unwrap();
    fs::rename(desk.source.join("reader/vendor/made-up"), desk.root.join("made-up")).unwrap();
    refuses("doesn't build offline");
    fs::remove_file(desk.source.join("reader/Cargo.toml")).unwrap();
    refuses("reader/Cargo.toml is missing");
}

#[test]
fn only_a_missing_rust_gets_the_advice_to_install_it() {
    let desk = Desk::new("rust");
    add_reader(&desk);
    let manifest = desk.source.join("reader/Cargo.toml");
    let newer = fs::read_to_string(&manifest)
        .unwrap()
        .replace("edition", "rust-version = \"1.99\"\nedition");
    fs::write(&manifest, newer).unwrap();
    let said = desk.stops(1, &["reader"]);
    assert!(
        said.contains("1.99") && said.contains("cargo's message above"),
        "{said}"
    );
    assert!(!said.contains("toolchain install"), "{said}");

    let bin = desk.root.join("bin");
    fs::create_dir(&bin).unwrap();
    let cargo = bin.join("cargo");
    fs::write(&cargo, "#!/bin/sh\necho 'no such command: +1.88' >&2\nexit 101\n").unwrap();
    fs::set_permissions(&cargo, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_check"))
        .current_dir(&desk.source)
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .args(["source", "reader"])
        .output()
        .unwrap();
    let said = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(2), "{said}");
    assert!(
        said.contains("no such command") && said.contains("rustup toolchain install 1.88"),
        "{said}"
    );
}

#[test]
fn packages_share_one_lock_and_a_reader_may_depend_on_the_source_around_it() {
    let desk = Desk::new("packages");
    fs::remove_file(desk.source.join("facts.json")).unwrap();
    let file = |name: String, text: &str| {
        let path = desk.source.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    let package = |name: &str| format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n");
    file("Cargo.toml".into(), &package("shared"));
    file("src/lib.rs".into(), "pub const WORD: &str = \"the root\";\n");
    for language in ["nl", "en"] {
        file(format!("{language}/facts.json"), language);
        file(
            format!("{language}/reader.conf"),
            "edition.program = reader/target/release/reader\n",
        );
        file(
            format!("{language}/reader/Cargo.toml"),
            &(package("reader") + "[dependencies]\nshared = { path = \"../..\" }\n"),
        );
        file(
            format!("{language}/reader/Cargo.lock"),
            "version = 3\n\n[[package]]\nname = \"reader\"\nversion = \"0.1.0\"\ndependencies = [\n \"shared\",\n]\n\n\
             [[package]]\nname = \"shared\"\nversion = \"0.1.0\"\n",
        );
        file(
            format!("{language}/reader/src/main.rs"),
            &format!("fn main() {{ println!(\"{language} from {{}}\", shared::WORD); }}\n"),
        );
    }
    desk.install();
    for language in ["nl", "en"] {
        let said = desk.passes(&["test", "--package", language]);
        assert!(said.contains(&format!("{language} from the root\n")), "{said}");
        desk.passes(&["build", "--package", language, &format!("../{language}-out")]);
        let facts = desk.root.join(format!("{language}-out/inputs/facts.json"));
        assert_eq!(fs::read_to_string(facts).unwrap(), language);
    }
    desk.passes(&["build", "--package", "nl"]);
    assert!(desk.source.join("nl/package/source.json").exists());

    let conf = desk.source.join("en/reader.conf");
    fs::write(&conf, "edition.program = ../reader/target/release/reader\n").unwrap();
    fs::rename(desk.source.join("nl/reader"), desk.source.join("reader")).unwrap();
    let manifest = desk.source.join("reader/Cargo.toml");
    let nearer = fs::read_to_string(&manifest).unwrap().replace("../..", "..");
    fs::write(&manifest, nearer).unwrap();
    let said = desk.passes(&["test", "--package", "en"]);
    assert!(
        said.starts_with("built ../reader/target/release/reader\nnl from the root\n"),
        "{said}"
    );

    fs::write(&conf, "edition.program = ../../reader/target/release/reader\n").unwrap();
    let outside = desk.root.join("reader/target/release/reader");
    fs::create_dir_all(outside.parent().unwrap()).unwrap();
    for name in ["Cargo.toml", "Cargo.lock", "target/release/reader"] {
        fs::write(desk.root.join("reader").join(name), "").unwrap();
    }
    assert!(
        desk.stops(1, &["test", "--package", "en"])
            .contains("outside this Source")
    );
    assert!(outside.exists());
    fs::write(&conf, "edition.program = ../nl/../reader/target/release/reader\n").unwrap();
    assert!(
        desk.stops(1, &["test", "--package", "en"])
            .contains("reader.conf names")
    );
    fs::write(&conf, "edition.program = ../reader/target/release/reader\n").unwrap();

    let next = desk.release("1.1.0", &CORE.replace("LINE", "two"));
    let said = desk.passes(&["update", "--from", next.to_str().unwrap()]);
    assert!(said.contains("no package is compared"), "{said}");
    assert!(
        desk.passes(&["test", "--package", "en"])
            .contains("passed with source-core 1.1.0")
    );
    assert!(
        desk.stops(2, &["install", "--package", "nl"])
            .contains("share one source.lock")
    );
}
