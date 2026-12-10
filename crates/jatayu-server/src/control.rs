//! A pairing link on demand, for `jatayu pair`.
//!
//! The desktop app makes pairing links from its sharing pane; `jatayu serve
//! --pair` prints one as it starts. Neither helps somebody at a terminal who
//! wants a link for a vault that is *already* being served -- by the app, or
//! by a `jatayu serve` that has been running since last week. The command
//! line cannot open the vault to make one: the process serving it holds the
//! writer's lock and the pairing codes live in its memory. So whatever is
//! serving a vault also answers here, and `jatayu pair` asks.
//!
//! # What this socket can do
//!
//! Mint a pairing code and hand back the link, and say it is there. Nothing
//! else: it is not the vault's router (see [`crate::serve_socket`] for that),
//! so nothing that connects here reads or writes a record. What a code buys
//! is the chance to *try* to pair, and since pairing asks for the vault's
//! password ([`crate::host::Host::confirm_pairing_password`]), a code is not
//! a way in on its own.
//!
//! # Who can reach it
//!
//! A socket in a directory only this user can enter, made owner-only once it
//! exists -- the same two locks as [`crate::serve_socket`]'s -- and a third:
//! the peer's user id is checked on every connection before a byte is read,
//! so a directory whose mode somebody loosened by hand still lets nobody else
//! in. Unix only; on Windows `jatayu pair` says so.
//!
//! # The exchange
//!
//! One line of JSON in (a [`Request`]), one line out:
//! `{"ok":true,"data":…}` or `{"ok":false,"error":"…"}` -- the shape the
//! multi-user server's control socket already answers in.

use crate::pairing::Invitation;
use crate::routes::Server;
use jatayu_service::error::{CommandError, CommandResult};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// Where the control socket for `vault` lives: beside its local socket, in
/// the same owner-only directory.
///
/// Named after the vault's canonical path, so `--vault Vault` run from the
/// home directory, `--vault ~/Vault/` and a path through a symlink all find
/// the same server -- the directory is a hash of the path, and the server and
/// `jatayu pair` are each handed the path however somebody typed it.
pub fn socket_path(vault: &Path) -> PathBuf {
    crate::socket_path(&canonical(vault)).with_file_name("control.sock")
}

fn canonical(vault: &Path) -> PathBuf {
    std::fs::canonicalize(vault).unwrap_or_else(|_| vault.to_path_buf())
}

/// Every place a server of `vault` may have put its control socket, the one
/// this process would use first.
///
/// Two, because where a socket goes depends on the environment of the
/// process that made it: the runtime directory when it has one, the
/// temporary directory when it has not. A `jatayu serve` run as a system
/// service has no runtime directory, and the shell somebody then logs in to
/// in order to run `jatayu pair` does -- so asking only where this process
/// would have put it would find nothing.
pub fn socket_paths(vault: &Path) -> Vec<PathBuf> {
    let mut paths = vec![socket_path(vault)];
    let spare =
        std::env::temp_dir().join(crate::socket_dir_name(&canonical(vault))).join("control.sock");
    if !paths.contains(&spare) {
        paths.push(spare);
    }
    paths
}

/// What `jatayu pair` asks.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum Request {
    /// Is anybody there?
    Ping,
    /// Offer to pair, for the next five minutes, and answer with the link.
    Pair {
        /// For another desktop of the person's own -- see
        /// `Registry::new_pairing_code_as` -- rather than a phone.
        #[serde(default)]
        desktop: bool,
        /// The `host:port` to put in the link, when the one this machine
        /// would pick is not the one the other device can reach.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        host: Option<String>,
    },
}

/// Called with each invitation made here, so a window showing the sharing
/// pane can show it too, and withdraw it.
pub type OnInvite = Arc<dyn Fn(&Invitation) + Send + Sync>;

/// What answering needs: the server whose codes these are, and where it is
/// listening, for the link.
#[derive(Clone)]
pub struct Pairing {
    pub server: Arc<Server>,
    pub listen: SocketAddr,
    pub on_invite: Option<OnInvite>,
}

impl Pairing {
    fn answer(&self, request: Request) -> Result<Value, String> {
        match request {
            Request::Ping => Ok(json!({ "name": self.server.name })),
            Request::Pair { desktop, host } => {
                if self.server.host.is_multi() {
                    return Err("this server holds several people's vaults: run `jatayu pair \
                                --user <name>` with its --root"
                        .into());
                }
                let host = host
                    .filter(|h| !h.trim().is_empty())
                    .map(|h| crate::addresses::with_port(&h, self.listen.port()))
                    .unwrap_or_else(|| crate::addresses::link_host(self.listen));
                let code = self.server.registry.new_pairing_code_as(desktop);
                let invitation = crate::pairing::invitation(
                    &host,
                    &self.server.fingerprint,
                    &code,
                    &self.server.name,
                );
                if let Some(on_invite) = &self.on_invite {
                    on_invite(&invitation);
                }
                serde_json::to_value(&invitation).map_err(|e| e.to_string())
            }
        }
    }
}

/// A control socket being answered. Dropping it stops answering, as
/// [`Answering::stop`] does; [`Answering::stop_and_wait`] also waits until
/// the socket is gone, for a caller about to answer at the same path.
pub struct Answering {
    stop: tokio::sync::watch::Sender<bool>,
    done: tokio::task::JoinHandle<()>,
}

impl Answering {
    pub fn stop(self) {
        let _ = self.stop.send(true);
    }

    pub async fn stop_and_wait(self) {
        let _ = self.stop.send(true);
        let _ = self.done.await;
    }
}

/// Answer on `path` until told to stop.
///
/// Refused when something is already answering there: one vault has one
/// process serving it, and a second -- one that opened the vault read-only
/// beside it, say -- must not take `jatayu pair` over from the first. A
/// socket nobody answers on is one left by a process that went away, and is
/// replaced. Waits a moment before deciding, because the one answering may
/// be this process's own, on its way out of a restart.
pub async fn serve(path: PathBuf, pairing: Pairing) -> CommandResult<Answering> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let io = |e: std::io::Error| CommandError::new("io", format!("{}: {e}", path.display()));
    if let Some(parent) = path.parent() {
        jatayu_core::fsutil::create_private_dir(parent)
            .map_err(|e| CommandError::new("io", format!("{}: {e}", parent.display())))?;
        crate::refuse_a_shared_directory(parent)?;
    }
    let mut tries = 0;
    while std::os::unix::net::UnixStream::connect(&path).is_ok() {
        tries += 1;
        if tries >= 20 {
            return Err(CommandError::new(
                "busy",
                "another process is already answering `jatayu pair` for this vault",
            ));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let _ = std::fs::remove_file(&path);
    let listener = tokio::net::UnixListener::bind(&path).map_err(io)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).map_err(io)?;
    let made = std::fs::metadata(&path).map_err(io)?;
    let (owner, mine) = (made.uid(), (made.dev(), made.ino()));

    let (stop, mut stopped) = tokio::sync::watch::channel(false);
    let done = tokio::spawn(async move {
        loop {
            let accepted = tokio::select! {
                // A dropped sender is a stop too: the owner went away.
                _ = stopped.wait_for(|stop| *stop) => break,
                accepted = listener.accept() => accepted,
            };
            let Ok((stream, _)) = accepted else {
                // Out of descriptors, say: do not spin on it.
                tokio::time::sleep(Duration::from_millis(200)).await;
                continue;
            };
            let pairing = pairing.clone();
            tokio::spawn(async move {
                if let Err(e) = answer_one(&pairing, stream, owner).await {
                    tracing::debug!(error = %e, "a pairing request over the control socket failed");
                }
            });
        }
        drop(listener);
        // Only the socket this bound. One made at the same path since -- a
        // restart that did not wait for this -- is somebody else's to remove.
        if std::fs::symlink_metadata(&path).is_ok_and(|m| (m.dev(), m.ino()) == mine) {
            let _ = std::fs::remove_file(&path);
        }
    });
    Ok(Answering { stop, done })
}

async fn answer_one(
    pairing: &Pairing,
    stream: tokio::net::UnixStream,
    owner: u32,
) -> std::io::Result<()> {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
    if stream.peer_cred()?.uid() != owner {
        return Ok(());
    }
    let (read, mut write) = stream.into_split();
    // A request is a short line; anything much longer is not one.
    let mut reader = tokio::io::BufReader::new(read.take(16 * 1024));
    let mut line = String::new();
    let got = tokio::time::timeout(Duration::from_secs(10), reader.read_line(&mut line)).await;
    let reply = match got {
        Ok(Ok(n)) if n > 0 => match serde_json::from_str::<Request>(line.trim()) {
            Ok(request) => match pairing.answer(request) {
                Ok(data) => json!({ "ok": true, "data": data }),
                Err(error) => json!({ "ok": false, "error": error }),
            },
            Err(_) => json!({ "ok": false, "error": "that was not a request this server knows" }),
        },
        _ => json!({ "ok": false, "error": "no request arrived" }),
    };
    let mut out = reply.to_string();
    out.push('\n');
    write.write_all(out.as_bytes()).await?;
    write.shutdown().await
}

/// Ask whatever is serving on `path`. `None` when nothing is: no socket, or
/// one left behind by a process that has gone.
///
/// A socket is only asked when it is this user's, in a directory nobody else
/// can enter: one of the places looked in is the shared temporary directory
/// ([`socket_paths`]), and a socket somebody else planted there could hand
/// out a link to a server of theirs -- which the device would then send the
/// vault's password to. Anything else is treated as nobody answering.
pub fn ask(path: &Path, request: &Request) -> Option<Result<Value, String>> {
    use std::io::{Read, Write};
    use std::os::unix::net::UnixStream;
    if !ours(path) {
        return None;
    }
    let mut stream = match UnixStream::connect(path) {
        Ok(stream) => stream,
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
            ) =>
        {
            return None;
        }
        Err(e) => return Some(Err(format!("could not reach {}: {e}", path.display()))),
    };
    let mut exchange = || -> Result<Value, String> {
        let e = |e: std::io::Error| e.to_string();
        stream.set_read_timeout(Some(Duration::from_secs(30))).map_err(e)?;
        stream.set_write_timeout(Some(Duration::from_secs(10))).map_err(e)?;
        let mut line = serde_json::to_string(request).map_err(|e| e.to_string())?;
        line.push('\n');
        stream.write_all(line.as_bytes()).map_err(e)?;
        let mut reply = String::new();
        (&mut stream).take(1 << 20).read_to_string(&mut reply).map_err(e)?;
        let value: Value = serde_json::from_str(reply.trim())
            .map_err(|_| "the answer was not one this command understands".to_string())?;
        if value.get("ok").and_then(Value::as_bool) == Some(true) {
            Ok(value.get("data").cloned().unwrap_or(Value::Null))
        } else {
            Err(value.get("error").and_then(Value::as_str).unwrap_or("it refused").to_string())
        }
    };
    Some(exchange())
}

/// Is `path` a socket this user owns, in a directory this user owns that no
/// group or other user can enter?
fn ours(path: &Path) -> bool {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    // SAFETY: `geteuid` takes nothing, touches no memory and cannot fail.
    let me = unsafe { libc::geteuid() };
    let Some(dir) = path.parent() else { return false };
    let (Ok(dir), Ok(socket)) = (std::fs::symlink_metadata(dir), std::fs::symlink_metadata(path))
    else {
        return false;
    };
    dir.is_dir()
        && dir.uid() == me
        && dir.mode() & 0o077 == 0
        && socket.file_type().is_socket()
        && socket.uid() == me
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_read_the_way_the_command_line_writes_them() {
        let pair: Request = serde_json::from_str(r#"{"op":"pair","desktop":true}"#).unwrap();
        assert!(matches!(pair, Request::Pair { desktop: true, host: None }));
        let bare: Request = serde_json::from_str(r#"{"op":"pair"}"#).unwrap();
        assert!(matches!(bare, Request::Pair { desktop: false, host: None }));
        let ping: Request = serde_json::from_str(r#"{"op":"ping"}"#).unwrap();
        assert!(matches!(ping, Request::Ping));
        let written = serde_json::to_value(Request::Pair {
            desktop: false,
            host: Some("100.70.65.114:7397".into()),
        })
        .unwrap();
        assert_eq!(
            written,
            json!({ "op": "pair", "desktop": false, "host": "100.70.65.114:7397" })
        );
    }

    #[test]
    fn nothing_listening_is_nobody_to_ask() {
        let dir = tempfile::tempdir().unwrap();
        assert!(ask(&dir.path().join("control.sock"), &Request::Ping).is_none());
    }

    #[test]
    fn a_socket_in_a_directory_others_can_enter_is_not_asked() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let shared = dir.path().join("shared");
        std::fs::create_dir(&shared).unwrap();
        let path = shared.join("control.sock");
        let _listening = std::os::unix::net::UnixListener::bind(&path).unwrap();

        std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!ours(&path), "a directory anybody can enter was trusted");
        assert!(ask(&path, &Request::Ping).is_none());

        std::fs::set_permissions(&shared, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(ours(&path));
        // Not a socket at all.
        let plain = shared.join("plain");
        std::fs::write(&plain, b"").unwrap();
        assert!(!ours(&plain));
    }

    #[test]
    fn however_the_vault_is_written_its_socket_is_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let vault = dir.path().join("vault");
        std::fs::create_dir(&vault).unwrap();
        let linked = dir.path().join("linked");
        std::os::unix::fs::symlink(&vault, &linked).unwrap();
        let want = socket_path(&vault);
        assert_eq!(socket_path(&vault.join(".")), want);
        assert_eq!(socket_path(&dir.path().join("vault/../vault")), want);
        assert_eq!(socket_path(&linked), want);
    }

    #[tokio::test]
    async fn a_socket_somebody_answers_on_is_not_taken_over_and_a_restart_keeps_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let run = dir.path().join("run");
        let path = run.join("control.sock");
        std::fs::create_dir(&run).unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&run, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let server = test_server();
        let pairing = || Pairing {
            server: server.clone(),
            listen: "127.0.0.1:7397".parse().unwrap(),
            on_invite: None,
        };

        let first = serve(path.clone(), pairing()).await.unwrap();
        let e = serve(path.clone(), pairing()).await.err().expect("a second one refused");
        assert_eq!(e.code, "busy");

        // Stopped without waiting, then started again at once: the old one
        // going away must not take the new one's socket with it.
        first.stop();
        let second = serve(path.clone(), pairing()).await.unwrap();
        tokio::time::sleep(Duration::from_millis(200)).await;
        let asked = path.clone();
        let answer =
            tokio::task::spawn_blocking(move || ask(&asked, &Request::Ping)).await.unwrap();
        assert!(answer.is_some_and(|a| a.is_ok()), "the restarted socket was removed");

        second.stop_and_wait().await;
        assert!(!path.exists(), "a stopped socket was left behind");
    }

    fn test_server() -> Arc<Server> {
        let dir = tempfile::tempdir().unwrap();
        let registry = Arc::new(crate::Registry::open(dir.path().join("devices.json")).unwrap());
        // The registry has read its file; the directory can go.
        drop(dir);
        Server::new(
            Arc::new(jatayu_service::Service::new()),
            registry,
            Arc::new(crate::Broadcaster::new()),
            "Test".into(),
            String::new(),
            true,
        )
    }

    #[test]
    fn the_control_socket_sits_beside_the_local_one() {
        let vault = Path::new("/home/someone/vault");
        assert_eq!(socket_path(vault).parent(), crate::socket_path(vault).parent());
        assert_eq!(socket_path(vault).file_name().unwrap(), "control.sock");
        // ...and the temporary directory is looked in too, once.
        let all = socket_paths(vault);
        assert_eq!(all[0], socket_path(vault));
        assert!(all.iter().any(|p| p.starts_with(std::env::temp_dir())));
        let mut unique = all.clone();
        unique.dedup();
        assert_eq!(unique, all);
    }
}
