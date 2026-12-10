//! Command line surface: the argument types `clap` derives from.
//!
//! Nothing here does anything -- `app::run` is where a parsed `Cli` turns
//! into a vault being opened and a verb being run. Kept apart because a
//! flag's help text and its default value are a different kind of change
//! from what the verb behind it does, and the two used to live in one
//! file large enough that finding either meant scrolling past the other.

use clap::{Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(name = "jatayu", about = "A private journal", version, disable_help_subcommand = true)]
pub struct Cli {
    /// Vault directory. Defaults to the platform data directory.
    #[arg(long, short = 'C', global = true, env = "JATAYU_VAULT")]
    pub(crate) vault: Option<PathBuf>,

    /// Vault password. Prefer the prompt or `JATAYU_PASSWORD`; a password
    /// passed as an argument is visible to every process on the machine.
    #[arg(long, global = true, env = "JATAYU_PASSWORD", hide_env_values = true)]
    pub(crate) password: Option<String>,

    /// The state directory of a server holding several people's vaults
    /// (`serve --multi-user`, `users`, `admin`). Everything the server keeps
    /// is under it: the directory of people, the system vault, each person's
    /// vault and files.
    #[arg(long, global = true, env = "JATAYU_ROOT", value_name = "DIR")]
    pub(crate) root: Option<PathBuf>,

    /// Where a multi-user server keeps its memory-backed scratch and its
    /// administrator's socket: systemd's `RuntimeDirectory`, say. Defaults to
    /// `run` under `--root`.
    #[arg(long, global = true, env = "JATAYU_RUNTIME", value_name = "DIR")]
    pub(crate) runtime: Option<PathBuf>,

    #[command(subcommand)]
    pub(crate) command: Command,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Create a new vault.
    Init {
        /// Storage backend: `sqlite` for a database in the vault folder,
        /// `postgres` for one on a server.
        #[arg(long, default_value = jatayu_vault::DEFAULT_BACKEND)]
        backend: String,
        /// Backend setting, as `key=value`. Repeatable.
        ///
        /// What a backend needs depends on the backend: `sqlite` needs
        /// nothing, `postgres` needs
        /// `--set url=postgresql://user:password@host:5432/database` and
        /// optionally `--set schema=jatayu`. Settings are sealed under the
        /// vault password, so a URL given here does not end up readable in
        /// the vault header -- but it does end up in this shell's history,
        /// which is worth a thought before pasting a production credential.
        #[arg(long = "set", value_name = "KEY=VALUE")]
        settings: Vec<String>,
        /// Name shown in the app.
        #[arg(long, default_value = "My Journal")]
        name: String,
        /// Create the vault *without* encryption. Everything is stored in
        /// the clear; only do this if the vault sits on encrypted storage.
        #[arg(long)]
        no_encryption: bool,
    },
    /// Serve this vault to other copies of Jatayu.
    ///
    /// The headless half of "one vault, many windows": a machine under a desk
    /// or in a container holds the vault, and the app on a laptop or a phone
    /// connects to it. What that machine keeps is the key, the search index,
    /// the calendar feeds and the assistant; a client keeps a device token and
    /// nothing about the data at all.
    ///
    /// It starts *locked* unless a password is given, so an unattended server
    /// does not have to hold one in an environment file: the first client to
    /// connect unlocks it.
    Serve {
        /// Address to answer on. `0.0.0.0` means every network on this
        /// machine, which is what a private network wants.
        #[arg(long, default_value_t = String::from("0.0.0.0"))]
        listen: String,
        /// Port to answer on.
        #[arg(long, default_value_t = jatayu_server::DEFAULT_PORT)]
        port: u16,
        /// Print a pairing link and a QR code, then keep serving.
        #[arg(long)]
        pair: bool,
        /// Refuse to unlock over the network; the password must be given here.
        #[arg(long)]
        no_remote_unlock: bool,
        /// Terminate TLS somewhere else -- a reverse proxy holding a real
        /// certificate. Clients then pin nothing and must reach it over https.
        #[arg(long)]
        no_tls: bool,
        /// Also serve the MCP endpoint, so an agent on this machine can use
        /// this vault.
        ///
        /// Opt-in here rather than read from `mcp.json`'s switch, and the
        /// distinction is deliberate. That switch is thrown by somebody at a
        /// keyboard, for a listener that answers only on loopback; this is a
        /// daemon an operator starts, often on a machine other people can
        /// reach. The two are different decisions, and a configuration
        /// directory that travels -- synced dotfiles, a shared home, an image
        /// baked from somebody's laptop -- must not make the first one into
        /// the second. The port and the token still come from `mcp.json`.
        #[arg(long)]
        mcp: bool,
        /// Answer MCP on this address instead of the one `mcp.json` names.
        ///
        /// Takes `ADDR` or `ADDR:PORT`. There is no TLS on this endpoint --
        /// an MCP client has no way to pin a certificate -- so anything but a
        /// loopback address is plaintext on a network, and is never chosen
        /// for you.
        #[arg(long, value_name = "ADDR")]
        mcp_listen: Option<String>,
        /// Also open the interface to a browser on this machine's tailnet.
        ///
        /// Opt-in here for the same reason as `--mcp`: the switch in the
        /// desktop app's settings is somebody at a keyboard deciding, and a
        /// configuration directory that travels must not decide it for a
        /// daemon. Everything else -- the port, which tailnet devices may
        /// connect -- still comes from `web.json`. Answers only on this
        /// machine's Tailscale addresses, with Tailscale's certificate; see
        /// `docs/plans/web-access.md`.
        #[arg(long)]
        web: bool,
        /// Where the built interface is, for `--web` (`npm run build` in
        /// `ui/` writes it to `ui/dist`).
        #[arg(long, value_name = "DIR", env = "JATAYU_WEB_UI")]
        web_ui: Option<std::path::PathBuf>,
        /// Open the vault with the key this machine has in its keychain,
        /// rather than waiting for a client to type a password.
        ///
        /// Only works where the desktop app has been told to keep one --
        /// Settings, Vault, "open this vault without a password". A headless
        /// machine with no keychain says so and carries on locked.
        #[arg(long)]
        keychain: bool,
        /// Serve several people's vaults from one process, each sealed under
        /// its own key, instead of one vault. Needs `--root`.
        ///
        /// Everything else about a server holding several people differs
        /// too: nobody's vault is opened at start (each person's opens when
        /// they sign in), people join by invitation (`jatayu users add`),
        /// files are always sealed, and the machine keeps no key that could
        /// open anybody's vault. `--pair`, `--keychain` and `--password` mean
        /// nothing there and are refused.
        #[arg(long)]
        multi_user: bool,
    },
    /// Let another program's model use this vault, over stdio.
    ///
    /// A pipe, not a second server: every line read from stdin is posted to
    /// the MCP listener a running Jatayu already serves on a loopback
    /// port, and every reply comes back as a line on stdout. This command
    /// opens no vault of its own -- the second process to open one gets it
    /// read-only, which would mean every tool that writes failing forever,
    /// silently, from inside whatever agent called it. It reads the port and
    /// the token out of `mcp.json` instead, the same file the settings panel
    /// writes, and forwards to whichever process already holds the vault
    /// open.
    ///
    /// The listener this talks to is a separate switch, off by default --
    /// Settings, Vault, "Let an AI agent use this vault". With it off there
    /// is nothing on the other end of this pipe, which is reported as a
    /// JSON-RPC error on stdout rather than by this process dying with no
    /// explanation the calling agent can show anybody.
    Mcp {
        /// Talk to a listener on this port instead of the one `mcp.json`
        /// names. Useful when this user's configuration directory is not
        /// the default one, or when pointing this at a listener started by
        /// hand for testing.
        #[arg(long)]
        port: Option<u16>,
        /// Authenticate with this token instead of the one `mcp.json`
        /// names, for the same reasons as `--port`.
        #[arg(long)]
        token: Option<String>,
    },
    /// Print a link that adds another device to a vault being served.
    ///
    /// Asks whatever is serving the vault -- the desktop app with sharing on,
    /// or `jatayu serve` -- for a one-time code, good for five minutes, and
    /// prints the link and its QR code. Opens no vault itself. The device
    /// that uses the link also asks for the vault's password: the link alone
    /// adds nothing.
    ///
    /// With `--user`, a link that adds a device for one person on a server
    /// holding several people's vaults (`serve --multi-user`, found by
    /// `--root`); the device then asks for that person's password.
    Pair {
        /// On a server holding several people's vaults, the person whose
        /// device this is, by their sign-in name.
        #[arg(long, value_name = "NAME")]
        user: Option<String>,
        /// The device is another desktop of yours, which the assistant may
        /// use to open a link or type while you sit at it -- rather than a
        /// phone.
        #[arg(long)]
        desktop: bool,
        /// The address to put in the link, as `HOST` or `HOST:PORT`, when
        /// the one picked is not the one the device can reach: this
        /// machine's MagicDNS name, say. The port is the server's when none
        /// is given.
        #[arg(long, value_name = "HOST")]
        host: Option<String>,
        /// Print only the link, without the QR code or the note.
        #[arg(long)]
        link_only: bool,
    },
    /// The people on a server holding several people's vaults.
    ///
    /// Talks to the running server over the administrator's socket when there
    /// is one, and otherwise works on the server's files directly. Never
    /// reads anybody's vault: it knows names, states and dates.
    #[command(subcommand)]
    Users(UsersCmd),
    /// The server's own side: its system vault, which holds the shared
    /// models and keys, and an administrator's token.
    #[command(subcommand)]
    Admin(AdminCmd),
    /// Run one of the assistant's tools, with no model in the loop.
    ///
    /// The same verbs the assistant has, for a script or a keyboard shortcut.
    /// `jatayu do list_tools` is not a thing -- use `--list`.
    Do {
        /// Tool name, as `--list` prints it.
        #[arg(required_unless_present = "list")]
        name: Option<String>,
        /// Arguments, as one JSON object.
        #[arg(default_value = "{}")]
        arguments: String,
        /// Print every tool this vault offers and stop.
        #[arg(long)]
        list: bool,
        /// Allow a tool that deletes something. There is no undo.
        #[arg(long)]
        confirm_destructive: bool,
    },
    /// Show vault status.
    Status,
    /// Work with journals.
    #[command(subcommand)]
    Journal(JournalCmd),
    /// Write a new entry. The body is read from stdin.
    New {
        /// Journal name or id. Defaults to the first journal.
        #[arg(long, short)]
        journal: Option<String>,
        #[arg(long, short)]
        title: Option<String>,
        /// Repeatable.
        #[arg(long = "tag", short = 'g')]
        tags: Vec<String>,
        /// Date to file the entry under, as `YYYY-MM-DD`. Defaults to today.
        #[arg(long)]
        date: Option<String>,
        #[arg(long)]
        star: bool,
    },
    /// List entries.
    List {
        #[arg(long, short)]
        journal: Option<String>,
        #[arg(long, default_value_t = 20)]
        limit: u32,
        #[arg(long)]
        starred: bool,
        /// Emit JSON instead of a table.
        #[arg(long)]
        json: bool,
    },
    /// Print one entry as Markdown.
    Show {
        id: String,
        #[arg(long)]
        json: bool,
    },
    /// Full-text search.
    Search {
        query: Vec<String>,
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
    /// Delete an entry.
    Delete { id: String },
    /// Write your data out in formats other programs read.
    ///
    /// A `.zip` path gets an archive; anything else gets the same files in a
    /// folder. Either way it is Markdown, iCalendar and CSV, with no Every
    /// Day format anywhere in it -- see `jatayu export --list`.
    ///
    /// This is not a backup. It is your writing with the encryption taken
    /// off, and it leaves out the assistant's key and the devices you have
    /// paired. `jatayu backup` is the one that copies the vault sealed.
    Export {
        /// Where to write it. Not needed with `--list`.
        path: Option<PathBuf>,
        /// Which apps, by id. Repeatable. All of them by default.
        #[arg(long = "part", value_name = "ID")]
        parts: Vec<String>,
        /// Leave out photographs, video and cover art.
        #[arg(long)]
        no_media: bool,
        /// Say what could be exported, and how much of it there is, then stop.
        #[arg(long)]
        list: bool,
    },
    /// Read an export back in.
    ///
    /// Takes an archive or a folder -- including a folder of Markdown that
    /// was never an export at all. Says what it found and stops unless
    /// `--yes` is given, because reading one in changes records.
    Import {
        path: PathBuf,
        /// Which apps, by id. Repeatable. Everything readable by default.
        #[arg(long = "part", value_name = "ID")]
        parts: Vec<String>,
        /// Overwrite records this vault already has, rather than leaving them.
        #[arg(long)]
        replace: bool,
        /// Do it. Without this, nothing is written and what would happen is
        /// printed.
        #[arg(long)]
        yes: bool,
    },
    /// Change the vault password.
    Passwd,
    /// Copy the whole vault, sealed as it is, into a directory.
    ///
    /// The copy opens with the same password and needs no restore step.
    /// For copies made on a schedule, kept to a number, in a folder or a
    /// bucket, see `jatayu backups`.
    Backup { dir: PathBuf },
    /// Sealed, date-stamped backups in a folder or a bucket, as Settings →
    /// Backup makes them.
    #[command(subcommand)]
    Backups(BackupsCmd),
    /// Lay a backup down as a vault that opens with the same password.
    ///
    /// Needs no vault of its own -- this is for the day the vault is gone.
    /// The folder must be empty or not exist yet.
    Restore {
        /// Where the backups are: a folder, `s3://bucket/prefix` or
        /// `gs://bucket/prefix`.
        from: String,
        /// The folder to restore into.
        into: PathBuf,
        /// Which copy, by name (`jatayu backups list`). The newest by
        /// default.
        #[arg(long)]
        snapshot: Option<String>,
        /// Also put this computer's settings back -- paired devices, the
        /// server's certificate, the MCP token -- into the settings folder,
        /// never over a file that is already there.
        #[arg(long)]
        config: bool,
        /// Put the files folder's copy here rather than where the restored
        /// vault's settings say the folder is -- for a different machine, or
        /// a different user, than the one that made the backup.
        #[arg(long = "files-to", value_name = "DIR")]
        files_to: Option<PathBuf>,
        /// Restore a backup whose header says the vault had no password.
        /// Refused without this: that header is a plain file anybody who can
        /// write to the backup's place could have replaced, and an
        /// unencrypted backup is sealed under a key everybody knows. Say it
        /// only for a vault that never had a password, from a place only you
        /// can write to.
        #[arg(long)]
        unencrypted: bool,
        #[command(flatten)]
        location: LocationArgs,
    },
    /// Show or change what this vault's storage backend is configured with.
    ///
    /// The place to fix a database password that has been rotated, or a
    /// server that has moved, without recreating the vault. Takes effect the
    /// next time the vault is opened.
    Backend {
        /// Backend setting, as `key=value`. Repeatable, and merged with what
        /// is already there. With none, the current configuration is listed.
        #[arg(long = "set", value_name = "KEY=VALUE")]
        settings: Vec<String>,
    },
    /// Check the vault for storage-level damage.
    Check,
    /// Delete attachments no entry references.
    Gc {
        /// Also collect attachments written in the last day.
        ///
        /// Off by default: an attachment is unreferenced from the moment it
        /// is stored until the entry embedding it is saved, so a young
        /// orphan may simply be a draft open in another window.
        #[arg(long)]
        include_recent: bool,
    },
    /// Fill the vault with sample content, for trying the app out.
    Demo,
}

/// How to reach a bucket named on the command line.
#[derive(clap::Args, Debug, Clone, Default)]
pub struct LocationArgs {
    /// S3: the bucket's region, when the profile does not say.
    #[arg(long)]
    pub region: Option<String>,
    /// S3: the base URL of an S3-compatible service (R2, B2, MinIO…).
    #[arg(long)]
    pub endpoint: Option<String>,
    /// S3: which profile in `~/.aws` to use.
    #[arg(long)]
    pub profile: Option<String>,
    /// Google Cloud Storage: a key file to use instead of the application
    /// default credentials.
    #[arg(long)]
    pub credentials_file: Option<String>,
}

#[derive(Subcommand, Debug)]
pub enum BackupsCmd {
    /// Where backups go, how often, and how the last one went.
    Status,
    /// Make a backup now: to where Settings → Backup says, or to `--to`.
    Run {
        /// A folder, `s3://bucket/prefix` or `gs://bucket/prefix`, instead
        /// of the destination Settings chose.
        #[arg(long)]
        to: Option<String>,
        /// How many copies to keep there, this one included. Settings' own
        /// number by default.
        #[arg(long)]
        keep: Option<u32>,
        /// Leave this computer's settings out of the copy.
        #[arg(long)]
        no_config: bool,
        #[command(flatten)]
        location: LocationArgs,
    },
    /// List the copies kept.
    List {
        /// Somewhere other than the destination Settings chose.
        from: Option<String>,
        #[command(flatten)]
        location: LocationArgs,
    },
    /// Check that every copy is whole.
    Verify {
        from: Option<String>,
        /// Also download and open every piece of the newest copy -- the only
        /// check that no byte has changed, and as large as the vault.
        #[arg(long)]
        read: bool,
        #[command(flatten)]
        location: LocationArgs,
    },
}

#[derive(Subcommand, Debug)]
pub enum JournalCmd {
    List,
    New {
        name: String,
        #[arg(long)]
        color: Option<String>,
        #[arg(long)]
        icon: Option<String>,
    },
    Delete {
        name: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cli_surface_is_well_formed() {
        // Catches conflicting short flags and bad defaults at test time
        // rather than on the user's first run.
        use clap::CommandFactory;
        Cli::command().debug_assert();
    }

    #[test]
    fn an_amount_takes_a_unit_and_refuses_anything_else() {
        assert_eq!(parse_amount("5M"), Ok(5_000_000));
        assert_eq!(parse_amount("2k"), Ok(2_000));
        assert_eq!(parse_amount("1B"), Ok(1_000_000_000));
        assert_eq!(parse_amount("1,500,000"), Ok(1_500_000));
        assert_eq!(parse_amount(" 42 "), Ok(42));
        assert_eq!(parse_amount("0"), Ok(0));
        for bad in ["", "M", "five", "1.5M", "-3", "5MM", "1e6"] {
            assert!(parse_amount(bad).is_err(), "{bad:?}");
        }
        assert!(parse_amount("99999999999999999999").is_err());
        assert!(parse_amount("99999999999B").is_err());
    }

    #[test]
    fn a_clear_needs_somebody_and_cannot_be_asked_with_none() {
        use clap::Parser;
        let ok = Cli::try_parse_from(["jatayu", "users", "limits", "alma", "--clear"]);
        assert!(ok.is_ok(), "{ok:?}");
        assert!(Cli::try_parse_from(["jatayu", "users", "limits", "--clear"]).is_err());
        assert!(
            Cli::try_parse_from(["jatayu", "users", "limits", "alma", "--none", "--clear"])
                .is_err()
        );
        let set = Cli::try_parse_from(["jatayu", "users", "limits", "--large", "5M"]).unwrap();
        match set.command {
            Command::Users(UsersCmd::Limits { handle: None, caps, none: false, clear: false }) => {
                assert_eq!(caps.large, Some(5_000_000));
                assert!(caps.any());
            }
            other => panic!("{other:?}"),
        }
    }
}

#[derive(Subcommand, Debug)]
pub enum UsersCmd {
    /// Invite somebody. Prints a link and a code to give them; they choose
    /// their own password when they join, so nobody else ever knows it.
    Add {
        /// What they sign in as: letters, digits, `.`, `_` and `-`.
        handle: String,
        /// Their name, as shown to them. Defaults to the handle.
        #[arg(long)]
        name: Option<String>,
        /// How many days the invitation lasts.
        #[arg(long, default_value_t = 3)]
        days: u32,
        /// The address clients reach this server at, as `HOST` or
        /// `HOST:PORT`. Defaults to this machine's first network address.
        #[arg(long, value_name = "HOST")]
        host: Option<String>,
        /// The port the server answers on, when `--host` names none.
        #[arg(long, default_value_t = jatayu_server::DEFAULT_PORT)]
        port: u16,
        /// The server answers without TLS (a reverse proxy holds the
        /// certificate): the link then pins nothing.
        #[arg(long)]
        no_tls: bool,
    },
    /// List everybody: handle, name, state, last sign-in.
    List,
    /// Stop somebody signing in and revoke their devices. Their data stays.
    Disable { handle: String },
    /// Let a disabled person sign in again. Their devices stay revoked.
    Enable { handle: String },
    /// Take somebody out of the directory. Their files are left where they
    /// are, still sealed, and their folder is named so it can be deleted by
    /// hand; this never deletes a person's data.
    Remove {
        handle: String,
        /// Say it again, to be sure.
        #[arg(long)]
        yes: bool,
    },
    /// What each person has used of the shared models this month: requests,
    /// tokens, minutes of speech, pictures. Counts only -- never what was
    /// asked or answered.
    Usage {
        /// A month, as `YYYY-MM`. This month by default.
        #[arg(long)]
        month: Option<String>,
    },
    /// Monthly caps on the shared models: the default for everybody, or one
    /// person's own.
    ///
    /// With no flag it lists what is in force. With flags it sets the caps
    /// named and leaves the rest unlimited: a person's own caps replace the
    /// default as a whole, never field by field. `--none` gives no limit at
    /// all; `--clear HANDLE` takes a person's own caps away so the default
    /// applies to them again. A number takes `K`, `M` or `B` after it:
    /// `--large 5M` is five million.
    Limits {
        /// Whose caps. Without one, the default for everybody.
        handle: Option<String>,
        #[command(flatten)]
        caps: LimitFlags,
        /// No limit at all, for this person or (with no handle) by default.
        #[arg(long, conflicts_with_all = ["clear"])]
        none: bool,
        /// Take this person's own caps away, so the default applies again.
        #[arg(long, requires = "handle")]
        clear: bool,
    },
}

/// The caps a `jatayu users limits` names. Tokens are counted as the
/// server's meter counts them: what was sent plus what came back, with
/// cached prompts at a tenth.
#[derive(clap::Args, Debug, Clone, Default)]
pub struct LimitFlags {
    /// The Large model, in tokens a month.
    #[arg(long, value_name = "N", value_parser = parse_amount)]
    pub large: Option<u64>,
    /// The Medium model, in tokens a month.
    #[arg(long, value_name = "N", value_parser = parse_amount)]
    pub medium: Option<u64>,
    /// The Small model, in tokens a month.
    #[arg(long, value_name = "N", value_parser = parse_amount)]
    pub small: Option<u64>,
    /// Work at the highest reasoning effort, over every language model: what
    /// the nightly plan runs on. Tokens a month.
    #[arg(long, value_name = "N", value_parser = parse_amount)]
    pub heavy: Option<u64>,
    /// Requests to the decision model a month.
    #[arg(long, value_name = "N", value_parser = parse_amount)]
    pub decisions: Option<u64>,
    /// Minutes of speech recognised a month.
    #[arg(long, value_name = "N", value_parser = parse_amount)]
    pub speech_min: Option<u64>,
    /// Characters spoken aloud a month.
    #[arg(long, value_name = "N", value_parser = parse_amount)]
    pub voice_chars: Option<u64>,
    /// Pictures made a month.
    #[arg(long, value_name = "N", value_parser = parse_amount)]
    pub images: Option<u64>,
}

impl LimitFlags {
    /// Whether any cap was named.
    pub fn any(&self) -> bool {
        [
            self.large,
            self.medium,
            self.small,
            self.heavy,
            self.decisions,
            self.speech_min,
            self.voice_chars,
            self.images,
        ]
        .iter()
        .any(Option::is_some)
    }
}

/// A count as typed: digits, with `K` (thousand), `M` (million) or `B`
/// (billion) after them, and `_` or `,` allowed between digits.
pub(crate) fn parse_amount(raw: &str) -> Result<u64, String> {
    let raw = raw.trim();
    let (digits, factor) = match raw.chars().last().map(|c| c.to_ascii_uppercase()) {
        Some('K') => (&raw[..raw.len() - 1], 1_000u64),
        Some('M') => (&raw[..raw.len() - 1], 1_000_000),
        Some('B') | Some('G') => (&raw[..raw.len() - 1], 1_000_000_000),
        _ => (raw, 1),
    };
    let cleaned: String = digits.chars().filter(|c| !matches!(c, '_' | ',')).collect();
    if cleaned.is_empty() || !cleaned.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!("{raw:?} is not a count: digits, then K, M or B if you like"));
    }
    cleaned
        .parse::<u64>()
        .ok()
        .and_then(|n| n.checked_mul(factor))
        .ok_or_else(|| format!("{raw:?} is too large"))
}

#[derive(Subcommand, Debug)]
pub enum AdminCmd {
    /// Make the server's system vault, sealed by a passphrase only the
    /// administrator knows. Reads it from `--password` or
    /// `JATAYU_PASSWORD`, or asks.
    Init {
        /// Adopt an existing vault -- a personal installation's, in place --
        /// as the server's first person and administrator. Asks for that
        /// vault's own password (or reads `JATAYU_ADOPT_PASSWORD`) and
        /// refuses a vault with plain files in a folder: seal them in the
        /// personal app first.
        #[arg(long, value_name = "VAULT")]
        adopt: Option<PathBuf>,
        /// What the adopted person signs in as. Defaults to `$USER`.
        #[arg(long)]
        handle: Option<String>,
        /// Their name, as shown to them. Defaults to the vault's own name.
        #[arg(long)]
        name: Option<String>,
    },
    /// Unlock the system vault of a running server, so the shared models,
    /// backups and Gmail sign-in work. Asks for the passphrase.
    Unlock,
    /// Print the system vault's data key, for `systemd-creds encrypt`, so the
    /// server opens it by itself at boot. Anybody holding the printed key
    /// opens the system vault: say where it goes.
    ExportKey,
    /// Print an administrator's token, which reaches the admin routes only
    /// and never anybody's vault.
    Token {
        /// What the token is called in the server's device list.
        #[arg(long, default_value = "command line")]
        name: String,
    },
    /// The key that seals everybody's backups, kept in the system vault and
    /// written down once as a code.
    ///
    /// Backups of the people on this server are sealed under a key the
    /// server holds, so a person who is away -- vault shut -- is still backed
    /// up. Lose both the system vault and this code and no backup can be
    /// opened.
    #[command(subcommand)]
    BackupKey(BackupKeyCmd),
    /// The server's backups of everybody: how they are doing, one now,
    /// whether they are whole. Needs no person's key or password.
    #[command(subcommand)]
    Backups(AdminBackupsCmd),
    /// Put one person's data back from the server's backups.
    ///
    /// Their vault is shut on the server while it happens, and the folder
    /// it replaces is kept beside it as `vault.before-restore-<time>` --
    /// nothing is deleted. They sign in with the password they have now.
    /// Asks for the system vault's passphrase, unless `--backup-code` is
    /// given.
    RestoreUser {
        handle: String,
        /// Which copy, by name (`jatayu admin backups status`). The newest
        /// that opens by default.
        #[arg(long)]
        snapshot: Option<String>,
        /// Use the vault header the copy holds, with the password that was
        /// current then, even though the person's vault has since been made
        /// again. Refused without this when the two are different vaults.
        #[arg(long)]
        use_backup_header: bool,
        /// Where the backups are, instead of the destination the system
        /// vault names: a folder, `s3://bucket/prefix` or `gs://bucket/prefix`.
        #[arg(long, value_name = "DEST")]
        from: Option<String>,
        /// The server's backup code, instead of reading it from the system
        /// vault.
        #[arg(long, value_name = "CODE", env = "JATAYU_BACKUP_CODE", hide_env_values = true)]
        backup_code: Option<String>,
        #[command(flatten)]
        location: LocationArgs,
    },
    /// Lay a whole server down again from its backups, into a new root.
    ///
    /// The system vault and the server's settings come back from the
    /// `_server` copy, then each person in the directory from their own.
    /// Asks for the system vault's passphrase.
    RestoreServer {
        /// Where the backups are: a folder, `s3://bucket/prefix` or
        /// `gs://bucket/prefix`.
        #[arg(long, value_name = "DEST")]
        from: String,
        /// The new state directory. Empty, or not there yet.
        #[arg(long, value_name = "ROOT")]
        into: PathBuf,
        /// The server's backup code, for the people's copies, when the
        /// system vault cannot give it.
        #[arg(long, value_name = "CODE", env = "JATAYU_BACKUP_CODE", hide_env_values = true)]
        backup_code: Option<String>,
        #[command(flatten)]
        location: LocationArgs,
    },
    /// Send a test restart notice to somebody, over the channels they and the
    /// administrator have set up. Says only that it is a test; needs the
    /// server running.
    WakeTest { handle: String },
}

#[derive(Subcommand, Debug)]
pub enum BackupKeyCmd {
    /// Make the key, show its code once, and keep it in the system vault once
    /// the end of the code has been typed back. Backups wait for this.
    Init,
    /// Show the code again. Asks for the system vault's passphrase.
    Show,
}

#[derive(Subcommand, Debug)]
pub enum AdminBackupsCmd {
    /// Where the server's backups go, and when each person's last one ran.
    Status,
    /// Make a backup now: of one person, or of everybody. Needs the server
    /// running.
    Run { handle: Option<String> },
    /// Check one person's copies, or everybody's, are whole. Asks for the
    /// system vault's passphrase.
    Verify {
        handle: Option<String>,
        /// Also download and open every piece of the newest copy.
        #[arg(long)]
        read: bool,
        /// Also lay the newest copy down in a scratch folder, check what
        /// came back is a whole vault, and delete it again.
        #[arg(long)]
        drill: bool,
        /// Read back every piece of every copy, not only the newest's.
        #[arg(long)]
        all_snapshots: bool,
    },
}
