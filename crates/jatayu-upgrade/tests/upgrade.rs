//! End to end: the built `jatayu-upgrade` binary upgrades the checked-in
//! format-1 fixtures (made by the pre-1.0 code, schema 40), and the shipped
//! 1.0 code reads the result.
//!
//! Every test works on a copy in a temp directory; the checked-in fixture is
//! never opened. The tool is exercised as a user runs it -- through its
//! command line -- because its modules are not a library.

#[path = "../../jatayu-vault/tests/support/dump.rs"]
mod dump;

use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const PASSWORD: &str = "fixture-vault-password";

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/format1").join(name)
}

/// A fresh copy of a fixture vault at `<tmp>/vault`.
fn copy_of(name: &str) -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let vault = tmp.path().join("vault");
    jatayu_core::fsutil::copy_tree(&fixture(name), &vault).unwrap();
    (tmp, vault)
}

fn tool(args: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_jatayu-upgrade"));
    cmd.args(args).env_remove("FIXPW");
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd.output().expect("the tool starts")
}

fn text(o: &Output) -> String {
    format!("{}\n{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

fn ok(o: Output) -> String {
    assert!(o.status.success(), "the tool failed:\n{}", text(&o));
    text(&o)
}

fn s(p: &Path) -> &str {
    p.to_str().unwrap()
}

/// Every file under `root`, by path relative to it, with its bytes (the
/// lock file excluded: the tool takes the vault's lock, as the app does).
fn tree(root: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(dir: &Path, root: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let e = e.unwrap();
            let path = e.path();
            if path.is_dir() {
                walk(&path, root, out);
            } else if path.file_name().is_some_and(|n| n == "vault.lock") {
                // The lock the tool holds while it works; it holds no data.
            } else {
                let rel = path.strip_prefix(root).unwrap().to_string_lossy().into_owned();
                out.insert(rel, std::fs::read(&path).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, root, &mut out);
    out
}

/// `a` and `b` hold the same files with the same bytes.
fn assert_same_tree(a: &Path, b: &Path, what: &str) {
    let (x, y) = (tree(a), tree(b));
    let names = |t: &BTreeMap<String, Vec<u8>>| t.keys().cloned().collect::<Vec<_>>();
    assert_eq!(names(&x), names(&y), "{what}: the same files");
    for (name, bytes) in &x {
        assert!(bytes == &y[name], "{what}: {name} differs");
    }
}

/// What differs between two dumps, by record: empty when they are the same.
fn diff_dumps(expected: &str, actual: &str) -> Vec<String> {
    let parse = |t: &str| -> BTreeMap<(String, String), Value> {
        let doc: Vec<Value> = serde_json::from_str(t).expect("a dump is a JSON array");
        doc.into_iter()
            .map(|r| {
                (
                    (
                        r["kind"].as_str().unwrap().to_string(),
                        r["id"].as_str().unwrap().to_string(),
                    ),
                    r["record"].clone(),
                )
            })
            .collect()
    };
    let (e, a) = (parse(expected), parse(actual));
    let mut out = Vec::new();
    for (k, v) in &e {
        match a.get(k) {
            None => out.push(format!("missing {}/{}", k.0, k.1)),
            Some(w) => {
                let mut here = Vec::new();
                differences("", v, w, &mut here);
                out.extend(here.into_iter().map(|d| format!("{}/{} differs: {d}", k.0, k.1)));
            }
        }
    }
    for k in a.keys().filter(|k| !e.contains_key(*k)) {
        out.push(format!("extra {}/{}", k.0, k.1));
    }
    out
}

/// Every place two JSON values differ, as `/path: what`.
fn differences(path: &str, a: &Value, b: &Value, out: &mut Vec<String>) {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for (k, v) in x {
                match y.get(k) {
                    None => out.push(format!("{path}/{k} missing (was {v})")),
                    Some(w) => differences(&format!("{path}/{k}"), v, w, out),
                }
            }
            for k in y.keys().filter(|k| !x.contains_key(*k)) {
                out.push(format!("{path}/{k} added"));
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (i, (v, w)) in x.iter().zip(y).enumerate() {
                differences(&format!("{path}[{i}]"), v, w, out);
            }
        }
        _ if a != b => out.push(format!("{path}: {a} -> {b}")),
        _ => {}
    }
}

/// Open the upgraded tree with the shipped code and dump it.
fn dump_of(root: &Path, password: Option<&str>) -> String {
    let vault = jatayu_vault::open(root).expect("the shipped code opens the upgraded tree");
    if let Some(p) = password {
        vault.unlock(Some(p)).expect("the password unlocks the upgraded tree");
    }
    let text = dump::dump(&vault);
    vault.lock();
    text
}

/// Dump differences the upgrade is meant to make, by the start of their line.
/// The 1.0 reader no longer carries a field format 1 kept only to remember a
/// one-time move, so the record reads back without it; a rewrite the tool
/// applies on purpose (tracker `target` to `targets`, a starter template's
/// new body) would be listed here with why.
const EXPECTED_CHANGES: &[&str] = &[
    // MeetingSettings dropped `speechMoved`, `templatesMoved` and the old
    // `templates` list (the carry-overs they recorded are deleted from the
    // 1.0 code).
    "meeting_settings/singleton differs: /speechMoved missing",
    "meeting_settings/singleton differs: /templatesMoved missing",
    "meeting_settings/singleton differs: /templates missing (was [])",
];

fn assert_reads_like_the_fixture(root: &Path, name: &str, password: Option<&str>) {
    let golden = std::fs::read_to_string(fixture(&format!("{name}.frozen.json"))).unwrap();
    let diffs: Vec<String> = diff_dumps(&golden, &dump_of(root, password))
        .into_iter()
        .filter(|d| !EXPECTED_CHANGES.iter().any(|c| d.starts_with(c)))
        .collect();
    assert!(
        diffs.is_empty(),
        "the upgraded {name} vault reads back differently:\n{}",
        diffs.join("\n")
    );
}

fn pre_1_0(vault: &Path) -> PathBuf {
    PathBuf::from(format!("{}.pre-1.0", vault.display()))
}

#[test]
fn an_encrypted_vault_upgrades_in_place_and_the_original_is_kept() {
    let (_tmp, vault) = copy_of("encrypted");
    let output = ok(tool(
        &["upgrade", "--vault", s(&vault), "--password-env", "FIXPW"],
        &[("FIXPW", PASSWORD)],
    ));
    assert!(output.to_lowercase().contains("verified"), "the run says it verified:\n{output}");

    // The original is where the tool said, byte for byte.
    assert_same_tree(&pre_1_0(&vault), &fixture("encrypted"), "the kept original");
    assert!(
        !PathBuf::from(format!("{}.upgrade-new", vault.display())).exists(),
        "no half-built tree left behind"
    );

    // The new tree is where the old one was, in format 2.
    let header: Value =
        serde_json::from_slice(&std::fs::read(vault.join("vault.json")).unwrap()).unwrap();
    assert_eq!(header["format"], 2);
    assert_reads_like_the_fixture(&vault, "encrypted", Some(PASSWORD));

    // The wrong password does not open it.
    let again = jatayu_vault::open(&vault).unwrap();
    assert!(again.unlock(Some("not the password")).is_err());
}

#[test]
fn a_plaintext_vault_upgrades_in_place_and_the_original_is_kept() {
    let (_tmp, vault) = copy_of("plaintext");
    let output = ok(tool(&["upgrade", "--vault", s(&vault)], &[]));
    assert!(output.to_lowercase().contains("verified"), "the run says it verified:\n{output}");
    assert_same_tree(&pre_1_0(&vault), &fixture("plaintext"), "the kept original");
    assert_reads_like_the_fixture(&vault, "plaintext", None);
}

#[test]
fn a_dry_run_builds_a_verifiable_tree_and_touches_nothing_else() {
    let (_tmp, vault) = copy_of("encrypted");
    let built = PathBuf::from(format!("{}.upgrade-new", vault.display()));
    ok(tool(
        &["upgrade", "--vault", s(&vault), "--password-env", "FIXPW", "--dry-run"],
        &[("FIXPW", PASSWORD)],
    ));

    assert_same_tree(&vault, &fixture("encrypted"), "the original after a dry run");
    assert!(!pre_1_0(&vault).exists(), "a dry run keeps no `.pre-1.0`: nothing was swapped");
    assert!(built.join("vault.json").is_file(), "the built tree is left for inspection");
    assert_reads_like_the_fixture(&built, "encrypted", Some(PASSWORD));

    // `verify` agrees, on its own.
    let out = ok(tool(
        &["verify", "--vault", s(&vault), "--new", s(&built), "--password-env", "FIXPW"],
        &[("FIXPW", PASSWORD)],
    ));
    assert!(out.contains("verified"), "{out}");
}

#[test]
fn a_dry_run_can_build_somewhere_else() {
    let (tmp, vault) = copy_of("plaintext");
    let to = tmp.path().join("elsewhere");
    ok(tool(&["upgrade", "--vault", s(&vault), "--to", s(&to), "--dry-run"], &[]));
    assert_same_tree(&vault, &fixture("plaintext"), "the original after a dry run");
    assert_reads_like_the_fixture(&to, "plaintext", None);
}

#[test]
fn a_wrong_password_changes_nothing() {
    let (_tmp, vault) = copy_of("encrypted");
    let o =
        tool(&["upgrade", "--vault", s(&vault), "--password-env", "FIXPW"], &[("FIXPW", "wrong")]);
    assert!(!o.status.success(), "a wrong password is refused");
    assert_same_tree(&vault, &fixture("encrypted"), "the original after a refused run");
    assert!(!pre_1_0(&vault).exists());
}

/// A dry-run tree, to damage.
fn built_tree(name: &str, password: Option<&str>) -> (tempfile::TempDir, PathBuf, PathBuf) {
    let (tmp, vault) = copy_of(name);
    let built = tmp.path().join("built");
    let mut args = vec!["upgrade", "--vault", s(&vault), "--to", s(&built), "--dry-run"];
    if password.is_some() {
        args.extend(["--password-env", "FIXPW"]);
    }
    ok(tool(&args, &[("FIXPW", password.unwrap_or(""))]));
    (tmp, vault, built)
}

fn verify_fails(vault: &Path, built: &Path, password: Option<&str>, mention: &str) {
    let mut args = vec!["verify", "--vault", s(vault), "--new", s(built)];
    if password.is_some() {
        args.extend(["--password-env", "FIXPW"]);
    }
    let o = tool(&args, &[("FIXPW", password.unwrap_or(""))]);
    let t = text(&o);
    assert!(!o.status.success(), "verify accepted a damaged tree:\n{t}");
    assert!(t.contains(mention), "verify did not say {mention:?}:\n{t}");
}

#[test]
fn verify_catches_a_flipped_byte_in_a_blob() {
    let (_tmp, vault, built) = built_tree("encrypted", Some(PASSWORD));
    let blob =
        tree(&built.join("store/media")).into_keys().next().expect("the fixture holds a blob");
    let path = built.join("store/media").join(&blob);
    let mut bytes = std::fs::read(&path).unwrap();
    let at = bytes.len() - 5;
    bytes[at] ^= 1;
    std::fs::write(&path, bytes).unwrap();
    verify_fails(&vault, &built, Some(PASSWORD), "blobs");
}

#[test]
fn verify_catches_a_missing_blob() {
    let (_tmp, vault, built) = built_tree("encrypted", Some(PASSWORD));
    let blob = tree(&built.join("store/media")).into_keys().next().unwrap();
    std::fs::remove_file(built.join("store/media").join(&blob)).unwrap();
    verify_fails(&vault, &built, Some(PASSWORD), "blobs");
}

#[test]
fn verify_catches_a_lost_row() {
    let (_tmp, vault, built) = built_tree("plaintext", None);
    let conn = rusqlite::Connection::open(built.join("store/jatayu.db")).unwrap();
    let gone = conn
        .execute("DELETE FROM entries WHERE rowid = (SELECT MIN(rowid) FROM entries)", [])
        .unwrap();
    assert_eq!(gone, 1, "the fixture holds entries");
    drop(conn);
    verify_fails(&vault, &built, None, "entries");
}

#[test]
fn verify_catches_a_changed_value() {
    let (_tmp, vault, built) = built_tree("plaintext", None);
    let conn = rusqlite::Connection::open(built.join("store/jatayu.db")).unwrap();
    // A plaintext vault's "sealed" column is the JSON itself: change a letter.
    let changed = conn
        .execute(
            "UPDATE journals SET data = CAST(REPLACE(CAST(data AS TEXT), 'e', 'E') AS BLOB) WHERE rowid = (SELECT MIN(rowid) FROM journals)",
            [],
        )
        .unwrap();
    assert_eq!(changed, 1);
    drop(conn);
    verify_fails(&vault, &built, None, "journals");
}

#[test]
fn verify_catches_a_header_without_pins() {
    let (_tmp, vault, built) = built_tree("encrypted", Some(PASSWORD));
    let path = built.join("vault.json");
    let mut header: serde_json::Map<String, Value> =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert!(header.remove("pins").is_some(), "an upgraded header pins the old derivations");
    std::fs::write(&path, serde_json::to_vec_pretty(&header).unwrap()).unwrap();
    verify_fails(&vault, &built, Some(PASSWORD), "pins");
}
