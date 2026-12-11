//! A test that keeps every desktop feature going through the front door.
//!
//! The shell holds two things that look alike: `AppState::service()`, the
//! `Service` in this process -- which, while the window looks at a vault on
//! another computer, holds no vault at all -- and `AppState::session()`, which
//! is whichever vault the window is looking at. Reading the first for a
//! feature that should work anywhere is a bug that never shows in a normal
//! run: it reads a closed vault and answers "locked", or an empty list, or
//! zero, only for somebody connected to a server.
//!
//! So `.service()` is for the code that *owns the vault in this process* --
//! opening, creating and locking it, starting the listeners over it -- and for
//! nothing else. Everything else asks the session (`Session::call`, or the
//! methods beside it), or says "only with a vault here" in so many words with
//! `AppState::local_service()`.
//!
//! This reads the sources as text and fails, naming the file and the line,
//! when a call appears where it is not allowed. A new place that needs one is
//! a decision for a person: raise a cap below, with the reason beside it.
//! The same technique `acl.rs` uses to keep the command lists in step.

use std::path::{Path, PathBuf};

/// The files that may call `.service()`, and how many times each.
///
/// Counted as well as listed, so a new shortcut in one of the biggest files
/// is caught as surely as one in a file that was never allowed.
const ALLOWED: &[(&str, usize)] = &[
    // The vault lifecycle: opening it at startup, `create_vault`,
    // `open_vault`, `set_opens_itself` and the keychain, the three listeners
    // over the local vault (`share_start`, `mcp_start`, `web_start`,
    // `mcp_set_destructive`), `ready_to_close`, and `JATAYU_FORCE_REMOTE`'s
    // second service. Every one of them is about the vault this process
    // holds, and refuses or does nothing when the window looks elsewhere.
    ("commands.rs", 12),
    // The scheduler, jobs, supervisor and chat links, started once for the
    // life of the process over the local service -- they run where the vault
    // is, and for a vault on another computer that is the server.
    ("lib.rs", 1),
    // What this device hears and speaks with: a setting of the device's, kept
    // by the service for whichever vault is opened here next, so told to it
    // even while the window looks at another computer's.
    ("device_speech/mod.rs", 1),
];

/// Every `.rs` file under `dir`, with its path relative to `root`.
fn sources(root: &Path, dir: &Path, into: &mut Vec<(String, PathBuf)>) {
    for entry in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())) {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(root, &path, into);
        } else if path.extension().is_some_and(|e| e == "rs") {
            let relative = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            into.push((relative, path));
        }
    }
}

/// The lines of `source` that call `.service()`, as 1-based numbers: not
/// counting a comment, or a call that only a comment goes on to mention.
fn calls(source: &str) -> Vec<usize> {
    source
        .lines()
        .enumerate()
        .filter(|(_, line)| {
            let code = match line.find("//") {
                Some(at) => &line[..at],
                None => line,
            };
            code.contains(".service()")
        })
        .map(|(n, _)| n + 1)
        .collect()
}

#[test]
fn only_the_vault_lifecycle_reads_the_local_service() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&root, &root, &mut files);
    assert!(files.len() > 40, "read only {} source files from {}", files.len(), root.display());

    let mut problems = Vec::new();
    for (relative, path) in &files {
        let text = std::fs::read_to_string(path).unwrap();
        let found = calls(&text);
        let allowed = ALLOWED.iter().find(|(name, _)| name == relative).map(|(_, n)| *n);
        match (found.len(), allowed) {
            (0, _) => {}
            (n, Some(cap)) if n <= cap => {}
            (n, Some(cap)) => problems.push(format!(
                "{relative} calls .service() {n} times (lines {found:?}); {cap} are allowed. If \
                 the new one is not about the vault this process holds, ask the window's \
                 session instead: `state.session().as_session().call(..)`, or \
                 `state.local_service()` where only a vault here makes sense"
            )),
            (_, None) => problems.push(format!(
                "{relative} calls .service() on lines {found:?}. That is the service in this \
                 process, which holds no vault while the window looks at another computer's. \
                 Ask the session instead (`state.session().as_session()`), `state.is_unlocked()` \
                 for a lock check, or `state.local_service()` where only a vault here makes sense"
            )),
        }
    }
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

/// The allowlist names files that are there: a renamed file must not leave a
/// stale entry that would quietly allow a new one of the same name.
#[test]
fn the_allowlist_names_files_that_exist() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    for (name, _) in ALLOWED {
        assert!(root.join(name).is_file(), "{name} is on the allowlist but is not in src/");
    }
}

#[test]
fn the_scan_counts_calls_and_not_the_comments_about_them() {
    let source = "\
let a = state.service().get();
// state.service() in a comment
/// state.service() in a doc comment
let b = app.state::<AppState>().service(); // and a trailing remark
let c = state.local_service();
let d = state.session().as_session();
";
    assert_eq!(calls(source), [1, 4]);
    assert!(calls("").is_empty());
}
