//! `check source` against made-up releases of source-core, whose binaries are shell scripts.
#![cfg(unix)]

use checkable_seal::Fingerprint;
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

/// Copies facts.json into the package, with a line of its own that a version can change. This core's Source.toml holds
/// the very answer to `manifest`, so that these tests would notice a check that reads the file itself.
const CORE: &str = r#"#!/bin/sh
case "$1" in
  manifest) [ -f Source.toml ] || { echo "Source.toml is missing" >&2; exit 1; }; cat Source.toml ;;
  check-inputs)
    p=$(cat program 2>/dev/null); [ -z "$p" ] || $p edition || exit 1
    grep -q broken facts.json && { echo "facts.json is broken" >&2; exit 1; }; echo "ok facts.json" ;;
  build-package) mkdir -p "$2/inputs" && cp facts.json "$2/inputs/" && echo LINE > "$2/source.json" && echo "built in $2" ;;
  *) exit 2 ;;
esac
"#;

struct Desk {
    root: PathBuf,
    source: PathBuf,
    /// Where check looks for a release that it downloads: nowhere, unless a test serves one.
    mirror: String,
}

#[test]
fn restore_checks_the_whole_batch_before_writing() {
    let desk = Desk::new("restore");
    let core = CORE.replace(
        "  *) exit 2",
        r#"  restore-plan) cat plan ;;
  restore-check)
    cat > received
    cmp received expected || exit 1
    if grep -Eq 'check_programs|check_relations' plan; then
      kind=programs
      if grep -q check_relations plan; then kind=relations; fi
      if [ "$2" = --place ]; then
        cmp received checked || exit 1
        mv checked placed
        echo "restored $kind"
      else
        cp received checked
        echo "checked $kind"
      fi
      exit 0
    fi
    echo 'checked documents' ;;
  restore-verify)
    data=$(cat)
    [ "$data" = good ] || exit 1
    if [ "$4" = --check ]; then echo "verified $3"; else printf %s "$data" > "$3"; echo "restored $3"; fi ;;
  *) exit 2"#,
    );
    let release = desk.release("1.0.0", &core);
    fs::copy(release.join("Source.lock"), desk.source.join("Source.lock")).unwrap();
    desk.install();
    let entries = ["a", "b"].map(|name| format!(r#"{{"id":"inputs/{name}.xml","url":"https://zoek.officielebekendmakingen.nl/{name}.xml","bytes":4,"sha256":"{}"}}"#,Fingerprint::of(b"good").hex()));
    fs::write(
        desk.source.join("plan"),
        format!(r#"{{"format":1,"missing":[{}]}}"#, entries.join(",")),
    )
    .unwrap();
    let inputs = desk.source.join("inputs");
    fs::create_dir(&inputs).unwrap();
    assert!(desk.passes(&["restore", "--json"]).contains("inputs/b.xml"));
    let args = ["restore", "--from-package", "../copy"];
    let copy = desk.root.join("copy");
    let json = ["restore", "--from-package", "../copy", "--json"];
    let unavailable = desk.check(&json);
    assert_eq!(unavailable.status.code(), Some(2));
    let report = checkable_seal::parse(&unavailable.stdout).unwrap();
    let issue = &report.get("diagnostics").unwrap().as_array().unwrap()[0];
    assert_eq!(issue.get("reason").unwrap().as_str(), Some("package_unavailable"));
    fs::create_dir_all(copy.join("inputs")).unwrap();
    fs::write(copy.join("inputs/a.xml"), "good").unwrap();
    assert!(desk.stops(2, &args).contains("inputs/b.xml"));
    let missing = desk.check(&json);
    assert_eq!(missing.status.code(), Some(2));
    let report = checkable_seal::parse(&missing.stdout).unwrap();
    let issue = &report.get("diagnostics").unwrap().as_array().unwrap()[0];
    assert_eq!(issue.get("reason").unwrap().as_str(), Some("missing_file"));
    assert_eq!(issue.get("path").unwrap().as_str(), Some("inputs/b.xml"));
    assert!(
        issue
            .get("help")
            .unwrap()
            .as_str()
            .unwrap()
            .contains("retry the restore")
    );
    assert!(tree(&inputs).is_empty());
    fs::write(copy.join("inputs/b.xml"), "good\n").unwrap();
    let oversized = desk.check(&json);
    assert_eq!(oversized.status.code(), Some(1));
    let report = checkable_seal::parse(&oversized.stdout).unwrap();
    assert_eq!(
        report.get("text").unwrap().as_str().unwrap().trim(),
        "inputs/b.xml: expected 4 bytes"
    );
    assert!(tree(&inputs).is_empty());
    fs::write(copy.join("inputs/b.xml"), "evil").unwrap();
    desk.stops(1, &args);
    assert!(tree(&inputs).is_empty());
    fs::write(copy.join("inputs/b.xml"), "good").unwrap();
    fs::rename(copy.join("inputs"), copy.join("real")).unwrap();
    std::os::unix::fs::symlink("real", copy.join("inputs")).unwrap();
    desk.stops(2, &args);
    fs::remove_file(copy.join("inputs")).unwrap();
    fs::rename(copy.join("real"), copy.join("inputs")).unwrap();
    desk.stops(2, &["restore", "--from-package", "../copy", "--fetch"]);
    assert!(tree(&inputs).is_empty());
    let plan = desk.source.join("plan");
    for flags in [
        r#""format":1,"check_documents":true"#,
        r#""format":2"#,
        r#""format":2,"check_documents":false"#,
        r#""format":3"#,
        r#""format":3,"check_relations":false"#,
        r#""format":3,"check_relations":true,"check_programs":true"#,
        r#""format":2,"check_documents":true,"check_relations":true"#,
        r#""format":1,"check_programs":true"#,
        r#""format":4"#,
        r#""format":4,"check_programs":false"#,
        r#""format":4,"check_programs":true,"check_documents":true"#,
    ] {
        fs::write(&plan, format!(r#"{{{flags},"missing":[]}}"#)).unwrap();
        desk.stops(2, &args);
    }
    let documents = |missing: &str| {
        fs::write(
            &plan,
            format!(r#"{{"format":2,"check_documents":true,"missing":[{missing}]}}"#),
        )
        .unwrap();
    };
    documents(&entries.join(","));
    desk.passes(&["restore"]);
    assert!(!desk.source.join("received").exists());
    let expected = desk.source.join("expected");
    fs::write(&expected, "").unwrap();
    desk.stops(1, &args);
    assert!(tree(&inputs).is_empty());
    fs::write(&expected, "4\tinputs/a.xml\ngood4\tinputs/b.xml\ngood").unwrap();
    desk.passes(&args);
    for name in ["a.xml", "b.xml"] {
        assert_eq!(fs::read(inputs.join(name)).unwrap(), b"good");
    }
    documents("");
    desk.stops(1, &args);
    desk.stops(1, &["restore"]);
    fs::write(&expected, "").unwrap();
    desk.passes(&args);

    let placed = desk.source.join("placed");
    let relations = |missing: &str| {
        fs::write(
            &plan,
            format!(r#"{{"format":3,"check_relations":true,"missing":[{missing}]}}"#),
        )
        .unwrap();
    };
    relations("");
    desk.passes(&args);
    assert_eq!(fs::read(&placed).unwrap(), b"");
    fs::remove_file(&placed).unwrap();
    relations(&entries[0].replace("a.xml", "dossier-99001.json"));
    fs::write(copy.join("inputs/dossier-99001.json"), "good").unwrap();
    desk.stops(1, &args);
    assert!(!placed.exists());
    let answer = "4\tinputs/dossier-99001.json\ngood";
    fs::write(&expected, answer).unwrap();
    desk.passes(&args);
    assert_eq!(fs::read(&placed).unwrap(), answer.as_bytes());
    assert!(!inputs.join("dossier-99001.json").exists());
    fs::remove_file(&placed).unwrap();
    fs::write(&expected, "").unwrap();

    fs::write(
        desk.source.join("Source.toml"),
        r#"{"format":1,"packages":[{"path":".","programs":[{"use":"records","command":["reader"]}]}]}"#,
    )
    .unwrap();
    let programs = |missing: &str| {
        fs::write(
            &plan,
            format!(r#"{{"format":4,"check_programs":true,"missing":[{missing}]}}"#),
        )
        .unwrap();
    };
    programs("");
    desk.passes(&["restore"]);
    assert!(!placed.exists());
    fs::remove_file(desk.source.join("checked")).unwrap();
    desk.passes(&args);
    assert_eq!(fs::read(&placed).unwrap(), b"");
    fs::remove_file(&placed).unwrap();
    for name in ["a.xml", "b.xml"] {
        fs::remove_file(inputs.join(name)).unwrap();
    }
    programs(&entries.join(","));
    desk.stops(1, &args);
    assert!(!placed.exists());
    let stream = "4\tinputs/a.xml\ngood4\tinputs/b.xml\ngood";
    fs::write(expected, stream).unwrap();
    desk.passes(&args);
    assert_eq!(fs::read(placed).unwrap(), stream.as_bytes());
    assert!(tree(&inputs).is_empty());
}

#[test]
fn source_advice_survives_old_records_and_translated_diagnostics() {
    let desk = Desk::new("advice");
    let records = r#"
        printf 'dates differ\tX\tissued_on 2099-05-01, 2099-05-02\n'
        printf 'no ground for the rights\trights.evidence\n'
        printf 'status\tX\tcurrent\n'
        printf 'own check, not reviewed\treader\n'"#;
    let report = r#"
        printf '%s' '{"version":1,"diagnostics":[
            {"severity":"warning","code":"no_check_of_its_own","message":"Geen eigen controle"},
            {"severity":"warning","code":"first_day_not_compared_with_the_file","message":"Begindag niet vergeleken"},
            {"severity":"warning","code":"future_advice","message":"Extra aandachtspunt"},
            {"severity":"warning","code":"dates_differ","message":"Afwijking\tY\tissued_on 2099-06-01, 2099-06-02"}
        ]}' > "$CHECKABLE_DIAGNOSTICS"
        mkdir -p"#;
    let core = CORE
        .replace("echo \"ok facts.json\"", records)
        .replace("mkdir -p", report);
    let release = desk.release("1.0.0", &core);
    fs::copy(release.join("Source.lock"), desk.source.join("Source.lock")).unwrap();
    desk.install();
    let json = desk.passes(&["test", "--json"]);
    let report = checkable_seal::parse(json.as_bytes()).unwrap();
    let warnings = report.get("warnings").unwrap().as_array().unwrap();
    let expected = [
        ("dates_differ", "dates differ\tX\tissued_on 2099-05-01, 2099-05-02"),
        ("no_ground_for_the_rights", "no ground for the rights\trights.evidence"),
        ("own_check_not_reviewed", "own check, not reviewed\treader"),
        ("no_check_of_its_own", "Geen eigen controle"),
        ("first_day_not_compared_with_the_file", "Begindag niet vergeleken"),
        ("future_advice", "Extra aandachtspunt"),
        ("dates_differ", "Afwijking\tY\tissued_on 2099-06-01, 2099-06-02"),
    ];
    assert_eq!(warnings.len(), expected.len());
    for (warning, (reason, message)) in warnings.iter().zip(expected) {
        assert_eq!(warning.get("reason").unwrap().as_str(), Some(reason));
        assert_eq!(warning.get("message").unwrap().as_str(), Some(message));
        assert_ne!(warning.get("recovery").unwrap().as_str(), Some("stop"));
    }
}

#[test]
fn a_core_report_adds_context_but_cannot_reverse_a_failure() {
    let desk = Desk::new("channel");
    let core = CORE.replace("echo \"ok facts.json\"", r#"
        test ! -e "$CHECKABLE_DIAGNOSTICS" || exit 2
        printf '%s' '{"version":1,"diagnostics":[{"severity":"warning","code":"edition_not_read","message":"Unread","path":"file.pdf"},{"severity":"error","code":"publisher_digest_mismatch","message":"Changed","path":"input.xml"}]}' > "$CHECKABLE_DIAGNOSTICS"
        echo 'unrelated text'; exit 1"#);
    let release = desk.release("1.0.0", &core);
    fs::copy(release.join("Source.lock"), desk.source.join("Source.lock")).unwrap();
    desk.install();
    let output = desk.check(&["test", "--json"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stderr.is_empty());
    let result = checkable_seal::parse(&output.stdout).unwrap();
    for (list, reason, path) in [
        ("warnings", "edition_not_read", "file.pdf"),
        ("diagnostics", "publisher_digest_mismatch", "input.xml"),
    ] {
        let issue = &result.get(list).unwrap().as_array().unwrap()[0];
        assert_eq!(issue.get("reason").unwrap().as_str(), Some(reason));
        assert_eq!(issue.get("path").unwrap().as_str(), Some(path));
    }
    let terminal = desk.stops(1, &["test"]);
    assert!(terminal.contains("Unread") && terminal.contains("Changed"));
}

#[test]
fn source_diagnostics_distinguish_recovery_without_parsing_english() {
    let desk = Desk::new("diagnostics");
    let core = CORE.replace(
        "echo \"ok facts.json\"",
        "printf 'publisher_digest_mismatch\\tinputs/file.xml\\n'; exit 1",
    );
    desk.release("1.0.0", &core);
    fs::copy(
        desk.root.join("source-core-1.0.0/Source.lock"),
        desk.source.join("Source.lock"),
    )
    .unwrap();
    desk.install();
    let diagnosis = |code, reason, path, action| {
        let result = desk.check(&["test", "--json"]);
        assert_eq!(result.status.code(), Some(code));
        assert!(result.stderr.is_empty());
        let report = checkable_seal::parse(&result.stdout).unwrap();
        let issue = &report.get("diagnostics").unwrap().as_array().unwrap()[0];
        for (key, value) in [("reason", reason), ("path", path), ("recovery", action)] {
            assert_eq!(issue.get(key).unwrap().as_str(), Some(value));
        }
    };
    diagnosis(
        1,
        "publisher_digest_mismatch",
        "inputs/file.xml",
        "restore_trusted_copy_or_stop",
    );
    fs::remove_file(desk.source.join("Source.lock")).unwrap();
    diagnosis(2, "missing_lock", "Source.lock", "restore_trusted_lock_or_stop");
}

impl Desk {
    /// A Source on version 1.0.0, not installed yet.
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("checkable-source-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let source = root.join("source");
        fs::create_dir_all(&source).unwrap();
        fs::write(source.join("facts.json"), "{\"version\": \"0.1.0\"}\n").unwrap();
        let desk = Desk {
            root,
            source,
            mirror: "http://127.0.0.1:1".into(),
        };
        desk.names(&[(".", "")]);
        let first = desk.release("1.0.0", &CORE.replace("LINE", "one"));
        fs::copy(first.join("Source.lock"), desk.source.join("Source.lock")).unwrap();
        desk
    }

    /// Gives the Source these packages, each with the command of its own program, or none.
    fn names(&self, packages: &[(&str, &str)]) {
        let mut listed = Vec::new();
        for (path, program) in packages {
            let item = format!("{{\"use\": \"edition\", \"command\": [\"{program}\"]}}");
            let programs = if program.is_empty() { "" } else { &item };
            listed.push(format!(
                "{{\"path\": \"{path}\", \"reader\": \"unknown to check\", \"programs\": [{programs}]}}"
            ));
            fs::write(self.source.join(path).join("program"), program).unwrap();
        }
        let text = format!("{{\"format\": 1, \"packages\": [{}]}}\n", listed.join(", "));
        fs::write(self.source.join("Source.toml"), text).unwrap();
    }

    fn release(&self, version: &str, core: &str) -> PathBuf {
        let dir = self.root.join(format!("source-core-{version}"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(format!("source-core-{version}-{}", platform())), core).unwrap();
        let digest = Fingerprint::of(core.as_bytes()).hex();
        fs::write(dir.join("Source.lock"), lock(version, &platform(), &digest)).unwrap();
        dir
    }

    fn check(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_check"))
            .current_dir(&self.source)
            .env("XDG_CACHE_HOME", self.root.join("cache"))
            .env("CHECK_SOURCE_RELEASES", &self.mirror)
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
        "format = 1\n\n[source-core]\nversion = \"{version}\"\ncommit = \"{}\"\n\n[source-core.sha256]\n{platform} = \
         \"{digest}\"\n",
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
    let said = desk.stops(2, &["test"]);
    assert!(said.contains("check source install --from ../release"), "{said}");
    // The advice starts with the command that downloads, for a release that check knows.
    assert!(said.contains("Run check source install first"), "{said}");
    desk.install();
    fs::remove_dir_all(desk.root.join("source-core-1.0.0")).unwrap();
    assert!(desk.passes(&["install"]).contains("already installed"));
    desk.passes(&["test", "--package", "."]);
    desk.stops(2, &["test", "--package", ""]);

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
fn recovery_preserves_the_cache_argument_and_missing_input_path() {
    let desk = Desk::new("recovery");
    let args = ["test", "--cache", "../Ada's cache"];
    let command = r"check source install --from ../release --cache '../Ada'\''s cache'";
    assert!(desk.stops(2, &args).lines().any(|s| s.trim() == command));
    let core = CORE.replace(
        "echo \"ok facts.json\"",
        "printf 'missing_file\\tinputs/a file.xml\\n'; exit 1",
    );
    let release = desk.release("1.0.0", &core);
    fs::copy(release.join("Source.lock"), desk.source.join("Source.lock")).unwrap();
    desk.install();
    let raw = desk.check(&["test", "--json"]);
    let report = checkable_seal::parse(&raw.stdout).unwrap();
    let issue = &report.get("diagnostics").unwrap().as_array().unwrap()[0];
    assert_eq!(issue.get("path").unwrap().as_str(), Some("inputs/a file.xml"));
    assert_eq!(issue.get("reason").unwrap().as_str(), Some("missing_file"));
    let shown = desk.stops(1, &["test"]);
    assert!(shown.contains("inputs/a file.xml") && shown.contains(issue.get("help").unwrap().as_str().unwrap()));
}

#[test]
fn concurrent_first_installs_share_one_verified_core() {
    let desk = Desk::new("concurrent");
    let release = desk.release("1.0.0", &format!("{CORE}\n#{}", "x".repeat(1024 * 1024)));
    fs::copy(release.join("Source.lock"), desk.source.join("Source.lock")).unwrap();
    let start = std::sync::Barrier::new(4);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                start.wait();
                desk.install();
            });
        }
    });
    assert_eq!(desk.cores().len(), 1);
    desk.passes(&["test"]);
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
    let advice = desk.stops(1, &["install", "--from", "../source-core-1.0.0"]);
    assert!(advice.contains("fresh cache") && !advice.contains("Run check source install"));
    assert_eq!(fs::read(&cached).unwrap(), b"#!/bin/sh\ntouch ran\n");
    desk.passes(&["install", "--from", "../source-core-1.0.0", "--cache", "../clean"]);
    desk.passes(&["test", "--cache", "../clean"]);

    let lock_path = desk.source.join("Source.lock");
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
    let old = fs::read(desk.source.join("Source.lock")).unwrap();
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
        desk.source.join("Source.lock"),
        fs::read(next.join("Source.lock")).unwrap(),
    );
    assert_eq!(tree(&desk.source), source);
    desk.passes(&["build", "../new"]);
    assert_eq!(fs::read(desk.root.join("new/source.json")).unwrap(), b"two\n");

    for release in ["1.0.0", "1.0.1", "1.1.0"] {
        fs::remove_dir_all(desk.root.join(format!("source-core-{release}"))).unwrap();
    }
    fs::write(desk.source.join("Source.lock"), old).unwrap();
    desk.passes(&["install"]);
    desk.passes(&["build", "../back"]);
    assert_eq!(fs::read(desk.root.join("back/source.json")).unwrap(), b"one\n");
}

#[test]
fn the_advice_for_going_back_works_and_keeps_local_work() {
    const BEFORE: &str = "git stash push -u Source.lock <those files>";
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
    let (lock, facts) = (read("Source.lock"), read("facts.json"));

    let next = desk.release("1.1.0", &CORE.replace("LINE", "two"));
    let said = desk.passes(&["update", "--from", next.to_str().unwrap()]);
    assert!(said.contains(BEFORE) && !said.contains(REFUSED), "{said}");
    does(&["stash", "push", "-u", "Source.lock"]);
    desk.passes(&["install"]);
    desk.passes(&["test"]);
    assert_eq!(read("Source.lock"), lock);
    assert_eq!(read("README.md"), "local work\n");

    let other = desk.release("2.0.0", &CORE.replace("grep -q broken", "! grep -q broken"));
    let other = other.to_str().unwrap();
    desk.stops(1, &["update", "--from", other]);
    write("facts.json", "broken for the old core\n");
    write("added.json", "new\n");
    let said = desk.passes(&["update", "--from", other]);
    assert!(said.contains(BEFORE) && said.contains(REFUSED), "{said}");
    does(&["stash", "push", "-u", "Source.lock", "facts.json", "added.json"]);
    desk.passes(&["install"]);
    desk.passes(&["test"]);
    assert_eq!(read("facts.json"), facts);
    assert_eq!(read("README.md"), "local work\n");

    does(&["stash", "pop"]);
    assert_eq!(read("facts.json"), "broken for the old core\n");
    assert_eq!(read("added.json"), "new\n");
    desk.passes(&["test"]);
    does(&["add", "Source.lock", "facts.json", "added.json"]);
    does(&["commit", "-qm", "second"]);
    write("facts.json", "broken, and edited since\n");
    assert!(!git(&["revert", "--no-edit", "HEAD"]).0);
    assert_eq!(read("facts.json"), "broken, and edited since\n");
    does(&["stash", "push", "facts.json"]);
    does(&["revert", "--no-edit", "HEAD"]);
    desk.passes(&["install"]);
    desk.passes(&["test"]);
    assert_eq!((read("Source.lock"), read("facts.json")), (lock, facts));
    assert_eq!(read("README.md"), "local work\n");
}

/// `check source lock -`, which reads a lock from anyone on stdin, in a folder without a Source.
fn lock_on_stdin(text: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_check"))
        .current_dir(std::env::temp_dir())
        .args(["source", "lock", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // A lock past the limit is refused before all of it is read.
    let _ = child.stdin.take().unwrap().write_all(text);
    child.wait_with_output().unwrap()
}

#[test]
fn a_lock_from_anyone_is_checked_without_a_source_or_a_core() {
    let examples = |folder: &str| {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/locks").join(folder);
        let mut found: Vec<PathBuf> = tree(&folder).into_keys().collect();
        found.retain(|path| path.extension().is_some_and(|e| e == "lock"));
        assert!(!found.is_empty());
        found
    };
    for path in examples("valid") {
        let output = lock_on_stdin(&fs::read(&path).unwrap());
        assert_eq!(output.status.code(), Some(0), "{path:?}: {output:?}");
        assert_eq!(
            output.stdout,
            fs::read(path.with_extension("json")).unwrap(),
            "{path:?}"
        );
    }
    for path in examples("invalid") {
        let output = lock_on_stdin(&fs::read(&path).unwrap());
        assert_eq!(output.status.code(), Some(1), "{path:?}: {output:?}");
        assert!(output.stdout.is_empty() && !output.stderr.is_empty(), "{path:?}");
    }
}

#[test]
fn a_lock_from_anyone_cannot_write_its_own_lines_to_the_log() {
    let output = lock_on_stdin(b"format = 1\n\"a\\n::error::made up\\u001b[31m\" = 2\n");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let said = String::from_utf8(output.stderr).unwrap();
    assert!(said.contains("line 2") && said.contains("unknown field"), "{said:?}");
    assert_eq!(said.lines().count(), 1, "{said:?}");
    assert!(!said.trim_end().contains(char::is_control), "{said:?}");
}

#[test]
fn a_lock_that_check_cannot_follow_exactly_is_refused() {
    let desk = Desk::new("locks");
    let path = desk.source.join("Source.lock");
    let good = fs::read_to_string(&path).unwrap();
    let no_build = format!("no build for this platform, {}", platform());
    let other = if cfg!(target_os = "macos") {
        "x86_64-unknown-linux-musl"
    } else {
        "x86_64-apple-darwin"
    };
    let elsewhere = good.replace(&platform(), other);
    for (lock, says) in [(elsewhere, no_build.as_str()), (good.replace("= 1", "= 2"), "format 1")] {
        fs::write(&path, lock).unwrap();
        let said = desk.stops(2, &["install"]);
        assert!(said.contains(says), "{said}");
    }
    let digest = Fingerprint::of(b"").hex();
    let more = if platform().as_str() < other {
        good.clone() + other + " = \"" + &digest + "\"\n"
    } else {
        good.replace(&platform(), &format!("{other} = \"{digest}\"\n{}", platform()))
    };
    fs::write(&path, more).unwrap();
    desk.passes(&["lock"]);
    let said = desk.stops(1, &["install", "--from", "../source-core-1.0.0"]);
    assert!(said.contains("isn't the one of the release"), "{said}");
    fs::write(&path, &good).unwrap();
    assert!(desk.passes(&["lock"]).starts_with("{\"format\":1,"));
}

#[test]
fn a_lock_under_another_case_is_refused_on_every_system() {
    let desk = Desk::new("case");
    desk.install();
    let next = desk.release("1.1.0", CORE);
    let (lock, old) = (desk.source.join("Source.lock"), desk.source.join("source.lock"));
    fs::rename(&lock, &old).unwrap();
    for args in [
        &["install"][..],
        &["test"],
        &["build"],
        &["lock"],
        &["update", "--from", next.to_str().unwrap()],
    ] {
        let said = desk.stops(2, args);
        assert!(said.contains("source.lock isn't read"), "{said}");
    }
    let names = || fs::read_dir(&desk.source).unwrap().map(|e| e.unwrap().file_name());
    assert!(names().any(|n| n == "source.lock") && !names().any(|n| n == "Source.lock"));
    fs::rename(&old, &lock).unwrap();
    desk.passes(&["test"]);
    fs::rename(next.join("Source.lock"), next.join("source.lock")).unwrap();
    desk.stops(2, &["update", "--from", next.to_str().unwrap()]);
}

#[test]
fn an_install_removes_what_a_killed_one_left() {
    let desk = Desk::new("left");
    let cores = desk.root.join("cache/checkable/source-core");
    fs::create_dir_all(&cores).unwrap();
    let (old, young) = (cores.join("aa.part-1"), cores.join("bb.part-2"));
    fs::write(&old, "").unwrap();
    fs::write(&young, "").unwrap();
    let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
    fs::File::options()
        .write(true)
        .open(&old)
        .unwrap()
        .set_modified(long_ago)
        .unwrap();
    desk.install();
    assert!(!old.exists() && young.exists());
}

#[test]
fn init_tests_the_named_dataset_and_never_overwrites_existing_files() {
    let desk = Desk::new("init");
    fs::remove_dir_all(&desk.source).unwrap();
    fs::create_dir(&desk.source).unwrap();
    let release = desk.release("1.0.0", r#"#!/bin/sh
case "$1" in
  manifest) grep -Fxq 'datasets = ["tea"]' Source.toml || exit 1
    echo '{"format":1,"workspace":true,"packages":[{"dataset":"tea","path":"datasets/tea","programs":[]}]}' ;;
  check-inputs) grep -Fxq 'name = "tea"' Dataset.toml && test -f retrieval.toml && test -f PROVENANCE.md && test -f tests/cases.toml || exit 1 ;;
  build-package) mkdir -p "$2" && echo one > "$2/source.json" ;;
  *) exit 2 ;;
esac
"#);
    let init = ["init", "tea", "--from", "../source-core-1.0.0"];
    fs::write(desk.source.join("README.md"), "mine").unwrap();
    let before = tree(&desk.source);
    desk.stops(2, &["init", "../outside", "--from", "../source-core-1.0.0"]);
    desk.stops(1, &["init", "other", "--from", "../source-core-1.0.0"]);
    assert_eq!(tree(&desk.source), before);
    let link = desk.source.join("datasets");
    std::os::unix::fs::symlink(&desk.root, &link).unwrap();
    desk.stops(1, &init);
    assert!(!desk.root.join("tea").exists());
    fs::remove_file(link).unwrap();
    desk.passes(&init);
    assert_eq!(
        fs::read(desk.source.join("Source.lock")).unwrap(),
        fs::read(release.join("Source.lock")).unwrap()
    );
    let made = tree(&desk.source);
    assert!(
        !made
            .keys()
            .any(|p| p.ends_with("datasets/tea/Source.lock") || p.components().any(|c| c.as_os_str() == "inputs"))
    );
    desk.stops(1, &init);
    assert_eq!(tree(&desk.source), made);
}

const WORKFLOW: &str = ".github/workflows/source-check.yml";
/// The official caller, up to the commit of checkablelaw/actions that it names.
const CALLER: &str = "name: Source check\non:\n  push:\n  pull_request:\n  workflow_dispatch:\npermissions:\n  \
                      contents: read\njobs:\n  checkable-law:\n    uses: \
                      checkablelaw/actions/.github/workflows/source-check.yml@";
/// A core that takes the one dataset `tea`.
const TEA: &str = r#"#!/bin/sh
case "$1" in
  manifest) echo '{"format":1,"workspace":true,"packages":[{"dataset":"tea","path":"datasets/tea","programs":[]}]}' ;;
  check-inputs) ;;
  build-package) mkdir -p "$2" && echo one > "$2/source.json" ;;
  *) exit 2 ;;
esac
"#;

/// The official caller at `commit` of checkablelaw/actions.
fn caller(commit: &str) -> String {
    format!("{CALLER}{commit}\n")
}

/// What a release holds to name `commit` of checkablelaw/actions for the core that `lock` pins.
fn source_check(commit: &str, lock: &[u8]) -> String {
    format!(
        "format = 1\n\n[source-check]\ncommit = \"{commit}\"\nlock_sha256 = \"{}\"\n",
        Fingerprint::of(lock).hex()
    )
}

/// Makes `release` name `commit` of checkablelaw/actions for its Source check.
fn name_workflow(release: &Path, commit: &str) {
    let lock = fs::read(release.join("Source.lock")).unwrap();
    fs::write(release.join("source-check.toml"), source_check(commit, &lock)).unwrap();
}

/// An empty folder beside release 1.0.0 of the `tea` core, which names `commit` for its Source check, or none.
fn fresh(label: &str, commit: Option<&str>) -> Desk {
    let desk = Desk::new(label);
    fs::remove_dir_all(&desk.source).unwrap();
    fs::create_dir(&desk.source).unwrap();
    let release = desk.release("1.0.0", TEA);
    if let Some(commit) = commit {
        name_workflow(&release, commit);
    }
    desk
}

/// A Source on core 1.0.0 that holds `workflow`, or none.
fn with_workflow(label: &str, workflow: Option<&str>) -> Desk {
    let desk = Desk::new(label);
    desk.install();
    if let Some(text) = workflow {
        let path = desk.source.join(WORKFLOW);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    desk
}

/// A clone has to hold the invented originals, because no publisher serves them, and nothing else under originals/.
#[test]
fn init_lets_git_keep_only_the_example_originals_and_adds_the_pinned_workflow() {
    const EXAMPLE: [&str; 4] = [
        "EX-LANTERN_2023-01-01.pdf",
        "EX-LANTERN_2024-01-01.xml",
        "EX-LANTERN_2025-01-01.xml",
        "manifest.xml",
    ];
    let named = "b1".repeat(20);
    let desk = fresh("init-git", Some(&named));
    // Without the developer's own excludes and line endings, and never in a repository that a hook names.
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .current_dir(&desk.source)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("GIT_DIR")
            .env_remove("GIT_INDEX_FILE")
            .env_remove("GIT_WORK_TREE")
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "{args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    git(&["init", "-q"]);
    let own = desk.source.join(".github/workflows/ci.yml");
    fs::create_dir_all(own.parent().unwrap()).unwrap();
    fs::write(&own, "mine").unwrap();
    let said = desk.passes(&["init", "tea", "--from", "../source-core-1.0.0"]);
    assert!(said.contains(&format!("wrote {WORKFLOW}\n")), "{said}");
    assert!(
        said.contains("Git keeps the four example files in datasets/tea/originals/EX-LANTERN/"),
        "{said}"
    );
    assert!(!said.contains("Git ignores originals/"), "{said}");
    assert_eq!(fs::read_to_string(&own).unwrap(), "mine");
    assert!(said.contains(&named), "{said}");
    assert_eq!(fs::read_to_string(desk.source.join(WORKFLOW)).unwrap(), caller(&named));
    for other in [
        "datasets/tea/originals/EX-LANTERN/other.pdf",
        "datasets/tea/originals/EX-LANTERN/other.xml",
        "datasets/tea/originals/another/test.xml",
        "datasets/tea/originals/loose.xml",
        "datasets/milk/originals/EX-LANTERN/manifest.xml",
        "datasets/tea-2/originals/EX-LANTERN/manifest.xml",
    ] {
        let path = desk.source.join(other);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "downloaded").unwrap();
    }
    git(&["add", "."]);
    let kept = git(&["ls-files", "-z"]);
    let kept: Vec<&str> = kept.split_terminator('\0').collect();
    let originals: Vec<&str> = kept
        .iter()
        .copied()
        .filter(|path| path.contains("/originals/"))
        .collect();
    let example: Vec<String> = EXAMPLE
        .iter()
        .map(|file| format!("datasets/tea/originals/EX-LANTERN/{file}"))
        .collect();
    assert_eq!(originals, example);
    assert!(kept.contains(&WORKFLOW) && kept.contains(&".gitignore"), "{kept:?}");

    let desk = fresh("init-own-workflow", Some(&named));
    let own = desk.source.join(WORKFLOW);
    fs::create_dir_all(own.parent().unwrap()).unwrap();
    fs::write(&own, "mine").unwrap();
    let before = tree(&desk.source);
    let said = desk.stops(1, &["init", "tea", "--from", "../source-core-1.0.0"]);
    assert!(said.contains(&format!("already here: {WORKFLOW}")), "{said}");
    assert_eq!(tree(&desk.source), before);
}

/// A core from before releases named a workflow gets none, because any commit that check chose could be the wrong one.
#[test]
fn init_writes_no_workflow_for_a_release_that_names_none() {
    let init = ["init", "tea", "--from", "../source-core-1.0.0"];
    let desk = fresh("init-no-workflow", None);
    let said = desk.passes(&init);
    assert!(said.contains("names no Source check workflow"), "{said}");
    assert!(!said.contains("wrote .github"), "{said}");
    assert!(!desk.source.join(".github").exists());
    assert!(desk.source.join("datasets/tea/Dataset.toml").is_file());

    let desk = fresh("init-no-workflow-own", None);
    let own = desk.source.join(WORKFLOW);
    fs::create_dir_all(own.parent().unwrap()).unwrap();
    fs::write(&own, "mine").unwrap();
    desk.passes(&init);
    assert_eq!(fs::read_to_string(&own).unwrap(), "mine");
}

#[test]
fn an_update_moves_the_lock_and_the_official_workflow_together() {
    let (old, new) = ("b1".repeat(20), "c2".repeat(20));
    let desk = with_workflow("update-workflow", Some(&caller(&old)));
    let next = desk.release("1.1.0", &CORE.replace("LINE", "two"));
    name_workflow(&next, &new);
    let update = ["update", "--from", next.to_str().unwrap()];
    let (lock, workflow) = (desk.source.join("Source.lock"), desk.source.join(WORKFLOW));
    let mut source = tree(&desk.source);

    let said = desk.passes(&update);
    assert!(
        said.contains(&format!("{WORKFLOW}: checkablelaw/actions {old} is now {new}\n")),
        "{said}"
    );
    assert!(
        said.contains(&format!("git stash push -u Source.lock {WORKFLOW} <those files>")),
        "{said}"
    );
    source.insert(lock, fs::read(next.join("Source.lock")).unwrap());
    source.insert(workflow.clone(), caller(&new).into_bytes());
    assert_eq!(tree(&desk.source), source);

    let said = desk.passes(&update);
    assert!(said.contains("nothing changed"), "{said}");
    assert_eq!(tree(&desk.source), source);

    // A Source that an older check left on the new core with the old workflow.
    fs::write(&workflow, caller(&old)).unwrap();
    let said = desk.passes(&update);
    assert!(
        said.contains("already pins source-core 1.1.0")
            && said.contains(&format!("{WORKFLOW}: checkablelaw/actions {old} is now {new}\n")),
        "{said}"
    );
    assert_eq!(tree(&desk.source), source);
}

#[test]
fn an_update_leaves_a_workflow_of_your_own_and_adds_none() {
    let (old, new) = ("b1".repeat(20), "c2".repeat(20));
    let edited = caller(&old) + "    secrets: inherit\n";
    for (label, own) in [("own", Some("mine")), ("edited", Some(edited.as_str())), ("none", None)] {
        let desk = with_workflow(&format!("update-workflow-{label}"), own);
        let next = desk.release("1.1.0", &CORE.replace("LINE", "two"));
        name_workflow(&next, &new);
        let mut source = tree(&desk.source);
        let said = desk.passes(&["update", "--from", next.to_str().unwrap()]);
        source.insert(
            desk.source.join("Source.lock"),
            fs::read(next.join("Source.lock")).unwrap(),
        );
        assert_eq!(tree(&desk.source), source, "{label}");
        assert!(
            said.contains("This update changed only Source.lock."),
            "{label}: {said}"
        );
        let advice = said.lines().filter(|line| line.contains(&new)).count();
        assert_eq!(advice, usize::from(own.is_some()), "{label}: {said}");
        assert_eq!(desk.source.join(".github").exists(), own.is_some(), "{label}");
    }

    // A link is a file of your own, even when it leads to the official caller.
    let desk = with_workflow("update-workflow-link", None);
    let target = desk.root.join("caller.yml");
    fs::write(&target, caller(&old)).unwrap();
    let link = desk.source.join(WORKFLOW);
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let next = desk.release("1.1.0", &CORE.replace("LINE", "two"));
    name_workflow(&next, &new);
    desk.passes(&["update", "--from", next.to_str().unwrap()]);
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!(fs::read_to_string(&target).unwrap(), caller(&old));
}

/// The official workflow on a core that names none is the wrong pair, and the update has to say so.
#[test]
fn an_update_to_a_release_that_names_no_workflow_says_which_one_stays() {
    let old = "b1".repeat(20);
    let desk = with_workflow("update-workflow-unnamed", Some(&caller(&old)));
    let next = desk.release("1.1.0", &CORE.replace("LINE", "two"));
    let said = desk.passes(&["update", "--from", next.to_str().unwrap()]);
    assert!(
        said.lines()
            .any(|line| line.contains("names no Source check workflow") && line.contains(&old)),
        "{said}"
    );
    assert_eq!(fs::read_to_string(desk.source.join(WORKFLOW)).unwrap(), caller(&old));
    assert!(desk.passes(&["test"]).contains("source-core 1.1.0"));
}

#[test]
fn an_update_that_cannot_write_the_workflow_keeps_the_lock() {
    use std::os::unix::fs::PermissionsExt;
    let (old, new) = ("b1".repeat(20), "c2".repeat(20));
    let desk = with_workflow("update-workflow-failed", Some(&caller(&old)));
    let next = desk.release("1.1.0", &CORE.replace("LINE", "two"));
    name_workflow(&next, &new);
    let folder = desk.source.join(".github/workflows");
    let allow = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
    allow(0o555);
    // Root writes where no one may, so this failure cannot be made as root.
    if fs::write(folder.join("probe"), "").is_ok() {
        allow(0o755);
        return;
    }
    let before = tree(&desk.source);
    let said = desk.stops(2, &["update", "--from", next.to_str().unwrap()]);
    allow(0o755);
    assert!(said.contains("still pins source-core 1.0.0"), "{said}");
    assert_eq!(tree(&desk.source), before);
    assert!(desk.passes(&["test"]).contains("source-core 1.0.0"));
}

/// A link on the way to the workflow, or under the name that update writes a new file by, can lead out of the
/// Source, and update writes through neither.
#[test]
fn an_update_writes_through_no_link_out_of_the_source() {
    use std::os::unix::fs::symlink;
    let (old, new) = ("b1".repeat(20), "c2".repeat(20));
    for linked in [".github", ".github/workflows"] {
        let desk = with_workflow(&format!("update-link-{}", linked.len()), Some(&caller(&old)));
        let outside = desk.root.join("outside");
        fs::rename(desk.source.join(linked), &outside).unwrap();
        symlink(&outside, desk.source.join(linked)).unwrap();
        let next = desk.release("1.1.0", &CORE.replace("LINE", "two"));
        name_workflow(&next, &new);
        let before = tree(&outside);
        let said = desk.passes(&["update", "--from", next.to_str().unwrap()]);
        assert!(
            said.contains("isn't the official caller") && said.contains(&new),
            "{linked}: {said}"
        );
        assert_eq!(tree(&outside), before, "{linked}");
        assert_eq!(
            fs::read(desk.source.join("Source.lock")).unwrap(),
            fs::read(next.join("Source.lock")).unwrap(),
            "{linked}"
        );
    }
    for part in [".Source.lock.part", ".source-check.yml.part"] {
        let desk = with_workflow(&format!("update-part-{}", part.len()), Some(&caller(&old)));
        let target = desk.root.join("target");
        fs::write(&target, "mine").unwrap();
        symlink(&target, desk.source.join(part)).unwrap();
        let next = desk.release("1.1.0", &CORE.replace("LINE", "two"));
        name_workflow(&next, &new);
        desk.passes(&["update", "--from", next.to_str().unwrap()]);
        assert_eq!(fs::read_to_string(&target).unwrap(), "mine", "{part}");
        for (file, bytes) in [
            ("Source.lock", fs::read(next.join("Source.lock")).unwrap()),
            (WORKFLOW, caller(&new).into_bytes()),
        ] {
            let path = desk.source.join(file);
            assert!(fs::symlink_metadata(&path).unwrap().is_file(), "{part}: {file}");
            assert_eq!(fs::read(&path).unwrap(), bytes, "{part}: {file}");
        }
        assert!(fs::symlink_metadata(desk.source.join(part)).is_err(), "{part}");
    }
}

/// No two files change in one step. A check that is killed between them leaves the new lock with the old workflow,
/// beside the file it was still writing, and the next update has to say so and finish.
#[test]
fn an_update_finishes_one_that_was_killed_and_says_so() {
    let (old, new) = ("b1".repeat(20), "c2".repeat(20));
    let parts = [".Source.lock.part", ".source-check.yml.part"];
    let stopped = "An earlier check source update was stopped before it finished";

    let desk = with_workflow("update-killed-between", Some(&caller(&old)));
    let next = desk.release("1.1.0", &CORE.replace("LINE", "two"));
    name_workflow(&next, &new);
    let update = ["update", "--from", next.to_str().unwrap()];
    fs::copy(next.join("Source.lock"), desk.source.join("Source.lock")).unwrap();
    fs::write(desk.source.join(parts[1]), caller(&new)).unwrap();
    let said = desk.passes(&update);
    assert!(said.starts_with(stopped) && said.contains(parts[1]), "{said}");
    assert!(!said.contains(parts[0]), "{said}");
    assert!(
        said.contains(&format!("{WORKFLOW}: checkablelaw/actions {old} is now {new}\n")),
        "{said}"
    );
    assert_eq!(fs::read_to_string(desk.source.join(WORKFLOW)).unwrap(), caller(&new));
    assert!(!desk.source.join(parts[1]).exists());
    assert!(!desk.passes(&update).contains(stopped));

    // Killed before either file changed: the Source is whole, and only what was being written is in the way.
    for version in ["1.0.0", "1.1.0"] {
        let desk = with_workflow(&format!("update-killed-before-{version}"), Some(&caller(&old)));
        name_workflow(&desk.release("1.1.0", &CORE.replace("LINE", "two")), &new);
        let release = desk.root.join(format!("source-core-{version}"));
        for part in parts {
            fs::write(desk.source.join(part), "half").unwrap();
        }
        let said = desk.passes(&["update", "--from", release.to_str().unwrap()]);
        assert!(
            said.starts_with(stopped) && parts.iter().all(|part| said.contains(part)),
            "{version}: {said}"
        );
        assert!(parts.iter().all(|part| !desk.source.join(part).exists()), "{version}");
        assert_eq!(
            fs::read(desk.source.join("Source.lock")).unwrap(),
            fs::read(release.join("Source.lock")).unwrap(),
            "{version}"
        );
    }
}

#[test]
fn a_release_whose_named_workflow_cannot_be_trusted_changes_nothing() {
    let (old, new) = ("b1".repeat(20), "c2".repeat(20));
    let valid = |release: &Path| source_check(&new, &fs::read(release.join("Source.lock")).unwrap());
    type Spoil = fn(&str) -> String;
    let spoiled: [(i32, &str, Spoil); 7] = [
        (1, "another Source.lock", |_| {
            source_check(&"c2".repeat(20), b"another lock")
        }),
        (2, "unknown field", |text| text.to_owned() + "branch = \"main\"\n"),
        (2, "one spelling", |text| "# trusted\n".to_owned() + text),
        (2, "one spelling", |text| text.replace("\n\n", "\n")),
        (2, "commit", |text| text.replace(&"c2".repeat(20), &"C2".repeat(20))),
        (2, "commit", |text| text.replace(&"c2".repeat(20), "main")),
        (2, "format 1", |text| text.replace("format = 1", "format = 2")),
    ];
    for (at, (code, says, spoil)) in spoiled.into_iter().enumerate() {
        let desk = with_workflow(&format!("update-workflow-spoiled-{at}"), Some(&caller(&old)));
        let next = desk.release("1.1.0", &CORE.replace("LINE", "two"));
        fs::write(next.join("source-check.toml"), spoil(&valid(&next))).unwrap();
        let (source, cores) = (tree(&desk.source), desk.cores());
        let said = desk.stops(code, &["update", "--from", next.to_str().unwrap()]);
        assert!(
            said.contains("source-check.toml") && said.contains(says),
            "{at}: {said}"
        );
        assert_eq!(tree(&desk.source), source, "{at}");
        assert_eq!(desk.cores(), cores, "{at}");

        let desk = fresh(&format!("init-workflow-spoiled-{at}"), Some(&new));
        let release = desk.root.join("source-core-1.0.0");
        fs::write(release.join("source-check.toml"), spoil(&valid(&release))).unwrap();
        let said = desk.stops(code, &["init", "tea", "--from", "../source-core-1.0.0"]);
        assert!(
            said.contains("source-check.toml") && said.contains(says),
            "{at}: {said}"
        );
        assert!(tree(&desk.source).is_empty() && desk.cores().is_empty(), "{at}");
    }

    // On a Mac this file would be read under a name that Linux doesn't open.
    let desk = with_workflow("update-workflow-case", Some(&caller(&old)));
    let next = desk.release("1.1.0", &CORE.replace("LINE", "two"));
    fs::write(next.join("Source-Check.toml"), valid(&next)).unwrap();
    let source = tree(&desk.source);
    let said = desk.stops(2, &["update", "--from", next.to_str().unwrap()]);
    assert!(said.contains("Source-Check.toml"), "{said}");
    assert_eq!(tree(&desk.source), source);
}

/// With a Source.lock already in the folder, init knows the core from the start. It still installs none before it has
/// read what the release names and looked for a workflow in the way.
#[test]
fn init_beside_a_lock_installs_no_core_before_it_can_go_on() {
    let named = "c2".repeat(20);
    let init = ["init", "tea", "--from", "../source-core-1.0.0"];
    let beside_a_lock = |label: &str| {
        let desk = fresh(label, Some(&named));
        let release = desk.root.join("source-core-1.0.0");
        fs::copy(release.join("Source.lock"), desk.source.join("Source.lock")).unwrap();
        (desk, release)
    };

    let (desk, release) = beside_a_lock("init-lock-spoiled");
    let text = fs::read_to_string(release.join("source-check.toml")).unwrap();
    fs::write(release.join("source-check.toml"), "# trusted\n".to_owned() + &text).unwrap();
    let before = tree(&desk.source);
    let said = desk.stops(2, &init);
    assert!(
        said.contains("source-check.toml") && said.contains("one spelling"),
        "{said}"
    );
    assert_eq!(tree(&desk.source), before);
    assert!(desk.cores().is_empty());

    let (desk, _) = beside_a_lock("init-lock-workflow");
    let workflow = desk.source.join(WORKFLOW);
    fs::create_dir_all(workflow.parent().unwrap()).unwrap();
    fs::write(&workflow, "mine").unwrap();
    let before = tree(&desk.source);
    let said = desk.stops(1, &init);
    assert!(said.contains("already here") && said.contains(WORKFLOW), "{said}");
    assert_eq!(tree(&desk.source), before);
    assert!(desk.cores().is_empty());

    // Another release than the one this lock is of is still told apart by its lock, not by what it names.
    let (desk, _) = beside_a_lock("init-lock-other");
    let other = desk.release("1.1.0", TEA);
    name_workflow(&other, &named);
    let said = desk.stops(1, &["init", "tea", "--from", other.to_str().unwrap()]);
    assert!(said.contains("isn't the one of the release"), "{said}");
    assert!(desk.cores().is_empty());

    let (desk, _) = beside_a_lock("init-lock-whole");
    desk.passes(&init);
    assert_eq!(desk.cores().len(), 1);
    assert_eq!(fs::read_to_string(desk.source.join(WORKFLOW)).unwrap(), caller(&named));
}

/// The three releases from before a release named its workflow keep the one they were published with.
#[test]
fn a_release_cannot_name_another_workflow_for_a_core_that_has_one() {
    let pair = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/source-check/0.20.0-article-span.2");
    let lock = fs::read(pair.join("Source.lock")).unwrap();
    assert_eq!(lock, DEFAULT);
    let named = fs::read_to_string(pair.join("source-check.toml")).unwrap();
    assert_eq!(named, source_check("bb88f96a3a85c5c8cc0f559b3ac22f5442948e7b", &lock));
    let desk = with_workflow("update-workflow-known", None);
    let release = desk.root.join("source-core-0.20.0-article-span.2");
    fs::create_dir(&release).unwrap();
    fs::write(release.join("Source.lock"), &lock).unwrap();
    let update = ["update", "--from", release.to_str().unwrap()];
    let source = tree(&desk.source);

    // The pair as it was published passes, and the update goes on to the core, which this folder lacks.
    fs::write(release.join("source-check.toml"), &named).unwrap();
    let said = desk.stops(2, &update);
    assert!(
        said.contains("0.20.0-article-span.2") && !said.contains("source-check.toml"),
        "{said}"
    );

    fs::write(release.join("source-check.toml"), source_check(&"c2".repeat(20), &lock)).unwrap();
    let said = desk.stops(1, &update);
    assert!(
        said.contains("source-check.toml") && said.contains("bb88f96a3a85c5c8cc0f559b3ac22f5442948e7b"),
        "{said}"
    );
    assert_eq!(tree(&desk.source), source);
}

#[test]
fn install_explains_where_to_get_a_release_that_check_does_not_know() {
    let desk = Desk::new("from");
    let said = desk.stops(2, &["install"]);
    assert!(
        said.contains("https://github.com/checkablelaw/source-template/releases/tag/v1.0.0")
            && said
                .lines()
                .any(|line| line.trim() == "check source install --from ../release"),
        "{said}"
    );
    desk.stops(2, &["test", "--from", "../source-core-1.0.0"]);
    let law = Command::new(env!("CARGO_BIN_EXE_check"))
        .args(["law", "x", "--from", "y"])
        .output()
        .unwrap();
    assert!(String::from_utf8(law.stderr).unwrap().contains("unknown option --from"));
}

/// The lock of the release that init and update take when no option names one.
const DEFAULT: &[u8] = include_bytes!("../cores/0.20.0-article-span.2.lock");

/// Serves `body` for every request, and counts the requests.
fn mirror(body: &'static str) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let url = format!("http://{}", server.server_addr());
    let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = std::sync::Arc::clone(&asked);
    std::thread::spawn(move || {
        for request in server.incoming_requests() {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let _ = request.respond(tiny_http::Response::from_string(body));
        }
    });
    (url, asked)
}

#[test]
fn init_names_the_dataset_after_its_folder_unless_you_name_it() {
    let mut desk = fresh("init-name", None);
    // A core that takes whichever one dataset Source.toml lists.
    let listed = r#"manifest) d=$(sed -n 's/^datasets = \["\(.*\)"\]$/\1/p' Source.toml); echo "{\"format\":1,\"workspace\":true,\"packages\":[{\"dataset\":\"$d\",\"path\":\"datasets/$d\",\"programs\":[]}]}" ;;"#;
    let tea = TEA.lines().find(|line| line.contains("manifest)")).unwrap();
    desk.release("1.0.0", &TEA.replace(tea, listed));
    let from = ["--from", "../source-core-1.0.0"];
    // ø has one spelling in Unicode, so every filesystem gives the folder's name back as it is written here.
    for (folder, name) in [("My Tea_2", "my-tea-2"), ("--Thø--", "th"), ("tea", "tea")] {
        desk.source = desk.root.join(folder);
        fs::create_dir(&desk.source).unwrap();
        let said = desk.passes(&[&["init"][..], &from].concat());
        assert!(
            said.contains(&format!("The dataset is named {name}, after this folder")),
            "{said}"
        );
        assert!(
            desk.source.join(format!("datasets/{name}/Dataset.toml")).is_file(),
            "{folder}"
        );
        let toml = fs::read_to_string(desk.source.join("Source.toml")).unwrap();
        assert!(toml.starts_with(&format!("datasets = [\"{name}\"]\n")), "{toml}");
    }
    desk.source = desk.root.join("___");
    fs::create_dir(&desk.source).unwrap();
    let said = desk.stops(2, &[&["init"][..], &from].concat());
    assert!(said.contains("check source init <name>"), "{said}");
    assert!(tree(&desk.source).is_empty());
    let said = desk.passes(&[&["init", "mint"][..], &from].concat());
    assert!(!said.contains("after this folder"), "{said}");
    assert!(desk.source.join("datasets/mint/Dataset.toml").is_file());
}

/// check takes a release without a folder only when it holds that release's lock, and never both ways at once.
#[test]
fn only_a_release_that_check_knows_is_taken_without_a_folder() {
    let (url, asked) = mirror("not the core");
    let mut desk = with_workflow("trusted-options", Some(&caller(&"b1".repeat(20))));
    desk.mirror = url;
    let (source, cores) = (tree(&desk.source), desk.cores());
    for args in [
        &["update", "--version", "9.9.9"][..],
        &["update", "--version", "0.20.0"],
        &["update", "--version", "v0.19.0"],
        &["update", "--version", "0.19.0", "--from", "../source-core-1.0.0"],
        &["init", "tea", "--version", "9.9.9"],
        &["init", "tea", "--version", "0.19.0", "--from", "../source-core-1.0.0"],
    ] {
        let said = desk.stops(2, args);
        assert!(said.contains("--from"), "{args:?}: {said}");
        let unknown = !args.contains(&"../source-core-1.0.0");
        let listed = said.contains("0.19.0, 0.20.0-datasets.4, 0.20.0-article-span.2");
        assert_eq!(listed, unknown, "{args:?}: {said}");
    }
    assert!(desk.stops(2, &["update", "--version"]).contains("--version needs"));
    // init keeps a lock that is there, so it takes no other version beside it.
    let mut cloned = fresh("trusted-lock", None);
    cloned.mirror.clone_from(&desk.mirror);
    fs::copy(
        cloned.root.join("source-core-1.0.0/Source.lock"),
        cloned.source.join("Source.lock"),
    )
    .unwrap();
    let only_lock = tree(&cloned.source);
    let said = cloned.stops(1, &["init", "tea", "--version", "0.20.0-datasets.4"]);
    assert!(
        said.contains("Source.lock") && said.contains("1.0.0") && said.contains("Nothing was written"),
        "{said}"
    );
    assert_eq!(tree(&cloned.source), only_lock);
    assert!(cloned.cores().is_empty());
    // 0.19.0 reads no datasets, and the example that init writes has one: init says so, and asks for no core.
    let mut empty = fresh("trusted-first", None);
    empty.mirror.clone_from(&desk.mirror);
    for args in [
        &["init", "--version", "0.19.0"][..],
        &["init", "tea", "--version", "0.19.0"],
    ] {
        let said = empty.stops(2, args);
        assert!(
            said.contains("datasets") && said.contains("0.20.0-datasets.4"),
            "{args:?}: {said}"
        );
    }
    assert!(tree(&empty.source).is_empty() && empty.cores().is_empty());
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert_eq!(tree(&desk.source), source);
    assert_eq!(desk.cores(), cores);
}

/// The binaries that a release has are for Linux, so only there does check get as far as a download.
#[cfg(target_os = "linux")]
#[test]
fn a_download_that_fails_or_has_other_bytes_changes_nothing() {
    let (url, asked) = mirror("#!/bin/sh\necho not the core\n");
    for (mirror, code) in [("http://127.0.0.1:1".to_owned(), 2), (url, 1)] {
        let says = "Nothing was installed";
        let reason = if code == 2 { "core_download_failed" } else { "SHA-256" };
        let mut desk = with_workflow(&format!("download-update-{code}"), Some(&caller(&"b1".repeat(20))));
        desk.mirror = mirror.clone();
        let (source, cores) = (tree(&desk.source), desk.cores());
        for args in [&["update"][..], &["update", "--version", "0.20.0-article-span.2"]] {
            let said = desk.stops(code, args);
            assert!(said.contains(says) && said.contains(reason), "{args:?}: {said}");
            assert!(
                said.contains("/v0.20.0-article-span.2/source-core-0.20.0-article-span.2-"),
                "{said}"
            );
            assert_eq!(tree(&desk.source), source);
            assert_eq!(desk.cores(), cores);
        }

        let mut desk = fresh(&format!("download-init-{code}"), None);
        desk.mirror = mirror;
        for args in [
            &["init"][..],
            &["init", "tea"],
            &["init", "--version", "0.20.0-datasets.4"],
        ] {
            let said = desk.stops(code, args);
            assert!(said.contains(reason), "{args:?}: {said}");
            assert!(tree(&desk.source).is_empty() && desk.cores().is_empty(), "{args:?}");
        }

        // A clone of a Source on a release that check knows: install fetches its core, and nothing else does.
        fs::write(desk.source.join("Source.lock"), DEFAULT).unwrap();
        let source = tree(&desk.source);
        let said = desk.stops(code, &["install"]);
        assert!(said.contains(reason), "{said}");
        for args in [&["test"][..], &["build"], &["manifest"]] {
            assert!(desk.stops(2, args).contains("isn't installed here"), "{args:?}");
        }
        assert_eq!(tree(&desk.source), source);
        assert!(desk.cores().is_empty());
    }
    // Two updates, three inits and one install went to the mirror, and no test, build or manifest did.
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 6);
}

#[cfg(target_os = "macos")]
#[test]
fn no_release_has_a_core_for_a_mac_yet_and_check_says_so_before_it_asks() {
    let (url, asked) = mirror("not the core");
    let mut desk = fresh("download-mac", None);
    desk.mirror = url;
    for args in [&["init"][..], &["init", "--version", "0.20.0-datasets.4"]] {
        let said = desk.stops(2, args);
        assert!(said.contains("has no build for this platform"), "{said}");
    }
    assert!(tree(&desk.source).is_empty() && desk.cores().is_empty());
    assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 0);
}

/// Gives the Source a reader in Rust that uses a vendored crate and leaves a file when it runs.
fn add_reader(desk: &Desk) {
    let file = |name: &str, text: &str| {
        let path = desk.source.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    desk.names(&[(".", "reader/target/release/reader")]);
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
    assert!(said.contains("no package is compared"), "{said}");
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
    let refuses = |says: &str| {
        for args in [&["test"][..], &["build"]] {
            let said = desk.stops(1, args);
            assert!(said.contains(says), "{said}");
        }
        assert!(!ran.exists() && !desk.source.join("package").exists());
    };

    desk.names(&[(".", "reader/target/release/other")]);
    refuses("building the reader doesn't make it");
    desk.names(&[(".", "reader/target/release/../../src/main.rs")]);
    refuses("reader/target/release/<name>");
    assert!(desk.source.join("reader/src/main.rs").exists());

    desk.names(&[(".", "reader/target/release/reader")]);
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
    desk.install();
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
        .env("XDG_CACHE_HOME", desk.root.join("cache"))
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
fn a_workspace_tests_and_builds_every_package_with_one_reader_and_one_lock() {
    const READER: &str = "../../reader/target/release/reader";
    let desk = Desk::new("workspace");
    let (nl, en) = ("packages/nl", "packages/en");
    for path in [nl, en] {
        fs::create_dir_all(desk.source.join(path)).unwrap();
        fs::write(desk.source.join(path).join("facts.json"), path).unwrap();
    }
    fs::remove_file(desk.source.join("facts.json")).unwrap();
    add_reader(&desk);
    desk.names(&[(nl, READER), (en, READER)]);
    desk.install();

    let said = desk.passes(&["test"]);
    assert_eq!(
        said.matches("built reader/target/release/reader\n").count(),
        1,
        "{said}"
    );
    let (first, second) = (said.find("packages/nl:\n"), said.find("packages/en:\n"));
    assert!(first.is_some() && first < second, "{said}");

    desk.passes(&["build"]);
    for path in [nl, en] {
        let facts = desk.source.join("package").join(path).join("inputs/facts.json");
        assert_eq!(fs::read_to_string(facts).unwrap(), path);
    }
    desk.passes(&["build", "--package", "./packages/en/", "../out"]);
    assert!(desk.root.join("out/packages/en").exists() && !desk.root.join("out/packages/nl").exists());
    let said = desk.stops(2, &["test", "--package", "en"]);
    assert!(said.contains("it holds packages/nl, packages/en"), "{said}");
    desk.stops(2, &["build", "--package", nl, "--package", en, "../ambiguous"]);
    assert!(!desk.root.join("ambiguous").exists());

    fs::write(desk.source.join(en).join("facts.json"), "broken").unwrap();
    let said = desk.stops(1, &["test"]);
    assert_eq!(
        said,
        "packages/nl:\nread by vendor\nok facts.json\npackages/en:\nread by vendor\nfacts.json is broken\n"
    );
    desk.passes(&["test", "--package", nl]);

    fs::write(desk.source.join(en).join("Source.lock"), "").unwrap();
    assert!(desk.stops(1, &["test"]).contains("share the one Source.lock"));
}

#[test]
fn the_manifest_keeps_identical_advice_and_original_names_separate() {
    let desk = Desk::new("datasets");
    let core = CORE
        .replace(
            "echo \"ok facts.json\"",
            r#"printf 'no check of its own\tsame advice\n'"#,
        )
        .replace(
            "  *) exit 2",
            r#"  restore-plan) cat plan ;;
  *) exit 2"#,
        );
    let release = desk.release("1.0.0", &core);
    fs::copy(release.join("Source.lock"), desk.source.join("Source.lock")).unwrap();
    desk.install();
    fs::write(
        desk.source.join("Source.toml"),
        r#"{"format":1,"workspace":true,"packages":[
        {"dataset":"a","path":"datasets/a","programs":[]},
        {"dataset":"b","path":"datasets/b","programs":[]}] }"#,
    )
    .unwrap();
    for name in ["a", "b"] {
        let dir = desk.source.join("datasets").join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("facts.json"), name).unwrap();
        fs::write(
            dir.join("plan"),
            format!(
                r#"{{"format":1,"missing":[{{"id":"inputs/file.xml","url":"local","bytes":1,"sha256":"{}"}}]}}"#,
                Fingerprint::of(name.as_bytes()).hex()
            ),
        )
        .unwrap();
    }
    for command in ["test", "build", "restore"] {
        let json = desk.passes(&[command, "--json"]);
        let report = checkable_seal::parse(json.as_bytes()).unwrap();
        let packages = report.get("packages").unwrap().as_array().unwrap();
        assert_eq!(packages.len(), 2, "{json}");
        for (index, name) in ["a", "b"].into_iter().enumerate() {
            assert_eq!(packages[index].get("dataset").unwrap().as_str(), Some(name));
            if command == "restore" {
                let file = &packages[index].get("missing").unwrap().as_array().unwrap()[0];
                assert_eq!(
                    file.get("path").unwrap().as_str().unwrap(),
                    format!("datasets/{name}/originals/file.xml")
                );
            } else if command == "test" {
                let warning = &report.get("warnings").unwrap().as_array().unwrap()[index];
                assert_eq!(warning.get("dataset").unwrap().as_str(), Some(name));
            }
        }
    }
}

#[test]
fn a_build_in_which_one_package_fails_leaves_none() {
    let desk = Desk::new("half");
    for path in ["nl", "en"] {
        fs::create_dir(desk.source.join(path)).unwrap();
    }
    fs::write(desk.source.join("nl/facts.json"), "nl").unwrap();
    desk.names(&[("nl", ""), ("en", "")]);
    let core = CORE.replace("mkdir", "[ -f facts.json ] || exit 1; mkdir").replace(
        "echo \"built in $2\"",
        "echo \"built proef 1.0 in $2\"; printf 'pin\\trolled-back\\n'",
    );
    desk.release("1.0.0", &core);
    fs::copy(
        desk.root.join("source-core-1.0.0/Source.lock"),
        desk.source.join("Source.lock"),
    )
    .unwrap();
    desk.install();
    let said = desk.stops(1, &["build"]);
    assert!(said.starts_with("nl:\n") && said.ends_with("en:\n"), "{said}");
    assert!(!said.contains("built proef") && !said.contains("rolled-back"), "{said}");
    let failed = desk.check(&["build", "--json"]);
    assert_eq!(failed.status.code(), Some(1));
    let json = String::from_utf8(failed.stdout).unwrap();
    assert!(!json.contains("built proef") && !json.contains("rolled-back"), "{json}");
    assert!(json.contains(r#""packages":[]"#), "{json}");
    assert!(tree(&desk.source.join("package")).is_empty());
    fs::write(desk.source.join("en/facts.json"), "en").unwrap();
    assert_eq!(desk.passes(&["build"]).matches("built proef").count(), 2);
}

#[test]
fn a_package_that_stops_a_command_leaves_what_the_ones_before_it_said() {
    let desk = Desk::new("said");
    for path in ["nl", "en"] {
        fs::create_dir(desk.source.join(path)).unwrap();
        fs::write(desk.source.join(path).join("facts.json"), path).unwrap();
    }
    desk.names(&[("nl", ""), ("en", "")]);
    let unread = "echo \"edition not read $(cat facts.json)\"";
    let core = CORE.replace("echo \"ok facts.json\"", unread).replace(
        "mkdir",
        &format!(
            "{unread}; grep -q wrong facts.json && {{ echo \"wrong case\" >&2; exit 1; }}; \
             grep -q stuck facts.json && exit 3; mkdir"
        ),
    );
    let release = desk.release("1.0.0", &core);
    fs::copy(release.join("Source.lock"), desk.source.join("Source.lock")).unwrap();
    desk.install();

    let built = fs::canonicalize(&desk.source).unwrap().join("package/nl");
    let test = "nl:\nedition not read nl\n".to_string();
    let build = format!(
        "{test}{} is empty again, because a later package stopped the build\n",
        built.display()
    );
    let wrong = "en:\nedition not read en wrong\nwrong case\n";
    for (word, before) in [("test", test), ("build", build)] {
        fs::write(desk.source.join("en/facts.json"), "en wrong").unwrap();
        assert_eq!(desk.stops(1, &[word]), format!("{before}{wrong}"));
        assert_eq!(desk.stops(1, &[word, "--package", "en"]), wrong);

        fs::write(desk.source.join("en/facts.json"), "en stuck").unwrap();
        let said = desk.stops(2, &[word]);
        assert!(
            said.starts_with(&format!("check: {before}en:\nsource-core stopped with")),
            "{said}"
        );
        let said = desk.stops(2, &[word, "--package", "en"]);
        assert!(said.starts_with("check: source-core stopped with"), "{said}");
    }
}

#[test]
fn an_update_compares_every_package_and_a_refused_one_keeps_the_lock() {
    let desk = Desk::new("update-all");
    for path in ["nl", "en"] {
        fs::create_dir(desk.source.join(path)).unwrap();
        fs::write(desk.source.join(path).join("facts.json"), path).unwrap();
    }
    desk.names(&[("nl", ""), ("en", "")]);
    desk.install();
    let next = desk.release(
        "1.1.0",
        &CORE.replace("echo LINE", "grep -q nl facts.json && echo LINE"),
    );
    let before = tree(&desk.source);
    let said = desk.stops(1, &["update", "--from", next.to_str().unwrap()]);
    assert!(
        said.contains("en:\n") && said.contains("still pins source-core 1.0.0"),
        "{said}"
    );
    assert_eq!(tree(&desk.source), before);

    let next = desk.release("1.2.0", &CORE.replace("echo LINE", "grep nl facts.json; echo LINE"));
    let said = desk.passes(&["update", "--from", next.to_str().unwrap()]);
    assert!(
        said.contains("  changed  en/source.json\n  changed  nl/source.json\n"),
        "{said}"
    );
}

#[test]
fn packages_with_a_reader_each_may_share_the_source_around_them() {
    let desk = Desk::new("packages");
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
    let own = "reader/target/release/reader";
    desk.names(&[("nl", own), ("en", own)]);
    desk.install();
    let said = desk.passes(&["test"]);
    for line in ["nl from the root\n", "en from the root\n"] {
        assert!(said.contains(line), "{said}");
    }

    let outside = desk.root.join(own);
    fs::create_dir_all(outside.parent().unwrap()).unwrap();
    for name in ["Cargo.toml", "Cargo.lock", "target/release/reader"] {
        fs::write(desk.root.join("reader").join(name), "").unwrap();
    }
    for (program, says) in [
        ("../../reader/target/release/reader", "outside this Source"),
        ("../nl/../nl/reader/target/release/reader", "Source.toml names"),
    ] {
        desk.names(&[("nl", own), ("en", program)]);
        let said = desk.stops(1, &["test"]);
        assert!(said.contains(says), "{said}");
    }
    assert!(outside.exists());
    assert!(
        desk.stops(2, &["install", "--package", "nl"])
            .contains("share one Source.lock")
    );
}

#[test]
fn check_follows_the_manifest_of_the_core_and_reads_none_itself() {
    let desk = Desk::new("manifest");
    assert!(desk.stops(2, &["manifest"]).contains("isn't installed here"));
    desk.install();
    let path = desk.source.join("Source.toml");
    let good = fs::read_to_string(&path).unwrap();
    assert_eq!(desk.passes(&["manifest"]), good);
    for (text, says) in [
        ("{\"format\": 2}", "format 1 only"),
        ("{\"format\": 1, \"packages\": []}", "names no package"),
        (
            "{\"format\": 1, \"packages\": [{\"path\": \"../x\", \"programs\": []}]}",
            "isn't a folder in this Source",
        ),
        (
            "{\"format\": 1, \"packages\": [{\"path\": \"\", \"programs\": []}]}",
            "isn't a folder in this Source",
        ),
        ("{\"format\": 1, \"packages\": [{\"path\": \".\"}]}", "aren't a list"),
        (
            "{\"format\": 1, \"packages\": [{\"path\": \".\", \"programs\": [\"sh x\"]}]}",
            "aren't a list",
        ),
    ] {
        fs::write(&path, text).unwrap();
        for args in [&["test"][..], &["build"]] {
            let said = desk.stops(2, args);
            assert!(said.contains(says), "{said}");
        }
    }
    fs::remove_file(&path).unwrap();
    for args in [&["manifest"][..], &["test"], &["build"], &["reader"]] {
        assert_eq!(desk.stops(1, args), "Source.toml is missing\n");
    }

    // A real core refuses the whole Source for one bad member, and names it.
    let names = "wrong_member\tpackages/en\tit has no Source.toml";
    let core = CORE.replace("cat Source.toml ;;", &format!("printf '{names}\\n' >&2; exit 1 ;;"));
    fs::write(&path, good).unwrap();
    let strict = desk.release("1.1.0", &core);
    fs::copy(strict.join("Source.lock"), desk.source.join("Source.lock")).unwrap();
    desk.passes(&["install", "--from", "../source-core-1.1.0"]);
    let before = tree(&desk.source);
    for args in [&["test"][..], &["build"]] {
        assert_eq!(desk.stops(1, args), format!("{names}\n"));
    }
    assert_eq!(tree(&desk.source), before);
}
