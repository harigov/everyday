//! Turn a parsed [`Cli`] into an open vault and a verb run against it.
//!
//! Deciding whether a vault exists, opening it, and asking for a password
//! belong here; what each subcommand actually does lives in `verbs.rs`,
//! `serve.rs` and `mcp_pipe.rs`. Three commands -- `init`, `backend` and
//! `serve` -- are dispatched before the ordinary open-and-unlock below,
//! each for its own reason spelled out where it is checked.

use crate::args::{Cli, Command};
use crate::serve::{self, ServeOptions};
use crate::verbs;
use crate::{mcp_pipe, verbs::prompt_password};
use jatayu_core::{Error, Result};

pub fn run(cli: Cli) -> Result<()> {
    // A server holding several people's vaults, and the verbs that run it.
    // Dispatched before any single vault is looked for: there is none, and
    // that is the point -- each person's vault is theirs, opened when they
    // sign in, never by a command line.
    #[cfg(unix)]
    {
        if let Command::Serve { multi_user: true, .. } = &cli.command {
            return crate::serve_multi::serve_from_cli(&cli);
        }
        if let Command::Users(cmd) = &cli.command {
            return crate::users::users(&cli, cmd);
        }
        if let Command::Admin(cmd) = &cli.command {
            return crate::users::admin(&cli, cmd);
        }
    }
    #[cfg(not(unix))]
    if matches!(
        &cli.command,
        Command::Serve { multi_user: true, .. } | Command::Users(_) | Command::Admin(_)
    ) {
        return Err(Error::Unsupported(
            "a server holding several people's vaults needs a Unix system",
        ));
    }

    let path = cli.vault.clone().unwrap_or_else(jatayu_vault::default_vault_dir);

    // `init` is the one command that must not require an existing vault.
    if let Command::Init { backend, settings, name, no_encryption } = &cli.command {
        return verbs::init(
            &path,
            backend,
            settings,
            name,
            *no_encryption,
            cli.password.as_deref(),
        );
    }

    // `mcp` is the other command dispatched before a vault is even looked
    // for, and for a stronger reason than `init`'s: it must never open one.
    // See its own doc, and `docs/plans/mcp.md`'s "Streamable HTTP is the
    // transport; stdio is a pipe to it" -- the second process to open a
    // vault gets it read-only, which is the one failure mode this command
    // exists to make impossible rather than to handle.
    if let Command::Mcp { port, token } = &cli.command {
        return mcp_pipe::mcp(*port, token.clone());
    }

    // `pair` opens no vault either: the pairing code has to come from the
    // process serving it, which this asks. See `pair.rs`.
    if let Command::Pair { user, desktop, host, link_only } = &cli.command {
        return crate::pair::pair(
            &cli,
            crate::pair::PairOptions {
                user: user.as_deref(),
                desktop: *desktop,
                host: host.as_deref(),
                link_only: *link_only,
            },
        );
    }

    // `restore` makes a vault rather than opening one: the day it is needed
    // is the day there is none.
    if let Command::Restore { from, into, snapshot, config, files_to, unencrypted, location } =
        &cli.command
    {
        return crate::backups::restore(
            from,
            into,
            snapshot.clone(),
            *config,
            files_to.as_deref(),
            *unencrypted,
            location,
            cli.password.clone(),
        );
    }

    if !jatayu_vault::exists(&path) {
        return Err(Error::NoVault(path));
    }

    // `backend` is dispatched before the open below, and that is the whole
    // reason it works. Opening a vault opens its storage backend, so a vault
    // whose database has moved -- or whose database password has been
    // rotated -- cannot be opened at all, which is precisely the vault whose
    // backend settings need changing. It reads and rewrites the header and
    // touches nothing else. See `Vault::open_dormant`.
    if let Command::Backend { settings } = &cli.command {
        let vault = jatayu_vault::open_dormant(&path)?;
        return verbs::backend(&vault, settings, cli.password.as_deref());
    }

    // `serve` is the one command that may run against a *locked* vault, and
    // deliberately: an unattended server that had to be given a password would
    // be a server keeping one in an environment file. The first client to
    // connect unlocks it instead.
    if let Command::Serve {
        listen,
        port,
        pair,
        no_remote_unlock,
        no_tls,
        mcp,
        mcp_listen,
        web,
        web_ui,
        keychain,
        multi_user: _,
    } = &cli.command
    {
        let vault = jatayu_vault::open(&path)?;
        if let Some(password) = cli.password.as_deref()
            && !vault.is_unlocked()
        {
            vault.unlock(Some(password))?;
        }
        // A machine under a desk that reboots overnight. Best effort and
        // never fatal: a headless box with no keychain, or a key that no
        // longer fits, leaves the vault locked -- which is where it would
        // have been anyway, and the first client to connect can still open it.
        if *keychain && !vault.is_unlocked() {
            match jatayu_vault::autounlock::recall(&path).map(|k| vault.unlock_with_key(k.as_str()))
            {
                Some(Ok(())) => println!("Opened with the key from this machine's keychain."),
                Some(Err(e)) => eprintln!("warning: the key in the keychain did not fit ({e})"),
                None => {
                    eprintln!("warning: this machine has no key for that vault in its keychain")
                }
            }
        }
        // Started with `--keychain`: a reboot gets the key back on its own,
        // so the idle timer that forgets it for lack of activity is pointless
        // here -- it would only lock a server that unlocks itself again a
        // moment later, or that would need somebody to type a password
        // anyway if the keychain no longer has a working key. Checked once at
        // startup against whatever got the vault open, whether that was this
        // flag's own recall above or `--password`; not on every tick of the
        // scheduler that polls `forget_key_if_idle`. See
        // `Vault::seconds_until_forget_key`.
        if *keychain && vault.is_unlocked() {
            vault.set_key_in_keychain(jatayu_vault::autounlock::enabled(&path));
        }
        return serve::serve(
            vault,
            &path,
            ServeOptions {
                listen,
                port: *port,
                pair: *pair,
                no_remote_unlock: *no_remote_unlock,
                no_tls: *no_tls,
                mcp: *mcp,
                mcp_listen: mcp_listen.as_deref(),
                web: *web,
                web_ui: web_ui.as_deref(),
            },
        );
    }

    let vault = jatayu_vault::open(&path)?;
    if !vault.is_unlocked() {
        let password = match cli.password.clone() {
            Some(p) => p,
            None => prompt_password("Password: ")?,
        };
        vault.unlock(Some(&password))?;
    }

    match cli.command {
        Command::Init { .. } => unreachable!("handled above"),
        Command::Status => verbs::status(&vault),
        Command::Journal(cmd) => verbs::journal(&vault, cmd),
        Command::New { journal, title, tags, date, star } => {
            verbs::new_entry(&vault, journal, title, tags, date, star)
        }
        Command::List { journal, limit, starred, json } => {
            verbs::list(&vault, journal, limit, starred, json)
        }
        Command::Show { id, json } => verbs::show(&vault, &id, json),
        Command::Search { query, limit } => verbs::search(&vault, &query.join(" "), limit),
        Command::Delete { id } => verbs::delete(&vault, &id),
        Command::Export { path, parts, no_media, list } => {
            verbs::export(&vault, path.as_deref(), parts, !no_media, list)
        }
        Command::Import { path, parts, replace, yes } => {
            verbs::import(&vault, &path, parts, replace, yes)
        }
        Command::Passwd => verbs::passwd(&vault, cli.password.as_deref()),
        Command::Backup { dir } => verbs::backup(&vault, &dir),
        Command::Backups(cmd) => crate::backups::backups(vault, cmd),
        Command::Restore { .. } => unreachable!("handled above"),
        Command::Backend { .. } => unreachable!("handled above"),
        Command::Check => verbs::check(&vault),
        Command::Gc { include_recent } => {
            let grace = if include_recent {
                std::time::Duration::ZERO
            } else {
                jatayu_core::store::GC_GRACE
            };
            let n = vault.collect_garbage(grace)?;
            println!("reclaimed {n} unreferenced attachment(s)");
            Ok(())
        }
        Command::Serve { .. } => unreachable!("handled above"),
        Command::Mcp { .. } | Command::Pair { .. } => unreachable!("handled above"),
        Command::Users(_) | Command::Admin(_) => unreachable!("handled above"),
        Command::Do { name, arguments, list, confirm_destructive } => {
            verbs::run_tool(vault, name, &arguments, list, confirm_destructive)
        }
        Command::Demo => verbs::demo(&vault),
    }
}
