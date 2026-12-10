//! `jatayu pair` against a vault `jatayu serve` is serving: the link comes
//! from the serving process, over its control socket, and the command opens
//! no vault of its own.

#![cfg(unix)]

use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

/// `jatayu` in a home of its own, so nothing from this machine's folders --
/// its last vault, its runtime directory, a real app's control socket --
/// leaks in or is touched.
fn jatayu(home: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_jatayu"));
    cmd.args(args)
        .env_remove("JATAYU_ROOT")
        .env_remove("JATAYU_RUNTIME")
        .env_remove("JATAYU_PASSWORD")
        .env_remove("JATAYU_VAULT")
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("XDG_DATA_HOME", home.join(".local/share"))
        .env("XDG_RUNTIME_DIR", home.join("run"));
    cmd
}

fn said(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

/// Kills the server however the test ends.
struct Serving(std::process::Child);

impl Drop for Serving {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn a_link_comes_from_the_process_serving_the_vault() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let run = home.join("run");
    std::fs::create_dir_all(&run).unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let vault = dir.path().join("vault");
    let vault = vault.to_str().unwrap();

    let init = jatayu(&home, &["-C", vault, "init", "--name", "Served"])
        .env("JATAYU_PASSWORD", "a test password here")
        .output()
        .unwrap();
    assert!(init.status.success(), "{}", said(&init));

    // Nothing serving it yet: said so, and nothing opened.
    let none = jatayu(&home, &["-C", vault, "pair"]).output().unwrap();
    assert!(!none.status.success());
    assert!(said(&none).contains("nothing is serving"), "{}", said(&none));

    let mut child = jatayu(&home, &["-C", vault, "serve", "--listen", "127.0.0.1", "--port", "0"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let stdout = child.stdout.take().unwrap();
    let _serving = Serving(child);

    // `Serving Served on 127.0.0.1:NNNN` once it is up, and the control
    // socket is started before that line is printed.
    let (lines, address) = {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut seen = Vec::new();
        let mut address = None;
        while Instant::now() < deadline && address.is_none() {
            if let Ok(line) = rx.recv_timeout(Duration::from_millis(200)) {
                if let Some(at) = line.strip_prefix("Serving Served on ") {
                    address = Some(at.trim().to_string());
                }
                seen.push(line);
            }
        }
        (seen, address)
    };
    let address = address.unwrap_or_else(|| panic!("the server never said it was up: {lines:?}"));

    let out = jatayu(&home, &["-C", vault, "pair", "--link-only"]).output().unwrap();
    assert!(out.status.success(), "{}", said(&out));
    let link = String::from_utf8_lossy(&out.stdout).trim().to_string();
    assert!(link.starts_with("jatayu://pair?"), "{link}");
    let invite = jatayu_server::pairing::parse(&link).unwrap();
    assert_eq!(invite.host, address, "a listener on one address is reached at it");
    assert!(!invite.fingerprint.is_empty() && !invite.code.is_empty());

    // A name the other device can reach instead, given the server's port.
    let port = address.rsplit(':').next().unwrap();
    let out = jatayu(&home, &["-C", vault, "pair", "--link-only", "--host", "box.tail1234.ts.net"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", said(&out));
    let link = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let named = jatayu_server::pairing::parse(&link).unwrap();
    assert_eq!(named.host, format!("box.tail1234.ts.net:{port}"));
    assert_ne!(named.code, invite.code, "each link is a fresh code");

    // With the QR code and the note, by default.
    let out = jatayu(&home, &["-C", vault, "pair"]).output().unwrap();
    assert!(out.status.success(), "{}", said(&out));
    assert!(said(&out).contains("password"), "{}", said(&out));
}

#[test]
fn a_person_on_a_shared_server_needs_it_running() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let root = dir.path().join("server");
    let out = jatayu(&home, &["pair", "--user", "ada", "--root", root.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(said(&out).contains("no server is running"), "{}", said(&out));
}

#[test]
fn a_shared_servers_root_without_a_person_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let root = dir.path().join("server");
    let out = jatayu(&home, &["pair", "--root", root.to_str().unwrap()]).output().unwrap();
    assert!(!out.status.success());
    assert!(said(&out).contains("--user"), "{}", said(&out));
}
