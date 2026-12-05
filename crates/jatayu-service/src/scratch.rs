//! Scratch the service leaves in the temporary folder: recordings decrypted
//! to be transcribed, cleared at lock.

use std::path::Path;

/// What the folder of recordings decrypted to be transcribed is called
/// (`news::transcribe`'s own scratch name, which it keeps private).
const TRANSCRIPTS: &str = "jatayu-transcripts";

/// Delete the decrypted recordings in `root`, at lock.
///
/// A recording is opened for transcribing by decrypting it into this folder;
/// the copy is removed when the listening ends, but a crash, or a lock that
/// comes while one is being listened to, leaves it behind in the clear with
/// no key to justify it. The folder goes whole; it is made again the next time
/// a recording is listened to. A link is removed as a link.
pub(crate) fn clear_decrypted(root: &Path) {
    let dir = root.join(TRANSCRIPTS);
    let Ok(meta) = std::fs::symlink_metadata(&dir) else { return };
    let gone =
        if meta.is_dir() { std::fs::remove_dir_all(&dir) } else { std::fs::remove_file(&dir) };
    if let Err(e) = gone {
        tracing::warn!(path = %dir.display(), error = %e, "could not delete decrypted recordings at lock");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lock deletes the decrypted recordings and leaves the rest of the base.
    #[test]
    fn locking_deletes_decrypted_recordings_and_nothing_else() {
        let base = tempfile::tempdir().unwrap();
        let recordings = base.path().join(TRANSCRIPTS);
        std::fs::create_dir(&recordings).unwrap();
        std::fs::write(recordings.join("call.opus"), b"plain").unwrap();
        let other = base.path().join("jatayu-docs-0123456789abcdef");
        std::fs::create_dir(&other).unwrap();
        clear_decrypted(base.path());
        assert!(!recordings.exists());
        assert!(other.exists());
        clear_decrypted(base.path());
        clear_decrypted(&base.path().join("missing"));
    }
}
