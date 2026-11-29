//! The administrator's routes never reach into a person's vault.
//!
//! "The administrator cannot read anybody's data through any admin screen" is
//! easy to say and easy to break with one convenient line, so it is checked
//! the way `front_door.rs` checks the desktop's door: the source of the admin
//! module is read as text, and any way of opening a person's service, asking
//! it for anything or unlocking a vault fails the build. What an admin route
//! is allowed to do to a running person is look at whether their vault is
//! open and lock it; it may not ask their service to do anything.

use std::path::{Path, PathBuf};

/// What no admin source may contain, and why.
const FORBIDDEN: &[(&str, &str)] = &[
    (".runtime(", "asks the backend to open a person's runtime"),
    ("runtime_for(", "opens a person's vault if it is not up"),
    ("Service::", "builds or reaches a service"),
    (".call(", "asks a service to run a command"),
    ("unlock_with", "opens a vault with a key"),
    ("open_user", "opens a person's folder"),
    (".unlock(", "unlocks a vault"),
    ("authenticate_mcp", "is a way into a person's service"),
];

fn admin_sources() -> Vec<PathBuf> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![src.join("admin.rs")];
    let mut dirs = vec![src.join("admin")];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                files.push(path);
            }
        }
    }
    files
}

/// The code of `text`: no comment lines, and nothing from the first test
/// module on -- tests build their own stand-ins and are not the routes.
fn code_of(text: &str) -> String {
    let before_tests = text.split("#[cfg(test)]").next().unwrap_or(text);
    before_tests
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn the_admin_module_is_found_and_has_routes_in_it() {
    let files = admin_sources();
    let names: Vec<String> =
        files.iter().map(|f| f.file_name().unwrap().to_string_lossy().into_owned()).collect();
    for want in ["admin.rs", "wire.rs", "stats.rs", "models.rs"] {
        assert!(names.iter().any(|n| n == want), "{want} was not scanned: {names:?}");
    }
    let admin = std::fs::read_to_string(&files[0]).unwrap();
    assert!(code_of(&admin).contains("fn admin_router"), "the scan read the wrong thing");
}

#[test]
fn no_admin_source_opens_or_asks_a_persons_service() {
    let mut found = Vec::new();
    for file in admin_sources() {
        let text = std::fs::read_to_string(&file).unwrap();
        let code = code_of(&text);
        for (pattern, why) in FORBIDDEN {
            if code.contains(pattern) {
                found.push(format!("{}: `{pattern}` {why}", file.display()));
            }
        }
    }
    assert!(found.is_empty(), "the admin routes must never reach a vault:\n{}", found.join("\n"));
}

#[test]
fn the_scan_would_catch_what_it_is_for() {
    let bad = "fn x() { let rt = host.runtime(&id).await; rt.service.call(ctx, \"x\", a); }";
    let code = code_of(bad);
    assert!(FORBIDDEN.iter().filter(|(p, _)| code.contains(p)).count() >= 2);
    // Comments and tests are not code.
    let commented =
        "// asks Service::call\nfn x() {}\n#[cfg(test)]\nmod t { fn y() { a.call(1); } }";
    assert!(FORBIDDEN.iter().all(|(p, _)| !code_of(commented).contains(p)));
}
