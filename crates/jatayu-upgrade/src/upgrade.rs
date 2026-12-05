//! `jatayu-upgrade upgrade`: preflight, header and pins, database, file
//! stores, carry, verify, swap -- in that order, writing only the new tree
//! until the final swap.

use crate::key::{self, Source};
use crate::progress::Totals;
use crate::verify::NewKey;
use crate::{Result, fail, header, reseal, tree, verify, write};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// Options from the command line.
pub struct Options<'a> {
    pub vault: &'a Path,
    /// Where to build the new tree; default `<vault>.upgrade-new` beside it.
    pub to: Option<&'a Path>,
    /// Build and verify, but do not swap.
    pub dry_run: bool,
    pub source: crate::key::Source,
    pub drop_extracts: bool,
}

/// `<vault>.upgrade-new`, beside the vault.
fn default_target(vault: &Path) -> PathBuf {
    let mut name = vault.file_name().map(|n| n.to_os_string()).unwrap_or_else(|| "vault".into());
    name.push(".upgrade-new");
    vault.with_file_name(name)
}

fn show(what: &str, t: &Totals, unit: &str) {
    println!("  {what}: {} {unit}, {} sealed, {} MiB", t.items, t.sealed, t.bytes / (1 << 20));
}

pub fn run(opts: Options<'_>) -> Result<()> {
    let vault = opts.vault;
    let new_root = opts.to.map(Path::to_path_buf).unwrap_or_else(|| default_target(vault));
    let started = Instant::now();
    let outcome = build(&opts, &new_root);
    match outcome {
        Ok(()) => {
            eprintln!("  ({} s)", started.elapsed().as_secs());
            Ok(())
        }
        Err(e) => {
            let kept = tree::kept_path(vault);
            if !vault.exists() && kept.exists() {
                eprintln!(
                    "\nStopped during the swap. The original is at {} and the upgraded tree at {}; \
                     move the original back with `mv {} {}` to start again.",
                    kept.display(),
                    new_root.display(),
                    kept.display(),
                    vault.display()
                );
            } else if new_root.exists() {
                eprintln!(
                    "\nStopped. The original at {} is untouched.\nWhat was built so far is at {}; delete it before running again.",
                    vault.display(),
                    new_root.display()
                );
            } else {
                eprintln!(
                    "\nStopped. The original at {} is untouched; nothing was written.",
                    vault.display()
                );
            }
            Err(e)
        }
    }
}

fn build(opts: &Options<'_>, new_root: &Path) -> Result<()> {
    let vault = opts.vault;
    let old = key::read_header(vault)?;
    match old.format {
        1 => {}
        f if f >= 2 => {
            return Err(fail!(
                "{} is already format {f}; there is nothing to upgrade",
                vault.display()
            ));
        }
        f => return Err(fail!("{} is format {f}, which this tool does not know", vault.display())),
    }

    // The password is needed twice: to unlock, and to wrap the data key again.
    let password: Option<String> = if !old.is_encrypted() {
        None
    } else {
        match &opts.source {
            Source::Prompt => Some(
                rpassword::prompt_password("Vault password: ")
                    .map_err(|e| fail!("cannot read the password: {e}"))?,
            ),
            Source::Password(p) => Some(p.clone()),
            Source::Keychain if opts.dry_run => None,
            Source::Keychain => {
                return Err(fail!(
                    "the new vault's password wraps its data key, so a real upgrade needs the password, not the keychain; \
                     use --password-env, or try --dry-run --keychain first"
                ));
            }
        }
    };
    let source = match &password {
        Some(p) => Source::Password(p.clone()),
        None => opts.source.clone(),
    };
    let dek = key::unlock(vault, &old, &source)?;

    println!("Checking {} ...", vault.display());
    let found = tree::preflight(vault, new_root)?;
    println!(
        "  closed, nothing spooled, nothing unknown; the new tree needs about {} MiB, {} are free",
        found.needed / (1 << 20),
        if found.free == u64::MAX { "?".to_string() } else { (found.free / (1 << 20)).to_string() }
    );
    for note in &found.notes {
        println!("  note: {note}");
    }
    if !found.same_filesystem && !opts.dry_run {
        return Err(fail!(
            "{} is on another filesystem than the vault; a real upgrade builds the new tree beside the vault (leave out --to)",
            new_root.display()
        ));
    }

    let old_store = vault.join("store");
    let old_db = old_store.join("jatayu.db");
    if !old_db.is_file() {
        return Err(fail!("{} does not exist", old_db.display()));
    }
    let new_store = new_root.join("store");
    std::fs::create_dir_all(&new_store)
        .map_err(|e| fail!("cannot create {}: {e}", new_store.display()))?;

    println!("Header and pins ...");
    let pins = header::pins(&dek);
    header::write(&old, &dek, password.as_deref(), &pins, new_root)?;
    header::copy_mode(vault, new_root)?;
    println!("  {} derivation(s) pinned", pins.len());

    println!("Database ...");
    let db = write::database(&old_db, &new_store, &dek)?;
    show("database", &db, "rows");
    for (name, n) in &db.transformed {
        println!("    rewrote {n} value(s): {name}");
    }

    println!("Attachments ...");
    let blobs = reseal::blobs(&old_store, &new_store, &dek)?;
    show("blobs", &blobs, "files");
    println!("Mail bodies ...");
    let packs = reseal::packs(&old_store, &new_store, &dek)?;
    show("packs", &packs, "files");
    let extracts = reseal::extracts(&old_store, &new_store, &dek, opts.drop_extracts)?;
    if extracts.items > 0 {
        println!("  extracts: {} dropped", extracts.items);
    }

    println!("Carrying the rest ...");
    tree::carry_unchanged(vault, new_root)?;

    println!("Verifying ...");
    let new_key = match (&password, &dek) {
        (Some(p), _) => NewKey::Password(p),
        (None, Some(k)) => NewKey::Key(k),
        (None, None) => NewKey::None,
    };
    let report = verify::run(vault, &old_db, new_root, &dek, new_key)?;
    println!(
        "  {} tables, {} rows, {} sealed values, {} blobs, {} pack frames",
        report.tables, report.rows, report.sealed_values, report.blobs, report.pack_frames
    );
    if !report.problems.is_empty() {
        for p in &report.problems {
            eprintln!("  problem: {p}");
        }
        return Err(fail!(
            "verification found {} problem(s); nothing was swapped",
            report.problems.len()
        ));
    }
    println!("  verified");

    if opts.dry_run {
        println!("\nDry run: the upgraded tree is at {}", new_root.display());
        if password.is_none() && old.is_encrypted() {
            println!(
                "  (made without the password: it opens only with the data key, not the password)"
            );
        }
        println!(
            "The original at {} was not touched. Delete the new tree when you are done with it.",
            vault.display()
        );
        return Ok(());
    }

    let kept = tree::swap(vault, new_root)?;
    println!("\nUpgraded. The original is kept at {}.", kept.display());
    println!("Next:");
    println!(
        "  - Open Jatayu. The mail search index and the document cache are rebuilt in the background."
    );
    if !old.slots.is_empty() {
        println!(
            "  - The recovery code did not carry over: make a new one (Settings -> Security)."
        );
    }
    println!(
        "  - Downloaded models are hard links shared with the original: deleting the original keeps them."
    );
    println!("  - When everything looks right, the original can be deleted.");
    Ok(())
}
