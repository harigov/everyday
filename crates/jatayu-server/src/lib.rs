//! Serve a vault to other copies of Jatayu.
//!
//! The remote half of "one vault, many windows". A client here is not a thin
//! viewer -- it is the same application, with its own window, its own tray and
//! its own keyboard, whose Rust side forwards every command to whichever
//! machine holds the vault. That machine keeps the key, the search index, the
//! feeds and the assistant; a client keeps a device token and a certificate
//! fingerprint, and nothing about the data at all.
//!
//! ```text
//!   laptop A (the vault)                laptop B / a phone
//!   ┌──────────────────────┐            ┌──────────────────────┐
//!   │ window ─┐            │            │ window ─┐            │
//!   │         ├─ Service ──┼── TLS ─────┼─ RemoteClient        │
//!   │ server ─┘     │      │            │         (pins a cert)│
//!   │            the vault │            │      no key, no data │
//!   └──────────────────────┘            └──────────────────────┘
//! ```
//!
//! # Two transports, one router
//!
//! TLS over TCP for other machines, and a local socket for processes belonging
//! to the same user. The second is not an afterthought: it is how the
//! command-line tool writes through a running app instead of opening the vault
//! read-only beside it, and how a browser extension will reach a vault without
//! holding a token or trusting a certificate. Anything reachable one way is
//! reachable the other, except pairing.
//!
//! # What this is honest about
//!
//! The server sees plaintext. That is a different trust model from a hosted
//! Postgres vault, which sees only ciphertext, and the interface says so on the
//! screen where somebody turns sharing on. What the network sees is TLS with a
//! certificate the client pinned when it paired, so no authority anywhere can
//! issue one it would accept.
//!
//! There is no offline mode. A client with no route to its server shows the
//! connect screen and nothing else. Caching plaintext on the client is exactly
//! what this arrangement exists to avoid, and a client that could edit offline
//! would be doing it.

pub mod addresses;
pub mod admin;
pub mod auth;
pub mod client;
#[cfg(unix)]
pub mod control;
pub mod desk;
pub mod dictation;
pub mod discovery;
pub mod engine;
pub mod extension;
pub mod frames;
pub mod health;
pub mod host;
pub mod listen;
pub mod listen_stream;
pub mod mcp;
pub mod pairing;
pub mod routes;
pub mod screentime;
pub mod sse;
pub mod tls;
pub mod voice;
pub mod wake;
pub mod web;
pub mod wire;

use axum_server::tls_rustls::RustlsConfig;
use jatayu_service::error::{CommandError, CommandResult};
use jatayu_service::{EventSink, Service};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use auth::{DeviceInfo, Registry};
pub use routes::{Server, Transport};
pub use sse::{Broadcaster, Fanout};
pub use wake::{Notifier, WakeConfig};

/// The port a vault is served on by default.
///
/// Unassigned by IANA, memorable enough to type, and outside the range a
/// desktop is likely to have something else on.
pub const DEFAULT_PORT: u16 = 7397;

/// How a server is set up, and what it remembers between runs.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Config {
    /// Where to listen. `0.0.0.0` means every interface, which is what somebody
    /// on a private network wants; a specific address is what somebody with
    /// several networks wants.
    pub listen: SocketAddr,
    /// Whether sharing is on. Persisted, so a machine that was sharing when it
    /// was shut down is sharing when it comes back.
    pub enabled: bool,
    /// May a paired device unlock the vault, or must that happen on the machine
    /// holding it?
    ///
    /// On by default, because a headless server has no other way to be
    /// unlocked, and because the alternative for a laptop under a desk is
    /// keeping the password in an environment file.
    pub allow_remote_unlock: bool,
    /// Terminate TLS somewhere else -- a reverse proxy with a real certificate.
    /// The client then pins nothing and requires `https` from the proxy.
    #[serde(default)]
    pub no_tls: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            listen: SocketAddr::from(([0, 0, 0, 0], DEFAULT_PORT)),
            enabled: false,
            allow_remote_unlock: true,
            no_tls: false,
        }
    }
}

pub const CONFIG_FILE: &str = "server.json";
pub const DEVICES_FILE: &str = "devices.json";

impl Config {
    pub fn load(dir: &Path) -> Self {
        std::fs::read_to_string(dir.join(CONFIG_FILE))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> CommandResult<()> {
        std::fs::create_dir_all(dir)
            .map_err(|e| CommandError::new("io", format!("{}: {e}", dir.display())))?;
        let text = serde_json::to_string_pretty(self)
            .map_err(|e| CommandError::new("internal", e.to_string()))?;
        jatayu_core::fsutil::write_atomic(&dir.join(CONFIG_FILE), text.as_bytes(), "server")
            .map_err(|e| CommandError::new("io", e.to_string()))
    }
}

/// A running listener, and the handle that stops it.
///
/// Generic over `server` because two quite different things start a listener
/// this way. Sharing hands back an [`Arc<Server>`](Server) -- the pairing
/// registry, the fingerprint, the switch for remote unlock -- because a
/// caller such as the settings panel needs to keep reaching those after
/// `start` returns. [`mcp::start`] hands back an `Arc<dyn EventSink>`,
/// because all its caller ever does with what it started is fold it into a
/// fan-out. Before this type existed, `jatayu_server::Running` and
/// `jatayu_server::mcp::Running` were two copies of the same handful of
/// fields and the same `stop`/`stop_and_wait`/`Drop`, kept in step by hand;
/// one `Running<S>` here, instantiated once for each shape, is the version
/// that cannot drift.
pub struct Running<S = Arc<Server>> {
    pub server: S,
    /// Where it actually bound, which is not what was asked for when port 0 was.
    pub address: SocketAddr,
    shutdown: tokio::sync::watch::Sender<bool>,
    /// Set by the serving task on its way out, so a caller that is about to
    /// rebind the same port can wait for the socket to be released.
    stopped: tokio::sync::watch::Sender<bool>,
}

impl<S> Running<S> {
    /// Stop answering. Connections in flight are allowed to finish.
    ///
    /// Returns as soon as the request is *made*. To rebind the same address,
    /// use [`Running::stop_and_wait`]: signalling is not releasing, and a bind
    /// that follows a bare `stop` loses the race often enough to matter.
    pub fn stop(&self) {
        let _ = self.shutdown.send(true);
    }

    /// Stop answering, and wait until the listener is actually closed.
    pub async fn stop_and_wait(&self) {
        self.stop();
        let mut rx = self.stopped.subscribe();
        // Bounded, because a connection that will not finish must not become a
        // switch that will not move. The graceful shutdown itself is capped at
        // three seconds, so this is that plus room.
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            rx.wait_for(|stopped| *stopped),
        )
        .await;
    }
}

impl Running<Arc<Server>> {
    pub fn fingerprint(&self) -> &str {
        &self.server.fingerprint
    }
}

impl<S> Drop for Running<S> {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Everything a server needs that is not the vault.
pub struct Parts {
    pub registry: Arc<Registry>,
    pub broadcaster: Arc<Broadcaster>,
    pub identity: Option<tls::Identity>,
}

/// Read the device list and the certificate out of `dir`.
///
/// `dir` is the application's configuration directory, *not* the vault. A
/// Postgres vault can be served from two machines and each has its own devices,
/// and `jatayu backup` copies the vault -- so a private key kept there would
/// end up in every backup the user ever made.
///
/// Opens its own [`Registry`]. Right for a caller -- `jatayu serve` is the
/// one today -- that runs nothing else over the same `devices.json` in this
/// process. A caller that does, such as the desktop app running sharing and
/// an MCP listener together, must use [`prepare_with`] instead: see that
/// function's doc for why.
pub fn prepare(dir: &Path, config: &Config) -> CommandResult<Parts> {
    let registry = Arc::new(Registry::open(dir.join(DEVICES_FILE))?);
    prepare_with(dir, config, registry)
}

/// As [`prepare`], but over a [`Registry`] the caller already has open.
///
/// A `Registry` keeps the whole device list in memory and writes all of it
/// back on every change -- see that type's own doc. Two processes may each
/// open `devices.json` safely, because the file itself is the arbiter; two
/// `Registry`s open in the *same* process are not, because neither one's
/// in-memory list knows the other wrote anything, and whichever saves last
/// wins, erasing the other's write. A process that starts more than one
/// thing over the same device list -- sharing and an MCP listener, in the
/// desktop app -- must therefore open the file once and hand every user of
/// it the same `Arc<Registry>`, which is what this function lets it do:
/// `prepare` opens one for you, this takes yours.
pub fn prepare_with(dir: &Path, config: &Config, registry: Arc<Registry>) -> CommandResult<Parts> {
    std::fs::create_dir_all(dir)
        .map_err(|e| CommandError::new("io", format!("{}: {e}", dir.display())))?;
    let identity = if config.no_tls {
        None
    } else {
        Some(tls::Identity::load_or_create(dir, &tls::local_names(&config.listen))?)
    };
    Ok(Parts { registry, broadcaster: Arc::new(Broadcaster::new()), identity })
}

/// Start answering on `config.listen`.
///
/// Must be spawned on the runtime the rest of the application uses. The desktop
/// app has exactly one -- Tauri's -- and starting a second here would double the
/// blocking pool and, worse, would mean the vault's single-writer rule was being
/// kept by two sets of threads that know nothing about each other.
pub async fn start(
    service: Arc<Service>,
    parts: Parts,
    config: &Config,
    vault_name: String,
) -> CommandResult<Running<Arc<Server>>> {
    let Parts { registry, broadcaster, identity } = parts;
    let fingerprint = identity.as_ref().map(|i| i.fingerprint.clone()).unwrap_or_default();

    let server = Server::new(
        service,
        registry,
        broadcaster,
        vault_name,
        fingerprint,
        config.allow_remote_unlock,
    );
    listen(server, identity, config).await
}

/// [`start`] for a [`host::Host`], which may hold several people's vaults:
/// the same listener over the same router, answering each request from the
/// runtime of whoever it authenticated as.
///
/// `identity` is the one certificate every person pins. A shared server must
/// not make a new one on its own when the names it answers on change -- that
/// would unpair every device of every person at once -- so the caller loads
/// it with [`tls::Identity::load_or_create_with`] and `regenerate` off, which
/// fails startup with a message instead.
pub async fn start_host(
    host: Arc<host::Host>,
    identity: Option<tls::Identity>,
    config: &Config,
) -> CommandResult<Running<Arc<Server>>> {
    let fingerprint = identity.as_ref().map(|i| i.fingerprint.clone()).unwrap_or_default();
    let server = Server::for_host(host, fingerprint, None);
    listen(server, identity, config).await
}

/// Bind `config.listen` and answer `server` there: what [`start`] and
/// [`start_host`] share once each has built its server.
async fn listen(
    server: Arc<Server>,
    identity: Option<tls::Identity>,
    config: &Config,
) -> CommandResult<Running<Arc<Server>>> {
    let listener = tokio::net::TcpListener::bind(config.listen).await.map_err(|e| {
        CommandError::new("io", format!("could not listen on {}: {e}", config.listen))
    })?;
    let router = routes::router(server.clone(), Transport::Network);
    let tls = identity
        .as_ref()
        .map(|identity| tls_config(identity).map(|cfg| RustlsConfig::from_config(Arc::new(cfg))))
        .transpose()?;

    let running = spawn_server(listener, router, tls, server)?;
    // When the listener stops, so do the connections it upgraded, which its
    // graceful shutdown does not reach: a voice session (`routes::voice`).
    {
        let mut stopping = running.shutdown.subscribe();
        let server = running.server.clone();
        tokio::spawn(async move {
            let _ = stopping.wait_for(|stop| *stop).await;
            server.closing.send_replace(true);
        });
    }
    tracing::info!(address = %running.address, "serving the vault");
    Ok(running)
}

/// Serve `router` on `listener`, behind `tls` if given, on the runtime this
/// process is already using -- see [`start`]'s own doc for why a second
/// runtime here is not an option.
///
/// The one place a TLS listener or a plain one is actually spawned: [`start`]
/// (TCP, optionally TLS, for another copy of this application) and
/// [`mcp::start`] (TCP, always plain, for somebody else's MCP client) both
/// call this rather than each keeping its own `axum_server`/`axum::serve`
/// branch. That used to be two copies of this match, and the TLS arm of one
/// of them forgot to signal `stopped` on its way out -- the fix belongs here
/// now, made once instead of twice.
///
/// Takes `server` -- whatever its caller will want back once the listener
/// exists -- and hands it straight to the `Running` this builds, rather than
/// building a `Running<()>` first and attaching it after: `Running`
/// implements `Drop`, and a second step would mean either moving a field out
/// of a `Drop` type or constructing an intermediate value whose own `Drop`
/// would fire the shutdown this function just spawned before its caller ever
/// saw it.
fn spawn_server<S>(
    listener: tokio::net::TcpListener,
    router: axum::Router,
    tls: Option<RustlsConfig>,
    server: S,
) -> CommandResult<Running<S>> {
    let address = listener.local_addr().map_err(|e| CommandError::new("io", e.to_string()))?;
    let (shutdown, mut rx) = tokio::sync::watch::channel(false);
    let (stopped, _) = tokio::sync::watch::channel(false);

    match tls {
        Some(acceptor) => {
            let handle = axum_server::Handle::new();
            {
                let handle = handle.clone();
                tokio::spawn(async move {
                    let _ = rx.wait_for(|stop| *stop).await;
                    handle.graceful_shutdown(Some(std::time::Duration::from_secs(3)));
                });
            }
            let serve = listener
                .into_std()
                .and_then(|listener| axum_server::from_tcp_rustls(listener, acceptor))
                .map_err(|e| CommandError::new("io", e.to_string()))?;
            let done = stopped.clone();
            tokio::spawn(async move {
                if let Err(e) = serve
                    .handle(handle)
                    .serve(router.into_make_service_with_connect_info::<SocketAddr>())
                    .await
                {
                    tracing::warn!(error = %e, "the server stopped");
                }
                // Without this, nothing on the TLS branch ever sent on
                // `stopped`, so every `stop_and_wait` against a TLS listener
                // ran its shutdown to completion and then blocked for the
                // full five-second timeout anyway, waiting for a signal that
                // was never coming. `Sharing::start` calls `stop_and_wait`
                // before it (re)binds, so that five seconds landed on every
                // share toggle in the desktop app.
                let _ = done.send(true);
            });
        }
        None => {
            let done = stopped.clone();
            tokio::spawn(async move {
                let shutdown = async move {
                    let _ = rx.wait_for(|stop| *stop).await;
                };
                if let Err(e) = axum::serve(
                    listener,
                    router.into_make_service_with_connect_info::<SocketAddr>(),
                )
                .with_graceful_shutdown(shutdown)
                .await
                {
                    tracing::warn!(error = %e, "the server stopped");
                }
                let _ = done.send(true);
            });
        }
    }

    Ok(Running { server, address, shutdown, stopped })
}

/// Serve the local socket as well, for processes belonging to this user.
///
/// No TLS and no token: the operating system already vouched for the peer, and
/// a socket in the user's own runtime directory is not reachable by anybody
/// else. This is how the command-line tool writes through a running app, and how
/// a browser-extension host will reach a vault that is not shared at all.
#[cfg(unix)]
pub async fn serve_socket(
    server: Arc<Server>,
    path: PathBuf,
) -> CommandResult<tokio::sync::watch::Sender<bool>> {
    // A socket left behind by a process that crashed would refuse to bind. It
    // is ours to remove: the path is derived from this user's runtime directory
    // and the vault, and a live server would still be holding it.
    let _ = std::fs::remove_file(&path);
    if let Some(parent) = path.parent() {
        jatayu_core::fsutil::create_private_dir(parent)
            .map_err(|e| CommandError::new("io", format!("{}: {e}", parent.display())))?;
        refuse_a_shared_directory(parent)?;
    }
    let listener = tokio::net::UnixListener::bind(&path)
        .map_err(|e| CommandError::new("io", format!("could not bind {}: {e}", path.display())))?;
    restrict_socket(&path);

    let (shutdown, mut rx) = tokio::sync::watch::channel(false);
    let router = routes::router(server, Transport::Socket);
    tokio::spawn(async move {
        let shutdown = async move {
            let _ = rx.wait_for(|stop| *stop).await;
        };
        if let Err(e) =
            axum::serve(listener, router.into_make_service()).with_graceful_shutdown(shutdown).await
        {
            tracing::warn!(error = %e, "the local socket stopped");
        }
        let _ = std::fs::remove_file(&path);
    });
    Ok(shutdown)
}

/// Serve the administrator's socket on a server holding several people's
/// vaults: [`admin::admin_router`] and nothing else, to a peer the operating
/// system says may be the administrator.
///
/// Never the router people use -- see [`serve_socket`], which a shared server
/// does not run -- so nothing that connects here can reach anybody's vault,
/// whatever it is. What it can do is what the admin routes do: the people,
/// their devices, the server's settings and models, backups. The peer's
/// credentials are checked at accept time, before a byte is read from it: see
/// [`peer_allowed`]. The socket sits in a directory only its owner can enter,
/// as [`serve_socket`]'s does, so this is a second lock on a door that is
/// already shut; it is there because a directory's mode is the one thing an
/// operator can change by accident.
///
/// Allows root and the user the directory belongs to -- the one this process
/// runs as -- and nobody else. To let a separate administrator account in,
/// use [`serve_admin_socket_for`].
#[cfg(unix)]
pub async fn serve_admin_socket(
    host: Arc<host::Host>,
    path: &Path,
) -> CommandResult<tokio::sync::watch::Sender<bool>> {
    serve_admin_socket_for(host, path, &[]).await
}

/// [`serve_admin_socket`], also allowing the user ids in `also` -- the
/// invoking administrator's, when it is not the one this process runs as.
#[cfg(unix)]
pub async fn serve_admin_socket_for(
    host: Arc<host::Host>,
    path: &Path,
    also: &[u32],
) -> CommandResult<tokio::sync::watch::Sender<bool>> {
    use std::os::unix::fs::MetadataExt;
    let _ = std::fs::remove_file(path);
    let Some(parent) = path.parent() else {
        return Err(CommandError::new(
            "invalid",
            format!("{} has no directory to put a socket in", path.display()),
        ));
    };
    jatayu_core::fsutil::create_private_dir(parent)
        .map_err(|e| CommandError::new("io", format!("{}: {e}", parent.display())))?;
    refuse_a_shared_directory(parent)?;
    // The directory is ours -- it was just made private by this process, or
    // was already and `refuse_a_shared_directory` agreed -- so its owner is
    // the user this process runs as.
    let owner = std::fs::symlink_metadata(parent)
        .map_err(|e| CommandError::new("io", format!("{}: {e}", parent.display())))?
        .uid();
    let mut allowed = vec![owner];
    allowed.extend_from_slice(also);

    let listener = tokio::net::UnixListener::bind(path)
        .map_err(|e| CommandError::new("io", format!("could not bind {}: {e}", path.display())))?;
    restrict_socket(path);

    let (shutdown, mut rx) = tokio::sync::watch::channel(false);
    // Marked as the administrator's own: the peer was checked at accept.
    let router = admin::admin_socket_router(host);
    let listener = CredentialedListener { inner: listener, allowed };
    let path = path.to_path_buf();
    tokio::spawn(async move {
        let shutdown = async move {
            let _ = rx.wait_for(|stop| *stop).await;
        };
        if let Err(e) =
            axum::serve(listener, router.into_make_service()).with_graceful_shutdown(shutdown).await
        {
            tracing::warn!(error = %e, "the administrator's socket stopped");
        }
        let _ = std::fs::remove_file(&path);
    });
    Ok(shutdown)
}

/// May a peer running as `uid` talk to the administrator's socket? Root, and
/// anybody in `allowed`.
#[cfg(unix)]
fn peer_allowed(uid: u32, allowed: &[u32]) -> bool {
    uid == 0 || allowed.contains(&uid)
}

/// A Unix listener that hands on only the peers [`peer_allowed`] says may
/// come in. A peer that may not is closed on without being served, and one
/// whose credentials cannot be read is treated the same way: fail closed.
#[cfg(unix)]
struct CredentialedListener {
    inner: tokio::net::UnixListener,
    allowed: Vec<u32>,
}

#[cfg(unix)]
impl axum::serve::Listener for CredentialedListener {
    type Io = tokio::net::UnixStream;
    type Addr = tokio::net::unix::SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            match self.inner.accept().await {
                Ok((stream, addr)) => match stream.peer_cred() {
                    Ok(cred) if peer_allowed(cred.uid(), &self.allowed) => return (stream, addr),
                    Ok(cred) => {
                        tracing::warn!(
                            uid = cred.uid(),
                            "refused a peer on the administrator's socket"
                        );
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, "could not read a peer's credentials; refused");
                    }
                },
                Err(e) => {
                    tracing::warn!(error = %e, "the administrator's socket could not accept");
                    // As the standard listener does: a resource limit that
                    // would otherwise spin.
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                }
            }
        }
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        self.inner.local_addr()
    }
}

/// Refuse to put the socket in a directory anybody but its owner can reach
/// into.
///
/// Nothing that connects to the socket shows a token -- the directory it is
/// in is what keeps other users out -- and the socket's own mode is only set
/// once it exists, a moment after anybody who can reach it could connect.
/// A directory with no group or other permissions that this process could
/// create a socket in is this user's: anybody else's would have refused the
/// bind. One with more -- a directory somebody else made at the expected path
/// in the shared temporary one, say -- is refused here, before anything is
/// listening in it.
#[cfg(unix)]
pub(crate) fn refuse_a_shared_directory(dir: &Path) -> CommandResult<()> {
    use std::os::unix::fs::PermissionsExt;
    let meta = std::fs::symlink_metadata(dir)
        .map_err(|e| CommandError::new("io", format!("{}: {e}", dir.display())))?;
    if !meta.is_dir() || meta.permissions().mode() & 0o077 != 0 {
        return Err(CommandError::new(
            "io",
            format!(
                "{} can be reached by other users, so the local socket was not put there",
                dir.display()
            ),
        ));
    }
    Ok(())
}

#[cfg(unix)]
fn restrict_socket(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Err(e) = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)) {
        tracing::warn!(error = %e, "could not restrict the local socket's permissions");
    }
}

/// Where this user's local socket for `vault` lives.
///
/// In a directory of its own -- named after the vault path's hash, so two
/// vaults open at once do not collide -- under the runtime directory where
/// there is one, because that is the directory the operating system already
/// restricts to this user and clears on logout, and under the temporary one
/// where there is not (a service started outside a login session; macOS).
/// `serve_socket` makes that directory owner-only and refuses to use one that
/// is not, so the socket is never somewhere anybody else could reach it,
/// whatever its parent is. Short, too: macOS allows a socket path 104 bytes,
/// and its temporary directory alone is half of that.
pub fn socket_path(vault: &Path) -> PathBuf {
    let base =
        std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join(socket_dir_name(vault)).join("vault.sock")
}

/// The name of the directory [`socket_path`] puts `vault`'s sockets in,
/// under whichever base it chose.
pub(crate) fn socket_dir_name(vault: &Path) -> String {
    let key = blake3::hash(vault.to_string_lossy().as_bytes()).to_hex();
    format!("jatayu-{}", &key[..16])
}

fn tls_config(identity: &tls::Identity) -> CommandResult<rustls::ServerConfig> {
    let certs = rustls_pemfile_certs(&identity.cert_pem)?;
    let key = rustls_pemfile_key(&identity.key_pem)?;
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| CommandError::new("internal", e.to_string()))?
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .map_err(|e| CommandError::new("internal", format!("that certificate is unusable: {e}")))?;
    // Offer HTTP/2, so a client that wants forty covers at once gets forty
    // streams on one connection rather than forty round trips in a queue.
    // Without this, ALPN offers nothing and every client falls back to 1.1.
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(config)
}

/// Every certificate in `pem`, in order.
///
/// Read with `rustls-pki-types`' own PEM reader, which `rustls` already
/// carries: `rustls-pemfile`, which this used before, is unmaintained, and
/// says to use this instead. One identity is ever loaded this way,
/// [`tls::Identity`]'s own, generated by [`rcgen`] a few lines from here --
/// so this is trusted to be well formed, and the only failure worth naming
/// is a PEM file with no certificate in it at all.
fn rustls_pemfile_certs(
    pem: &str,
) -> CommandResult<Vec<rustls::pki_types::CertificateDer<'static>>> {
    use rustls::pki_types::pem::PemObject;
    let certs = rustls::pki_types::CertificateDer::pem_slice_iter(pem.as_bytes())
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| CommandError::new("invalid", format!("not a valid certificate: {e}")))?;
    if certs.is_empty() {
        return Err(CommandError::new("invalid", "no certificate in that file"));
    }
    Ok(certs)
}

/// The private key in `pem`, whichever of the three encodings it was
/// written in.
///
/// `rcgen` writes PKCS#8. The other two spellings -- PKCS#1 and SEC1 -- are
/// accepted anyway, because somebody pointing this at a key from a reverse
/// proxy should not have to convert it first; `PrivateKeyDer`'s PEM reader
/// already knows all three.
fn rustls_pemfile_key(pem: &str) -> CommandResult<rustls::pki_types::PrivateKeyDer<'static>> {
    use rustls::pki_types::pem::{self, PemObject};
    rustls::pki_types::PrivateKeyDer::from_pem_slice(pem.as_bytes()).map_err(|e| match e {
        pem::Error::NoItemsFound => CommandError::new("invalid", "no private key in that file"),
        e => CommandError::new("invalid", format!("not a valid private key: {e}")),
    })
}

/// Install the crypto provider this process will use.
///
/// Named explicitly rather than left to `rustls`'s process default, because
/// this binary may already carry another rustls user -- the calendar fetcher
/// does -- and two providers in one process makes "the default" ambiguous
/// enough to panic at handshake time. Calling it twice is harmless.
pub fn install_crypto_provider() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

/// A sink that sends to the window and to every connected device.
pub fn fanout(local: Arc<dyn EventSink>, broadcaster: Arc<Broadcaster>) -> Arc<dyn EventSink> {
    Arc::new(Fanout::new(vec![local, broadcaster]))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn root_and_the_listed_users_may_reach_the_administrators_socket_and_nobody_else() {
        assert!(peer_allowed(0, &[]), "root is the administrator of last resort");
        assert!(peer_allowed(1000, &[1000]));
        assert!(peer_allowed(1001, &[1000, 1001]));
        assert!(!peer_allowed(1002, &[1000, 1001]));
        assert!(!peer_allowed(1000, &[]));
    }

    /// A peer this process itself is: the real thing the accept loop asks,
    /// on a socket pair, so the credentials read are the operating
    /// system's and not a stand-in.
    #[tokio::test]
    async fn a_listener_serves_a_peer_that_is_allowed_and_skips_one_that_is_not() {
        use axum::serve::Listener;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("admin.sock");
        let inner = tokio::net::UnixListener::bind(&path).unwrap();
        // This test process's own user: found from its own connection.
        let probe = tokio::net::UnixStream::connect(&path).await.unwrap();
        let (accepted, _) = inner.accept().await.unwrap();
        let me = accepted.peer_cred().unwrap().uid();
        drop((probe, accepted));

        // Allowed: handed on.
        let mut listener = CredentialedListener { inner, allowed: vec![me] };
        let _client = tokio::net::UnixStream::connect(&path).await.unwrap();
        let (stream, _) = listener.accept().await;
        assert_eq!(stream.peer_cred().unwrap().uid(), me);

        // Not allowed (unless this test runs as root, which is allowed
        // whatever the list says): never handed on.
        if me != 0 {
            listener.allowed = vec![me.wrapping_add(1)];
            let _second = tokio::net::UnixStream::connect(&path).await.unwrap();
            let waited =
                tokio::time::timeout(std::time::Duration::from_millis(300), listener.accept())
                    .await;
            assert!(waited.is_err(), "a peer that was not on the list was served");
        }
    }
}
