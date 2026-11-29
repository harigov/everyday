//! The command line's side of a server holding several people's vaults,
//! as far as it can be checked without one running: what is refused before
//! anything starts, and what the verbs say with no server to talk to.

#![cfg(unix)]

use std::process::{Command, Output};

/// `jatayu` with nothing from this machine's own settings leaking in.
fn jatayu(args: &[&str]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_jatayu"));
    cmd.args(args)
        .env_remove("JATAYU_ROOT")
        .env_remove("JATAYU_RUNTIME")
        .env_remove("JATAYU_PASSWORD")
        .env_remove("JATAYU_VAULT");
    cmd
}

fn said(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

#[test]
fn a_multi_user_server_needs_a_root() {
    let out = jatayu(&["serve", "--multi-user"]).output().unwrap();
    assert!(!out.status.success());
    assert!(said(&out).contains("--root"), "{}", said(&out));
}

#[test]
fn pairing_and_the_keychain_mean_nothing_on_a_multi_user_server() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap();
    for flag in ["--pair", "--keychain"] {
        let out = jatayu(&["serve", "--multi-user", "--root", root, flag]).output().unwrap();
        assert!(!out.status.success(), "{flag}");
        assert!(said(&out).contains(flag), "{flag}: {}", said(&out));
    }
}

#[test]
fn a_bad_sign_in_name_is_refused_before_anything_is_touched() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("server");
    let out = jatayu(&["users", "add", "Not A Handle", "--root", root.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(said(&out).contains("sign-in name"), "{}", said(&out));
    assert!(!root.exists(), "a refused invitation made a directory");
}

#[test]
fn the_verbs_say_there_is_no_server_state_rather_than_making_some() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("nothing-here");
    let out = jatayu(&["users", "list", "--root", root.to_str().unwrap()]).output().unwrap();
    assert!(!out.status.success());
    assert!(said(&out).contains("no server state"), "{}", said(&out));
    assert!(!root.exists());
}

#[test]
fn unlocking_the_system_vault_needs_a_running_server() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_str().unwrap();
    let out = jatayu(&["admin", "unlock", "--root", root])
        .env("JATAYU_PASSWORD", "a passphrase")
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(said(&out).contains("not running"), "{}", said(&out));
}
