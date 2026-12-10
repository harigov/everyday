//! `jatayu pair`: a pairing link for a vault that is already being served.
//!
//! This command opens no vault. The process serving one holds its writer's
//! lock and keeps its pairing codes in memory, so a code minted anywhere else
//! would be a link to nothing. It asks that process instead, over the control
//! socket it answers on: the desktop app while sharing is on, `jatayu serve`,
//! or -- with `--user` -- a server holding several people's vaults. See
//! `jatayu_server::control`.

use crate::args::Cli;
use jatayu_core::{Error, Result};

/// What `jatayu pair` was asked for.
#[cfg_attr(not(unix), allow(dead_code))]
pub(crate) struct PairOptions<'a> {
    pub user: Option<&'a str>,
    pub desktop: bool,
    pub host: Option<&'a str>,
    pub link_only: bool,
}

#[cfg(not(unix))]
pub(crate) fn pair(_cli: &Cli, _options: PairOptions<'_>) -> Result<()> {
    Err(Error::Unsupported(
        "`jatayu pair` needs a Unix system; add a device from Settings, Vault, Sharing instead",
    ))
}

#[cfg(unix)]
pub(crate) fn pair(cli: &Cli, options: PairOptions<'_>) -> Result<()> {
    use serde_json::Value;

    let invitation: Value = match options.user {
        Some(handle) => for_a_person(cli, handle, &options)?,
        None => for_this_vault(cli, &options)?,
    };
    let url = invitation
        .get("url")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::Invalid("the server answered without a link".into()))?;
    if options.link_only {
        println!("{url}");
        return Ok(());
    }
    println!("{}", crate::serve::terminal_qr(url));
    println!("{url}");
    println!();
    match options.user {
        Some(handle) => println!(
            "Good once, for five minutes. The device adds {}'s vault once their password is \
             entered on it.",
            handle.trim().to_lowercase()
        ),
        None => println!(
            "Good once, for five minutes. The device adds this vault once its password is \
             entered on it."
        ),
    }
    Ok(())
}

/// The personal case: whichever process is serving the vault this command
/// would otherwise open.
#[cfg(unix)]
fn for_this_vault(cli: &Cli, options: &PairOptions<'_>) -> Result<serde_json::Value> {
    use jatayu_server::control::{Request, ask, socket_paths};

    if cli.root.is_some() {
        return Err(Error::Invalid(
            "--root names a server holding several people's vaults: say whose device this is \
             with --user"
                .into(),
        ));
    }
    let request =
        Request::Pair { desktop: options.desktop, host: options.host.map(str::to_string) };
    let candidates = vault_candidates(cli.vault.clone());
    for vault in &candidates {
        for socket in socket_paths(vault) {
            if let Some(answer) = ask(&socket, &request) {
                return answer.map_err(Error::Invalid);
            }
        }
    }
    let shown = candidates.first().map(|p| p.display().to_string()).unwrap_or_default();
    Err(Error::Invalid(format!(
        "nothing is serving the vault at {shown}. Turn sharing on in Jatayu (Settings, Vault, \
         Sharing) or start `jatayu serve`, then run this again."
    )))
}

/// The vaults to look for a server of, in order: the one named, or else the
/// one the app last opened and then the default -- which are the same folder
/// for most people, and asked once.
#[cfg(unix)]
fn vault_candidates(named: Option<std::path::PathBuf>) -> Vec<std::path::PathBuf> {
    if let Some(named) = named {
        return vec![named];
    }
    let mut out = Vec::new();
    for path in
        [jatayu_vault::last_vault(), Some(jatayu_vault::default_vault_dir())].into_iter().flatten()
    {
        if !out.contains(&path) {
            out.push(path);
        }
    }
    out
}

/// A server holding several people's vaults: its control socket mints a code
/// for that person.
#[cfg(unix)]
fn for_a_person(cli: &Cli, handle: &str, options: &PairOptions<'_>) -> Result<serde_json::Value> {
    use serde_json::json;

    let handle = handle.trim().to_lowercase();
    if handle.is_empty() {
        return Err(Error::Invalid("--user needs the person's sign-in name".into()));
    }
    let layout = crate::users::server_layout(cli.root.as_deref(), cli.runtime.as_deref())?;
    let mut request = json!({ "op": "pair", "handle": handle, "desktop": options.desktop });
    if let Some(host) = options.host {
        request["host"] = json!(host);
    }
    match crate::users::ask_server(&crate::users::control_socket(&layout), &request) {
        Some(answer) => answer,
        None => Err(Error::Invalid(format!(
            "no server is running under {}. A pairing code lives in the running server's \
             memory: start it with `jatayu serve --multi-user --root {}` and run this again.",
            layout.root().display(),
            layout.root().display()
        ))),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_named_vault_is_the_only_one_asked() {
        let named = std::path::PathBuf::from("/somewhere/else");
        assert_eq!(vault_candidates(Some(named.clone())), vec![named]);
    }

    #[test]
    fn without_a_name_each_candidate_is_asked_once() {
        let candidates = vault_candidates(None);
        let mut unique = candidates.clone();
        unique.dedup();
        assert_eq!(candidates, unique);
        assert!(candidates.contains(&jatayu_vault::default_vault_dir()));
    }
}
