//! `jatayu` -- a command line front end to a journal vault.
//!
//! It exists for three reasons: scripted capture (`echo ... | jatayu new`),
//! export and inspection without launching a GUI, and as an end-to-end
//! exercise of the whole stack on machines where the desktop shell cannot be
//! built.

#[cfg(unix)]
mod admin_backups;
mod app;
mod args;
mod backups;
mod format;
mod mcp_pipe;
mod serve;
#[cfg(unix)]
mod serve_multi;
#[cfg(unix)]
mod users;
mod verbs;

use args::Cli;
use clap::Parser;

/// What the server starts its engine process with, as the first argument.
/// Not a clap command on purpose; see the check in [`main`].
#[cfg(unix)]
const INFER_WORKER_ARG: &str = "__infer";

fn main() -> std::process::ExitCode {
    // The engines of a server holding several people (`jatayu_service::infer`)
    // run in a child of this very binary, so a crash inside a native library
    // takes down that child and not the server that holds everybody's keys.
    // Dispatched before anything else, and before the command line is parsed:
    // it is not a command -- `--help` does not list it, and nothing a person
    // types reaches it -- and it must run with none of the server's own
    // setup. Any other first argument leaves this check unchanged.
    #[cfg(unix)]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new(INFER_WORKER_ARG)) {
        return jatayu_service::infer::worker::main();
    }
    // Documents are read in a worker of their own (this program again, as
    // `__infer`) so that a file that breaks a parser breaks that and not the
    // process holding the vault's key. Starts nothing until a document is read.
    #[cfg(unix)]
    jatayu_service::infer::enable_parse();
    // A setting under an earlier name's prefix (`KARMAYOGA_`, `EVERYDAY_`)
    // is read by nothing; say so rather than let it stop working in silence.
    for (old, new) in jatayu_core::legacy::old_environment() {
        eprintln!("warning: {old} is no longer read; it is {new} now");
    }
    let cli = Cli::parse();
    match app::run(cli) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            let mut source = std::error::Error::source(&e);
            while let Some(cause) = source {
                eprintln!("  caused by: {cause}");
                source = cause.source();
            }
            std::process::ExitCode::FAILURE
        }
    }
}
