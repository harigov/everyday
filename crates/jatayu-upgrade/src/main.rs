//! `jatayu-upgrade`: carry a vault written before Jatayu 1.0 (vault format 1,
//! database schema 40, every record sealed under the application's earlier
//! names) to the 1.0 format.
//!
//! This is the only place in the tree that still knows those names. It is not
//! part of any release: it exists for the vaults made before 1.0, and is
//! deleted once they are upgraded.
//!
//! ```text
//! jatayu-upgrade scan    --vault <dir> [--db <copy.db>] [--keychain] [--report <file.json>]
//! jatayu-upgrade upgrade --vault <dir> [--to <dir>] [--dry-run] [--keychain|--password-env VAR] [--drop-extracts]
//! jatayu-upgrade verify  --vault <old dir> --new <new dir> [--db <old db>] [--keychain|--password-env VAR]
//! ```
//!
//! `scan` changes nothing: it opens every sealed value the old way and says
//! what it found -- how many rows per table, any that do not open, and where
//! data still spelled in an earlier name or shape lives (`markers`).

mod files;
mod header;
mod key;
mod keys;
mod markers;
mod old;
mod progress;
mod reseal;
mod scan;
mod tables;
mod transform;
mod tree;
mod upgrade;
mod verify;
mod write;

use clap::{Parser, Subcommand};
use std::path::PathBuf;

/// The error type everywhere in this tool: a message for the person running
/// it. Nothing here is a library.
pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;

/// Build an [`Error`] from a formatted message.
#[macro_export]
macro_rules! fail {
    ($($arg:tt)*) => { $crate::Error::from(format!($($arg)*)) };
}

#[derive(Parser)]
#[command(name = "jatayu-upgrade", about = "Upgrade a pre-1.0 Jatayu vault to the 1.0 format")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Read everything the old way and report; changes nothing.
    Scan {
        /// The vault folder (the one holding vault.json).
        #[arg(long)]
        vault: PathBuf,
        /// Read this database instead of `<vault>/store/jatayu.db` -- a
        /// consistent copy taken while the app is running.
        #[arg(long)]
        db: Option<PathBuf>,
        /// Take the data key from the system keychain (the vault's "open on
        /// this computer" entry) instead of asking for the password.
        #[arg(long)]
        keychain: bool,
        /// Read the password from this environment variable instead of
        /// asking (for scripted runs and tests).
        #[arg(long)]
        password_env: Option<String>,
        /// Write the full census here as JSON.
        #[arg(long)]
        report: Option<PathBuf>,
    },
    /// Show the JSON shape (key paths, counts, value types -- no content) of tables.
    Keys {
        #[arg(long)]
        vault: PathBuf,
        #[arg(long)]
        db: Option<PathBuf>,
        #[arg(long)]
        keychain: bool,
        #[arg(long)]
        password_env: Option<String>,
        /// Table names.
        tables: Vec<String>,
    },
    /// Build the 1.0 tree beside the vault, verify it, and swap it into place.
    Upgrade {
        /// The vault folder (the one holding vault.json). It must be closed.
        #[arg(long)]
        vault: PathBuf,
        /// Build the new tree here instead of `<vault>.upgrade-new`.
        #[arg(long)]
        to: Option<PathBuf>,
        /// Build and verify the new tree, but leave the original in place.
        #[arg(long)]
        dry_run: bool,
        /// Take the data key from the system keychain (dry runs only: a real
        /// upgrade needs the password to wrap the key again).
        #[arg(long)]
        keychain: bool,
        /// Read the password from this environment variable instead of asking.
        #[arg(long)]
        password_env: Option<String>,
        /// Leave the kept document extracts behind (they are remade from the files).
        #[arg(long)]
        drop_extracts: bool,
    },
    /// Compare an upgraded tree with the original, value by value; changes nothing.
    Verify {
        /// The original vault folder.
        #[arg(long)]
        vault: PathBuf,
        /// The upgraded tree.
        #[arg(long = "new")]
        new_tree: PathBuf,
        /// Read this database instead of `<vault>/store/jatayu.db`.
        #[arg(long)]
        db: Option<PathBuf>,
        #[arg(long)]
        keychain: bool,
        #[arg(long)]
        password_env: Option<String>,
    },
}

/// Where the data key comes from, from the command line's flags.
fn source(keychain: bool, password_env: Option<String>) -> Result<key::Source> {
    match (keychain, password_env) {
        (true, Some(_)) => Err(fail!("--keychain and --password-env are alternatives")),
        (true, None) => Ok(key::Source::Keychain),
        (false, Some(var)) => {
            std::env::var(&var).map(key::Source::Password).map_err(|_| fail!("{var} is not set"))
        }
        (false, None) => Ok(key::Source::Prompt),
    }
}

/// `verify`: unlock the original, then compare it with `new_tree`.
fn verify_command(
    vault: &std::path::Path,
    new_tree: &std::path::Path,
    db: Option<&std::path::Path>,
    source: key::Source,
) -> Result<()> {
    let old = key::read_header(vault)?;
    let encrypted = old.is_encrypted();
    let password = match (&source, encrypted) {
        (key::Source::Prompt, true) => Some(
            rpassword::prompt_password("Vault password: ")
                .map_err(|e| fail!("cannot read the password: {e}"))?,
        ),
        (key::Source::Password(p), true) => Some(p.clone()),
        _ => None,
    };
    let source = match &password {
        Some(p) => key::Source::Password(p.clone()),
        None => source,
    };
    let dek = key::unlock(vault, &old, &source)?;
    let db_path = db
        .map(std::path::Path::to_path_buf)
        .unwrap_or_else(|| vault.join("store").join("jatayu.db"));
    let new_key = match (&password, &dek) {
        (Some(p), _) => verify::NewKey::Password(p),
        (None, Some(k)) => verify::NewKey::Key(k),
        (None, None) => verify::NewKey::None,
    };
    let report = verify::run(vault, &db_path, new_tree, &dek, new_key)?;
    println!(
        "{} tables, {} rows, {} sealed values, {} blobs, {} pack frames",
        report.tables, report.rows, report.sealed_values, report.blobs, report.pack_frames
    );
    if report.problems.is_empty() {
        println!("verified");
        Ok(())
    } else {
        for p in &report.problems {
            eprintln!("  problem: {p}");
        }
        Err(fail!("{} problem(s)", report.problems.len()))
    }
}

fn main() {
    let cli = Cli::parse();
    let outcome = match cli.command {
        Command::Scan { vault, db, keychain, password_env, report } => {
            match source(keychain, password_env) {
                Ok(source) => scan::run(&vault, db.as_deref(), source, report.as_deref()),
                Err(e) => Err(e),
            }
        }
        Command::Keys { vault, db, keychain, password_env, tables } => {
            match source(keychain, password_env) {
                Ok(source) => keys::run(&vault, db.as_deref(), source, &tables),
                Err(e) => Err(e),
            }
        }
        Command::Upgrade { vault, to, dry_run, keychain, password_env, drop_extracts } => {
            match source(keychain, password_env) {
                Ok(source) => upgrade::run(upgrade::Options {
                    vault: &vault,
                    to: to.as_deref(),
                    dry_run,
                    source,
                    drop_extracts,
                }),
                Err(e) => Err(e),
            }
        }
        Command::Verify { vault, new_tree, db, keychain, password_env } => {
            match source(keychain, password_env) {
                Ok(source) => verify_command(&vault, &new_tree, db.as_deref(), source),
                Err(e) => Err(e),
            }
        }
    };
    if let Err(e) = outcome {
        eprintln!("jatayu-upgrade: {e}");
        std::process::exit(1);
    }
}
