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

use crate::args::{AdminCmd, Cli, LimitFlags, UsersCmd};
use crate::mcp_pipe::command_error;
use crate::verbs::prompt_password;
use jatayu_core::id::UserId;
use jatayu_core::usage::Caps;
use jatayu_core::{Error, Result};
use jatayu_server::Registry;
use jatayu_vault::layout::ServerLayout;
use jatayu_vault::system::SystemVault;
use jatayu_vault::usage::UsageLedger;
use jatayu_vault::users::{UserDirectory, UserState};
use serde_json::{Value, json};
use std::collections::HashMap;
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
    // Not guessed from the environment: the administrator's verbs, run from
    // any shell, must find the same sockets the server made. `--runtime`
    // names memory-backed storage (systemd's `RuntimeDirectory`), and the
    // server warns at start when its scratch would reach the disk instead.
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
    // One rule for a handle, the directory's own.
    jatayu_vault::users::valid_handle(handle)
}

fn state_word(state: &UserState) -> &'static str {
    match state {
        UserState::Invited { .. } => "invited",
        UserState::Active => "active",
        UserState::Disabled { .. } => "disabled",
    }
}

pub(crate) fn text<'a>(op: &'a Value, key: &str) -> std::result::Result<&'a str, String> {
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
pub(crate) fn ask_server(socket: &Path, request: &Value) -> Option<Result<Value>> {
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
    // What is counted and capped is the ledger's, and with no server running
    // nobody else is writing it: open it here, and it writes what it changed
    // before it is dropped.
    if matches!(op.get("op").and_then(Value::as_str), Some("usage" | "limits")) {
        let ledger = UsageLedger::open(layout)?;
        let answer = apply_ledger(&ledger, &directory, &op).map_err(Error::Invalid)?;
        ledger.flush()?;
        return Ok(answer);
    }
    let registry = Registry::open(layout.server_dir().join(jatayu_server::DEVICES_FILE))
        .map_err(command_error)?;
    apply(&directory, &registry, layout, &op).map_err(Error::Invalid)
}

/// What the answer to `jatayu users usage` and `limits` need of the ledger
/// and the directory: the one function the running server and the offline
/// path both call, as [`apply`] is for the directory's verbs.
///
/// Counts only. The ledger holds ids; the directory is what puts a handle to
/// each, so a person who has since been removed reads as `(removed)`.
pub(crate) fn apply_ledger(
    ledger: &UsageLedger,
    directory: &UserDirectory,
    op: &Value,
) -> std::result::Result<Value, String> {
    let es = |e: Error| e.to_string();
    let people: HashMap<UserId, (String, String)> = directory
        .list()
        .map_err(es)?
        .into_iter()
        .map(|r| (r.id, (r.handle, r.display_name)))
        .collect();
    let name_of = |id: &UserId| -> (String, String) {
        people.get(id).cloned().unwrap_or_else(|| ("(removed)".to_string(), String::new()))
    };
    match text(op, "op")? {
        "usage" => {
            let month = op.get("month").and_then(Value::as_str).map(str::to_string);
            if let Some(month) = &month
                && !valid_month(month)
            {
                return Err(format!("{month:?} is not a month: write it as YYYY-MM"));
            }
            let mut rows = ledger.report(month.as_deref()).map_err(es)?;
            let shown = rows
                .first()
                .map(|p| (p.month.clone(), p.resets_at.clone()))
                .or_else(|| month.clone().map(|m| (m, String::new())))
                .unwrap_or_else(|| {
                    (jiff::Timestamp::now().strftime("%Y-%m").to_string(), String::new())
                });
            // By handle, so the table reads the same every time.
            rows.sort_by_key(|p| name_of(&p.who).0);
            let people_json: Vec<Value> = rows
                .iter()
                .map(|p| {
                    let (handle, display) = name_of(&p.who);
                    json!({
                        "handle": handle,
                        "displayName": display,
                        "overridden": p.overridden,
                        "caps": p.caps,
                        "kinds": p.kinds,
                        "total": p.total,
                    })
                })
                .collect();
            Ok(json!({ "month": shown.0, "resetsAt": shown.1, "people": people_json }))
        }
        "limits" => {
            let who = match op.get("handle").and_then(Value::as_str) {
                Some(handle) => Some(
                    directory
                        .by_handle(handle)
                        .map_err(es)?
                        .ok_or_else(|| format!("there is nobody called {handle}"))?
                        .id,
                ),
                None => None,
            };
            let clear = op.get("clear").and_then(Value::as_bool).unwrap_or(false);
            match op.get("caps").filter(|c| !c.is_null()) {
                Some(caps) => {
                    let caps: Caps = serde_json::from_value(caps.clone())
                        .map_err(|e| format!("those limits were not understood ({e})"))?;
                    let saved = match &who {
                        Some(id) => ledger.set_person(id, Some(caps)),
                        None => ledger.set_default(caps),
                    };
                    saved.map_err(es)?;
                }
                None if clear => match &who {
                    Some(id) => ledger.set_person(id, None).map_err(es)?,
                    None => ledger.set_default(Caps::default()).map_err(es)?,
                },
                None => {}
            }
            let limits = ledger.limits();
            let mut own: Vec<Value> = limits
                .people
                .iter()
                .map(|(id, caps)| json!({ "handle": name_of(id).0, "caps": caps }))
                .collect();
            own.sort_by_key(|v| v["handle"].as_str().unwrap_or_default().to_string());
            let mut answer = json!({ "default": limits.default, "people": own });
            if let Some(id) = &who {
                answer["handle"] = json!(name_of(id).0);
                answer["caps"] = json!(ledger.caps_for(id));
                answer["overridden"] = json!(ledger.is_overridden(id));
            }
            Ok(answer)
        }
        other => Err(format!("the server does not know the request {other:?}")),
    }
}

/// `YYYY-MM`, month one to twelve.
fn valid_month(month: &str) -> bool {
    let bytes = month.as_bytes();
    bytes.len() == 7
        && bytes[4] == b'-'
        && bytes[..4].iter().all(u8::is_ascii_digit)
        && bytes[5..].iter().all(u8::is_ascii_digit)
        && matches!(
            &month[5..],
            "01" | "02" | "03" | "04" | "05" | "06" | "07" | "08" | "09" | "10" | "11" | "12"
        )
}

/// The caps a `users limits` names, as the ledger's JSON (camelCase), with
/// speech in the seconds the ledger counts. Only what was named: the rest of
/// the record is left out and so unlimited.
pub(crate) fn caps_value(flags: &LimitFlags) -> Value {
    let mut caps = serde_json::Map::new();
    for (key, value) in [
        ("largeUnits", flags.large),
        ("mediumUnits", flags.medium),
        ("smallUnits", flags.small),
        ("heavyUnits", flags.heavy),
        ("decisionRequests", flags.decisions),
        ("speechSeconds", flags.speech_min.map(|m| m.saturating_mul(60))),
        ("voiceChars", flags.voice_chars),
        ("images", flags.images),
    ] {
        if let Some(value) = value {
            caps.insert(key.to_string(), json!(value));
        }
    }
    Value::Object(caps)
}

/// A count with thousands separated: `1,234,567`.
pub(crate) fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A set of caps in a line: `large 5,000,000 tokens, speech 120 minutes`, or
/// `no limits`.
pub(crate) fn format_caps(caps: &Value) -> String {
    const ROWS: [(&str, &str, &str); 8] = [
        ("largeUnits", "large", "tokens"),
        ("mediumUnits", "medium", "tokens"),
        ("smallUnits", "small", "tokens"),
        ("heavyUnits", "heavy", "tokens"),
        ("decisionRequests", "decisions", "requests"),
        ("speechSeconds", "speech", "minutes"),
        ("voiceChars", "voice", "characters"),
        ("images", "images", "pictures"),
    ];
    let parts: Vec<String> = ROWS
        .iter()
        .filter_map(|(key, name, unit)| {
            let n = caps.get(*key).and_then(Value::as_u64)?;
            let n = if *key == "speechSeconds" { n / 60 } else { n };
            Some(format!("{name} {} {unit}", grouped(n)))
        })
        .collect();
    if parts.is_empty() { "no limits".to_string() } else { parts.join(", ") }
}

/// The month's use as a table, person by person, only what was used or has a
/// limit.
pub(crate) fn format_usage(answer: &Value) -> String {
    let month = answer.get("month").and_then(Value::as_str).unwrap_or("this month");
    let mut out = format!("Use of the shared models, {month}");
    match answer.get("resetsAt").and_then(Value::as_str).filter(|r| !r.is_empty()) {
        Some(resets) => out.push_str(&format!(" (limits start again {resets})\n")),
        None => out.push('\n'),
    }
    let Some(people) = answer.get("people").and_then(Value::as_array).filter(|p| !p.is_empty())
    else {
        out.push_str("Nobody has used them yet.\n");
        return out;
    };
    for person in people {
        let handle = person.get("handle").and_then(Value::as_str).unwrap_or("?");
        let display = person.get("displayName").and_then(Value::as_str).unwrap_or_default();
        let own = person.get("overridden").and_then(Value::as_bool).unwrap_or(false);
        out.push_str(&format!(
            "\n{handle}{}{}\n",
            if display.is_empty() || display == handle {
                String::new()
            } else {
                format!(" ({display})")
            },
            if own { "  [own limits]" } else { "" },
        ));
        let mut any = false;
        for kind in person.get("kinds").and_then(Value::as_array).into_iter().flatten() {
            let used = kind.get("used").and_then(Value::as_u64).unwrap_or(0);
            let cap = kind.get("cap").and_then(Value::as_u64);
            if used == 0 && cap.is_none() {
                continue;
            }
            any = true;
            let metric = kind.get("metric").and_then(Value::as_str).unwrap_or_default();
            let label = if metric == "heavy" {
                "heavy"
            } else {
                kind.get("kind").and_then(Value::as_str).unwrap_or("?")
            };
            let word = match metric {
                "units" => "tokens",
                "heavy" => "tokens at top effort",
                "requests" => "requests",
                "seconds" => "seconds",
                "chars" => "characters",
                "images" => "pictures",
                _ => "",
            };
            let against = match cap {
                Some(0) => " of 0 (none allowed)".to_string(),
                Some(c) => format!(" of {} ({}%)", grouped(c), used.saturating_mul(100) / c),
                None => String::new(),
            };
            out.push_str(&format!("  {label:9} {} {word}{against}\n", grouped(used)));
        }
        if !any {
            out.push_str("  nothing yet\n");
        }
    }
    out
}

/// The caps in force, as `limits` answers them.
pub(crate) fn format_limits(answer: &Value) -> String {
    let mut out = String::new();
    if let Some(handle) = answer.get("handle").and_then(Value::as_str) {
        let own = answer.get("overridden").and_then(Value::as_bool).unwrap_or(false);
        let caps = answer.get("caps").map(format_caps).unwrap_or_default();
        out.push_str(&format!("{handle}: {caps}{}\n", if own { "" } else { " (the default)" }));
        return out;
    }
    let default = answer.get("default").map(format_caps).unwrap_or_default();
    out.push_str(&format!("Everybody, unless they have their own: {default}\n"));
    for person in answer.get("people").and_then(Value::as_array).into_iter().flatten() {
        let handle = person.get("handle").and_then(Value::as_str).unwrap_or("?");
        let caps = person.get("caps").map(format_caps).unwrap_or_default();
        out.push_str(&format!("{handle}: {caps}\n"));
    }
    out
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
        UsersCmd::Usage { month } => {
            let answer = run(&layout, json!({ "op": "usage", "month": month }))?;
            print!("{}", format_usage(&answer));
            Ok(())
        }
        UsersCmd::Limits { handle, caps, none, clear } => {
            if *none && caps.any() {
                return Err(Error::Invalid(
                    "--none means no limit at all; it cannot be given with a limit".into(),
                ));
            }
            let mut op = json!({ "op": "limits", "handle": handle });
            if *clear {
                op["clear"] = json!(true);
            } else if *none {
                op["caps"] = json!({});
            } else if caps.any() {
                op["caps"] = caps_value(caps);
            }
            let changed = op.get("caps").is_some() || *clear;
            let answer = run(&layout, op)?;
            if changed {
                println!("Saved. In force now:");
            }
            print!("{}", format_limits(&answer));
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
pub(crate) fn tls_fingerprint(layout: &ServerLayout) -> String {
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
pub(crate) fn passphrase(cli: &Cli, prompt: &str, confirm: bool) -> Result<String> {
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
    // The one verb that names its own root: it makes the state directory it
    // restores into, so there is none to look for yet.
    if let AdminCmd::RestoreServer { from, into, backup_code, location } = cmd {
        return crate::admin_backups::restore_server(
            cli,
            from,
            into,
            backup_code.as_deref(),
            location,
        );
    }
    let layout = server_layout(cli.root.as_deref(), cli.runtime.as_deref())?;
    match cmd {
        AdminCmd::BackupKey(cmd) => crate::admin_backups::backup_key(cli, &layout, cmd),
        AdminCmd::Backups(cmd) => crate::admin_backups::backups(cli, &layout, cmd),
        AdminCmd::RestoreUser {
            handle,
            snapshot,
            use_backup_header,
            from,
            backup_code,
            location,
        } => crate::admin_backups::restore_user(
            cli,
            &layout,
            crate::admin_backups::RestoreUserArgs {
                handle,
                snapshot: snapshot.as_deref(),
                use_backup_header: *use_backup_header,
                from: from.as_deref(),
                backup_code: backup_code.as_deref(),
                location,
            },
        ),
        AdminCmd::RestoreServer { .. } => unreachable!("handled above"),
        AdminCmd::WakeTest { handle } => {
            let request = json!({ "op": "wake_test", "handle": handle });
            let Some(answer) = ask_server(&control_socket(&layout), &request) else {
                return Err(Error::Invalid(
                    "the server is not running, and it is the one that sends notices: start it \
                     first"
                        .into(),
                ));
            };
            print!("{}", format_wake_test(&answer?, handle));
            Ok(())
        }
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

/// What a test notice did, a line a channel. Never what was sent: the notice
/// is a fixed sentence, and the topic or the address it went to is a secret.
pub(crate) fn format_wake_test(answer: &Value, handle: &str) -> String {
    let outcomes = answer.get("outcomes").and_then(Value::as_array).cloned().unwrap_or_default();
    if outcomes.is_empty() {
        return format!(
            "Nothing was sent: {handle} has no way to be reached set up, or the administrator \
             has switched no channel on.\n"
        );
    }
    let mut out = String::new();
    for outcome in outcomes {
        let channel = outcome.get("channel").and_then(Value::as_str).unwrap_or("?");
        if outcome.get("sent").and_then(Value::as_bool) == Some(true) {
            out.push_str(&format!("{channel}: sent to {handle}\n"));
        } else {
            let why = outcome.get("error").and_then(Value::as_str).unwrap_or("it did not go");
            out.push_str(&format!("{channel}: not sent ({why})\n"));
        }
    }
    out
}

/// Refuse a vault whose catalog holds plain files. A personal installation
/// keeps those in a folder of the owner's choosing, named in the vault's
/// settings; on a server the files folder is the server's own, so the adopted
/// person would find it empty, and the first Files setting they saved would
/// erase the old folder from the vault. Sealing them takes the vault's own
/// password, so this opens the vault with it (asked for, or from
/// `JATAYU_ADOPT_PASSWORD`, which is not the administrator's passphrase) and
/// counts them. Nothing of the person's is changed, though unlocking does the
/// vault's ordinary opening work -- a key check, a step of its own schema, its
/// identity -- as the server's first unlock of it would anyway.
fn refuse_plain_files(source: &Path) -> Result<()> {
    let password = match std::env::var("JATAYU_ADOPT_PASSWORD") {
        Ok(p) if !p.is_empty() => p,
        _ => {
            use std::io::IsTerminal;
            if !std::io::stdin().is_terminal() {
                return Err(Error::Invalid(
                    "no terminal to ask for that vault's own password on; set \
                     JATAYU_ADOPT_PASSWORD"
                        .into(),
                ));
            }
            prompt_password(
                "That vault's own password (to check it holds no plain files; \
                 JATAYU_ADOPT_PASSWORD also works): ",
            )?
        }
    };
    let vault = jatayu_vault::open(source)?;
    vault.unlock(Some(&password))?;
    let counted = plain_file_count(&vault);
    vault.lock();
    drop(vault);
    if counted? > 0 {
        return Err(Error::Invalid(
            "that vault keeps plain files in a folder outside it, which a server cannot reach: \
             open it in the personal app, seal those files (Files, then Seal), and adopt it \
             again"
                .into(),
        ));
    }
    Ok(())
}

/// How many files the catalog keeps as plain files in a folder, trash apart.
fn plain_file_count(vault: &jatayu_core::Vault) -> Result<u64> {
    use jatayu_core::files::{FileFilter, FileQuery, StatusFilter, StorageKind};
    let query = FileQuery {
        filter: FileFilter {
            storage: Some(StorageKind::Plain),
            status: StatusFilter::Live,
            include_hidden: true,
            limit: Some(1),
            ..Default::default()
        },
        ..Default::default()
    };
    Ok(vault.files(&query)?.total)
}

/// Make an existing vault the server's first person and administrator, in
/// place: the directory names it, and a link at the place a person's vault
/// lives points to it. Nothing is copied or moved, so the original stays
/// where it was and still opens on its own. A vault with plain files is
/// refused ([`refuse_plain_files`]), before anything is recorded.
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
    drop(vault);
    refuse_plain_files(&source)?;
    // A vault made before identities existed has none; the directory and the
    // header must agree on one, so it is minted into the header now (no
    // password needed, written atomically) and recorded from there. Read
    // again: the unlock just above may have minted it already.
    let vault = jatayu_vault::open_dormant(&source)?;
    let vault_id = match vault.vault_id() {
        Some(id) => id,
        None => vault.ensure_vault_id()?,
    };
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
    let record = directory.adopt(&handle, &display, Some(vault_id), true)?;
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
    fn counts_are_grouped_and_caps_read_plainly() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1_000), "1,000");
        assert_eq!(grouped(1_234_567), "1,234,567");
        assert_eq!(format_caps(&json!({})), "no limits");
        let caps = json!({ "largeUnits": 5_000_000, "speechSeconds": 7200, "images": 20 });
        assert_eq!(
            format_caps(&caps),
            "large 5,000,000 tokens, speech 120 minutes, images 20 pictures"
        );
    }

    #[test]
    fn limit_flags_become_the_ledgers_json_with_speech_in_seconds() {
        let flags = LimitFlags {
            large: Some(5_000_000),
            heavy: Some(2_000_000),
            speech_min: Some(120),
            ..LimitFlags::default()
        };
        let caps = caps_value(&flags);
        assert_eq!(caps["largeUnits"], 5_000_000);
        assert_eq!(caps["heavyUnits"], 2_000_000);
        assert_eq!(caps["speechSeconds"], 7_200);
        assert!(caps.get("mediumUnits").is_none() && caps.get("images").is_none());
        // And the ledger reads it back as the same caps.
        let read: Caps = serde_json::from_value(caps).unwrap();
        assert_eq!(read.large_units, Some(5_000_000));
        assert_eq!(read.speech_seconds, Some(7_200));
        assert_eq!(read.small_units, None);
        assert_eq!(caps_value(&LimitFlags::default()), json!({}));
    }

    #[test]
    fn a_month_is_four_digits_a_dash_and_one_to_twelve() {
        assert!(valid_month("2026-11") && valid_month("2026-01") && valid_month("1999-12"));
        for bad in ["", "2026-13", "2026-00", "2026-1", "26-11", "2026/11", "2026-111", "abcd-ef"] {
            assert!(!valid_month(bad), "{bad:?}");
        }
    }

    #[test]
    fn use_is_a_table_of_what_was_counted_and_says_so_when_there_is_none() {
        let empty = format_usage(&json!({ "month": "2026-11", "resetsAt": "", "people": [] }));
        assert!(empty.contains("2026-11") && empty.contains("Nobody has used"), "{empty}");
        let table = format_usage(&json!({
            "month": "2026-11",
            "resetsAt": "2026-12-01T00:00:00Z",
            "people": [{
                "handle": "asha", "displayName": "Asha", "overridden": true,
                "kinds": [
                    { "kind": "large", "used": 1_200_000, "cap": 5_000_000, "metric": "units" },
                    { "kind": "medium", "used": 0, "cap": null, "metric": "units" },
                    { "kind": "voice", "used": 52, "cap": 0, "metric": "chars" },
                    { "kind": "large", "used": 300, "cap": 1000, "metric": "heavy" },
                ],
            }, {
                "handle": "ravi", "displayName": "ravi", "overridden": false, "kinds": [],
            }],
        }));
        assert!(table.contains("limits start again 2026-12-01"), "{table}");
        assert!(table.contains("asha (Asha)  [own limits]"), "{table}");
        assert!(table.contains("1,200,000 tokens of 5,000,000 (24%)"), "{table}");
        assert!(table.contains("52 characters of 0 (none allowed)"), "{table}");
        assert!(table.contains("heavy") && table.contains("30%"), "{table}");
        // A kind with nothing used and no cap is not a line.
        assert!(!table.contains("medium"), "{table}");
        assert!(table.contains("ravi\n  nothing yet"), "{table}");
    }

    #[test]
    fn a_test_notice_reports_each_channel_and_never_the_address() {
        let said = format_wake_test(
            &json!({ "outcomes": [
                { "channel": "ntfy", "sent": true },
                { "channel": "email", "sent": false, "error": "refused" },
            ] }),
            "asha",
        );
        assert!(said.contains("ntfy: sent to asha") && said.contains("email: not sent (refused)"));
        assert!(format_wake_test(&json!({ "outcomes": [] }), "asha").contains("Nothing was sent"));
    }

    #[test]
    fn a_verb_without_a_root_says_so() {
        let err = server_layout(None, None).unwrap_err();
        assert!(err.to_string().contains("--root"), "{err}");
    }
}
