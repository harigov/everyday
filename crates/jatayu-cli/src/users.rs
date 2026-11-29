//! `jatayu users` and `jatayu admin`: running a server that holds several
//! people's vaults.
//!
//! Everything here is about the *server's* side -- who may sign in, the
//! system vault that holds the shared models, an administrator's token --
//! and none of it reads anybody's vault. What these commands can see is what
//! the directory of people holds: handles, names, states and dates.
//!
//! Each verb is one small request, answered one of two ways. When the server
//! is running it owns the directory and the device list, so the request goes
//! to it over a local socket ([`control_socket`], served by
//! `serve_multi.rs`) and the server also stops the runtime of anybody it
//! switches off. When it is not, the same request is applied to the same
//! files directly ([`apply`] is the one function both ends call, so the two
//! paths cannot disagree about what a verb means).

use crate::args::{AdminCmd, Cli, UsersCmd};
use crate::mcp_pipe::command_error;
use crate::verbs::prompt_password;
use jatayu_core::{Error, Result};
use jatayu_server::Registry;
use jatayu_vault::layout::ServerLayout;
use jatayu_vault::system::SystemVault;
use jatayu_vault::users::{UserDirectory, UserState};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long a person's invitation may be made to last, in days.
const MAX_INVITE_DAYS: u32 = 90;

// ---- where things are ----------------------------------------------------

/// The layout under `--root`, which every verb here needs: a server has no
/// default place to keep several people's vaults, and guessing one would
/// put somebody's data where they did not look.
pub(crate) fn server_layout(root: Option<&Path>, runtime: Option<&Path>) -> Result<ServerLayout> {
    let root = root.ok_or_else(|| {
        Error::Invalid(
            "this needs --root <dir> (or JATAYU_ROOT): the state directory of the server".into(),
        )
    })?;
    let root = std::path::absolute(root).map_err(Error::RawIo)?;
    let runtime = match runtime {
        Some(r) => Some(std::path::absolute(r).map_err(Error::RawIo)?),
        None => None,
    };
    Ok(ServerLayout::new(root, runtime))
}

/// The socket a running server answers these verbs on. Beside the
/// administrator's HTTP socket, in the same owner-only runtime directory.
pub(crate) fn control_socket(layout: &ServerLayout) -> PathBuf {
    layout.admin_socket().with_file_name("control.sock")
}

/// Make the directories a server keeps, owner-only. Idempotent, and safe on a
/// layout that already exists: nothing already there is tightened or moved.
pub(crate) fn ensure_layout(layout: &ServerLayout) -> Result<()> {
    layout.ensure()?;
    jatayu_core::fsutil::create_private_dir(&layout.tls_dir())?;
    if let Some(runtime) = layout.admin_socket().parent() {
        jatayu_core::fsutil::create_private_dir(runtime)?;
    }
    Ok(())
}

// ---- the requests themselves ---------------------------------------------

/// What a person may be called to sign in: lower-case letters, digits and
/// `.`, `_`, `-`, starting with a letter or digit, at most 32 characters.
/// Strict because the handle ends up in links, file names in logs and a
/// sign-in form, and an administrator typing it is the only place it is made.
pub(crate) fn valid_handle(handle: &str) -> bool {
    let mut chars = handle.chars();
    let Some(first) = chars.next() else { return false };
    handle.chars().count() <= 32
        && (first.is_ascii_lowercase() || first.is_ascii_digit())
        && handle
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-'))
}

fn state_word(state: &UserState) -> &'static str {
    match state {
        UserState::Invited { .. } => "invited",
        UserState::Active => "active",
        UserState::Disabled { .. } => "disabled",
    }
}

fn text<'a>(op: &'a Value, key: &str) -> std::result::Result<&'a str, String> {
    op.get(key).and_then(Value::as_str).ok_or_else(|| format!("the request has no {key}"))
}

/// Do one verb against the directory and the device list. The single
/// implementation behind both ways of running a verb.
///
/// Answers are plain JSON and never carry more than the directory holds. An
/// invitation code appears once, in the answer to the invite that made it.
pub(crate) fn apply(
    directory: &UserDirectory,
    registry: &Registry,
    layout: &ServerLayout,
    op: &Value,
) -> std::result::Result<Value, String> {
    let verb = text(op, "op")?;
    let person = |handle: &str| {
        directory
            .by_handle(handle)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("there is nobody called {handle}"))
    };
    match verb {
        "ping" => Ok(json!({})),
        "users" => {
            let mut rows = Vec::new();
            for record in directory.list().map_err(|e| e.to_string())? {
                rows.push(json!({
                    "id": record.id.to_string(),
                    "handle": record.handle,
                    "displayName": record.display_name,
                    "state": state_word(&record.state),
                    "isAdmin": record.is_admin,
                    "lastLogin": record.last_login.map(|t| t.to_string()),
                    "devices": registry.devices_for(&record.id).len(),
                }));
            }
            Ok(Value::Array(rows))
        }
        "invite" => {
            let handle = text(op, "handle")?.trim().to_lowercase();
            if !valid_handle(&handle) {
                return Err(format!(
                    "{handle:?} will not do as a sign-in name: lower-case letters, digits, \
                     '.', '_' and '-', up to 32, starting with a letter or digit"
                ));
            }
            let display = op
                .get("displayName")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .unwrap_or(&handle)
                .to_string();
            let days = op.get("days").and_then(Value::as_u64).unwrap_or(3);
            if days == 0 || days > u64::from(MAX_INVITE_DAYS) {
                return Err(format!("an invitation can last 1 to {MAX_INVITE_DAYS} days"));
            }
            if directory.by_handle(&handle).map_err(|e| e.to_string())?.is_some() {
                return Err(format!("{handle} is already on this server"));
            }
            let invitation = directory
                .invite(&handle, &display, u32::try_from(days).unwrap_or(3))
                .map_err(|e| e.to_string())?;
            Ok(json!({ "user": invitation.user.to_string(), "code": invitation.code }))
        }
        "disable" => {
            let record = person(text(op, "handle")?)?;
            directory.disable(&record.id).map_err(|e| e.to_string())?;
            let revoked = registry.revoke_user(&record.id).map_err(|e| e.message)?;
            Ok(json!({ "devicesRevoked": revoked }))
        }
        "enable" => {
            let record = person(text(op, "handle")?)?;
            directory.enable(&record.id).map_err(|e| e.to_string())?;
            Ok(json!({}))
        }
        "remove" => {
            let record = person(text(op, "handle")?)?;
            // Devices first: a person taken out of the directory whose token
            // still worked would be a door with no room behind it.
            let revoked = registry.revoke_user(&record.id).map_err(|e| e.message)?;
            directory.remove(&record.id).map_err(|e| e.to_string())?;
            Ok(json!({
                "devicesRevoked": revoked,
                "folder": layout.user(&record.id).root.display().to_string(),
            }))
        }
        "token" => {
            let name = op.get("name").and_then(Value::as_str).unwrap_or("command line");
            let (token, device_id) = registry.issue_admin(name).map_err(|e| e.message)?;
            Ok(json!({ "token": token, "deviceId": device_id }))
        }
        other => Err(format!("the server does not know the request {other:?}")),
    }
}

// ---- talking to a running server -----------------------------------------

/// Read a server's answer: `{"ok": true, "data": ...}` or
/// `{"ok": false, "error": "..."}`.
pub(crate) fn parse_reply(text: &str) -> Result<Value> {
    let value: Value = serde_json::from_str(text.trim())
        .map_err(|_| Error::Invalid("the server's answer was not understood".into()))?;
    if value.get("ok").and_then(Value::as_bool) == Some(true) {
        Ok(value.get("data").cloned().unwrap_or(Value::Null))
    } else {
        Err(Error::Invalid(
            value.get("error").and_then(Value::as_str).unwrap_or("the server refused").to_string(),
        ))
    }
}

/// Ask the running server, or `None` when there is none to ask. A socket
/// nobody is listening on (left behind by a server that crashed) is none.
fn ask_server(socket: &Path, request: &Value) -> Option<Result<Value>> {
    use std::os::unix::net::UnixStream;
    let mut stream = match UnixStream::connect(socket) {
        Ok(stream) => stream,
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
            ) =>
        {
            return None;
        }
        Err(e) => {
            return Some(Err(Error::Invalid(format!(
                "could not reach the server at {}: {e}",
                socket.display()
            ))));
        }
    };
    let mut exchange = || -> Result<Value> {
        // Long enough for a passphrase to be stretched on a slow machine.
        stream.set_read_timeout(Some(Duration::from_secs(300)))?;
        stream.set_write_timeout(Some(Duration::from_secs(10)))?;
        let mut line = serde_json::to_string(request)?;
        line.push('\n');
        stream.write_all(line.as_bytes())?;
        let mut reply = String::new();
        (&mut stream).take(1 << 20).read_to_string(&mut reply)?;
        parse_reply(&reply)
    };
    Some(exchange())
}

/// Run one verb: on the server when it is up, on the files when it is not.
fn run(layout: &ServerLayout, op: Value) -> Result<Value> {
    if let Some(answer) = ask_server(&control_socket(layout), &op) {
        return answer;
    }
    if !layout.server_dir().is_dir() {
        return Err(Error::Invalid(format!(
            "there is no server state under {}. Start one with `jatayu serve --multi-user \
             --root {}`, or make the system vault first with `jatayu admin init`.",
            layout.root().display(),
            layout.root().display()
        )));
    }
    let directory = UserDirectory::open(&layout.users_file())?;
    let registry = Registry::open(layout.server_dir().join(jatayu_server::DEVICES_FILE))
        .map_err(command_error)?;
    apply(&directory, &registry, layout, &op).map_err(Error::Invalid)
}

// ---- jatayu users ---------------------------------------------------------

pub(crate) fn users(cli: &Cli, cmd: &UsersCmd) -> Result<()> {
    let layout = server_layout(cli.root.as_deref(), cli.runtime.as_deref())?;
    match cmd {
        UsersCmd::List => {
            let rows = run(&layout, json!({ "op": "users" }))?;
            print!("{}", format_users(&rows));
            Ok(())
        }
        UsersCmd::Add { handle, name, days, host, port, no_tls } => {
            let handle = handle.trim().to_lowercase();
            // Before anything is asked of anybody: a typo is told here.
            if !valid_handle(&handle) {
                return Err(Error::Invalid(format!(
                    "{handle:?} will not do as a sign-in name: lower-case letters, digits, '.', \
                     '_' and '-', up to 32, starting with a letter or digit"
                )));
            }
            let answer = run(
                &layout,
                json!({
                    "op": "invite",
                    "handle": handle,
                    "displayName": name,
                    "days": days,
                }),
            )?;
            let code = answer.get("code").and_then(Value::as_str).unwrap_or_default().to_string();
            let fingerprint = if *no_tls { String::new() } else { tls_fingerprint(&layout) };
            if fingerprint.is_empty() && !*no_tls {
                eprintln!(
                    "warning: this server has not made its certificate yet, so the link pins \
                     nothing. Start the server once and run this again for a link that does."
                );
            }
            let host = match host {
                Some(host) => host_with_port(host, *port),
                None => match jatayu_server::tls::interface_addresses().first() {
                    Some(ip) => host_with_port(&ip.to_string(), *port),
                    None => {
                        eprintln!(
                            "warning: could not find this machine's address; pass --host to \
                             name the one clients reach it at"
                        );
                        host_with_port("127.0.0.1", *port)
                    }
                },
            };
            let link =
                enroll_link(&host, &fingerprint, &code, &handle, crate::serve_multi::SERVER_NAME);
            println!("Invited {handle}. Give them this, once; it is not shown again:");
            println!();
            println!("{}", crate::serve::terminal_qr(&link));
            println!("{link}");
            println!();
            println!("Code: {code}");
            println!(
                "Good for {days} day(s), once. They choose their own password when they join."
            );
            Ok(())
        }
        UsersCmd::Disable { handle } => {
            let answer = run(&layout, json!({ "op": "disable", "handle": handle }))?;
            let n = answer.get("devicesRevoked").and_then(Value::as_u64).unwrap_or(0);
            println!("{handle} cannot sign in; {n} device(s) revoked. Their data is untouched.");
            Ok(())
        }
        UsersCmd::Enable { handle } => {
            run(&layout, json!({ "op": "enable", "handle": handle }))?;
            println!(
                "{handle} can sign in again. Their devices were revoked and must be paired anew."
            );
            Ok(())
        }
        UsersCmd::Remove { handle, yes } => {
            if !yes {
                return Err(Error::Invalid(format!(
                    "this takes {handle} off the server and revokes their devices. Their sealed \
                     files are left where they are. Say it again with --yes."
                )));
            }
            let answer = run(&layout, json!({ "op": "remove", "handle": handle }))?;
            let folder = answer.get("folder").and_then(Value::as_str).unwrap_or_default();
            println!("{handle} is off the server. Their sealed data is still in {folder};");
            println!("nothing was deleted. Remove that folder by hand when you are sure.");
            Ok(())
        }
    }
}

/// The list as a table.
pub(crate) fn format_users(rows: &Value) -> String {
    let Some(rows) = rows.as_array().filter(|r| !r.is_empty()) else {
        return "Nobody yet. Invite somebody with `jatayu users add <handle>`.\n".to_string();
    };
    let field = |row: &Value, key: &str| -> String {
        row.get(key).and_then(Value::as_str).unwrap_or("-").to_string()
    };
    let width = |key: &str, head: &str| -> usize {
        rows.iter().map(|r| field(r, key).chars().count()).chain([head.len()]).max().unwrap_or(0)
    };
    let (wh, wn, ws) =
        (width("handle", "HANDLE"), width("displayName", "NAME"), width("state", "STATE"));
    let mut out =
        format!("{:wh$}  {:wn$}  {:ws$}  DEVICES  LAST SIGN-IN\n", "HANDLE", "NAME", "STATE");
    for row in rows {
        let admin =
            if row.get("isAdmin").and_then(Value::as_bool) == Some(true) { " (admin)" } else { "" };
        let devices = row.get("devices").and_then(Value::as_u64).unwrap_or(0);
        out.push_str(&format!(
            "{:wh$}  {:wn$}  {:ws$}  {:7}  {}{}\n",
            field(row, "handle"),
            field(row, "displayName"),
            field(row, "state"),
            devices,
            field(row, "lastLogin"),
            admin,
        ));
    }
    out
}

/// The certificate fingerprint the server will present, read from the file
/// it keeps, so a link can be made with no server running. Empty when there
/// is no certificate yet.
fn tls_fingerprint(layout: &ServerLayout) -> String {
    std::fs::read_to_string(layout.tls_dir().join(jatayu_server::tls::CERT_FILE))
        .ok()
        .and_then(|pem| jatayu_server::tls::pem_to_der(&pem).ok())
        .map(|der| jatayu_server::tls::fingerprint_of(&der))
        .unwrap_or_default()
}

/// `raw` as `host:port`: left alone when it already says a port, otherwise
/// given `port`. A bare IPv6 address is bracketed first.
pub(crate) fn host_with_port(raw: &str, port: u16) -> String {
    let raw = raw.trim();
    if raw.parse::<std::net::SocketAddr>().is_ok() {
        return raw.to_string();
    }
    if let Ok(ip) = raw.parse::<std::net::IpAddr>() {
        return std::net::SocketAddr::new(ip, port).to_string();
    }
    // A name: it names a port only if it has a colon (and a name has no
    // other reason to).
    if raw.contains(':') { raw.to_string() } else { format!("{raw}:{port}") }
}

/// The link somebody opens to join: where to dial, the certificate to pin,
/// the one-time code and the name they were invited as, in the same
/// percent-encoding a pairing link uses.
pub(crate) fn enroll_link(
    host: &str,
    fingerprint: &str,
    code: &str,
    user: &str,
    server_name: &str,
) -> String {
    let mut link = format!("jatayu://enroll?host={}", percent_encode(host));
    if !fingerprint.is_empty() {
        link.push_str(&format!("&fp={}", percent_encode(fingerprint)));
    }
    link.push_str(&format!("&code={}", percent_encode(code)));
    link.push_str(&format!("&user={}", percent_encode(user)));
    link.push_str(&format!("&name={}", percent_encode(server_name)));
    link
}

fn percent_encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b':' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

// ---- jatayu admin ---------------------------------------------------------

/// The administrator's passphrase: `--password` / `JATAYU_PASSWORD` when
/// given, otherwise asked for (twice when it is being chosen).
fn passphrase(cli: &Cli, prompt: &str, confirm: bool) -> Result<String> {
    if let Some(p) = cli.password.clone() {
        return Ok(p);
    }
    let first = prompt_password(prompt)?;
    if confirm {
        let again = prompt_password("Repeat it: ")?;
        if first != again {
            return Err(Error::Invalid("the two passphrases do not match".into()));
        }
    }
    Ok(first)
}

pub(crate) fn admin(cli: &Cli, cmd: &AdminCmd) -> Result<()> {
    let layout = server_layout(cli.root.as_deref(), cli.runtime.as_deref())?;
    match cmd {
        AdminCmd::Init { adopt, handle, name } => {
            ensure_layout(&layout)?;
            if jatayu_vault::exists(&layout.system_vault()) {
                println!("The system vault is already there; it was left alone.");
            } else {
                let pass = passphrase(cli, "Choose the administrator's passphrase: ", true)?;
                jatayu_vault::validate_password(&pass)?;
                let system = SystemVault::create(&layout, &pass)?;
                drop(system);
                println!("Made the system vault in {}.", layout.system_vault().display());
                println!(
                    "It holds the shared models and keys, and nobody's own data. There is no \
                     way to recover its passphrase."
                );
            }
            if let Some(path) = adopt {
                adopt_vault(&layout, path, handle.as_deref(), name.as_deref())?;
            }
            println!();
            println!(
                "Start (or restart) the server with `jatayu serve --multi-user --root {}`,",
                layout.root().display()
            );
            println!(
                "then `jatayu admin unlock`. To have it open by itself at boot, see `jatayu admin export-key`."
            );
            Ok(())
        }
        AdminCmd::Unlock => {
            let pass = passphrase(cli, "System vault passphrase: ", false)?;
            match ask_server(
                &control_socket(&layout),
                &json!({ "op": "unlock", "passphrase": pass }),
            ) {
                None => Err(Error::Invalid(
                    "the server is not running, so there is nothing to unlock: start it first"
                        .into(),
                )),
                Some(answer) => {
                    answer?;
                    println!(
                        "The system vault is unlocked: shared models, backups and sign-in with Gmail work now."
                    );
                    Ok(())
                }
            }
        }
        AdminCmd::ExportKey => {
            let pass = passphrase(cli, "System vault passphrase: ", false)?;
            let system = SystemVault::open(&layout)?;
            let key = system.export_key(&pass)?;
            eprintln!(
                "This is the system vault's data key. Anybody who holds it opens the system \
                 vault: pipe it into `systemd-creds encrypt --name={} - <file>` and keep it \
                 nowhere else.",
                jatayu_vault::system::CREDENTIAL_NAME
            );
            println!("{}", key.as_str());
            Ok(())
        }
        AdminCmd::Token { name } => {
            let answer = run(&layout, json!({ "op": "token", "name": name }))?;
            let token = answer.get("token").and_then(Value::as_str).unwrap_or_default();
            eprintln!(
                "An administrator's token reaches the admin routes only -- never anybody's \
                 vault. It is shown once."
            );
            println!("{token}");
            Ok(())
        }
    }
}

/// Make an existing vault the server's first person and administrator, in
/// place: the directory names it, and a link at the place a person's vault
/// lives points to it. Nothing is copied or moved, so the original stays
/// where it was and opens as before.
fn adopt_vault(
    layout: &ServerLayout,
    path: &Path,
    handle: Option<&str>,
    name: Option<&str>,
) -> Result<()> {
    // The server owns the directory while it runs, and two writers of one
    // file lose each other's changes.
    if ask_server(&control_socket(layout), &json!({ "op": "ping" })).is_some() {
        return Err(Error::Invalid(
            "the server is running; stop it before adopting a vault, then start it again".into(),
        ));
    }
    let source = std::fs::canonicalize(path).map_err(|e| Error::io(path, e))?;
    if !jatayu_vault::exists(&source) {
        return Err(Error::NoVault(source));
    }
    let vault = jatayu_vault::open_dormant(&source)?;
    if !vault.is_encrypted() {
        return Err(Error::Invalid(
            "that vault is not encrypted. A server holds only vaults sealed under their own \
             password: make a new one with `jatayu init`, or import into one."
                .into(),
        ));
    }
    let display = name.map(str::to_string).unwrap_or_else(|| vault.name());
    let vault_id = vault.vault_id();
    drop(vault);

    let handle = handle
        .map(str::to_string)
        .or_else(|| std::env::var("USER").ok())
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    if !valid_handle(&handle) {
        return Err(Error::Invalid(
            "say what they sign in as with --handle: lower-case letters, digits, '.', '_' and '-'"
                .into(),
        ));
    }

    let directory = UserDirectory::open(&layout.users_file())?;
    let record = directory.adopt(&handle, &display, vault_id, true)?;
    let target = layout.user(&record.id);
    let linked = (|| -> Result<()> {
        jatayu_core::fsutil::create_private_dir(&target.root)?;
        std::os::unix::fs::symlink(&source, &target.vault).map_err(|e| Error::io(&target.vault, e))
    })();
    if let Err(e) = linked {
        // Not left half-adopted: a person in the directory with no vault
        // behind them would fail at their first sign-in.
        let _ = directory.remove(&record.id);
        return Err(e);
    }
    println!(
        "{handle} ({display}) is now on this server as its administrator, using {} in place.",
        source.display()
    );
    println!("They sign in with that vault's own password.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handle_is_lower_case_and_plain() {
        for ok in ["alice", "a", "bob.smith", "kid_2", "x-y", "9lives"] {
            assert!(valid_handle(ok), "{ok}");
        }
        for bad in ["", "Alice", "-a", ".a", "_a", "a b", "a/b", "ål"] {
            assert!(!valid_handle(bad), "{bad:?}");
        }
        assert!(!valid_handle(&"a".repeat(33)));
        assert!(valid_handle(&"a".repeat(32)));
    }

    #[test]
    fn a_host_gets_a_port_only_when_it_has_none() {
        assert_eq!(host_with_port("10.0.0.5", 7397), "10.0.0.5:7397");
        assert_eq!(host_with_port("10.0.0.5:9000", 7397), "10.0.0.5:9000");
        assert_eq!(host_with_port("box.tail.ts.net", 7397), "box.tail.ts.net:7397");
        assert_eq!(host_with_port("box.tail.ts.net:443", 7397), "box.tail.ts.net:443");
        assert_eq!(host_with_port("::1", 7397), "[::1]:7397");
        assert_eq!(host_with_port(" 10.0.0.5 ", 1), "10.0.0.5:1");
    }

    #[test]
    fn an_enrollment_link_carries_everything_and_encodes_it() {
        let link = enroll_link("10.0.0.5:7397", "ab12", "CODE 1/2", "alice", "Jatayu server");
        assert_eq!(
            link,
            "jatayu://enroll?host=10.0.0.5:7397&fp=ab12&code=CODE%201%2F2&user=alice&name=Jatayu%20server"
        );
        // No certificate to pin: the field is left out, not left empty.
        let plain = enroll_link("h:1", "", "c", "u", "n");
        assert!(!plain.contains("fp="), "{plain}");
    }

    #[test]
    fn a_reply_is_its_data_or_its_error() {
        let ok = parse_reply("{\"ok\":true,\"data\":{\"a\":1}}\n").unwrap();
        assert_eq!(ok["a"], 1);
        assert!(parse_reply("{\"ok\":true}").unwrap().is_null());
        let err = parse_reply("{\"ok\":false,\"error\":\"no such person\"}").unwrap_err();
        assert!(err.to_string().contains("no such person"), "{err}");
        assert!(parse_reply("not json").is_err());
        assert!(parse_reply("{\"ok\":false}").is_err());
    }

    #[test]
    fn the_list_is_a_table_and_an_empty_one_says_how_to_start() {
        assert!(format_users(&json!([])).contains("jatayu users add"));
        let table = format_users(&json!([
            { "handle": "alice", "displayName": "Alice", "state": "active",
              "isAdmin": true, "lastLogin": "2026-11-29T10:00:00Z", "devices": 2 },
            { "handle": "bob", "displayName": "Bob", "state": "invited",
              "isAdmin": false, "lastLogin": null, "devices": 0 },
        ]));
        let lines: Vec<&str> = table.lines().collect();
        assert_eq!(lines.len(), 3, "{table}");
        assert!(lines[0].starts_with("HANDLE"));
        assert!(lines[1].contains("alice") && lines[1].contains("(admin)"));
        assert!(lines[2].contains("bob") && lines[2].contains("invited"));
    }

    #[test]
    fn the_control_socket_sits_beside_the_admin_socket() {
        let layout = ServerLayout::new("/srv/jatayu", Some("/run/jatayu".into()));
        assert_eq!(control_socket(&layout), PathBuf::from("/run/jatayu/control.sock"));
        let default = ServerLayout::new("/srv/jatayu", None);
        assert_eq!(control_socket(&default), PathBuf::from("/srv/jatayu/run/control.sock"));
    }

    #[test]
    fn a_verb_without_a_root_says_so() {
        let err = server_layout(None, None).unwrap_err();
        assert!(err.to_string().contains("--root"), "{err}");
    }
}
