//! `jatayu serve`: the headless half of "one vault, many windows", and
//! the QR code a pairing link is drawn as for a terminal that has no screen
//! to show a picture on.

use crate::mcp_pipe::{command_error, serve_mcp};
use jatayu_core::{Error, Result, Vault};

pub struct ServeOptions<'a> {
    /// Address for the vault server itself.
    pub listen: &'a str,
    pub port: u16,
    /// Print a pairing link and a QR code before serving.
    pub pair: bool,
    pub no_remote_unlock: bool,
    pub no_tls: bool,
    /// Serve the MCP endpoint too. See the flag's own documentation for why
    /// this is not read from `mcp.json`.
    pub mcp: bool,
    pub mcp_listen: Option<&'a str>,
    /// Open the interface to a browser on the tailnet too. See the flag's
    /// own documentation for why this is not read from `web.json`.
    pub web: bool,
    pub web_ui: Option<&'a std::path::Path>,
}

/// What a running service needs besides its listeners: the assistant's
/// scheduler, background jobs and the mail supervisor, with the handles to
/// stop them. One person's, so a server holding several people's vaults has
/// one of these for each.
pub(crate) struct Brought {
    pub supervisor: std::sync::Arc<jatayu_service::supervisor::Supervisor>,
    /// Tells the scheduler and the job worker to finish their tick and stop.
    pub stop: tokio::sync::watch::Sender<bool>,
    pub scheduling: tokio::task::JoinHandle<()>,
    pub working: tokio::task::JoinHandle<()>,
}

/// Start everything that runs behind a service rather than in front of it.
///
/// This is the body `jatayu serve` always had after its listeners were up,
/// moved here so that a server holding several people's vaults can do the
/// same for each person without a second copy to drift. `sink` is the
/// service's final event sink, installed before the supervisor is built so
/// its own announcements reach it; the personal server passes the one it
/// already settled on.
///
/// The scheduler and jobs do nothing until the vault is unlocked.
pub(crate) fn bring_up(
    service: std::sync::Arc<jatayu_service::Service>,
    sink: std::sync::Arc<dyn jatayu_service::events::EventSink>,
) -> Brought {
    service.set_events(sink);
    // The assistant's routines, on the caller's runtime. This is the shape the
    // feature was built for: a machine under a desk, no window anywhere, and a
    // seven o'clock brief that happens anyway.
    let (stop, listen) = tokio::sync::watch::channel(false);
    let scheduling = tokio::spawn(jatayu_service::scheduler::run(service.clone(), listen.clone()));
    // Background jobs, beside the scheduler and stopped with it -- see
    // `jatayu_service::jobs`.
    let working = tokio::spawn(jatayu_service::jobs::run(service.clone(), listen));

    // Mail's per-account sync tasks, tied to this vault's lock through
    // `Service::locked` and `Service::unlocked` -- see
    // `jatayu_service::supervisor`'s module doc. Built after the sink is set,
    // so its announcements reach it.
    let supervisor =
        std::sync::Arc::new(jatayu_service::supervisor::Supervisor::new(service.events()));
    service.set_supervisor(supervisor.clone());
    // Chat links, on the supervisor just installed: a machine under a desk is
    // exactly where a phone's questions should be answered from. If the vault
    // is already open and unlocked (`--keychain`), this starts every
    // switched-on link straight away; otherwise unlocking does.
    service.set_chat_runner(std::sync::Arc::new(jatayu_chat::Runner));
    // The refreshers likewise: unlocking starts them on a vault that needs it,
    // and nothing else will on one that is already open.
    service.start_refreshers();
    Brought { supervisor, stop, scheduling, working }
}

pub(crate) fn serve(
    vault: Vault,
    vault_path: &std::path::Path,
    options: ServeOptions<'_>,
) -> Result<()> {
    let ServeOptions { listen, port, pair, no_remote_unlock, no_tls, mcp, mcp_listen, web, web_ui } =
        options;
    // Before anything binds: a missing interface is a mistake to report, not
    // something to find out from a browser.
    let web_assets = if web { Some(web_assets(web_ui)?) } else { None };
    let ip: std::net::IpAddr =
        listen.parse().map_err(|_| Error::Invalid(format!("{listen} is not an address")))?;
    let config = jatayu_server::Config {
        listen: std::net::SocketAddr::new(ip, port),
        enabled: true,
        allow_remote_unlock: !no_remote_unlock,
        no_tls,
    };

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| Error::Invalid(format!("could not start a runtime: {e}")))?;

    runtime.block_on(async move {
        jatayu_server::install_crypto_provider();
        let dir = jatayu_vault::config_dir();
        let parts = jatayu_server::prepare(&dir, &config).map_err(command_error)?;
        let registry = parts.registry.clone();
        let broadcaster = parts.broadcaster.clone();

        let name = vault.name();
        let locked = !vault.is_unlocked();
        let service = std::sync::Arc::new(jatayu_service::Service::new());
        service.set(vault);
        service.set_events(broadcaster.clone());

        let running = jatayu_server::start(service.clone(), parts, &config, name.clone())
            .await
            .map_err(command_error)?;
        // Findable on the local network for as long as the process serves,
        // unless it listens on loopback only, under this machine's name
        // rather than the vault's. Dropped on the way out.
        let announcer = jatayu_server::discovery::Announcer::start_for(
            &jatayu_server::discovery::machine_name(),
            running.address,
            running.fingerprint(),
        );

        // MCP, on the same runtime and -- this is the part that matters --
        // the same `Registry`. Two of those over one `devices.json` write
        // the whole list each and silently erase each other's rows; see
        // `Registry`'s own doc.
        let mcp_running = if mcp {
            Some(serve_mcp(&dir, mcp_listen, service.clone(), registry.clone()).await?)
        } else {
            let config = jatayu_server::mcp::Config::load(&dir);
            if config.enabled {
                // The switch in the settings panel is on, and this process is
                // deliberately not reading it. Saying so is the whole point:
                // a field that is quietly ignored by one of its two readers
                // is worse than one that is not there.
                eprintln!(
                    "note: mcp.json has the MCP server switched on. This command does not \
                     act on that switch;\n      pass --mcp to serve it here."
                );
            }
            None
        };
        // A browser on the tailnet, over the same service and the same
        // `Registry` -- its password attempts share the unlock lockout a
        // paired device's do.
        let web_running = match web_assets {
            Some(assets) => {
                let mut config = jatayu_server::web::Config::load(&dir);
                config.enabled = true;
                let web = jatayu_server::web::Web::start(
                    service.clone(),
                    registry.clone(),
                    assets,
                    config,
                    name.clone(),
                );
                // Long enough for a first certificate; it keeps trying after
                // this either way, and says so below.
                web.first_look(std::time::Duration::from_secs(90)).await;
                let status = web.status();
                match (&status.problem, status.urls.first()) {
                    (None, Some(url)) => println!("In a browser:  {url}"),
                    (Some(problem), _) => {
                        eprintln!("warning: web access is not answering yet ({problem})");
                        eprintln!("         it will keep trying once a minute");
                    }
                    (None, None) => eprintln!("warning: web access is not answering yet"),
                }
                Some(web)
            }
            None => None,
        };

        // Every sink, so `lock_state` reaches every paired device, every open
        // MCP stream -- which is what tells a client that connected to a
        // locked vault to ask for the catalogue again -- and every browser,
        // whose sessions end with it.
        {
            let mut sinks: Vec<std::sync::Arc<dyn jatayu_service::events::EventSink>> =
                vec![broadcaster.clone()];
            if let Some(running) = &mcp_running {
                sinks.push(running.server.clone());
                println!("MCP endpoint: http://{}/mcp", running.address);
            }
            if let Some(web) = &web_running {
                sinks.push(web.sink());
            }
            if sinks.len() > 1 {
                service.set_events(std::sync::Arc::new(jatayu_server::Fanout::new(sinks)));
            }
        }

        // The assistant's routines, jobs, mail sync tasks, chat links and
        // refreshers, on this runtime rather than one of their own. The
        // sinks above are all in place, so the supervisor built inside
        // announces to whichever this run ended up with. See `bring_up`.
        let Brought { supervisor, stop: stop_scheduler, scheduling, working } =
            bring_up(service.clone(), service.events());

        // The local socket as well, always. It is how `jatayu new` writes
        // through a running server instead of coming up read-only beside it,
        // and how a browser-extension host will reach a vault that is not
        // shared on any network at all.
        #[cfg(unix)]
        let _socket = {
            // Named after the vault, not after the working directory. Two
            // `serve` processes on different vaults would otherwise collide on
            // one socket -- and any client looking the path up by the vault it
            // wants would find nothing there.
            let path = jatayu_server::socket_path(vault_path);
            match jatayu_server::serve_socket(running.server.clone(), path.clone()).await {
                Ok(stop) => {
                    println!("Local socket:  {}", path.display());
                    Some(stop)
                }
                Err(e) => {
                    eprintln!("warning: no local socket ({e})");
                    None
                }
            }
        };

        // And `jatayu pair`'s: a link for this vault while it is served,
        // from another terminal. See `jatayu_server::control`.
        #[cfg(unix)]
        let _control = {
            let pairing = jatayu_server::control::Pairing {
                server: running.server.clone(),
                listen: running.address,
                on_invite: None,
            };
            let path = jatayu_server::control::socket_path(vault_path);
            match jatayu_server::control::serve(path, pairing).await {
                Ok(stop) => Some(stop),
                Err(e) => {
                    eprintln!("warning: `jatayu pair` will not find this server ({e})");
                    None
                }
            }
        };

        println!("Serving {name} on {}", running.address);
        if locked {
            println!("The vault is locked. The first client to connect can unlock it.");
        }

        if pair {
            let code = registry.new_pairing_code();
            let host = jatayu_server::addresses::link_host(running.address);
            let invitation =
                jatayu_server::pairing::invitation(&host, running.fingerprint(), &code, &name);
            println!();
            println!("{}", terminal_qr(&invitation.url));
            println!("{}", invitation.url);
            println!();
            println!("Good once, for five minutes. The device asks for the vault's password.");
            println!("For another, run `jatayu pair` while this is serving.");
        }

        println!("Press Ctrl-C to stop.");
        stop_requested().await;
        println!();
        println!("Stopping.");
        // The scheduler first, and genuinely waited on. A routine mid-run is
        // spending money and holding the vault's writer, and locking
        // underneath it would fail its next tool call and strand its row
        // saying `Running`. The loop checks the flag between ticks, so this
        // returns as soon as the current tick does and immediately if none is
        // in flight.
        //
        // Not capped. A run has its own fifteen-minute timeout, which bounds
        // this, and a second Ctrl-C is how somebody says they meant it.
        let _ = stop_scheduler.send(true);
        if !scheduling.is_finished() {
            println!("Waiting for the assistant to finish what it was doing…");
        }
        tokio::select! {
            _ = scheduling => {}
            _ = tokio::signal::ctrl_c() => {
                println!("Stopping anyway. A run in flight will not be written down.");
            }
        }
        // Every supervised task next, the same way the vault's own lock
        // stops them -- see `Service::locked`. Bounded by each task's own
        // grace period rather than by a run's fifteen minutes, so this
        // cannot make Ctrl-C wait the way a routine mid-run could.
        // A background job is not waited for: research can take half an
        // hour, and the worker's sweep puts a job left `Running` back in the
        // queue the next time the vault is unlocked.
        working.abort();
        supervisor.stop_all().await;
        if let Some(web) = &web_running {
            web.stop_and_wait().await;
        }
        drop(announcer);
        running.stop();
        // Give the vault its checkpoint before the process goes.
        if let Some(v) = service.get() {
            let _ = v.flush();
            v.lock();
        }
        Ok(())
    })
}

/// The built interface `--web` serves: `--web-ui` (or `JATAYU_WEB_UI`)
/// when given, otherwise a `ui` folder beside this binary, otherwise the
/// repository's own `ui/dist` -- which is where `npm run build` leaves it
/// for somebody running from a checkout.
pub(crate) fn web_assets(asked: Option<&std::path::Path>) -> Result<jatayu_server::web::Assets> {
    let candidates: Vec<std::path::PathBuf> = match asked {
        Some(dir) => vec![dir.to_path_buf()],
        None => {
            let mut found = Vec::new();
            if let Some(dir) =
                std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("ui")))
            {
                found.push(dir);
            }
            found.push(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/dist"));
            found
        }
    };
    match candidates.iter().find(|dir| dir.join("index.html").is_file()) {
        Some(dir) => Ok(jatayu_server::web::Assets::folder(dir.clone())),
        None => Err(Error::Invalid(format!(
            "--web needs the built interface, and there is no index.html in {}. Run `npm run \
             build` in ui/, or point --web-ui at the folder it wrote.",
            candidates.iter().map(|d| d.display().to_string()).collect::<Vec<_>>().join(" or ")
        ))),
    }
}

/// A QR code drawn with half-block characters.
///
/// Two rows of the code per line, because a terminal cell is about twice as
/// tall as it is wide and a code drawn one row per line comes out stretched
/// enough that some scanners refuse it. Light on dark, with a quiet zone.
pub(crate) fn terminal_qr(url: &str) -> String {
    use qrcode::{Color, EcLevel, QrCode};
    let Ok(code) = QrCode::with_error_correction_level(url.as_bytes(), EcLevel::M) else {
        return String::new();
    };
    let width = code.width();
    let quiet = 2;
    let side = width + quiet * 2;
    let dark = |x: usize, y: usize| -> bool {
        if x < quiet || y < quiet || x >= width + quiet || y >= width + quiet {
            return false;
        }
        code[(x - quiet, y - quiet)] == Color::Dark
    };

    let mut out = String::new();
    for row in (0..side).step_by(2) {
        for x in 0..side {
            let top = dark(x, row);
            let bottom = row + 1 < side && dark(x, row + 1);
            // A dark module is drawn light: a terminal is usually dark, and a
            // scanner wants the *quiet zone* to be the lighter of the two.
            out.push(match (top, bottom) {
                (true, true) => ' ',
                (true, false) => '\u{2584}',
                (false, true) => '\u{2580}',
                (false, false) => '\u{2588}',
            });
        }
        out.push('\n');
    }
    out
}

/// Until somebody asks the server to stop: Ctrl-C at a terminal, or -- on a
/// Unix system -- the `SIGTERM` a service manager sends (`systemctl stop`, a
/// reboot). Both get the same orderly shutdown, so a server run as a service
/// still waits for its scheduler and locks its vault on the way out instead
/// of dying mid-write.
pub(crate) async fn stop_requested() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = term.recv() => {}
            }
            return;
        }
    }
    tokio::signal::ctrl_c().await.ok();
}
