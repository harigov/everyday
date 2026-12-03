//! What took a model to make -- a transcript, a picture's description --
//! kept for good: beside the vault (`<store>/extracts`), sealed under a
//! subkey of the vault key, keyed by the file's content hash and
//! [`MEDIA_TEXT_VERSION`]. Never in the files folder, which a sync tool
//! carries everywhere, and not in the cache directory, which the system may
//! empty: a transcript of a ten-hour book is hours of a processor, or money.
//!
//! A transcription saved partway (a checkpoint, [`MediaFacts::complete`]
//! false) is kept here too, and carried on from.
//!
//! [`MediaFacts::complete`]: jatayu_core::documents::MediaFacts::complete

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

use jatayu_core::Vault;
use jatayu_core::crypto::{AeadCipher, Cipher, SecretKey};
use jatayu_core::documents::{DOC_TEXT_VERSION, DocFormat, DocMeta, DocText};
use jatayu_core::error::Result as CoreResult;

use crate::documents::cache::DocCache;

/// What a kept text was made under. Raised only when what a listener or a
/// looker writes changes so much that a kept one is no use -- never for a
/// parser's change ([`jatayu_core::documents::DOC_TEXT_VERSION`] is the
/// cache's), since every kept text cost a model to make.
pub const MEDIA_TEXT_VERSION: u32 = 1;

/// The subkey the store is sealed under. Pinned: changing it orphans every
/// kept transcript.
pub const KEY_LABEL: &str = "jatayu.extract.kept.v1";

/// How long a sweep spares a kept text no catalogued file maps to: an
/// attachment read last week, a file in the trash that may come back, a
/// recording moved out of the folder for a day.
pub const SPARED: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// What [`DocCache`] seals entries with, repeated here, not shared, because the cache's `get` throws away an entry made
/// under another [`DOC_TEXT_VERSION`]: right for a parse that costs a
/// second, wrong for a transcript that cost hours. Same labels, same files,
/// so what the cache wrote before is still read.
const CACHE_AAD_PREFIX: &str = "karmayoga.documents.text.v1:";

/// The store, open.
pub struct Kept {
    cache: DocCache,
    /// Opens entries without asking which parser version wrote them.
    cipher: AeadCipher,
    text: PathBuf,
}

impl Kept {
    /// Open (making it if need be) the store of the vault at hand: beside
    /// the vault's own files (`<vault>/store/extracts`), so a vault copied
    /// to another machine takes its transcripts along. A Postgres vault has
    /// no directory that travels with it, so there the store is in this
    /// device's config directory, under a name made from the vault's path.
    pub fn open(vault: &Vault) -> CoreResult<Kept> {
        let root = if vault.backend() == "postgres" {
            jatayu_vault::config_dir()
                .join("extracts")
                .join(jatayu_core::fsutil::stable_path_name(vault.path()))
        } else {
            vault.store_root().join("extracts")
        };
        Self::at(root, &vault.derive_subkey(KEY_LABEL)?)
    }

    /// The store under `root`, sealed under `key`.
    pub fn at(root: PathBuf, key: &SecretKey) -> CoreResult<Kept> {
        Ok(Kept {
            cache: DocCache::at(root.clone(), key)?,
            cipher: AeadCipher::new(key),
            text: root.join("text"),
        })
    }

    /// The text kept under `name`, whatever parser version made it. One that
    /// cannot be opened (another key, a torn write) is none, and is left
    /// alone: it was not made to be swept by a version check.
    fn read(&self, name: &str) -> Option<DocText> {
        let sealed = std::fs::read(self.text.join(name)).ok()?;
        let aad = format!("{CACHE_AAD_PREFIX}{name}").into_bytes();
        let bytes = self.cipher.open(&aad, &sealed).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    /// What identifies content `hash` at this version of the listeners and
    /// lookers.
    fn identity(hash: &str) -> String {
        format!("{hash}:media:{MEDIA_TEXT_VERSION}")
    }

    fn name(&self, hash: &str) -> String {
        self.cache.name(&Self::identity(hash))
    }

    /// What the search index records a media file at: the entry's name and
    /// when and how big it was last written. The name alone is the same
    /// after a forced re-read replaces the words, and the index would keep
    /// the old ones.
    pub fn version(&self, hash: &str) -> String {
        let name = self.name(hash);
        let stamp = std::fs::metadata(self.text.join(&name))
            .ok()
            .map(|m| {
                let nanos = m
                    .modified()
                    .ok()
                    .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_nanos());
                format!("{nanos}-{}", m.len())
            })
            .unwrap_or_default();
        format!("{name}:{stamp}")
    }

    fn failure_name(&self, hash: &str) -> String {
        self.cache.name(&format!("failed:{}", Self::identity(hash)))
    }

    /// The kept text for content `hash`, complete or saved partway.
    pub fn get(&self, hash: &str) -> Option<DocText> {
        if hash.is_empty() {
            return None;
        }
        self.read(&self.name(hash))
    }

    /// Keep `text` for content `hash`, replacing what was there.
    pub fn put(&self, hash: &str, text: &DocText) -> CoreResult<()> {
        if hash.is_empty() {
            return Err(jatayu_core::error::Error::Invalid(
                "a text cannot be kept for content with no hash".into(),
            ));
        }
        self.cache.put(&self.name(hash), text)
    }

    /// Why content `hash` could not be read, if it was tried and could not.
    pub fn failure(&self, hash: &str) -> Option<String> {
        if hash.is_empty() {
            return None;
        }
        let record = self.read(&self.failure_name(hash))?;
        record.warnings.into_iter().next()
    }

    /// Remember that content `hash` could not be read, and why, so it is not
    /// tried again until asked. An entry of its own: a document with no text
    /// whose one warning is the reason.
    pub fn remember_failure(&self, hash: &str, reason: &str) -> CoreResult<()> {
        let record = DocText {
            media: None,
            version: DOC_TEXT_VERSION,
            format: DocFormat::Text,
            pages: 0,
            meta: DocMeta::default(),
            sections: Vec::new(),
            chapters: Vec::new(),
            blocks: Vec::new(),
            warnings: vec![reason.to_string()],
        };
        self.cache.put(&self.failure_name(hash), &record)
    }

    /// Forget a remembered failure (asked again).
    pub fn forget_failure(&self, hash: &str) {
        // Replaced by an entry that is no failure, since the store has no
        // remove of its own: an empty record has no reason to give.
        let empty = DocText {
            media: None,
            version: DOC_TEXT_VERSION,
            format: DocFormat::Text,
            pages: 0,
            meta: DocMeta::default(),
            sections: Vec::new(),
            chapters: Vec::new(),
            blocks: Vec::new(),
            warnings: Vec::new(),
        };
        if self.failure(hash).is_some() {
            let _ = self.cache.put(&self.failure_name(hash), &empty);
        }
    }

    /// Remove every kept text and failure whose hash is not in `keep`,
    /// sparing any kept in the last 30 days ([`SPARED`]). Returns how many
    /// went.
    pub fn sweep(&self, keep: &HashSet<String>) -> usize {
        self.sweep_sparing(keep, SPARED)
    }

    fn sweep_sparing(&self, keep: &HashSet<String>, spared: Duration) -> usize {
        let names: HashSet<String> =
            keep.iter().flat_map(|hash| [self.name(hash), self.failure_name(hash)]).collect();
        self.cache.sweep_sparing(&names, spared)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jatayu_core::documents::{DocBlock, MediaFacts};

    fn key() -> SecretKey {
        SecretKey::from_bytes([9; 32])
    }

    fn text(words: &str) -> DocText {
        let mut text = DocText::new(DocFormat::Audio);
        text.blocks.push(DocBlock { text: words.into(), at_ms: Some(0), ..DocBlock::default() });
        text.media = Some(MediaFacts { complete: true, ..MediaFacts::default() });
        text
    }

    /// The key label is an input to the cipher, not a name: changing it
    /// orphans every transcript anyone paid hours of processor for.
    #[test]
    fn the_key_label_is_pinned() {
        assert_eq!(KEY_LABEL, "jatayu.extract.kept.v1");
    }

    #[test]
    fn a_text_round_trips_by_hash_and_a_failure_is_its_own_entry() {
        let dir = tempfile::tempdir().unwrap();
        let kept = Kept::at(dir.path().join("extracts"), &key()).unwrap();
        assert!(kept.get("abc").is_none() && kept.failure("abc").is_none());

        kept.put("abc", &text("hello there")).unwrap();
        assert_eq!(kept.get("abc").unwrap().blocks[0].text, "hello there");
        assert_eq!(kept.get("abc").unwrap().blocks[0].at_ms, Some(0));
        assert!(kept.get("other").is_none());
        assert!(kept.get("").is_none());

        kept.remember_failure("bad", "no sound track").unwrap();
        assert_eq!(kept.failure("bad").as_deref(), Some("no sound track"));
        assert!(kept.get("bad").is_none(), "a failure is not a text");
        kept.forget_failure("bad");
        assert!(kept.failure("bad").is_none());
    }

    #[test]
    fn a_text_is_sealed_and_not_readable_under_another_key() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("extracts");
        let kept = Kept::at(root.clone(), &key()).unwrap();
        kept.put("abc", &text("a secret")).unwrap();
        let other = Kept::at(root.clone(), &SecretKey::from_bytes([1; 32])).unwrap();
        assert!(other.get("abc").is_none());
        for entry in std::fs::read_dir(root.join("text")).unwrap().flatten() {
            let raw = std::fs::read(entry.path()).unwrap();
            assert!(!String::from_utf8_lossy(&raw).contains("a secret"));
        }
    }

    /// A parser change must not cost anyone a transcript.
    #[test]
    fn a_text_made_under_another_parser_version_survives() {
        let dir = tempfile::tempdir().unwrap();
        let kept = Kept::at(dir.path().join("extracts"), &key()).unwrap();
        let mut old = text("an hour of work");
        old.version = DOC_TEXT_VERSION + 7;
        kept.put("abc", &old).unwrap();
        kept.remember_failure("bad", "no sound").unwrap();
        assert_eq!(kept.get("abc").unwrap().blocks[0].text, "an hour of work");
        assert!(kept.get("abc").is_some(), "reading it again does not delete it");
        assert_eq!(kept.failure("bad").as_deref(), Some("no sound"));
    }

    /// The index re-reads a file when what is kept for it is replaced.
    #[test]
    fn the_version_changes_when_the_text_is_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let kept = Kept::at(dir.path().join("extracts"), &key()).unwrap();
        let none = kept.version("abc");
        kept.put("abc", &text("first")).unwrap();
        let first = kept.version("abc");
        assert_ne!(none, first);
        assert_eq!(first, kept.version("abc"), "stable while nothing is written");
        kept.put("abc", &text("a second, longer reading")).unwrap();
        assert_ne!(first, kept.version("abc"));
    }

    #[test]
    fn a_sweep_removes_what_no_file_maps_to_but_spares_the_young() {
        let dir = tempfile::tempdir().unwrap();
        let kept = Kept::at(dir.path().join("extracts"), &key()).unwrap();
        kept.put("mine", &text("mine")).unwrap();
        kept.put("gone", &text("gone")).unwrap();
        kept.remember_failure("failed", "broken").unwrap();
        let keep: HashSet<String> = ["mine".to_string()].into();

        // Just made: the 30 days' grace spares all of it.
        assert_eq!(kept.sweep(&keep), 0);
        assert!(kept.get("gone").is_some());

        // With no grace, what no catalogued hash names goes, a failure too.
        assert_eq!(kept.sweep_sparing(&keep, Duration::ZERO), 2);
        assert!(kept.get("mine").is_some());
        assert!(kept.get("gone").is_none() && kept.failure("failed").is_none());
    }
}
